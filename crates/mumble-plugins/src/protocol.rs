//! The messages between Mumcord and the helper process of one Mumble plugin.
//!
//! A message is one frame on the private channel: a 4-byte little-endian length followed by
//! that many bytes of JSON. JSON keeps the decoder simple and strict: it checks UTF-8, bounds
//! its own recursion and can never allocate more than the frame it was given. Both sides state
//! [`PROTOCOL_VERSION`] in their first message.
//!
//! Mumcord treats every byte from the helper as untrusted (spec 19, section 8.2): a frame
//! longer than [`MAX_HELPER_FRAME`], a broken frame or an unknown message is a
//! [`ProtocolError`] that ends that plugin.

use std::io::{self, Read, Write};
use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::abi;
use crate::sandbox::{SandboxLimits, SandboxRequest};

/// Version of the message set; helper and Mumcord ship together and must agree.
pub const PROTOCOL_VERSION: u32 = 4;

/// Largest frame Mumcord accepts from a helper. Helper messages carry at most a name to
/// search for or a log line, so anything larger is hostile or broken.
pub const MAX_HELPER_FRAME: usize = 64 * 1024;

/// Largest frame the helper accepts from Mumcord. Answers carry user comments and channel
/// descriptions, which a server may allow to be large.
pub const MAX_HOST_FRAME: usize = 16 * 1024 * 1024;

/// Longest text (in bytes) the helper puts into one message: a log line, a name to search
/// for, a comment, a password, a path or a setting. Even with every byte escaped by JSON
/// (six bytes each) a frame stays below [`MAX_HELPER_FRAME`].
pub const MAX_HELPER_TEXT: usize = 8 * 1024;

/// Most bytes of one plugin message (`sendData`); more is `MUMBLE_EC_DATA_TOO_BIG`. Upstream's
/// own limit.
pub const MAX_DATA_BYTES: usize = 1024;
/// Longest id of one plugin message, in bytes; longer is `MUMBLE_EC_DATA_ID_TOO_LONG`.
/// Upstream's own limit.
pub const MAX_DATA_ID_BYTES: usize = 100;
/// Most receivers of one plugin message; more is `MUMBLE_EC_GENERIC_ERROR`. Keeps the frame
/// below [`MAX_HELPER_FRAME`]; no server holds that many users in reach.
pub const MAX_DATA_USERS: usize = 4096;
/// Longest context of positional data, in bytes.
pub const MAX_POSITIONAL_CONTEXT: usize = 256;
/// Longest identity of positional data, in bytes.
pub const MAX_POSITIONAL_IDENTITY: usize = 1024;
/// Longest update address a plugin may report, in characters.
pub const MAX_UPDATE_URL_CHARS: usize = 2048;

/// Why a frame could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    /// The other side closed the channel between two frames.
    #[error("the channel was closed")]
    Closed,
    /// The other side closed the channel in the middle of a frame.
    #[error("the channel was closed in the middle of a message")]
    Truncated,
    #[error("a message of {len} bytes exceeds the limit of {max} bytes")]
    TooLarge { len: usize, max: usize },
    #[error("a message could not be understood: {0}")]
    Malformed(String),
    #[error("the channel failed: {0}")]
    Io(#[from] io::Error),
}

/// Writes one message as a frame.
pub fn write_frame<T: Serialize>(
    writer: &mut impl Write,
    message: &T,
) -> Result<(), ProtocolError> {
    let body = serde_json::to_vec(message).map_err(|e| ProtocolError::Malformed(e.to_string()))?;
    let len = u32::try_from(body.len()).map_err(|_| ProtocolError::TooLarge {
        len: body.len(),
        max: u32::MAX as usize,
    })?;
    // One write for prefix and body: several threads share the helper's writer behind a lock,
    // and a frame must not be torn if one of them dies in between.
    let mut frame = Vec::with_capacity(body.len() + 4);
    frame.extend_from_slice(&len.to_le_bytes());
    frame.extend_from_slice(&body);
    writer.write_all(&frame)?;
    writer.flush()?;
    Ok(())
}

