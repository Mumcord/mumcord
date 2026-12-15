//! Types shared by several command areas: errors, identifiers and conversations.

use std::fmt;

use mumcord_engine::{ConversationRef, EngineError, ErrorKind};
use serde::{Deserialize, Serialize};
use specta::Type;

/// Local id of a saved server.
pub type ServerId = u32;
/// Channel id as assigned by the connected server.
pub type ChannelId = u32;
/// Session id of a person on the connected server.
pub type SessionId = u32;

/// Result type of every command.
pub type ApiResult<T> = Result<T, ApiError>;

/// Machine-readable error category; the UI maps it to a plain-language message.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    /// The command exists in the contract but the engine does not implement it yet.
    NotImplemented,
    /// The command needs an active connection.
    NotConnected,
    /// The server could not be reached (DNS, refused, timeout).
    ServerUnreachable,
    /// macOS found no route to the server, which is how a missing Local Network permission
    /// shows up; the UI points the user to that setting.
    LocalNetworkBlocked,
    /// The server rejected the server password.
    WrongPassword,
    /// The username is already in use or registered to someone else.
    NameInUse,
    /// The server rejected the client certificate.
    CertificateRejected,
    /// A trusted server presented a different certificate; the user must decide.
    CertificateChanged,
    /// The server is too old for this feature (e.g. following needs 1.4).
    ServerTooOld,
    /// The server takes no new connections at the moment (Mumble 1.6 and newer, e.g. while its
    /// database is read-only).
    NoNewConnections,
    /// The server's ACL denied the action; `message` carries the server's reason.
    PermissionDenied,
    /// The server's channel-listener limit is reached.
    ListenerLimitReached,
    /// A message, image or avatar exceeds the server's size limit.
    MessageTooLarge,
    /// An argument was invalid (bad address, empty name, malformed link).
    InvalidInput,
    /// An identity with this certificate hash is already in the list (issue #148, AC-3.3).
    DuplicateIdentity,
    /// The referenced server, channel, person or file does not exist.
    NotFound,
    /// The OS secure storage is unavailable or refused access.
    SecureStorageUnavailable,
    /// Reading or writing a local file failed.
    Io,
    /// The desktop did not confirm the push-to-talk shortcut (Wayland portal): its dialog was
    /// dismissed, no key was assigned in time, or the portal failed. `message` has the detail.
    ShortcutNotConfirmed,
    /// The screen share already has the maximum of 8 viewers (FR-2.43).
    ShareFull,
    /// The share or camera needs a newer Mumcord.
    NeedsUpdate,
    /// Watching a screen share needs a direct connection and none can be made (FR-2.46);
    /// `message` is the reason: `consentOff`, `peerUnsupported` or `noDirectPath`.
    DirectUnavailable,
    /// Connecting would exceed the "connected servers" limit (FR-2.1); `message` names it.
    ServerLimitReached,
    /// The camera could not be opened or turned on (spec 08); `message` is the reason code:
    /// `busy`, `noCamera`, `permissionDenied`, `deviceGone`, `unreadable`, `cameraFailed`,
    /// `roomFull`, `relayFull`, `useNotAllowed`, `denied`, `relayDown`, `rateLimited`, `mode`
    /// or `noCertificate`.
    Camera,
    /// A request about third-party Mumble plugins failed (spec 19); `message` is the reason
    /// code, one of `MumblePluginFailure`: `notAllowed`, `disabledForRun`, `unavailable`,
    /// `unknownPlugin`, `unknownToken`, `notDropped`, `unsupportedFile`, `fileTooLarge`,
    /// `notAMumblePlugin`, `noVersionForThisComputer`, `invalidId`, `bundleUnreadable`,
    /// `bundleTooLarge`, `bundleTooManyEntries`, `bundleUnsafePath`, `bundleLink`,
    /// `bundleUnpackedTooLarge`, `bundleManifest`, `io` or `internal`.
    MumblePlugin,
    /// Unexpected internal failure.
    Internal,
}

