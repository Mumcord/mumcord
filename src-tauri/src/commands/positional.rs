//! Positional audio status and the official game plugins (FR-1.41–1.43, FR-1.72). The switch
//! and the distances live in the settings record (`settings_update`); so do the enabled
//! plugins, but they are changed through `game_plugin_set_enabled`.

use mumcord_engine::Engine;
use mumcord_engine::positional_sources::{
    LinkSource, PluginHost, PluginInfo, PluginProblem, PositionSource, plugins::PluginHostError,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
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
#[specta::specta]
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
#[specta::specta]
pub fn positional_viewer_open(engine: State<'_, Engine>) -> ApiResult<PositionalViewer> {
    Ok(engine.positional_viewer_open().into())
}

/// Closes the positional audio viewer: no more updates are computed or sent.
#[tauri::command]
#[specta::specta]
pub fn positional_viewer_close(engine: State<'_, Engine>) -> ApiResult<()> {
    engine.positional_viewer_close();
    Ok(())
}

/// Why a listed game plugin delivers no positions.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum GamePluginProblem {
    /// Built for a plugin interface Mumcord does not implement.
    Incompatible,
    /// The plugin failed to start.
    InitFailed,
    /// The plugin cannot work on this system.
    Unsupported,
    /// The plugin failed and is not used until it is enabled again.
    Failed,
}

/// An official Mumble game plugin found on this computer (FR-1.42b).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct GamePlugin {
    /// Stable identifier (the file name), as stored in the settings.
    pub id: String,
    /// Name the plugin reports. Plain text from a third-party library.
    pub name: String,
    /// Version the plugin reports. Plain text.
    pub version: Option<String>,
    pub enabled: bool,
    /// The plugin found its game and delivers positions.
    pub active: bool,
    pub problem: Option<GamePluginProblem>,
    /// A Mumble plugin with this identifier is installed (FR-19.62): this entry is never
    /// loaded and cannot be switched; it is managed under Plugins → Mumble plugins.
    pub managed_elsewhere: bool,
}

impl From<PluginInfo> for GamePlugin {
    fn from(p: PluginInfo) -> Self {
        Self {
            id: p.id,
            name: p.name,
            version: p.version,
            enabled: p.enabled,
            active: p.active,
            problem: p.problem.map(|problem| match problem {
                PluginProblem::Incompatible => GamePluginProblem::Incompatible,
                PluginProblem::InitFailed => GamePluginProblem::InitFailed,
                PluginProblem::Unsupported => GamePluginProblem::Unsupported,
                PluginProblem::Failed => GamePluginProblem::Failed,
            }),
            managed_elsewhere: p.managed_elsewhere,
        }
    }
}

impl From<PluginHostError> for ApiError {
    fn from(e: PluginHostError) -> Self {
        ApiError::new(ErrorCode::Internal, e.to_string())
    }
}

/// Enables exactly `ids` in the plugin host and hands the engine its position sources:
/// Mumble Link first, then the enabled plugins in the stored order.
pub fn apply_plugins(
    engine: &Engine,
    host: &PluginHost,
    ids: &[String],
) -> Result<(), PluginHostError> {
    host.set_enabled(ids)?;
    let mut sources: Vec<Box<dyn PositionSource>> = vec![Box::new(LinkSource::new())];
    sources.extend(host.sources(ids));
    // Installed Mumble plugins with "Positional data" come last (spec 19, FR-19.49, FR-19.63).
    if let Some(manager) = engine.mumble_plugins() {
        sources.push(manager.position_source());
    }
    engine.set_position_sources(sources);
    Ok(())
}

/// Hands the host the identifiers of the installed Mumble plugins (FR-19.62) and applies the
/// enabled game plugins again: one that became managed is unloaded, one that was released is
/// loaded and started as the settings say.
pub fn apply_managed_elsewhere(
    engine: &Engine,
    host: &PluginHost,
    managed: &[String],
) -> ApiResult<()> {
    host.set_managed_elsewhere(managed)?;
    apply_plugins(engine, host, &engine.settings()?.enabled_plugins)?;
    Ok(())
}

/// Lists the plugins without holding up the async runtime (the first call loads them).
async fn list(host: &PluginHost) -> ApiResult<Vec<PluginInfo>> {
    let host = host.clone();
    tauri::async_runtime::spawn_blocking(move || host.list())
        .await
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
        .map_err(ApiError::from)
}

/// The official Mumble game plugins found in Mumcord's and Mumble's plugin folders.
#[tauri::command]
#[specta::specta]
pub async fn game_plugins_list(host: State<'_, PluginHost>) -> ApiResult<Vec<GamePlugin>> {
    Ok(list(&host).await?.into_iter().map(Into::into).collect())
}

/// Enables or disables one game plugin and stores the choice; returns the updated list.
#[tauri::command]
#[specta::specta]
pub async fn game_plugin_set_enabled(
    engine: State<'_, Engine>,
    host: State<'_, PluginHost>,
    id: String,
    enabled: bool,
) -> ApiResult<Vec<GamePlugin>> {
    if enabled {
        may_enable(&list(&host).await?, &id)?;
    }
    let mut stored = engine.settings()?;
    stored.enabled_plugins = with_plugin(stored.enabled_plugins, id, enabled);
    let stored = engine.update_settings(stored).await?;
    apply_plugins(&engine, &host, &stored.enabled_plugins)?;
    Ok(list(&host).await?.into_iter().map(Into::into).collect())
}

/// Whether the user may switch `id` on: it must be listed and not be installed as a Mumble
/// plugin (FR-19.62). The host decides what is managed elsewhere, ignoring letter case.
fn may_enable(plugins: &[PluginInfo], id: &str) -> ApiResult<()> {
    match plugins.iter().find(|p| p.id == id) {
        None => Err(ApiError::new(ErrorCode::NotFound, "no such game plugin")),
        Some(p) if p.managed_elsewhere => Err(ApiError::new(
            ErrorCode::InvalidInput,
            "the game plugin is installed as a Mumble plugin",
        )),
        Some(_) => Ok(()),
    }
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

    fn info(id: &str, managed_elsewhere: bool) -> PluginInfo {
        PluginInfo {
            id: id.into(),
            name: "Grand Theft Auto V".into(),
            version: None,
            enabled: !managed_elsewhere,
            active: false,
            problem: (!managed_elsewhere).then_some(PluginProblem::InitFailed),
            managed_elsewhere,
        }
    }

    #[test]
    fn plugin_problems_map_one_to_one() {
        let plugin = GamePlugin::from(info("gtav", false));
        assert_eq!(plugin.problem, Some(GamePluginProblem::InitFailed));
        assert_eq!(plugin.name, "Grand Theft Auto V");
        assert!(!plugin.managed_elsewhere);
    }

    #[test]
    fn a_plugin_installed_as_a_mumble_plugin_is_listed_as_managed_elsewhere() {
        let plugin = GamePlugin::from(info("GTAV", true));
        assert!(plugin.managed_elsewhere);
        assert!(!plugin.enabled);
        assert_eq!(plugin.id, "GTAV");
    }

    #[test]
    fn a_plugin_managed_elsewhere_cannot_be_switched_on() {
        let plugins = [info("GTAV", true), info("rl", false)];
        assert_eq!(
            may_enable(&plugins, "GTAV").map_err(|e| e.code),
            Err(ErrorCode::InvalidInput)
        );
        assert_eq!(may_enable(&plugins, "rl").map_err(|e| e.code), Ok(()));
        assert_eq!(
            may_enable(&plugins, "none").map_err(|e| e.code),
            Err(ErrorCode::NotFound)
        );
    }
}
