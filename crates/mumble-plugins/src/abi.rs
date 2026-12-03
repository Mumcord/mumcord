//! The C interface of Mumble plugins, versions 1.0.x (Mumble 1.4) to 1.2.x (Mumble 1.5 and
//! later), declared after upstream's BSD-licensed `plugins/MumblePlugin.h`.
//!
//! The interface has two halves. The **plugin functions** are exported by the plugin with C
//! linkage under the `mumble_` names ([`symbols`]) and called by the host. The **Mumble API**
//! ([`MumbleApi`]) is a table of functions the host hands to the plugin in
//! `mumble_registerAPIFunctions`, for the plugin to call back.
//!
//! Field order, signatures and numeric values must stay exactly as upstream defines them:
//! plugins are compiled against that header.

use std::ffi::{c_char, c_void};

/// `mumble_plugin_id_t`: the number the host assigns to a plugin in `mumble_init`.
pub type PluginId = u32;
/// `mumble_error_t` (a C enum).
pub type ErrorCode = i32;
/// `mumble_connection_t`: names one server connection.
pub type ConnectionId = i32;
/// `mumble_userid_t`: the session id of a user on one connection.
pub type UserId = u32;
/// `mumble_channelid_t`.
pub type ChannelId = i32;
/// `mumble_talking_state_t` (a C enum), one of the `TS_` values.
pub type TalkingState = i32;
/// `mumble_transmission_mode_t` (a C enum), one of the `TM_` values.
pub type TransmissionMode = i32;
/// `mumble_settings_key_t` (a C enum), one of the `SK_` values.
pub type SettingsKey = i32;

/// `MUMBLE_EC_INTERNAL_ERROR`.
pub const EC_INTERNAL_ERROR: ErrorCode = -2;
/// `MUMBLE_EC_GENERIC_ERROR`.
pub const EC_GENERIC_ERROR: ErrorCode = -1;
/// `MUMBLE_EC_OK`.
pub const EC_OK: ErrorCode = 0;
/// `MUMBLE_EC_POINTER_NOT_FOUND`.
pub const EC_POINTER_NOT_FOUND: ErrorCode = 1;
/// `MUMBLE_EC_NO_ACTIVE_CONNECTION`.
pub const EC_NO_ACTIVE_CONNECTION: ErrorCode = 2;
/// `MUMBLE_EC_USER_NOT_FOUND`.
pub const EC_USER_NOT_FOUND: ErrorCode = 3;
/// `MUMBLE_EC_CHANNEL_NOT_FOUND`.
pub const EC_CHANNEL_NOT_FOUND: ErrorCode = 4;
/// `MUMBLE_EC_CONNECTION_NOT_FOUND`.
pub const EC_CONNECTION_NOT_FOUND: ErrorCode = 5;
/// `MUMBLE_EC_UNKNOWN_TRANSMISSION_MODE`.
pub const EC_UNKNOWN_TRANSMISSION_MODE: ErrorCode = 6;
/// `MUMBLE_EC_AUDIO_NOT_AVAILABLE`.
pub const EC_AUDIO_NOT_AVAILABLE: ErrorCode = 7;
/// `MUMBLE_EC_INVALID_SAMPLE`.
pub const EC_INVALID_SAMPLE: ErrorCode = 8;
/// `MUMBLE_EC_INVALID_PLUGIN_ID`.
pub const EC_INVALID_PLUGIN_ID: ErrorCode = 9;
/// `MUMBLE_EC_INVALID_MUTE_TARGET`.
pub const EC_INVALID_MUTE_TARGET: ErrorCode = 10;
/// `MUMBLE_EC_CONNECTION_UNSYNCHRONIZED`.
pub const EC_CONNECTION_UNSYNCHRONIZED: ErrorCode = 11;
/// `MUMBLE_EC_INVALID_API_VERSION`.
pub const EC_INVALID_API_VERSION: ErrorCode = 12;
/// `MUMBLE_EC_UNSYNCHRONIZED_BLOB`.
pub const EC_UNSYNCHRONIZED_BLOB: ErrorCode = 13;
/// `MUMBLE_EC_UNKNOWN_SETTINGS_KEY`.
pub const EC_UNKNOWN_SETTINGS_KEY: ErrorCode = 14;
/// `MUMBLE_EC_WRONG_SETTINGS_TYPE`.
pub const EC_WRONG_SETTINGS_TYPE: ErrorCode = 15;
/// `MUMBLE_EC_SETTING_WAS_REMOVED`.
pub const EC_SETTING_WAS_REMOVED: ErrorCode = 16;
/// `MUMBLE_EC_DATA_TOO_BIG`.
pub const EC_DATA_TOO_BIG: ErrorCode = 17;
/// `MUMBLE_EC_DATA_ID_TOO_LONG`.
pub const EC_DATA_ID_TOO_LONG: ErrorCode = 18;
/// `MUMBLE_EC_API_REQUEST_TIMEOUT`.
pub const EC_API_REQUEST_TIMEOUT: ErrorCode = 19;
/// `MUMBLE_EC_OPERATION_UNSUPPORTED_BY_SERVER`.
pub const EC_OPERATION_UNSUPPORTED_BY_SERVER: ErrorCode = 20;
/// `MUMBLE_STATUS_OK`.
pub const STATUS_OK: ErrorCode = EC_OK;

