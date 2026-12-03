//! A library that is no Mumble plugin: it has only two of the six mandatory functions. The
//! install store tests check that it is refused (FR-19.10); it is never loaded.

use mumcord_mumble_plugins::abi::{EC_OK, ErrorCode, PluginId};

#[unsafe(no_mangle)]
pub extern "C" fn mumble_init(_id: PluginId) -> ErrorCode {
    EC_OK
}

#[unsafe(no_mangle)]
pub extern "C" fn mumble_shutdown() {}
