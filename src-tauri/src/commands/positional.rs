//! Positional audio status and the official game plugins (FR-1.41–1.43, FR-1.72). The switch
//! and the distances live in the settings record (`settings_update`); so do the enabled
//! plugins, but they are changed through `game_plugin_set_enabled` and `game_plugin_approve`
//! (spec 19 section 16).

use std::path::PathBuf;

use mumcord_engine::Engine;
use mumcord_engine::game_plugins::{
    self as engine_game, FolderKind, GamePluginCandidate, GamePluginError, GamePluginManager,
    GamePluginOrigin, GamePluginView, GamePluginsConfig,
};
use mumcord_engine::positional_sources::{LinkSource, PositionSource};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use super::types::{ApiError, ApiResult, ErrorCode, ServerId};

/// What the settings show (FR-1.43) and who gets the "3D" icon (FR-1.72).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PositionalStatus {
    pub enabled: bool,
    /// The source delivering positions right now ("Mumble Link" or a plugin name); `null` while
    /// no game delivers any. Plain text.
    pub source: Option<String>,
    /// The game's own name, if it reports one. Plain text.
    pub game: Option<String>,
    /// Sessions currently sending positions, the own one included.
    pub senders: Vec<u32>,
}

/// Positional audio was switched or the game delivering positions changed. `senders` is a
/// snapshot; follow `PositionalSendingChanged` afterwards.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct PositionalStatusChanged {
    pub status: PositionalStatus,
}

/// A person (or the user, with the own session) started or stopped sending positions: show or
/// hide the "3D" icon. Forget all on a new `serverSynced` and when a person leaves.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct PositionalSendingChanged {
    pub server_id: ServerId,
    pub session: u32,
    pub sending: bool,
}

impl From<mumcord_engine::PositionalStatus> for PositionalStatus {
    fn from(s: mumcord_engine::PositionalStatus) -> Self {
        Self {
            enabled: s.enabled,
            source: s.source,
            game: s.game,
            senders: s.senders,
        }
    }
}

/// The current positional audio status.
#[tauri::command]
pub fn positional_status(engine: State<'_, Engine>) -> ApiResult<PositionalStatus> {
    Ok(engine.positional_status().into())
}

/// Direction of a person seen from the listener, in eight 45° sectors (FR-25.4).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PositionalSector {
    Ahead,
    AheadRight,
    Right,
    BehindRight,
    Behind,
    BehindLeft,
    Left,
    AheadLeft,
}

/// Whether a person is 2 m or more above or below the listener (FR-25.4).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PositionalHeight {
    Level,
    Above,
    Below,
}

/// A person whose voice is placed around the user (FR-25.4–FR-25.7). Distances in metres.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PositionalPerson {
    pub session: u32,
    /// Plain text from the server.
    pub name: String,
    /// To the right of the view (negative: left); the "Facing up" map.
    pub side: f32,
    /// In the view direction (negative: behind); the "Facing up" map.
    pub ahead: f32,
    /// Along the game's X axis; the "North up" map.
    pub east: f32,
    /// Along the game's Z axis; the "North up" map.
    pub north: f32,
    pub distance: f32,
    pub sector: PositionalSector,
    pub height: PositionalHeight,
    /// At most the maximum distance away: drawn on the map.
    pub in_range: bool,
    pub seconds_since_heard: u32,
    /// Heard more than 3 seconds ago: drawn faded with "Last heard".
    pub stale: bool,
}

/// Position and view direction (x, y, z) of the own avatar or camera.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PositionalPose {
    pub position: [f32; 3],
    pub front: [f32; 3],
}

/// The own raw game data for "Details" (FR-25.10). Shown only to the user.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PositionalOwn {
    pub avatar: PositionalPose,
    pub camera: PositionalPose,
    /// Plain text.
    pub context: String,
    /// Plain text.
    pub identity: String,
}