/// Error returned by every failing command.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    pub code: ErrorCode,
    /// Technical detail or the server's denial text; never contains secrets.
    pub message: String,
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for ApiError {}

impl From<EngineError> for ApiError {
    fn from(err: EngineError) -> Self {
        // The desktop shows a ban as a refusal with the server's reason, as before.
        if err.kind == ErrorKind::Banned {
            return Self::new(
                ErrorCode::PermissionDenied,
                format!("banned: {}", err.message),
            );
        }
        let code = match err.kind {
            ErrorKind::NotConnected => ErrorCode::NotConnected,
            ErrorKind::ServerUnreachable => ErrorCode::ServerUnreachable,
            ErrorKind::LocalNetworkBlocked => ErrorCode::LocalNetworkBlocked,
            ErrorKind::WrongPassword => ErrorCode::WrongPassword,
            ErrorKind::NameInUse => ErrorCode::NameInUse,
            ErrorKind::CertificateRejected => ErrorCode::CertificateRejected,
            ErrorKind::CertificateChanged => ErrorCode::CertificateChanged,
            ErrorKind::ServerTooOld => ErrorCode::ServerTooOld,
            ErrorKind::NoNewConnections => ErrorCode::NoNewConnections,
            ErrorKind::Banned | ErrorKind::PermissionDenied => ErrorCode::PermissionDenied,
            ErrorKind::ListenerLimitReached => ErrorCode::ListenerLimitReached,
            ErrorKind::ServerLimitReached => ErrorCode::ServerLimitReached,
            ErrorKind::MessageTooLarge => ErrorCode::MessageTooLarge,
            ErrorKind::InvalidInput => ErrorCode::InvalidInput,
            ErrorKind::DuplicateIdentity => ErrorCode::DuplicateIdentity,
            ErrorKind::NotFound => ErrorCode::NotFound,
            ErrorKind::ShareFull => ErrorCode::ShareFull,
            ErrorKind::NeedsUpdate => ErrorCode::NeedsUpdate,
            ErrorKind::DirectUnavailable => ErrorCode::DirectUnavailable,
            ErrorKind::SecureStorageUnavailable => ErrorCode::SecureStorageUnavailable,
            ErrorKind::Io => ErrorCode::Io,
            ErrorKind::Internal => ErrorCode::Internal,
        };
        Self::new(code, err.message)
    }
}

/// Engine server id (database row id) as exposed to the UI.
pub fn to_api_server_id(id: mumcord_engine::ServerId) -> ServerId {
    // Row ids start at 1 and grow by one per added server; u32 is plenty.
    ServerId::try_from(id).unwrap_or(ServerId::MAX)
}

pub fn to_engine_server_id(id: ServerId) -> mumcord_engine::ServerId {
    id.into()
}

/// Identity ids are row ids as well; `u32` keeps them out of the UI's BigInt-forbidden types.
pub fn to_api_identity_id(id: mumcord_engine::IdentityId) -> u32 {
    u32::try_from(id).unwrap_or(u32::MAX)
}

pub fn to_engine_identity_id(id: u32) -> mumcord_engine::IdentityId {
    id.into()
}

/// Error of a command that is part of the contract but not built yet (on this platform).
#[cfg(not(target_os = "linux"))]
pub fn not_implemented(command: &str) -> ApiError {
    ApiError::new(
        ErrorCode::NotImplemented,
        format!("{command} is not implemented yet"),
    )
}

/// A chat conversation: a channel or a private chat with one person.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Conversation {
    #[serde(rename_all = "camelCase")]
    Channel { channel_id: ChannelId },
    /// Private chat keyed by the person's certificate hash; persists across sessions.
    #[serde(rename_all = "camelCase")]
    Private { cert_hash: String },
    /// Private chat with a person without certificate; lives only for this session.
    #[serde(rename_all = "camelCase")]
    PrivateSession { session: SessionId },
}