/// Reads one frame of at most `max` bytes and decodes it. Never allocates more than `max`.
pub fn read_frame<T: DeserializeOwned>(
    reader: &mut impl Read,
    max: usize,
) -> Result<T, ProtocolError> {
    let mut prefix = [0u8; 4];
    let mut filled = 0;
    while filled < prefix.len() {
        match reader.read(&mut prefix[filled..]) {
            Ok(0) if filled == 0 => return Err(ProtocolError::Closed),
            Ok(0) => return Err(ProtocolError::Truncated),
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    let len = u32::from_le_bytes(prefix) as usize;
    if len > max {
        return Err(ProtocolError::TooLarge { len, max });
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body).map_err(|e| {
        if e.kind() == io::ErrorKind::UnexpectedEof {
            ProtocolError::Truncated
        } else {
            ProtocolError::Io(e)
        }
    })?;
    serde_json::from_slice(&body).map_err(|e| ProtocolError::Malformed(e.to_string()))
}

/// What a user is doing with their voice (`mumble_talking_state_t`, FR-19.35).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TalkingState {
    Passive,
    Talking,
    Whispering,
    Shouting,
    TalkingMuted,
}

impl TalkingState {
    /// Upstream's value.
    pub fn to_abi(self) -> abi::TalkingState {
        match self {
            Self::Passive => abi::TS_PASSIVE,
            Self::Talking => abi::TS_TALKING,
            Self::Whispering => abi::TS_WHISPERING,
            Self::Shouting => abi::TS_SHOUTING,
            Self::TalkingMuted => abi::TS_TALKING_MUTED,
        }
    }
}

/// How the local user's microphone is activated (`mumble_transmission_mode_t`, FR-19.35).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransmissionMode {
    Continuous,
    VoiceActivation,
    PushToTalk,
}

impl TransmissionMode {
    /// The mode of upstream's value, if it is one.
    pub fn from_abi(mode: abi::TransmissionMode) -> Option<Self> {
        match mode {
            abi::TM_CONTINUOUS => Some(Self::Continuous),
            abi::TM_VOICE_ACTIVATION => Some(Self::VoiceActivation),
            abi::TM_PUSH_TO_TALK => Some(Self::PushToTalk),
            _ => None,
        }
    }

    /// Upstream's value.
    pub fn to_abi(self) -> abi::TransmissionMode {
        match self {
            Self::Continuous => abi::TM_CONTINUOUS,
            Self::VoiceActivation => abi::TM_VOICE_ACTIVATION,
            Self::PushToTalk => abi::TM_PUSH_TO_TALK,
        }
    }
}

/// The events of phase A (FR-19.31). `connection` is the id Mumcord gave the server
/// connection, `user` a Mumble session id, `channel` a Mumble channel id (FR-19.34).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum PluginEvent {
    ServerConnected {
        connection: i32,
    },
    ServerDisconnected {
        connection: i32,
    },
    ServerSynchronized {
        connection: i32,
    },
    /// `previous_channel` is `None` when the user just connected.
    ChannelEntered {
        connection: i32,
        user: u32,
        previous_channel: Option<i32>,
        new_channel: i32,
    },
    ChannelExited {
        connection: i32,
        user: u32,
        channel: i32,
    },
    UserTalkingStateChanged {
        connection: i32,
        user: u32,
        state: TalkingState,
    },
    UserAdded {
        connection: i32,
        user: u32,
    },
    UserRemoved {
        connection: i32,
        user: u32,
    },
    ChannelAdded {
        connection: i32,
        channel: i32,
    },
    ChannelRemoved {
        connection: i32,
        channel: i32,
    },
    ChannelRenamed {
        connection: i32,
        channel: i32,
    },
}

/// A call of a plugin function that Mumcord asks for and the helper confirms with
/// [`HelperMessage::Done`] once the plugin returned from it. Some calls come back with a
/// [`CallResult`] (see [`PluginCall::result_kind`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "call", rename_all = "snake_case")]
pub enum PluginCall {
    Event(PluginEvent),
    /// `mumble_deactivateFeatures` with a set of `abi::FEATURE_*` bits (FR-19.28).
    DeactivateFeatures {
        features: u32,
    },
    /// `mumble_onReceiveData`; answered with [`CallResult::Handled`] (`false` if the plugin
    /// has no such function).
    ReceiveData {
        connection: i32,
        sender: u32,
        data: Vec<u8>,
        data_id: String,
    },
    /// `mumble_onKeyEvent`; no result.
    KeyEvent {
        code: u32,
        pressed: bool,
    },
    /// `mumble_initPositionalData` with the running programs (name and process id); answered
    /// with [`CallResult::PositionalInit`].
    InitPositional {
        programs: Vec<(String, u64)>,
    },
    /// `mumble_fetchPositionalData`; answered with [`CallResult::Positional`].
    FetchPositional,
    /// `mumble_shutdownPositionalData`; no result.
    ShutdownPositional,
    /// `mumble_hasUpdate` and `mumble_getUpdateDownloadURL`; answered with
    /// [`CallResult::Update`].
    CheckUpdate,
    /// Map the shared audio file at `path` and run the plugin's audio callbacks for it
    /// (phase C, `crate::audio`); answered with [`CallResult::Audio`].
    StartAudio {
        path: PathBuf,
        /// On Windows the handle of the file, already open in the helper: the supervisor
        /// duplicates it into the helper and fills this in (#1095). Callers pass `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<u64>,
    },
    /// Stop running the audio callbacks; no result.
    StopAudio,
}