/// What the positional audio viewer shows (spec 25).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PositionalViewer {
    pub enabled: bool,
    /// As in `PositionalStatus`; `null` while no game delivers positions.
    pub source: Option<String>,
    pub game: Option<String>,
    /// A voice server is connected.
    pub connected: bool,
    pub min_distance: f32,
    pub max_distance: f32,
    /// The view direction in radians clockwise from the game's forward axis; `null` without a
    /// game.
    pub heading: Option<f32>,
    pub own: Option<PositionalOwn>,
    /// Alphabetical, people out of range last.
    pub people: Vec<PositionalPerson>,
}

/// The open viewer's snapshot changed; at most 10 per second, only while it is open
/// (FR-25.16).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct PositionalViewerUpdated {
    pub viewer: PositionalViewer,
}

impl From<mumcord_engine::positional::viewer::ViewerSnapshot> for PositionalViewer {
    fn from(s: mumcord_engine::positional::viewer::ViewerSnapshot) -> Self {
        use mumcord_engine::positional::viewer::{Height, Sector};
        let pose = |p: mumcord_engine::positional::viewer::ViewerPose| PositionalPose {
            position: p.position,
            front: p.front,
        };
        Self {
            enabled: s.enabled,
            source: s.source,
            game: s.game,
            connected: s.connected,
            min_distance: s.min_distance,
            max_distance: s.max_distance,
            heading: s.heading,
            own: s.own.map(|o| PositionalOwn {
                avatar: pose(o.avatar),
                camera: pose(o.camera),
                context: o.context,
                identity: o.identity,
            }),
            people: s
                .people
                .into_iter()
                .map(|p| {
                    let r = p.relative;
                    PositionalPerson {
                        session: p.session,
                        name: p.name,
                        side: r.side,
                        ahead: r.ahead,
                        east: r.east,
                        north: r.north,
                        distance: r.distance,
                        sector: match r.sector {
                            Sector::Ahead => PositionalSector::Ahead,
                            Sector::AheadRight => PositionalSector::AheadRight,
                            Sector::Right => PositionalSector::Right,
                            Sector::BehindRight => PositionalSector::BehindRight,
                            Sector::Behind => PositionalSector::Behind,
                            Sector::BehindLeft => PositionalSector::BehindLeft,
                            Sector::Left => PositionalSector::Left,
                            Sector::AheadLeft => PositionalSector::AheadLeft,
                        },
                        height: match r.height {
                            Height::Level => PositionalHeight::Level,
                            Height::Above => PositionalHeight::Above,
                            Height::Below => PositionalHeight::Below,
                        },
                        in_range: p.in_range,
                        seconds_since_heard: p.seconds_since_heard,
                        stale: p.stale,
                    }
                })
                .collect(),
        }
    }
}

/// Opens the positional audio viewer: returns its snapshot, then `positionalViewerUpdated`
/// follows until `positional_viewer_close`.
#[tauri::command]
pub fn positional_viewer_open(engine: State<'_, Engine>) -> ApiResult<PositionalViewer> {
    Ok(engine.positional_viewer_open().into())
}

/// Closes the positional audio viewer: no more updates are computed or sent.
#[tauri::command]
pub fn positional_viewer_close(engine: State<'_, Engine>) -> ApiResult<()> {
    engine.positional_viewer_close();
    Ok(())
}

/// The kind of folder a Game plugin was found in (FR-19.83).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum GamePluginFolderKind {
    /// Mumcord's own game plugin folder.
    Mumcord,
    /// The user's own Mumble plugin folder.
    UserMumble,
    /// The plugin folder of an installed Mumble.
    MumbleInstallation,
}

impl From<FolderKind> for GamePluginFolderKind {
    fn from(kind: FolderKind) -> Self {
        match kind {
            FolderKind::Mumcord => Self::Mumcord,
            FolderKind::UserMumble => Self::UserMumble,
            FolderKind::MumbleInstallation => Self::MumbleInstallation,
        }
    }
}

/// How the current file of a Game plugin was approved.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum GamePluginApprovalOrigin {
    /// "You confirmed this file".
    Confirmed,
    /// "Carried over from before the update" (FR-19.100).
    CarriedOver,
    /// "Updated by your Mumble installation" (FR-19.87).
    FollowedProtectedUpdate,
}

