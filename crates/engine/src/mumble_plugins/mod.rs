//! Installed Mumble plugins (spec 19, phase A): third-party native libraries written for the
//! Mumble client's plugin interface.
//!
//! These are not Mumcord's own plugins: those are WebAssembly components run by the plugin
//! service, and [`crate::plugins`] is the engine's bridge for them. A Mumble plugin is native
//! code with the user's full rights, so each one runs in a helper process of its own
//! (`mumcord_mumble_plugins::supervisor`) and only after the user approved exactly that file.
//!
//! [`MumblePluginManager`] is the one entry point for everything the app does with them:
//! - the global switch `mumblePluginsAllowed` and the "no Mumble plugins" run (FR-19.1,
//!   FR-19.4, FR-19.5): while either says no, no helper is started and no file is inspected or
//!   installed;
//! - the install flow (FR-19.6 … FR-19.16, FR-19.21): [`inspect`](MumblePluginManager::inspect)
//!   reads a picked file without running anything of it and keeps what it read under a
//!   one-time token, [`install`](MumblePluginManager::install) stores exactly those bytes and
//!   the approval of their fingerprint;
//! - start and stop (FR-19.29, FR-19.52, FR-19.54, FR-19.55): the fingerprint is checked before
//!   every start, and a plugin that crashed, hung or could not be loaded is switched off in the
//!   store and never restarted by Mumcord;
//! - the list the settings page shows, with a change signal
//!   ([`subscribe`](MumblePluginManager::subscribe)).
//!
//! What a running plugin may learn about the servers comes through [`MumbleApiSource`], and
//! [`broadcast_event`](MumblePluginManager::broadcast_event) tells every running plugin what
//! happens there.
//!
//! Log lines written here name the plugin id, its reported version, the first characters of
//! its fingerprint, states, codes and counters, and nothing else (FR-19.70). Text a plugin
//! writes itself is logged as the plugin's own (FR-19.71). Helper crashes are counted here
//! only; they are not crashes of Mumcord and never reach its crash reports (FR-19.55b).

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use mumcord_mumble_plugins::abi;
use mumcord_mumble_plugins::audio::{AudioBridge, AudioHub};
use mumcord_mumble_plugins::install::{Candidate, InstallStore, PluginId, Verification};
use mumcord_mumble_plugins::sandbox::{self, SandboxLimits, SandboxRequest};
use mumcord_mumble_plugins::spawn::helper_path;
use mumcord_mumble_plugins::supervisor::{
    HelperConfig, Outcome, PluginHandler, PluginInfo, PluginProcess,
};
pub use mumcord_store::MumblePluginPermissions;
use mumcord_store::{MumblePluginApproval, MumblePluginProblem, MumblePluginRecord, Store};
use ring::rand::{SecureRandom, SystemRandom};
use tokio::runtime::Handle as Runtime;
use tokio::sync::watch;

use crate::session::lock;

/// Why a plugin file is refused; the app turns it into a message of its own.
pub use mumcord_mumble_plugins::Error as MumblePluginFileError;
pub use mumcord_mumble_plugins::inspect::Abilities as MumblePluginAbilities;
pub use mumcord_mumble_plugins::protocol::{ApiError, ApiRequest, ApiResponse, PluginEvent};
pub use mumcord_mumble_plugins::sandbox::{
    FileLimit as MumblePluginFileLimit, SandboxLimits as MumblePluginSandboxLimits,
    SandboxNote as MumblePluginSandboxNote,
};
pub use mumcord_mumble_plugins::supervisor::Timings;

mod actions;
mod audio;
mod gate;
mod keys;
mod phase_b;
pub(crate) mod positional;
mod sessions;
#[cfg(all(test, target_os = "linux"))]
mod tests;

pub(crate) use actions::Actions;
pub use gate::MumblePluginPermission;
use gate::{Permissions, RateLimit};
pub(crate) use sessions::{SessionApi, Sessions};

/// Inspected files that may wait for the user's decision at once. Each holds a whole library
/// in memory, so an app that keeps asking without ever answering must not collect them; the
/// oldest is forgotten first.
const MAX_PENDING: usize = 4;
/// How much longer than the helper's own stop time Mumcord waits before it ends a helper
/// itself. With the default timings a plugin is gone 5 seconds after the request (FR-19.5).
const STOP_MARGIN: Duration = Duration::from_secs(2);
/// Characters of a fingerprint that log lines show (FR-19.70).
const FINGERPRINT_LOG_CHARS: usize = 16;

