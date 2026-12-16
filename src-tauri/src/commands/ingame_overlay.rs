//! In-game overlay settings API (FR-1.46b), consumed by the settings page. The overlay drawing,
//! IPC server and layer install live in `crate::ingame_overlay`; this file is the typed contract.

use mumcord_engine::store::{self, GameKey as StoreKey};
use mumcord_engine::{Engine, OverlayDecision};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use crate::ingame_overlay::{Runtime, Shared};

use super::types::{ApiError, ApiResult, ErrorCode};

/// Global switch of the in-game overlay.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum InGameOverlayMode {
    Off,
    On,
}

/// How a game is identified: its Steam app id, or its executable name.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum GameKey {
    Steam(u32),
    Exe(String),
}

/// Screen corner (same values as the window overlay).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Per-game options sent from the settings page. Ranges are clamped on save.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct GameOverlayEntry {
    pub key: GameKey,
    /// Display name; plain text.
    pub name: String,
    /// `null` follows the global mode; `true`/`false` overrides it for this game.
    pub enabled: Option<bool>,
    /// The stronger anti-cheat warning was confirmed for this game (needed to enable a
    /// blocklisted game, QA.56).
    pub risk_confirmed: bool,
    pub corner: Corner,
    /// Percent of the default size, 50–200.
    pub size_percent: u8,
    /// Percent, 20–100.
    pub opacity_percent: u8,
    pub show_whole_channel: bool,
    pub show_channel_name: bool,
    /// Blocklist entry when the game is on the bundled blocklist, else `null` (read-only).
    pub blocklist: Option<BlocklistInfo>,
    /// What the overlay currently does for this game given the whole settings (read-only).
    pub effective: Effect,
}

/// Why a game shows the overlay or not.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum Effect {
    /// Drawn in this game.
    Show,
    /// Global mode is off.
    GlobalOff,
    /// Switched off for this game.
    GameOff,
    /// On the blocklist and not confirmed.
    Blocked,
}

impl From<OverlayDecision> for Effect {
    fn from(d: OverlayDecision) -> Self {
        match d {
            OverlayDecision::Show => Effect::Show,
            OverlayDecision::GlobalOff => Effect::GlobalOff,
            OverlayDecision::GameOff => Effect::GameOff,
            OverlayDecision::Blocked => Effect::Blocked,
        }
    }
}

/// A game on the bundled blocklist (QA.56), shown read-only in the settings.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct BlocklistInfo {
    pub name: String,
    pub anti_cheat: String,
    pub reason: String,
    pub source: String,
}

/// A game offered to the user to configure: one it ran this session, or one on the blocklist.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct KnownGame {
    pub key: GameKey,
    pub name: String,
    /// It is running right now (connected to the overlay this session).
    pub running: bool,
    pub blocklist: Option<BlocklistInfo>,
}

/// Everything the settings page needs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct InGameOverlayState {
    /// This platform can draw inside games.
    pub supported: bool,
    /// i18n key (namespace `settings`) explaining a platform limitation, or `null`.
    pub explanation_key: Option<String>,
    pub mode: InGameOverlayMode,
    /// Steam launch option for native OpenGL games (Linux, only while the overlay is on), or
    /// `null`.
    pub opengl_launch_option: Option<String>,
    /// Games the user configured, each annotated with its blocklist status and current effect.
    pub games: Vec<GameOverlayEntry>,
    /// Games the user could add: ones running now or on the blocklist, minus the configured ones.
    pub known: Vec<KnownGame>,
    /// Keys of every game running right now, configured or not.
    pub running: Vec<GameKey>,
}

/// The in-game overlay settings changed.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct InGameOverlayChanged {
    pub state: InGameOverlayState,
}

const SIZE_RANGE: (u8, u8) = (50, 200);
const OPACITY_RANGE: (u8, u8) = (20, 100);

fn to_store_key(key: &GameKey) -> StoreKey {
    match key {
        GameKey::Steam(id) => StoreKey::Steam(*id),
        GameKey::Exe(exe) => StoreKey::Exe(exe.clone()),
    }
}

fn from_store_key(key: &StoreKey) -> GameKey {
    match key {
        StoreKey::Steam(id) => GameKey::Steam(*id),
        StoreKey::Exe(exe) => GameKey::Exe(exe.clone()),
    }
}

