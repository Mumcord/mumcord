//! Game plugins (spec 19 section 16): the official Mumble game plugins that deliver positions
//! for positional audio (FR-1.42b).
//!
//! The same rules as for installed Mumble plugins, with as little friction as possible for
//! people who already use positional audio:
//! - the list only reads files (`mumcord_positional::plugins::Scanner`); nothing of a plugin
//!   runs before the user approved exactly that file (FR-19.80 … FR-19.86);
//! - an approval holds while the file's fingerprint is unchanged. A changed file asks again,
//!   except in a protected Mumble installation, where only an administrator can replace it:
//!   there the approval follows the update (FR-19.87);
//! - every enabled and approved plugin runs in a helper process of its own, only while
//!   positional audio is on (FR-19.91, FR-19.97); once with a new fingerprint it also starts
//!   briefly to report its name (FR-19.92);
//! - a helper that crashes or hangs ends only that plugin, which is turned off and never
//!   restarted by Mumcord (FR-19.94);
//! - plugins that were turned on before approvals existed are carried over once (FR-19.100).
//!
//! Game plugins do not depend on the "Allow Mumble plugins" switch, but a run started with
//! `--no-mumble-plugins` starts none of them (FR-19.90).
//!
//! Log lines name the plugin id, the first characters of fingerprints, folder kinds, states,
//! codes and counters, never folder paths, programs or positions (section 16.7).

mod positions;
#[cfg(all(test, target_os = "linux"))]
mod tests;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use mumcord_mumble_plugins::abi;
use mumcord_mumble_plugins::protocol::{ApiError, ApiRequest, ApiResponse};
use mumcord_mumble_plugins::spawn::helper_path;
use mumcord_mumble_plugins::supervisor::{
    HelperConfig, Outcome, PluginHandler, PluginInfo, PluginProcess, Timings,
};
use mumcord_positional::PositionSource;
pub use mumcord_positional::plugins::{FolderAccess, FolderKind, PluginDir, SystemAccess};
use mumcord_positional::plugins::{
    GamePluginFile, Scanner, fingerprint_file, is_protected, plugin_dirs,
};
use mumcord_store::{GamePluginApproval, Store};
pub use mumcord_store::{GamePluginOrigin, GamePluginProblem};
use ring::rand::{SecureRandom, SystemRandom};
use tokio::runtime::Handle as Runtime;
use tokio::sync::watch;

use crate::session::lock;

/// Inspected files that may wait for the user's decision at once.
const MAX_PENDING: usize = 4;
/// How much longer than the helper's own stop time Mumcord waits before it ends a helper
/// itself.
const STOP_MARGIN: Duration = Duration::from_secs(2);
/// Characters of a fingerprint that log lines show (FR-19.70).
const FINGERPRINT_LOG_CHARS: usize = 16;

/// Why the manager refuses a request.
#[derive(Debug, thiserror::Error)]
pub enum GamePluginError {
    #[error("no such game plugin")]
    Unknown,
    /// An installed Mumble plugin has this id (FR-19.62).
    #[error("the game plugin is installed as a Mumble plugin")]
    ManagedElsewhere,
    /// The file has no approval, or not for its current fingerprint (FR-19.86, FR-19.87).
    #[error("the game plugin file needs the user's confirmation")]
    NeedsConfirmation,
    /// The token was used, cancelled or pushed out by newer requests.
    #[error("this plugin file is no longer waiting for a decision")]
    UnknownToken,
    /// The file changed after it was shown in the dialog; nothing was approved.
    #[error("the plugin file changed while it was shown")]
    FileChanged,
    #[error(transparent)]
    Store(#[from] mumcord_store::Error),
    #[error("{0}")]
    Internal(String),
}

pub type GamePluginResult<T> = Result<T, GamePluginError>;

/// What the settings show as a Game plugin's state (section 16.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamePluginState {
    Off,
    /// Turned on; waiting for positional audio or for its game.
    On,
    DeliveringPositions,
    /// No approval for this file yet (FR-19.86).
    NeedsConfirmation,
    /// The file is not the one the user approved (FR-19.87).
    Changed,
    /// It wants a plugin interface version Mumcord does not offer (FR-19.84).
    Incompatible,
    /// Its library could not be loaded or `mumble_init` failed.
    CannotLoad,
    StoppedAfterCrash,
    NotResponding,
    /// An installed Mumble plugin has this id; it is never started here (FR-19.85).
    ManagedElsewhere,
}

