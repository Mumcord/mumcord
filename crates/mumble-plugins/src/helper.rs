//! The helper program `mumcord-mumble-plugin-host`: loads exactly one Mumble plugin and
//! translates between its C interface and the message protocol (spec 19, section 8.2).
//!
//! The helper holds no Mumcord state and no network code. It has these threads:
//!
//! - the **plugin main thread** (the thread [`run`] is called on) makes every call into the
//!   plugin, one at a time, in the order Mumcord sent them (FR-19.30);
//! - the **audio thread** runs only while the plugin has "Audio access" and calls its audio
//!   callbacks, as upstream does from its audio threads ([`crate::audio`]);
//! - the **reader** receives Mumcord's messages. It answers pings itself, so Mumcord can tell
//!   a hung plugin from a dead helper, and it ends the process the moment the channel closes,
//!   even while a plugin call hangs: a helper never outlives Mumcord.
//!
//! A Mumble API call made on the main thread (from inside a plugin function) is sent to
//! Mumcord right away and blocks for the answer. A call from a thread the plugin started
//! itself is queued behind the main thread's work and runs there, which gives the single
//! order upstream promises.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use libloading::Library;

use crate::abi::{
    self, ChannelId, ConnectionId, ErrorCode, MumbleApi, PluginId, SettingsKey, StringWrapper,
    UserId, symbols,
};
use crate::audio::serve::{AudioThread, Callbacks};
use crate::protocol::{
    ApiRequest, ApiResponse, CallResult, HelperMessage, HostMessage, MAX_DATA_BYTES,
    MAX_DATA_ID_BYTES, MAX_DATA_USERS, MAX_HELPER_TEXT, MAX_HOST_FRAME, MAX_POSITIONAL_CONTEXT,
    MAX_POSITIONAL_IDENTITY, MAX_UPDATE_URL_CHARS, PROTOCOL_VERSION, PluginCall, PluginEvent,
    PositionalData, ProtocolError, ReportedInfo, SettingKind, SettingValue, StartFailure,
    TransmissionMode, read_frame, write_frame,
};
use crate::sandbox::{self, SandboxLimits};
use crate::spawn::{CHANNEL_ARG, Channel, FilePass, Stream};

/// How long an API call waits for Mumcord's answer before it returns
/// `MUMBLE_EC_API_REQUEST_TIMEOUT` (FR-19.55).
const API_TIMEOUT: Duration = Duration::from_secs(1);

/// Most bytes read from a text the plugin reports about itself; Mumcord cuts further.
const MAX_REPORTED_TEXT: usize = 4096;

/// Work for the plugin main thread.
enum Task {
    Host(HostMessage),
    /// An API call from one of the plugin's own threads, which waits on `reply` until
    /// `deadline`.
    Api {
        request: ApiRequest,
        deadline: Instant,
        reply: SyncSender<Result<ApiResponse, ErrorCode>>,
    },
}

/// Memory handed to the plugin through an API function until it calls `freeMemory`.
#[allow(dead_code, reason = "the fields only keep the memory alive")]
enum Allocation {
    Text(CString),
    Users(Box<[UserId]>),
    Channels(Box<[ChannelId]>),
}

/// The helper's connection to Mumcord. Global because the API functions are plain C
/// functions without a context argument.
struct Host {
    writer: Mutex<Stream>,
    main_thread: ThreadId,
    tasks: Sender<Task>,
    /// Answers to API requests; only the main thread waits here.
    answers: Mutex<Receiver<(u64, ApiResponse)>>,
    next_request: AtomicU64,
    plugin_id: AtomicU32,
    /// True from just before `mumble_registerAPIFunctions` until `mumble_shutdown` returned;
    /// outside of that every API function answers with an error (FR-19.27).
    active: AtomicBool,
    allocations: Mutex<HashMap<usize, Allocation>>,
    /// What the sandbox blocks, if the helper restricted itself before the plugin was loaded.
    sandbox: Option<SandboxLimits>,
    /// Where the audio exchange file arrives open (#981).
    files: FilePass,
}

static HOST: OnceLock<Host> = OnceLock::new();

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes the coverage counters of a measured test run, which `_exit` would otherwise lose.
/// Without `--cfg coverage` (every normal build) this does nothing.
///
/// Mumcord may end the helper while it writes them (it kills a helper as soon as it is done
/// with it), and a half-written `.profraw` file breaks the merge of every file of the run. So
/// the counters go to a file of the helper's own under another name first and are renamed to
/// `.profraw` only once complete.
#[allow(unexpected_cfgs)]
fn flush_coverage() {
    #[cfg(coverage)]
    {
        unsafe extern "C" {
            fn __llvm_profile_set_filename(name: *const std::ffi::c_char);
            fn __llvm_profile_write_file() -> i32;
        }
        let Some(pattern) = std::env::var_os("LLVM_PROFILE_FILE") else {
            return;
        };
        let dir = std::path::Path::new(&pattern)
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default();
        let name = format!("mumcord-plugin-host-{}", std::process::id());
        let partial = dir.join(format!("{name}.partial"));
        let Ok(partial_name) = std::ffi::CString::new(partial.as_os_str().as_encoded_bytes())
        else {
            return;
        };
        // SAFETY: the profiler runtime is linked into every build made with `--cfg coverage`;
        // it copies the name before this returns.
        let written = unsafe {
            __llvm_profile_set_filename(partial_name.as_ptr());
            __llvm_profile_write_file()
        };
        if written == 0 {
            let _ = std::fs::rename(&partial, dir.join(format!("{name}.profraw")));
        }
    }
}

/// Ends the helper at once, without running the plugin's exit handlers: they could hang, and
/// the helper must be gone when Mumcord is.
#[cfg(unix)]
fn hard_exit(code: i32) -> ! {
    flush_coverage();
    // SAFETY: `_exit` only ends the process.
    unsafe { libc::_exit(code) }
}

/// Ends the helper at once, without running the plugin's exit handlers: they could hang, and
/// the helper must be gone when Mumcord is.
#[cfg(windows)]
fn hard_exit(code: i32) -> ! {
    flush_coverage();
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    // SAFETY: ends the own process; the handle is the pseudo handle of this process.
    unsafe { TerminateProcess(GetCurrentProcess(), code.cast_unsigned()) };
    // Only reached if ending the process failed.
    std::process::abort()
}

impl Host {
    /// Sends a message to Mumcord. Without the channel the helper has no purpose.
    fn send(&self, message: &HelperMessage) {
        if write_frame(&mut *lock(&self.writer), message).is_err() {
            hard_exit(1);
        }
    }

    /// Asks Mumcord and waits for the answer. Main thread only.
    fn round_trip(&self, request: ApiRequest) -> Result<ApiResponse, ErrorCode> {
        let id = self.next_request.fetch_add(1, Ordering::Relaxed);
        let answers = lock(&self.answers);
        self.send(&HelperMessage::ApiRequest { id, request });
        let deadline = Instant::now() + API_TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match answers.recv_timeout(left) {
                Ok((answered, response)) if answered == id => return Ok(response),
                // The late answer to a request that already timed out.
                Ok(_) => {}
                Err(_) => return Err(abi::EC_API_REQUEST_TIMEOUT),
            }
        }
    }

    fn keep(&self, address: usize, allocation: Allocation) {
        lock(&self.allocations).insert(address, allocation);
    }
}