fn to_store_corner(corner: Corner) -> store::OverlayCorner {
    match corner {
        Corner::TopLeft => store::OverlayCorner::TopLeft,
        Corner::TopRight => store::OverlayCorner::TopRight,
        Corner::BottomLeft => store::OverlayCorner::BottomLeft,
        Corner::BottomRight => store::OverlayCorner::BottomRight,
    }
}

fn from_store_corner(corner: store::OverlayCorner) -> Corner {
    match corner {
        store::OverlayCorner::TopLeft => Corner::TopLeft,
        store::OverlayCorner::TopRight => Corner::TopRight,
        store::OverlayCorner::BottomLeft => Corner::BottomLeft,
        store::OverlayCorner::BottomRight => Corner::BottomRight,
    }
}

/// The blocklist entry for `key`, or `None` also where the blocklist does not apply (Windows).
fn blocklist_info(key: &StoreKey) -> Option<BlocklistInfo> {
    if !crate::ingame_overlay::BLOCKLIST_APPLIES {
        return None;
    }
    mumcord_engine::blocklist()
        .find(key)
        .map(|g| BlocklistInfo {
            name: g.name.clone(),
            anti_cheat: g.anti_cheat.clone(),
            reason: g.reason.clone(),
            source: g.source.clone(),
        })
}

fn to_ui_entry(
    entry: &store::GameOverlayEntry,
    settings: &store::InGameOverlaySettings,
) -> GameOverlayEntry {
    GameOverlayEntry {
        key: from_store_key(&entry.key),
        name: entry.name.clone(),
        enabled: entry.enabled,
        risk_confirmed: entry.risk_confirmed,
        corner: from_store_corner(entry.corner),
        size_percent: entry.size_percent,
        opacity_percent: entry.opacity_percent,
        show_whole_channel: entry.show_whole_channel,
        show_channel_name: entry.show_channel_name,
        blocklist: blocklist_info(&entry.key),
        effective: crate::ingame_overlay::decide(settings, &entry.key).into(),
    }
}

fn state_of(engine: &Engine, shared: &Shared) -> ApiResult<InGameOverlayState> {
    Ok(state_from(
        &engine.settings()?.ingame_overlay,
        shared.seen_games(),
    ))
}

/// A program entry without a program name matches nothing, so it is not stored.
fn drop_unnamed_games(settings: &mut store::InGameOverlaySettings) {
    settings.games.retain(|e| match &e.key {
        StoreKey::Exe(exe) => !exe.is_empty(),
        StoreKey::Steam(_) => true,
    });
}

/// The settings page's view of `settings`, offering the games `seen` this session.
fn state_from(
    settings: &store::InGameOverlaySettings,
    seen: Vec<crate::ingame_overlay::SeenGame>,
) -> InGameOverlayState {
    let support = crate::ingame_overlay::support();
    let games: Vec<GameOverlayEntry> = settings
        .games
        .iter()
        .map(|e| to_ui_entry(e, settings))
        .collect();

    // Games to offer: running ones (seen this session) and the whole blocklist, minus configured.
    let configured: Vec<StoreKey> = settings.games.iter().map(|e| e.key.clone()).collect();
    let is_configured = |key: &StoreKey| configured.iter().any(|k| k.matches(key));
    let running: Vec<(StoreKey, String)> = seen
        .into_iter()
        .map(|g| {
            let name = blocklist_info(&g.key)
                .map(|b| b.name)
                .unwrap_or_else(|| default_name(&g.key, &g.exe));
            (g.key, name)
        })
        .collect();
    let mut known: Vec<KnownGame> = Vec::new();
    for (key, name) in &running {
        if !is_configured(key) {
            known.push(KnownGame {
                key: from_store_key(key),
                name: name.clone(),
                running: true,
                blocklist: blocklist_info(key),
            });
        }
    }
    let blocklist = crate::ingame_overlay::BLOCKLIST_APPLIES
        .then(mumcord_engine::blocklist)
        .into_iter()
        .flat_map(|list| list.iter());
    for game in blocklist {
        let key = game.first_key();
        if !is_configured(&key) && !known.iter().any(|k| from_store_key(&key) == k.key) {
            known.push(KnownGame {
                key: from_store_key(&key),
                name: game.name.clone(),
                running: false,
                blocklist: blocklist_info(&key),
            });
        }
    }

    let running_keys = running.iter().map(|(key, _)| from_store_key(key)).collect();

    InGameOverlayState {
        supported: support.supported,
        explanation_key: support.explanation_key.map(str::to_owned),
        mode: match settings.mode {
            store::InGameOverlayMode::Off => InGameOverlayMode::Off,
            store::InGameOverlayMode::On => InGameOverlayMode::On,
        },
        opengl_launch_option: match settings.mode {
            store::InGameOverlayMode::On => crate::ingame_overlay::opengl_launch_option(),
            store::InGameOverlayMode::Off => None,
        },
        games,
        known,
        running: running_keys,
    }
}