/// `MUMBLE_FEATURE_NONE`.
pub const FEATURE_NONE: u32 = 0;
/// `MUMBLE_FEATURE_POSITIONAL` in `mumble_getFeatures`: the plugin delivers positions.
pub const FEATURE_POSITIONAL: u32 = 1 << 0;
/// `MUMBLE_FEATURE_AUDIO`: the plugin reads or changes audio.
pub const FEATURE_AUDIO: u32 = 1 << 1;

/// `MUMBLE_TS_INVALID`.
pub const TS_INVALID: TalkingState = -1;
/// `MUMBLE_TS_PASSIVE`: not talking.
pub const TS_PASSIVE: TalkingState = 0;
/// `MUMBLE_TS_TALKING`.
pub const TS_TALKING: TalkingState = 1;
/// `MUMBLE_TS_WHISPERING`.
pub const TS_WHISPERING: TalkingState = 2;
/// `MUMBLE_TS_SHOUTING`.
pub const TS_SHOUTING: TalkingState = 3;
/// `MUMBLE_TS_TALKING_MUTED`: talking while muted.
pub const TS_TALKING_MUTED: TalkingState = 4;

/// `MUMBLE_TM_CONTINOUS` (upstream's spelling): continuous transmission.
pub const TM_CONTINUOUS: TransmissionMode = 0;
/// `MUMBLE_TM_VOICE_ACTIVATION`.
pub const TM_VOICE_ACTIVATION: TransmissionMode = 1;
/// `MUMBLE_TM_PUSH_TO_TALK`.
pub const TM_PUSH_TO_TALK: TransmissionMode = 2;

/// `MUMBLE_PDEC_OK`: the game was found, positions can be fetched.
pub const PDEC_OK: u8 = 0;
/// `MUMBLE_PDEC_ERROR_TEMP`: not now (usually: the game is not running), ask again later.
pub const PDEC_ERROR_TEMP: u8 = 1;
/// `MUMBLE_PDEC_ERROR_PERM`: never on this system; do not ask again.
pub const PDEC_ERROR_PERM: u8 = 2;

/// `MUMBLE_SK_INVALID`.
pub const SK_INVALID: SettingsKey = -1;
/// `MUMBLE_SK_AUDIO_INPUT_VOICE_HOLD`.
pub const SK_AUDIO_INPUT_VOICE_HOLD: SettingsKey = 0;
/// `MUMBLE_SK_AUDIO_INPUT_VAD_SILENCE_THRESHOLD`.
pub const SK_AUDIO_INPUT_VAD_SILENCE_THRESHOLD: SettingsKey = 1;
/// `MUMBLE_SK_AUDIO_INPUT_VAD_SPEECH_THRESHOLD`.
pub const SK_AUDIO_INPUT_VAD_SPEECH_THRESHOLD: SettingsKey = 2;
/// `MUMBLE_SK_AUDIO_OUTPUT_PA_MINIMUM_DISTANCE`.
pub const SK_AUDIO_OUTPUT_PA_MINIMUM_DISTANCE: SettingsKey = 3;
/// `MUMBLE_SK_AUDIO_OUTPUT_PA_MAXIMUM_DISTANCE`.
pub const SK_AUDIO_OUTPUT_PA_MAXIMUM_DISTANCE: SettingsKey = 4;
/// `MUMBLE_SK_AUDIO_OUTPUT_PA_BLOOM`.
pub const SK_AUDIO_OUTPUT_PA_BLOOM: SettingsKey = 5;
/// `MUMBLE_SK_AUDIO_OUTPUT_PA_MINIMUM_VOLUME`.
pub const SK_AUDIO_OUTPUT_PA_MINIMUM_VOLUME: SettingsKey = 6;