/// The host, if `caller` may use the API right now.
fn host_for(caller: PluginId) -> Result<&'static Host, ErrorCode> {
    let host = HOST.get().ok_or(abi::EC_GENERIC_ERROR)?;
    if !host.active.load(Ordering::Acquire) {
        return Err(abi::EC_GENERIC_ERROR);
    }
    if host.plugin_id.load(Ordering::Relaxed) != caller {
        return Err(abi::EC_INVALID_PLUGIN_ID);
    }
    Ok(host)
}

/// One API request, from whatever thread the plugin calls on.
fn ask(caller: PluginId, request: ApiRequest) -> Result<(&'static Host, ApiResponse), ErrorCode> {
    let host = host_for(caller)?;
    let response = if thread::current().id() == host.main_thread {
        host.round_trip(request)?
    } else {
        let (reply, answer) = mpsc::sync_channel(1);
        let task = Task::Api {
            request,
            deadline: Instant::now() + API_TIMEOUT,
            reply,
        };
        host.tasks.send(task).map_err(|_| abi::EC_GENERIC_ERROR)?;
        answer
            .recv_timeout(API_TIMEOUT)
            .map_err(|_| abi::EC_API_REQUEST_TIMEOUT)??
    };
    match response {
        ApiResponse::Error(error) => Err(error.code()),
        response => Ok((host, response)),
    }
}

/// Answers an API function with a plain value. `out` is written only on success (FR-19.33).
fn value<T>(
    caller: PluginId,
    request: ApiRequest,
    out: *mut T,
    pick: impl FnOnce(ApiResponse) -> Option<T>,
) -> ErrorCode {
    if out.is_null() {
        return abi::EC_GENERIC_ERROR;
    }
    match ask(caller, request).map(|(_, response)| pick(response)) {
        Ok(Some(value)) => {
            // SAFETY: the plugin passed a place for the result, as the API demands.
            unsafe { out.write(value) };
            abi::EC_OK
        }
        Ok(None) => abi::EC_INTERNAL_ERROR,
        Err(code) => code,
    }
}

fn boolean(response: ApiResponse) -> Option<bool> {
    match response {
        ApiResponse::Bool(value) => Some(value),
        _ => None,
    }
}

fn user(response: ApiResponse) -> Option<UserId> {
    match response {
        ApiResponse::User(value) => Some(value),
        _ => None,
    }
}

fn channel(response: ApiResponse) -> Option<ChannelId> {
    match response {
        ApiResponse::Channel(value) => Some(value),
        _ => None,
    }
}

/// Answers an API function with a text the plugin must release with `freeMemory`.
fn text(caller: PluginId, request: ApiRequest, out: *mut *const c_char) -> ErrorCode {
    if out.is_null() {
        return abi::EC_GENERIC_ERROR;
    }
    match ask(caller, request) {
        Ok((host, ApiResponse::Text(mut text))) => {
            // A C string ends at the first NUL, so none may be inside.
            text.retain(|c| c != '\0');
            let Ok(text) = CString::new(text) else {
                return abi::EC_INTERNAL_ERROR;
            };
            let pointer = text.as_ptr();
            host.keep(pointer as usize, Allocation::Text(text));
            // SAFETY: the plugin passed a place for the result, as the API demands.
            unsafe { out.write(pointer) };
            abi::EC_OK
        }
        Ok(_) => abi::EC_INTERNAL_ERROR,
        Err(code) => code,
    }
}

/// Answers an API function with an id list the plugin must release with `freeMemory`.
fn list<T: Copy + Default>(
    caller: PluginId,
    request: ApiRequest,
    out: *mut *mut T,
    count: *mut usize,
    pick: impl FnOnce(ApiResponse) -> Option<Vec<T>>,
    wrap: impl FnOnce(Box<[T]>) -> Allocation,
) -> ErrorCode {
    if out.is_null() || count.is_null() {
        return abi::EC_GENERIC_ERROR;
    }
    let (host, mut ids) = match ask(caller, request).map(|(host, r)| (host, pick(r))) {
        Ok((host, Some(ids))) => (host, ids),
        Ok((_, None)) => return abi::EC_INTERNAL_ERROR,
        Err(code) => return code,
    };
    let len = ids.len();
    // An empty list still needs real memory: its address is what `freeMemory` recognises.
    if ids.is_empty() {
        ids.push(T::default());
    }
    let mut ids = ids.into_boxed_slice();
    let pointer = ids.as_mut_ptr();
    host.keep(pointer as usize, wrap(ids));
    // SAFETY: the plugin passed places for both results, as the API demands.
    unsafe {
        out.write(pointer);
        count.write(len);
    }
    abi::EC_OK
}

fn users(response: ApiResponse) -> Option<Vec<UserId>> {
    match response {
        ApiResponse::Users(ids) => Some(ids),
        _ => None,
    }
}

fn channels(response: ApiResponse) -> Option<Vec<ChannelId>> {
    match response {
        ApiResponse::Channels(ids) => Some(ids),
        _ => None,
    }
}

/// A text argument of an API function, cut to what one message may carry.
///
/// # Safety
/// `text` is null or a NUL-terminated string.
unsafe fn text_argument(text: *const c_char) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: see the function contract.
    let bytes = unsafe { CStr::from_ptr(text) }.to_bytes();
    let bytes = &bytes[..bytes.len().min(MAX_HELPER_TEXT)];
    Some(String::from_utf8_lossy(bytes).into_owned())
}

// The 21 functions of phase A (FR-19.32).

unsafe extern "C" fn free_memory(caller: PluginId, pointer: *const c_void) -> ErrorCode {
    let host = match host_for(caller) {
        Ok(host) => host,
        Err(code) => return code,
    };
    match lock(&host.allocations).remove(&(pointer as usize)) {
        Some(_) => abi::EC_OK,
        None => abi::EC_POINTER_NOT_FOUND,
    }
}

unsafe extern "C" fn get_active_server_connection(
    caller: PluginId,
    out: *mut ConnectionId,
) -> ErrorCode {
    value(
        caller,
        ApiRequest::GetActiveServerConnection,
        out,
        |r| match r {
            ApiResponse::Connection(id) => Some(id),
            _ => None,
        },
    )
}

unsafe extern "C" fn is_connection_synchronized(
    caller: PluginId,
    connection: ConnectionId,
    out: *mut bool,
) -> ErrorCode {
    let request = ApiRequest::IsConnectionSynchronized { connection };
    value(caller, request, out, boolean)
}

unsafe extern "C" fn get_local_user_id(
    caller: PluginId,
    connection: ConnectionId,
    out: *mut UserId,
) -> ErrorCode {
    value(caller, ApiRequest::GetLocalUserId { connection }, out, user)
}

unsafe extern "C" fn get_user_name(
    caller: PluginId,
    connection: ConnectionId,
    user: UserId,
    out: *mut *const c_char,
) -> ErrorCode {
    text(caller, ApiRequest::GetUserName { connection, user }, out)
}