fn default_name(key: &StoreKey, exe: &str) -> String {
    match key {
        StoreKey::Exe(name) if !name.is_empty() => name.clone(),
        StoreKey::Steam(id) if exe.is_empty() => format!("Steam app {id}"),
        _ => exe.to_owned(),
    }
}

async fn save_and_announce(
    app: &AppHandle,
    engine: &Engine,
    runtime: &Runtime,
    mut stored: store::Settings,
) -> ApiResult<InGameOverlayState> {
    drop_unnamed_games(&mut stored.ingame_overlay);
    let stored = engine.update_settings(stored).await?;
    crate::ingame_overlay::apply(runtime, &stored);
    let state = state_of(engine, &runtime.shared)?;
    if let Err(e) = (InGameOverlayChanged {
        state: state.clone(),
    })
    .emit(app)
    {
        tracing::warn!(error = %e, "announcing the in-game overlay state failed");
    }
    Ok(state)
}

/// Current in-game overlay settings, platform support and the games that can be configured.
#[tauri::command]
pub fn ingame_overlay_state(
    engine: State<'_, Engine>,
    runtime: State<'_, Runtime>,
) -> ApiResult<InGameOverlayState> {
    state_of(&engine, &runtime.shared)
}

/// Sets the global mode (off/on).
#[tauri::command]
pub async fn ingame_overlay_set_mode(
    app: AppHandle,
    engine: State<'_, Engine>,
    runtime: State<'_, Runtime>,
    mode: InGameOverlayMode,
) -> ApiResult<InGameOverlayState> {
    let mut stored = engine.settings()?;
    set_mode(&mut stored.ingame_overlay, mode);
    save_and_announce(&app, &engine, &runtime, stored).await
}

/// Adds or replaces a game's options. Enabling a blocklisted game needs `riskConfirmed`; without
/// it the engine keeps the overlay off for that game (the command still stores the choice).
#[tauri::command]
pub async fn ingame_overlay_set_game(
    app: AppHandle,
    engine: State<'_, Engine>,
    runtime: State<'_, Runtime>,
    entry: GameOverlayEntry,
) -> ApiResult<InGameOverlayState> {
    let mut stored = engine.settings()?;
    set_game(&mut stored.ingame_overlay, &entry)?;
    save_and_announce(&app, &engine, &runtime, stored).await
}

fn set_mode(settings: &mut store::InGameOverlaySettings, mode: InGameOverlayMode) {
    settings.mode = match mode {
        InGameOverlayMode::Off => store::InGameOverlayMode::Off,
        InGameOverlayMode::On => store::InGameOverlayMode::On,
    };
}

/// Adds `entry` or replaces the stored entry of the same game, with size and opacity kept in
/// their ranges.
fn set_game(
    settings: &mut store::InGameOverlaySettings,
    entry: &GameOverlayEntry,
) -> ApiResult<()> {
    if let GameKey::Exe(exe) = &entry.key
        && exe.trim().is_empty()
    {
        return Err(ApiError::new(
            ErrorCode::InvalidInput,
            "a game needs a Steam id or executable name",
        ));
    }
    let stored_entry = store::GameOverlayEntry {
        key: to_store_key(&entry.key),
        name: entry.name.clone(),
        enabled: entry.enabled,
        risk_confirmed: entry.risk_confirmed,
        corner: to_store_corner(entry.corner),
        size_percent: entry.size_percent.clamp(SIZE_RANGE.0, SIZE_RANGE.1),
        opacity_percent: entry
            .opacity_percent
            .clamp(OPACITY_RANGE.0, OPACITY_RANGE.1),
        show_whole_channel: entry.show_whole_channel,
        show_channel_name: entry.show_channel_name,
    };
    let key = stored_entry.key.clone();
    settings.games.retain(|e| !e.key.matches(&key));
    settings.games.push(stored_entry);
    Ok(())
}