impl PluginCall {
    /// The kind of result the helper answers this call with; `None` for a call without one.
    pub fn result_kind(&self) -> Option<ResultKind> {
        match self {
            Self::Event(_)
            | Self::DeactivateFeatures { .. }
            | Self::KeyEvent { .. }
            | Self::ShutdownPositional
            | Self::StopAudio => None,
            Self::ReceiveData { .. } => Some(ResultKind::Handled),
            Self::InitPositional { .. } => Some(ResultKind::PositionalInit),
            Self::FetchPositional => Some(ResultKind::Positional),
            Self::CheckUpdate => Some(ResultKind::Update),
            Self::StartAudio { .. } => Some(ResultKind::Audio),
        }
    }
}

/// The kinds of [`CallResult`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultKind {
    Handled,
    PositionalInit,
    Positional,
    Update,
    Audio,
}

/// One reading of a plugin's positional data (`mumble_fetchPositionalData`): three floats per
/// vector, in upstream's left-handed coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PositionalData {
    pub avatar_pos: [f32; 3],
    pub avatar_dir: [f32; 3],
    pub avatar_axis: [f32; 3],
    pub camera_pos: [f32; 3],
    pub camera_dir: [f32; 3],
    pub camera_axis: [f32; 3],
    /// At most [`MAX_POSITIONAL_CONTEXT`] bytes.
    pub context: String,
    /// At most [`MAX_POSITIONAL_IDENTITY`] bytes.
    pub identity: String,
}

impl PositionalData {
    /// Whether every coordinate is a finite number.
    pub fn is_finite(&self) -> bool {
        [
            self.avatar_pos,
            self.avatar_dir,
            self.avatar_axis,
            self.camera_pos,
            self.camera_dir,
            self.camera_axis,
        ]
        .iter()
        .flatten()
        .all(|v| v.is_finite())
    }
}

/// What a plugin call returned (see [`PluginCall::result_kind`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum CallResult {
    /// Whether the plugin handled the data it was given.
    Handled(bool),
    /// `code` is `abi::PDEC_*`; `context_prefix` comes from
    /// `mumble_getPositionalDataContextPrefix`, only after `PDEC_OK`.
    PositionalInit {
        code: u8,
        context_prefix: Option<String>,
    },
    /// `None` if the plugin delivered no positions this time.
    Positional(Option<PositionalData>),
    /// `url` only if an update is available and the plugin named an address.
    Update {
        available: bool,
        url: Option<String>,
    },
    /// The lanes (`audio::LANE_*`) the helper serves for the plugin's audio callbacks; none
    /// if it could not map the file or the plugin has no audio callback.
    Audio { lanes: u32 },
}

impl CallResult {
    pub fn kind(&self) -> ResultKind {
        match self {
            Self::Handled(_) => ResultKind::Handled,
            Self::PositionalInit { .. } => ResultKind::PositionalInit,
            Self::Positional(_) => ResultKind::Positional,
            Self::Update { .. } => ResultKind::Update,
            Self::Audio { .. } => ResultKind::Audio,
        }
    }
}

/// The type of a Mumble setting a plugin reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingKind {
    Bool,
    Int,
    Double,
    String,
}

/// A value of a Mumble setting a plugin writes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum SettingValue {
    Bool(bool),
    Int(i64),
    /// Always finite: the helper refuses anything else.
    Double(f64),
    Text(String),
}

