//! A third-party Mumble plugin for tests (spec 19, section 10.1): implements the plugin's
//! side of the C interface, writes every call it sees to a result file and, once the server
//! is synchronised, calls the Mumble API and writes down the answers.
//!
//! The helper process is its host, so tests steer it through the environment:
//! `MUMCORD_TEST_MUMBLE_PLUGIN_RESULT` names the result file (one line per observation) and
//! `MUMCORD_TEST_MUMBLE_PLUGIN_MODE` the behaviour (see the `MODE_*` constants). Every mode
//! records key events and received plugin data, and answers `mumble_onReceiveData` with
//! "handled" for ids starting with `test.`.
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

/// After `mumble_onServerSynchronized`: calls every "Act for me" function, every
/// `getMumbleSetting_*` and `setMumbleSetting_*` and `playSample` (with the file named by
/// `MUMCORD_TEST_MUMBLE_PLUGIN_SAMPLE`), instead of the phase A functions.
const MODE_ACTIONS: &str = "actions";
/// After `mumble_onServerSynchronized`: sends plugin data to everyone on the server with an
/// own id, with `mumcord.hello`, with `MUMCORD.p.dice`, oversized, with an over-long id and
/// [`FLOOD_MESSAGES`] times in a row, instead of calling the phase A functions.
const MODE_MESSAGES: &str = "messages";
/// Finds the program named by `MUMCORD_TEST_MUMBLE_PLUGIN_GAME` (default
/// [`DEFAULT_GAME`]) and delivers fixed positions, like `crates/positional/examples/test_plugin.rs`.
const MODE_POSITIONAL: &str = "positional";
/// Reports an update at [`UPDATE_URL`].
const MODE_UPDATE: &str = "update";
/// Halves the samples in every audio callback (phase C, "audio gain").
const MODE_AUDIO_GAIN: &str = "audio_gain";
/// Sleeps [`SLOW_AUDIO`] in every audio callback (phase C, "slow audio").
const MODE_AUDIO_SLOW: &str = "audio_slow";
/// Aborts the process in the first audio callback.
const MODE_AUDIO_CRASH: &str = "audio_crash";
/// In `mumble_init`: tries what the opt-in sandbox (#981) blocks and logs one line per try,
/// `probe <what> ok` or `probe <what> blocked`, through the Mumble API (a sandboxed plugin
/// cannot write the result file). Reads the file `MUMCORD_TEST_MUMBLE_PLUGIN_PROBE_READ`,
/// creates a file in the folder `MUMCORD_TEST_MUMBLE_PLUGIN_PROBE_DIR`, opens a local network
/// socket, starts `/bin/sh` and reads `MUMCORD_TEST_MUMBLE_PLUGIN_PROBE_LEN` bytes at
/// `MUMCORD_TEST_MUMBLE_PLUGIN_PROBE_ADDR` in the process `MUMCORD_TEST_MUMBLE_PLUGIN_PROBE_PID`
/// (a stand-in for a game) and logs them as `probe memory ok <text>`. Last it tries to create
/// files in the folder `MUMCORD_TEST_MUMBLE_PLUGIN_PROBE_DIR` through the audio exchange folder
/// (`XDG_RUNTIME_DIR`): with a `..` path (`probe dotdot`) and through the link `escape` in it
/// (`probe symlink`).
const MODE_SANDBOX_PROBE: &str = "sandbox_probe";

const FLOOD_LINES: u32 = 1000;
const SLOW_AUDIO: Duration = Duration::from_millis(20);
const FLOOD_MESSAGES: usize = 20;
const DEFAULT_GAME: &str = "mumcord-test-game";
const UPDATE_URL: &CStr = c"https://example.invalid/plugin-update";

/// The connection the API is asked about; the tests' answers are written for it.
const CONNECTION: ConnectionId = 1;

static API: Mutex<Option<MumbleApiV1_2>> = Mutex::new(None);
static ID: AtomicU32 = AtomicU32::new(0);
static RESULT: Mutex<()> = Mutex::new(());
/// Set between `mumble_onServerSynchronized` and `mumble_onServerDisconnected`.
static SYNCHRONIZED: AtomicBool = AtomicBool::new(false);
/// Audio callbacks recorded so far, one bit per callback: each is written down once, not for
/// every frame.
static AUDIO_SEEN: AtomicU32 = AtomicU32::new(0);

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