fn remove_game(settings: &mut store::InGameOverlaySettings, key: &GameKey) {
    let store_key = to_store_key(key);
    settings.games.retain(|e| !e.key.matches(&store_key));
}

/// Removes a game's options (it then follows the global mode again, or the blocklist default).
#[tauri::command]
pub async fn ingame_overlay_remove_game(
    app: AppHandle,
    engine: State<'_, Engine>,
    runtime: State<'_, Runtime>,
    key: GameKey,
) -> ApiResult<InGameOverlayState> {
    let mut stored = engine.settings()?;
    remove_game(&mut stored.ingame_overlay, &key);
    save_and_announce(&app, &engine, &runtime, stored).await
}

// The commands save through the overlay runtime, which installs the Vulkan layer manifest and
// runs the IPC server; the tests cover the settings changes and the state they lead to.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingame_overlay::{BLOCKLIST_APPLIES, SeenGame};

    fn entry(key: GameKey) -> GameOverlayEntry {
        GameOverlayEntry {
            key,
            name: "Game".into(),
            enabled: Some(true),
            risk_confirmed: false,
            corner: Corner::BottomLeft,
            size_percent: 255,
            opacity_percent: 0,
            show_whole_channel: true,
            show_channel_name: false,
            blocklist: None,
            effective: Effect::Show,
        }
    }

    #[test]
    fn programs_without_a_name_are_not_kept() {
        let mut settings = store::InGameOverlaySettings::default();
        set_game(&mut settings, &entry(GameKey::Exe("Game.exe".into()))).expect("add");
        set_game(&mut settings, &entry(GameKey::Steam(42))).expect("add");
        let mut unnamed = settings.games[0].clone();
        unnamed.key = StoreKey::Exe(String::new());
        settings.games.push(unnamed);
        drop_unnamed_games(&mut settings);
        let keys: Vec<GameKey> = settings
            .games
            .iter()
            .map(|e| from_store_key(&e.key))
            .collect();
        assert_eq!(keys, [GameKey::Exe("Game.exe".into()), GameKey::Steam(42)]);
    }

    #[test]
    fn the_state_shows_the_stored_games() {
        let t = crate::test_support::TestApp::new();
        let mut stored = t.engine().settings().expect("settings");
        set_game(&mut stored.ingame_overlay, &entry(GameKey::Steam(42))).expect("add");
        t.block_on(t.engine().update_settings(stored))
            .expect("store");
        let state = state_of(&t.engine(), &Shared::default()).expect("state");
        let keys: Vec<&GameKey> = state.games.iter().map(|g| &g.key).collect();
        assert_eq!(keys, [&GameKey::Steam(42)]);
    }

    #[test]
    fn a_game_is_stored_once_with_size_and_opacity_in_range() {
        let mut settings = store::InGameOverlaySettings::default();
        set_game(&mut settings, &entry(GameKey::Exe("Game.exe".into()))).expect("add");
        let mut again = entry(GameKey::Exe("game.EXE".into()));
        again.corner = Corner::TopRight;
        again.size_percent = 10;
        again.opacity_percent = 255;
        set_game(&mut settings, &again).expect("replace");
        assert_eq!(settings.games.len(), 1);
        let stored = &settings.games[0];
        assert_eq!(stored.key, StoreKey::Exe("game.EXE".into()));
        assert_eq!(stored.corner, store::OverlayCorner::TopRight);
        assert_eq!(stored.size_percent, SIZE_RANGE.0);
        assert_eq!(stored.opacity_percent, OPACITY_RANGE.1);

        set_game(&mut settings, &entry(GameKey::Steam(440))).expect("steam");
        assert_eq!(settings.games.len(), 2);
        assert_eq!(settings.games[1].size_percent, SIZE_RANGE.1);
        assert_eq!(settings.games[1].opacity_percent, OPACITY_RANGE.0);

        remove_game(&mut settings, &GameKey::Exe("GAME.exe".into()));
        assert_eq!(settings.games.len(), 1);
        assert_eq!(settings.games[0].key, StoreKey::Steam(440));
    }

    #[test]
    fn a_game_without_steam_id_or_executable_is_refused() {
        let mut settings = store::InGameOverlaySettings::default();
        let refused =
            set_game(&mut settings, &entry(GameKey::Exe("  ".into()))).expect_err("empty");
        assert_eq!(refused.code, ErrorCode::InvalidInput);
        assert!(settings.games.is_empty());
    }

    #[test]
    fn every_corner_survives_the_store() {
        for corner in [
            Corner::TopLeft,
            Corner::TopRight,
            Corner::BottomLeft,
            Corner::BottomRight,
        ] {
            assert_eq!(from_store_corner(to_store_corner(corner)), corner);
        }
        for key in [GameKey::Steam(1), GameKey::Exe("a.exe".into())] {
            assert_eq!(from_store_key(&to_store_key(&key)), key);
        }
    }

    #[test]
    fn every_decision_has_an_effect() {
        assert_eq!(Effect::from(OverlayDecision::Show), Effect::Show);
        assert_eq!(Effect::from(OverlayDecision::GlobalOff), Effect::GlobalOff);
        assert_eq!(Effect::from(OverlayDecision::GameOff), Effect::GameOff);
        assert_eq!(Effect::from(OverlayDecision::Blocked), Effect::Blocked);
    }

    #[test]
    fn the_state_shows_configured_running_and_blocklisted_games() {
        let mut settings = store::InGameOverlaySettings::default();
        set_mode(&mut settings, InGameOverlayMode::On);
        let mut off = entry(GameKey::Steam(440));
        off.enabled = Some(false);
        set_game(&mut settings, &off).expect("configured");
        let seen = vec![
            SeenGame {
                key: StoreKey::Steam(440),
                exe: "hl2".into(),
            },
            SeenGame {
                key: StoreKey::Exe("indie".into()),
                exe: "indie".into(),
            },
            SeenGame {
                key: StoreKey::Steam(7),
                exe: String::new(),
            },
        ];
        let state = state_from(&settings, seen);
        assert_eq!(state.mode, InGameOverlayMode::On);
        assert_eq!(state.games.len(), 1);
        assert_eq!(state.games[0].effective, Effect::GameOff);
        assert_eq!(
            state.running,
            [
                GameKey::Steam(440),
                GameKey::Exe("indie".into()),
                GameKey::Steam(7)
            ]
        );
        // The configured game is not offered again; the others are, running first.
        assert_eq!(state.known[0].key, GameKey::Exe("indie".into()));
        assert_eq!(state.known[0].name, "indie");
        assert!(state.known[0].running);
        assert_eq!(state.known[1].name, "Steam app 7");
        assert!(!state.known.iter().any(|k| k.key == GameKey::Steam(440)));
        let blocklisted = state.known.iter().filter(|k| !k.running).count();
        if BLOCKLIST_APPLIES {
            assert_eq!(blocklisted, mumcord_engine::blocklist().iter().count());
            assert!(state.known[2..].iter().all(|k| k.blocklist.is_some()));
        } else {
            assert_eq!(blocklisted, 0);
        }

        set_mode(&mut settings, InGameOverlayMode::Off);
        let off_state = state_from(&settings, Vec::new());
        assert_eq!(off_state.mode, InGameOverlayMode::Off);
        assert_eq!(off_state.opengl_launch_option, None);
        assert_eq!(off_state.games[0].effective, Effect::GlobalOff);
    }

    #[test]
    fn a_blocklisted_game_is_named_by_the_blocklist() {
        if !BLOCKLIST_APPLIES {
            return;
        }
        let blocked = mumcord_engine::blocklist()
            .iter()
            .next()
            .expect("a blocked game");
        let key = blocked.first_key();
        let info = blocklist_info(&key).expect("blocklisted");
        assert_eq!(info.name, blocked.name);
        assert_eq!(info.anti_cheat, blocked.anti_cheat);
        let state = state_from(
            &store::InGameOverlaySettings::default(),
            vec![SeenGame {
                key: key.clone(),
                exe: "whatever".into(),
            }],
        );
        assert_eq!(state.known[0].name, blocked.name);
        assert!(state.known[0].running);
        assert_eq!(
            state
                .known
                .iter()
                .filter(|k| k.key == from_store_key(&key))
                .count(),
            1
        );
    }

    #[test]
    fn a_game_is_named_by_executable_or_steam_id() {
        assert_eq!(default_name(&StoreKey::Exe("doom".into()), "x"), "doom");
        assert_eq!(default_name(&StoreKey::Steam(5), ""), "Steam app 5");
        assert_eq!(default_name(&StoreKey::Steam(5), "hl2"), "hl2");
        assert_eq!(default_name(&StoreKey::Exe(String::new()), "x"), "x");
    }
}
