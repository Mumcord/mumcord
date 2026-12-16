//! Direct connections between Mumcord users (FR-2.35, FR-2.36).

use mumcord_engine::Engine;
use mumcord_engine::camera;
use mumcord_engine::p2p::{self as engine_p2p, ConnectionPath, RelayTransport};
use mumcord_engine::peer;
use mumcord_engine::peer::RelayRefusal as EngineRefusal;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use super::chat::rfc3339;
use super::types::{ApiError, ApiResult, ErrorCode, ServerId, SessionId, to_engine_server_id};

/// A direct connection would be used for the first time while `allowDirectConnections` is
/// still `unset`; the UI asks once and answers with `p2p_consent_decide`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct DirectConsentRequired {
    pub server_id: ServerId,
}

/// Stores the answer to `directConsentRequired` as `allowDirectConnections` and continues or
/// drops the waiting direct connection.
#[tauri::command]
pub async fn p2p_consent_decide(engine: State<'_, Engine>, allow: bool) -> ApiResult<()> {
    Ok(engine.p2p_consent_decide(allow).await?)
}

/// How a P2P connection travels (FR-4.19): "Direct", "Via relay (UDP)" or
/// "Via relay (TCP 443)".
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum P2pPath {
    Direct,
    RelayUdp,
    RelayTcp,
}

/// The open P2P connection to a person, for the connection info in the user info and the
/// screen share viewer header (FR-4.19).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct P2pLink {
    pub path: P2pPath,
    /// "IP hidden" when true, else "IP visible": this client sent no addresses and the
    /// connection goes through the relay.
    pub ip_hidden: bool,
}

/// A P2P connection to `session` opened or changed (`link` set) or closed (`null`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct P2pLinkChanged {
    pub server_id: ServerId,
    pub session: SessionId,
    pub link: Option<P2pLink>,
}

impl From<engine_p2p::P2pLink> for P2pLink {
    fn from(l: engine_p2p::P2pLink) -> Self {
        Self {
            path: match l.path {
                ConnectionPath::Direct => P2pPath::Direct,
                ConnectionPath::Relay(RelayTransport::Udp) => P2pPath::RelayUdp,
                ConnectionPath::Relay(RelayTransport::Tcp) => P2pPath::RelayTcp,
            },
            ip_hidden: l.ip_hidden,
        }
    }
}

/// The open P2P connection to `session`, or `null` without one; changes arrive as
/// `p2pLinkChanged`.
#[tauri::command]
pub fn p2p_link(
    engine: State<'_, Engine>,
    server_id: ServerId,
    session: SessionId,
) -> ApiResult<Option<P2pLink>> {
    Ok(engine
        .p2p_link(to_engine_server_id(server_id), session)
        .map(Into::into))
}

/// Why the relay refused a connection (spec 04 section 6.5).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum RelayRefusal {
    UnknownToken,
    Expired,
    NotAllowed,
    BotGone,
    RelayFull,
    PeerLimit,
    RateLimited,
    Version,
    BadRequest,
    /// The relay's owner turned off what the connection was for (FR-7.4).
    UseNotAllowed,
    /// The broadcast has no room for another viewer.
    BroadcastFull,
}

/// What the relay may be used for (FR-7.7): "Images", "Files", "Screen sharing", "Cameras".
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum RelayUse {
    Images,
    Files,
    ScreenShare,
    Cameras,
}

/// Why the relay cannot be used; the UI shows the text of FR-4.4, FR-4.11 or FR-4.14.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RelayUnavailable {
    /// "This server has no relay".
    NoRelay,
    NotConnected,
    /// The announced relay changed and is not trusted.
    Untrusted,
    /// Two relays are announced.
    Conflict,
    /// "The relay bot left the server."
    BotLeft,
    /// "The relay is not reachable right now (reported by the relay bot)."
    RelayDown,
    /// "The relay bot did not answer."
    BotNoAnswer,
    /// "The relay refused the connection: {reason}".
    Refused {
        refusal: RelayRefusal,
    },
    /// "The relay could not be reached over UDP or TCP 443."
    Unreachable,
    /// "The other person can't use the relay (older Mumcord or relay turned off)."
    PeerCannotRelay,
    Denied,
    /// "This server's relay is only available to registered users. Register on this server to
    /// use it."
    NotRegistered,
    /// "This server's relay is only available to certain groups." (#601)
    GroupNotAllowed,
    /// The relay bot doesn't know this client yet; reconnecting fixes it (#601).
    NoHello,
    PeerGone,
    RateLimited,
    RelayFull,
    /// "This server's relay doesn't allow {images / file sharing / screen sharing}" (FR-7.7).
    UseNotAllowed {
        #[serde(rename = "use")]
        relay_use: RelayUse,
    },
}

