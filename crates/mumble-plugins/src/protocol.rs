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

/// Version of the message set; helper and Mumcord ship together and must agree.
pub const PROTOCOL_VERSION: u32 = 1;

/// Largest frame Mumcord accepts from a helper. Helper messages carry at most a name to
/// search for or a log line, so anything larger is hostile or broken.
pub const MAX_HELPER_FRAME: usize = 64 * 1024;

/// Largest frame the helper accepts from Mumcord. Answers carry user comments and channel
/// descriptions, which a server may allow to be large.
pub const MAX_HOST_FRAME: usize = 16 * 1024 * 1024;

/// Longest text (in bytes) the helper puts into one message: a log line or a name to search
/// for. Keeps every helper frame well below [`MAX_HELPER_FRAME`].
pub const MAX_HELPER_TEXT: usize = 8 * 1024;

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
/// [`HelperMessage::Done`] once the plugin returned from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "call", rename_all = "snake_case")]
pub enum PluginCall {
    Event(PluginEvent),
    /// `mumble_deactivateFeatures` with a set of `abi::FEATURE_*` bits (FR-19.28).
    DeactivateFeatures {
        features: u32,
    },
}

/// A read-only question a plugin asks through the Mumble API (FR-19.32). `freeMemory` never
/// leaves the helper and `log` is [`HelperMessage::Log`], which makes the 21 functions of
/// phase A.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "function", rename_all = "snake_case")]
pub enum ApiRequest {
    GetActiveServerConnection,
    IsConnectionSynchronized { connection: i32 },
    GetLocalUserId { connection: i32 },
    GetUserName { connection: i32, user: u32 },
    GetChannelName { connection: i32, channel: i32 },
    GetAllUsers { connection: i32 },
    GetAllChannels { connection: i32 },
    GetChannelOfUser { connection: i32, user: u32 },
    GetUsersInChannel { connection: i32, channel: i32 },
    GetLocalUserTransmissionMode,
    IsUserLocallyMuted { connection: i32, user: u32 },
    IsLocalUserMuted,
    IsLocalUserDeafened,
    GetUserHash { connection: i32, user: u32 },
    GetServerHash { connection: i32 },
    GetUserComment { connection: i32, user: u32 },
    GetChannelDescription { connection: i32, channel: i32 },
    FindUserByName { connection: i32, name: String },
    FindChannelByName { connection: i32, name: String },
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
        }
    }
}

/// Mumcord's answer to an [`ApiRequest`]. The variant must fit the request (a name is
/// `Text`, a list of users `Users`, …); the helper turns a variant that does not fit into
/// `MUMBLE_EC_INTERNAL_ERROR`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum ApiResponse {
    Error(ApiError),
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    },
    /// Call a plugin function on the plugin's main thread; answered with `Done { seq }`.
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
}

/// Helper → Mumcord. Untrusted on the Mumcord side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HelperMessage {
    /// The plugin is initialised and running.
    Ready {
        protocol: u32,
        info: ReportedInfo,
    },
    /// The plugin did not start; the helper exits after this.
    Failed(StartFailure),
    /// The plugin returned from the call `seq`.
    Done {
        seq: u64,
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
            },
            HelperMessage::Failed(StartFailure::Incompatible {
                api_version: WireVersion {
                    major: 2,
                    minor: 0,
                    patch: 0,
                },
            }),
            HelperMessage::Failed(StartFailure::InitFailed { code: -1 }),
            HelperMessage::Done { seq: 4 },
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
        let whole = frame(&HelperMessage::Done { seq: 1 });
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

    #[test]
    fn error_codes_and_states_match_upstream() {
        assert_eq!(ApiError::ConnectionUnsynchronized.code(), 11);
        assert_eq!(ApiError::UnsynchronizedBlob.code(), 13);
        assert_eq!(ApiError::Generic.code(), -1);
        assert_eq!(TalkingState::TalkingMuted.to_abi(), 4);
        assert_eq!(TransmissionMode::PushToTalk.to_abi(), 2);
    }
}