/// Why the manager refuses a request.
#[derive(Debug, thiserror::Error)]
pub enum MumblePluginError {
    /// The setting `mumblePluginsAllowed` is off (FR-19.1).
    #[error("Mumble plugins are switched off")]
    NotAllowed,
    /// Mumcord was started without Mumble plugins (FR-19.4).
    #[error("Mumble plugins are stopped for this run")]
    DisabledForRun,
    #[error("this Mumble plugin is not installed")]
    UnknownPlugin,
    /// The token was used, cancelled or pushed out by newer requests.
    #[error("this plugin file is no longer waiting for a decision")]
    UnknownToken,
    #[error(transparent)]
    File(#[from] mumcord_mumble_plugins::Error),
    #[error(transparent)]
    Store(#[from] mumcord_store::Error),
    #[error("{0}")]
    Internal(String),
}

pub type MumblePluginResult<T> = Result<T, MumblePluginError>;

/// What the settings page shows as a plugin's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MumblePluginState {
    Off,
    /// Its helper process is starting; the plugin is not initialised yet.
    Starting,
    Running,
    /// It wants a plugin interface version Mumcord does not offer.
    Incompatible,
    /// Its library is missing, could not be loaded or refused to initialise.
    CannotLoad,
    /// Its helper process ended unexpectedly (FR-19.54).
    StoppedAfterCrash,
    /// It did not answer in time and was ended (FR-19.55).
    NotResponding,
    /// The installed file is not the one the user approved (FR-19.52).
    Changed,
}

/// One installed Mumble plugin for the settings page. Every text comes from the plugin or its
/// file and is untrusted: show it as plain text only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MumblePluginView {
    pub id: String,
    /// The permission switches (section 3).
    pub permissions: MumblePluginPermissions,
    /// The one-time confirmation of "Audio access" was shown (FR-19.51e).
    pub audio_confirmed: bool,
    /// Mumcord turned "Audio access" off because the plugin was too slow (FR-19.51b); stays
    /// until the user turns it on again.
    pub audio_too_slow: bool,
    /// The plugin runs and delivers positions for positional audio (FR-19.49).
    pub delivering_positions: bool,
    /// The plugin says an update is available here (FR-19.57): an `https://` address of at
    /// most 500 characters, untrusted plain text that Mumcord never opens or fetches.
    pub update_url: Option<String>,
    /// What the plugin called itself when it last ran.
    pub reported_name: Option<String>,
    /// The name in the bundle's manifest, if it was installed from a bundle.
    pub bundle_name: Option<String>,
    pub reported_version: Option<String>,
    pub bundle_version: Option<String>,
    pub author: Option<String>,
    pub description: Option<String>,
    /// The plugin interface version the plugin was built for.
    pub api_version: Option<String>,
    pub file_name: String,
    pub size: u64,
    /// The approved fingerprint: SHA-256 as 64 lower-case hex digits.
    pub sha256: String,
    /// What the approved library can ask for (FR-19.11). Read from the approved library only: `None` if the installed file is
    /// missing or another one and the manager has not read the approved one before.
    pub abilities: Option<MumblePluginAbilities>,
    pub state: MumblePluginState,
    /// The user's switch. It stays on while the global switch keeps the plugin stopped.
    pub enabled: bool,
    /// The user's sandbox switch (#981), off by default.
    pub sandbox: bool,
    /// What the sandbox blocks: what the running helper reported, else what it will block on
    /// this computer with the current switches. Only meaningful while `sandbox` is on.
    pub sandbox_limits: SandboxLimits,
}

/// The plugin a candidate would replace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledMumblePlugin {
    /// The version the plugin reported when it last ran, else the one of its bundle.
    pub version: Option<String>,
    /// The fingerprint approved so far.
    pub sha256: String,
}

/// An inspected plugin file for the consent dialog (FR-19.21). Untrusted plain text, like
/// [`MumblePluginView`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MumblePluginCandidate {
    /// Names this candidate in [`MumblePluginManager::install`] and
    /// [`MumblePluginManager::cancel`]; valid once.
    pub token: String,
    pub id: String,
    /// The bundle's name, else the file name.
    pub display_name: String,
    pub file_name: String,
    pub bundle_version: Option<String>,
    pub size: u64,
    /// The fingerprint the user is asked to approve.
    pub sha256: String,
    pub abilities: MumblePluginAbilities,
    /// Set if a plugin with this id is installed; approving replaces it.
    pub installed: Option<InstalledMumblePlugin>,
}

/// Answers the read-only Mumble API calls of running plugins from the state of the server
/// connections (FR-19.32). Called on a thread of the plugin's supervisor; the plugin waits at
/// most a second, so answer from state that is at hand.
pub trait MumbleApiSource: Send + Sync + 'static {
    /// `plugin_id` is the installed plugin that asks.
    fn answer(&self, plugin_id: &str, request: ApiRequest) -> ApiResponse;

    /// Calls `greet` once with the ids of the synchronised server connections; no connection
    /// may come or go until `greet` returns. This is how a plugin that starts while servers
    /// are connected is told about exactly those servers.
    fn with_connections(&self, greet: &mut dyn FnMut(&[i32])) {
        greet(&[]);
    }

    /// Carries out an action, a settings request, plugin data or a sound sample (phase B).
    /// The manager has checked the plugin's switches and limits before.
    fn act(&self, _plugin_id: &str, _request: ApiRequest) -> ApiResponse {
        ApiResponse::Error(ApiError::Generic)
    }

    /// The connection id of a server that is offered to the plugins.
    fn connection_of_server(&self, _server_id: mumcord_store::ServerId) -> Option<i32> {
        None
    }
}

/// The answers while Mumcord is connected to no server.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoConnection;

impl MumbleApiSource for NoConnection {
    fn answer(&self, _plugin_id: &str, request: ApiRequest) -> ApiResponse {
        ApiResponse::Error(match request {
            ApiRequest::GetActiveServerConnection => ApiError::NoActiveConnection,
            _ => ApiError::Generic,
        })
    }
}

/// Where the manager keeps and starts plugins.
#[derive(Debug, Clone)]
pub struct MumblePluginsConfig {
    /// The folder of the installed libraries.
    pub root: PathBuf,
    /// The helper program; `None` if this installation lacks it, then no plugin can be loaded.
    pub helper: Option<PathBuf>,
    /// This run was started with all Mumble plugins stopped (FR-19.4). Stored settings and
    /// switches stay as they are.
    pub no_mumble_plugins: bool,
    pub timings: Timings,
    /// Where the audio threads pick up the plugins with "Audio access" (phase C).
    pub audio: Arc<AudioHub>,
}