/// `mumble_version_t`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: i32,
    pub minor: i32,
    pub patch: i32,
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// The Mumble version Mumcord presents itself as: it implements the plugin interface of
/// Mumble 1.5.
pub const MUMBLE_VERSION: Version = Version {
    major: 1,
    minor: 5,
    patch: 0,
};
/// The plugin API version of Mumble 1.5.
pub const API_VERSION: Version = Version {
    major: 1,
    minor: 2,
    patch: 0,
};
/// The oldest plugin API (Mumble 1.4).
pub const MIN_API_VERSION: Version = Version {
    major: 1,
    minor: 0,
    patch: 0,
};
/// The API version from which `playSample` takes a volume ([`MumbleApiV1_2`]).
pub const API_VERSION_1_2: Version = Version {
    major: 1,
    minor: 2,
    patch: 0,
};
/// `MUMBLE_VERSION_UNKNOWN`.
pub const VERSION_UNKNOWN: Version = Version {
    major: 0,
    minor: 0,
    patch: 0,
};

/// `struct MumbleStringWrapper`: a string owned by the plugin; released with
/// `mumble_releaseResource(data)` when `needs_releasing` is set.
#[repr(C)]
pub struct StringWrapper {
    pub data: *const c_char,
    pub size: usize,
    pub needs_releasing: bool,
}

// The plugin functions, in upstream's order. The first six are mandatory
// ([`MANDATORY_FUNCTIONS`]); a plugin may leave out any of the others.

/// `mumble_init(id)`.
pub type InitFn = unsafe extern "C" fn(PluginId) -> ErrorCode;
/// `mumble_shutdown()`.
pub type ShutdownFn = unsafe extern "C" fn();
/// `mumble_getName()`, `mumble_getAuthor()`, `mumble_getDescription()`,
/// `mumble_getPositionalDataContextPrefix()` and `mumble_getUpdateDownloadURL()`.
pub type GetStringFn = unsafe extern "C" fn() -> StringWrapper;
/// `mumble_getAPIVersion()`, `mumble_getVersion()` and `mumble_getPluginFunctionsVersion()`.
pub type GetVersionFn = unsafe extern "C" fn() -> Version;
/// `mumble_registerAPIFunctions(apiStruct)`: the pointer is a [`MumbleApi`] of the version
/// the plugin reported in `mumble_getAPIVersion`.
pub type RegisterApiFunctionsFn = unsafe extern "C" fn(*mut c_void);
/// `mumble_releaseResource(pointer)`.
pub type ReleaseResourceFn = unsafe extern "C" fn(*const c_void);
/// `mumble_setMumbleInfo(mumbleVersion, mumbleAPIVersion, minimumExpectedAPIVersion)`.
pub type SetMumbleInfoFn = unsafe extern "C" fn(Version, Version, Version);
/// `mumble_getFeatures()`: a set of the `FEATURE_` flags.
pub type GetFeaturesFn = unsafe extern "C" fn() -> u32;
/// `mumble_deactivateFeatures(features)`: returns the flags the plugin could not switch off.
pub type DeactivateFeaturesFn = unsafe extern "C" fn(u32) -> u32;
/// `mumble_initPositionalData(programNames, programPIDs, programCount)`.
pub type InitPositionalDataFn = unsafe extern "C" fn(*const *const c_char, *const u64, usize) -> u8;
/// `mumble_fetchPositionalData(avatarPos, avatarDir, avatarAxis, cameraPos, cameraDir,
/// cameraAxis, context, identity)`: three floats per vector; the strings stay owned by the
/// plugin and valid until its next call.
pub type FetchPositionalDataFn = unsafe extern "C" fn(
    *mut f32,
    *mut f32,
    *mut f32,
    *mut f32,
    *mut f32,
    *mut f32,
    *mut *const c_char,
    *mut *const c_char,
) -> bool;
/// `mumble_shutdownPositionalData()`.
pub type ShutdownPositionalDataFn = unsafe extern "C" fn();
/// `mumble_onServerConnected(connection)`, `mumble_onServerDisconnected(connection)` and
/// `mumble_onServerSynchronized(connection)`.
pub type OnServerEventFn = unsafe extern "C" fn(ConnectionId);
/// `mumble_onChannelEntered(connection, userID, previousChannelID, newChannelID)`.
pub type OnChannelEnteredFn = unsafe extern "C" fn(ConnectionId, UserId, ChannelId, ChannelId);
/// `mumble_onChannelExited(connection, userID, channelID)`.
pub type OnChannelExitedFn = unsafe extern "C" fn(ConnectionId, UserId, ChannelId);
/// `mumble_onUserTalkingStateChanged(connection, userID, talkingState)`.
pub type OnUserTalkingStateChangedFn = unsafe extern "C" fn(ConnectionId, UserId, TalkingState);
/// `mumble_onAudioInput(inputPCM, sampleCount, channelCount, sampleRate, isSpeech)`: returns
/// whether the plugin changed the samples.
pub type OnAudioInputFn = unsafe extern "C" fn(*mut i16, u32, u16, u32, bool) -> bool;
/// `mumble_onAudioSourceFetched(outputPCM, sampleCount, channelCount, sampleRate, isSpeech,
/// userID)`: returns whether the plugin changed the samples.
pub type OnAudioSourceFetchedFn =
    unsafe extern "C" fn(*mut f32, u32, u16, u32, bool, UserId) -> bool;