impl From<GamePluginOrigin> for GamePluginApprovalOrigin {
    fn from(origin: GamePluginOrigin) -> Self {
        match origin {
            GamePluginOrigin::Confirmed => Self::Confirmed,
            GamePluginOrigin::CarriedOver => Self::CarriedOver,
            GamePluginOrigin::FollowedProtectedUpdate => Self::FollowedProtectedUpdate,
        }
    }
}

/// A Game plugin's state in the settings (spec 19 section 16.6).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum GamePluginState {
    Off,
    /// Turned on; waiting for positional audio or for its game.
    On,
    DeliveringPositions,
    /// The file has no approval yet: turning it on opens the consent dialog.
    NeedsConfirmation,
    /// The file is not the one the user approved: turning it on asks again.
    Changed,
    Incompatible,
    CannotLoad,
    StoppedAfterCrash,
    NotResponding,
    /// Installed as a Mumble plugin (FR-19.85): never started here.
    ManagedElsewhere,
}

impl From<engine_game::GamePluginState> for GamePluginState {
    fn from(state: engine_game::GamePluginState) -> Self {
        use engine_game::GamePluginState as S;
        match state {
            S::Off => Self::Off,
            S::On => Self::On,
            S::DeliveringPositions => Self::DeliveringPositions,
            S::NeedsConfirmation => Self::NeedsConfirmation,
            S::Changed => Self::Changed,
            S::Incompatible => Self::Incompatible,
            S::CannotLoad => Self::CannotLoad,
            S::StoppedAfterCrash => Self::StoppedAfterCrash,
            S::NotResponding => Self::NotResponding,
            S::ManagedElsewhere => Self::ManagedElsewhere,
        }
    }
}

/// An official Mumble game plugin found on this computer (FR-1.42b). Its file was only read,
/// never run, unless the user approved it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct GamePlugin {
    /// Stable identifier derived from the file name, as stored in the settings.
    pub id: String,
    /// The name the plugin reported at its first start with this file; `null` before. Plain
    /// text from a third-party library.
    pub name: Option<String>,
    /// The version it reported. Plain text.
    pub version: Option<String>,
    pub file_name: String,
    /// The folder it was found in.
    pub folder: String,
    pub folder_kind: GamePluginFolderKind,
    /// The folder is a protected Mumble installation (FR-19.87).
    pub protected: bool,
    /// Size of the file in bytes.
    pub size: u32,
    /// The file's fingerprint: SHA-256 as 64 lower-case hex digits.
    pub sha256: String,
    /// How the current file was approved; `null` without an approval for it.
    pub origin: Option<GamePluginApprovalOrigin>,
    /// The approval followed an update of the protected Mumble installation in this run.
    pub updated_by_installation: bool,
    pub enabled: bool,
    pub state: GamePluginState,
}

impl From<GamePluginView> for GamePlugin {
    fn from(v: GamePluginView) -> Self {
        Self {
            id: v.id,
            name: v.reported_name,
            version: v.reported_version,
            file_name: v.file_name,
            folder: v.folder.to_string_lossy().into_owned(),
            folder_kind: v.folder_kind.into(),
            protected: v.protected,
            size: u32::try_from(v.size).unwrap_or(u32::MAX),
            sha256: v.sha256,
            origin: v.origin.map(Into::into),
            updated_by_installation: v.updated_by_installation,
            enabled: v.enabled,
            state: v.state.into(),
        }
    }
}

/// The Game plugins group of the settings.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct GamePlugins {
    pub plugins: Vec<GamePlugin>,
    /// Show the one-time information line about helper processes (FR-19.103).
    pub notice: bool,
    /// Mumcord was started with `--no-mumble-plugins`: no Game plugin runs (FR-19.90).
    pub disabled_for_run: bool,
}

/// A Game plugin file for the consent dialog (FR-19.88). Nothing of it has run.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct GamePluginConsent {
    /// Pass to `game_plugin_approve` or `game_plugin_consent_cancel`; valid once.
    pub token: String,
    pub id: String,
    pub file_name: String,
    pub folder: String,
    pub folder_kind: GamePluginFolderKind,
    pub protected: bool,
    pub size: u32,
    pub sha256: String,
}

