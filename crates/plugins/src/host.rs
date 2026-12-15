//! Plugin lifecycle (#268, FR-6.2–6.6): load from an installed package directory, enable,
//! disable, unload. Every running plugin has its own OS thread `mumcord-plugin-<id>` that owns
//! its store and works through its event queue. A plugin that traps, runs out of time or memory
//! is stopped on that thread and restarted after a back-off ([`Health`]); the rest of Mumcord
//! keeps running. The service hears about starts and failures through [`HostEvent`]s.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use semver::Version;
use tokio::sync::mpsc::UnboundedSender;

use crate::chat::ChatRef;
use crate::diag::Diagnostics;
use crate::health::{Health, Recovery, backoff_steps};
use crate::manifest::{Manifest, ManifestError};
use crate::package::MANIFEST_FILE;
use crate::runtime::wit::events::Event;
use crate::runtime::{
    CallError, CompileError, Compiled, EventQueue, HostContext, Instance, Level, LogBuffer, Next,
    Runtime, StartParams,
};
use crate::version::{Incompatibility, api_of, check_compatibility};

/// Largest component file that is read from disk; matches the unpacked package limit.
const MAX_ENTRY_BYTES: u64 = crate::package::MAX_UNPACKED_BYTES;

/// What the host tells the plugin service. Host API tasks add variants for what plugins ask
/// for (UI trees, notifications, messages …).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostEvent {
    /// The plugin started (also after a scheduled restart): send it the current settings,
    /// language and theme.
    Started { id: String },
    /// The plugin failed and was stopped. `Recovery::StayOff` means it was turned off after
    /// repeated crashes ("Turned off after repeated crashes" + notification-centre entry).
    Failed {
        id: String,
        error: CallError,
        recovery: Recovery,
    },
    /// The plugin's `notify.send` passed the limits: add an entry to the notification centre,
    /// category Plugins, with the plugin's name and icon. Title and body are untrusted text.
    Notify {
        id: String,
        title: String,
        body: String,
    },
    /// The plugin's `activity.push` passed the limits: one event in the activity log of `server`
    /// (FR-11.9). `text` and the action label are untrusted plugin text, cleaned by
    /// [`crate::api::activity`]. T2 of the epic forwards it to the UI; clicking the action goes
    /// back to the plugin through the existing `ui-action` path, so nothing here acts on it.
    Activity {
        server: Option<mumcord_store::ServerId>,
        plugin: String,
        text: String,
        /// The plugin's action as `(label, id)`.
        action: Option<(String, String)>,
    },
}