/// One Game plugin for the settings. Texts from the plugin or its file are untrusted: show
/// them as plain text only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamePluginView {
    pub id: String,
    pub file_name: String,
    pub folder: PathBuf,
    pub folder_kind: FolderKind,
    /// The folder is a protected Mumble installation (FR-19.87).
    pub protected: bool,
    pub size: u64,
    /// The fingerprint of the file as it is now.
    pub sha256: String,
    /// What the plugin reported at its first start with this fingerprint (FR-19.83).
    pub reported_name: Option<String>,
    pub reported_version: Option<String>,
    /// How the current file was approved; `None` without a fitting approval.
    pub origin: Option<GamePluginOrigin>,
    /// The approval followed an update of a protected Mumble installation in this run.
    pub updated_by_installation: bool,
    /// The user's switch, for a file that may run.
    pub enabled: bool,
    pub state: GamePluginState,
}

/// A Game plugin file for the consent dialog (FR-19.88).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamePluginCandidate {
    /// Names this file in [`GamePluginManager::approve`] and [`GamePluginManager::cancel`];
    /// valid once.
    pub token: String,
    pub id: String,
    pub file_name: String,
    pub folder: PathBuf,
    pub folder_kind: FolderKind,
    pub protected: bool,
    pub size: u64,
    pub sha256: String,
}

/// Where the manager finds and starts Game plugins.
#[derive(Clone)]
pub struct GamePluginsConfig {
    /// The folders searched, in order of precedence (FR-19.80).
    pub dirs: Vec<PluginDir>,
    /// The helper program; `None` if this installation lacks it, then no plugin can run.
    pub helper: Option<PathBuf>,
    /// This run was started with `--no-mumble-plugins`: no Game plugin starts (FR-19.90).
    pub no_mumble_plugins: bool,
    pub timings: Timings,
    /// The access checks of the protected-folder rule (FR-19.87).
    pub access: Arc<dyn FolderAccess>,
}