impl MumblePluginsConfig {
    /// The configuration of the app: plugins in `<data_dir>/mumble-plugins`, the helper that
    /// was installed with Mumcord, the timings of FR-19.55.
    pub fn new(data_dir: &Path, no_mumble_plugins: bool) -> Self {
        Self {
            root: data_dir.join("mumble-plugins"),
            helper: helper_path(),
            no_mumble_plugins,
            timings: Timings::default(),
            audio: Arc::default(),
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

/// A plugin that is starting, running or stopping.
struct Slot {
    /// Tells this start from an earlier one of the same plugin.
    generation: u64,
    phase: Phase,
    /// `None` while the file is checked and the helper is being started.
    process: Option<Arc<PluginProcess>>,
    /// The plugin was told which servers are connected; only then it gets their events.
    greeted: bool,
    /// Its switches, shared with its [`Handler`].
    permissions: Arc<Permissions>,
    /// The update address it reported, if it may be shown.
    update_url: Option<String>,
    /// It delivers positions right now.
    delivering_positions: bool,
    /// Its shared audio file while its audio callbacks run (phase C).
    audio: Option<Arc<AudioBridge>>,
    /// What its sandbox blocks, as the helper reported at the start.
    sandbox: Option<SandboxLimits>,
}

/// An inspected file waiting for the user's decision.
struct Pending {
    token: String,
    candidate: Candidate,
    bundle_name: Option<String>,
    bundle_version: Option<String>,
}

#[derive(Default)]
struct State {
    /// The global switch (FR-19.1).
    allowed: bool,
    slots: HashMap<String, Slot>,
    pending: VecDeque<Pending>,
    /// Abilities of the approved libraries by plugin id, each with the fingerprint it was
    /// read from. Recomputed from the installed file when missing, so nothing is stored.
    abilities: HashMap<String, (String, MumblePluginAbilities)>,
    generation: u64,
    /// The number the next started plugin is initialised with.
    next_number: u32,
    /// Helpers that ended unexpectedly in this run (FR-19.55b).
    helper_crashes: u64,
    /// A password field of Mumcord has the focus: no key events go out (FR-19.47).
    password_focus: bool,
}

struct Inner {
    store: Arc<Mutex<Store>>,
    rt: Runtime,
    files: InstallStore,
    helper: Option<PathBuf>,
    no_mumble_plugins: bool,
    timings: Timings,
    api: Arc<dyn MumbleApiSource>,
    audio: Arc<AudioHub>,
    state: Mutex<State>,
    /// One request that installs, removes, starts or stops at a time, so e.g. a plugin cannot
    /// be started while its file is being replaced. Never taken by the helpers' threads.
    ops: tokio::sync::Mutex<()>,
    changed: watch::Sender<u64>,
}

/// Owns the installed Mumble plugins and their helper processes. Cheap to clone.
///
/// No method may be called from the threads that call [`MumbleApiSource::answer`].
#[derive(Clone)]
pub struct MumblePluginManager {
    inner: Arc<Inner>,
}

impl MumblePluginManager {
    /// Reads the global switch from the settings in `store`. Starts nothing; see
    /// [`start`](Self::start).
    pub fn new(
        store: Arc<Mutex<Store>>,
        rt: Runtime,
        config: MumblePluginsConfig,
        api: Arc<dyn MumbleApiSource>,
    ) -> MumblePluginResult<Self> {
        let allowed = lock(&store).settings()?.mumble_plugins_allowed;
        let (changed, _) = watch::channel(0);
        Ok(Self {
            inner: Arc::new(Inner {
                store,
                rt,
                files: InstallStore::new(config.root),
                helper: config.helper,
                no_mumble_plugins: config.no_mumble_plugins,
                timings: config.timings,
                api,
                audio: config.audio,
                state: Mutex::new(State {
                    allowed,
                    next_number: 1,
                    ..State::default()
                }),
                ops: tokio::sync::Mutex::new(()),
                changed,
            }),
        })
    }

    /// Starts the plugins the user has switched on (FR-19.29), unless Mumble plugins are off.
    pub async fn start(&self) {
        let _op = self.inner.ops.lock().await;
        self.launch_enabled().await;
    }

    /// Follows the setting `mumblePluginsAllowed`: off stops every running plugin and keeps
    /// files, approvals and switches (FR-19.5); on starts the plugins that are switched on.
    pub async fn set_allowed(&self, allowed: bool) {
        let _op = self.inner.ops.lock().await;
        let was = std::mem::replace(&mut lock(&self.inner.state).allowed, allowed);
        if was == allowed {
            return;
        }
        tracing::info!(allowed, "Mumble plugins switched");
        if allowed {
            self.launch_enabled().await;
        } else {
            self.end_all().await;
        }
        self.inner.notify();
    }

    /// Stops every helper; for the end of the app. Nothing starts afterwards.
    pub async fn shutdown(&self) {
        let _op = self.inner.ops.lock().await;
        lock(&self.inner.state).allowed = false;
        self.end_all().await;
    }

    /// Whether the global switch is on.
    pub fn allowed(&self) -> bool {
        lock(&self.inner.state).allowed
    }

    /// Helpers that ended unexpectedly since Mumcord started. Kept in memory only.
    pub fn helper_crashes(&self) -> u64 {
        lock(&self.inner.state).helper_crashes
    }

    /// A value that changes whenever [`list`](Self::list) may give another answer.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.inner.changed.subscribe()
    }

    /// The installed plugins, ordered by id.
    pub async fn list(&self) -> MumblePluginResult<Vec<MumblePluginView>> {
        let records = self.inner.store().mumble_plugins()?;
        let unknown: Vec<(String, String, String)> = {
            let state = lock(&self.inner.state);
            records
                .iter()
                .filter(|record| {
                    state
                        .abilities
                        .get(&record.id)
                        .is_none_or(|(sha256, _)| *sha256 != record.sha256)
                })
                .map(|r| (r.id.clone(), r.file_name.clone(), r.sha256.clone()))
                .collect()
        };
        if !unknown.is_empty() {
            let files = self.inner.files.clone();
            let found = self
                .blocking(move || {
                    unknown
                        .into_iter()
                        .filter_map(|(id, file_name, sha256)| {
                            // A file that is gone, unreadable or not the approved one has no
                            // abilities to show; the plugin's state says what is wrong with
                            // it at its next start.
                            let path = files
                                .library_path(&PluginId::parse(&id).ok()?, &file_name)
                                .ok()?;
                            let candidate = InstallStore::inspect(&path).ok()?;
                            let info = candidate.info();
                            (info.sha256 == sha256).then_some((id, (sha256, info.abilities)))
                        })
                        .collect::<Vec<_>>()
                })
                .await?;
            lock(&self.inner.state).abilities.extend(found);
        }
        let state = lock(&self.inner.state);
        Ok(records
            .into_iter()
            .map(|record| {
                let abilities = state
                    .abilities
                    .get(&record.id)
                    .filter(|(sha256, _)| *sha256 == record.sha256)
                    .map(|(_, abilities)| *abilities);
                let slot = state.slots.get(&record.id);
                let request = sandbox_request(&record);
                MumblePluginView {
                    sandbox: record.sandbox,
                    sandbox_limits: slot
                        .filter(|slot| slot.phase == Phase::Running)
                        .and_then(|slot| slot.sandbox)
                        .unwrap_or_else(|| sandbox::planned(request)),
                    permissions: record.permissions(),
                    audio_confirmed: record.audio_confirmed,
                    audio_too_slow: record.last_problem == Some(MumblePluginProblem::AudioTooSlow),
                    delivering_positions: slot.is_some_and(|slot| {
                        slot.phase == Phase::Running && slot.delivering_positions
                    }),
                    update_url: slot
                        .filter(|slot| slot.phase == Phase::Running)
                        .and_then(|slot| slot.update_url.clone()),
                    state: view_state(slot, record.last_problem),
                    abilities,
                    reported_name: record.reported_name,
                    bundle_name: record.bundle_name,
                    reported_version: record.reported_version,
                    bundle_version: record.bundle_version,
                    author: record.author,
                    description: record.description,
                    api_version: record.api_version,
                    file_name: record.file_name,
                    size: u64::try_from(record.size).unwrap_or_default(),
                    sha256: record.sha256,
                    enabled: record.enabled,
                    id: record.id,
                }
            })
            .collect())
    }

    /// Reads the file the user picked, a `.mumble_plugin` bundle or a single library, for the
    /// consent dialog. Nothing of the file runs and nothing is installed (FR-19.10).
    pub async fn inspect(&self, path: &Path) -> MumblePluginResult<MumblePluginCandidate> {
        self.gate()?;
        let path = path.to_path_buf();
        let candidate = self
            .blocking(move || InstallStore::inspect(&path))
            .await??;
        let (bundle_name, bundle_version) = candidate
            .bundle()
            .map(|bundle| (bundle.name.clone(), bundle.version.clone()))
            .unzip();
        self.offer(candidate, bundle_name, bundle_version)
    }

    /// Reads the installed file of a plugin again, for one whose file is no longer the
    /// approved one (FR-19.52). The result goes through the same consent dialog as an install,
    /// and [`install`](Self::install) stores the new fingerprint.
    pub async fn approve_changed(&self, id: &str) -> MumblePluginResult<MumblePluginCandidate> {
        self.gate()?;
        let record = self.record(id)?;
        let path = self
            .inner
            .files
            .library_path(&PluginId::parse(id)?, &record.file_name)?;
        let candidate = self
            .blocking(move || InstallStore::inspect(&path))
            .await??;
        // The file says nothing about the bundle it once came from.
        self.offer(candidate, record.bundle_name, record.bundle_version)
    }

    /// Installs the candidate the user approved in the consent dialog and stores the approval
    /// of its fingerprint. The plugin is off afterwards (FR-19.15); a running plugin with the
    /// same id is stopped first. Returns the plugin's id.
    ///
    /// `keep_settings` is the user's answer to an update (FR-19.56): keep the plugin's switch
    /// and permission switches. Switches for abilities the replaced file did not have stay off,
    /// and without the answer everything is off. Ignored for a fresh install.
    pub async fn install(&self, token: &str, keep_settings: bool) -> MumblePluginResult<String> {
        let _op = self.inner.ops.lock().await;
        self.gate()?;
        let pending = self
            .take_pending(token)
            .ok_or(MumblePluginError::UnknownToken)?;
        let id = pending.candidate.id().as_str().to_owned();
        let previous = self.inner.store().mumble_plugin(&id)?;
        let old_abilities = lock(&self.inner.state)
            .abilities
            .get(&id)
            .filter(|(sha256, _)| previous.as_ref().is_some_and(|p| p.sha256 == *sha256))
            .map(|(_, abilities)| *abilities);
        self.end(std::slice::from_ref(&id)).await;
        let files = self.inner.files.clone();
        let (installed, abilities) = self
            .blocking(move || {
                files
                    .install(&pending.candidate)
                    .map(|installed| (installed, pending.candidate.info().abilities))
            })
            .await??;
        self.inner
            .store()
            .upsert_mumble_plugin_approval(&MumblePluginApproval {
                id: id.clone(),
                file_name: installed.file_name,
                size: i64::try_from(installed.size).unwrap_or(i64::MAX),
                sha256: installed.sha256.clone(),
                approved_at: crate::chat::now_millis(),
                bundle_name: pending.bundle_name,
                bundle_version: pending.bundle_version,
            })?;
        if let Some(previous) = previous {
            let kept = phase_b::kept_switches(&previous, old_abilities, &abilities, keep_settings);
            let store = self.inner.store();
            store.set_mumble_plugin_permissions(&id, &kept.permissions)?;
            store.set_mumble_plugin_enabled(&id, kept.enabled)?;
        }
        tracing::info!(
            plugin = %id,
            fingerprint = fingerprint_prefix(&installed.sha256),
            "Mumble plugin approved and installed"
        );
        lock(&self.inner.state)
            .abilities
            .insert(id.clone(), (installed.sha256, abilities));
        self.inner.notify();
        Ok(id)
    }

    /// Forgets a candidate the user declined.
    pub fn cancel(&self, token: &str) {
        self.take_pending(token);
    }

    /// Stops the plugin and deletes its folder, approval and switches (FR-19.16).
    pub async fn remove(&self, id: &str) -> MumblePluginResult<()> {
        let _op = self.inner.ops.lock().await;
        let plugin_id = PluginId::parse(id)?;
        self.end(&[id.to_owned()]).await;
        let files = self.inner.files.clone();
        self.blocking(move || files.remove(&plugin_id)).await??;
        self.inner.store().delete_mumble_plugin(id)?;
        lock(&self.inner.state).abilities.remove(id);
        tracing::info!(plugin = %id, "Mumble plugin removed");
        self.inner.notify();
        Ok(())
    }

    /// The user's switch of one plugin. On starts it, after the fingerprint check (FR-19.52),
    /// and forgets why it was stopped before; how the start goes shows in its state. Off stops
    /// it. No other plugin is touched (FR-19.29).
    pub async fn set_enabled(&self, id: &str, enabled: bool) -> MumblePluginResult<()> {
        let _op = self.inner.ops.lock().await;
        if enabled {
            self.gate()?;
            let record = self.record(id)?;
            {
                let store = self.inner.store();
                store.set_mumble_plugin_enabled(id, true)?;
                store.set_mumble_plugin_last_problem(id, None)?;
            }
            self.launch(record).await;
        } else {
            let installed = self.inner.store().set_mumble_plugin_enabled(id, false)?;
            if !installed {
                return Err(MumblePluginError::UnknownPlugin);
            }
            self.end(&[id.to_owned()]).await;
        }
        self.inner.notify();
        Ok(())
    }

    /// Tells every running plugin what happened on a server (FR-19.31) and returns how many
    /// were told. Never waits: a plugin that cannot keep up is ended as not responding.
    pub fn broadcast_event(&self, event: PluginEvent) -> usize {
        self.inner.broadcast(event)
    }

    /// From now on the running plugins are told what happens on the servers in `sessions`.
    pub(crate) fn follow(&self, sessions: &Sessions) {
        sessions.attach(&self.inner);
    }

    fn gate(&self) -> MumblePluginResult<()> {
        if self.inner.no_mumble_plugins {
            Err(MumblePluginError::DisabledForRun)
        } else if !lock(&self.inner.state).allowed {
            Err(MumblePluginError::NotAllowed)
        } else {
            Ok(())
        }
    }

    fn record(&self, id: &str) -> MumblePluginResult<MumblePluginRecord> {
        self.inner
            .store()
            .mumble_plugin(id)?
            .ok_or(MumblePluginError::UnknownPlugin)
    }

    /// Reading, hashing and copying plugin files and starting helpers happen off the async
    /// threads.
    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> MumblePluginResult<T> {
        self.inner
            .rt
            .spawn_blocking(work)
            .await
            .map_err(|error| MumblePluginError::Internal(error.to_string()))
    }

    /// Keeps an inspected file for the user's decision and describes it.
    fn offer(
        &self,
        candidate: Candidate,
        bundle_name: Option<String>,
        bundle_version: Option<String>,
    ) -> MumblePluginResult<MumblePluginCandidate> {
        let id = candidate.id().as_str().to_owned();
        let installed =
            self.inner
                .store()
                .mumble_plugin(&id)?
                .map(|record| InstalledMumblePlugin {
                    version: record.reported_version.or(record.bundle_version),
                    sha256: record.sha256,
                });
        let mut bytes = [0u8; 16];
        SystemRandom::new().fill(&mut bytes).map_err(|_| {
            MumblePluginError::Internal("the system gave no random numbers".to_owned())
        })?;
        let token: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let info = candidate.info();
        let view = MumblePluginCandidate {
            token: token.clone(),
            id,
            display_name: bundle_name
                .clone()
                .unwrap_or_else(|| candidate.file_name().to_owned()),
            file_name: candidate.file_name().to_owned(),
            bundle_version: bundle_version.clone(),
            size: info.size,
            sha256: info.sha256.clone(),
            abilities: info.abilities,
            installed,
        };
        let mut state = lock(&self.inner.state);
        while state.pending.len() >= MAX_PENDING {
            state.pending.pop_front();
        }
        state.pending.push_back(Pending {
            token,
            candidate,
            bundle_name,
            bundle_version,
        });
        Ok(view)
    }

    fn take_pending(&self, token: &str) -> Option<Pending> {
        let mut state = lock(&self.inner.state);
        let at = state.pending.iter().position(|p| p.token == token)?;
        state.pending.remove(at)
    }

    async fn launch_enabled(&self) {
        if self.gate().is_err() {
            return;
        }
        let records = self.inner.store().mumble_plugins();
        match records {
            Ok(records) => {
                for record in records.into_iter().filter(|record| record.enabled) {
                    self.launch(record).await;
                }
            }
            Err(error) => {
                tracing::error!(%error, "reading the installed Mumble plugins failed");
            }
        }
    }

    /// Checks the plugin's file and starts its helper. Returns once the helper process runs
    /// or the start was refused; the plugin's own start is reported by the helper later.
    async fn launch(&self, record: MumblePluginRecord) {
        let Ok(id) = PluginId::parse(&record.id) else {
            tracing::error!("a stored Mumble plugin has an id that cannot be used");
            return;
        };
        let (generation, number) = {
            let mut state = lock(&self.inner.state);
            if !state.allowed || state.slots.contains_key(&record.id) {
                return;
            }
            state.generation += 1;
            let generation = state.generation;
            let number = state.next_number;
            state.next_number = state.next_number.wrapping_add(1).max(1);
            state.slots.insert(
                record.id.clone(),
                Slot {
                    generation,
                    phase: Phase::Starting,
                    process: None,
                    greeted: false,
                    permissions: Arc::new(Permissions::new(&record.permissions())),
                    update_url: None,
                    delivering_positions: false,
                    audio: None,
                    sandbox: None,
                },
            );
            (generation, number)
        };
        self.inner.notify();
        let inner = self.inner.clone();
        let plugin = record.id.clone();
        let started = self
            .blocking(move || inner.launch_blocking(&id, &record, generation, number))
            .await;
        if let Err(error) = started {
            tracing::error!(%plugin, %error, "starting a Mumble plugin failed");
            self.inner
                .refuse_start(&plugin, generation, MumblePluginProblem::CannotLoad);
        }
    }

    async fn end_all(&self) {
        let ids: Vec<String> = lock(&self.inner.state).slots.keys().cloned().collect();
        self.end(&ids).await;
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
        let limit = self.inner.timings.stop_grace + STOP_MARGIN;
        if self.wait_gone(ids, limit).await {
            return;
        }
        // The supervisor ends a helper that does not stop by itself; this is the net below
        // it, so "stopped" never depends on a plugin's cooperation (FR-19.5).
        let left: Vec<Slot> = {
            let mut state = lock(&self.inner.state);
            ids.iter().filter_map(|id| state.slots.remove(id)).collect()
        };
        tracing::warn!(
            count = left.len(),
            "Mumble plugin helpers did not stop in time and were ended"
        );
        self.inner.notify();
        // Dropping a helper's handle ends the process at once.
        if let Err(error) = self.blocking(move || drop(left)).await {
            tracing::error!(%error, "ending Mumble plugin helpers failed");
        }
    }

    async fn wait_gone(&self, ids: &[String], limit: Duration) -> bool {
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
        tokio::time::timeout(limit, gone).await.is_ok()
    }
}

impl Inner {
    fn store(&self) -> std::sync::MutexGuard<'_, Store> {
        lock(&self.store)
    }

    fn notify(&self) {
        self.changed.send_modify(|revision| *revision += 1);
    }

    fn broadcast(&self, event: PluginEvent) -> usize {
        // The helpers are told without the state locked: one that is ended over this event
        // reports its end on this very thread.
        let running: Vec<Arc<PluginProcess>> = lock(&self.state)
            .slots
            .values()
            .filter(|slot| slot.phase == Phase::Running && slot.greeted)
            .filter_map(|slot| slot.process.clone())
            .collect();
        running
            .iter()
            .filter(|process| process.send_event(event))
            .count()
    }

    /// Tells a plugin that just started which servers are connected. Upstream tells a plugin
    /// loaded while connected nothing, so the people and channels are not announced here
    /// either (see `sessions`). Runs once per start, as soon as the plugin is running
    /// and its helper is at hand, whichever comes last.
    fn greet(&self, id: &str, generation: u64) {
        self.api.with_connections(&mut |connections| {
            let process = {
                let mut state = lock(&self.state);
                let Some(slot) = state.slots.get_mut(id).filter(|slot| {
                    slot.generation == generation && slot.phase == Phase::Running && !slot.greeted
                }) else {
                    return;
                };
                let Some(process) = slot.process.clone() else {
                    return;
                };
                slot.greeted = true;
                process
            };
            for &connection in connections {
                process.send_event(PluginEvent::ServerConnected { connection });
                process.send_event(PluginEvent::ServerSynchronized { connection });
            }
        });
    }

    /// Asks a plugin to stop. `false` if it neither runs nor starts.
    fn request_stop(&self, id: &str) -> bool {
        let process = {
            let mut state = lock(&self.state);
            let Some(slot) = state.slots.get_mut(id) else {
                return false;
            };
            slot.phase = Phase::Stopping;
            slot.process.clone()
        };
        if let Some(process) = process {
            process.stop();
        }
        self.notify();
        true
    }

    /// Whether the start `generation` of `id` is still wanted.
    fn still_starting(&self, id: &str, generation: u64) -> bool {
        lock(&self.state)
            .slots
            .get(id)
            .is_some_and(|slot| slot.generation == generation && slot.phase == Phase::Starting)
    }

    fn remove_slot(&self, id: &str, generation: u64) -> Option<Slot> {
        let mut state = lock(&self.state);
        if state.slots.get(id)?.generation != generation {
            return None;
        }
        state.slots.remove(id)
    }

    /// A start that ends before any helper ran: the plugin is switched off with the reason.
    fn refuse_start(&self, id: &str, generation: u64, problem: MumblePluginProblem) {
        self.remove_slot(id, generation);
        self.store_problem(id, problem);
        tracing::warn!(plugin = %id, ?problem, "Mumble plugin not started");
        self.notify();
    }

    fn store_problem(&self, id: &str, problem: MumblePluginProblem) {
        let stored = self.store().mark_mumble_plugin_stopped(id, problem);
        if let Err(error) = stored {
            tracing::error!(plugin = %id, %error, "storing why a Mumble plugin stopped failed");
        }
    }

    /// The blocking part of a start: fingerprint check (FR-19.52), then the helper process.
    fn launch_blocking(
        self: &Arc<Self>,
        id: &PluginId,
        record: &MumblePluginRecord,
        generation: u64,
        number: u32,
    ) {
        let plugin = id.as_str();
        let checked = self.files.verify(id, &record.file_name, &record.sha256);
        let problem = match checked {
            Ok(Verification::Ok) => None,
            Ok(Verification::Changed) => Some(MumblePluginProblem::Changed),
            Ok(Verification::Missing) => Some(MumblePluginProblem::CannotLoad),
            Err(error) => {
                tracing::warn!(
                    %plugin,
                    error = file_error(&error),
                    "checking a Mumble plugin's file failed"
                );
                Some(MumblePluginProblem::CannotLoad)
            }
        };
        if let Some(problem) = problem {
            return self.refuse_start(plugin, generation, problem);
        }
        let (Some(helper), Ok(library)) = (
            self.helper.clone(),
            self.files.library_path(id, &record.file_name),
        ) else {
            tracing::error!(%plugin, "the helper program for Mumble plugins is missing");
            return self.refuse_start(plugin, generation, MumblePluginProblem::CannotLoad);
        };
        // The plugin or all plugins may have been switched off while the file was hashed.
        if !self.still_starting(plugin, generation) {
            self.remove_slot(plugin, generation);
            return self.notify();
        }
        let mut config = HelperConfig::new(helper, library, number);
        config.timings = self.timings;
        config.sandbox = record.sandbox.then(|| sandbox_request(record));
        // A switch that is off is told to the plugin right after its start (FR-19.28).
        let switches = record.permissions();
        config.deactivate_features = [
            (switches.positional, abi::FEATURE_POSITIONAL),
            (switches.audio, abi::FEATURE_AUDIO),
        ]
        .iter()
        .filter(|(on, _)| !on)
        .fold(abi::FEATURE_NONE, |features, (_, feature)| {
            features | feature
        });
        let Some(permissions) = lock(&self.state)
            .slots
            .get(plugin)
            .filter(|slot| slot.generation == generation)
            .map(|slot| slot.permissions.clone())
        else {
            return self.notify();
        };
        let handler = Arc::new(Handler {
            inner: Arc::downgrade(self),
            id: plugin.to_owned(),
            generation,
            fingerprint: fingerprint_prefix(&record.sha256).to_owned(),
            permissions,
            actions: RateLimit::new(gate::ACTIONS_PER_SECOND, gate::ACTIONS_PER_SECOND),
            messages: RateLimit::new(gate::MESSAGES_PER_SECOND, gate::MESSAGE_BURST),
        });
        let process = match PluginProcess::start(config, handler) {
            Ok(process) => Arc::new(process),
            Err(error) => {
                tracing::error!(
                    %plugin,
                    error = ?error.kind(),
                    "starting the helper of a Mumble plugin failed"
                );
                return self.refuse_start(plugin, generation, MumblePluginProblem::CannotLoad);
            }
        };
        let stop = {
            let mut state = lock(&self.state);
            match state.slots.get_mut(plugin) {
                Some(slot) if slot.generation == generation => {
                    slot.process = Some(process.clone());
                    slot.phase == Phase::Stopping
                }
                // The helper is gone already and has reported why.
                _ => false,
            }
        };
        if stop {
            process.stop();
        } else {
            self.greet(plugin, generation);
        }
    }

    fn on_started(&self, plugin: &Handler, info: &PluginInfo) {
        let version = info.version.map(|version| version.to_string());
        let api_version = info.api_version.to_string();
        let stored = self.store().set_mumble_plugin_reported(
            &plugin.id,
            Some(&info.name),
            version.as_deref(),
            info.author.as_deref(),
            info.description.as_deref(),
            Some(&api_version),
        );
        if let Err(error) = stored {
            tracing::error!(
                plugin = %plugin.id,
                %error,
                "storing what a Mumble plugin reports about itself failed"
            );
        }
        {
            let mut state = lock(&self.state);
            if let Some(slot) = state.slots.get_mut(&plugin.id)
                && slot.generation == plugin.generation
                && slot.phase == Phase::Starting
            {
                slot.phase = Phase::Running;
                slot.sandbox = info.sandbox;
            }
        }
        // Before anyone learns that it runs: from then on events are expected to reach it.
        self.greet(&plugin.id, plugin.generation);
        tracing::info!(
            plugin = %plugin.id,
            version = version.as_deref(),
            fingerprint = %plugin.fingerprint,
            api_version,
            "Mumble plugin running"
        );
        self.notify();
    }

    fn on_exited(&self, plugin: &Handler, outcome: &Outcome) {
        let problem = match outcome {
            Outcome::Stopped => None,
            // A helper that breaks the protocol is as broken as one that is gone.
            Outcome::Crashed | Outcome::ProtocolError { .. } => Some(MumblePluginProblem::Crash),
            Outcome::NotResponding => Some(MumblePluginProblem::NotResponding),
            Outcome::Incompatible { .. } => Some(MumblePluginProblem::Incompatible),
            // The settings page says that the sandbox may be the cause (#981).
            Outcome::CannotLoad { .. }
            | Outcome::InitFailed { .. }
            | Outcome::SandboxFailed { .. } => Some(MumblePluginProblem::CannotLoad),
        };
        let (process, helper_crashes) = {
            let mut state = lock(&self.state);
            if problem == Some(MumblePluginProblem::Crash) {
                state.helper_crashes += 1;
            }
            let current = state
                .slots
                .get(&plugin.id)
                .is_some_and(|slot| slot.generation == plugin.generation);
            let slot = current.then(|| state.slots.remove(&plugin.id)).flatten();
            if let Some(bridge) = slot.as_ref().and_then(|slot| slot.audio.as_ref()) {
                // The helper is gone: nothing to tell, only the audio threads let go.
                self.stop_bridge(bridge, None, false);
            }
            (slot.and_then(|slot| slot.process), state.helper_crashes)
        };
        if let Some(problem) = problem {
            // Off in the store before anyone is told: Mumcord never starts it again by
            // itself (FR-19.54).
            self.store_problem(&plugin.id, problem);
        }
        let code = match outcome {
            Outcome::InitFailed { code } => Some(*code),
            _ => None,
        };
        tracing::info!(
            plugin = %plugin.id,
            fingerprint = %plugin.fingerprint,
            ?problem,
            code,
            helper_crashes,
            dropped_log_lines = process.as_ref().map(|process| process.dropped_log_lines()),
            "Mumble plugin stopped"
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

/// Lets go of helper handles on a thread of their own. The last handle of a running helper
/// ends it and reports that to its [`PluginHandler`]; a supervisor thread that did this to its
/// own helper from inside a report would wait for itself.
fn release<T: Send + 'static>(helpers: T) {
    let spawned = std::thread::Builder::new()
        .name("mumble-plugin-release".to_owned())
        .spawn(move || drop(helpers));
    if let Err(error) = spawned {
        tracing::error!(error = ?error.kind(), "no thread to release Mumble plugin helpers");
    }
}

/// The engine's side of one helper process.
struct Handler {
    /// Weak: the manager owns the helpers, not the other way round.
    inner: Weak<Inner>,
    id: String,
    generation: u64,
    fingerprint: String,
    permissions: Arc<Permissions>,
    /// "Act for me" requests (FR-19.41).
    actions: RateLimit,
    /// Plugin messages sent (FR-19.46).
    messages: RateLimit,
}

impl PluginHandler for Handler {
    fn started(&self, info: &PluginInfo) {
        if let Some(inner) = self.inner.upgrade() {
            inner.on_started(self, info);
            inner.watch_updates(&self.id, self.generation);
            inner.watch_audio(&self.id, self.generation);
        }
    }

    fn api_request(&self, request: ApiRequest) -> ApiResponse {
        match self.inner.upgrade() {
            Some(inner) => phase_b::answer(&inner, self, request),
            None => ApiResponse::Error(ApiError::Generic),
        }
    }

    fn log(&self, line: &str) {
        // The text is the plugin's own (FR-19.71); the supervisor has cut and rate-limited it.
        tracing::info!(plugin = %self.id, text = line, "Mumble plugin wrote to the log");
    }

    fn exited(&self, outcome: &Outcome) {
        if let Some(inner) = self.inner.upgrade() {
            inner.on_exited(self, outcome);
        }
    }
}

fn view_state(slot: Option<&Slot>, problem: Option<MumblePluginProblem>) -> MumblePluginState {
    use MumblePluginProblem as P;
    use MumblePluginState as S;
    match slot.map(|slot| slot.phase) {
        Some(Phase::Starting) => S::Starting,
        Some(Phase::Running) => S::Running,
        Some(Phase::Stopping) => S::Off,
        None => match problem {
            Some(P::Crash) => S::StoppedAfterCrash,
            Some(P::NotResponding) => S::NotResponding,
            Some(P::Changed) => S::Changed,
            Some(P::CannotLoad) => S::CannotLoad,
            Some(P::Incompatible) => S::Incompatible,
            // The plugin kept running when its audio was switched off; see `audio_too_slow`.
            Some(P::AudioTooSlow) | None => S::Off,
        },
    }
}

/// The sandbox a plugin gets: reading game memory only with "Positional data" on.
fn sandbox_request(record: &MumblePluginRecord) -> SandboxRequest {
    SandboxRequest {
        game_memory: record.allow_positional,
    }
}

fn fingerprint_prefix(sha256: &str) -> &str {
    sha256.get(..FINGERPRINT_LOG_CHARS).unwrap_or(sha256)
}

/// A file error for the log: an I/O error's text can name folders of the user, its kind
/// cannot.
fn file_error(error: &mumcord_mumble_plugins::Error) -> String {
    match error {
        mumcord_mumble_plugins::Error::Io(error) => format!("{:?}", error.kind()),
        other => other.to_string(),
    }
}