/// The runtime part of the plugin lifecycle (spec §7.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    /// Loaded and checked, not running.
    Disabled,
    Running,
    /// Stopped after a failure; starts again by itself at `retry_at`.
    BackingOff {
        error: CallError,
        retry_at: Instant,
    },
    /// Turned off after repeated crashes; stays off until the user turns it on again.
    AutoOff {
        error: CallError,
    },
    /// "Turn off all plugins" is on.
    AllOff,
}

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("could not read the plugin: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    #[error("{0}")]
    Incompatible(#[from] Incompatibility),
    #[error(transparent)]
    Compile(#[from] CompileError),
    #[error("a plugin with the id {0:?} is already loaded")]
    AlreadyLoaded(String),
    #[error("the plugin file is larger than allowed")]
    EntryTooLarge,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum HostError {
    #[error("no plugin with the id {0:?} is loaded")]
    NotLoaded(String),
    #[error("the plugin {id:?} {error}")]
    Call { id: String, error: CallError },
    #[error("all plugins are turned off")]
    AllOff,
    #[error("the plugin thread failed: {0}")]
    Thread(String),
}

struct Slot {
    dir: PathBuf,
    manifest: Manifest,
    compiled: Compiled,
    previous_version: Option<Version>,
    state: Arc<Mutex<RunState>>,
    log: Arc<Mutex<LogBuffer>>,
    diag: Arc<Diagnostics>,
    worker: Option<Worker>,
}

/// The thread of a running (or backing-off) plugin. It ends on stop or auto-off.
struct Worker {
    queue: Arc<EventQueue>,
    thread: JoinHandle<Result<(), CallError>>,
}

/// All loaded plugins. Loading compiles on the caller's thread and `enable` waits for the
/// plugin's `start` (up to 500 ms), so the app calls these off the UI and audio threads.
pub struct PluginHost {
    runtime: Runtime,
    app_version: Version,
    ctx: Arc<HostContext>,
    outbox: UnboundedSender<HostEvent>,
    backoff: [Duration; 3],
    all_off: bool,
    plugins: BTreeMap<String, Slot>,
}

impl PluginHost {
    /// `cache_dir` is the app's cache folder for compiled plugins (`None`: no cache); `outbox`
    /// receives [`HostEvent`]s from every plugin thread.
    pub fn new(
        app_version: Version,
        cache_dir: Option<PathBuf>,
        ctx: Arc<HostContext>,
        outbox: UnboundedSender<HostEvent>,
    ) -> Result<Self, CompileError> {
        Ok(Self {
            runtime: Runtime::new(app_version.clone(), cache_dir)?,
            app_version,
            ctx,
            outbox,
            backoff: backoff_steps(),
            all_off: false,
            plugins: BTreeMap::new(),
        })
    }

    /// Replaces the restart back-off (5 s, 30 s, 5 min); for tests. Applies from the next
    /// `enable`.
    pub fn app_version(&self) -> &Version {
        &self.app_version
    }

    pub fn set_backoff(&mut self, steps: [Duration; 3]) {
        self.backoff = steps;
    }

    /// Loads an installed plugin directory: reads and checks the manifest, the version rules and
    /// the component's imports. Nothing of the plugin runs yet. `previous_version` is the version
    /// that was installed before an update; the plugin sees it at start.
    pub fn load(
        &mut self,
        dir: &Path,
        previous_version: Option<Version>,
    ) -> Result<&Manifest, LoadError> {
        let manifest_path = dir.join(MANIFEST_FILE);
        if std::fs::metadata(&manifest_path)?.len() > crate::manifest::MAX_MANIFEST_BYTES as u64 {
            return Err(ManifestError::TooLarge.into());
        }
        let manifest = Manifest::parse(&std::fs::read(&manifest_path)?)?;
        if self.plugins.contains_key(&manifest.id) {
            return Err(LoadError::AlreadyLoaded(manifest.id));
        }
        check_compatibility(&manifest, &self.app_version)?;

        let entry = dir.join(crate::package::WASM_FILE);
        if std::fs::metadata(&entry)?.len() > MAX_ENTRY_BYTES {
            return Err(LoadError::EntryTooLarge);
        }
        let compiled = self
            .runtime
            .compile(&std::fs::read(&entry)?, api_of(&manifest))?;

        let id = manifest.id.clone();
        let state = if self.all_off {
            RunState::AllOff
        } else {
            RunState::Disabled
        };
        let slot = Slot {
            dir: dir.to_owned(),
            manifest,
            compiled,
            previous_version,
            state: Arc::new(Mutex::new(state)),
            log: Arc::default(),
            diag: Arc::default(),
            worker: None,
        };
        Ok(&self.plugins.entry(id).or_insert(slot).manifest)
    }

    /// Starts a plugin on its own thread and waits for its `start`. Also the user's "turn on
    /// again" after an auto-off: every enable starts counting failures from zero. If `start`
    /// fails, the error is returned and the plugin backs off and retries on its own.
    pub fn enable(&mut self, id: &str) -> Result<(), HostError> {
        if self.all_off {
            return Err(HostError::AllOff);
        }
        let backoff = self.backoff;
        let ctx = Arc::clone(&self.ctx);
        let outbox = self.outbox.clone();
        let slot = self.plugins.get_mut(id).ok_or_else(|| not_loaded(id))?;
        // An auto-off thread reports the turn-off a moment before it ends; it is not running.
        let auto_off = matches!(*lock(&slot.state), RunState::AutoOff { .. });
        if !auto_off
            && slot
                .worker
                .as_ref()
                .is_some_and(|worker| !worker.thread.is_finished())
        {
            return Ok(());
        }
        if let Some(worker) = slot.worker.take() {
            #[cfg(test)]
            tests::auto_off_gate::open(id);
            // An auto-off thread has ended or is about to; only its panic would be news.
            if worker.thread.join().is_err() {
                tracing::error!(plugin = id, "plugin thread panicked");
            }
        }

        let queue = Arc::new(EventQueue::new(Arc::clone(&slot.diag)));
        let params = StartParams {
            id: Arc::from(id),
            memory_bytes: slot.manifest.memory_mib as usize * 1024 * 1024,
            storage_quota: u64::from(slot.manifest.storage_quota_kib) * 1024,
            previous_version: slot
                .previous_version
                .as_ref()
                .filter(|v| **v != slot.manifest.version)
                .map(Version::to_string),
            ctx,
            outbox,
            log: Arc::clone(&slot.log),
            diag: Arc::clone(&slot.diag),
            queue: Arc::downgrade(&queue),
        };
        let (reply, started) = sync_channel(1);
        let thread = {
            let compiled = slot.compiled.clone();
            let queue = Arc::clone(&queue);
            let state = Arc::clone(&slot.state);
            std::thread::Builder::new()
                .name(format!("mumcord-plugin-{id}"))
                .spawn(move || run(&compiled, &params, &queue, &state, backoff, reply))
                .map_err(|e| HostError::Thread(e.to_string()))?
        };
        slot.worker = Some(Worker { queue, thread });
        match started.recv() {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(HostError::Call {
                id: id.to_owned(),
                error,
            }),
            Err(_) => Err(HostError::Thread("ended before the plugin started".into())),
        }
    }

    /// Stops a plugin (also one that is backing off); it stays loaded. A plugin that fails in
    /// `stop` is still stopped.
    pub fn disable(&mut self, id: &str) -> Result<(), HostError> {
        let off_state = if self.all_off {
            RunState::AllOff
        } else {
            RunState::Disabled
        };
        let slot = self.slot_mut(id)?;
        let result = slot
            .worker
            .take()
            .map_or(Ok(()), |worker| stop_worker(id, worker));
        *lock(&slot.state) = off_state;
        if let Err(error) = &result {
            tracing::warn!(plugin = id, %error, "plugin failed while stopping");
        }
        result
    }

    /// Stops every running plugin; they stay loaded. For the app's quit (#704): nothing drops
    /// the host then, so without this no plugin would get its `stop`.
    pub fn stop_all(&mut self) {
        let ids: Vec<String> = self.plugins.keys().cloned().collect();
        for id in ids {
            // Failures while stopping are already logged; the plugin is off either way.
            let _ = self.disable(&id);
        }
    }

    /// Stops (if running) and forgets a plugin.
    pub fn unload(&mut self, id: &str) -> Result<(), HostError> {
        let stopped = self.disable(id);
        self.plugins.remove(id);
        match stopped {
            Err(HostError::NotLoaded(_)) => stopped,
            // A plugin that crashed while stopping is gone all the same.
            _ => Ok(()),
        }
    }

    /// "Turn off all plugins" (FR-6.6): stops every plugin now and refuses to start any until
    /// it is switched back. Turning it back on starts nothing; the service enables the plugins
    /// the user had on. Keeping the switch across restarts is the service's job.
    pub fn set_all_off(&mut self, all_off: bool) {
        self.all_off = all_off;
        let ids: Vec<String> = self.plugins.keys().cloned().collect();
        for id in ids {
            if all_off {
                // Failures while stopping are already logged; the plugin is off either way.
                let _ = self.disable(&id);
            } else if let Some(slot) = self.plugins.get(&id) {
                let mut state = lock(&slot.state);
                if *state == RunState::AllOff {
                    *state = RunState::Disabled;
                }
            }
        }
    }

    pub fn all_off(&self) -> bool {
        self.all_off
    }

    /// Queues an event for one plugin. Returns false when it is not running or lacks the
    /// event's permission; a plugin that is backing off counts the event as dropped.
    pub fn send(&self, id: &str, event: Event) -> bool {
        if !self.ctx.grants.allows_event(id, &event) {
            return false;
        }
        self.plugins
            .get(id)
            .and_then(|slot| slot.worker.as_ref())
            .is_some_and(|worker| worker.queue.push(event))
    }

    /// Queues an event with its chat reference (the message and server it is about). A replay
    /// goes only to plugins that can tell it from a live event; otherwise like [`Self::send`].
    pub fn send_chat(&self, id: &str, event: Event, chat: ChatRef) -> bool {
        if !self.ctx.grants.allows_event(id, &event) {
            return false;
        }
        self.plugins
            .get(id)
            .filter(|slot| !chat.replay || slot.compiled.knows_replay())
            .and_then(|slot| slot.worker.as_ref())
            .is_some_and(|worker| worker.queue.push_chat(event, chat))
    }

    /// Queues `app-menu-activated` for plugin `id` if it is running and holds `ui.app-menu`
    /// (a 1.1 event, so it skips the 1.0 event path of [`Self::send`]).
    pub fn send_app_menu_activated(&self, id: &str, item: &str) -> bool {
        if !self.ctx.grants.allows(id, crate::api::app_menu::PERMISSION) {
            return false;
        }
        self.plugins
            .get(id)
            .and_then(|slot| slot.worker.as_ref())
            .is_some_and(|worker| {
                worker
                    .queue
                    .push(crate::runtime::PluginEvent::AppMenuActivated(
                        item.to_owned(),
                    ))
            })
    }

    /// Queues a stage event (`stage-activity-started`, `-ended`, `stage-joined`, `stage-left`)
    /// for plugin `id` if it is running and holds `ui.stage` (1.1 events, past the 1.0 path).
    pub fn send_stage(&self, id: &str, event: crate::runtime::PluginEvent) -> bool {
        if !self.ctx.grants.allows(id, crate::api::stage::PERMISSION) {
            return false;
        }
        self.plugins
            .get(id)
            .and_then(|slot| slot.worker.as_ref())
            .is_some_and(|worker| worker.queue.push(event))
    }

    /// Queues a relay event (`relay-message`, `relay-status-changed`) for plugin `id` if it is
    /// running and may get it (1.1 events, past the 1.0 path): see [`relay_event_allowed`].
    pub fn send_relay(&self, id: &str, event: crate::runtime::PluginEvent) -> bool {
        let granted = self.ctx.grants.allows(id, crate::api::relay::PERMISSION);
        if !relay_event_allowed(&event, granted) {
            return false;
        }
        self.plugins
            .get(id)
            .and_then(|slot| slot.worker.as_ref())
            .is_some_and(|worker| worker.queue.push(event))
    }

    /// Queues `surface-closed` for plugin `id` if it is running and holds `ui.webview` (a 1.1
    /// event: a 1.0 plugin never sees it).
    pub fn send_surface_closed(&self, id: &str, place: crate::api::webview::WebviewPlace) -> bool {
        if !self.ctx.grants.allows(id, crate::api::webview::PERMISSION) {
            return false;
        }
        self.plugins
            .get(id)
            .and_then(|slot| slot.worker.as_ref())
            .is_some_and(|worker| {
                worker
                    .queue
                    .push(crate::runtime::PluginEvent::SurfaceClosed(place.into()))
            })
    }

    /// Whether replayed chat events can go to plugin `id` at all.
    pub fn takes_replays(&self, id: &str) -> bool {
        self.plugins
            .get(id)
            .is_some_and(|slot| slot.compiled.knows_replay() && slot.worker.is_some())
    }

    /// Queues an event for every running plugin that holds the event's permission.
    pub fn broadcast(&self, event: &Event) {
        for worker in self
            .plugins
            .iter()
            .filter(|(id, _)| self.ctx.grants.allows_event(id, event))
            .filter_map(|(_, slot)| slot.worker.as_ref())
        {
            worker.queue.push(event.clone());
        }
    }

    pub fn state(&self, id: &str) -> Option<RunState> {
        self.plugins.get(id).map(|slot| lock(&slot.state).clone())
    }

    pub fn manifest(&self, id: &str) -> Option<&Manifest> {
        self.plugins.get(id).map(|slot| &slot.manifest)
    }

    /// The directory the plugin was loaded from (assets, translations).
    pub fn dir(&self, id: &str) -> Option<&Path> {
        self.plugins.get(id).map(|slot| slot.dir.as_path())
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.plugins.keys().map(String::as_str)
    }

    /// The plugin's diagnostics counters; they survive restarts while the plugin stays loaded.
    pub fn diagnostics(&self, id: &str) -> Option<Arc<Diagnostics>> {
        self.plugins.get(id).map(|slot| Arc::clone(&slot.diag))
    }

    /// The plugin's own log lines, oldest first.
    pub fn log_lines(&self, id: &str) -> Vec<(Level, String)> {
        self.plugins.get(id).map_or_else(Vec::new, |slot| {
            lock(&slot.log)
                .lines()
                .map(|(level, line)| (level, line.to_owned()))
                .collect()
        })
    }

    fn slot_mut(&mut self, id: &str) -> Result<&mut Slot, HostError> {
        self.plugins.get_mut(id).ok_or_else(|| not_loaded(id))
    }
}

impl Drop for PluginHost {
    /// Plugin threads must end before the runtime's clock stops, or a plugin stuck in a loop
    /// would never be interrupted.
    fn drop(&mut self) {
        for (id, slot) in &mut self.plugins {
            if let Some(worker) = slot.worker.take() {
                let _ = stop_worker(id, worker);
            }
        }
    }
}

fn stop_worker(id: &str, worker: Worker) -> Result<(), HostError> {
    worker.queue.request_stop();
    match worker.thread.join() {
        Ok(result) => result.map_err(|error| HostError::Call {
            id: id.to_owned(),
            error,
        }),
        Err(_) => Err(HostError::Thread("panicked".into())),
    }
}

/// The plugin thread: start, deliver events until told to stop, and on a failure back off and
/// start again until [`Health`] says to stay off. Returns the result of the plugin's `stop`.
fn run(
    compiled: &Compiled,
    params: &StartParams,
    queue: &EventQueue,
    state: &Mutex<RunState>,
    backoff: [Duration; 3],
    reply: SyncSender<Result<(), CallError>>,
) -> Result<(), CallError> {
    let mut health = Health::new(backoff);
    let mut reply = Some(reply);
    loop {
        let error = match compiled.start(params) {
            Ok(mut instance) => {
                *lock(state) = RunState::Running;
                let _ = params.outbox.send(HostEvent::Started {
                    id: params.id.to_string(),
                });
                if let Some(reply) = reply.take() {
                    let _ = reply.send(Ok(()));
                }
                match serve(&mut instance, queue) {
                    None => return instance.stop(),
                    Some(error) => error,
                }
            }
            Err(error) => error,
        };

        queue.set_accepting(false);
        let recovery = health.record_failure(Instant::now());
        tracing::warn!(
            plugin = &*params.id,
            %error,
            stays_off = recovery == Recovery::StayOff,
            "plugin stopped"
        );
        *lock(state) = match recovery {
            Recovery::RetryAt(retry_at) => RunState::BackingOff {
                error: error.clone(),
                retry_at,
            },
            Recovery::StayOff => RunState::AutoOff {
                error: error.clone(),
            },
        };
        let _ = params.outbox.send(HostEvent::Failed {
            id: params.id.to_string(),
            error: error.clone(),
            recovery,
        });
        if let Some(reply) = reply.take() {
            let _ = reply.send(Err(error));
        }
        let Recovery::RetryAt(retry_at) = recovery else {
            #[cfg(test)]
            tests::auto_off_gate::wait(&params.id);
            return Ok(());
        };
        if queue.wait_for_stop(retry_at) {
            return Ok(());
        }
        params.diag.restarted();
        queue.set_accepting(true);
    }
}

/// Delivers events until a stop (`None`) or a failed call.
fn serve(instance: &mut Instance, queue: &EventQueue) -> Option<CallError> {
    loop {
        match queue.pop() {
            Next::Stop => return None,
            Next::Event(event, chat) => {
                if let Err(error) = instance.on_event(*event, chat) {
                    return Some(error);
                }
            }
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn not_loaded(id: &str) -> HostError {
    HostError::NotLoaded(id.to_owned())
}

/// Relay messages need `peers.relay`; `relay-status-changed` does not, because revoking the
/// permission is itself a change to `switched-off` the plugin must hear (FR-9.63).
fn relay_event_allowed(event: &crate::runtime::PluginEvent, granted: bool) -> bool {
    granted || matches!(event, crate::runtime::PluginEvent::RelayStatusChanged(_))
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;

    use super::{HostContext, HostError, PluginHost, RunState, relay_event_allowed};
    use crate::api::v1_1::wit::relay::RelayStatus;
    use crate::api::v1_1::wit::types::Peer;
    use crate::runtime::PluginEvent;

    /// Holds a plugin thread in the moment after it reported the auto-off and before it ends,
    /// until `enable` is about to wait for it (#1061).
    pub(super) mod auto_off_gate {
        use std::collections::BTreeMap;
        use std::sync::Mutex;
        use std::sync::mpsc::{Receiver, Sender, channel};

        use super::super::lock;

        type Held = (Sender<()>, Receiver<()>);
        static HELD: Mutex<BTreeMap<String, Held>> = Mutex::new(BTreeMap::new());
        static OPENERS: Mutex<BTreeMap<String, Sender<()>>> = Mutex::new(BTreeMap::new());

        /// Holds the next auto-off of `id`; the receiver hears when its thread is held.
        pub fn hold(id: &str) -> Receiver<()> {
            let (reached_tx, reached_rx) = channel();
            let (open_tx, open_rx) = channel();
            lock(&HELD).insert(id.to_owned(), (reached_tx, open_rx));
            lock(&OPENERS).insert(id.to_owned(), open_tx);
            reached_rx
        }

        pub fn wait(id: &str) {
            let held = lock(&HELD).remove(id);
            if let Some((reached, open)) = held {
                let _ = reached.send(());
                // Returns once the opener is dropped.
                let _ = open.recv();
            }
        }

        pub fn open(id: &str) {
            lock(&OPENERS).remove(id);
        }
    }

    fn crashing_plugin(root: &Path) -> std::path::PathBuf {
        let core = include_str!("../tests/fixtures/plugin.wat")
            .replace("{{START}}", "(unreachable)")
            .replace("{{EVENT}}", "")
            .replace("{{STOP}}", "");
        let mut module = wat::parse_str(&core).expect("fixture is valid WAT");
        let mut resolve = wit_parser::Resolve::default();
        let (package, _) = resolve
            .push_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("wit/1.0.0"))
            .expect("WIT parses");
        let world = resolve
            .select_world(&[package], Some("plugin"))
            .expect("world exists");
        wit_component::embed_component_metadata(
            &mut module,
            &resolve,
            world,
            wit_component::StringEncoding::UTF8,
            false,
        )
        .expect("metadata embeds");
        let wasm = wit_component::ComponentEncoder::default()
            .validate(true)
            .module(&module)
            .expect("module is accepted")
            .encode()
            .expect("component encodes");

        let dir = root.join("crashy");
        std::fs::create_dir_all(dir.join("i18n")).expect("mkdir");
        let manifest = r#"{"manifest":1,"id":"crashy","name":"Test","version":"1.0.0","api":"^1.0",
            "authors":["Tests"],"description":"A test plugin","categories":["tools"],"license":"MIT"}"#;
        std::fs::write(dir.join("manifest.json"), manifest).expect("write manifest");
        std::fs::write(dir.join("plugin.wasm"), wasm).expect("write wasm");
        std::fs::write(dir.join("i18n/en.json"), "{}").expect("write i18n");
        dir
    }

    #[test]
    fn turning_a_plugin_on_while_its_auto_off_thread_ends_starts_it_again() {
        let root = tempfile::tempdir().expect("temp dir");
        let (outbox, _events) = tokio::sync::mpsc::unbounded_channel();
        let mut host = PluginHost::new(
            semver::Version::new(0, 7, 0),
            None,
            Arc::new(HostContext::default()),
            outbox,
        )
        .expect("runtime starts");
        host.set_backoff([Duration::from_millis(1); 3]);
        host.load(&crashing_plugin(root.path()), None)
            .expect("loads");

        let held = auto_off_gate::hold("crashy");
        assert!(host.enable("crashy").is_err());
        held.recv_timeout(Duration::from_secs(10))
            .expect("turned off after the third failure");
        assert!(matches!(
            host.state("crashy"),
            Some(RunState::AutoOff { .. })
        ));

        let result = host.enable("crashy");
        // Without the fix `enable` never waited for the held thread; let it end either way.
        auto_off_gate::open("crashy");
        assert!(
            matches!(result, Err(HostError::Call { .. })),
            "the plugin must really start again (and fail again): {result:?}"
        );
        host.disable("crashy").expect("stops");
    }

    #[test]
    fn a_revoked_relay_permission_still_reports_switched_off() {
        let switched_off = PluginEvent::RelayStatusChanged(RelayStatus::SwitchedOff);
        assert!(relay_event_allowed(&switched_off, false));
        assert!(relay_event_allowed(&switched_off, true));
        let peer = Peer {
            session: 3,
            name: "Ada".into(),
            key: None,
        };
        let message = PluginEvent::RelayMessage((peer, vec![1]));
        assert!(!relay_event_allowed(&message, false));
        assert!(relay_event_allowed(&message, true));
    }
}