unsafe extern "C" fn get_channel_name(
    caller: PluginId,
    connection: ConnectionId,
    channel: ChannelId,
    out: *mut *const c_char,
) -> ErrorCode {
    let request = ApiRequest::GetChannelName {
        connection,
        channel,
    };
    text(caller, request, out)
}

unsafe extern "C" fn get_all_users(
    caller: PluginId,
    connection: ConnectionId,
    out: *mut *mut UserId,
    count: *mut usize,
) -> ErrorCode {
    let request = ApiRequest::GetAllUsers { connection };
    list(caller, request, out, count, users, Allocation::Users)
}

unsafe extern "C" fn get_all_channels(
    caller: PluginId,
    connection: ConnectionId,
    out: *mut *mut ChannelId,
    count: *mut usize,
) -> ErrorCode {
    let request = ApiRequest::GetAllChannels { connection };
    list(caller, request, out, count, channels, Allocation::Channels)
}

unsafe extern "C" fn get_channel_of_user(
    caller: PluginId,
    connection: ConnectionId,
    user: UserId,
    out: *mut ChannelId,
) -> ErrorCode {
    let request = ApiRequest::GetChannelOfUser { connection, user };
    value(caller, request, out, channel)
}

unsafe extern "C" fn get_users_in_channel(
    caller: PluginId,
    connection: ConnectionId,
    channel: ChannelId,
    out: *mut *mut UserId,
    count: *mut usize,
) -> ErrorCode {
    let request = ApiRequest::GetUsersInChannel {
        connection,
        channel,
    };
    list(caller, request, out, count, users, Allocation::Users)
}

unsafe extern "C" fn get_local_user_transmission_mode(
    caller: PluginId,
    out: *mut abi::TransmissionMode,
) -> ErrorCode {
    let request = ApiRequest::GetLocalUserTransmissionMode;
    value(caller, request, out, |r| match r {
        ApiResponse::TransmissionMode(mode) => Some(mode.to_abi()),
        _ => None,
    })
}

unsafe extern "C" fn is_user_locally_muted(
    caller: PluginId,
    connection: ConnectionId,
    user: UserId,
    out: *mut bool,
) -> ErrorCode {
    let request = ApiRequest::IsUserLocallyMuted { connection, user };
    value(caller, request, out, boolean)
}

unsafe extern "C" fn is_local_user_muted(caller: PluginId, out: *mut bool) -> ErrorCode {
    value(caller, ApiRequest::IsLocalUserMuted, out, boolean)
}

unsafe extern "C" fn is_local_user_deafened(caller: PluginId, out: *mut bool) -> ErrorCode {
    value(caller, ApiRequest::IsLocalUserDeafened, out, boolean)
}

unsafe extern "C" fn get_user_hash(
    caller: PluginId,
    connection: ConnectionId,
    user: UserId,
    out: *mut *const c_char,
) -> ErrorCode {
    text(caller, ApiRequest::GetUserHash { connection, user }, out)
}

unsafe extern "C" fn get_server_hash(
    caller: PluginId,
    connection: ConnectionId,
    out: *mut *const c_char,
) -> ErrorCode {
    text(caller, ApiRequest::GetServerHash { connection }, out)
}

unsafe extern "C" fn get_user_comment(
    caller: PluginId,
    connection: ConnectionId,
    user: UserId,
    out: *mut *const c_char,
) -> ErrorCode {
    text(caller, ApiRequest::GetUserComment { connection, user }, out)
}

unsafe extern "C" fn get_channel_description(
    caller: PluginId,
    connection: ConnectionId,
    channel: ChannelId,
    out: *mut *const c_char,
) -> ErrorCode {
    let request = ApiRequest::GetChannelDescription {
        connection,
        channel,
    };
    text(caller, request, out)
}

unsafe extern "C" fn find_user_by_name(
    caller: PluginId,
    connection: ConnectionId,
    name: *const c_char,
    out: *mut UserId,
) -> ErrorCode {
    // SAFETY: the API demands a NUL-terminated name.
    let Some(name) = (unsafe { text_argument(name) }) else {
        return abi::EC_GENERIC_ERROR;
    };
    let request = ApiRequest::FindUserByName { connection, name };
    value(caller, request, out, user)
}

unsafe extern "C" fn find_channel_by_name(
    caller: PluginId,
    connection: ConnectionId,
    name: *const c_char,
    out: *mut ChannelId,
) -> ErrorCode {
    // SAFETY: the API demands a NUL-terminated name.
    let Some(name) = (unsafe { text_argument(name) }) else {
        return abi::EC_GENERIC_ERROR;
    };
    let request = ApiRequest::FindChannelByName { connection, name };
    value(caller, request, out, channel)
}

unsafe extern "C" fn log(caller: PluginId, message: *const c_char) -> ErrorCode {
    let host = match host_for(caller) {
        Ok(host) => host,
        Err(code) => return code,
    };
    // SAFETY: the API demands a NUL-terminated message.
    let Some(line) = (unsafe { text_argument(message) }) else {
        return abi::EC_GENERIC_ERROR;
    };
    // Nothing comes back, so no turn on the main thread is needed.
    host.send(&HelperMessage::Log { line });
    abi::EC_OK
}

// The functions of phase B (FR-19.38 to FR-19.42). Whether the plugin may use them is
// Mumcord's decision; the helper only answers what it can check alone.

/// Answers an API function that carries out an action and returns nothing else.
fn action(caller: PluginId, request: ApiRequest) -> ErrorCode {
    match ask(caller, request) {
        Ok((_, ApiResponse::Ok)) => abi::EC_OK,
        Ok(_) => abi::EC_INTERNAL_ERROR,
        Err(code) => code,
    }
}

unsafe extern "C" fn request_local_user_transmission_mode(
    caller: PluginId,
    mode: abi::TransmissionMode,
) -> ErrorCode {
    if let Err(code) = host_for(caller) {
        return code;
    }
    let Some(mode) = TransmissionMode::from_abi(mode) else {
        return abi::EC_UNKNOWN_TRANSMISSION_MODE;
    };
    action(
        caller,
        ApiRequest::RequestLocalUserTransmissionMode { mode },
    )
}

unsafe extern "C" fn request_user_move(
    caller: PluginId,
    connection: ConnectionId,
    user: UserId,
    channel: ChannelId,
    password: *const c_char,
) -> ErrorCode {
    // SAFETY: the API demands a NUL-terminated password or null for none.
    let password = unsafe { text_argument(password) };
    let request = ApiRequest::RequestUserMove {
        connection,
        user,
        channel,
        password,
    };
    action(caller, request)
}

unsafe extern "C" fn request_microphone_activation_overwrite(
    caller: PluginId,
    activate: bool,
) -> ErrorCode {
    action(
        caller,
        ApiRequest::RequestMicrophoneActivationOverwrite { activate },
    )
}

unsafe extern "C" fn request_local_mute(
    caller: PluginId,
    connection: ConnectionId,
    user: UserId,
    muted: bool,
) -> ErrorCode {
    let request = ApiRequest::RequestLocalMute {
        connection,
        user,
        muted,
    };
    action(caller, request)
}

unsafe extern "C" fn request_local_user_mute(caller: PluginId, muted: bool) -> ErrorCode {
    action(caller, ApiRequest::RequestLocalUserMute { muted })
}