/// State of the server's relay in the server info panel (FR-4.20).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RelayStatus {
    /// No relay announced: "Mumpeer relay: No".
    None,
    Available,
    Unavailable {
        reason: RelayUnavailable,
    },
    /// "The relay of this server changed" with "Trust new relay" / "Keep blocked";
    /// `keptBlocked` once the user chose to keep it blocked.
    Untrusted {
        #[serde(rename = "keptBlocked")]
        kept_blocked: bool,
    },
    /// "Two relays are announced on this server; none is used."
    Conflict,
}

/// The relay of a connected server as the server info panel shows it (FR-4.20).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct RelayInfo {
    /// User names of the announcing relay bots ("Mumbot: Yes"); empty for "No".
    pub bots: Vec<String>,
    /// Host of the announced relay.
    pub host: Option<String>,
    pub status: RelayStatus,
    /// When the pinned relay was first accepted (RFC 3339).
    pub first_seen: Option<String>,
    /// "Relay allows: …" (FR-7.7): all uses for an older bot, empty without a relay.
    pub uses: Vec<RelayUse>,
    /// Most viewers per broadcast; `null` when the relay offers no broadcasts.
    pub broadcast_max: Option<u16>,
    /// The relay only serves registered users (#601), so a guest sees why before trying.
    pub registered_only: bool,
    /// Version of the relay software ("Mumpeer version", #959); `null` when the relay does not
    /// announce one (an older mumpeer or mumbot) and without an announced relay.
    pub version: Option<String>,
    /// The announced relay's certificate fingerprint.
    pub fingerprint: Option<String>,
    /// The trusted relay's fingerprint while a changed relay waits for trust (#600).
    pub previous_fingerprint: Option<String>,
}

/// The relay of a server changed (FR-4.20).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct RelayChanged {
    pub server_id: ServerId,
    pub info: RelayInfo,
}

impl From<EngineRefusal> for RelayRefusal {
    fn from(r: EngineRefusal) -> Self {
        match r {
            EngineRefusal::UnknownToken => Self::UnknownToken,
            EngineRefusal::Expired => Self::Expired,
            EngineRefusal::NotAllowed => Self::NotAllowed,
            EngineRefusal::BotGone => Self::BotGone,
            EngineRefusal::UseNotAllowed => Self::UseNotAllowed,
            EngineRefusal::BroadcastFull => Self::BroadcastFull,
            EngineRefusal::RelayFull => Self::RelayFull,
            EngineRefusal::PeerLimit => Self::PeerLimit,
            EngineRefusal::RateLimited => Self::RateLimited,
            EngineRefusal::Version => Self::Version,
            EngineRefusal::BadRequest => Self::BadRequest,
        }
    }
}

impl From<peer::RelayUse> for RelayUse {
    fn from(u: peer::RelayUse) -> Self {
        match u {
            peer::RelayUse::Images => Self::Images,
            // Plugin data has no UI variant until the plugin host lands (spec 09, R3a), and
            // history sync shows no relay reason of its own: it falls back to plugin data
            // silently (spec 16 FR-16.10, FR-16.13).
            peer::RelayUse::Files | peer::RelayUse::PluginData | peer::RelayUse::History => {
                Self::Files
            }
            peer::RelayUse::Camera => Self::Cameras,
            peer::RelayUse::ScreenShare => Self::ScreenShare,
        }
    }
}