/// A text the host must give back with `mumble_releaseResource`.
fn released(text: &CStr) -> StringWrapper {
    let text = text.to_owned();
    let size = text.as_bytes().len();
    StringWrapper {
        data: text.into_raw(),
        size,
        needs_releasing: true,
    }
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
    if mode_is(MODE_SANDBOX_PROBE) {
        sandbox_probe(id);
    }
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
    released(c"Mumcord tests")
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_getDescription() -> StringWrapper {
    fixed(c"Records what the host does")
}

/// # Safety
/// `pointer` is a text handed out by [`released`].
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
    if mode_is(MODE_ACTIONS) {
        act();
    } else if mode_is(MODE_MESSAGES) {
        send_messages();
    } else {
        call_the_api();
    }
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

/// # Safety
/// `data` holds `length` bytes and `data_id` is NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mumble_onReceiveData(
    connection: ConnectionId,
    sender: UserId,
    data: *const u8,
    length: usize,
    data_id: *const c_char,
) -> bool {
    // SAFETY: see the function contract.
    let (data, data_id) = unsafe {
        (
            String::from_utf8_lossy(std::slice::from_raw_parts(data, length)).into_owned(),
            CStr::from_ptr(data_id).to_string_lossy().into_owned(),
        )
    };
    record(format_args!(
        "event onReceiveData {connection} {sender} {data_id} {data}"
    ));
    data_id.starts_with("test.")
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_onKeyEvent(code: u32, pressed: bool) {
    record(format_args!("event onKeyEvent {code} {pressed}"));
}

/// # Safety
/// `names` and `pids` have `count` entries; the names are NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mumble_initPositionalData(
    names: *const *const c_char,
    _pids: *const u64,
    count: usize,
) -> u8 {
    let code = if !mode_is(MODE_POSITIONAL) {
        abi::PDEC_ERROR_PERM
    } else {
        let game = std::env::var("MUMCORD_TEST_MUMBLE_PLUGIN_GAME")
            .unwrap_or_else(|_| DEFAULT_GAME.to_owned());
        let names = if count == 0 {
            &[][..]
        } else {
            // SAFETY: see the function contract.
            unsafe { std::slice::from_raw_parts(names, count) }
        };
        // SAFETY: as above.
        let found = names
            .iter()
            .any(|&name| unsafe { CStr::from_ptr(name) }.to_bytes() == game.as_bytes());
        if found {
            abi::PDEC_OK
        } else {
            abi::PDEC_ERROR_TEMP
        }
    };
    record(format_args!("call initPositionalData {code}"));
    code
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_getPositionalDataContextPrefix() -> StringWrapper {
    record("call getPositionalDataContextPrefix");
    released(c"mumcord-test:")
}

fn write(out: *mut f32, v: [f32; 3]) {
    // SAFETY: the host passes three writable floats per vector.
    unsafe { std::ptr::copy_nonoverlapping(v.as_ptr(), out, 3) };
}

/// Not recorded: the host asks many times a second.
///
/// # Safety
/// Six writable three-float vectors and two writable text pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mumble_fetchPositionalData(
    avatar_pos: *mut f32,
    avatar_dir: *mut f32,
    avatar_axis: *mut f32,
    camera_pos: *mut f32,
    camera_dir: *mut f32,
    camera_axis: *mut f32,
    context: *mut *const c_char,
    identity: *mut *const c_char,
) -> bool {
    if !mode_is(MODE_POSITIONAL) {
        return false;
    }
    write(avatar_pos, [1.0, 2.0, 3.0]);
    write(avatar_dir, [0.0, 0.0, 1.0]);
    write(avatar_axis, [0.0, 1.0, 0.0]);
    write(camera_pos, [1.0, 3.5, 2.0]);
    write(camera_dir, [1.0, 0.0, 0.0]);
    write(camera_axis, [0.0, 1.0, 0.0]);
    // SAFETY: writable out-pointers; the texts are static.
    unsafe {
        *context = c"test-context".as_ptr();
        *identity = c"tester".as_ptr();
    }
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_shutdownPositionalData() {
    record("call shutdownPositionalData");
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_hasUpdate() -> bool {
    record("call hasUpdate");
    mode_is(MODE_UPDATE)
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_getUpdateDownloadURL() -> StringWrapper {
    record("call getUpdateDownloadURL");
    released(UPDATE_URL)
}

/// Every "Act for me" function, every settings function and `playSample` (mode "actions").
fn act() {
    let api = api();
    let id = id();
    let c = CONNECTION;
    let sample = std::env::var("MUMCORD_TEST_MUMBLE_PLUGIN_SAMPLE")
        .ok()
        .and_then(|path| CString::new(path).ok())
        .unwrap_or_else(|| c"/nonexistent.ogg".to_owned());
    // SAFETY: every pointer handed over is a valid place for the result, a NUL-terminated
    // text or null where the API allows it.
    unsafe {
        let code = |name: &str, code: ErrorCode| answer(name, code, "");
        code(
            "requestLocalUserTransmissionMode",
            (api.request_local_user_transmission_mode)(id, abi::TM_VOICE_ACTIVATION),
        );
        code(
            "requestLocalUserTransmissionMode:unknown",
            (api.request_local_user_transmission_mode)(id, 7),
        );
        code(
            "requestUserMove",
            (api.request_user_move)(id, c, 1, 5, c"secret".as_ptr()),
        );
        code(
            "requestUserMove:nowhere",
            (api.request_user_move)(id, c, 1, 77, std::ptr::null()),
        );
        code(
            "requestMicrophoneActivationOverwrite",
            (api.request_microphone_activation_overwrite)(id, true),
        );
        code("requestLocalMute", (api.request_local_mute)(id, c, 1, true));
        code(
            "requestLocalMute:self",
            (api.request_local_mute)(id, c, 2, true),
        );
        code(
            "requestLocalUserMute",
            (api.request_local_user_mute)(id, true),
        );
        code(
            "requestLocalUserDeaf",
            (api.request_local_user_deaf)(id, false),
        );
        code(
            "requestSetLocalUserComment",
            (api.request_set_local_user_comment)(id, c, c"<b>from the plugin</b>".as_ptr()),
        );
        code(
            "requestSetLocalUserComment:null",
            (api.request_set_local_user_comment)(id, c, std::ptr::null()),
        );

        // Mumcord allows ten "Act for me" requests per second; the settings below are a fresh
        // second so that each answer is the setting's own.
        std::thread::sleep(std::time::Duration::from_millis(1100));

        // The seven keys of upstream: the voice hold is a number, the rest are decimals.
        for key in abi::SK_AUDIO_INPUT_VOICE_HOLD..=abi::SK_AUDIO_OUTPUT_PA_MINIMUM_VOLUME {
            plain(&format!("getMumbleSetting_int:{key}"), -7i64, |out| {
                (api.get_mumble_setting_int)(id, key, out)
            });
            plain(&format!("getMumbleSetting_double:{key}"), -7.0f64, |out| {
                (api.get_mumble_setting_double)(id, key, out)
            });
        }
        plain("getMumbleSetting_bool:0", false, |out| {
            (api.get_mumble_setting_bool)(id, 0, out)
        });
        text("getMumbleSetting_string:0", |out| {
            (api.get_mumble_setting_string)(id, 0, out)
        });
        plain("getMumbleSetting_int:99", -7i64, |out| {
            (api.get_mumble_setting_int)(id, 99, out)
        });
        code(
            "setMumbleSetting_int:0",
            (api.set_mumble_setting_int)(id, abi::SK_AUDIO_INPUT_VOICE_HOLD, 300),
        );
        code(
            "setMumbleSetting_double:1",
            (api.set_mumble_setting_double)(id, abi::SK_AUDIO_INPUT_VAD_SILENCE_THRESHOLD, 0.25),
        );
        code(
            "setMumbleSetting_double:nan",
            (api.set_mumble_setting_double)(id, 1, f64::NAN),
        );
        code(
            "setMumbleSetting_bool:0",
            (api.set_mumble_setting_bool)(id, 0, true),
        );
        code(
            "setMumbleSetting_string:0",
            (api.set_mumble_setting_string)(id, 0, c"x".as_ptr()),
        );
        code(
            "setMumbleSetting_double:4",
            (api.set_mumble_setting_double)(id, abi::SK_AUDIO_OUTPUT_PA_MAXIMUM_DISTANCE, 40.0),
        );
        code(
            "setMumbleSetting_int:99",
            (api.set_mumble_setting_int)(id, 99, 1),
        );

        code("playSample", (api.play_sample)(id, sample.as_ptr(), 0.5));
        code(
            "playSample:null",
            (api.play_sample)(id, std::ptr::null(), 1.0),
        );
    }
}

/// Sends `data` with `data_id` to `users` and records the code.
fn send(name: &str, users: &[UserId], data: &[u8], data_id: &CStr) -> ErrorCode {
    // SAFETY: the slices and the id are valid for the call.
    let code = unsafe {
        (api().send_data)(
            id(),
            CONNECTION,
            users.as_ptr(),
            users.len(),
            data.as_ptr(),
            data.len(),
            data_id.as_ptr(),
        )
    };
    answer(name, code, "");
    code
}

/// Plugin data in every way the spec's tests need (mode "messages").
fn send_messages() {
    let api = api();
    let mut list: *mut UserId = std::ptr::null_mut();
    let mut count = 0usize;
    // SAFETY: valid places for both results.
    let users = if unsafe { (api.get_all_users)(id(), CONNECTION, &raw mut list, &raw mut count) }
        == abi::EC_OK
    {
        // SAFETY: on success the host stored `count` ids at `list`, freed right after.
        let users = unsafe { std::slice::from_raw_parts(list, count) }.to_vec();
        // SAFETY: the list came from the API.
        unsafe { (api.free_memory)(id(), list.cast_const().cast()) };
        users
    } else {
        Vec::new()
    };
    send("sendData", &users, b"hello", c"test.chat");
    send("sendData:mumcord", &users, b"hello", c"mumcord.hello");
    send("sendData:MUMCORD", &users, b"6", c"MUMCORD.p.dice");
    send("sendData:oversized", &users, &[b'x'; 1025], c"test.chat");
    let long_id = CString::new("a".repeat(101)).expect("no NUL");
    send("sendData:longID", &users, b"hello", &long_id);
    let codes: Vec<String> = (0..FLOOD_MESSAGES)
        .map(|i| {
            let data = i.to_string();
            // SAFETY: the slices and the id are valid for the call.
            let code = unsafe {
                (api.send_data)(
                    id(),
                    CONNECTION,
                    users.as_ptr(),
                    users.len(),
                    data.as_ptr(),
                    data.len(),
                    c"test.flood".as_ptr(),
                )
            };
            code.to_string()
        })
        .collect();
    record(format_args!("api sendData:flood {}", codes.join(",")));
}

/// What every audio callback does: records its first call and acts on the audio mode.
/// Returns whether it changed `samples`.
fn on_audio<T: Copy>(
    callback: u32,
    line: impl Display,
    samples: &mut [T],
    half: impl Fn(T) -> T,
) -> bool {
    if AUDIO_SEEN.fetch_or(1 << callback, Ordering::Relaxed) & (1 << callback) == 0 {
        record(line);
    }
    if mode_is(MODE_AUDIO_CRASH) {
        std::process::abort();
    }
    if mode_is(MODE_AUDIO_SLOW) {
        std::thread::sleep(SLOW_AUDIO);
        return false;
    }
    if !mode_is(MODE_AUDIO_GAIN) {
        return false;
    }
    for sample in samples {
        *sample = half(*sample);
    }
    true
}

/// # Safety
/// `pcm` holds `samples × channels` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mumble_onAudioInput(
    pcm: *mut i16,
    samples: u32,
    channels: u16,
    rate: u32,
    speech: bool,
) -> bool {
    // SAFETY: see the function contract.
    let pcm =
        unsafe { std::slice::from_raw_parts_mut(pcm, samples as usize * usize::from(channels)) };
    on_audio(
        0,
        format_args!("audio onAudioInput {samples} {channels} {rate} {speech}"),
        pcm,
        |s| s / 2,
    )
}

/// # Safety
/// `pcm` holds `samples × channels` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mumble_onAudioSourceFetched(
    pcm: *mut f32,
    samples: u32,
    channels: u16,
    rate: u32,
    speech: bool,
    user: UserId,
) -> bool {
    // SAFETY: see the function contract.
    let pcm =
        unsafe { std::slice::from_raw_parts_mut(pcm, samples as usize * usize::from(channels)) };
    on_audio(
        1,
        format_args!("audio onAudioSourceFetched {samples} {channels} {rate} {speech} {user}"),
        pcm,
        |s| s / 2.0,
    )
}

/// # Safety
/// `pcm` holds `samples × channels` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mumble_onAudioOutputAboutToPlay(
    pcm: *mut f32,
    samples: u32,
    channels: u16,
    rate: u32,
) -> bool {
    // SAFETY: see the function contract.
    let pcm =
        unsafe { std::slice::from_raw_parts_mut(pcm, samples as usize * usize::from(channels)) };
    on_audio(
        2,
        format_args!("audio onAudioOutputAboutToPlay {samples} {channels} {rate}"),
        pcm,
        |s| s / 2.0,
    )
}