unsafe extern "C" fn request_local_user_deaf(caller: PluginId, deafened: bool) -> ErrorCode {
    action(caller, ApiRequest::RequestLocalUserDeaf { deafened })
}

unsafe extern "C" fn request_set_local_user_comment(
    caller: PluginId,
    connection: ConnectionId,
    comment: *const c_char,
) -> ErrorCode {
    // SAFETY: the API demands a NUL-terminated comment.
    let Some(comment) = (unsafe { text_argument(comment) }) else {
        return abi::EC_GENERIC_ERROR;
    };
    action(
        caller,
        ApiRequest::RequestSetLocalUserComment {
            connection,
            comment,
        },
    )
}

unsafe extern "C" fn get_mumble_setting_bool(
    caller: PluginId,
    key: SettingsKey,
    out: *mut bool,
) -> ErrorCode {
    let request = ApiRequest::GetMumbleSetting {
        key,
        kind: SettingKind::Bool,
    };
    value(caller, request, out, boolean)
}

unsafe extern "C" fn get_mumble_setting_int(
    caller: PluginId,
    key: SettingsKey,
    out: *mut i64,
) -> ErrorCode {
    let request = ApiRequest::GetMumbleSetting {
        key,
        kind: SettingKind::Int,
    };
    value(caller, request, out, |r| match r {
        ApiResponse::Int(value) => Some(value),
        _ => None,
    })
}

unsafe extern "C" fn get_mumble_setting_double(
    caller: PluginId,
    key: SettingsKey,
    out: *mut f64,
) -> ErrorCode {
    let request = ApiRequest::GetMumbleSetting {
        key,
        kind: SettingKind::Double,
    };
    value(caller, request, out, |r| match r {
        ApiResponse::Double(value) => Some(value),
        _ => None,
    })
}

unsafe extern "C" fn get_mumble_setting_string(
    caller: PluginId,
    key: SettingsKey,
    out: *mut *const c_char,
) -> ErrorCode {
    let request = ApiRequest::GetMumbleSetting {
        key,
        kind: SettingKind::String,
    };
    text(caller, request, out)
}

fn set_setting(caller: PluginId, key: SettingsKey, value: SettingValue) -> ErrorCode {
    action(caller, ApiRequest::SetMumbleSetting { key, value })
}

unsafe extern "C" fn set_mumble_setting_bool(
    caller: PluginId,
    key: SettingsKey,
    value: bool,
) -> ErrorCode {
    set_setting(caller, key, SettingValue::Bool(value))
}

unsafe extern "C" fn set_mumble_setting_int(
    caller: PluginId,
    key: SettingsKey,
    value: i64,
) -> ErrorCode {
    set_setting(caller, key, SettingValue::Int(value))
}

unsafe extern "C" fn set_mumble_setting_double(
    caller: PluginId,
    key: SettingsKey,
    value: f64,
) -> ErrorCode {
    // JSON has no way to carry NaN or infinity, and no setting takes them.
    if !value.is_finite() {
        return host_for(caller).err().unwrap_or(abi::EC_GENERIC_ERROR);
    }
    set_setting(caller, key, SettingValue::Double(value))
}

unsafe extern "C" fn set_mumble_setting_string(
    caller: PluginId,
    key: SettingsKey,
    value: *const c_char,
) -> ErrorCode {
    // SAFETY: the API demands a NUL-terminated value.
    let Some(value) = (unsafe { text_argument(value) }) else {
        return abi::EC_GENERIC_ERROR;
    };
    set_setting(caller, key, SettingValue::Text(value))
}

/// `len` values at `pointer`, which may be null if `len` is 0.
///
/// # Safety
/// `pointer` is valid for `len` values unless `len` is 0.
unsafe fn borrowed<'a, T>(pointer: *const T, len: usize) -> &'a [T] {
    if len == 0 {
        &[]
    } else {
        // SAFETY: see the function contract.
        unsafe { std::slice::from_raw_parts(pointer, len) }
    }
}

/// The arguments of `sendData` as one request, or the error code the helper answers itself.
///
/// # Safety
/// Each pointer is null or valid for the length the plugin gives with it; `data_id` is null or
/// NUL-terminated.
unsafe fn data_request(
    connection: ConnectionId,
    users: *const UserId,
    user_count: usize,
    data: *const u8,
    data_length: usize,
    data_id: *const c_char,
) -> Result<ApiRequest, ErrorCode> {
    if data_id.is_null()
        || (users.is_null() && user_count > 0)
        || (data.is_null() && data_length > 0)
    {
        return Err(abi::EC_GENERIC_ERROR);
    }
    if data_length > MAX_DATA_BYTES {
        return Err(abi::EC_DATA_TOO_BIG);
    }
    // SAFETY: see the function contract.
    let data_id = unsafe { CStr::from_ptr(data_id) }.to_bytes();
    if data_id.len() > MAX_DATA_ID_BYTES {
        return Err(abi::EC_DATA_ID_TOO_LONG);
    }
    if user_count > MAX_DATA_USERS {
        return Err(abi::EC_GENERIC_ERROR);
    }
    Ok(ApiRequest::SendData {
        connection,
        // SAFETY: see the function contract.
        users: unsafe { borrowed(users, user_count) }.to_vec(),
        // SAFETY: as above.
        data: unsafe { borrowed(data, data_length) }.to_vec(),
        data_id: String::from_utf8_lossy(data_id).into_owned(),
    })
}

unsafe extern "C" fn send_data(
    caller: PluginId,
    connection: ConnectionId,
    users: *const UserId,
    user_count: usize,
    data: *const u8,
    data_length: usize,
    data_id: *const c_char,
) -> ErrorCode {
    if let Err(code) = host_for(caller) {
        return code;
    }
    // SAFETY: the API demands these pointers with these lengths.
    match unsafe { data_request(connection, users, user_count, data, data_length, data_id) } {
        Ok(request) => action(caller, request),
        Err(code) => code,
    }
}

/// # Safety
/// `path` is null or NUL-terminated.
unsafe fn play_sample(caller: PluginId, path: *const c_char, volume: f32) -> ErrorCode {
    // SAFETY: see the function contract.
    let Some(path) = (unsafe { text_argument(path) }) else {
        return abi::EC_GENERIC_ERROR;
    };
    if !volume.is_finite() {
        return host_for(caller).err().unwrap_or(abi::EC_GENERIC_ERROR);
    }
    action(caller, ApiRequest::PlaySample { path, volume })
}

unsafe extern "C" fn play_sample_v1_0(caller: PluginId, path: *const c_char) -> ErrorCode {
    // SAFETY: the API demands a NUL-terminated path.
    unsafe { play_sample(caller, path, 1.0) }
}

unsafe extern "C" fn play_sample_v1_2(
    caller: PluginId,
    path: *const c_char,
    volume: f32,
) -> ErrorCode {
    // SAFETY: the API demands a NUL-terminated path.
    unsafe { play_sample(caller, path, volume) }
}

extern "C" fn spare() -> ErrorCode {
    abi::EC_GENERIC_ERROR
}