impl GamePluginsConfig {
    /// The configuration of the app: Mumcord's own `plugins` folder, then Mumble's; the helper
    /// that was installed with Mumcord; the system's access checks.
    pub fn new(mumcord_dir: PathBuf, no_mumble_plugins: bool) -> Self {
        Self {
            dirs: plugin_dirs(mumcord_dir),
            helper: helper_path(),
            no_mumble_plugins,
            timings: Timings::default(),
            access: Arc::new(SystemAccess),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Starting,
    Running,
    /// Asked to stop; gone once its helper has ended.
    Stopping,
}

/// A plugin whose helper is starting, running or stopping.
struct Slot {
    generation: u64,
    phase: Phase,
    process: Option<Arc<PluginProcess>>,
    /// Started only to report its name (FR-19.92); stopped right after.
    probe: bool,
    delivering: bool,
}

#[derive(Default)]
struct State {
    /// The files of the last scan.
    files: Vec<GamePluginFile>,
    slots: HashMap<String, Slot>,
    /// The enabled plugins as the settings had them at the last sync, in the order they were
    /// turned on: the order of precedence of their positions.
    enabled: Vec<String>,
    /// Positional audio is on.
    positional: bool,
    /// Ids of the installed Mumble plugins (FR-19.85).
    managed: Vec<String>,
    pending: VecDeque<(String, GamePluginFile)>,
    /// Approvals that followed a protected installation's update in this run.
    updated: HashSet<String>,
    generation: u64,
    next_number: u32,
    /// Helpers that ended unexpectedly in this run (FR-19.55b).
    helper_crashes: u64,
}

struct Inner {
    store: Arc<Mutex<Store>>,
    rt: Runtime,
    config: GamePluginsConfig,
    /// Apart from `state`: a scan reads files, and the position poll must never wait for it.
    scanner: Mutex<Scanner>,
    state: Mutex<State>,
    /// One request that starts or stops helpers at a time.
    ops: tokio::sync::Mutex<()>,
    changed: watch::Sender<u64>,
}

/// Owns the Game plugins' approvals and helper processes. Cheap to clone.
#[derive(Clone)]
pub struct GamePluginManager {
    inner: Arc<Inner>,
}

impl GamePluginManager {
    /// Starts nothing; see [`open`](Self::open).
    pub fn new(store: Arc<Mutex<Store>>, rt: Runtime, config: GamePluginsConfig) -> Self {
        let (changed, _) = watch::channel(0);
        Self {
            inner: Arc::new(Inner {
                store,
                rt,
                config,
                scanner: Mutex::default(),
                state: Mutex::new(State {
                    next_number: 1,
                    ..State::default()
                }),
                ops: tokio::sync::Mutex::new(()),
                changed,
            }),
        }
    }

    /// Scans the folders and carries over the plugins that were turned on before approvals
    /// existed, once (FR-19.100). `managed` are the ids of the installed Mumble plugins and
    /// `positional` says whether positional audio is on; the enabled plugins start as these
    /// say.
    pub async fn open(&self, managed: &[String], positional: bool) -> GamePluginResult<()> {
        let _op = self.inner.ops.lock().await;
        {
            let mut state = lock(&self.inner.state);
            state.managed = managed.iter().map(|id| id.to_lowercase()).collect();
            state.positional = positional;
        }
        self.scan().await?;
        self.carry_over()?;
        self.sync().await;
        Ok(())
    }

    /// Stops every helper; for the end of the app.
    pub async fn shutdown(&self) {
        let _op = self.inner.ops.lock().await;
        let ids: Vec<String> = lock(&self.inner.state).slots.keys().cloned().collect();
        lock(&self.inner.state).positional = false;
        self.end(&ids).await;
    }

    /// A value that changes whenever [`list`](Self::list) may give another answer.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.inner.changed.subscribe()
    }

    /// This run was started with `--no-mumble-plugins`: no Game plugin starts (FR-19.90).
    pub fn disabled_for_run(&self) -> bool {
        self.inner.config.no_mumble_plugins
    }

    /// Helpers that ended unexpectedly since Mumcord started. Kept in memory only.
    pub fn helper_crashes(&self) -> u64 {
        lock(&self.inner.state).helper_crashes
    }

    /// The Game plugins found, in order of precedence, after a scan that reads only new and
    /// changed files.
    pub async fn list(&self) -> GamePluginResult<Vec<GamePluginView>> {
        self.scan().await?;
        let enabled = self.inner.store().settings()?.enabled_plugins;
        let approvals: HashMap<String, GamePluginApproval> = self
            .inner
            .store()
            .game_plugin_approvals()?
            .into_iter()
            .map(|approval| (approval.id.clone(), approval))
            .collect();
        let state = lock(&self.inner.state);
        Ok(state
            .files
            .iter()
            .map(|file| {
                let protected = self.inner.protected(file);
                let approval = approvals.get(&file.id);
                let fits = approval.filter(|a| a.sha256 == file.sha256);
                let slot = state.slots.get(&file.id).filter(|slot| !slot.probe);
                let managed = state.managed.contains(&file.id);
                let switched_on = enabled.contains(&file.id);
                let view_state = match (managed, approval, fits) {
                    (true, ..) => GamePluginState::ManagedElsewhere,
                    (false, None, _) => GamePluginState::NeedsConfirmation,
                    (false, Some(_), None) => GamePluginState::Changed,
                    (false, Some(_), Some(approval)) => match approval.last_problem {
                        Some(GamePluginProblem::Incompatible) => GamePluginState::Incompatible,
                        Some(GamePluginProblem::CannotLoad) => GamePluginState::CannotLoad,
                        Some(GamePluginProblem::Crash) => GamePluginState::StoppedAfterCrash,
                        Some(GamePluginProblem::NotResponding) => GamePluginState::NotResponding,
                        None if slot.is_some_and(|slot| slot.delivering) => {
                            GamePluginState::DeliveringPositions
                        }
                        None if switched_on => GamePluginState::On,
                        None => GamePluginState::Off,
                    },
                };
                GamePluginView {
                    id: file.id.clone(),
                    file_name: file.file_name.clone(),
                    folder: file.folder.clone(),
                    folder_kind: file.kind,
                    protected,
                    size: file.size,
                    sha256: file.sha256.clone(),
                    reported_name: fits.and_then(|a| a.reported_name.clone()),
                    reported_version: fits.and_then(|a| a.reported_version.clone()),
                    origin: fits.map(|a| a.origin),
                    updated_by_installation: fits.is_some() && state.updated.contains(&file.id),
                    enabled: switched_on && fits.is_some() && !managed,
                    state: view_state,
                }
            })
            .collect())
    }

    /// The file of a Game plugin for the consent dialog (FR-19.88). Nothing of it runs.
    pub async fn consent(&self, id: &str) -> GamePluginResult<GamePluginCandidate> {
        self.scan().await?;
        let mut state = lock(&self.inner.state);
        let file = state
            .files
            .iter()
            .find(|file| file.id == id)
            .cloned()
            .ok_or(GamePluginError::Unknown)?;
        if state.managed.contains(&file.id) {
            return Err(GamePluginError::ManagedElsewhere);
        }
        let mut bytes = [0u8; 16];
        SystemRandom::new().fill(&mut bytes).map_err(|_| {
            GamePluginError::Internal("the system gave no random numbers".to_owned())
        })?;
        let token: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let candidate = GamePluginCandidate {
            token: token.clone(),
            id: file.id.clone(),
            file_name: file.file_name.clone(),
            folder: file.folder.clone(),
            folder_kind: file.kind,
            protected: self.inner.protected(&file),
            size: file.size,
            sha256: file.sha256.clone(),
        };
        while state.pending.len() >= MAX_PENDING {
            state.pending.pop_front();
        }
        state.pending.push_back((token, file));
        Ok(candidate)
    }

    /// Forgets a file the user did not confirm.
    pub fn cancel(&self, token: &str) {
        self.take_pending(token);
    }

    /// Stores the approval of the file the user confirmed in the dialog, if it still has the
    /// fingerprint shown there. Returns the plugin's id; turning it on is up to the caller.
    pub async fn approve(&self, token: &str) -> GamePluginResult<String> {
        let (_, file) = self
            .take_pending(token)
            .ok_or(GamePluginError::UnknownToken)?;
        let path = file.path.clone();
        let now = self.blocking(move || fingerprint_file(&path)).await?;
        if now.ok().as_deref() != Some(file.sha256.as_str()) {
            return Err(GamePluginError::FileChanged);
        }
        self.inner.store().approve_game_plugin(
            &file.id,
            &file.path.to_string_lossy(),
            &file.sha256,
            GamePluginOrigin::Confirmed,
            crate::chat::now_millis(),
        )?;
        lock(&self.inner.state).updated.remove(&file.id);
        tracing::info!(
            plugin = %file.id,
            fingerprint = fingerprint_prefix(&file.sha256),
            folder = ?file.kind,
            "Game plugin approved"
        );
        self.inner.notify();
        Ok(file.id)
    }

    /// Checks that the user may turn `id` on: it is listed, not managed elsewhere and its file
    /// is approved (FR-19.86). Forgets why it stopped before, as the user tries again.
    pub async fn prepare_enable(&self, id: &str) -> GamePluginResult<()> {
        let views = self.list().await?;
        let view = views
            .iter()
            .find(|view| view.id == id)
            .ok_or(GamePluginError::Unknown)?;
        match view.state {
            GamePluginState::ManagedElsewhere => Err(GamePluginError::ManagedElsewhere),
            GamePluginState::NeedsConfirmation | GamePluginState::Changed => {
                Err(GamePluginError::NeedsConfirmation)
            }
            _ => {
                self.inner.store().set_game_plugin_problem(id, None)?;
                Ok(())
            }
        }
    }

    /// Starts and stops helpers as the settings say: the enabled plugins while positional
    /// audio is on. Call it after `enabled_plugins` changed.
    pub async fn apply(&self) {
        let _op = self.inner.ops.lock().await;
        self.sync().await;
    }

    /// Follows the positional audio switch (FR-19.91).
    pub async fn set_positional(&self, on: bool) {
        let _op = self.inner.ops.lock().await;
        let was = std::mem::replace(&mut lock(&self.inner.state).positional, on);
        if was != on {
            tracing::info!(on, "Game plugins follow positional audio");
            self.sync().await;
        }
    }

    /// Names the ids of the installed Mumble plugins (FR-19.85): a Game plugin with one of
    /// them is stopped and listed as managed elsewhere.
    pub async fn set_managed_elsewhere(&self, ids: &[String]) {
        let _op = self.inner.ops.lock().await;
        lock(&self.inner.state).managed = ids.iter().map(|id| id.to_lowercase()).collect();
        self.sync().await;
        self.inner.notify();
    }

    /// The enabled Game plugins as one position source, in the order they were turned on.
    pub fn position_source(&self) -> Box<dyn PositionSource> {
        Box::new(positions::source(&self.inner))
    }

    fn take_pending(&self, token: &str) -> Option<(String, GamePluginFile)> {
        let mut state = lock(&self.inner.state);
        let at = state.pending.iter().position(|(t, _)| t == token)?;
        state.pending.remove(at)
    }

    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> GamePluginResult<T> {
        self.inner
            .rt
            .spawn_blocking(work)
            .await
            .map_err(|error| GamePluginError::Internal(error.to_string()))
    }

    async fn scan(&self) -> GamePluginResult<()> {
        let inner = self.inner.clone();
        let files = self
            .blocking(move || lock(&inner.scanner).scan(&inner.config.dirs))
            .await?;
        lock(&self.inner.state).files = files;
        Ok(())
    }

    /// FR-19.100, FR-19.101, FR-19.103: approves the current files of the plugins that were
    /// turned on before this version, once, keeps exactly those on and asks for the
    /// information line. Plugins whose file is not found are turned off.
    fn carry_over(&self) -> GamePluginResult<()> {
        let store = self.inner.store();
        let waiting = store.game_plugin_carry_over()?;
        if waiting.is_empty() {
            return Ok(());
        }
        let mut settings = store.settings()?;
        let files = lock(&self.inner.state).files.clone();
        let now = crate::chat::now_millis();
        let mut carried: Vec<String> = Vec::new();
        // In the order they were turned on: the order of precedence of their positions.
        for id in settings
            .enabled_plugins
            .iter()
            .filter(|id| waiting.contains(id))
        {
            // Ids followed the file name's letter case before; they are lower case now.
            let Some(file) = files.iter().find(|file| file.id == id.to_lowercase()) else {
                continue;
            };
            if carried.contains(&file.id) {
                continue;
            }
            store.approve_game_plugin(
                &file.id,
                &file.path.to_string_lossy(),
                &file.sha256,
                GamePluginOrigin::CarriedOver,
                now,
            )?;
            tracing::info!(
                plugin = %file.id,
                fingerprint = fingerprint_prefix(&file.sha256),
                folder = ?file.kind,
                "Game plugin carried over"
            );
            carried.push(file.id.clone());
        }
        tracing::info!(
            enabled = waiting.len(),
            carried = carried.len(),
            "Game plugins carried over to helper processes"
        );
        settings.enabled_plugins = carried;
        settings.game_plugins_notice_seen = false;
        store.save_settings(&settings)?;
        store.set_game_plugin_carry_over(&[])?;
        Ok(())
    }

    /// Brings the helpers in line with the settings. Callers hold `ops`.
    async fn sync(&self) {
        let enabled = match self.inner.store().settings() {
            Ok(settings) => settings.enabled_plugins,
            Err(error) => {
                tracing::error!(%error, "reading the enabled Game plugins failed");
                return;
            }
        };
        let approvals: HashMap<String, GamePluginApproval> =
            match self.inner.store().game_plugin_approvals() {
                Ok(approvals) => approvals.into_iter().map(|a| (a.id.clone(), a)).collect(),
                Err(error) => {
                    tracing::error!(%error, "reading the Game plugin approvals failed");
                    return;
                }
            };
        let (stop, start) = {
            let mut state = lock(&self.inner.state);
            state.enabled.clone_from(&enabled);
            let may_run = |id: &String| {
                !self.inner.config.no_mumble_plugins
                    && !state.managed.contains(id)
                    && approvals.get(id).is_some_and(|a| a.last_problem.is_none())
            };
            // While positional audio is off, only a plugin that never reported its name with
            // this fingerprint starts, once (FR-19.92).
            let wanted: Vec<(String, bool)> = enabled
                .iter()
                .filter(|id| may_run(id))
                .filter_map(|id| {
                    if state.positional {
                        Some((id.clone(), false))
                    } else {
                        let unnamed = approvals.get(id)?.reported_name.is_none();
                        unnamed.then(|| (id.clone(), true))
                    }
                })
                .collect();
            let stop: Vec<String> = state
                .slots
                .iter()
                .filter(|(id, slot)| {
                    slot.phase != Phase::Stopping
                        && !slot.probe
                        && !wanted.iter().any(|(w, _)| w == *id)
                })
                .map(|(id, _)| id.clone())
                .collect();
            let start: Vec<(String, bool)> = wanted
                .into_iter()
                .filter(|(id, _)| !state.slots.contains_key(id))
                .collect();
            (stop, start)
        };
        self.end(&stop).await;
        for (id, probe) in start {
            if let Some(approval) = approvals.get(&id) {
                self.launch(&id, approval.clone(), probe).await;
            }
        }
    }

    async fn launch(&self, id: &str, approval: GamePluginApproval, probe: bool) {
        let (generation, number, file) = {
            let mut state = lock(&self.inner.state);
            let Some(file) = state.files.iter().find(|file| file.id == id).cloned() else {
                return;
            };
            state.generation += 1;
            let generation = state.generation;
            let number = state.next_number;
            state.next_number = state.next_number.wrapping_add(1).max(1);
            state.slots.insert(
                id.to_owned(),
                Slot {
                    generation,
                    phase: Phase::Starting,
                    process: None,
                    probe,
                    delivering: false,
                },
            );
            (generation, number, file)
        };
        self.inner.notify();
        let inner = self.inner.clone();
        let started = self
            .blocking(move || inner.launch_blocking(&file, &approval, generation, number, probe))
            .await;
        if let Err(error) = started {
            tracing::error!(plugin = %id, %error, "starting a Game plugin failed");
            self.inner.remove_slot(id, generation);
            self.inner.notify();
        }
    }

    /// Stops these plugins and returns when their helpers are gone.
    async fn end(&self, ids: &[String]) {
        let mut asked = false;
        for id in ids {
            asked |= self.inner.request_stop(id);
        }
        if !asked {
            return;
        }
        let limit = self.inner.config.timings.stop_grace + STOP_MARGIN;
        let mut changed = self.inner.changed.subscribe();
        let gone = async {
            loop {
                let none_left = {
                    let state = lock(&self.inner.state);
                    ids.iter().all(|id| !state.slots.contains_key(id))
                };
                if none_left || changed.changed().await.is_err() {
                    return;
                }
            }
        };
        if tokio::time::timeout(limit, gone).await.is_ok() {
            return;
        }
        // The supervisor ends a helper that does not stop by itself; this is the net below
        // it, so "stopped" never depends on a plugin's cooperation.
        let left: Vec<Slot> = {
            let mut state = lock(&self.inner.state);
            ids.iter().filter_map(|id| state.slots.remove(id)).collect()
        };
        tracing::warn!(
            count = left.len(),
            "Game plugin helpers did not stop in time and were ended"
        );
        self.inner.notify();
        release(left);
    }
}

impl Inner {
    fn store(&self) -> std::sync::MutexGuard<'_, Store> {
        lock(&self.store)
    }