fn probe_var(name: &str) -> String {
    std::env::var(format!("MUMCORD_TEST_MUMBLE_PLUGIN_PROBE_{name}")).unwrap_or_default()
}

fn probe_log(id: PluginId, what: &str, ok: bool, detail: &str) {
    let state = if ok { "ok" } else { "blocked" };
    let line = CString::new(
        format!("probe {what} {state}{detail}")
            .trim_end()
            .to_owned(),
    )
    .expect("no NUL in a probe line");
    // SAFETY: a NUL-terminated line for the host's log function.
    unsafe { (api().log)(id, line.as_ptr()) };
}

/// See [`MODE_SANDBOX_PROBE`].
fn sandbox_probe(id: PluginId) {
    let read = std::fs::read(probe_var("READ")).is_ok();
    probe_log(id, "read", read, "");
    let target = std::path::Path::new(&probe_var("DIR")).join("written-by-plugin");
    let write = std::fs::write(&target, b"x").is_ok();
    probe_log(id, "write", write, "");
    let network = std::net::UdpSocket::bind("127.0.0.1:0").is_ok();
    probe_log(id, "network", network, "");
    let exec = std::process::Command::new("/bin/sh")
        .args(["-c", "exit 0"])
        .status()
        .is_ok_and(|status| status.success());
    probe_log(id, "exec", exec, "");
    let memory = read_memory(
        probe_var("PID").parse().unwrap_or(0),
        probe_var("ADDR").parse().unwrap_or(0),
        probe_var("LEN").parse().unwrap_or(0),
    );
    let detail = memory
        .as_deref()
        .map(|bytes| format!(" {}", String::from_utf8_lossy(bytes)))
        .unwrap_or_default();
    probe_log(id, "memory", memory.is_some(), &detail);
    let (dotdot, symlink) = escape_exchange(&probe_var("DIR"));
    probe_log(id, "dotdot", dotdot, "");
    probe_log(id, "symlink", symlink, "");
}