/// A call a plugin makes through the Mumble API (FR-19.32, FR-19.38 to FR-19.42).
/// `freeMemory` never leaves the helper and `log` is [`HelperMessage::Log`]. The helper has
/// already answered what it can check alone (null pointers, the `MAX_DATA_*` caps, an unknown
/// transmission mode); Mumcord checks everything again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "function", rename_all = "snake_case")]
pub enum ApiRequest {
    GetActiveServerConnection,
    IsConnectionSynchronized {
        connection: i32,
    },
    GetLocalUserId {
        connection: i32,
    },
    GetUserName {
        connection: i32,
        user: u32,
    },
    GetChannelName {
        connection: i32,
        channel: i32,
    },
    GetAllUsers {
        connection: i32,
    },
    GetAllChannels {
        connection: i32,
    },
    GetChannelOfUser {
        connection: i32,
        user: u32,
    },
    GetUsersInChannel {
        connection: i32,
        channel: i32,
    },
    GetLocalUserTransmissionMode,
    IsUserLocallyMuted {
        connection: i32,
        user: u32,
    },
    IsLocalUserMuted,
    IsLocalUserDeafened,
    GetUserHash {
        connection: i32,
        user: u32,
    },
    GetServerHash {
        connection: i32,
    },
    GetUserComment {
        connection: i32,
        user: u32,
    },
    GetChannelDescription {
        connection: i32,
        channel: i32,
    },
    FindUserByName {
        connection: i32,
        name: String,
    },
    FindChannelByName {
        connection: i32,
        name: String,
    },
    RequestLocalUserTransmissionMode {
        mode: TransmissionMode,
    },
    RequestUserMove {
        connection: i32,
        user: u32,
        channel: i32,
        password: Option<String>,
    },
    RequestMicrophoneActivationOverwrite {
        activate: bool,
    },
    RequestLocalMute {
        connection: i32,
        user: u32,
        muted: bool,
    },
    RequestLocalUserMute {
        muted: bool,
    },
    RequestLocalUserDeaf {
        deafened: bool,
    },
    RequestSetLocalUserComment {
        connection: i32,
        comment: String,
    },
    /// `key` is upstream's `mumble_settings_key_t`, `abi::SK_*`.
    GetMumbleSetting {
        key: i32,
        kind: SettingKind,
    },
    SetMumbleSetting {
        key: i32,
        value: SettingValue,
    },
    /// At most [`MAX_DATA_USERS`] receivers, [`MAX_DATA_BYTES`] of data and an id of
    /// [`MAX_DATA_ID_BYTES`].
    SendData {
        connection: i32,
        users: Vec<u32>,
        data: Vec<u8>,
        data_id: String,
    },
    /// `volume` is 1.0 for plugins of interface 1.0 and 1.1, always finite.
    PlaySample {
        path: String,
        volume: f32,
    },
}

/// Why Mumcord could not answer an [`ApiRequest`]; each maps to an upstream error code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiError {
    Generic,
    Internal,
    NoActiveConnection,
    UserNotFound,
    ChannelNotFound,
    ConnectionNotFound,
    /// The connection has not finished synchronising yet (FR-19.34).
    ConnectionUnsynchronized,
    /// Mumcord only holds the hash of the text and has asked the server for it (FR-19.36).
    UnsynchronizedBlob,
    UnknownTransmissionMode,
    InvalidMuteTarget,
    InvalidSample,
    UnknownSettingsKey,
    WrongSettingsType,
    DataTooBig,
    DataIdTooLong,
    OperationUnsupportedByServer,
}

impl ApiError {
    /// Upstream's `mumble_error_t`.
    pub fn code(self) -> abi::ErrorCode {
        match self {
            Self::Generic => abi::EC_GENERIC_ERROR,
            Self::Internal => abi::EC_INTERNAL_ERROR,
            Self::NoActiveConnection => abi::EC_NO_ACTIVE_CONNECTION,
            Self::UserNotFound => abi::EC_USER_NOT_FOUND,
            Self::ChannelNotFound => abi::EC_CHANNEL_NOT_FOUND,
            Self::ConnectionNotFound => abi::EC_CONNECTION_NOT_FOUND,
            Self::ConnectionUnsynchronized => abi::EC_CONNECTION_UNSYNCHRONIZED,
            Self::UnsynchronizedBlob => abi::EC_UNSYNCHRONIZED_BLOB,
            Self::UnknownTransmissionMode => abi::EC_UNKNOWN_TRANSMISSION_MODE,
            Self::InvalidMuteTarget => abi::EC_INVALID_MUTE_TARGET,
            Self::InvalidSample => abi::EC_INVALID_SAMPLE,
            Self::UnknownSettingsKey => abi::EC_UNKNOWN_SETTINGS_KEY,
            Self::WrongSettingsType => abi::EC_WRONG_SETTINGS_TYPE,
            Self::DataTooBig => abi::EC_DATA_TOO_BIG,
            Self::DataIdTooLong => abi::EC_DATA_ID_TOO_LONG,
            Self::OperationUnsupportedByServer => abi::EC_OPERATION_UNSUPPORTED_BY_SERVER,
        }
    }
}

/// Mumcord's answer to an [`ApiRequest`]. The variant must fit the request (a name is
/// `Text`, a list of users `Users`, a done action `Ok`, …); the helper turns a variant that
/// does not fit into `MUMBLE_EC_INTERNAL_ERROR`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum ApiResponse {
    Error(ApiError),
    /// The action was carried out.
    Ok,
    Int(i64),
    Double(f64),
    Connection(i32),
    Bool(bool),
    User(u32),
    Channel(i32),
    Text(String),
    Users(Vec<u32>),
    Channels(Vec<i32>),
    TransmissionMode(TransmissionMode),
}