/// A `MumbleAPI` struct followed by spare entries, so a plugin built against a newer 1.x
/// interface with more functions copies error-returning functions instead of reading past
/// the end.
#[repr(C)]
struct ApiTable<PlaySample> {
    api: MumbleApi<PlaySample>,
    spare: [extern "C" fn() -> ErrorCode; abi::API_SLOTS - abi::API_FUNCTION_COUNT],
}

const fn api_table<PlaySample: Copy>(play_sample_fn: PlaySample) -> ApiTable<PlaySample> {
    ApiTable {
        api: MumbleApi {
            free_memory,
            get_active_server_connection,
            is_connection_synchronized,
            get_local_user_id,
            get_user_name,
            get_channel_name,
            get_all_users,
            get_all_channels,
            get_channel_of_user,
            get_users_in_channel,
            get_local_user_transmission_mode,
            is_user_locally_muted,
            is_local_user_muted,
            is_local_user_deafened,
            get_user_hash,
            get_server_hash,
            get_user_comment,
            get_channel_description,
            request_local_user_transmission_mode,
            request_user_move,
            request_microphone_activation_overwrite,
            request_local_mute,
            request_local_user_mute,
            request_local_user_deaf,
            request_set_local_user_comment,
            find_user_by_name,
            find_channel_by_name,
            get_mumble_setting_bool,
            get_mumble_setting_int,
            get_mumble_setting_double,
            get_mumble_setting_string,
            set_mumble_setting_bool,
            set_mumble_setting_int,
            set_mumble_setting_double,
            set_mumble_setting_string,
            send_data,
            log,
            play_sample: play_sample_fn,
        },
        spare: [spare; abi::API_SLOTS - abi::API_FUNCTION_COUNT],
    }
}

static API_V1_0: ApiTable<abi::PlaySampleV1_0Fn> = api_table(play_sample_v1_0);
static API_V1_2: ApiTable<abi::PlaySampleV1_2Fn> = api_table(play_sample_v1_2);

/// The API struct for a plugin of interface `version` (FR-19.26): `playSample` has a volume
/// argument from 1.2.0 on.
fn api_for(version: abi::Version) -> *mut c_void {
    if version.minor >= abi::API_VERSION_1_2.minor {
        (&raw const API_V1_2).cast_mut().cast()
    } else {
        (&raw const API_V1_0).cast_mut().cast()
    }
}

/// An exported function of the plugin, if it has it.
///
/// # Safety
/// `T` is the function's real type.
unsafe fn symbol<T: Copy>(library: &Library, name: &str) -> Option<T> {
    // SAFETY: see the function contract.
    unsafe { library.get::<T>(name.as_bytes()) }
        .ok()
        .map(|symbol| *symbol)
}

/// Copies a text the plugin reports and hands the memory back to the plugin.
///
/// # Safety
/// `wrapper` comes from the plugin `release` belongs to.
unsafe fn reported_text(
    wrapper: StringWrapper,
    release: abi::ReleaseResourceFn,
    max: usize,
) -> String {
    if wrapper.data.is_null() {
        return String::new();
    }
    let len = wrapper.size.min(max);
    // SAFETY: the plugin states `size` readable bytes at `data`.
    let text = unsafe {
        String::from_utf8_lossy(std::slice::from_raw_parts(wrapper.data.cast::<u8>(), len))
            .into_owned()
    };
    if wrapper.needs_releasing {
        // SAFETY: the plugin asked for exactly this call.
        unsafe { release(wrapper.data.cast()) };
    }
    text
}

/// Loads the plugin and takes it through upstream's start order (FR-19.27).
fn start(
    host: &Host,
    path: &Path,
    plugin_id: PluginId,
    deactivate: u32,
) -> Result<(Library, ReportedInfo), StartFailure> {
    let cannot_load = |detail: String| StartFailure::CannotLoad { detail };
    // SAFETY: loading runs the library's initialisers. That is the point of this process: the
    // user approved this file, and whatever it does stays in the helper.
    let library = unsafe { Library::new(path) }.map_err(|e| cannot_load(e.to_string()))?;
    // FreeBSD's capability mode forbids opening by path, so it starts once the library is in;
    // before any function of the plugin runs.
    sandbox::after_load().map_err(|detail| StartFailure::Sandbox { detail })?;
    for name in abi::MANDATORY_FUNCTIONS {
        // SAFETY: the symbol is only looked up, not called.
        if unsafe { symbol::<*const c_void>(&library, name) }.is_none() {
            return Err(cannot_load(format!(
                "not a Mumble plugin: {name} is missing"
            )));
        }
    }
    let missing = || cannot_load("a mandatory function is missing".to_owned());
    // SAFETY: the names and types are those of Mumble's plugin interface (`abi`), and the
    // calls follow its start order on the plugin main thread.
    unsafe {
        let get_api_version: abi::GetVersionFn =
            symbol(&library, symbols::GET_API_VERSION).ok_or_else(missing)?;
        let register: abi::RegisterApiFunctionsFn =
            symbol(&library, symbols::REGISTER_API_FUNCTIONS).ok_or_else(missing)?;
        let init: abi::InitFn = symbol(&library, symbols::INIT).ok_or_else(missing)?;
        let get_name: abi::GetStringFn = symbol(&library, symbols::GET_NAME).ok_or_else(missing)?;
        let release: abi::ReleaseResourceFn =
            symbol(&library, symbols::RELEASE_RESOURCE).ok_or_else(missing)?;

        if let Some(set_info) = symbol::<abi::SetMumbleInfoFn>(&library, symbols::SET_MUMBLE_INFO) {
            set_info(abi::MUMBLE_VERSION, abi::API_VERSION, abi::MIN_API_VERSION);
        }
        let api_version = get_api_version();
        if api_version.major != abi::API_VERSION.major || api_version.minor < 0 {
            return Err(StartFailure::Incompatible {
                api_version: api_version.into(),
            });
        }
        host.plugin_id.store(plugin_id, Ordering::Relaxed);
        host.active.store(true, Ordering::Release);
        register(api_for(api_version));
        let code = init(plugin_id);
        if code != abi::STATUS_OK {
            host.active.store(false, Ordering::Release);
            return Err(StartFailure::InitFailed { code });
        }

        let text = |name: &str| {
            symbol::<abi::GetStringFn>(&library, name)
                .map(|get| reported_text(get(), release, MAX_REPORTED_TEXT))
        };
        let features = symbol::<abi::GetFeaturesFn>(&library, symbols::GET_FEATURES)
            .map_or(abi::FEATURE_NONE, |get| get());
        let info = ReportedInfo {
            api_version: api_version.into(),
            name: reported_text(get_name(), release, MAX_REPORTED_TEXT),
            version: symbol::<abi::GetVersionFn>(&library, symbols::GET_VERSION)
                .map(|get| get().into()),
            author: text(symbols::GET_AUTHOR),
            description: text(symbols::GET_DESCRIPTION),
            features,
        };
        deactivate_features(&library, features & deactivate);
        Ok((library, info))
    }
}