impl From<peer::RelayUnavailable> for RelayUnavailable {
    fn from(r: peer::RelayUnavailable) -> Self {
        use peer::RelayUnavailable as R;
        match r {
            R::NoRelay => Self::NoRelay,
            R::NotConnected => Self::NotConnected,
            R::Untrusted => Self::Untrusted,
            R::Conflict => Self::Conflict,
            R::BotLeft => Self::BotLeft,
            R::RelayDown => Self::RelayDown,
            R::BotNoAnswer => Self::BotNoAnswer,
            R::Refused(refusal) => Self::Refused {
                refusal: refusal.into(),
            },
            R::Unreachable => Self::Unreachable,
            R::PeerCannotRelay => Self::PeerCannotRelay,
            R::Denied => Self::Denied,
            R::NotRegistered => Self::NotRegistered,
            R::GroupNotAllowed => Self::GroupNotAllowed,
            R::NoHello => Self::NoHello,
            R::PeerGone => Self::PeerGone,
            R::RateLimited => Self::RateLimited,
            R::RelayFull => Self::RelayFull,
            R::UseNotAllowed(relay_use) => Self::UseNotAllowed {
                relay_use: relay_use.into(),
            },
        }
    }
}

impl From<peer::RelayStatus> for RelayStatus {
    fn from(s: peer::RelayStatus) -> Self {
        match s {
            peer::RelayStatus::None => Self::None,
            peer::RelayStatus::Available => Self::Available,
            peer::RelayStatus::Unavailable(reason) => Self::Unavailable {
                reason: reason.into(),
            },
            peer::RelayStatus::Untrusted { kept_blocked } => Self::Untrusted { kept_blocked },
            peer::RelayStatus::Conflict => Self::Conflict,
        }
    }
}

impl From<peer::RelayInfo> for RelayInfo {
    fn from(i: peer::RelayInfo) -> Self {
        Self {
            bots: i.bots,
            host: i.host,
            status: i.status.into(),
            first_seen: i.first_seen.map(rfc3339),
            uses: i.uses.into_iter().map(Into::into).collect(),
            broadcast_max: i.broadcast_max,
            registered_only: i.registered_only,
            version: i.version,
            fingerprint: i.fingerprint,
            previous_fingerprint: i.previous_fingerprint,
        }
    }
}

/// Why camera sharing is unavailable (FR-8.4); the UI shows the text of the reason.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum CameraUnavailable {
    NoRelay,
    RelayTooOld,
    RelayDisallows,
    NeedsRelayMode,
    NoCertificate,
    NeedsDirect,
    /// This platform has no camera backend at all (FR-13.27).
    UnsupportedPlatform,
}

impl From<camera::avail::CameraUnavailable> for CameraUnavailable {
    fn from(r: camera::avail::CameraUnavailable) -> Self {
        use camera::avail::CameraUnavailable as R;
        match r {
            R::NoRelay => Self::NoRelay,
            R::RelayTooOld => Self::RelayTooOld,
            R::RelayDisallows => Self::RelayDisallows,
            R::NeedsRelayMode => Self::NeedsRelayMode,
            R::NoCertificate => Self::NoCertificate,
            R::NeedsDirect => Self::NeedsDirect,
            R::UnsupportedPlatform => Self::UnsupportedPlatform,
        }
    }
}

/// Camera sharing became available or unavailable on a server (FR-8.2); `reason` is `null`
/// when it is available.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct CameraAvailabilityChanged {
    pub server_id: ServerId,
    pub reason: Option<CameraUnavailable>,
}

/// Test command `lockScreen` (spec 08, section 10.3): simulates a screen lock, which turns the
/// camera off when "Turn my camera off when my screen locks" is on. Inert (`notImplemented`)
/// unless a debug build runs with `MUMCORD_TEST_SCREEN_LOCK=1`.
#[tauri::command]
pub fn lock_screen(engine: State<'_, Engine>) -> ApiResult<()> {
    if engine.camera_test_lock_screen() {
        Ok(())
    } else {
        Err(ApiError::new(
            ErrorCode::NotImplemented,
            "the screen-lock test hook is off",
        ))
    }
}

/// Why camera sharing is unavailable on a connected server; `null` when it is available.
#[tauri::command]
pub fn camera_unavailable(
    engine: State<'_, Engine>,
    server_id: ServerId,
) -> ApiResult<Option<CameraUnavailable>> {
    Ok(engine
        .camera_unavailable(to_engine_server_id(server_id))
        .map(Into::into))
}

/// The relay of a server for the server info panel; "no relay" when not connected.
#[tauri::command]
pub fn relay_info(engine: State<'_, Engine>, server_id: ServerId) -> ApiResult<RelayInfo> {
    Ok(engine.relay_info(to_engine_server_id(server_id)).into())
}