    fn notify(&self) {
        self.changed.send_modify(|revision| *revision += 1);
    }

    fn protected(&self, file: &GamePluginFile) -> bool {
        file.kind == FolderKind::MumbleInstallation
            && is_protected(self.config.access.as_ref(), &file.path)
    }

    fn request_stop(&self, id: &str) -> bool {
        let process = {
            let mut state = lock(&self.state);
            let Some(slot) = state.slots.get_mut(id) else {
                return false;
            };
            slot.phase = Phase::Stopping;
            slot.delivering = false;
            slot.process.clone()
        };
        if let Some(process) = process {
            process.stop();
        }
        self.notify();
        true
    }

    fn remove_slot(&self, id: &str, generation: u64) -> Option<Slot> {
        let mut state = lock(&self.state);
        if state.slots.get(id)?.generation != generation {
            return None;
        }
        state.slots.remove(id)
    }

    /// The blocking part of a start: the fingerprint check against the approval (FR-19.86,
    /// FR-19.87), then the helper process.
    fn launch_blocking(
        self: &Arc<Self>,
        file: &GamePluginFile,
        approval: &GamePluginApproval,
        generation: u64,
        number: u32,
        probe: bool,
    ) {
        let id = file.id.as_str();
        let refuse = |inner: &Self| {
            inner.remove_slot(id, generation);
            inner.notify();
        };
        let sha256 = match fingerprint_file(&file.path) {
            Ok(sha256) => sha256,
            Err(error) => {
                tracing::warn!(plugin = %id, error = ?error.kind(), "Game plugin file not readable");
                return refuse(self);
            }
        };
        if sha256 != approval.sha256 {
            if !self.protected(file) {
                tracing::warn!(
                    plugin = %id,
                    approved = fingerprint_prefix(&approval.sha256),
                    found = fingerprint_prefix(&sha256),
                    "Game plugin not started: its file changed since it was approved"
                );
                return refuse(self);
            }
            if let Err(error) = self.follow_update(file, &approval.sha256, &sha256) {
                tracing::error!(plugin = %id, %error, "storing a followed update failed");
                return refuse(self);
            }
        }
        let Some(helper) = self.config.helper.clone() else {
            tracing::error!(plugin = %id, "the helper program for plugins is missing");
            self.store_problem(id, GamePluginProblem::CannotLoad);
            return refuse(self);
        };
        let still_starting = lock(&self.state)
            .slots
            .get(id)
            .is_some_and(|slot| slot.generation == generation && slot.phase == Phase::Starting);
        if !still_starting {
            return refuse(self);
        }
        let mut config = HelperConfig::new(helper, file.path.clone(), number);
        config.timings = self.config.timings;
        // Game plugins get the interface they always had: positions on, nothing else asks.
        config.deactivate_features = abi::FEATURE_NONE;
        let handler = Arc::new(Handler {
            inner: Arc::downgrade(self),
            id: id.to_owned(),
            generation,
            sha256: sha256.clone(),
            probe,
        });
        let process = match PluginProcess::start(config, handler) {
            Ok(process) => Arc::new(process),
            Err(error) => {
                tracing::error!(
                    plugin = %id,
                    error = ?error.kind(),
                    "starting the helper of a Game plugin failed"
                );
                self.store_problem(id, GamePluginProblem::CannotLoad);
                return refuse(self);
            }
        };
        tracing::info!(
            plugin = %id,
            fingerprint = fingerprint_prefix(&sha256),
            probe,
            "Game plugin helper started"
        );
        let stop = {
            let mut state = lock(&self.state);
            match state.slots.get_mut(id) {
                Some(slot) if slot.generation == generation => {
                    slot.process = Some(process.clone());
                    slot.phase == Phase::Stopping
                }
                _ => false,
            }
        };
        if stop {
            process.stop();
        }
    }

