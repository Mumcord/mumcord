//! "Now gaming" status shared with others on the server (FR-1.59).

use mumcord_engine::Engine;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use super::types::{ApiError, ApiResult, ErrorCode, ServerId, to_engine_server_id};

/// A game someone plays. `name` is plain text, never HTML. `playedMs` is the play time when the
/// event or answer was sent; advance it with the local clock from the moment it arrived.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct NowGaming {
    pub name: String,
    /// An icon can be loaded with `now_gaming_icon`.
    pub has_icon: bool,
    pub played_ms: u32,
    /// The person's game exposes a server to join (`now_gaming_join`).
    pub can_join: bool,
}

/// Whether this platform can look for games, and the own game as currently shared.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct NowGamingStatus {
    pub supported: bool,
    /// `null` while the setting is off or no game runs.
    pub game: Option<NowGaming>,
}

/// A person started, changed or stopped sharing the game they play (`game: null`). Also sent
/// with the own session while the own game is shared (it never comes back from the server).
/// Forget all games on a new `serverSynced` and when a person leaves.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct NowGamingChanged {
    pub server_id: ServerId,
    pub session: u32,
    pub game: Option<NowGaming>,
}

impl From<mumcord_engine::NowGamingView> for NowGaming {
    fn from(v: mumcord_engine::NowGamingView) -> Self {
        Self {
            name: v.name,
            has_icon: v.has_icon,
            played_ms: u32::try_from(v.played_ms).unwrap_or(u32::MAX),
            can_join: v.can_join,
        }
    }
}

/// Platform support and the own shared game (for the settings).
#[tauri::command]
pub fn now_gaming_status(engine: State<'_, Engine>) -> ApiResult<NowGamingStatus> {
    Ok(NowGamingStatus {
        supported: crate::now_gaming::SUPPORTED,
        game: engine.now_gaming_local().map(Into::into),
    })
}

/// Icon of a person's game on the server (or the own one) as a small `data:` URL, fetched from the Steam CDN
/// and re-encoded by the engine; `null` when link previews are off (nothing is fetched then)
/// or there is none.
#[tauri::command]
pub async fn now_gaming_icon(
    engine: State<'_, Engine>,
    server_id: ServerId,
    session: u32,
) -> ApiResult<Option<String>> {
    Ok(engine
        .now_gaming_icon(to_engine_server_id(server_id), session)
        .await)
}

/// Opens the person's game server in Steam (`steam://connect/<host:port>`). Only links the
/// engine validated are opened; ask the user to confirm first. `NotFound` when the person
/// shares no join target (any more).
#[tauri::command]
pub fn now_gaming_join(
    engine: State<'_, Engine>,
    server_id: ServerId,
    session: u32,
) -> ApiResult<()> {
    let link = engine
        .now_gaming_join_link(to_engine_server_id(server_id), session)
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "no game to join"))?;
    tracing::info!("now gaming: opening a join link");
    crate::browser::open_url(&link).map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestApp;

    #[test]
    fn a_game_played_too_long_for_a_u32_shows_the_maximum() {
        let game = NowGaming::from(mumcord_engine::NowGamingView {
            name: "Factorio".into(),
            has_icon: true,
            played_ms: u64::MAX,
            can_join: true,
        });
        assert_eq!(game.name, "Factorio");
        assert!(game.has_icon && game.can_join);
        assert_eq!(game.played_ms, u32::MAX);
    }

    #[test]
    fn nothing_is_played_or_joinable_without_a_connection() {
        let t = TestApp::new();
        let status = now_gaming_status(t.engine()).expect("status");
        assert_eq!(status.supported, crate::now_gaming::SUPPORTED);
        assert_eq!(status.game, None);
        let icon = t.block_on(now_gaming_icon(t.engine(), 1, 5)).expect("icon");
        assert_eq!(icon, None);
        let join = now_gaming_join(t.engine(), 1, 5).expect_err("join");
        assert_eq!(join.code, ErrorCode::NotFound);
    }
}