/// `mumble_onAudioOutputAboutToPlay(outputPCM, sampleCount, channelCount, sampleRate)`:
/// returns whether the plugin changed the samples.
pub type OnAudioOutputAboutToPlayFn = unsafe extern "C" fn(*mut f32, u32, u16, u32) -> bool;
/// `mumble_onReceiveData(connection, sender, data, dataLength, dataID)`: returns whether the
/// plugin handled the data.
pub type OnReceiveDataFn =
    unsafe extern "C" fn(ConnectionId, UserId, *const u8, usize, *const c_char) -> bool;
/// `mumble_onUserAdded(connection, userID)` and `mumble_onUserRemoved(connection, userID)`.
pub type OnUserEventFn = unsafe extern "C" fn(ConnectionId, UserId);
/// `mumble_onChannelAdded(connection, channelID)`, `mumble_onChannelRemoved(connection,
/// channelID)` and `mumble_onChannelRenamed(connection, channelID)`.
pub type OnChannelEventFn = unsafe extern "C" fn(ConnectionId, ChannelId);
/// `mumble_onKeyEvent(keyCode, wasPress)`.
pub type OnKeyEventFn = unsafe extern "C" fn(u32, bool);
/// `mumble_hasUpdate()`.
pub type HasUpdateFn = unsafe extern "C" fn() -> bool;