/// Tells the plugin which of its features are switched off (FR-19.28).
fn deactivate_features(library: &Library, features: u32) {
    if features == abi::FEATURE_NONE {
        return;
    }
    // SAFETY: name and type are those of Mumble's plugin interface.
    unsafe {
        if let Some(deactivate) =
            symbol::<abi::DeactivateFeaturesFn>(library, symbols::DEACTIVATE_FEATURES)
        {
            deactivate(features);
        }
    }
}

/// Calls the plugin's function for `event`, if it has one.
fn deliver(library: &Library, event: PluginEvent) {
    // SAFETY: names and types are those of Mumble's plugin interface, and this runs on the
    // plugin main thread.
    unsafe {
        let server = |name: &str, connection| {
            if let Some(f) = symbol::<abi::OnServerEventFn>(library, name) {
                f(connection);
            }
        };
        let on_user = |name: &str, connection, user| {
            if let Some(f) = symbol::<abi::OnUserEventFn>(library, name) {
                f(connection, user);
            }
        };
        let on_channel = |name: &str, connection, channel| {
            if let Some(f) = symbol::<abi::OnChannelEventFn>(library, name) {
                f(connection, channel);
            }
        };
        match event {
            PluginEvent::ServerConnected { connection } => {
                server(symbols::ON_SERVER_CONNECTED, connection);
            }
            PluginEvent::ServerDisconnected { connection } => {
                server(symbols::ON_SERVER_DISCONNECTED, connection);
            }
            PluginEvent::ServerSynchronized { connection } => {
                server(symbols::ON_SERVER_SYNCHRONIZED, connection);
            }
            PluginEvent::ChannelEntered {
                connection,
                user,
                previous_channel,
                new_channel,
            } => {
                if let Some(f) =
                    symbol::<abi::OnChannelEnteredFn>(library, symbols::ON_CHANNEL_ENTERED)
                {
                    // Upstream passes a negative id for "no previous channel".
                    f(
                        connection,
                        user,
                        previous_channel.unwrap_or(-1),
                        new_channel,
                    );
                }
            }
            PluginEvent::ChannelExited {
                connection,
                user,
                channel,
            } => {
                if let Some(f) =
                    symbol::<abi::OnChannelExitedFn>(library, symbols::ON_CHANNEL_EXITED)
                {
                    f(connection, user, channel);
                }
            }
            PluginEvent::UserTalkingStateChanged {
                connection,
                user,
                state,
            } => {
                if let Some(f) = symbol::<abi::OnUserTalkingStateChangedFn>(
                    library,
                    symbols::ON_USER_TALKING_STATE_CHANGED,
                ) {
                    f(connection, user, state.to_abi());
                }
            }
            PluginEvent::UserAdded { connection, user } => {
                on_user(symbols::ON_USER_ADDED, connection, user);
            }
            PluginEvent::UserRemoved { connection, user } => {
                on_user(symbols::ON_USER_REMOVED, connection, user);
            }
            PluginEvent::ChannelAdded {
                connection,
                channel,
            } => on_channel(symbols::ON_CHANNEL_ADDED, connection, channel),
            PluginEvent::ChannelRemoved {
                connection,
                channel,
            } => on_channel(symbols::ON_CHANNEL_REMOVED, connection, channel),
            PluginEvent::ChannelRenamed {
                connection,
                channel,
            } => on_channel(symbols::ON_CHANNEL_RENAMED, connection, channel),
        }
    }
}

/// Makes one plugin call and returns its result, if the call has one. `audio` is the audio
/// thread, if it runs.
fn perform(
    library: &Library,
    call: PluginCall,
    audio: &mut Option<AudioThread>,
) -> Option<CallResult> {
    match call {
        PluginCall::Event(event) => deliver(library, event),
        PluginCall::DeactivateFeatures { features } => deactivate_features(library, features),
        PluginCall::ReceiveData {
            connection,
            sender,
            data,
            data_id,
        } => {
            return Some(CallResult::Handled(receive_data(
                library, connection, sender, &data, data_id,
            )));
        }
        PluginCall::KeyEvent { code, pressed } => {
            // SAFETY: name and type are those of Mumble's plugin interface.
            unsafe {
                if let Some(f) = symbol::<abi::OnKeyEventFn>(library, symbols::ON_KEY_EVENT) {
                    f(code, pressed);
                }
            }
        }
        PluginCall::InitPositional { programs } => return Some(init_positional(library, programs)),
        PluginCall::FetchPositional => {
            return Some(CallResult::Positional(fetch_positional(library)));
        }
        PluginCall::ShutdownPositional => {
            // SAFETY: name and type are those of Mumble's plugin interface.
            unsafe {
                if let Some(f) = symbol::<abi::ShutdownPositionalDataFn>(
                    library,
                    symbols::SHUTDOWN_POSITIONAL_DATA,
                ) {
                    f();
                }
            }
        }
        PluginCall::CheckUpdate => return Some(check_update(library)),
        PluginCall::StartAudio { path, file } => {
            return Some(start_audio(library, &path, file, audio));
        }
        // Waits for the callback that runs right now, if any.
        PluginCall::StopAudio => *audio = None,
    }
    None
}

/// Starts running the plugin's audio callbacks for the shared file at `path`, handed over
/// as `file` on Windows (phase C).
fn start_audio(
    library: &Library,
    path: &Path,
    file: Option<u64>,
    audio: &mut Option<AudioThread>,
) -> CallResult {
    *audio = None;
    let Some(host) = HOST.get() else {
        return CallResult::Audio { lanes: 0 };
    };
    // Mumcord hands the file over open: a sandboxed helper may not open it by path. Taken
    // before anything else, so a file handed over for nothing is closed, not left waiting.
    let file = match host.files.receive(path, file) {
        Ok(file) => file,
        Err(error) => {
            // Only the kind: the error could name the path, which holds the user's name.
            host.send(&HelperMessage::Log {
                line: format!(
                    "Mumcord: the shared audio file did not arrive ({:?}), so the plugin gets no audio",
                    error.kind()
                ),
            });
            return CallResult::Audio { lanes: 0 };
        }
    };
    // SAFETY: names and types are those of Mumble's plugin interface.
    let callbacks = unsafe {
        Callbacks {
            input: symbol(library, symbols::ON_AUDIO_INPUT),
            source: symbol(library, symbols::ON_AUDIO_SOURCE_FETCHED),
            output: symbol(library, symbols::ON_AUDIO_OUTPUT_ABOUT_TO_PLAY),
        }
    };
    let lanes = callbacks.lanes();
    if lanes == 0 {
        return CallResult::Audio { lanes };
    }
    // SAFETY: the library stays loaded while the thread runs: `serve` ends the thread before
    // it lets go of the library.
    match unsafe { AudioThread::start(&file, callbacks) } {
        Ok(thread) => {
            *audio = Some(thread);
            CallResult::Audio { lanes }
        }
        Err(_) => CallResult::Audio { lanes: 0 },
    }
}

/// A C string from Mumcord's text; a NUL inside would end it early, so none stays.
fn c_text(mut text: String) -> CString {
    text.retain(|c| c != '\0');
    CString::new(text).unwrap_or_default()
}