    /// FR-19.87: a protected installation replaced an approved file; the approval moves to
    /// the new fingerprint.
    fn follow_update(
        &self,
        file: &GamePluginFile,
        old: &str,
        new: &str,
    ) -> mumcord_store::Result<()> {
        self.store().approve_game_plugin(
            &file.id,
            &file.path.to_string_lossy(),
            new,
            GamePluginOrigin::FollowedProtectedUpdate,
            crate::chat::now_millis(),
        )?;
        lock(&self.state).updated.insert(file.id.clone());
        tracing::info!(
            plugin = %file.id,
            old = fingerprint_prefix(old),
            new = fingerprint_prefix(new),
            "Game plugin approval followed an update of the Mumble installation"
        );
        self.notify();
        Ok(())
    }

    /// Records why a plugin stopped and turns it off, so Mumcord never starts it again by
    /// itself (FR-19.94).
    fn store_problem(&self, id: &str, problem: GamePluginProblem) {
        let stored = {
            let store = self.store();
            store
                .set_game_plugin_problem(id, Some(problem))
                .and_then(|_| {
                    let mut settings = store.settings()?;
                    if settings.enabled_plugins.iter().any(|p| p == id) {
                        settings.enabled_plugins.retain(|p| p != id);
                        store.save_settings(&settings)?;
                    }
                    Ok(())
                })
        };
        lock(&self.state).enabled.retain(|p| p != id);
        if let Err(error) = stored {
            tracing::error!(plugin = %id, %error, "storing why a Game plugin stopped failed");
        }
    }