/// The names under which a plugin exports its functions.
pub mod symbols {
    pub const INIT: &str = "mumble_init";
    pub const SHUTDOWN: &str = "mumble_shutdown";
    pub const GET_NAME: &str = "mumble_getName";
    pub const GET_API_VERSION: &str = "mumble_getAPIVersion";
    pub const REGISTER_API_FUNCTIONS: &str = "mumble_registerAPIFunctions";
    pub const RELEASE_RESOURCE: &str = "mumble_releaseResource";
    pub const SET_MUMBLE_INFO: &str = "mumble_setMumbleInfo";
    pub const GET_VERSION: &str = "mumble_getVersion";
    pub const GET_AUTHOR: &str = "mumble_getAuthor";
    pub const GET_DESCRIPTION: &str = "mumble_getDescription";
    pub const GET_FEATURES: &str = "mumble_getFeatures";
    pub const DEACTIVATE_FEATURES: &str = "mumble_deactivateFeatures";
    pub const INIT_POSITIONAL_DATA: &str = "mumble_initPositionalData";
    pub const FETCH_POSITIONAL_DATA: &str = "mumble_fetchPositionalData";
    pub const SHUTDOWN_POSITIONAL_DATA: &str = "mumble_shutdownPositionalData";
    /// Since plugin functions 1.1.0.
    pub const GET_POSITIONAL_DATA_CONTEXT_PREFIX: &str = "mumble_getPositionalDataContextPrefix";
    pub const ON_SERVER_CONNECTED: &str = "mumble_onServerConnected";
    pub const ON_SERVER_DISCONNECTED: &str = "mumble_onServerDisconnected";
    pub const ON_SERVER_SYNCHRONIZED: &str = "mumble_onServerSynchronized";
    pub const ON_CHANNEL_ENTERED: &str = "mumble_onChannelEntered";
    pub const ON_CHANNEL_EXITED: &str = "mumble_onChannelExited";
    pub const ON_USER_TALKING_STATE_CHANGED: &str = "mumble_onUserTalkingStateChanged";
    pub const ON_AUDIO_INPUT: &str = "mumble_onAudioInput";
    pub const ON_AUDIO_SOURCE_FETCHED: &str = "mumble_onAudioSourceFetched";
    pub const ON_AUDIO_OUTPUT_ABOUT_TO_PLAY: &str = "mumble_onAudioOutputAboutToPlay";
    pub const ON_RECEIVE_DATA: &str = "mumble_onReceiveData";
    pub const ON_USER_ADDED: &str = "mumble_onUserAdded";
    pub const ON_USER_REMOVED: &str = "mumble_onUserRemoved";
    pub const ON_CHANNEL_ADDED: &str = "mumble_onChannelAdded";
    pub const ON_CHANNEL_REMOVED: &str = "mumble_onChannelRemoved";
    pub const ON_CHANNEL_RENAMED: &str = "mumble_onChannelRenamed";
    pub const ON_KEY_EVENT: &str = "mumble_onKeyEvent";
    pub const HAS_UPDATE: &str = "mumble_hasUpdate";
    pub const GET_UPDATE_DOWNLOAD_URL: &str = "mumble_getUpdateDownloadURL";
    /// Not one of the 34 functions a plugin author writes: upstream's header implements it in
    /// every plugin built with it. It reports the version of the plugin functions (1.1.0
    /// today), which is counted separately from the API version.
    pub const GET_PLUGIN_FUNCTIONS_VERSION: &str = "mumble_getPluginFunctionsVersion";
}

/// The functions every plugin must export; a library missing one of them is not a Mumble
/// plugin.
pub const MANDATORY_FUNCTIONS: [&str; 6] = [
    symbols::INIT,
    symbols::SHUTDOWN,
    symbols::GET_NAME,
    symbols::GET_API_VERSION,
    symbols::REGISTER_API_FUNCTIONS,
    symbols::RELEASE_RESOURCE,
];

/// `playSample(callerID, samplePath)` of API 1.0.x and 1.1.x.
pub type PlaySampleV1_0Fn = unsafe extern "C" fn(PluginId, *const c_char) -> ErrorCode;
/// `playSample(callerID, samplePath, volume)` from API 1.2.0.
pub type PlaySampleV1_2Fn = unsafe extern "C" fn(PluginId, *const c_char, f32) -> ErrorCode;