/// Hands plugin data to the plugin; `true` if it says it handled it.
fn receive_data(
    library: &Library,
    connection: ConnectionId,
    sender: UserId,
    data: &[u8],
    data_id: String,
) -> bool {
    let data_id = c_text(data_id);
    // SAFETY: name and type are those of Mumble's plugin interface; data and id stay alive
    // for the call.
    unsafe {
        symbol::<abi::OnReceiveDataFn>(library, symbols::ON_RECEIVE_DATA).is_some_and(|f| {
            f(
                connection,
                sender,
                data.as_ptr(),
                data.len(),
                data_id.as_ptr(),
            )
        })
    }
}

/// Asks the plugin whether one of `programs` is its game.
fn init_positional(library: &Library, programs: Vec<(String, u64)>) -> CallResult {
    let (names, pids): (Vec<CString>, Vec<u64>) = programs
        .into_iter()
        .map(|(name, pid)| (c_text(name), pid))
        .unzip();
    let pointers: Vec<*const c_char> = names.iter().map(|name| name.as_ptr()).collect();
    // SAFETY: names and types are those of Mumble's plugin interface; the arrays have
    // `pointers.len()` entries and outlive the call.
    unsafe {
        let Some(init) =
            symbol::<abi::InitPositionalDataFn>(library, symbols::INIT_POSITIONAL_DATA)
        else {
            return CallResult::PositionalInit {
                code: abi::PDEC_ERROR_PERM,
                context_prefix: None,
            };
        };
        // Upstream takes every answer but "found" and "not now" as "never".
        let code = match init(pointers.as_ptr(), pids.as_ptr(), pointers.len()) {
            code @ (abi::PDEC_OK | abi::PDEC_ERROR_TEMP) => code,
            _ => abi::PDEC_ERROR_PERM,
        };
        let context_prefix = if code == abi::PDEC_OK {
            symbol::<abi::GetStringFn>(library, symbols::GET_POSITIONAL_DATA_CONTEXT_PREFIX)
                .zip(symbol::<abi::ReleaseResourceFn>(
                    library,
                    symbols::RELEASE_RESOURCE,
                ))
                .map(|(get, release)| reported_text(get(), release, MAX_POSITIONAL_CONTEXT))
                .filter(|prefix| !prefix.is_empty())
        } else {
            None
        };
        CallResult::PositionalInit {
            code,
            context_prefix,
        }
    }
}

/// At most `max` bytes of a text the plugin keeps owning; empty for null.
///
/// # Safety
/// `text` is null or NUL-terminated.
unsafe fn borrowed_text(text: *const c_char, max: usize) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: see the function contract.
    let bytes = unsafe { CStr::from_ptr(text) }.to_bytes();
    String::from_utf8_lossy(&bytes[..bytes.len().min(max)]).into_owned()
}

/// One reading of the plugin's positions; `None` if it has none, or none that make sense.
fn fetch_positional(library: &Library) -> Option<PositionalData> {
    // SAFETY: name and type are those of Mumble's plugin interface.
    let fetch =
        unsafe { symbol::<abi::FetchPositionalDataFn>(library, symbols::FETCH_POSITIONAL_DATA) }?;
    let mut vectors = [[0f32; 3]; 6];
    let [ap, ad, aa, cp, cd, ca] = &mut vectors;
    let mut context: *const c_char = std::ptr::null();
    let mut identity: *const c_char = std::ptr::null();
    // SAFETY: three writable floats per vector and two writable text pointers, as upstream
    // hands them over.
    let delivered = unsafe {
        fetch(
            ap.as_mut_ptr(),
            ad.as_mut_ptr(),
            aa.as_mut_ptr(),
            cp.as_mut_ptr(),
            cd.as_mut_ptr(),
            ca.as_mut_ptr(),
            &raw mut context,
            &raw mut identity,
        )
    };
    if !delivered {
        return None;
    }
    let [
        avatar_pos,
        avatar_dir,
        avatar_axis,
        camera_pos,
        camera_dir,
        camera_axis,
    ] = vectors;
    let data = PositionalData {
        avatar_pos,
        avatar_dir,
        avatar_axis,
        camera_pos,
        camera_dir,
        camera_axis,
        // SAFETY: the plugin set them to its own NUL-terminated texts or left them null.
        context: unsafe { borrowed_text(context, MAX_POSITIONAL_CONTEXT) },
        // SAFETY: as above.
        identity: unsafe { borrowed_text(identity, MAX_POSITIONAL_IDENTITY) },
    };
    // JSON cannot carry NaN or infinity; a reading with them is no reading.
    data.is_finite().then_some(data)
}

/// Whether the plugin says an update is available, and where.
fn check_update(library: &Library) -> CallResult {
    // SAFETY: names and types are those of Mumble's plugin interface.
    unsafe {
        let available = symbol::<abi::HasUpdateFn>(library, symbols::HAS_UPDATE)
            .is_some_and(|has_update| has_update());
        let url = if available {
            symbol::<abi::GetStringFn>(library, symbols::GET_UPDATE_DOWNLOAD_URL)
                .zip(symbol::<abi::ReleaseResourceFn>(
                    library,
                    symbols::RELEASE_RESOURCE,
                ))
                .map(|(get, release)| {
                    let url = reported_text(get(), release, MAX_UPDATE_URL_CHARS * 4);
                    url.chars().take(MAX_UPDATE_URL_CHARS).collect::<String>()
                })
                .filter(|url| !url.is_empty())
        } else {
            None
        };
        CallResult::Update { available, url }
    }
}

/// Receives Mumcord's messages for as long as the channel is open.
fn read_messages(mut reader: Stream, host: &Host, answers: &Sender<(u64, ApiResponse)>) -> ! {
    loop {
        let sent = match read_frame::<HostMessage>(&mut reader, MAX_HOST_FRAME) {
            Ok(HostMessage::Ping { nonce }) => {
                host.send(&HelperMessage::Pong { nonce });
                Ok(())
            }
            Ok(HostMessage::ApiAnswer { id, response }) => {
                answers.send((id, response)).map_err(|_| ())
            }
            Ok(message) => host.tasks.send(Task::Host(message)).map_err(|_| ()),
            // Mumcord is gone or closed the channel: so is the helper, whatever the plugin
            // is doing right now.
            Err(ProtocolError::Closed) => hard_exit(0),
            Err(_) => hard_exit(1),
        };
        if sent.is_err() {
            hard_exit(1);
        }
    }
}