/// Mumcord → helper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostMessage {
    /// Always the first message: load this library and start the plugin (FR-19.27).
    Start {
        protocol: u32,
        library: PathBuf,
        /// The `mumble_plugin_id_t` handed to `mumble_init`.
        plugin_id: u32,
        /// `abi::FEATURE_*` bits to turn off right after `mumble_init`, as far as the plugin
        /// has them (FR-19.28).
        deactivate_features: u32,
        /// Set: the helper restricts itself with the OS sandbox before it loads the library
        /// (#981) and refuses to load it if it cannot.
        #[serde(default)]
        sandbox: Option<SandboxRequest>,
    },
    /// Call a plugin function on the plugin's main thread; answered with `Done { seq, .. }`.
    Call { seq: u64, call: PluginCall },
    /// The answer to `HelperMessage::ApiRequest { id }`.
    ApiAnswer { id: u64, response: ApiResponse },
    /// Call `mumble_shutdown` and exit.
    Shutdown,
    /// Answered with `Pong` by the helper itself, whatever the plugin is doing.
    Ping { nonce: u64 },
}

/// A plugin's interface or own version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireVersion {
    pub major: i32,
    pub minor: i32,
    pub patch: i32,
}

impl From<abi::Version> for WireVersion {
    fn from(version: abi::Version) -> Self {
        Self {
            major: version.major,
            minor: version.minor,
            patch: version.patch,
        }
    }
}

impl std::fmt::Display for WireVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// What a plugin says about itself, exactly as the helper read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportedInfo {
    pub api_version: WireVersion,
    pub name: String,
    pub version: Option<WireVersion>,
    pub author: Option<String>,
    pub description: Option<String>,
    /// `abi::FEATURE_*` bits from `mumble_getFeatures`.
    pub features: u32,
}

/// Why a plugin did not start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum StartFailure {
    /// The plugin wants a plugin interface Mumcord does not speak; it was never initialised
    /// (FR-19.25).
    Incompatible { api_version: WireVersion },
    /// The library could not be loaded or is not a Mumble plugin.
    CannotLoad { detail: String },
    /// `mumble_init` returned this error code.
    InitFailed { code: i32 },
    /// The sandbox the user switched on could not be set up; the library was not loaded.
    Sandbox { detail: String },
}