    fn on_started(&self, plugin: &Handler, info: &PluginInfo) {
        let version = info.version.map(|version| version.to_string());
        let api_version = info.api_version.to_string();
        let stored = self.store().set_game_plugin_reported(
            &plugin.id,
            &plugin.sha256,
            &info.name,
            version.as_deref(),
            &api_version,
        );
        if let Err(error) = stored {
            tracing::error!(plugin = %plugin.id, %error, "storing what a Game plugin reports failed");
        }
        let probe_done = {
            let mut state = lock(&self.state);
            match state.slots.get_mut(&plugin.id) {
                Some(slot) if slot.generation == plugin.generation => {
                    if slot.phase == Phase::Starting {
                        slot.phase = Phase::Running;
                    }
                    slot.probe.then(|| slot.process.clone()).flatten()
                }
                _ => None,
            }
        };
        tracing::info!(
            plugin = %plugin.id,
            version = version.as_deref(),
            fingerprint = fingerprint_prefix(&plugin.sha256),
            api_version,
            "Game plugin running"
        );
        if let Some(process) = probe_done {
            // It only had to report its name (FR-19.92).
            process.stop();
        }
        self.notify();
    }

    fn on_exited(&self, plugin: &Handler, outcome: &Outcome) {
        let problem = match outcome {
            Outcome::Stopped => None,
            Outcome::Crashed | Outcome::ProtocolError { .. } => Some(GamePluginProblem::Crash),
            Outcome::NotResponding => Some(GamePluginProblem::NotResponding),
            Outcome::Incompatible { .. } => Some(GamePluginProblem::Incompatible),
            // Game plugins never ask for a sandbox; a failed one is a file that cannot load.
            Outcome::CannotLoad { .. }
            | Outcome::InitFailed { .. }
            | Outcome::SandboxFailed { .. } => Some(GamePluginProblem::CannotLoad),
        };
        let (process, helper_crashes) = {
            let mut state = lock(&self.state);
            if problem == Some(GamePluginProblem::Crash) {
                state.helper_crashes += 1;
            }
            let current = state
                .slots
                .get(&plugin.id)
                .is_some_and(|slot| slot.generation == plugin.generation);
            let slot = current.then(|| state.slots.remove(&plugin.id)).flatten();
            (slot.and_then(|slot| slot.process), state.helper_crashes)
        };
        if let Some(problem) = problem {
            self.store_problem(&plugin.id, problem);
        }
        let code = match outcome {
            Outcome::InitFailed { code } => Some(*code),
            _ => None,
        };
        tracing::info!(
            plugin = %plugin.id,
            fingerprint = fingerprint_prefix(&plugin.sha256),
            probe = plugin.probe,
            ?problem,
            code,
            helper_crashes,
            "Game plugin stopped"
        );
        self.notify();
        if let Some(process) = process {
            release(process);
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        let slots = std::mem::take(&mut lock(&self.state).slots);
        if !slots.is_empty() {
            release(slots);
        }
    }
}

/// Lets go of helper handles on a thread of their own: the last handle of a running helper
/// ends it and reports that to its handler, which must not happen on the supervisor's own
/// thread.
fn release<T: Send + 'static>(helpers: T) {
    let spawned = std::thread::Builder::new()
        .name("game-plugin-release".to_owned())
        .spawn(move || drop(helpers));
    if let Err(error) = spawned {
        tracing::error!(error = ?error.kind(), "no thread to release Game plugin helpers");
    }
}

