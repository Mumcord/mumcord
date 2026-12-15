//! Conversions from protocol/store types to engine views, channel paths and error mapping.

use mumble_client_protocol::permissions;
use mumble_client_protocol::{
    Channel, CommandError, ConnectError, DenyKind, PermissionDenied, RejectReason, ServerState,
    User,
};
use mumcord_store::PersonSetting;

use super::machine::Failure;
use super::types::{
    ChannelPermissions, ChannelView, DenialKind, EngineError, ErrorKind, Right, ServerInfoView,
    UserView,
};

/// The root channel always has id 0 in Mumble.
pub const ROOT_CHANNEL: u32 = 0;

/// Channel path below the root, e.g. `["Raid", "Team 1"]`; empty for the root itself. `None`
/// when the chain never reaches the root (an unknown parent or a cyclic tree).
pub fn channel_path(state: &ServerState, id: u32) -> Option<Vec<String>> {
    let chain: Vec<&Channel> = state.ancestry(id).collect();
    if chain.last()?.parent.is_some() {
        return None;
    }
    Some(chain.iter().rev().skip(1).map(|c| c.name.clone()).collect())
}

/// Stored form of a channel path (store columns `last_channel`, `channel_path`).
pub fn join_path(path: &[String]) -> String {
    path.join("/")
}