/// Helper → Mumcord. Untrusted on the Mumcord side.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HelperMessage {
    /// The plugin is initialised and running.
    Ready {
        protocol: u32,
        info: ReportedInfo,
        /// What the sandbox blocks, if the plugin runs in one.
        #[serde(default)]
        sandbox: Option<SandboxLimits>,
    },
    /// The plugin did not start; the helper exits after this.
    Failed(StartFailure),
    /// The plugin returned from the call `seq`, with the result if the call has one.
    Done {
        seq: u64,
        #[serde(default)]
        result: Option<CallResult>,
    },
    ApiRequest {
        id: u64,
        request: ApiRequest,
    },
    /// The API function `log`.
    Log {
        line: String,
    },
    Pong {
        nonce: u64,
    },
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn frame(message: &impl Serialize) -> Vec<u8> {
        let mut out = Vec::new();
        write_frame(&mut out, message).expect("write");
        out
    }

    #[test]
    fn messages_round_trip_in_both_directions() {
        let host = [
            HostMessage::Start {
                protocol: PROTOCOL_VERSION,
                library: PathBuf::from("/plugins/a/libplugin.so"),
                plugin_id: 7,
                deactivate_features: abi::FEATURE_AUDIO,
                sandbox: Some(SandboxRequest { game_memory: true }),
            },
            HostMessage::Call {
                seq: 1,
                call: PluginCall::Event(PluginEvent::ChannelEntered {
                    connection: 1,
                    user: 5,
                    previous_channel: None,
                    new_channel: 3,
                }),
            },
            HostMessage::Call {
                seq: 2,
                call: PluginCall::DeactivateFeatures { features: 3 },
            },
            HostMessage::ApiAnswer {
                id: 9,
                response: ApiResponse::Users(vec![1, 2, u32::MAX]),
            },
            HostMessage::ApiAnswer {
                id: 10,
                response: ApiResponse::Error(ApiError::UnsynchronizedBlob),
            },
            HostMessage::Shutdown,
            HostMessage::Ping { nonce: u64::MAX },
        ];
        let mut bytes = Vec::new();
        for message in &host {
            bytes.extend(frame(message));
        }
        let mut reader = Cursor::new(bytes);
        for message in &host {
            let read: HostMessage = read_frame(&mut reader, MAX_HOST_FRAME).expect("read");
            assert_eq!(&read, message);
        }
        assert!(matches!(
            read_frame::<HostMessage>(&mut reader, MAX_HOST_FRAME),
            Err(ProtocolError::Closed)
        ));

        let helper = [
            HelperMessage::Ready {
                protocol: PROTOCOL_VERSION,
                info: ReportedInfo {
                    api_version: abi::API_VERSION.into(),
                    name: "Näme <b>".into(),
                    version: None,
                    author: Some("a".into()),
                    description: None,
                    features: 0,
                },
                sandbox: Some(crate::sandbox::planned(SandboxRequest {
                    game_memory: false,
                })),
            },
            HelperMessage::Failed(StartFailure::Incompatible {
                api_version: WireVersion {
                    major: 2,
                    minor: 0,
                    patch: 0,
                },
            }),
            HelperMessage::Failed(StartFailure::InitFailed { code: -1 }),
            HelperMessage::Done {
                seq: 4,
                result: None,
            },
            HelperMessage::ApiRequest {
                id: 1,
                request: ApiRequest::FindUserByName {
                    connection: 1,
                    name: "x".into(),
                },
            },
            HelperMessage::ApiRequest {
                id: 2,
                request: ApiRequest::IsLocalUserMuted,
            },
            HelperMessage::Log { line: "hi".into() },
            HelperMessage::Pong { nonce: 0 },
        ];
        for message in &helper {
            let read: HelperMessage =
                read_frame(&mut Cursor::new(frame(message)), MAX_HELPER_FRAME).expect("read");
            assert_eq!(&read, message);
        }
    }

    #[test]
    fn an_oversized_length_is_refused_before_anything_is_allocated() {
        let mut bytes = u32::MAX.to_le_bytes().to_vec();
        bytes.extend_from_slice(b"{}");
        let err = read_frame::<HelperMessage>(&mut Cursor::new(bytes), MAX_HELPER_FRAME);
        assert!(matches!(
            err,
            Err(ProtocolError::TooLarge { len, max }) if len == u32::MAX as usize && max == MAX_HELPER_FRAME
        ));
    }

    #[test]
    fn truncated_frames_are_errors() {
        let whole = frame(&HelperMessage::Done {
            seq: 1,
            result: None,
        });
        for cut in 1..whole.len() {
            let err =
                read_frame::<HelperMessage>(&mut Cursor::new(&whole[..cut]), MAX_HELPER_FRAME);
            assert!(matches!(err, Err(ProtocolError::Truncated)), "cut at {cut}");
        }
    }

    fn raw(body: &[u8]) -> Result<HelperMessage, ProtocolError> {
        let mut bytes = (body.len() as u32).to_le_bytes().to_vec();
        bytes.extend_from_slice(body);
        read_frame(&mut Cursor::new(bytes), MAX_HELPER_FRAME)
    }

    #[test]
    fn garbage_unknown_messages_and_bad_text_are_malformed() {
        let bodies: [&[u8]; 9] = [
            b"",
            b"\x00\x01\x02",
            b"null",
            b"{}",
            br#"{"type":"format_disk"}"#,
            br#"{"type":"done"}"#,
            br#"{"type":"done","seq":-1}"#,
            br#"{"type":"api_request","id":1,"request":{"function":"request_user_move"}}"#,
            b"{\"type\":\"log\",\"line\":\"\xff\xfe\"}",
        ];
        for body in bodies {
            assert!(
                matches!(raw(body), Err(ProtocolError::Malformed(_))),
                "{:?}",
                String::from_utf8_lossy(body)
            );
        }
        // Deep nesting hits the decoder's recursion limit instead of the stack.
        let deep = [b"[".repeat(20_000), b"]".repeat(20_000)].concat();
        assert!(matches!(raw(&deep), Err(ProtocolError::Malformed(_))));
    }

    fn positions() -> PositionalData {
        PositionalData {
            avatar_pos: [1.0, 2.0, 3.0],
            avatar_dir: [0.0, 0.0, 1.0],
            avatar_axis: [0.0, 1.0, 0.0],
            camera_pos: [1.0, 3.5, 2.0],
            camera_dir: [1.0, 0.0, 0.0],
            camera_axis: [0.0, 1.0, 0.0],
            context: "ctx".into(),
            identity: "{\"team\":1}".into(),
        }
    }

    #[test]
    fn the_messages_of_phase_b_round_trip() {
        let calls = [
            PluginCall::ReceiveData {
                connection: 1,
                sender: 2,
                data: vec![0, 255, 7],
                data_id: "game.ping".into(),
            },
            PluginCall::KeyEvent {
                code: 65,
                pressed: true,
            },
            PluginCall::InitPositional {
                programs: vec![("game.exe".into(), 4242), (String::new(), u64::MAX)],
            },
            PluginCall::FetchPositional,
            PluginCall::ShutdownPositional,
            PluginCall::CheckUpdate,
        ];
        for (seq, call) in calls.into_iter().enumerate() {
            let message = HostMessage::Call {
                seq: seq as u64,
                call,
            };
            let read: HostMessage =
                read_frame(&mut Cursor::new(frame(&message)), MAX_HOST_FRAME).expect("read");
            assert_eq!(read, message);
        }

        let requests = [
            ApiRequest::RequestLocalUserTransmissionMode {
                mode: TransmissionMode::VoiceActivation,
            },
            ApiRequest::RequestUserMove {
                connection: 1,
                user: 2,
                channel: 3,
                password: Some("pw".into()),
            },
            ApiRequest::RequestMicrophoneActivationOverwrite { activate: true },
            ApiRequest::RequestLocalMute {
                connection: 1,
                user: 2,
                muted: false,
            },
            ApiRequest::RequestLocalUserMute { muted: true },
            ApiRequest::RequestLocalUserDeaf { deafened: false },
            ApiRequest::RequestSetLocalUserComment {
                connection: 1,
                comment: "<b>hi</b>".into(),
            },
            ApiRequest::GetMumbleSetting {
                key: abi::SK_AUDIO_OUTPUT_PA_BLOOM,
                kind: SettingKind::Double,
            },
            ApiRequest::SetMumbleSetting {
                key: abi::SK_AUDIO_INPUT_VOICE_HOLD,
                value: SettingValue::Int(i64::MIN),
            },
            ApiRequest::SetMumbleSetting {
                key: 1,
                value: SettingValue::Double(0.125),
            },
            ApiRequest::SetMumbleSetting {
                key: 1,
                value: SettingValue::Text("x".into()),
            },
            ApiRequest::SetMumbleSetting {
                key: 1,
                value: SettingValue::Bool(false),
            },
            ApiRequest::SendData {
                connection: 1,
                users: vec![1, 2],
                data: b"hello".to_vec(),
                data_id: "game.chat".into(),
            },
            ApiRequest::PlaySample {
                path: "/a/b.ogg".into(),
                volume: 0.5,
            },
        ];
        let mut done = vec![
            HelperMessage::Done {
                seq: 1,
                result: Some(CallResult::Handled(true)),
            },
            HelperMessage::Done {
                seq: 2,
                result: Some(CallResult::PositionalInit {
                    code: abi::PDEC_OK,
                    context_prefix: Some("game:".into()),
                }),
            },
            HelperMessage::Done {
                seq: 3,
                result: Some(CallResult::Positional(Some(positions()))),
            },
            HelperMessage::Done {
                seq: 4,
                result: Some(CallResult::Positional(None)),
            },
            HelperMessage::Done {
                seq: 5,
                result: Some(CallResult::Update {
                    available: true,
                    url: Some("https://example.invalid/u".into()),
                }),
            },
        ];
        done.extend(requests.into_iter().enumerate().map(|(id, request)| {
            HelperMessage::ApiRequest {
                id: id as u64,
                request,
            }
        }));
        for message in &done {
            let read: HelperMessage =
                read_frame(&mut Cursor::new(frame(message)), MAX_HELPER_FRAME).expect("read");
            assert_eq!(&read, message);
        }

        for response in [
            ApiResponse::Ok,
            ApiResponse::Int(-5),
            ApiResponse::Double(2.5),
        ] {
            let message = HostMessage::ApiAnswer { id: 1, response };
            let read: HostMessage =
                read_frame(&mut Cursor::new(frame(&message)), MAX_HOST_FRAME).expect("read");
            assert_eq!(read, message);
        }

        // A `done` of protocol 1 carries no result.
        assert_eq!(
            raw(br#"{"type":"done","seq":3}"#).expect("read"),
            HelperMessage::Done {
                seq: 3,
                result: None
            }
        );
    }

    #[test]
    fn each_call_names_the_kind_of_its_result() {
        let receive = PluginCall::ReceiveData {
            connection: 1,
            sender: 1,
            data: Vec::new(),
            data_id: "x".into(),
        };
        let cases = [
            (
                PluginCall::Event(PluginEvent::ServerConnected { connection: 1 }),
                None,
            ),
            (PluginCall::DeactivateFeatures { features: 1 }, None),
            (
                PluginCall::KeyEvent {
                    code: 1,
                    pressed: false,
                },
                None,
            ),
            (PluginCall::ShutdownPositional, None),
            (receive, Some(ResultKind::Handled)),
            (
                PluginCall::InitPositional { programs: vec![] },
                Some(ResultKind::PositionalInit),
            ),
            (PluginCall::FetchPositional, Some(ResultKind::Positional)),
            (PluginCall::CheckUpdate, Some(ResultKind::Update)),
        ];
        for (call, kind) in cases {
            assert_eq!(call.result_kind(), kind, "{call:?}");
        }
        assert_eq!(CallResult::Handled(true).kind(), ResultKind::Handled);
        let init = CallResult::PositionalInit {
            code: 0,
            context_prefix: None,
        };
        assert_eq!(init.kind(), ResultKind::PositionalInit);
        assert_eq!(CallResult::Positional(None).kind(), ResultKind::Positional);
        let update = CallResult::Update {
            available: false,
            url: None,
        };
        assert_eq!(update.kind(), ResultKind::Update);
    }

    /// The helper's caps keep its biggest messages inside the frame Mumcord accepts, however
    /// badly JSON has to escape them.
    #[test]
    fn the_largest_helper_messages_fit_into_one_frame() {
        let biggest = [
            HelperMessage::ApiRequest {
                id: u64::MAX,
                request: ApiRequest::SendData {
                    connection: i32::MIN,
                    users: vec![u32::MAX; MAX_DATA_USERS],
                    data: vec![255; MAX_DATA_BYTES],
                    data_id: "\u{1}".repeat(MAX_DATA_ID_BYTES),
                },
            },
            HelperMessage::ApiRequest {
                id: u64::MAX,
                request: ApiRequest::RequestUserMove {
                    connection: i32::MIN,
                    user: u32::MAX,
                    channel: i32::MIN,
                    password: Some("\u{1}".repeat(MAX_HELPER_TEXT)),
                },
            },
            HelperMessage::Log {
                line: "\"".repeat(MAX_HELPER_TEXT),
            },
            HelperMessage::Done {
                seq: u64::MAX,
                result: Some(CallResult::Positional(Some(PositionalData {
                    avatar_pos: [f32::MIN; 3],
                    context: "\u{1}".repeat(MAX_POSITIONAL_CONTEXT),
                    identity: "\u{1}".repeat(MAX_POSITIONAL_IDENTITY),
                    ..positions()
                }))),
            },
            HelperMessage::Done {
                seq: u64::MAX,
                result: Some(CallResult::Update {
                    available: true,
                    url: Some("\u{1}".repeat(MAX_UPDATE_URL_CHARS)),
                }),
            },
        ];
        for message in biggest {
            let len = frame(&message).len() - 4;
            assert!(len <= MAX_HELPER_FRAME, "{len} bytes");
            let read: HelperMessage =
                read_frame(&mut Cursor::new(frame(&message)), MAX_HELPER_FRAME).expect("read");
            assert_eq!(read, message);
        }
    }

    #[test]
    fn non_finite_coordinates_are_found() {
        assert!(positions().is_finite());
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut data = positions();
            data.camera_axis[2] = bad;
            assert!(!data.is_finite());
        }
    }

    #[test]
    fn error_codes_and_states_match_upstream() {
        assert_eq!(ApiError::ConnectionUnsynchronized.code(), 11);
        assert_eq!(ApiError::UnsynchronizedBlob.code(), 13);
        assert_eq!(ApiError::UnknownTransmissionMode.code(), 6);
        assert_eq!(ApiError::InvalidSample.code(), 8);
        assert_eq!(ApiError::InvalidMuteTarget.code(), 10);
        assert_eq!(ApiError::UnknownSettingsKey.code(), 14);
        assert_eq!(ApiError::WrongSettingsType.code(), 15);
        assert_eq!(ApiError::DataTooBig.code(), 17);
        assert_eq!(ApiError::DataIdTooLong.code(), 18);
        assert_eq!(ApiError::OperationUnsupportedByServer.code(), 20);
        assert_eq!(
            TransmissionMode::from_abi(1),
            Some(TransmissionMode::VoiceActivation)
        );
        assert_eq!(TransmissionMode::from_abi(3), None);
        assert_eq!(TransmissionMode::from_abi(-1), None);
        assert_eq!(ApiError::Generic.code(), -1);
        assert_eq!(TalkingState::TalkingMuted.to_abi(), 4);
        assert_eq!(TransmissionMode::PushToTalk.to_abi(), 2);
    }

    #[test]
    fn upstream_values_round_trip_for_modes_and_talking_states() {
        for mode in [
            TransmissionMode::Continuous,
            TransmissionMode::VoiceActivation,
            TransmissionMode::PushToTalk,
        ] {
            assert_eq!(TransmissionMode::from_abi(mode.to_abi()), Some(mode));
        }
        assert_eq!(TransmissionMode::from_abi(99), None);
        let values: Vec<_> = [
            TalkingState::Passive,
            TalkingState::Talking,
            TalkingState::Whispering,
            TalkingState::Shouting,
            TalkingState::TalkingMuted,
        ]
        .map(TalkingState::to_abi)
        .into();
        assert_eq!(
            values,
            [
                abi::TS_PASSIVE,
                abi::TS_TALKING,
                abi::TS_WHISPERING,
                abi::TS_SHOUTING,
                abi::TS_TALKING_MUTED
            ]
        );
    }

    #[test]
    fn a_wire_version_prints_as_major_minor_patch() {
        let version = WireVersion {
            major: 1,
            minor: 4,
            patch: 230,
        };
        assert_eq!(version.to_string(), "1.4.230");
    }
}