/// `struct MumbleAPI_v_1_x_x`: the Mumble API, 38 functions the plugin calls in the host.
/// Every function takes the caller's plugin id first and returns a `mumble_error_t`; results
/// come back through the trailing pointer arguments, which the host leaves untouched on an
/// error. Memory handed out (strings, id lists) is released with `free_memory`.
///
/// The versions differ only in the type of the last entry, `playSample`
/// ([`MumbleApiV1_0`], [`MumbleApiV1_2`]). The fields carry upstream's names in snake case.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MumbleApi<PlaySample> {
    pub free_memory: unsafe extern "C" fn(PluginId, *const c_void) -> ErrorCode,
    pub get_active_server_connection:
        unsafe extern "C" fn(PluginId, *mut ConnectionId) -> ErrorCode,
    pub is_connection_synchronized:
        unsafe extern "C" fn(PluginId, ConnectionId, *mut bool) -> ErrorCode,
    pub get_local_user_id: unsafe extern "C" fn(PluginId, ConnectionId, *mut UserId) -> ErrorCode,
    pub get_user_name:
        unsafe extern "C" fn(PluginId, ConnectionId, UserId, *mut *const c_char) -> ErrorCode,
    pub get_channel_name:
        unsafe extern "C" fn(PluginId, ConnectionId, ChannelId, *mut *const c_char) -> ErrorCode,
    pub get_all_users:
        unsafe extern "C" fn(PluginId, ConnectionId, *mut *mut UserId, *mut usize) -> ErrorCode,
    pub get_all_channels:
        unsafe extern "C" fn(PluginId, ConnectionId, *mut *mut ChannelId, *mut usize) -> ErrorCode,
    pub get_channel_of_user:
        unsafe extern "C" fn(PluginId, ConnectionId, UserId, *mut ChannelId) -> ErrorCode,
    pub get_users_in_channel: unsafe extern "C" fn(
        PluginId,
        ConnectionId,
        ChannelId,
        *mut *mut UserId,
        *mut usize,
    ) -> ErrorCode,
    pub get_local_user_transmission_mode:
        unsafe extern "C" fn(PluginId, *mut TransmissionMode) -> ErrorCode,
    pub is_user_locally_muted:
        unsafe extern "C" fn(PluginId, ConnectionId, UserId, *mut bool) -> ErrorCode,
    pub is_local_user_muted: unsafe extern "C" fn(PluginId, *mut bool) -> ErrorCode,
    pub is_local_user_deafened: unsafe extern "C" fn(PluginId, *mut bool) -> ErrorCode,
    pub get_user_hash:
        unsafe extern "C" fn(PluginId, ConnectionId, UserId, *mut *const c_char) -> ErrorCode,
    pub get_server_hash:
        unsafe extern "C" fn(PluginId, ConnectionId, *mut *const c_char) -> ErrorCode,
    pub get_user_comment:
        unsafe extern "C" fn(PluginId, ConnectionId, UserId, *mut *const c_char) -> ErrorCode,
    pub get_channel_description:
        unsafe extern "C" fn(PluginId, ConnectionId, ChannelId, *mut *const c_char) -> ErrorCode,
    pub request_local_user_transmission_mode:
        unsafe extern "C" fn(PluginId, TransmissionMode) -> ErrorCode,
    /// The last argument is the channel password, null for none.
    pub request_user_move:
        unsafe extern "C" fn(PluginId, ConnectionId, UserId, ChannelId, *const c_char) -> ErrorCode,
    /// `requestMicrophoneActivationOvewrite` (upstream's spelling).
    pub request_microphone_activation_overwrite: unsafe extern "C" fn(PluginId, bool) -> ErrorCode,
    pub request_local_mute: unsafe extern "C" fn(PluginId, ConnectionId, UserId, bool) -> ErrorCode,
    pub request_local_user_mute: unsafe extern "C" fn(PluginId, bool) -> ErrorCode,
    pub request_local_user_deaf: unsafe extern "C" fn(PluginId, bool) -> ErrorCode,
    pub request_set_local_user_comment:
        unsafe extern "C" fn(PluginId, ConnectionId, *const c_char) -> ErrorCode,
    pub find_user_by_name:
        unsafe extern "C" fn(PluginId, ConnectionId, *const c_char, *mut UserId) -> ErrorCode,
    pub find_channel_by_name:
        unsafe extern "C" fn(PluginId, ConnectionId, *const c_char, *mut ChannelId) -> ErrorCode,
    pub get_mumble_setting_bool:
        unsafe extern "C" fn(PluginId, SettingsKey, *mut bool) -> ErrorCode,
    pub get_mumble_setting_int: unsafe extern "C" fn(PluginId, SettingsKey, *mut i64) -> ErrorCode,
    pub get_mumble_setting_double:
        unsafe extern "C" fn(PluginId, SettingsKey, *mut f64) -> ErrorCode,
    pub get_mumble_setting_string:
        unsafe extern "C" fn(PluginId, SettingsKey, *mut *const c_char) -> ErrorCode,
    pub set_mumble_setting_bool: unsafe extern "C" fn(PluginId, SettingsKey, bool) -> ErrorCode,
    pub set_mumble_setting_int: unsafe extern "C" fn(PluginId, SettingsKey, i64) -> ErrorCode,
    pub set_mumble_setting_double: unsafe extern "C" fn(PluginId, SettingsKey, f64) -> ErrorCode,
    pub set_mumble_setting_string:
        unsafe extern "C" fn(PluginId, SettingsKey, *const c_char) -> ErrorCode,
    /// `sendData(callerID, connection, users, userCount, data, dataLength, dataID)`.
    pub send_data: unsafe extern "C" fn(
        PluginId,
        ConnectionId,
        *const UserId,
        usize,
        *const u8,
        usize,
        *const c_char,
    ) -> ErrorCode,
    pub log: unsafe extern "C" fn(PluginId, *const c_char) -> ErrorCode,
    pub play_sample: PlaySample,
}