impl From<GamePluginCandidate> for GamePluginConsent {
    fn from(c: GamePluginCandidate) -> Self {
        Self {
            token: c.token,
            id: c.id,
            file_name: c.file_name,
            folder: c.folder.to_string_lossy().into_owned(),
            folder_kind: c.folder_kind.into(),
            protected: c.protected,
            size: u32::try_from(c.size).unwrap_or(u32::MAX),
            sha256: c.sha256,
        }
    }
}

/// The Game plugins changed: a plugin started, stopped, found its game or lost it. Ask for
/// the list again.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct GamePluginsChanged {}

impl From<GamePluginError> for ApiError {
    fn from(error: GamePluginError) -> Self {
        let code = match &error {
            GamePluginError::Unknown | GamePluginError::UnknownToken => ErrorCode::NotFound,
            GamePluginError::ManagedElsewhere
            | GamePluginError::NeedsConfirmation
            | GamePluginError::FileChanged => ErrorCode::InvalidInput,
            GamePluginError::Store(_) | GamePluginError::Internal(_) => {
                tracing::warn!(%error, "a Game plugin request failed");
                ErrorCode::Internal
            }
        };
        ApiError::new(code, error.to_string())
    }
}

/// Hands the engine its position sources: Mumble Link first, then the enabled Game plugins in
/// the order they were turned on, then installed Mumble plugins with "Positional data"
/// (FR-19.63). Call it once each manager is open.
pub fn apply_sources(engine: &Engine) {
    let mut sources: Vec<Box<dyn PositionSource>> = vec![Box::new(LinkSource::new())];
    if let Some(game_plugins) = engine.game_plugins() {
        sources.push(game_plugins.position_source());
    }
    if let Some(manager) = engine.mumble_plugins() {
        sources.push(manager.position_source());
    }
    engine.set_position_sources(sources);
}

/// Opens the Game plugins (spec 19 section 16) off the start path, hands out the position
/// sources and tells the UI whenever the plugins change. Without the helper program
/// positional audio still works through Mumble Link.
pub fn start(app: &AppHandle, engine: &Engine, plugin_dir: PathBuf, no_mumble_plugins: bool) {
    let app = app.clone();
    let engine = engine.clone();
    tauri::async_runtime::spawn(async move {
        let managed = super::mumble_plugins::installed_ids(&engine);
        let config = GamePluginsConfig::new(plugin_dir, no_mumble_plugins);
        let mut changes = match engine.open_game_plugins(config, &managed).await {
            Ok(manager) => manager.subscribe(),
            Err(error) => {
                tracing::error!(%error, "opening the Game plugins failed");
                return;
            }
        };
        apply_sources(&engine);
        loop {
            if let Err(e) = (GamePluginsChanged {}).emit(&app) {
                tracing::warn!(error = %e, "telling the UI about the Game plugins failed");
            }
            if changes.changed().await.is_err() {
                return;
            }
        }
    });
}

/// Ends every Game plugin helper; for the end of the app.
pub async fn stop(engine: &Engine) {
    if let Some(manager) = engine.game_plugins().cloned() {
        manager.shutdown().await;
    }
}

fn manager(engine: &Engine) -> ApiResult<GamePluginManager> {
    engine
        .game_plugins()
        .cloned()
        .ok_or_else(|| ApiError::new(ErrorCode::Internal, "the game plugins are not open yet"))
}

async fn overview(engine: &Engine, manager: &GamePluginManager) -> ApiResult<GamePlugins> {
    let plugins = manager.list().await?;
    Ok(GamePlugins {
        plugins: plugins.into_iter().map(Into::into).collect(),
        notice: !engine.settings()?.game_plugins_notice_seen,
        disabled_for_run: manager.disabled_for_run(),
    })
}

/// The official Mumble game plugins found in Mumcord's and Mumble's plugin folders. Files are
/// only read, never loaded (FR-19.81).
#[tauri::command]
pub async fn game_plugins_list(engine: State<'_, Engine>) -> ApiResult<GamePlugins> {
    overview(&engine, &manager(&engine)?).await
}