pub fn split_path(stored: &str) -> Vec<String> {
    stored
        .split('/')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Finds a channel by its path below the root.
pub fn resolve_path(state: &ServerState, path: &[String]) -> Option<u32> {
    let mut id = ROOT_CHANNEL;
    state.channels.get(&id)?;
    for name in path {
        id = state.child_by_name(id, name)?.id;
    }
    Some(id)
}

pub fn channel_view(state: &ServerState, channel: &Channel) -> ChannelView {
    let bits = state.permissions.get(&channel.id).copied();
    let has = |bit: u32| bits.is_none_or(|b| b & bit != 0);
    let enter = match (channel.can_enter, bits) {
        (Some(can), _) => can,
        (None, Some(b)) => b & permissions::ENTER != 0,
        (None, None) => !channel.is_enter_restricted,
    };
    ChannelView {
        id: channel.id,
        parent_id: channel.parent,
        name: channel.name.clone(),
        position: channel.position,
        permissions: ChannelPermissions {
            enter,
            text_message: has(permissions::TEXT_MESSAGE),
            listen: has(permissions::LISTEN),
            register_self: channel.id == ROOT_CHANNEL
                && bits.is_some_and(|b| b & permissions::SELF_REGISTER != 0),
            speak: has(permissions::SPEAK),
            whisper: has(permissions::WHISPER),
            write: bits.is_some_and(|b| b & permissions::WRITE != 0),
            // Servers answer permission queries only for channels the client asked about; the
            // root channel's answer (sent at sync) stands in for the rest, as ACLs inherit
            // downwards. The server still checks every move.
            move_users: bits
                .or_else(|| state.permissions.get(&ROOT_CHANNEL).copied())
                .is_some_and(|b| b & permissions::MOVE != 0),
            ban: bits.is_some_and(|b| b & permissions::BAN != 0),
            // Kick is a root-only right, so the root channel's answer stands for a channel whose
            // own answer is not known yet (FR-10.1, FR-10.11).
            kick: bits
                .or_else(|| state.permissions.get(&ROOT_CHANNEL).copied())
                .is_some_and(|b| b & permissions::KICK != 0),
            // Admin rights show only once the server confirmed them for this channel (#248).
            mute_deafen: bits.is_some_and(|b| b & permissions::MUTE_DEAFEN != 0),
            make_channel: bits.is_some_and(|b| b & permissions::MAKE_CHANNEL != 0),
            make_temp_channel: bits.is_some_and(|b| b & permissions::MAKE_TEMP_CHANNEL != 0),
            link_channel: bits.is_some_and(|b| b & permissions::LINK_CHANNEL != 0),
            // Root-only rights: the root channel's answer stands in, like for Kick.
            register: bits
                .or_else(|| state.permissions.get(&ROOT_CHANNEL).copied())
                .is_some_and(|b| b & permissions::REGISTER != 0),
            reset_user_content: bits
                .or_else(|| state.permissions.get(&ROOT_CHANNEL).copied())
                .is_some_and(|b| b & permissions::RESET_USER_CONTENT != 0),
        },
        description: channel
            .description
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .map(sanitize_html),
        has_description: super::description::has_description(channel),
        max_users: channel.max_users.filter(|&n| n > 0),
        temporary: channel.temporary,
        links: channel.links.iter().copied().collect(),
        enter_restricted: channel.is_enter_restricted,
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// The comment's hash as Mumble computes it (SHA-1 of the text), so a comment sent in full and
/// one sent as a hash compare equal.
fn comment_hash(user: &User) -> Option<String> {
    use sha1::{Digest, Sha1};
    if let Some(hash) = user.comment_hash.as_deref() {
        return Some(hex(hash));
    }
    let comment = user.comment.as_deref().filter(|c| !c.is_empty())?;
    Some(hex(&Sha1::digest(comment.as_bytes())))
}

pub fn user_view(
    user: &User,
    local: PersonSetting,
    mumcord: Option<&[String]>,
    bot: Option<&crate::mumcord::Bot>,
) -> UserView {
    UserView {
        session: user.session,
        channel_id: user.channel_id,
        name: user.name.clone(),
        cert_hash: user.cert_hash.clone(),
        registered: user.user_id.is_some(),
        self_mute: user.self_mute,
        self_deaf: user.self_deaf,
        server_mute: user.mute,
        server_deaf: user.deaf,
        priority_speaker: user.priority_speaker,
        recording: user.recording,
        suppressed: user.suppress,
        listening_channel_ids: user.listening.iter().copied().collect(),
        avatar_hash: user.texture_hash.as_deref().map(hex),
        has_avatar: user.texture_hash.is_some()
            || user.texture.as_ref().is_some_and(|t| !t.is_empty()),
        has_comment: user.comment_hash.is_some()
            || user.comment.as_ref().is_some_and(|c| !c.is_empty()),
        comment_hash: comment_hash(user),
        volume: local.volume,
        local_mute: local.local_mute,
        share_volume: local.share_volume,
        mumcord_features: mumcord.map(<[String]>::to_vec),
        mumcord_bot: bot.cloned(),
    }
}

pub fn server_info_view(state: &ServerState) -> ServerInfoView {
    let info = &state.server;
    ServerInfoView {
        version: info
            .version
            .map(|v| v.to_string())
            .or_else(|| info.release.clone())
            .unwrap_or_default(),
        release: info.release.clone(),
        os: info.os.clone(),
        follow_supported: info.supports_listening(),
        welcome_text: info
            .welcome_text
            .as_deref()
            .filter(|t| !t.is_empty())
            .map(sanitize_html),
        default_channel_id: None,
        max_message_length: info.message_length.unwrap_or(0),
        max_image_message_length: info.image_message_length.unwrap_or(0),
        allow_html: info.allow_html.unwrap_or(true),
        max_bandwidth: info.max_bandwidth,
        max_users: info.max_users,
        recording_allowed: info.recording_allowed,
        server_label: None,
        server_address: None,
        server_port: None,
        tls_fingerprint: None,
        users_online: u32::try_from(state.users.len()).unwrap_or(u32::MAX),
        session_id: state.session,
        registered: state.own_user().is_some_and(|u| u.user_id.is_some()),
        current_channel_permissions: state
            .own_user()
            .and_then(|u| state.permissions.get(&u.channel_id).copied()),
        mumcord_users: 0, // Filled in by the snapshot function, which knows the Mumcord peers.
        tls_trusted: true,
        tls_issuer: None,
        tls_valid_from: None,
        tls_valid_until: None,
        tls_certificate_pem: None,
    }
}

/// Server-provided HTML is untrusted: strip scripts, handlers and remote resources.
pub use crate::chat::sanitize_html;

/// The system asks before an app may reach the local network (macOS 15, iOS 14).
const LOCAL_NETWORK_PRIVACY: bool = cfg!(any(target_os = "macos", target_os = "ios"));

/// Classifies a failed connection attempt.
pub fn connect_failure(err: &ConnectError) -> Failure {
    use ErrorKind as K;
    let e = |kind, msg: String| EngineError::new(kind, msg);
    match err {
        // macOS and iOS refuse servers on the local network until the user allows it, and the
        // refusal looks like a missing route.
        ConnectError::Io(io) if LOCAL_NETWORK_PRIVACY && is_no_route(io) => {
            Failure::Transient(e(K::LocalNetworkBlocked, err.to_string()))
        }
        ConnectError::Resolve(_)
        | ConnectError::Io(_)
        | ConnectError::Timeout
        | ConnectError::Closed => Failure::Transient(e(K::ServerUnreachable, err.to_string())),
        ConnectError::Tls(_) | ConnectError::Protocol(_) => {
            Failure::Transient(e(K::ServerUnreachable, err.to_string()))
        }
        ConnectError::InvalidAddress(_) => Failure::Fatal(e(K::InvalidInput, err.to_string())),
        ConnectError::CertificateRejected(_) => {
            Failure::Fatal(e(K::CertificateRejected, err.to_string()))
        }
        ConnectError::Rejected { reason, message } => {
            let kind = match reason {
                RejectReason::WrongServerPassword | RejectReason::WrongUserPassword => {
                    K::WrongPassword
                }
                RejectReason::UsernameInUse | RejectReason::InvalidUsername => K::NameInUse,
                RejectReason::NoCertificate | RejectReason::AuthenticatorFail => {
                    K::CertificateRejected
                }
                RejectReason::WrongVersion => K::ServerTooOld,
                RejectReason::ServerFull => K::ServerUnreachable,
                // Mumble 1.6, e.g. while the server's database is read-only.
                RejectReason::NoNewConnections => K::NoNewConnections,
                // The UI shows the server's own text for an unexplained refusal.
                RejectReason::None | RejectReason::Unknown(_) => {
                    return Failure::Fatal(e(K::PermissionDenied, message.clone()));
                }
            };
            // A full server may have room on the next attempt.
            let error = e(kind, format!("{reason:?}: {message}"));
            if *reason == RejectReason::ServerFull {
                Failure::Transient(error)
            } else {
                Failure::Fatal(error)
            }
        }
    }
}

fn is_no_route(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::HostUnreachable | std::io::ErrorKind::NetworkUnreachable
    )
}

/// Why a connection attempt failed, for the log: a category plus the OS error code where there
/// is one. Never contains addresses, host or user names, or server-provided text.
pub fn failure_reason(err: &ConnectError) -> String {
    use std::io::ErrorKind as Io;
    let with_code = |category: &str, io: &std::io::Error| match io.raw_os_error() {
        Some(code) => format!("{category} (os error {code})"),
        None => category.to_owned(),
    };
    match err {
        ConnectError::Resolve(io) => with_code("dns lookup failed", io),
        ConnectError::Io(io) => {
            let category = match io.kind() {
                Io::ConnectionRefused => "connection refused",
                Io::TimedOut => "connect timed out",
                Io::HostUnreachable => "host unreachable",
                Io::NetworkUnreachable => "network unreachable",
                Io::ConnectionReset => "connection reset",
                Io::ConnectionAborted => "connection aborted",
                Io::PermissionDenied => "permission denied",
                Io::AddrNotAvailable => "address not available",
                Io::UnexpectedEof => "closed during tls handshake",
                _ => "network error",
            };
            with_code(category, io)
        }
        ConnectError::Tls(tls) => tls_reason(tls),
        ConnectError::Protocol(_) => "protocol error".to_owned(),
        ConnectError::InvalidAddress(_) => "invalid address".to_owned(),
        ConnectError::CertificateRejected(_) => "server certificate not trusted".to_owned(),
        ConnectError::Rejected { reason, .. } => format!("rejected by server: {reason:?}"),
        ConnectError::Closed => "server closed the connection during login".to_owned(),
        ConnectError::Timeout => "login timed out".to_owned(),
    }
}

/// Only fieldless detail is kept: some rustls errors carry host names or free text.
fn tls_reason(err: &rustls::Error) -> String {
    use rustls::Error as T;
    match err {
        T::AlertReceived(alert) => format!("tls: alert received: {alert:?}"),
        T::PeerIncompatible(rustls::PeerIncompatible::ServerRejectedEncryptedClientHello(_)) => {
            "tls: peer incompatible: encrypted client hello rejected".to_owned()
        }
        T::PeerIncompatible(why) => format!("tls: peer incompatible: {why:?}"),
        T::PeerMisbehaved(why) => format!("tls: peer misbehaved: {why:?}"),
        T::InvalidCertificate(_) => "tls: invalid certificate".to_owned(),
        _ => "tls: other error".to_owned(),
    }
}

pub fn command_error(err: CommandError) -> EngineError {
    match err {
        CommandError::NotConnected => EngineError::not_connected(),
        CommandError::Unsupported { .. } => {
            EngineError::new(ErrorKind::ServerTooOld, err.to_string())
        }
    }
}

pub fn denial_error(denied: &PermissionDenied) -> EngineError {
    let kind = match denied.kind {
        DenyKind::UserName => ErrorKind::NameInUse,
        DenyKind::TextTooLong => ErrorKind::MessageTooLarge,
        DenyKind::ChannelListenerLimit | DenyKind::UserListenerLimit => {
            ErrorKind::ListenerLimitReached
        }
        _ => ErrorKind::PermissionDenied,
    };
    // Without the server's own text there is nothing readable to show; the UI words it.
    let message = denied.reason.clone().unwrap_or_default();
    EngineError::new(kind, message)
}

/// The kind of a refusal as the UI words it (#248).
pub fn denial_kind(denied: &PermissionDenied) -> DenialKind {
    match denied.kind {
        DenyKind::Text => DenialKind::Text,
        DenyKind::Permission => DenialKind::Permission,
        DenyKind::SuperUser => DenialKind::SuperUser,
        DenyKind::ChannelName => DenialKind::ChannelName,
        DenyKind::TextTooLong => DenialKind::TextTooLong,
        DenyKind::TemporaryChannel => DenialKind::TemporaryChannel,
        DenyKind::MissingCertificate => DenialKind::MissingCertificate,
        DenyKind::UserName => DenialKind::UserName,
        DenyKind::ChannelFull => DenialKind::ChannelFull,
        DenyKind::NestingLimit => DenialKind::NestingLimit,
        DenyKind::ChannelCountLimit => DenialKind::ChannelCountLimit,
        DenyKind::ChannelListenerLimit | DenyKind::UserListenerLimit => DenialKind::ListenerLimit,
        DenyKind::H9K | DenyKind::Unknown(_) => DenialKind::Unknown,
    }
}

/// The single right a refusal names; `None` for none or a combination.
pub fn right_of(bits: u32) -> Option<Right> {
    Some(match bits {
        permissions::WRITE => Right::Write,
        permissions::TRAVERSE => Right::Traverse,
        permissions::ENTER => Right::Enter,
        permissions::SPEAK => Right::Speak,
        permissions::MUTE_DEAFEN => Right::MuteDeafen,
        permissions::MOVE => Right::Move,
        permissions::MAKE_CHANNEL => Right::MakeChannel,
        permissions::LINK_CHANNEL => Right::LinkChannel,
        permissions::WHISPER => Right::Whisper,
        permissions::TEXT_MESSAGE => Right::TextMessage,
        permissions::MAKE_TEMP_CHANNEL => Right::MakeTempChannel,
        permissions::LISTEN => Right::Listen,
        permissions::KICK => Right::Kick,
        permissions::BAN => Right::Ban,
        permissions::REGISTER => Right::Register,
        permissions::SELF_REGISTER => Right::SelfRegister,
        permissions::RESET_USER_CONTENT => Right::ResetUserContent,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha1::Digest;

    #[test]
    fn a_comment_hash_is_the_same_whether_the_server_sent_the_text_or_the_hash() {
        let text = User {
            comment: Some("<b>back at 8</b>".into()),
            ..User::default()
        };
        let digest = sha1::Sha1::digest(b"<b>back at 8</b>");
        let hashed = User {
            comment_hash: Some(digest.to_vec()),
            ..User::default()
        };
        let from_text = comment_hash(&text);
        assert_eq!(from_text, Some(hex(&digest)));
        assert_eq!(comment_hash(&hashed), from_text);
        let changed = User {
            comment: Some("<b>back at 9</b>".into()),
            ..User::default()
        };
        assert_ne!(comment_hash(&changed), from_text);
        assert_eq!(comment_hash(&User::default()), None);
        let empty = User {
            comment: Some(String::new()),
            ..User::default()
        };
        assert_eq!(comment_hash(&empty), None);
    }

    #[test]
    fn the_users_recording_flag_reaches_the_view() {
        let recording = User {
            recording: true,
            ..User::default()
        };
        let view = user_view(&recording, PersonSetting::default(), None, None);
        assert!(view.recording);
        let view = user_view(&User::default(), PersonSetting::default(), None, None);
        assert!(!view.recording);
    }

    #[test]
    fn recording_allowed_keeps_not_sent_apart_from_false() {
        // FR-26.4: older servers that do not send the field allow recording.
        let mut state = ServerState::default();
        assert_eq!(server_info_view(&state).recording_allowed, None);
        state.server.recording_allowed = Some(false);
        assert_eq!(server_info_view(&state).recording_allowed, Some(false));
        state.server.recording_allowed = Some(true);
        assert_eq!(server_info_view(&state).recording_allowed, Some(true));
    }

    #[test]
    fn a_refusal_names_its_kind_and_right() {
        // #248
        assert_eq!(right_of(permissions::MOVE), Some(Right::Move));
        assert_eq!(right_of(permissions::MOVE | permissions::KICK), None);
        let denied = PermissionDenied {
            kind: DenyKind::ChannelFull,
            permission: None,
            channel_id: None,
            session: None,
            reason: None,
            name: None,
        };
        assert_eq!(denial_kind(&denied), DenialKind::ChannelFull);
    }

    fn tree() -> ServerState {
        let mut state = ServerState::default();
        for (id, parent, name) in [
            (0, None, "Root"),
            (1, Some(0), "Lobby"),
            (2, Some(0), "Raid"),
            (3, Some(2), "Team 1"),
        ] {
            state.channels.insert(
                id,
                Channel {
                    id,
                    parent,
                    name: name.into(),
                    ..Channel::default()
                },
            );
        }
        state
    }

    #[test]
    fn a_cyclic_tree_has_no_path() {
        let mut state = tree();
        state.channels.get_mut(&3).expect("team").parent = Some(3);
        assert_eq!(channel_path(&state, 3), None);
        state.channels.get_mut(&2).expect("raid").parent = Some(3);
        state.channels.get_mut(&3).expect("team").parent = Some(2);
        assert_eq!(channel_path(&state, 3), None);
    }

    #[test]
    fn paths_round_trip() {
        let state = tree();
        let path = channel_path(&state, 3).expect("path");
        assert_eq!(path, ["Raid", "Team 1"]);
        assert_eq!(join_path(&path), "Raid/Team 1");
        assert_eq!(resolve_path(&state, &split_path("Raid/Team 1")), Some(3));
        assert_eq!(resolve_path(&state, &[]), Some(ROOT_CHANNEL));
        assert_eq!(channel_path(&state, 0), Some(vec![]));
        assert_eq!(resolve_path(&state, &split_path("Raid/Nope")), None);
    }

    #[test]
    fn permissions_default_open_until_known() {
        let mut state = tree();
        let raid = state.channels[&2].clone();
        let view = channel_view(&state, &raid);
        assert!(view.permissions.enter && view.permissions.text_message);
        assert!(!view.permissions.register_self);
        assert!(view.permissions.speak && !view.permissions.write);

        state.permissions.insert(2, permissions::TRAVERSE);
        let view = channel_view(&state, &raid);
        assert!(!view.permissions.enter && !view.permissions.text_message);
        assert!(!view.permissions.speak);

        state
            .permissions
            .insert(2, permissions::WRITE | permissions::SPEAK);
        let view = channel_view(&state, &raid);
        assert!(view.permissions.write && view.permissions.speak);

        state.permissions.insert(0, permissions::SELF_REGISTER);
        let root = state.channels[&0].clone();
        assert!(channel_view(&state, &root).permissions.register_self);
    }

    #[test]
    fn move_permission_falls_back_to_the_root_answer() {
        let mut state = tree();
        let raid = state.channels[&2].clone();
        assert!(!channel_view(&state, &raid).permissions.move_users);

        state.permissions.insert(0, permissions::MOVE);
        assert!(channel_view(&state, &raid).permissions.move_users);

        state.permissions.insert(2, permissions::ENTER);
        assert!(!channel_view(&state, &raid).permissions.move_users);
    }

    #[test]
    fn channel_details_for_channel_info() {
        let mut state = tree();
        let raid = state.channels.get_mut(&2).expect("raid");
        raid.max_users = Some(10);
        raid.temporary = true;
        raid.links.extend([4, 3]);
        raid.is_enter_restricted = true;
        let view = channel_view(&state, &state.channels[&2]);
        assert_eq!(view.max_users, Some(10));
        assert!(view.temporary && view.enter_restricted);
        assert_eq!(view.links, [3, 4]);

        // Mumble sends 0 for "no limit".
        state.channels.get_mut(&2).expect("raid").max_users = Some(0);
        assert_eq!(channel_view(&state, &state.channels[&2]).max_users, None);
    }

    #[test]
    fn user_limit_zero_means_none() {
        let mut state = tree();
        assert_eq!(channel_view(&state, &state.channels[&2]).max_users, None);
        state.channels.get_mut(&2).expect("raid").max_users = Some(0);
        assert_eq!(channel_view(&state, &state.channels[&2]).max_users, None);
        state.channels.get_mut(&2).expect("raid").max_users = Some(5);
        assert_eq!(channel_view(&state, &state.channels[&2]).max_users, Some(5));
    }

    #[test]
    fn welcome_text_is_sanitized() {
        let clean = sanitize_html("<b>hi</b><script>alert(1)</script><img src=x onerror=y>");
        assert!(clean.contains("<b>hi</b>"));
        assert!(!clean.contains("script") && !clean.contains("onerror"));
    }

    #[test]
    fn reject_reasons_map_to_codes() {
        let rejected = |reason| ConnectError::Rejected {
            reason,
            message: String::new(),
        };
        assert!(matches!(
            connect_failure(&rejected(RejectReason::WrongServerPassword)),
            Failure::Fatal(e) if e.kind == ErrorKind::WrongPassword
        ));
        assert!(matches!(
            connect_failure(&rejected(RejectReason::UsernameInUse)),
            Failure::Fatal(e) if e.kind == ErrorKind::NameInUse
        ));
        assert!(matches!(
            connect_failure(&ConnectError::Timeout),
            Failure::Transient(e) if e.kind == ErrorKind::ServerUnreachable
        ));
    }

    #[test]
    fn a_server_that_takes_no_new_connections_gets_its_own_code() {
        // Mumble 1.6 refuses this way, e.g. while the database is read-only.
        let failure = connect_failure(&ConnectError::Rejected {
            reason: RejectReason::NoNewConnections,
            message: "Server is not accepting new connections".to_owned(),
        });
        assert!(matches!(
            failure,
            Failure::Fatal(e) if e.kind == ErrorKind::NoNewConnections
        ));
        // Any other unknown reason still shows the server's own text.
        let failure = connect_failure(&ConnectError::Rejected {
            reason: RejectReason::Unknown(77),
            message: "Other".to_owned(),
        });
        assert!(matches!(
            failure,
            Failure::Fatal(e) if e.kind == ErrorKind::PermissionDenied && e.message == "Other"
        ));
    }

    #[test]
    fn unexplained_rejection_shows_the_server_text() {
        let failure = connect_failure(&ConnectError::Rejected {
            reason: RejectReason::None,
            message: "Banned".to_owned(),
        });
        assert!(matches!(
            failure,
            Failure::Fatal(e) if e.kind == ErrorKind::PermissionDenied && e.message == "Banned"
        ));
    }

    #[test]
    fn no_route_points_to_local_network_permission_on_macos_and_ios_only() {
        let expected = if cfg!(any(target_os = "macos", target_os = "ios")) {
            ErrorKind::LocalNetworkBlocked
        } else {
            ErrorKind::ServerUnreachable
        };
        for kind in [
            std::io::ErrorKind::HostUnreachable,
            std::io::ErrorKind::NetworkUnreachable,
        ] {
            let failure = connect_failure(&ConnectError::Io(kind.into()));
            assert!(matches!(failure, Failure::Transient(e) if e.kind == expected));
        }
        assert!(matches!(
            connect_failure(&ConnectError::Io(std::io::ErrorKind::ConnectionRefused.into())),
            Failure::Transient(e) if e.kind == ErrorKind::ServerUnreachable
        ));
    }

    #[test]
    fn failure_reason_names_the_category() {
        use std::io::{Error, ErrorKind as Io};
        let io = |kind: Io| failure_reason(&ConnectError::Io(Error::from(kind)));
        assert_eq!(io(Io::ConnectionRefused), "connection refused");
        assert_eq!(io(Io::TimedOut), "connect timed out");
        assert_eq!(io(Io::HostUnreachable), "host unreachable");
        assert_eq!(io(Io::NetworkUnreachable), "network unreachable");
        assert_eq!(
            failure_reason(&ConnectError::Resolve(Error::other(
                "nodename nor servname"
            ))),
            "dns lookup failed"
        );
        assert_eq!(failure_reason(&ConnectError::Timeout), "login timed out");
        assert_eq!(
            failure_reason(&ConnectError::Rejected {
                reason: RejectReason::WrongServerPassword,
                message: String::new(),
            }),
            "rejected by server: WrongServerPassword"
        );
        assert_eq!(
            failure_reason(&ConnectError::Tls(rustls::Error::AlertReceived(
                rustls::AlertDescription::HandshakeFailure
            ))),
            "tls: alert received: HandshakeFailure"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn failure_reason_carries_the_os_error_code() {
        // 113 is EHOSTUNREACH on Linux.
        let err = ConnectError::Io(std::io::Error::from_raw_os_error(113));
        assert_eq!(failure_reason(&err), "host unreachable (os error 113)");
    }

    #[test]
    fn failure_reason_contains_no_personal_data() {
        let host = "alice-home.example.org";
        let errors = [
            ConnectError::InvalidAddress(host.to_owned()),
            ConnectError::Rejected {
                reason: RejectReason::UsernameInUse,
                message: "alice is already connected".to_owned(),
            },
            ConnectError::Tls(rustls::Error::InvalidCertificate(
                rustls::CertificateError::NotValidForNameContext {
                    expected: rustls::pki_types::ServerName::try_from(host).expect("valid name"),
                    presented: vec![host.to_owned()],
                },
            )),
            ConnectError::Tls(rustls::Error::General(host.to_owned())),
        ];
        for err in &errors {
            let reason = failure_reason(err);
            assert!(!reason.contains("alice"), "{reason}");
        }
    }

    #[test]
    fn every_rejection_and_transport_failure_has_its_code() {
        use ErrorKind as K;
        let kind = |err: ConnectError| match connect_failure(&err) {
            Failure::Transient(e) => (false, e.kind),
            Failure::Fatal(e) => (true, e.kind),
        };
        let rejected = |reason| ConnectError::Rejected {
            reason,
            message: String::new(),
        };
        for (reason, expected) in [
            (RejectReason::WrongUserPassword, (true, K::WrongPassword)),
            (RejectReason::InvalidUsername, (true, K::NameInUse)),
            (RejectReason::NoCertificate, (true, K::CertificateRejected)),
            (
                RejectReason::AuthenticatorFail,
                (true, K::CertificateRejected),
            ),
            (RejectReason::WrongVersion, (true, K::ServerTooOld)),
            // A full server may have room on the next attempt.
            (RejectReason::ServerFull, (false, K::ServerUnreachable)),
        ] {
            assert_eq!(kind(rejected(reason)), expected);
        }
        assert_eq!(kind(ConnectError::Closed), (false, K::ServerUnreachable));
        assert_eq!(
            kind(ConnectError::Tls(rustls::Error::DecryptError)),
            (false, K::ServerUnreachable)
        );
        assert_eq!(
            kind(ConnectError::InvalidAddress("x".into())),
            (true, K::InvalidInput)
        );
        let cert = mumble_client_protocol::ServerCert {
            chain: Vec::new(),
            sha1_hex: String::new(),
            sha256_hex: String::new(),
            issuer: None,
            valid_from: None,
            valid_until: None,
            pem: String::new(),
        };
        let rejected_cert = ConnectError::CertificateRejected(Box::new(cert));
        assert_eq!(kind(rejected_cert), (true, K::CertificateRejected));
    }

    #[test]
    fn failure_reasons_of_the_other_failures_name_only_a_category() {
        let resolve = ConnectError::Resolve(std::io::Error::from_raw_os_error(2));
        assert_eq!(failure_reason(&resolve), "dns lookup failed (os error 2)");
        for (err, reason) in [
            (
                ConnectError::Closed,
                "server closed the connection during login",
            ),
            (
                ConnectError::InvalidAddress("secret.example".into()),
                "invalid address",
            ),
            (
                ConnectError::Rejected {
                    reason: RejectReason::ServerFull,
                    message: "full".into(),
                },
                "rejected by server: ServerFull",
            ),
            (
                ConnectError::Tls(rustls::Error::DecryptError),
                "tls: other error",
            ),
            (
                ConnectError::Tls(rustls::Error::AlertReceived(
                    rustls::AlertDescription::HandshakeFailure,
                )),
                "tls: alert received: HandshakeFailure",
            ),
            (
                ConnectError::Tls(rustls::Error::PeerMisbehaved(
                    rustls::PeerMisbehaved::TooManyEmptyFragments,
                )),
                "tls: peer misbehaved: TooManyEmptyFragments",
            ),
            (
                ConnectError::Tls(rustls::Error::PeerIncompatible(
                    rustls::PeerIncompatible::NoCipherSuitesInCommon,
                )),
                "tls: peer incompatible: NoCipherSuitesInCommon",
            ),
            (
                ConnectError::Tls(rustls::Error::InvalidCertificate(
                    rustls::CertificateError::Expired,
                )),
                "tls: invalid certificate",
            ),
        ] {
            assert_eq!(failure_reason(&err), reason);
        }
        let io = |kind: std::io::ErrorKind| failure_reason(&ConnectError::Io(kind.into()));
        assert_eq!(io(std::io::ErrorKind::ConnectionReset), "connection reset");
        assert_eq!(
            io(std::io::ErrorKind::ConnectionAborted),
            "connection aborted"
        );
        assert_eq!(
            io(std::io::ErrorKind::PermissionDenied),
            "permission denied"
        );
        assert_eq!(
            io(std::io::ErrorKind::AddrNotAvailable),
            "address not available"
        );
        assert_eq!(
            io(std::io::ErrorKind::UnexpectedEof),
            "closed during tls handshake"
        );
        assert_eq!(io(std::io::ErrorKind::Other), "network error");
    }

    #[test]
    fn refusals_and_command_errors_map_to_the_ui_codes() {
        assert_eq!(
            command_error(CommandError::NotConnected).kind,
            ErrorKind::NotConnected
        );
        let old = CommandError::Unsupported {
            feature: "listening",
            required: mumble_client_protocol::MumbleVersion::new(1, 4, 0),
            server: mumble_client_protocol::MumbleVersion::new(1, 3, 0),
        };
        assert_eq!(command_error(old).kind, ErrorKind::ServerTooOld);

        let denied = |kind| PermissionDenied {
            kind,
            permission: None,
            channel_id: None,
            session: None,
            reason: Some("why".into()),
            name: None,
        };
        for (kind, error, ui) in [
            (
                DenyKind::UserName,
                ErrorKind::NameInUse,
                DenialKind::UserName,
            ),
            (
                DenyKind::TextTooLong,
                ErrorKind::MessageTooLarge,
                DenialKind::TextTooLong,
            ),
            (
                DenyKind::ChannelListenerLimit,
                ErrorKind::ListenerLimitReached,
                DenialKind::ListenerLimit,
            ),
            (
                DenyKind::UserListenerLimit,
                ErrorKind::ListenerLimitReached,
                DenialKind::ListenerLimit,
            ),
            (
                DenyKind::Text,
                ErrorKind::PermissionDenied,
                DenialKind::Text,
            ),
            (
                DenyKind::Permission,
                ErrorKind::PermissionDenied,
                DenialKind::Permission,
            ),
            (
                DenyKind::SuperUser,
                ErrorKind::PermissionDenied,
                DenialKind::SuperUser,
            ),
            (
                DenyKind::ChannelName,
                ErrorKind::PermissionDenied,
                DenialKind::ChannelName,
            ),
            (
                DenyKind::TemporaryChannel,
                ErrorKind::PermissionDenied,
                DenialKind::TemporaryChannel,
            ),
            (
                DenyKind::MissingCertificate,
                ErrorKind::PermissionDenied,
                DenialKind::MissingCertificate,
            ),
            (
                DenyKind::NestingLimit,
                ErrorKind::PermissionDenied,
                DenialKind::NestingLimit,
            ),
            (
                DenyKind::ChannelCountLimit,
                ErrorKind::PermissionDenied,
                DenialKind::ChannelCountLimit,
            ),
            (
                DenyKind::H9K,
                ErrorKind::PermissionDenied,
                DenialKind::Unknown,
            ),
            (
                DenyKind::Unknown(99),
                ErrorKind::PermissionDenied,
                DenialKind::Unknown,
            ),
        ] {
            let refusal = denied(kind);
            let e = denial_error(&refusal);
            assert_eq!((e.kind, e.message.as_str()), (error, "why"));
            assert_eq!(denial_kind(&refusal), ui);
        }
    }

    #[test]
    fn every_single_right_is_named() {
        for (bits, right) in [
            (permissions::WRITE, Right::Write),
            (permissions::TRAVERSE, Right::Traverse),
            (permissions::ENTER, Right::Enter),
            (permissions::SPEAK, Right::Speak),
            (permissions::MUTE_DEAFEN, Right::MuteDeafen),
            (permissions::MAKE_CHANNEL, Right::MakeChannel),
            (permissions::LINK_CHANNEL, Right::LinkChannel),
            (permissions::WHISPER, Right::Whisper),
            (permissions::TEXT_MESSAGE, Right::TextMessage),
            (permissions::MAKE_TEMP_CHANNEL, Right::MakeTempChannel),
            (permissions::LISTEN, Right::Listen),
            (permissions::KICK, Right::Kick),
            (permissions::BAN, Right::Ban),
            (permissions::REGISTER, Right::Register),
            (permissions::SELF_REGISTER, Right::SelfRegister),
            (permissions::RESET_USER_CONTENT, Right::ResetUserContent),
        ] {
            assert_eq!(right_of(bits), Some(right));
        }
        assert_eq!(right_of(0), None);
    }
}