/// The plugin main thread: makes every call into the plugin, in order.
fn serve(host: &Host, tasks: &Receiver<Task>) -> i32 {
    let mut plugin: Option<Library> = None;
    // Declared after `plugin`, so it ends before the library is unloaded on every way out.
    let mut audio: Option<AudioThread> = None;
    for task in tasks {
        match task {
            Task::Host(HostMessage::Start {
                protocol,
                library,
                plugin_id,
                deactivate_features,
                ..
            }) => {
                if plugin.is_some() {
                    return 1;
                }
                if protocol != PROTOCOL_VERSION {
                    host.send(&HelperMessage::Failed(StartFailure::CannotLoad {
                        detail: format!(
                            "helper speaks protocol {PROTOCOL_VERSION}, not {protocol}"
                        ),
                    }));
                    return 0;
                }
                match start(host, &library, plugin_id, deactivate_features) {
                    Ok((library, info)) => {
                        plugin = Some(library);
                        host.send(&HelperMessage::Ready {
                            protocol: PROTOCOL_VERSION,
                            info,
                            sandbox: host.sandbox,
                        });
                    }
                    Err(failure) => {
                        host.send(&HelperMessage::Failed(failure));
                        return 0;
                    }
                }
            }
            Task::Host(HostMessage::Call { seq, call }) => {
                let Some(library) = &plugin else { return 1 };
                let result = perform(library, call, &mut audio);
                host.send(&HelperMessage::Done { seq, result });
            }
            Task::Host(HostMessage::Shutdown) => {
                // No audio callback may run during or after `mumble_shutdown`.
                drop(audio.take());
                if let Some(library) = plugin.take() {
                    // SAFETY: name and type are those of Mumble's plugin interface.
                    unsafe {
                        if let Some(shutdown) =
                            symbol::<abi::ShutdownFn>(&library, symbols::SHUTDOWN)
                        {
                            shutdown();
                        }
                    }
                    host.active.store(false, Ordering::Release);
                    // Unloading gives the plugin's own clean-up a chance to run; if it hangs,
                    // Mumcord ends the helper after its grace period.
                    drop(library);
                }
                return 0;
            }
            // The reader keeps pings and answers to itself.
            Task::Host(HostMessage::Ping { .. } | HostMessage::ApiAnswer { .. }) => {}
            Task::Api {
                request,
                deadline,
                reply,
            } => {
                // A caller that gave up is not answered, and Mumcord is not asked for it.
                if Instant::now() < deadline {
                    // The caller may have given up in the meantime; then nobody listens.
                    let _ = reply.try_send(host.round_trip(request));
                }
            }
        }
    }
    1
}

/// Runs the helper with the program's arguments (without the program name) and ends the
/// process. The only argument is `--channel <end of the channel>`.
pub fn run(mut arguments: impl Iterator<Item = String>) -> ! {
    let channel = match (arguments.next().as_deref(), arguments.next()) {
        (Some(CHANNEL_ARG), Some(end)) => Channel::from_arg(&end),
        _ => hard_exit(2),
    };
    let Ok(Channel {
        mut reader,
        mut writer,
        files,
    }) = channel
    else {
        hard_exit(2)
    };
    // Mumcord's first message is the start. A sandbox it asks for is set up here, before the
    // reader thread exists and before anything of the plugin is loaded (#981).
    let first = match read_frame::<HostMessage>(&mut reader, MAX_HOST_FRAME) {
        Ok(message) => message,
        Err(ProtocolError::Closed) => hard_exit(0),
        Err(_) => hard_exit(1),
    };
    let sandbox = match &first {
        HostMessage::Start {
            protocol,
            library,
            sandbox: Some(request),
            ..
        } if *protocol == PROTOCOL_VERSION => {
            match sandbox::enter(*request, library) {
                Ok(limits) => Some(limits),
                Err(detail) => {
                    // Mumcord reads the failure; the helper ends either way.
                    let _ = write_frame(
                        &mut writer,
                        &HelperMessage::Failed(StartFailure::Sandbox { detail }),
                    );
                    hard_exit(0)
                }
            }
        }
        _ => None,
    };
    let (tasks, queue) = mpsc::channel();
    let (answers, answered) = mpsc::channel();
    let host = HOST.get_or_init(|| Host {
        writer: Mutex::new(writer),
        main_thread: thread::current().id(),
        tasks,
        answers: Mutex::new(answered),
        next_request: AtomicU64::new(1),
        plugin_id: AtomicU32::new(0),
        active: AtomicBool::new(false),
        allocations: Mutex::new(HashMap::new()),
        sandbox,
        files,
    });
    if host.tasks.send(Task::Host(first)).is_err() {
        hard_exit(1);
    }
    let spawned = thread::Builder::new()
        .name("channel".to_owned())
        .spawn(move || read_messages(reader, host, &answers));
    if spawned.is_err() {
        hard_exit(1);
    }
    hard_exit(serve(host, &queue))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without a running plugin (as after `mumble_shutdown`) every function of both tables
    /// answers with an error and leaves its output arguments alone (FR-19.27, FR-19.33).
    #[test]
    fn api_functions_answer_with_an_error_while_no_plugin_is_active() {
        assert!(HOST.get().is_none());
        let api = &API_V1_2.api;
        let mut flag = true;
        let mut id: UserId = 77;
        let mut connection: ConnectionId = 77;
        let mut text: *const c_char = std::ptr::dangling();
        let untouched = text;
        let mut ids: *mut UserId = std::ptr::dangling_mut();
        let mut count = 77usize;
        // SAFETY: every pointer is a valid place for a result.
        unsafe {
            let codes = [
                (api.free_memory)(1, std::ptr::null()),
                (api.get_active_server_connection)(1, &raw mut connection),
                (api.is_connection_synchronized)(1, 1, &raw mut flag),
                (api.get_local_user_id)(1, 1, &raw mut id),
                (api.get_user_name)(1, 1, 1, &raw mut text),
                (api.get_all_users)(1, 1, &raw mut ids, &raw mut count),
                (api.is_local_user_muted)(1, &raw mut flag),
                (api.find_user_by_name)(1, 1, c"x".as_ptr(), &raw mut id),
                (api.log)(1, c"x".as_ptr()),
                (api.get_mumble_setting_bool)(1, abi::SK_AUDIO_INPUT_VOICE_HOLD, &raw mut flag),
                (api.request_local_user_mute)(1, true),
                (api.play_sample)(1, c"x".as_ptr(), 1.0),
                (API_V1_0.api.play_sample)(1, c"x".as_ptr()),
            ];
            assert_eq!(codes, [abi::EC_GENERIC_ERROR; 13]);
        }
        assert!(flag);
        assert_eq!((id, connection, count), (77, 77, 77));
        assert_eq!(text, untouched);
        assert_eq!(ids, std::ptr::dangling_mut());
    }

    #[test]
    fn the_api_table_matches_the_reported_interface_version() {
        let version = |minor| abi::Version {
            major: 1,
            minor,
            patch: 0,
        };
        let v1_0: *mut c_void = (&raw const API_V1_0).cast_mut().cast();
        let v1_2: *mut c_void = (&raw const API_V1_2).cast_mut().cast();
        assert_eq!(api_for(version(0)), v1_0);
        assert_eq!(api_for(version(1)), v1_0);
        assert_eq!(api_for(version(2)), v1_2);
        // A newer 1.x minor than Mumcord knows gets the 1.2 table (FR-19.26).
        assert_eq!(api_for(version(9)), v1_2);
        assert_eq!(
            size_of::<ApiTable<abi::PlaySampleV1_2Fn>>(),
            abi::API_SLOTS * size_of::<usize>()
        );
    }

    /// The tables are built at compile time; building one at run time shows what they hold.
    #[test]
    fn spare_slots_answer_with_a_generic_error() {
        let table = api_table(play_sample_v1_0 as abi::PlaySampleV1_0Fn);
        assert_eq!(table.spare.len(), abi::API_SLOTS - abi::API_FUNCTION_COUNT);
        assert!(
            table
                .spare
                .iter()
                .all(|slot| slot() == abi::EC_GENERIC_ERROR)
        );
    }
}