/// `struct MumbleAPI_v_1_0_x`, for plugins reporting an API version below 1.2.0.
pub type MumbleApiV1_0 = MumbleApi<PlaySampleV1_0Fn>;
/// `struct MumbleAPI_v_1_2_x`, for plugins reporting API version 1.2.0 or newer.
pub type MumbleApiV1_2 = MumbleApi<PlaySampleV1_2Fn>;

/// Number of functions in the Mumble API of every version so far.
pub const API_FUNCTION_COUNT: usize = 38;

/// Number of entries in [`API_TABLE`]. The `MumbleAPI` structs are tables of
/// [`API_FUNCTION_COUNT`] function pointers; the spare entries keep plugins built against a
/// newer API from reading past the end.
pub const API_SLOTS: usize = 64;

/// What every function of [`API_TABLE`] does: report an error. Every function of the struct
/// returns a `mumble_error_t`, and with the C calling convention the caller cleans up its
/// arguments, so one function that ignores them serves every entry. Game plugins do not need
/// the API (at most they log); an error tells them the information is unavailable, so they
/// never read an out-parameter. Logging is a no-op this way.
extern "C" fn unavailable() -> ErrorCode {
    EC_GENERIC_ERROR
}

/// The `MumbleAPI` the game plugin host hands to `mumble_registerAPIFunctions`: no function
/// is available. Static because it must outlive every plugin.
#[repr(C)]
pub struct ApiTable([extern "C" fn() -> ErrorCode; API_SLOTS]);

pub static API_TABLE: ApiTable = ApiTable([unavailable; API_SLOTS]);

impl ApiTable {
    /// The pointer `mumble_registerAPIFunctions` expects. Plugins copy the struct and never
    /// write to it.
    pub fn as_ptr(&'static self) -> *mut c_void {
        std::ptr::from_ref(self).cast_mut().cast()
    }
}

#[cfg(test)]
mod tests {
    use std::mem::{offset_of, size_of};

    use super::*;

    const POINTER: usize = size_of::<usize>();

    #[test]
    fn every_api_function_reports_an_error() {
        for entry in &API_TABLE.0 {
            assert_eq!(entry(), EC_GENERIC_ERROR);
        }
    }

    #[test]
    fn versions_order_like_mumble() {
        assert!(MIN_API_VERSION < API_VERSION);
        assert_eq!(API_VERSION.to_string(), "1.2.0");
        let version = |major, minor, patch| Version {
            major,
            minor,
            patch,
        };
        assert!(version(1, 0, 9) < version(1, 1, 0));
        assert!(version(1, 1, 5) < API_VERSION_1_2);
        assert!(version(1, 9, 9) < version(2, 0, 0));
        assert!(VERSION_UNKNOWN < MIN_API_VERSION);
        assert!(API_VERSION >= API_VERSION_1_2);
    }

    #[test]
    fn the_api_structs_are_tables_of_38_function_pointers() {
        assert_eq!(size_of::<MumbleApiV1_0>(), API_FUNCTION_COUNT * POINTER);
        assert_eq!(size_of::<MumbleApiV1_2>(), API_FUNCTION_COUNT * POINTER);
        assert!(size_of::<ApiTable>() >= size_of::<MumbleApiV1_2>());
    }

