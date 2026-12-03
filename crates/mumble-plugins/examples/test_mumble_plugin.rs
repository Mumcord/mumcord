//! A third-party Mumble plugin for tests (spec 19, section 10.1): implements the plugin's
//! side of the C interface, writes every call it sees to a result file and, once the server
//! is synchronised, calls the Mumble API and writes down the answers.
//!
//! The helper process is its host, so tests steer it through the environment:
//! `MUMCORD_TEST_MUMBLE_PLUGIN_RESULT` names the result file (one line per observation) and
//! `MUMCORD_TEST_MUMBLE_PLUGIN_MODE` the behaviour (see the `MODE_*` constants).
//!
//! Built by `cargo test` as `examples/<dll prefix>test_mumble_plugin.<dll extension>`.

use std::ffi::{CStr, CString, c_char, c_void};
use std::fmt::Display;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use mumcord_mumble_plugins::abi::{
    self, ChannelId, ConnectionId, ErrorCode, MumbleApiV1_2, PluginId, StringWrapper, TalkingState,
    UserId, Version,
};

/// Aborts the process inside `mumble_onUserAdded`, but only for a user added after
/// `mumble_onServerSynchronized`. Upstream calls `mumble_onUserAdded` for everyone already on
/// the server while the local user connects, the local user included; aborting there would end
/// the plugin at every connect instead of "when the second client joins" (AC-19.9).
const MODE_CRASH: &str = "crash";
/// Never returns from `mumble_onChannelEntered`.
const MODE_HANG: &str = "hang";
/// `mumble_init` fails.
const MODE_INIT_FAILS: &str = "init_fails";
/// Reports plugin interface 2.0.0.
const MODE_API_2: &str = "api2";
/// Reports a long name full of HTML.
const MODE_HTML_NAME: &str = "html_name";
/// Writes [`FLOOD_LINES`] log lines inside `mumble_onServerConnected`.
const MODE_LOG_FLOOD: &str = "log_flood";

const FLOOD_LINES: u32 = 1000;

/// The connection the API is asked about; the tests' answers are written for it.
const CONNECTION: ConnectionId = 1;

static API: Mutex<Option<MumbleApiV1_2>> = Mutex::new(None);
static ID: AtomicU32 = AtomicU32::new(0);
static RESULT: Mutex<()> = Mutex::new(());
/// Set between `mumble_onServerSynchronized` and `mumble_onServerDisconnected`.
static SYNCHRONIZED: AtomicBool = AtomicBool::new(false);

fn mode_is(mode: &str) -> bool {
    std::env::var("MUMCORD_TEST_MUMBLE_PLUGIN_MODE").is_ok_and(|m| m == mode)
}

/// Appends one line to the result file. Opened per line, so the lines written before a crash
/// are on disk.
fn record(line: impl Display) {
    let _one_at_a_time = RESULT.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(path) = std::env::var_os("MUMCORD_TEST_MUMBLE_PLUGIN_RESULT") else {
        return;
    };
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path);
    if let Ok(mut file) = file {
        // A test that cannot read its lines fails on its own.
        let _ = writeln!(file, "{line}");
    }
}

fn api() -> MumbleApiV1_2 {
    API.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .expect("the API functions are registered before any use")
}

fn id() -> PluginId {
    ID.load(Ordering::Relaxed)
}

fn version(v: Version) -> String {
    format!("{}.{}.{}", v.major, v.minor, v.patch)
}