/// "Trust new relay": pins the changed relay of a connected server.
#[tauri::command]
pub fn relay_trust_new(engine: State<'_, Engine>, server_id: ServerId) -> ApiResult<()> {
    Ok(engine.relay_trust_new(to_engine_server_id(server_id))?)
}

/// "Keep blocked": the changed relay stays unused.
#[tauri::command]
pub fn relay_keep_blocked(engine: State<'_, Engine>, server_id: ServerId) -> ApiResult<()> {
    Ok(engine.relay_keep_blocked(to_engine_server_id(server_id))?)
}

/// "Forget relay": removes the relay pin of a server.
#[tauri::command]
pub fn relay_forget(engine: State<'_, Engine>, server_id: ServerId) -> ApiResult<()> {
    Ok(engine.relay_forget(to_engine_server_id(server_id))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disabled_use_reaches_the_ui_with_its_name() {
        let reason: RelayUnavailable =
            peer::RelayUnavailable::UseNotAllowed(peer::RelayUse::ScreenShare).into();
        assert_eq!(
            serde_json::to_value(reason).expect("json"),
            serde_json::json!({"kind": "useNotAllowed", "use": "screenShare"})
        );
        let refused: RelayRefusal = EngineRefusal::UseNotAllowed.into();
        assert_eq!(refused, RelayRefusal::UseNotAllowed);
    }

    #[test]
    fn relay_info_carries_uses_and_broadcast_size() {
        let info: RelayInfo = peer::RelayInfo {
            uses: vec![peer::RelayUse::Images, peer::RelayUse::Files],
            broadcast_max: Some(25),
            version: Some("0.3.1".to_owned()),
            ..peer::RelayInfo::default()
        }
        .into();
        assert_eq!(info.uses, [RelayUse::Images, RelayUse::Files]);
        let json = serde_json::to_value(&info).expect("json");
        assert_eq!(json["uses"], serde_json::json!(["images", "files"]));
        assert_eq!(json["broadcastMax"], 25);
        assert_eq!(json["version"], "0.3.1");
    }

    #[test]
    fn every_connection_path_has_its_name() {
        let path = |path| {
            P2pLink::from(engine_p2p::P2pLink {
                path,
                ip_hidden: true,
            })
        };
        assert_eq!(path(ConnectionPath::Direct).path, P2pPath::Direct);
        assert_eq!(
            path(ConnectionPath::Relay(RelayTransport::Udp)).path,
            P2pPath::RelayUdp
        );
        let tcp = path(ConnectionPath::Relay(RelayTransport::Tcp));
        assert_eq!(tcp.path, P2pPath::RelayTcp);
        assert!(tcp.ip_hidden);
    }

    #[test]
    fn every_refusal_keeps_its_meaning() {
        let refusals: Vec<RelayRefusal> = [
            EngineRefusal::UnknownToken,
            EngineRefusal::Expired,
            EngineRefusal::NotAllowed,
            EngineRefusal::BotGone,
            EngineRefusal::UseNotAllowed,
            EngineRefusal::BroadcastFull,
            EngineRefusal::RelayFull,
            EngineRefusal::PeerLimit,
            EngineRefusal::RateLimited,
            EngineRefusal::Version,
            EngineRefusal::BadRequest,
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        assert_eq!(
            refusals,
            [
                RelayRefusal::UnknownToken,
                RelayRefusal::Expired,
                RelayRefusal::NotAllowed,
                RelayRefusal::BotGone,
                RelayRefusal::UseNotAllowed,
                RelayRefusal::BroadcastFull,
                RelayRefusal::RelayFull,
                RelayRefusal::PeerLimit,
                RelayRefusal::RateLimited,
                RelayRefusal::Version,
                RelayRefusal::BadRequest,
            ]
        );
    }

    #[test]
    fn every_reason_a_relay_is_unavailable_keeps_its_meaning() {
        use peer::RelayUnavailable as R;
        let reasons: Vec<RelayUnavailable> = [
            R::NoRelay,
            R::NotConnected,
            R::Untrusted,
            R::Conflict,
            R::BotLeft,
            R::RelayDown,
            R::BotNoAnswer,
            R::Refused(EngineRefusal::Expired),
            R::Unreachable,
            R::PeerCannotRelay,
            R::Denied,
            R::NotRegistered,
            R::GroupNotAllowed,
            R::NoHello,
            R::PeerGone,
            R::RateLimited,
            R::RelayFull,
            R::UseNotAllowed(peer::RelayUse::Camera),
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        assert_eq!(
            reasons,
            [
                RelayUnavailable::NoRelay,
                RelayUnavailable::NotConnected,
                RelayUnavailable::Untrusted,
                RelayUnavailable::Conflict,
                RelayUnavailable::BotLeft,
                RelayUnavailable::RelayDown,
                RelayUnavailable::BotNoAnswer,
                RelayUnavailable::Refused {
                    refusal: RelayRefusal::Expired
                },
                RelayUnavailable::Unreachable,
                RelayUnavailable::PeerCannotRelay,
                RelayUnavailable::Denied,
                RelayUnavailable::NotRegistered,
                RelayUnavailable::GroupNotAllowed,
                RelayUnavailable::NoHello,
                RelayUnavailable::PeerGone,
                RelayUnavailable::RateLimited,
                RelayUnavailable::RelayFull,
                RelayUnavailable::UseNotAllowed {
                    relay_use: RelayUse::Cameras
                },
            ]
        );
    }

    #[test]
    fn relay_uses_and_states_keep_their_meaning() {
        let uses: Vec<RelayUse> = [
            peer::RelayUse::Images,
            peer::RelayUse::Files,
            peer::RelayUse::PluginData,
            peer::RelayUse::History,
            peer::RelayUse::Camera,
            peer::RelayUse::ScreenShare,
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        assert_eq!(
            uses,
            [
                RelayUse::Images,
                RelayUse::Files,
                RelayUse::Files,
                RelayUse::Files,
                RelayUse::Cameras,
                RelayUse::ScreenShare,
            ]
        );
        let states: Vec<RelayStatus> = [
            peer::RelayStatus::None,
            peer::RelayStatus::Available,
            peer::RelayStatus::Unavailable(peer::RelayUnavailable::NoRelay),
            peer::RelayStatus::Untrusted { kept_blocked: true },
            peer::RelayStatus::Conflict,
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        assert_eq!(
            states,
            [
                RelayStatus::None,
                RelayStatus::Available,
                RelayStatus::Unavailable {
                    reason: RelayUnavailable::NoRelay
                },
                RelayStatus::Untrusted { kept_blocked: true },
                RelayStatus::Conflict,
            ]
        );
        let info = RelayInfo::from(peer::RelayInfo {
            first_seen: Some(0),
            ..peer::RelayInfo::default()
        });
        assert_eq!(info.first_seen, Some(rfc3339(0)));
    }

    #[test]
    fn every_reason_the_camera_is_unavailable_keeps_its_meaning() {
        use camera::avail::CameraUnavailable as R;
        let reasons: Vec<CameraUnavailable> = [
            R::NoRelay,
            R::RelayTooOld,
            R::RelayDisallows,
            R::NeedsRelayMode,
            R::NoCertificate,
            R::NeedsDirect,
            R::UnsupportedPlatform,
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        assert_eq!(
            reasons,
            [
                CameraUnavailable::NoRelay,
                CameraUnavailable::RelayTooOld,
                CameraUnavailable::RelayDisallows,
                CameraUnavailable::NeedsRelayMode,
                CameraUnavailable::NoCertificate,
                CameraUnavailable::NeedsDirect,
                CameraUnavailable::UnsupportedPlatform,
            ]
        );
    }

    #[test]
    fn without_a_connection_there_is_no_link_and_no_relay() {
        let t = crate::test_support::TestApp::new();
        assert_eq!(p2p_link(t.engine(), 1, 5).expect("link"), None);
        let info = relay_info(t.engine(), 1).expect("relay");
        assert_eq!(info.status, RelayStatus::None);
        assert!(info.bots.is_empty());
        camera_unavailable(t.engine(), 1).expect("camera");
        let codes = [
            relay_trust_new(t.engine(), 1).expect_err("trust").code,
            relay_keep_blocked(t.engine(), 1)
                .expect_err("keep blocked")
                .code,
        ];
        assert!(
            codes.iter().all(|c| *c == ErrorCode::NotConnected),
            "{codes:?}"
        );
        relay_forget(t.engine(), 1).expect("nothing to forget");
        assert_eq!(
            lock_screen(t.engine()).expect_err("hook off").code,
            ErrorCode::NotImplemented
        );
        t.block_on(p2p_consent_decide(t.engine(), false))
            .expect("nothing to decide");
    }
}
