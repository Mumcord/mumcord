//! A Mumble game plugin for tests (AC-1.32, spec 19 section 16.9): implements the plugin's side
//! of the C interface and "finds its game" when a program with the configured name runs, then
//! returns fixed positions.
//!
//! The plugin runs in Mumcord's helper process, whose environment is an allow-list, so it reads
//! its settings from a file next to its library: `<library file name>.conf`, for example
//! `libtest_plugin.so.conf`, with one `key=value` per line:
//! - `game`: the program it looks for (without it, it never finds a game);
//! - `name`: the name it reports, "Mumcord Test Game" by default;
//! - `mode`: `normal` (default), `init_fails`, `unsupported` (never finds a game), `api2`
//!   (reports plugin API 2.0.0), `crash_in_fetch` or `hang_in_fetch`;
//! - `load_marker`: a file it writes as soon as the library is loaded, before any function is
//!   called, so a test sees any loading of it.
//!
//! Every copy of the library at another path has a file of its own. The settings are read
//! once, when the library is loaded (Linux and macOS; elsewhere the plugin has none).
//!
//! Built by `cargo test` as `examples/<dll prefix>test_plugin.<dll extension>`.

use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::OnceLock;

use mumcord_mumble_plugins::abi::{
    self, ErrorCode, PDEC_ERROR_PERM, PDEC_ERROR_TEMP, PDEC_OK, PluginId, StringWrapper, Version,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    InitFails,
    Unsupported,
    Api2,
    CrashInFetch,
    HangInFetch,
}

struct Config {
    mode: Mode,
    name: CString,
    game: Option<CString>,
}

static CONFIG: OnceLock<Config> = OnceLock::new();

fn config() -> &'static Config {
    CONFIG.get_or_init(load_config)
}

fn load_config() -> Config {
    let mut config = Config {
        mode: Mode::Normal,
        name: c"Mumcord Test Game".to_owned(),
        game: None,
    };
    let Some(text) = own_path().and_then(|path| {
        let mut file = path.into_os_string();
        file.push(".conf");
        std::fs::read_to_string(file).ok()
    }) else {
        return config;
    };
    for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
        let value = value.trim();
        match key.trim() {
            "game" => config.game = CString::new(value).ok(),
            "name" => {
                if let Ok(name) = CString::new(value) {
                    config.name = name;
                }
            }
            "mode" => {
                config.mode = match value {
                    "init_fails" => Mode::InitFails,
                    "unsupported" => Mode::Unsupported,
                    "api2" => Mode::Api2,
                    "crash_in_fetch" => Mode::CrashInFetch,
                    "hang_in_fetch" => Mode::HangInFetch,
                    _ => Mode::Normal,
                }
            }
            "load_marker" => {
                // Whoever loaded the library: its process id.
                let _ = std::fs::write(value, std::process::id().to_string());
            }
            _ => {}
        }
    }
    config
}

/// The path of this library, found through the address of one of its functions.
#[cfg(unix)]
fn own_path() -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut info = std::mem::MaybeUninit::<libc::Dl_info>::uninit();
    // SAFETY: the address of a function of this library and a writable `Dl_info`.
    let found = unsafe { libc::dladdr(mumble_init as *const c_void, info.as_mut_ptr()) };
    if found == 0 {
        return None;
    }
    // SAFETY: `dladdr` filled it in.
    let info = unsafe { info.assume_init() };
    if info.dli_fname.is_null() {
        return None;
    }
    // SAFETY: a NUL-terminated path owned by the loader.
    let path = unsafe { CStr::from_ptr(info.dli_fname) };
    Some(std::ffi::OsStr::from_bytes(path.to_bytes()).into())
}

#[cfg(not(unix))]
fn own_path() -> Option<std::path::PathBuf> {
    None
}

/// Reads the settings, and writes the load marker, the moment the library is loaded.
#[cfg(any(target_os = "linux", target_os = "macos"))]
extern "C" fn on_load() {
    config();
}

#[cfg(target_os = "linux")]
#[used]
#[unsafe(link_section = ".init_array")]
static ON_LOAD: extern "C" fn() = on_load;

#[cfg(target_os = "macos")]
#[used]
#[unsafe(link_section = "__DATA,__mod_init_func")]
static ON_LOAD: extern "C" fn() = on_load;

#[unsafe(no_mangle)]
pub extern "C" fn mumble_init(_id: PluginId) -> ErrorCode {
    if config().mode == Mode::InitFails {
        abi::EC_GENERIC_ERROR
    } else {
        abi::STATUS_OK
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_shutdown() {}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_getName() -> StringWrapper {
    let name = &config().name;
    StringWrapper {
        data: name.as_ptr(),
        size: name.as_bytes().len(),
        needs_releasing: false,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_getAPIVersion() -> Version {
    if config().mode == Mode::Api2 {
        Version {
            major: 2,
            minor: 0,
            patch: 0,
        }
    } else {
        abi::MIN_API_VERSION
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

#[unsafe(no_mangle)]
pub extern "C" fn mumble_getFeatures() -> u32 {
    abi::FEATURE_POSITIONAL
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_registerAPIFunctions(_api: *mut c_void) {}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_releaseResource(_pointer: *const c_void) {}

/// # Safety
/// `names` and `pids` have `count` entries; the names are NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mumble_initPositionalData(
    names: *const *const c_char,
    pids: *const u64,
    count: usize,
) -> u8 {
    let config = config();
    if config.mode == Mode::Unsupported {
        return PDEC_ERROR_PERM;
    }
    let Some(game) = config.game.as_deref() else {
        return PDEC_ERROR_TEMP;
    };
    if count == 0 || names.is_null() || pids.is_null() {
        return PDEC_ERROR_TEMP;
    }
    // SAFETY: see the function contract.
    let names = unsafe { std::slice::from_raw_parts(names, count) };
    // SAFETY: as above.
    let found = names.iter().any(|&n| unsafe { CStr::from_ptr(n) } == game);
    if found { PDEC_OK } else { PDEC_ERROR_TEMP }
}

fn write(out: *mut f32, v: [f32; 3]) {
    // SAFETY: the host passes three writable floats per vector.
    unsafe { std::ptr::copy_nonoverlapping(v.as_ptr(), out, 3) };
}

/// # Safety
/// Six writable three-float vectors and two writable string pointers.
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
    match config().mode {
        Mode::CrashInFetch => std::process::abort(),
        Mode::HangInFetch => loop {
            std::thread::sleep(std::time::Duration::from_secs(60));
        },
        _ => {}
    }
    write(avatar_pos, [1.0, 2.0, 3.0]);
    write(avatar_dir, [0.0, 0.0, 1.0]);
    write(avatar_axis, [0.0, 1.0, 0.0]);
    write(camera_pos, [1.0, 3.5, 2.0]);
    write(camera_dir, [1.0, 0.0, 0.0]);
    write(camera_axis, [0.0, 1.0, 0.0]);
    // SAFETY: writable out-pointers; the strings are static.
    unsafe {
        *context = c"test-context".as_ptr();
        *identity = c"tester".as_ptr();
    }
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_shutdownPositionalData() {}