/// Turns one Game plugin on or off and stores the choice; returns the updated list. Turning
/// on a plugin whose file is not approved fails with `invalidInput`: ask
/// `game_plugin_consent` first.
#[tauri::command]
pub async fn game_plugin_set_enabled(
    engine: State<'_, Engine>,
    id: String,
    enabled: bool,
) -> ApiResult<GamePlugins> {
    let manager = manager(&engine)?;
    if enabled {
        manager.prepare_enable(&id).await?;
    }
    switch(&engine, &manager, id, enabled).await?;
    overview(&engine, &manager).await
}

async fn switch(
    engine: &Engine,
    manager: &GamePluginManager,
    id: String,
    enabled: bool,
) -> ApiResult<()> {
    let mut stored = engine.settings()?;
    stored.enabled_plugins = with_plugin(stored.enabled_plugins, id, enabled);
    engine.update_settings(stored).await?;
    manager.apply().await;
    Ok(())
}

/// Reads the file of a Game plugin for the consent dialog (FR-19.88). Nothing of it runs.
#[tauri::command]
pub async fn game_plugin_consent(
    engine: State<'_, Engine>,
    id: String,
) -> ApiResult<GamePluginConsent> {
    Ok(manager(&engine)?.consent(&id).await?.into())
}

/// The user confirmed the file in the consent dialog: approves its fingerprint and turns the
/// plugin on. Returns the updated list.
#[tauri::command]
pub async fn game_plugin_approve(
    engine: State<'_, Engine>,
    token: String,
) -> ApiResult<GamePlugins> {
    let manager = manager(&engine)?;
    let id = manager.approve(&token).await?;
    switch(&engine, &manager, id, true).await?;
    overview(&engine, &manager).await
}

/// The user closed the consent dialog without confirming.
#[tauri::command]
pub fn game_plugin_consent_cancel(engine: State<'_, Engine>, token: String) -> ApiResult<()> {
    manager(&engine)?.cancel(&token);
    Ok(())
}

/// Closes the one-time information line for good (FR-19.103).
#[tauri::command]
pub async fn game_plugins_notice_dismiss(engine: State<'_, Engine>) -> ApiResult<()> {
    let mut stored = engine.settings()?;
    stored.game_plugins_notice_seen = true;
    engine.update_settings(stored).await?;
    Ok(())
}

