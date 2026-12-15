//! YouTube watch party in the user's voice channel (FR-2.39 – FR-2.41, FR-2.69, Beta).

use mumcord_engine::Engine;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use super::types::{
    ApiError, ApiResult, ChannelId, ErrorCode, ServerId, SessionId, to_engine_server_id,
};
use crate::watch_player::PlayerServer;

/// A playback command shared with the party; positions are milliseconds into the video.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WatchCommand {
    #[serde(rename_all = "camelCase")]
    Play { position_ms: u32 },
    #[serde(rename_all = "camelCase")]
    Pause { position_ms: u32 },
    #[serde(rename_all = "camelCase")]
    Seek { position_ms: u32 },
}

/// Who did what last, for the "Anna paused" line.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct WatchAction {
    pub session: SessionId,
    pub command: WatchCommand,
}

/// A video waiting in the party's playlist (FR-2.69).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistEntry {
    pub id: u32,
    pub video_id: String,
    pub added_by: SessionId,
    /// Their name when the entry arrived, for when they have left the server since.
    pub added_by_name: Option<String>,
}

/// One video that already played, for the previous button (issue #163).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct HistoryItem {
    pub id: u32,
    pub video_id: String,
}

/// Where one participant's player last said it is (issue #163).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct ParticipantPosition {
    pub session: SessionId,
    pub position_ms: u32,
    /// How old the report was when the view was made, in milliseconds.
    pub age_ms: u32,
    /// The state that player reported for itself, not the party's.
    pub playing: bool,
    pub buffering: bool,
}

/// The running party in the voice channel.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct WatchParty {
    pub channel_id: ChannelId,
    pub video_id: String,
    pub playing: bool,
    pub position_ms: u32,
    pub participants: Vec<SessionId>,
    pub last_action: Option<WatchAction>,
    /// Whether the user joined; otherwise the party is an invitation ("Join watch party").
    pub joined: bool,
    /// Entry id of the video playing; 0 for the one the party started with.
    pub current_entry: u32,
    /// What plays next, in order.
    pub playlist: Vec<PlaylistEntry>,
    /// Who skipped to the current video ("Anna skipped"), until the next playback command.
    pub skipped_by: Option<SessionId>,
    /// Where each participant last reported being (issue #163).
    pub positions: Vec<ParticipantPosition>,
    /// Who started the party (the crown in the watching list, issue #163).
    pub host: SessionId,
    /// What played before the current video, oldest first (issue #163).
    pub history: Vec<HistoryItem>,
}

/// The party on the server started, changed or ended (`party` is `null`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct WatchPartyChanged {
    pub server_id: ServerId,
    pub party: Option<WatchParty>,
}

impl From<mumcord_engine::WatchCommand> for WatchCommand {
    fn from(c: mumcord_engine::WatchCommand) -> Self {
        use mumcord_engine::WatchCommand as E;
        match c {
            E::Play { position_ms } => Self::Play { position_ms },
            E::Pause { position_ms } => Self::Pause { position_ms },
            E::Seek { position_ms } => Self::Seek { position_ms },
        }
    }
}

impl From<WatchCommand> for mumcord_engine::WatchCommand {
    fn from(c: WatchCommand) -> Self {
        match c {
            WatchCommand::Play { position_ms } => Self::Play { position_ms },
            WatchCommand::Pause { position_ms } => Self::Pause { position_ms },
            WatchCommand::Seek { position_ms } => Self::Seek { position_ms },
        }
    }
}

impl From<mumcord_engine::WatchPartyView> for WatchParty {
    fn from(v: mumcord_engine::WatchPartyView) -> Self {
        Self {
            channel_id: v.channel_id,
            video_id: v.video_id,
            playing: v.playing,
            position_ms: v.position_ms,
            participants: v.participants,
            last_action: v.last_action.map(|a| WatchAction {
                session: a.session,
                command: a.command.into(),
            }),
            joined: v.joined,
            current_entry: v.current_entry,
            playlist: v
                .playlist
                .into_iter()
                .map(|e| PlaylistEntry {
                    id: e.id,
                    video_id: e.video_id,
                    added_by: e.added_by,
                    added_by_name: e.added_by_name,
                })
                .collect(),
            skipped_by: v.skipped_by,
            positions: v
                .positions
                .into_iter()
                .map(|p| ParticipantPosition {
                    session: p.session,
                    position_ms: p.position_ms,
                    age_ms: p.age_ms,
                    playing: p.playing,
                    buffering: p.buffering,
                })
                .collect(),
            host: v.host,
            history: v
                .history
                .into_iter()
                .map(|h| HistoryItem {
                    id: h.id,
                    video_id: h.v,
                })
                .collect(),
        }
    }
}