impl From<ConversationRef> for Conversation {
    fn from(c: ConversationRef) -> Self {
        match c {
            ConversationRef::Channel { channel_id } => Self::Channel { channel_id },
            ConversationRef::Private { cert_hash } => Self::Private { cert_hash },
            ConversationRef::PrivateSession { session } => Self::PrivateSession { session },
        }
    }
}

impl From<Conversation> for ConversationRef {
    fn from(c: Conversation) -> Self {
        match c {
            Conversation::Channel { channel_id } => Self::Channel { channel_id },
            Conversation::Private { cert_hash } => Self::Private { cert_hash },
            Conversation::PrivateSession { session } => Self::PrivateSession { session },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_engine_error_keeps_its_code_and_message() {
        use ErrorKind as K;
        let cases = [
            (K::NotConnected, ErrorCode::NotConnected),
            (K::ServerUnreachable, ErrorCode::ServerUnreachable),
            (K::LocalNetworkBlocked, ErrorCode::LocalNetworkBlocked),
            (K::WrongPassword, ErrorCode::WrongPassword),
            (K::NameInUse, ErrorCode::NameInUse),
            (K::CertificateRejected, ErrorCode::CertificateRejected),
            (K::CertificateChanged, ErrorCode::CertificateChanged),
            (K::ServerTooOld, ErrorCode::ServerTooOld),
            (K::NoNewConnections, ErrorCode::NoNewConnections),
            (K::PermissionDenied, ErrorCode::PermissionDenied),
            (K::ListenerLimitReached, ErrorCode::ListenerLimitReached),
            (K::ServerLimitReached, ErrorCode::ServerLimitReached),
            (K::MessageTooLarge, ErrorCode::MessageTooLarge),
            (K::InvalidInput, ErrorCode::InvalidInput),
            (K::DuplicateIdentity, ErrorCode::DuplicateIdentity),
            (K::NotFound, ErrorCode::NotFound),
            (K::ShareFull, ErrorCode::ShareFull),
            (K::NeedsUpdate, ErrorCode::NeedsUpdate),
            (K::DirectUnavailable, ErrorCode::DirectUnavailable),
            (
                K::SecureStorageUnavailable,
                ErrorCode::SecureStorageUnavailable,
            ),
            (K::Io, ErrorCode::Io),
            (K::Internal, ErrorCode::Internal),
        ];
        for (kind, code) in cases {
            assert_eq!(
                ApiError::from(EngineError::new(kind, "why")),
                ApiError::new(code, "why")
            );
        }
    }

    #[test]
    fn a_ban_is_a_refusal_with_the_reason() {
        let error = ApiError::from(EngineError::new(ErrorKind::Banned, "spam"));
        assert_eq!(
            error,
            ApiError::new(ErrorCode::PermissionDenied, "banned: spam")
        );
        assert_eq!(error.to_string(), "PermissionDenied: banned: spam");
    }

    #[test]
    fn ids_out_of_range_are_clamped() {
        assert_eq!(to_api_server_id(7), 7);
        assert_eq!(to_api_server_id(i64::MAX), ServerId::MAX);
        assert_eq!(to_engine_server_id(7), 7);
        assert_eq!(to_api_identity_id(3), 3);
        assert_eq!(to_api_identity_id(i64::MAX), u32::MAX);
        assert_eq!(to_engine_identity_id(3), 3);
    }

    #[test]
    fn conversations_round_trip_through_the_engine() {
        for conversation in [
            Conversation::Channel { channel_id: 4 },
            Conversation::Private {
                cert_hash: "aa".into(),
            },
            Conversation::PrivateSession { session: 9 },
        ] {
            let engine = ConversationRef::from(conversation.clone());
            assert_eq!(Conversation::from(engine), conversation);
        }
    }
}