    #[test]
    fn the_api_functions_sit_where_upstream_puts_them() {
        // Sample entries along the struct; a field added, dropped or moved shifts them.
        assert_eq!(offset_of!(MumbleApiV1_2, free_memory), 0);
        assert_eq!(offset_of!(MumbleApiV1_2, get_users_in_channel), 9 * POINTER);
        assert_eq!(
            offset_of!(MumbleApiV1_2, get_channel_description),
            17 * POINTER
        );
        assert_eq!(
            offset_of!(MumbleApiV1_2, request_set_local_user_comment),
            24 * POINTER
        );
        assert_eq!(
            offset_of!(MumbleApiV1_2, find_channel_by_name),
            26 * POINTER
        );
        assert_eq!(
            offset_of!(MumbleApiV1_2, set_mumble_setting_string),
            34 * POINTER
        );
        assert_eq!(offset_of!(MumbleApiV1_2, send_data), 35 * POINTER);
        assert_eq!(offset_of!(MumbleApiV1_2, log), 36 * POINTER);
        assert_eq!(offset_of!(MumbleApiV1_2, play_sample), 37 * POINTER);
        assert_eq!(offset_of!(MumbleApiV1_0, play_sample), 37 * POINTER);
    }

    #[test]
    fn error_codes_have_upstreams_values() {
        assert_eq!(EC_INTERNAL_ERROR, -2);
        assert_eq!(EC_GENERIC_ERROR, -1);
        assert_eq!(STATUS_OK, 0);
        // Upstream numbers the codes after `MUMBLE_EC_OK` by their position in the enum.
        let in_order = [
            EC_OK,
            EC_POINTER_NOT_FOUND,
            EC_NO_ACTIVE_CONNECTION,
            EC_USER_NOT_FOUND,
            EC_CHANNEL_NOT_FOUND,
            EC_CONNECTION_NOT_FOUND,
            EC_UNKNOWN_TRANSMISSION_MODE,
            EC_AUDIO_NOT_AVAILABLE,
            EC_INVALID_SAMPLE,
            EC_INVALID_PLUGIN_ID,
            EC_INVALID_MUTE_TARGET,
            EC_CONNECTION_UNSYNCHRONIZED,
            EC_INVALID_API_VERSION,
            EC_UNSYNCHRONIZED_BLOB,
            EC_UNKNOWN_SETTINGS_KEY,
            EC_WRONG_SETTINGS_TYPE,
            EC_SETTING_WAS_REMOVED,
            EC_DATA_TOO_BIG,
            EC_DATA_ID_TOO_LONG,
            EC_API_REQUEST_TIMEOUT,
            EC_OPERATION_UNSUPPORTED_BY_SERVER,
        ];
        for (position, code) in in_order.into_iter().enumerate() {
            assert_eq!(usize::try_from(code), Ok(position));
        }
    }

    #[test]
    fn enum_values_match_upstream() {
        assert_eq!((FEATURE_NONE, FEATURE_POSITIONAL, FEATURE_AUDIO), (0, 1, 2));
        assert_eq!(
            [
                TS_INVALID,
                TS_PASSIVE,
                TS_TALKING,
                TS_WHISPERING,
                TS_SHOUTING,
                TS_TALKING_MUTED
            ],
            [-1, 0, 1, 2, 3, 4]
        );
        assert_eq!(
            [TM_CONTINUOUS, TM_VOICE_ACTIVATION, TM_PUSH_TO_TALK],
            [0, 1, 2]
        );
        assert_eq!([PDEC_OK, PDEC_ERROR_TEMP, PDEC_ERROR_PERM], [0, 1, 2]);
        assert_eq!((SK_INVALID, SK_AUDIO_INPUT_VOICE_HOLD), (-1, 0));
        assert_eq!(SK_AUDIO_OUTPUT_PA_MINIMUM_VOLUME, 6);
    }

    #[test]
    fn the_mandatory_functions_are_the_first_six_of_the_header() {
        assert_eq!(
            MANDATORY_FUNCTIONS,
            [
                "mumble_init",
                "mumble_shutdown",
                "mumble_getName",
                "mumble_getAPIVersion",
                "mumble_registerAPIFunctions",
                "mumble_releaseResource",
            ]
        );
    }

    #[test]
    fn the_shared_types_have_the_c_layout() {
        assert_eq!(size_of::<Version>(), 12);
        assert_eq!(offset_of!(StringWrapper, size), POINTER);
        assert_eq!(offset_of!(StringWrapper, needs_releasing), 2 * POINTER);
        assert_eq!(size_of::<StringWrapper>(), 3 * POINTER);
    }
}