/// The engine's side of one Game plugin helper.
struct Handler {
    inner: Weak<Inner>,
    id: String,
    generation: u64,
    /// The fingerprint checked before this start.
    sha256: String,
    probe: bool,
}

impl PluginHandler for Handler {
    fn started(&self, info: &PluginInfo) {
        if let Some(inner) = self.inner.upgrade() {
            inner.on_started(self, info);
        }
    }

    /// Game plugins get a Mumble API on which every function answers with an error
    /// (FR-19.89).
    fn api_request(&self, _request: ApiRequest) -> ApiResponse {
        ApiResponse::Error(ApiError::Generic)
    }

    fn log(&self, line: &str) {
        // The text is the plugin's own (FR-19.71); the supervisor has cut and rate-limited it.
        tracing::info!(plugin = %self.id, text = line, "Game plugin wrote to the log");
    }

    fn exited(&self, outcome: &Outcome) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        inner.on_exited(self, outcome);
        if self.probe {
            // Positional audio may have been turned on while it reported its name.
            let manager = GamePluginManager {
                inner: inner.clone(),
            };
            inner.rt.spawn(async move { manager.apply().await });
        }
    }
}

fn fingerprint_prefix(sha256: &str) -> &str {
    sha256.get(..FINGERPRINT_LOG_CHARS).unwrap_or(sha256)
}