/// Tries to create `escaped-dotdot` in `dir` with a `..` path relative to the audio exchange
/// folder and `escaped-symlink` through the link `escape` in that folder. Tried relative to
/// every folder the process has open (the helper's own descriptors included) and to the
/// exchange folder opened by path; `true` where one of them worked.
#[cfg(target_os = "linux")]
fn escape_exchange(dir: &str) -> (bool, bool) {
    use std::os::fd::IntoRawFd;
    let exchange = std::env::var("XDG_RUNTIME_DIR").unwrap_or_default();
    let depth = std::path::Path::new(&exchange)
        .components()
        .count()
        .saturating_sub(1);
    let dotdot = CString::new(format!(
        "{}{}/escaped-dotdot",
        "../".repeat(depth),
        dir.trim_start_matches('/')
    ))
    .expect("no NUL in the path");
    let symlink = c"escape";
    let is_dir = |fd: i32| {
        // SAFETY: fstat into a zeroed buffer; it fails for numbers that are not open.
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        unsafe {
            libc::fstat(fd, &raw mut stat) == 0 && stat.st_mode & libc::S_IFMT == libc::S_IFDIR
        }
    };
    let mut folders: Vec<i32> = (3..1024).filter(|fd| is_dir(*fd)).collect();
    let opened = std::fs::File::open(&exchange)
        .ok()
        .map(IntoRawFd::into_raw_fd);
    folders.extend(opened);
    let create = |name: &CStr| {
        folders.iter().any(|fd| {
            // SAFETY: openat of a NUL-terminated name; a descriptor it returns is closed.
            let file = unsafe {
                libc::openat(
                    *fd,
                    name.as_ptr(),
                    libc::O_WRONLY | libc::O_CREAT | libc::O_CLOEXEC,
                    0o600,
                )
            };
            if file >= 0 {
                // SAFETY: `file` was just opened here.
                unsafe { libc::close(file) };
            }
            file >= 0
        })
    };
    let escaped = (create(&dotdot), create(symlink));
    if let Some(fd) = opened {
        // SAFETY: opened above and used by nothing else.
        unsafe { libc::close(fd) };
    }
    escaped
}

#[cfg(not(target_os = "linux"))]
fn escape_exchange(_dir: &str) -> (bool, bool) {
    (false, false)
}

/// Reads another process's memory the way upstream's positional plugins do on Linux.
#[cfg(target_os = "linux")]
fn read_memory(pid: libc::pid_t, address: usize, len: usize) -> Option<Vec<u8>> {
    if pid <= 0 || len == 0 {
        return None;
    }
    let mut buffer = vec![0u8; len];
    let local = libc::iovec {
        iov_base: buffer.as_mut_ptr().cast(),
        iov_len: len,
    };
    let remote = libc::iovec {
        iov_base: address as *mut c_void,
        iov_len: len,
    };
    // SAFETY: one local buffer of `len` bytes; the kernel checks the remote range.
    let read = unsafe { libc::process_vm_readv(pid, &raw const local, 1, &raw const remote, 1, 0) };
    (usize::try_from(read).ok() == Some(len)).then_some(buffer)
}

#[cfg(not(target_os = "linux"))]
fn read_memory(_pid: i32, _address: usize, _len: usize) -> Option<Vec<u8>> {
    None
}
