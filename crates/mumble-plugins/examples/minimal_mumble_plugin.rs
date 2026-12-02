//! A library with the six mandatory plugin functions and one function for every ability the
//! install store derives (FR-19.11). The install store tests inspect it, pack it into bundles
//! and install it; it is never loaded, so the functions only need to exist.
#![allow(non_snake_case)]

use std::ffi::{c_char, c_void};

use mumcord_mumble_plugins::abi::{EC_OK, ErrorCode, PluginId, StringWrapper, Version};

#[unsafe(no_mangle)]
pub extern "C" fn mumble_init(_id: PluginId) -> ErrorCode {
    EC_OK
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_shutdown() {}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_getName() -> StringWrapper {
    const NAME: &str = "Minimal";
    StringWrapper {
        data: NAME.as_ptr().cast(),
        size: NAME.len(),
        needs_releasing: false,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_getAPIVersion() -> Version {
    Version {
        major: 1,
        minor: 0,
        patch: 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_registerAPIFunctions(_api: *mut c_void) {}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_releaseResource(_pointer: *const c_void) {}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_onAudioInput(
    _pcm: *mut i16,
    _sample_count: u32,
    _channel_count: u16,
    _sample_rate: u32,
    _is_speech: bool,
) -> bool {
    false
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_onKeyEvent(_key_code: u32, _was_press: bool) {}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_initPositionalData(
    _program_names: *const *const c_char,
    _program_pids: *const u64,
    _program_count: usize,
) -> u8 {
    // PDEC_ERROR_TEMP: no game is ever found.
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_onReceiveData(
    _connection: i32,
    _sender: u32,
    _data: *const u8,
    _data_length: usize,
    _data_id: *const c_char,
) -> bool {
    false
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_hasUpdate() -> bool {
    false
}

/// Not part of the plugin interface; it must not show up among the plugin's functions.
#[unsafe(no_mangle)]
pub extern "C" fn unrelated_helper() {}