fn fixed(text: &'static CStr) -> StringWrapper {
    StringWrapper {
        data: text.as_ptr(),
        size: text.to_bytes().len(),
        needs_releasing: false,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_setMumbleInfo(mumble: Version, api: Version, minimum: Version) {
    record(format_args!(
        "call setMumbleInfo {} {} {}",
        version(mumble),
        version(api),
        version(minimum)
    ));
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_getAPIVersion() -> Version {
    record("call getAPIVersion");
    if mode_is(MODE_API_2) {
        Version {
            major: 2,
            minor: 0,
            patch: 0,
        }
    } else {
        abi::API_VERSION_1_2
    }
}

/// # Safety
/// `api` points to a `MumbleAPI_v_1_2_x` struct.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mumble_registerAPIFunctions(api: *mut c_void) {
    record("call registerAPIFunctions");
    // SAFETY: see the function contract; plugins copy the struct.
    let api = unsafe { api.cast::<MumbleApiV1_2>().read() };
    *API.lock().unwrap_or_else(PoisonError::into_inner) = Some(api);
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_init(id: PluginId) -> ErrorCode {
    record(format_args!("call init {id}"));
    ID.store(id, Ordering::Relaxed);
    if mode_is(MODE_INIT_FAILS) {
        abi::EC_GENERIC_ERROR
    } else {
        abi::STATUS_OK
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_shutdown() {
    record("call shutdown");
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_getName() -> StringWrapper {
    if mode_is(MODE_HTML_NAME) {
        fixed(
            c"<img src=x onerror=alert(1)><b>Evil</b>\n<a href=\"https://example.invalid\">AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA</a>",
        )
    } else {
        fixed(c"Mumcord Test Plugin")
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_getVersion() -> Version {
    Version {
        major: 1,
        minor: 2,
        patch: 3,
    }
}

/// The author is handed out as memory the host must give back.
#[unsafe(no_mangle)]
pub extern "C" fn mumble_getAuthor() -> StringWrapper {
    let author = c"Mumcord tests".to_owned();
    let size = author.as_bytes().len();
    StringWrapper {
        data: author.into_raw(),
        size,
        needs_releasing: true,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_getDescription() -> StringWrapper {
    fixed(c"Records what the host does")
}

/// # Safety
/// `pointer` is the author text handed out by `mumble_getAuthor`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mumble_releaseResource(pointer: *const c_void) {
    record("call releaseResource");
    // SAFETY: see the function contract; the text came from `CString::into_raw`.
    drop(unsafe { CString::from_raw(pointer.cast_mut().cast()) });
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_getFeatures() -> u32 {
    record("call getFeatures");
    abi::FEATURE_POSITIONAL | abi::FEATURE_AUDIO
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_deactivateFeatures(features: u32) -> u32 {
    record(format_args!("call deactivateFeatures {features}"));
    abi::FEATURE_NONE
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_onServerConnected(connection: ConnectionId) {
    record(format_args!("event onServerConnected {connection}"));
    if mode_is(MODE_LOG_FLOOD) {
        let api = api();
        for _ in 0..FLOOD_LINES {
            // SAFETY: the text is NUL-terminated.
            unsafe { (api.log)(id(), c"flood".as_ptr()) };
        }
        record("flood done");
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_onServerDisconnected(connection: ConnectionId) {
    SYNCHRONIZED.store(false, Ordering::SeqCst);
    record(format_args!("event onServerDisconnected {connection}"));
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_onServerSynchronized(connection: ConnectionId) {
    SYNCHRONIZED.store(true, Ordering::SeqCst);
    record(format_args!("event onServerSynchronized {connection}"));
    call_the_api();
    // A call from a thread of the plugin's own takes its turn after this function returned.
    std::thread::spawn(|| {
        let mut muted = true;
        // SAFETY: `muted` is a valid place for the result.
        let code = unsafe { (api().is_local_user_muted)(id(), &raw mut muted) };
        record(format_args!("thread isLocalUserMuted {code} {muted}"));
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_onChannelEntered(
    connection: ConnectionId,
    user: UserId,
    previous: ChannelId,
    new: ChannelId,
) {
    record(format_args!(
        "event onChannelEntered {connection} {user} {previous} {new}"
    ));
    if mode_is(MODE_HANG) {
        loop {
            std::thread::sleep(Duration::from_secs(60));
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_onChannelExited(
    connection: ConnectionId,
    user: UserId,
    channel: ChannelId,
) {
    record(format_args!(
        "event onChannelExited {connection} {user} {channel}"
    ));
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_onUserTalkingStateChanged(
    connection: ConnectionId,
    user: UserId,
    state: TalkingState,
) {
    record(format_args!(
        "event onUserTalkingStateChanged {connection} {user} {state}"
    ));
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_onUserAdded(connection: ConnectionId, user: UserId) {
    record(format_args!("event onUserAdded {connection} {user}"));
    if mode_is(MODE_CRASH) && SYNCHRONIZED.load(Ordering::SeqCst) {
        std::process::abort();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_onUserRemoved(connection: ConnectionId, user: UserId) {
    record(format_args!("event onUserRemoved {connection} {user}"));
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_onChannelAdded(connection: ConnectionId, channel: ChannelId) {
    record(format_args!("event onChannelAdded {connection} {channel}"));
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_onChannelRemoved(connection: ConnectionId, channel: ChannelId) {
    record(format_args!(
        "event onChannelRemoved {connection} {channel}"
    ));
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_onChannelRenamed(connection: ConnectionId, channel: ChannelId) {
    record(format_args!(
        "event onChannelRenamed {connection} {channel}"
    ));
}

/// Records `api <name> <error code> <value>`; the value is `-` unless the call succeeded.
fn answer(name: &str, code: ErrorCode, value: impl Display) {
    if code == abi::EC_OK {
        record(format_args!("api {name} {code} {value}"));
    } else {
        record(format_args!("api {name} {code} -"));
    }
}

/// Calls an API function that returns a text and gives the memory back.
fn text(name: &str, call: impl FnOnce(*mut *const c_char) -> ErrorCode) {
    let mut out: *const c_char = std::ptr::null();
    let code = call(&raw mut out);
    if code == abi::EC_OK {
        // SAFETY: on success the host stored a NUL-terminated text.
        let value = unsafe { CStr::from_ptr(out) }
            .to_string_lossy()
            .into_owned();
        // SAFETY: the text came from the API.
        let freed = unsafe { (api().free_memory)(id(), out.cast()) };
        answer(name, code, format_args!("{value} freed={freed}"));
    } else {
        answer(name, code, "");
    }
}

/// Calls an API function that returns an id list and gives the memory back.
fn ids<T: Display>(name: &str, call: impl FnOnce(*mut *mut T, *mut usize) -> ErrorCode) {
    let mut out: *mut T = std::ptr::null_mut();
    let mut count = 0usize;
    let code = call(&raw mut out, &raw mut count);
    if code == abi::EC_OK {
        // SAFETY: on success the host stored `count` ids at `out`.
        let list = unsafe { std::slice::from_raw_parts(out, count) }
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        // SAFETY: the list came from the API.
        let freed = unsafe { (api().free_memory)(id(), out.cast_const().cast()) };
        answer(name, code, format_args!("[{list}] freed={freed}"));
    } else {
        answer(name, code, "");
    }
}

/// Calls an API function that returns one plain value. The value starts as `initial`, so a
/// function that fails shows whether it wrote to its output argument anyway.
fn plain<T: Display + PartialEq + Copy>(
    name: &str,
    initial: T,
    call: impl FnOnce(*mut T) -> ErrorCode,
) {
    let mut out = initial;
    let code = call(&raw mut out);
    if code == abi::EC_OK {
        answer(name, code, out);
    } else if out == initial {
        answer(name, code, "");
    } else {
        record(format_args!("api {name} {code} WROTE-ON-ERROR"));
    }
}

/// Every function of phase A once, then some of the later phases.
fn call_the_api() {
    let api = api();
    let id = id();
    let c = CONNECTION;
    // SAFETY: every pointer handed over is a valid place for the result or a NUL-terminated
    // text, as the API demands.
    unsafe {
        plain("getActiveServerConnection", -7, |out| {
            (api.get_active_server_connection)(id, out)
        });
        plain("isConnectionSynchronized", false, |out| {
            (api.is_connection_synchronized)(id, c, out)
        });
        plain("getLocalUserID", 0, |out| {
            (api.get_local_user_id)(id, c, out)
        });
        text("getUserName", |out| (api.get_user_name)(id, c, 1, out));
        text("getChannelName", |out| {
            (api.get_channel_name)(id, c, 5, out)
        });
        ids("getAllUsers", |out, count| {
            (api.get_all_users)(id, c, out, count)
        });
        ids("getAllChannels", |out, count| {
            (api.get_all_channels)(id, c, out, count)
        });
        plain("getChannelOfUser", -7, |out| {
            (api.get_channel_of_user)(id, c, 2, out)
        });
        ids("getUsersInChannel", |out, count| {
            (api.get_users_in_channel)(id, c, 5, out, count)
        });
        ids("getUsersInChannel:empty", |out, count| {
            (api.get_users_in_channel)(id, c, 0, out, count)
        });
        plain("getLocalUserTransmissionMode", -7, |out| {
            (api.get_local_user_transmission_mode)(id, out)
        });
        plain("isUserLocallyMuted", false, |out| {
            (api.is_user_locally_muted)(id, c, 2, out)
        });
        plain("isLocalUserMuted", true, |out| {
            (api.is_local_user_muted)(id, out)
        });
        plain("isLocalUserDeafened", false, |out| {
            (api.is_local_user_deafened)(id, out)
        });
        text("getUserHash", |out| (api.get_user_hash)(id, c, 1, out));
        text("getServerHash", |out| (api.get_server_hash)(id, c, out));
        text("getUserComment", |out| {
            (api.get_user_comment)(id, c, 1, out)
        });
        text("getChannelDescription", |out| {
            (api.get_channel_description)(id, c, 5, out)
        });
        plain("findUserByName", 0, |out| {
            (api.find_user_by_name)(id, c, c"Bob".as_ptr(), out)
        });
        plain("findChannelByName", -7, |out| {
            (api.find_channel_by_name)(id, c, c"Nowhere".as_ptr(), out)
        });
        answer(
            "log",
            (api.log)(id, c"hello from the test plugin".as_ptr()),
            "",
        );
        answer(
            "freeMemory:unknown",
            (api.free_memory)(id, c"never handed out".as_ptr().cast()),
            "",
        );
        answer("wrongPluginID", (api.log)(id + 1, c"x".as_ptr()), "");
        // Errors of the host arrive with upstream's codes and without a value.
        plain("getLocalUserID:unknown", 0, |out| {
            (api.get_local_user_id)(id, 99, out)
        });

        // The tests' host takes too long to answer for connection 98.
        plain("getLocalUserID:slow", 0, |out| {
            (api.get_local_user_id)(id, 98, out)
        });

        // Later phases: an error, and nothing written.
        answer(
            "requestLocalUserMute",
            (api.request_local_user_mute)(id, true),
            "",
        );
        answer(
            "requestUserMove",
            (api.request_user_move)(id, c, 1, 5, std::ptr::null()),
            "",
        );
        plain("getMumbleSetting_int", -7i64, |out| {
            (api.get_mumble_setting_int)(id, abi::SK_AUDIO_INPUT_VOICE_HOLD, out)
        });
        answer(
            "sendData",
            (api.send_data)(
                id,
                c,
                [1u32].as_ptr(),
                1,
                b"x".as_ptr(),
                1,
                c"test".as_ptr(),
            ),
            "",
        );
        answer(
            "playSample",
            (api.play_sample)(id, c"/nonexistent.wav".as_ptr(), 1.0),
            "",
        );
    }
}