/// The enabled plugin identifiers with `id` switched; a newly enabled plugin comes last.
fn with_plugin(mut ids: Vec<String>, id: String, enabled: bool) -> Vec<String> {
    ids.retain(|p| *p != id);
    if enabled {
        ids.push(id);
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_a_plugin_keeps_the_others_in_order() {
        let ids = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            with_plugin(ids(&["a", "b"]), "c".into(), true),
            ids(&["a", "b", "c"])
        );
        assert_eq!(
            with_plugin(ids(&["a", "b"]), "a".into(), true),
            ids(&["b", "a"])
        );
        assert_eq!(
            with_plugin(ids(&["a", "b"]), "a".into(), false),
            ids(&["b"])
        );
        assert_eq!(with_plugin(ids(&["a"]), "x".into(), false), ids(&["a"]));
    }

    #[test]
    fn the_viewer_maps_every_sector_and_height() {
        use mumcord_engine::positional::viewer::{
            Height, Relative, Sector, ViewerOwn, ViewerPerson, ViewerPose, ViewerSnapshot,
        };
        let sectors = [
            (Sector::Ahead, PositionalSector::Ahead),
            (Sector::AheadRight, PositionalSector::AheadRight),
            (Sector::Right, PositionalSector::Right),
            (Sector::BehindRight, PositionalSector::BehindRight),
            (Sector::Behind, PositionalSector::Behind),
            (Sector::BehindLeft, PositionalSector::BehindLeft),
            (Sector::Left, PositionalSector::Left),
            (Sector::AheadLeft, PositionalSector::AheadLeft),
        ];
        let heights = [Height::Level, Height::Above, Height::Below];
        let people = sectors
            .iter()
            .enumerate()
            .map(|(i, (sector, _))| ViewerPerson {
                session: i as u32,
                name: format!("P{i}"),
                relative: Relative {
                    side: 1.0,
                    ahead: 2.0,
                    up: 0.5,
                    east: 3.0,
                    north: 4.0,
                    distance: 5.0,
                    sector: *sector,
                    height: heights[i % 3],
                },
                in_range: i % 2 == 0,
                seconds_since_heard: 7,
                stale: false,
            })
            .collect();
        let viewer = PositionalViewer::from(ViewerSnapshot {
            enabled: true,
            source: Some("link".into()),
            game: Some("Game".into()),
            connected: true,
            min_distance: 2.0,
            max_distance: 30.0,
            heading: Some(90.0),
            own: Some(ViewerOwn {
                avatar: ViewerPose {
                    position: [1.0, 2.0, 3.0],
                    front: [0.0, 0.0, 1.0],
                },
                camera: ViewerPose::default(),
                context: "team".into(),
                identity: "me".into(),
            }),
            people,
        });
        assert_eq!(
            viewer.people.iter().map(|p| p.sector).collect::<Vec<_>>(),
            sectors.iter().map(|(_, s)| *s).collect::<Vec<_>>()
        );
        assert_eq!(
            viewer.people[..3]
                .iter()
                .map(|p| p.height)
                .collect::<Vec<_>>(),
            [
                PositionalHeight::Level,
                PositionalHeight::Above,
                PositionalHeight::Below
            ]
        );
        let p = &viewer.people[0];
        assert_eq!(
            (p.side, p.ahead, p.east, p.north, p.distance),
            (1.0, 2.0, 3.0, 4.0, 5.0)
        );
        assert!(p.in_range && !viewer.people[1].in_range);
        let own = viewer.own.expect("own pose");
        assert_eq!(own.avatar.position, [1.0, 2.0, 3.0]);
        assert_eq!(
            (own.context.as_str(), own.identity.as_str()),
            ("team", "me")
        );
        assert_eq!(viewer.heading, Some(90.0));
    }

    #[test]
    fn plugin_views_and_errors_map_for_the_settings() {
        use engine_game::GamePluginState as S;
        let states = [
            (S::Off, GamePluginState::Off),
            (S::On, GamePluginState::On),
            (S::DeliveringPositions, GamePluginState::DeliveringPositions),
            (S::NeedsConfirmation, GamePluginState::NeedsConfirmation),
            (S::Changed, GamePluginState::Changed),
            (S::Incompatible, GamePluginState::Incompatible),
            (S::CannotLoad, GamePluginState::CannotLoad),
            (S::StoppedAfterCrash, GamePluginState::StoppedAfterCrash),
            (S::NotResponding, GamePluginState::NotResponding),
            (S::ManagedElsewhere, GamePluginState::ManagedElsewhere),
        ];
        for (engine, ui) in states {
            assert_eq!(GamePluginState::from(engine), ui);
        }
        for (engine, ui) in [
            (FolderKind::Mumcord, GamePluginFolderKind::Mumcord),
            (FolderKind::UserMumble, GamePluginFolderKind::UserMumble),
            (
                FolderKind::MumbleInstallation,
                GamePluginFolderKind::MumbleInstallation,
            ),
        ] {
            assert_eq!(GamePluginFolderKind::from(engine), ui);
        }
        for (engine, ui) in [
            (
                GamePluginOrigin::Confirmed,
                GamePluginApprovalOrigin::Confirmed,
            ),
            (
                GamePluginOrigin::CarriedOver,
                GamePluginApprovalOrigin::CarriedOver,
            ),
            (
                GamePluginOrigin::FollowedProtectedUpdate,
                GamePluginApprovalOrigin::FollowedProtectedUpdate,
            ),
        ] {
            assert_eq!(GamePluginApprovalOrigin::from(engine), ui);
        }

        let plugin = GamePlugin::from(GamePluginView {
            id: "game".into(),
            file_name: "libgame.so".into(),
            folder: PathBuf::from("/plugins"),
            folder_kind: FolderKind::MumbleInstallation,
            protected: true,
            size: u64::MAX,
            sha256: "00".into(),
            reported_name: Some("Game".into()),
            reported_version: Some("1.0".into()),
            origin: Some(GamePluginOrigin::Confirmed),
            updated_by_installation: true,
            enabled: true,
            state: S::On,
        });
        assert_eq!(plugin.size, u32::MAX, "huge files are clamped");
        assert_eq!(plugin.folder, "/plugins");
        assert_eq!(plugin.name.as_deref(), Some("Game"));

        let consent = GamePluginConsent::from(GamePluginCandidate {
            token: "t".into(),
            id: "game".into(),
            file_name: "libgame.so".into(),
            folder: PathBuf::from("/plugins"),
            folder_kind: FolderKind::Mumcord,
            protected: false,
            size: 12,
            sha256: "00".into(),
        });
        assert_eq!((consent.token.as_str(), consent.size), ("t", 12));

        for (error, code) in [
            (GamePluginError::Unknown, ErrorCode::NotFound),
            (GamePluginError::UnknownToken, ErrorCode::NotFound),
            (GamePluginError::ManagedElsewhere, ErrorCode::InvalidInput),
            (GamePluginError::NeedsConfirmation, ErrorCode::InvalidInput),
            (GamePluginError::FileChanged, ErrorCode::InvalidInput),
            (GamePluginError::Internal("x".into()), ErrorCode::Internal),
        ] {
            assert_eq!(ApiError::from(error).code, code);
        }
    }

    #[test]
    fn game_plugin_commands_wait_for_the_manager() {
        let t = crate::test_support::TestApp::new();
        let code = t
            .block_on(game_plugins_list(t.engine()))
            .expect_err("not open yet")
            .code;
        assert_eq!(code, ErrorCode::Internal);
        assert!(game_plugin_consent_cancel(t.engine(), "t".into()).is_err());
        let status = positional_status(t.engine()).expect("status");
        assert!(!status.enabled && status.senders.is_empty());
        let viewer = positional_viewer_open(t.engine()).expect("viewer");
        assert!(viewer.people.is_empty());
        positional_viewer_close(t.engine()).expect("close");
    }

    #[test]
    fn an_empty_plugin_folder_lists_nothing_and_rejects_unknown_ids() {
        let t = crate::test_support::TestApp::new();
        let dir = tempfile::tempdir().expect("plugin dir");
        let config = GamePluginsConfig {
            dirs: vec![engine_game::PluginDir {
                path: dir.path().to_path_buf(),
                kind: FolderKind::Mumcord,
            }],
            ..GamePluginsConfig::new(dir.path().to_path_buf(), true)
        };
        let mut settings = t.engine().settings().expect("settings");
        settings.game_plugins_notice_seen = false;
        t.block_on(t.engine().update_settings(settings))
            .expect("store");
        t.block_on(t.engine().open_game_plugins(config, &[]))
            .expect("open");

        let list = t.block_on(game_plugins_list(t.engine())).expect("list");
        assert!(list.plugins.is_empty());
        assert!(list.notice, "the notice shows until dismissed");
        t.block_on(game_plugins_notice_dismiss(t.engine()))
            .expect("dismiss");
        let list = t.block_on(game_plugins_list(t.engine())).expect("list");
        assert!(!list.notice);

        let not_found = |result: ApiResult<GamePlugins>| result.expect_err("unknown").code;
        assert_eq!(
            not_found(t.block_on(game_plugin_set_enabled(t.engine(), "nope".into(), true))),
            ErrorCode::NotFound
        );
        assert_eq!(
            not_found(t.block_on(game_plugin_approve(t.engine(), "nope".into()))),
            ErrorCode::NotFound
        );
        assert_eq!(
            t.block_on(game_plugin_consent(t.engine(), "nope".into()))
                .expect_err("unknown")
                .code,
            ErrorCode::NotFound
        );
        game_plugin_consent_cancel(t.engine(), "nope".into()).expect("cancel");

        // Turning off a plugin that is not there just keeps it out of the list.
        let list = t
            .block_on(game_plugin_set_enabled(t.engine(), "gone".into(), false))
            .expect("off");
        assert!(list.plugins.is_empty());
        assert!(
            !t.engine()
                .settings()
                .expect("settings")
                .enabled_plugins
                .contains(&"gone".to_owned())
        );
        t.block_on(stop(&t.engine()));
    }
}