/// Starts a party for the YouTube video and invites the Mumcord users in the user's channel.
#[tauri::command]
pub fn watch_party_start(
    engine: State<'_, Engine>,
    server_id: ServerId,
    video_id: String,
) -> ApiResult<WatchParty> {
    Ok(engine
        .watch_party_start(to_engine_server_id(server_id), &video_id)?
        .into())
}

/// Joins the party the user was invited to; its position is the current one.
#[tauri::command]
pub fn watch_party_join(engine: State<'_, Engine>, server_id: ServerId) -> ApiResult<WatchParty> {
    Ok(engine
        .watch_party_join(to_engine_server_id(server_id))?
        .into())
}

/// Sends a playback command to everyone in the party.
#[tauri::command]
pub fn watch_party_command(
    engine: State<'_, Engine>,
    server_id: ServerId,
    command: WatchCommand,
) -> ApiResult<()> {
    Ok(engine.watch_party_command(to_engine_server_id(server_id), command.into())?)
}

/// Where the user's player is, for the sync list (issue #163): remembered and told to the others.
#[tauri::command]
pub fn watch_party_report(
    engine: State<'_, Engine>,
    server_id: ServerId,
    position_ms: u32,
    playing: bool,
    buffering: bool,
) -> ApiResult<()> {
    Ok(engine.watch_party_report(
        to_engine_server_id(server_id),
        position_ms,
        playing,
        buffering,
    )?)
}

/// Leaves the party (also happens when leaving the channel).
#[tauri::command]
pub fn watch_party_leave(engine: State<'_, Engine>, server_id: ServerId) -> ApiResult<()> {
    Ok(engine.watch_party_leave(to_engine_server_id(server_id))?)
}

/// The party in the user's channel, if any (for a view opened after the last event).
#[tauri::command]
pub fn watch_party_get(
    engine: State<'_, Engine>,
    server_id: ServerId,
) -> ApiResult<Option<WatchParty>> {
    Ok(engine
        .watch_party(to_engine_server_id(server_id))
        .map(Into::into))
}

/// Adds a YouTube video to the end of the party's playlist; returns the entry id.
#[tauri::command]
pub fn watch_party_add(
    engine: State<'_, Engine>,
    server_id: ServerId,
    video_id: String,
) -> ApiResult<u32> {
    Ok(engine.watch_party_add(to_engine_server_id(server_id), &video_id)?)
}

/// Removes an entry from the party's playlist.
#[tauri::command]
pub fn watch_party_remove(
    engine: State<'_, Engine>,
    server_id: ServerId,
    entry: u32,
) -> ApiResult<()> {
    Ok(engine.watch_party_remove(to_engine_server_id(server_id), entry)?)
}

/// Moves an entry of the party's playlist to `index` (0 plays next).
#[tauri::command]
pub fn watch_party_move(
    engine: State<'_, Engine>,
    server_id: ServerId,
    entry: u32,
    index: u32,
) -> ApiResult<()> {
    let index = usize::try_from(index).unwrap_or(usize::MAX);
    Ok(engine.watch_party_move(to_engine_server_id(server_id), entry, index)?)
}

/// Goes on from entry `from` to the next playlist entry for everyone: at the end of a video,
/// or at once with `skip`.
#[tauri::command]
pub fn watch_party_next(
    engine: State<'_, Engine>,
    server_id: ServerId,
    from: u32,
    skip: bool,
) -> ApiResult<()> {
    Ok(engine.watch_party_next(to_engine_server_id(server_id), from, skip)?)
}

/// Goes back to the video that played before the current one for everyone (issue #163).
#[tauri::command]
pub fn watch_party_previous(engine: State<'_, Engine>, server_id: ServerId) -> ApiResult<()> {
    Ok(engine.watch_party_previous(to_engine_server_id(server_id))?)
}

