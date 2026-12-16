//! Connection quality, client and OS of people from Mumble UserStats (FR-2.25 – FR-2.27).

use mumcord_engine::{Engine, RollingStatsView, UserStatsView};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use super::session::Transport;
use super::types::{ApiResult, ServerId, SessionId, to_engine_server_id};

/// One person's connection figures; a field is `null` when the server did not return it
/// (loss, late and bandwidth only for the own channel, client and OS only for the own user or
/// to admins).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct UserStats {
    /// Average ping of the transport the person's voice uses.
    pub ping_ms: Option<f32>,
    pub transport: Option<Transport>,
    /// Lost voice packets in both directions since the person connected, 0–100.
    pub loss_percent: Option<f32>,
    /// Late voice packets in both directions since the person connected, 0–100.
    pub late_percent: Option<f32>,
    pub bandwidth_kbps: Option<u32>,
    /// Loss and late packets over the server's recent time window; `null` unless the server is
    /// Mumble 1.6 or newer and sent them.
    pub rolling: Option<RollingUserStats>,
    /// Client release, e.g. "Mumble 1.5.735" or "Mumcord 1.2.0". Untrusted: render as plain
    /// text (control characters already removed, at most 64 characters).
    pub client_release: Option<String>,
    /// Protocol version of the client, e.g. "1.5.735".
    pub client_version: Option<String>,
    /// Operating system and its version; untrusted plain text like `client_release`.
    pub os: Option<String>,
    pub os_version: Option<String>,
}

/// Voice packet figures within the last `windowSecs` seconds (the length is a server setting),
/// in both directions like `lossPercent` and `latePercent` of [`UserStats`].
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct RollingUserStats {
    pub window_secs: u32,
    /// 0–100; `null` when no voice packet was counted within the window.
    pub loss_percent: Option<f32>,
    /// 0–100; `null` when no voice packet was counted within the window.
    pub late_percent: Option<f32>,
}

impl From<RollingStatsView> for RollingUserStats {
    fn from(v: RollingStatsView) -> Self {
        Self {
            window_secs: v.window_secs,
            loss_percent: v.loss_percent,
            late_percent: v.late_percent,
        }
    }
}

impl From<UserStatsView> for UserStats {
    fn from(v: UserStatsView) -> Self {
        Self {
            ping_ms: v.ping_ms,
            transport: v.transport.map(Into::into),
            loss_percent: v.loss_percent,
            late_percent: v.late_percent,
            bandwidth_kbps: v.bandwidth_kbps,
            rolling: v.rolling.map(Into::into),
            client_release: v.client_release,
            client_version: v.client_version,
            os: v.os,
            os_version: v.os_version,
        }
    }
}

/// New UserStats arrived for a person on the server.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct UserStatsChanged {
    pub server_id: ServerId,
    pub session: SessionId,
    pub stats: UserStats,
}

/// Tells the engine which people of the server are visible right now; it requests their
/// UserStats at a paced rate (at most one request every 2 s per server, people in the user's
/// channel first, each person at most every 30 s) and emits `userStatsChanged`. An empty list
/// stops the requests. Fails with `notConnected` if the server is not connected.
#[tauri::command]
pub fn user_stats_watch(
    engine: State<'_, Engine>,
    server_id: ServerId,
    sessions: Vec<SessionId>,
) -> ApiResult<()> {
    Ok(engine.user_stats_watch(to_engine_server_id(server_id), sessions)?)
}

#[cfg(test)]
mod tests {
    use super::super::types::ErrorCode;
    use super::*;
    use mumcord_engine::VoiceTransportKind;

    #[test]
    fn stats_keep_the_rolling_window_and_the_client() {
        let stats = UserStats::from(UserStatsView {
            session: 3,
            ping_ms: Some(23.5),
            transport: Some(VoiceTransportKind::Udp),
            loss_percent: Some(1.5),
            late_percent: None,
            bandwidth_kbps: Some(40),
            rolling: Some(RollingStatsView {
                window_secs: 300,
                loss_percent: Some(0.5),
                late_percent: Some(0.25),
            }),
            client_release: Some("Mumble 1.5.735".into()),
            client_version: Some("1.5.735".into()),
            os: Some("Linux".into()),
            os_version: Some("6.1".into()),
        });
        assert_eq!(stats.transport, Some(Transport::Udp));
        assert_eq!(
            stats.rolling,
            Some(RollingUserStats {
                window_secs: 300,
                loss_percent: Some(0.5),
                late_percent: Some(0.25),
            })
        );
        assert_eq!(stats.client_release.as_deref(), Some("Mumble 1.5.735"));
        assert_eq!(stats.os_version.as_deref(), Some("6.1"));
    }

    #[test]
    fn watching_needs_a_connection() {
        let t = crate::test_support::TestApp::new();
        assert_eq!(
            user_stats_watch(t.engine(), 1, vec![2])
                .expect_err("no connection")
                .code,
            ErrorCode::NotConnected
        );
    }
}