/// URL of the loopback page that hosts the party's YouTube player (FR-2.41a); starts its server
/// on first use. It stops by itself once the user is in no party and no chat embed plays.
#[tauri::command]
pub async fn watch_party_player_url(player: State<'_, PlayerServer>) -> ApiResult<String> {
    player
        .party_url()
        .map_err(|e| ApiError::new(ErrorCode::Io, format!("player server: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mumcord_engine::watch_party::ParticipantPosition as EnginePosition;
    use mumcord_engine::{
        HistoryItem as EngineHistoryItem, PlaylistEntry as EngineEntry,
        WatchAction as EngineAction, WatchCommand as EngineCommand, WatchPartyView,
    };
    use tauri::Manager;

    #[test]
    fn watch_commands_round_trip_with_their_position() {
        for command in [
            WatchCommand::Play { position_ms: 1 },
            WatchCommand::Pause { position_ms: 2 },
            WatchCommand::Seek { position_ms: 3 },
        ] {
            let engine = EngineCommand::from(command.clone());
            assert_eq!(WatchCommand::from(engine), command);
        }
    }

    #[test]
    fn a_party_view_keeps_playlist_positions_and_history() {
        let party = WatchParty::from(WatchPartyView {
            channel_id: 4,
            video_id: "dQw4w9WgXcQ".into(),
            playing: true,
            position_ms: 61_000,
            participants: vec![1, 2],
            last_action: Some(EngineAction {
                session: 2,
                command: EngineCommand::Seek {
                    position_ms: 60_000,
                },
            }),
            joined: true,
            current_entry: 7,
            playlist: vec![EngineEntry {
                id: 7,
                video_id: "dQw4w9WgXcQ".into(),
                added_by: 1,
                added_by_name: Some("Anna".into()),
            }],
            skipped_by: Some(2),
            positions: vec![EnginePosition {
                session: 2,
                position_ms: 60_500,
                age_ms: 300,
                playing: true,
                buffering: false,
            }],
            host: 1,
            history: vec![EngineHistoryItem {
                id: 6,
                v: "abcdefghijk".into(),
            }],
        });
        assert_eq!(
            party.last_action,
            Some(WatchAction {
                session: 2,
                command: WatchCommand::Seek {
                    position_ms: 60_000
                },
            })
        );
        assert_eq!(
            party.playlist,
            [PlaylistEntry {
                id: 7,
                video_id: "dQw4w9WgXcQ".into(),
                added_by: 1,
                added_by_name: Some("Anna".into()),
            }]
        );
        assert_eq!(
            party.positions,
            [ParticipantPosition {
                session: 2,
                position_ms: 60_500,
                age_ms: 300,
                playing: true,
                buffering: false,
            }]
        );
        assert_eq!(
            party.history,
            [HistoryItem {
                id: 6,
                video_id: "abcdefghijk".into(),
            }]
        );
        assert_eq!((party.host, party.skipped_by), (1, Some(2)));
    }

    #[test]
    fn party_commands_need_a_connection() {
        let t = crate::test_support::TestApp::new();
        let code = |e: ApiError| e.code;
        assert_eq!(
            code(watch_party_start(t.engine(), 1, "no id".into()).expect_err("bad id")),
            ErrorCode::InvalidInput
        );
        let codes = [
            code(watch_party_start(t.engine(), 1, "dQw4w9WgXcQ".into()).expect_err("start")),
            code(watch_party_join(t.engine(), 1).expect_err("join")),
            code(
                watch_party_command(t.engine(), 1, WatchCommand::Play { position_ms: 0 })
                    .expect_err("command"),
            ),
            code(watch_party_report(t.engine(), 1, 0, true, false).expect_err("report")),
            code(watch_party_leave(t.engine(), 1).expect_err("leave")),
            code(watch_party_add(t.engine(), 1, "dQw4w9WgXcQ".into()).expect_err("add")),
            code(watch_party_remove(t.engine(), 1, 1).expect_err("remove")),
            code(watch_party_move(t.engine(), 1, 1, u32::MAX).expect_err("move")),
            code(watch_party_next(t.engine(), 1, 1, true).expect_err("next")),
            code(watch_party_previous(t.engine(), 1).expect_err("previous")),
        ];
        assert_eq!(codes, [ErrorCode::NotConnected; 10]);
        assert_eq!(watch_party_get(t.engine(), 1).expect("get"), None);
    }

    #[test]
    fn the_player_page_is_served_on_loopback() {
        let t = crate::test_support::TestApp::new();
        t.app.manage(PlayerServer::default());
        let url = t
            .block_on(watch_party_player_url(t.app.state()))
            .expect("player url");
        assert!(url.starts_with("http://localhost:"), "{url}");
        let again = t
            .block_on(watch_party_player_url(t.app.state()))
            .expect("player url");
        assert_eq!(url, again, "one server for the party");
    }
}
