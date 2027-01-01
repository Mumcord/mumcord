//! Glue between the engine, the plugin service (`mumcord_plugins`) and the UI (spec 06, §8).
//!
//! The service lives behind one mutex and is only called on blocking threads: loading or
//! starting a plugin can take a while and must never stall the async runtime. Engine and
//! service events are pumped by background tasks; commands are thin wrappers.

pub mod child_webview;
mod feed;
#[cfg(any(windows, test))]
mod frame_proxy;
mod host_calls;
pub mod suggestions;
pub mod ui;
pub mod watchdog;
pub mod webview;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use mumcord_engine::Engine;
use mumcord_plugins::api::secrets::PluginSecrets;
use mumcord_plugins::api::webview::Webviews;
use mumcord_plugins::registry::{Client, Download, Index, UrlPolicy};
use mumcord_plugins::service::{
    InstallStage, PluginService, Schedule, ServiceConfig, ServiceError, ServiceEvent, Status,
    UiInput, run_check,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};
use tauri_specta::Event;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::commands::types::{ApiError, ApiResult, ErrorCode};
use ui::{PluginUi, Trees};

pub mod sound;

/// The command-line flag that starts Mumcord without any plugin (FR-6.6).
const NO_PLUGINS_FLAG: &str = "--no-plugins";
/// How often updates and revocations are checked for (B17b decides what is due).
const REGISTRY_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(15 * 60);
/// How long quitting waits for the plugins to stop. One `stop` call is cut off after its call
/// budget anyway; this bounds all of them together and a busy service.
const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

/// The app's plugin state (managed as `Arc<Plugins>`).
pub struct Plugins {
    service: Arc<Mutex<PluginService>>,
    trees: Mutex<Trees>,
    /// The last official index, for installs from the store.
    index: Mutex<Option<Index>>,
    /// The last indexes of the switched-on third-party repositories, oldest repository first.
    repo_indexes: Mutex<Vec<RepoIndex>>,
    /// Registry caches, one folder per source (`official`, `repo-<id>`).
    registry_cache: PathBuf,
    /// The package verified for the open install prompt, installed on "Install".
    prepared: Mutex<Option<PreparedInstall>>,
    /// Store icons and screenshots as data URLs, by source URL (the UI never fetches).
    images: Mutex<HashMap<String, String>>,
    /// Open web views, shared with the service: the `mumcord-web` protocol reads it without
    /// waiting for the service lock.
    webviews: Arc<Webviews>,
}

/// One third-party repository's signed index, as Browse last loaded it.
pub struct RepoIndex {
    pub repository_id: i64,
    pub name: String,
    pub index: Index,
}

/// A downloaded and verified package waiting for the user's answer in the install prompt.
pub struct PreparedInstall {
    pub id: String,
    pub version: String,
    pub download: Download,
}

/// Images kept for the session; the store shows a few dozen at most.
const MAX_CACHED_IMAGES: usize = 200;

/// `plugins://changed`: the plugin list or a plugin's state changed; reload `plugins_list`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "plugins://changed")]
pub struct PluginsChanged {}

/// `plugins://app-menu-changed`: a plugin changed its Apps menu entries; the UI re-fetches them.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "plugins://app-menu-changed")]
pub struct AppMenuChanged {}

/// `plugins://stage-changed`: the activities in the user's channel changed; re-fetch them with
/// `stage_activities`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "plugins://stage-changed")]
pub struct StageChanged {}

/// `plugins://stage-refused`: a plugin's own `stage.start` or `stage.join` hit a limit; show the
/// text for `reason`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "plugins://stage-refused")]
pub struct StageRefused {
    pub plugin: String,
    pub reason: ui::StageRefusal,
}

/// `plugins://shared-state`: whether `server` passes plugin data (FR-6.38). Sent whenever the
/// engine decides, so the UI can show the "not supported" hint; `plugins_shared_supported`
/// answers for a server that decided before the UI listened.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "plugins://shared-state")]
pub struct PluginsSharedState {
    pub server_id: crate::commands::types::ServerId,
    pub supported: bool,
}

/// `plugins://relay-availability`: whether `serverId`'s relay can carry plugin data changed
/// (FR-9.57). `plugin_relay_availability` answers for a server that changed before the UI listened.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "plugins://relay-availability")]
pub struct PluginRelayAvailabilityChanged {
    pub server_id: crate::commands::types::ServerId,
    pub availability: crate::commands::plugins::PluginRelayAvailability,
}

/// One step of an install.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(tag = "stage", rename_all = "camelCase")]
pub enum PluginInstallStage {
    /// `received` of `total` package bytes (packages are at most 64 MiB, so u32 fits).
    #[serde(rename_all = "camelCase")]
    Downloading {
        received: u32,
        total: u32,
    },
    Verifying,
    Unpacking,
    Starting,
    /// Installed: the UI shows "<name> installed".
    Done,
    /// Stopped; `reason` is a user-facing text.
    Failed {
        reason: String,
    },
}

impl From<InstallStage> for PluginInstallStage {
    fn from(stage: InstallStage) -> Self {
        match stage {
            InstallStage::Downloading { received, total } => Self::Downloading {
                received: u32::try_from(received).unwrap_or(u32::MAX),
                total: u32::try_from(total).unwrap_or(u32::MAX),
            },
            InstallStage::Verifying => Self::Verifying,
            InstallStage::Unpacking => Self::Unpacking,
            InstallStage::Starting => Self::Starting,
            InstallStage::Done => Self::Done,
            InstallStage::Failed { reason } => Self::Failed { reason },
        }
    }
}

/// `plugins://install-progress`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "plugins://install-progress")]
pub struct PluginInstallProgress {
    pub id: String,
    pub progress: PluginInstallStage,
}

impl Plugins {
    fn new(service: PluginService, registry_cache: PathBuf) -> Self {
        let webviews = service.webviews();
        Self {
            service: Arc::new(Mutex::new(service)),
            trees: Mutex::default(),
            index: Mutex::default(),
            repo_indexes: Mutex::default(),
            registry_cache,
            prepared: Mutex::default(),
            images: Mutex::default(),
            webviews,
        }
    }

    /// Runs `f` on the service on a blocking thread.
    pub async fn call<T, F>(self: &Arc<Self>, f: F) -> ApiResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut PluginService) -> Result<T, ServiceError> + Send + 'static,
    {
        let service = Arc::clone(&self.service);
        tauri::async_runtime::spawn_blocking(move || f(&mut lock(&service)))
            .await
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
            .map_err(service_error)
    }

    /// Like [`Self::call`] for steps that fail with app errors.
    pub async fn call_api<T, F>(self: &Arc<Self>, f: F) -> ApiResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut PluginService) -> ApiResult<T> + Send + 'static,
    {
        let service = Arc::clone(&self.service);
        tauri::async_runtime::spawn_blocking(move || f(&mut lock(&service)))
            .await
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
    }

    /// "Check now": looks for updates right away, ignoring the 6-hour wait. The check's future is
    /// not `Send`, so it runs on a blocking thread.
    pub async fn check_now(self: &Arc<Self>, developer_mode: bool) -> ApiResult<()> {
        let this = Arc::clone(self);
        let runtime = tauri::async_runtime::handle().inner().clone();
        tauri::async_runtime::spawn_blocking(move || {
            let client = Client::new(UrlPolicy::new(developer_mode))
                .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
            let mut schedule = Schedule::new();
            runtime
                .block_on(run_check(
                    &client,
                    &this.service,
                    &mut schedule,
                    &this.registry_cache,
                ))
                .map_err(service_error)
        })
        .await
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
    }

    pub fn webviews(&self) -> &Webviews {
        &self.webviews
    }

    pub fn trees(&self) -> MutexGuard<'_, Trees> {
        lock(&self.trees)
    }

    pub fn index(&self) -> MutexGuard<'_, Option<Index>> {
        lock(&self.index)
    }

    pub fn repo_indexes(&self) -> MutexGuard<'_, Vec<RepoIndex>> {
        lock(&self.repo_indexes)
    }

    /// The service itself, for registry steps that lock it between network calls.
    pub fn service(&self) -> &Arc<Mutex<PluginService>> {
        &self.service
    }

    pub fn registry_cache(&self) -> &std::path::Path {
        &self.registry_cache
    }

    pub fn prepared(&self) -> MutexGuard<'_, Option<PreparedInstall>> {
        lock(&self.prepared)
    }

    pub fn cached_image(&self, url: &str) -> Option<String> {
        lock(&self.images).get(url).cloned()
    }

    pub fn cache_image(&self, url: &str, data_url: &str) {
        let mut images = lock(&self.images);
        if images.len() >= MAX_CACHED_IMAGES {
            images.clear();
        }
        images.insert(url.to_owned(), data_url.to_owned());
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The plugin state, or an error when the service could not start.
pub fn state<R: Runtime>(app: &AppHandle<R>) -> ApiResult<Arc<Plugins>> {
    app.try_state::<Arc<Plugins>>()
        .map(|s| Arc::clone(&s))
        .ok_or_else(|| ApiError::new(ErrorCode::Internal, "plugins are not available"))
}

/// Maps service errors; their texts are the user-facing ones of spec §5.7.
/// The running Mumcord, to pick the plugin versions it can run (FR-9.16). Startup parses the
/// same string and fails on it, so the fallback is never used; it would hide every plugin.
pub fn app_version() -> semver::Version {
    semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(semver::Version::new(0, 0, 0))
}

pub fn service_error(error: ServiceError) -> ApiError {
    let code = match &error {
        ServiceError::NotInstalled(_) => ErrorCode::NotFound,
        ServiceError::Io(_) => ErrorCode::Io,
        ServiceError::Store(_)
        | ServiceError::Host(_)
        | ServiceError::Compile(_)
        | ServiceError::Load(_)
        | ServiceError::Data(_) => ErrorCode::Internal,
        ServiceError::Registry(_) => ErrorCode::ServerUnreachable,
        _ => ErrorCode::InvalidInput,
    };
    ApiError::new(code, error.to_string())
}

/// Builds the plugin service and starts its plugins in the background. Without it the app runs
/// normally; plugin commands then fail.
pub fn start(app: &AppHandle, engine: &Engine) {
    if let Err(e) = try_start(app, engine) {
        tracing::error!(error = %e, "starting the plugin service failed");
    }
}

fn try_start(app: &AppHandle, engine: &Engine) -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = crate::portable::data_dir(app)?;
    let cache_dir = crate::portable::cache_dir(app)?;
    let no_plugins = std::env::args().any(|a| a == NO_PLUGINS_FLAG);
    let config = ServiceConfig {
        // FR-6.15. The game plugin host scans the same folder for libraries only.
        plugins_dir: data_dir.join("plugins"),
        cache_dir: Some(cache_dir.join("plugin-modules")),
        app_version: semver::Version::parse(env!("CARGO_PKG_VERSION"))?,
        no_plugins,
    };
    let secrets = Some(Arc::new(PluginSecrets::os()));
    let (mut service, host_events, events) =
        PluginService::new(config, engine.store_handle(), secrets)?;
    test_hooks(&mut service);
    sound::register(&service.context().audio, engine.sound_hub());
    // The engine's own relay switch starts from the stored choice too (FR-9.63).
    engine.plugin_relay_set_enabled(
        engine
            .settings()
            .map_or(true, |s| s.plugins.relay_data_enabled),
    );
    tracing::info!(no_plugins, "plugin service ready");
    let plugins = Arc::new(Plugins::new(service, cache_dir.join("plugin-registry")));
    app.manage(Arc::clone(&plugins));

    let starting = Arc::clone(&plugins);
    tauri::async_runtime::spawn(async move {
        if let Err(e) = starting.call(PluginService::start).await {
            tracing::error!(error = %e, "starting the plugins failed");
        }
    });
    watchdog::start(app, &plugins);
    pump_host_events(&plugins, host_events);
    pump_service_events(app, &plugins, engine, events);
    feed::pump_engine_events(app, &plugins, engine);
    feed::pump_announces(&plugins, engine);
    pump_registry_checks(&plugins, engine);
    focus(app, &plugins, engine.voice_server());
    Ok(())
}

/// Stops every running plugin before the app exits (#704), so each one gets its `stop` and
/// what it saves there is kept. Waits at most [`STOP_GRACE`]: a plugin that hangs, or a service
/// that is busy, must not keep the app from quitting.
pub async fn stop_all<R: Runtime>(app: &AppHandle<R>) {
    let Some(plugins) = app.try_state::<Arc<Plugins>>() else {
        return;
    };
    let plugins = Arc::clone(&plugins);
    let stopping = plugins.call(|service| {
        service.stop_all();
        Ok(())
    });
    match tokio::time::timeout(STOP_GRACE, stopping).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => tracing::warn!(error = %e, "stopping the plugins failed"),
        Err(_) => tracing::warn!("the plugins did not stop in time; quitting anyway"),
    }
}

/// Debug builds only: shorter restart back-off for the crash tests (AC-6.8).
#[cfg(debug_assertions)]
fn test_hooks(service: &mut PluginService) {
    if std::env::var_os("MUMCORD_PLUGIN_TEST_FAST_BACKOFF").is_some() {
        let step = std::time::Duration::from_millis(500);
        service.set_backoff([step, step * 2, step * 4]);
    }
}

#[cfg(not(debug_assertions))]
fn test_hooks(_service: &mut PluginService) {}

/// Updates and revocations (B17b): at start and every 15 minutes; the service decides what
/// is due. Runs on its own thread because the check's future is not `Send`.
fn pump_registry_checks(plugins: &Arc<Plugins>, engine: &Engine) {
    let plugins = Arc::clone(plugins);
    let engine = engine.clone();
    let runtime = tauri::async_runtime::handle().inner().clone();
    let spawned = std::thread::Builder::new()
        .name("plugin-updates".into())
        .spawn(move || {
            let mut schedule = Schedule::new();
            loop {
                let developer_mode = engine.settings().map(|s| s.developer_mode).unwrap_or(false);
                match Client::new(UrlPolicy::new(developer_mode)) {
                    Ok(client) => {
                        let check = run_check(
                            &client,
                            &plugins.service,
                            &mut schedule,
                            &plugins.registry_cache,
                        );
                        if let Err(e) = runtime.block_on(check) {
                            tracing::warn!(error = %e, "the plugin update check failed");
                        }
                    }
                    Err(e) => tracing::warn!(error = %e, "no client for the plugin update check"),
                }
                std::thread::sleep(REGISTRY_CHECK_INTERVAL);
            }
        });
    if let Err(e) = spawned {
        tracing::error!(error = %e, "starting the plugin update checks failed");
    }
}

/// Plugin starts and crashes go back into the service.
fn pump_host_events(
    plugins: &Arc<Plugins>,
    mut host_events: UnboundedReceiver<mumcord_plugins::HostEvent>,
) {
    let plugins = Arc::clone(plugins);
    tauri::async_runtime::spawn(async move {
        while let Some(event) = host_events.recv().await {
            if let Err(e) = plugins
                .call(move |service| service.handle_host_event(event))
                .await
            {
                tracing::warn!(error = %e, "handling a plugin host event failed");
            }
        }
    });
}

/// Service events to the UI.
fn pump_service_events(
    app: &AppHandle,
    plugins: &Arc<Plugins>,
    engine: &Engine,
    mut events: UnboundedReceiver<ServiceEvent>,
) {
    let app = app.clone();
    let plugins = Arc::clone(plugins);
    let engine = engine.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(event) = events.recv().await {
            // Host calls open OS dialogs, which only the real runtime has.
            if let ServiceEvent::HostCall { plugin, request } = event {
                host_calls::handle(&app, &engine, plugin, request);
                continue;
            }
            if let Err(e) = on_service_event(&app, &plugins, &engine, event).await {
                tracing::warn!(error = %e, "forwarding a plugin event failed");
            }
        }
    });
}

async fn on_service_event<R: Runtime>(
    app: &AppHandle<R>,
    plugins: &Arc<Plugins>,
    engine: &Engine,
    event: ServiceEvent,
) -> Result<(), Box<dyn std::error::Error>> {
    match event {
        ServiceEvent::Changed => {
            let (running, chat_patterns) = plugins
                .call(|service| {
                    let running = service
                        .list()?
                        .into_iter()
                        .filter(|p| p.status == Status::Running)
                        .map(|p| p.id)
                        .collect::<Vec<_>>();
                    Ok((running, service.chat_pattern_set()))
                })
                .await?;
            // The engine forwards only chat messages that match an active plugin's pattern.
            engine.plugin_set_chat_patterns(chat_patterns);
            plugins.trees().retain(|id| running.iter().any(|r| r == id));
            plugins
                .webviews()
                .close_unless(|id| running.iter().any(|r| r == id));
            PluginsChanged {}.emit(app)?;
        }
        ServiceEvent::AppMenuChanged => AppMenuChanged {}.emit(app)?,
        ServiceEvent::InstallProgress { id, stage } => PluginInstallProgress {
            id,
            progress: stage.into(),
        }
        .emit(app)?,
        ServiceEvent::Ui { plugin, update } => {
            let change = ui::PluginUiChange::new(&plugin, update);
            plugins.trees().apply(&plugin, &change);
            PluginUi { plugin, change }.emit(app)?;
        }
        ServiceEvent::SurfaceClosed { plugin, place } => {
            plugins
                .call(move |service| Ok(service.ui_input(&plugin, UiInput::SurfaceClosed(place))))
                .await?;
        }
        ServiceEvent::StageEvent { plugin, event } => {
            plugins
                .call(move |service| {
                    service.stage_event(&plugin, event);
                    Ok(())
                })
                .await?;
        }
        ServiceEvent::StageChanged => StageChanged {}.emit(app)?,
        ServiceEvent::StageRefused { plugin, reason } => StageRefused {
            plugin,
            reason: reason.into(),
        }
        .emit(app)?,
        ServiceEvent::AutoOff { id } => PluginNotification {
            plugin: id,
            notice: PluginNotice::AutoOff,
        }
        .emit(app)?,
        ServiceEvent::UpdateAvailable { id, name, version } => PluginNotification {
            plugin: id,
            notice: PluginNotice::UpdateAvailable { name, version },
        }
        .emit(app)?,
        ServiceEvent::Notify { id, title, body } => PluginNotification {
            plugin: id,
            notice: PluginNotice::Message { title, body },
        }
        .emit(app)?,
        ServiceEvent::PeerSend {
            server,
            plugin,
            outgoing,
        } => feed::send(plugins, engine, server, plugin, outgoing),
        ServiceEvent::RelaySend {
            server,
            plugin,
            session,
            api,
            data,
        } => engine.plugin_relay_send(server, session, &plugin, api, data),
        ServiceEvent::RelayBroadcast {
            server,
            plugin,
            api,
            data,
            receivers,
            fell_back,
        } => engine.plugin_relay_broadcast(server, &plugin, api, data, &receivers, fell_back),
        ServiceEvent::ChatPost {
            plugin,
            server,
            line,
        } => match feed::post_line(engine, server, &line).await {
            Ok(message) => {
                // The server never echoes our own line, so its card (shown by now or later)
                // pairs with this copy here; a match arrives as a `Supersede` service event.
                let own = feed::incoming_line(&message);
                crate::commands::chat::MessageReceived {
                    server_id: crate::commands::types::to_api_server_id(server),
                    message: message.into(),
                }
                .emit(app)?;
                if let Some((id, sender, text)) = own {
                    plugins
                        .call(move |service| {
                            service.chat_text(server, id, sender, &text);
                            Ok(())
                        })
                        .await?;
                }
            }
            Err(e) => tracing::info!(plugin, error = %e, "plugin chat line not posted"),
        },
        ServiceEvent::Activity {
            plugin,
            server,
            text,
            action,
        } => {
            // The Activity tab is the UI's (FR-11.6): the app only carries the already cleaned
            // push out, one row per event.
            let (action_label, action_id) = match action {
                Some((label, id)) => (Some(label), Some(id)),
                None => (None, None),
            };
            PluginActivityEvent {
                server_id: server.map(crate::commands::types::to_api_server_id),
                plugin_id: plugin,
                text,
                action_label,
                action_id,
            }
            .emit(app)?;
        }
        // Handled by `pump_service_events`.
        ServiceEvent::HostCall { .. } => {}
        ServiceEvent::Supersede {
            plugin,
            card,
            message,
        } => PluginSupersede {
            plugin,
            card,
            message_id: message.to_string(),
        }
        .emit(app)?,
    }
    Ok(())
}

/// What a plugin notification says.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PluginNotice {
    /// `notify.send`; title and body are untrusted plain text.
    Message { title: String, body: String },
    /// "Turned off after repeated crashes".
    AutoOff,
    /// A new version waits in the Updates tab (no OS notification).
    UpdateAvailable { name: String, version: String },
    /// `files.import-picture` refused the picked file: not a PNG, JPEG or WebP, or above 10 MB
    /// (FR-9.105, section 5.5).
    PictureRefused,
}

/// `plugins://notification`: an entry for the notification centre (category Plugins).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "plugins://notification")]
pub struct PluginNotification {
    pub plugin: String,
    pub notice: PluginNotice,
}

/// `plugin://supersede`: hide chat message `messageId` and show the plugin's chat card `card`
/// in its place, or only a "Hidden by <plugin>" line when `card` is `null` (FR-6.45). The UI
/// keeps the original text one click away and shows the plugin's icon.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "plugin://supersede")]
pub struct PluginSupersede {
    pub plugin: String,
    pub card: Option<String>,
    pub message_id: String,
}

/// `activity-event` / `activityEvent`: the line a plugin pushed with `activity.push` (FR-11.9),
/// for the Activity tab. `text` and `actionLabel` were cleaned and capped by the host, so they
/// are shown as they come. `serverId` is `null` when no server is focused; both action fields are
/// `null` for a push without an action, which is a plain row (FR-11.13).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "activity-event")]
pub struct PluginActivityEvent {
    pub server_id: Option<crate::commands::types::ServerId>,
    pub plugin_id: String,
    pub text: String,
    pub action_label: Option<String>,
    pub action_id: Option<String>,
}

/// Engine events the plugins care about besides their own stream: the focused server and
/// incoming chat lines (supersede check).
pub fn on_engine_event<R: Runtime>(
    app: &AppHandle<R>,
    server_id: crate::commands::types::ServerId,
    event: &mumcord_engine::EngineEvent,
) {
    let server_id = crate::commands::types::to_engine_server_id(server_id);
    let Ok(plugins) = state(app) else {
        return;
    };
    match event {
        mumcord_engine::EngineEvent::VoiceServerChanged(server) => {
            focus(app, &plugins, *server);
        }
        // The relay's announcement changed: its plugin-data availability may have too.
        mumcord_engine::EngineEvent::RelayChanged(_) => {
            refresh_relay_availability(app, &plugins, server_id);
        }
        event => {
            if let Some((failure, work)) = engine_work(server_id, event) {
                spawn_call(&plugins, failure, work);
            }
        }
    }
}

/// A step on the plugin service, run off the event thread.
type Work = Box<dyn FnOnce(&mut PluginService) -> Result<(), ServiceError> + Send>;

/// What the plugin service does with an engine event that only concerns it, with the text
/// logged when that fails; `None` for events plugins do not follow.
fn engine_work(
    server_id: mumcord_engine::ServerId,
    event: &mumcord_engine::EngineEvent,
) -> Option<(&'static str, Work)> {
    use mumcord_engine::EngineEvent as E;
    match event {
        E::MessageReceived(message) => {
            let (id, sender, line) = feed::incoming_line(message)?;
            // A match arrives as a `Supersede` service event; nothing to do here.
            Some((
                "the plugin supersede check failed",
                Box::new(move |service| {
                    service.chat_text(server_id, id, sender, &line);
                    Ok(())
                }),
            ))
        }
        E::FriendsChanged(list) => {
            let friends: HashSet<String> = list.iter().map(|f| f.cert_hash.clone()).collect();
            Some((
                "updating the plugins' friends failed",
                Box::new(move |service| {
                    service.friends_changed(&friends);
                    Ok(())
                }),
            ))
        }
        E::PluginRelayJoined { joined } => {
            let joined = joined.clone();
            Some((
                "updating the relay broadcast receivers failed",
                Box::new(move |service| {
                    service.set_relay_broadcast_joined(server_id, joined);
                    Ok(())
                }),
            ))
        }
        E::PluginRelayBroadcast(state) => {
            let state = broadcast_state(*state);
            Some((
                "updating the relay broadcast state failed",
                Box::new(move |service| {
                    service.set_relay_broadcast_state(server_id, state);
                    Ok(())
                }),
            ))
        }
        E::PluginRelayData {
            session,
            plugin,
            data,
            ..
        } => {
            let (session, plugin, data) = (*session, plugin.clone(), data.0.clone());
            Some((
                "delivering relay plugin data failed",
                Box::new(move |service| {
                    service.relay_received(server_id, session, &plugin, data);
                    Ok(())
                }),
            ))
        }
        _ => None,
    }
}

fn broadcast_state(
    state: mumcord_engine::plugin_relay::PluginBroadcastState,
) -> mumcord_plugins::api::relay::BroadcastState {
    use mumcord_engine::plugin_relay::PluginBroadcastState as Engine;
    use mumcord_plugins::api::relay::BroadcastState;
    match state {
        Engine::Live => BroadcastState::Live,
        Engine::Down { retry_in } => BroadcastState::Down { retry_in },
        Engine::Ended => BroadcastState::Ended,
    }
}

/// Runs `work` on the service in the background; a failure is logged as `failure`.
fn spawn_call<F>(plugins: &Arc<Plugins>, failure: &'static str, work: F)
where
    F: FnOnce(&mut PluginService) -> Result<(), ServiceError> + Send + 'static,
{
    let plugins = Arc::clone(plugins);
    tauri::async_runtime::spawn(async move {
        if let Err(e) = plugins.call(work).await {
            tracing::warn!(error = %e, "{failure}");
        }
    });
}

/// Re-checks relay plugin-data availability on every connected server. Call after a P2P mode or
/// identity change: the engine announces neither as a relay change.
pub fn refresh_all_relay_availability<R: Runtime>(app: &AppHandle<R>) {
    let Ok(plugins) = state(app) else {
        return;
    };
    let engine = app.state::<Engine>().inner().clone();
    for server_id in engine.connections().iter().filter_map(|c| c.server_id()) {
        refresh_relay_availability(app, &plugins, server_id);
    }
}

/// Tells the plugin service whether `server_id`'s relay can carry plugin data now (FR-9.57).
pub fn refresh_relay_availability<R: Runtime>(
    app: &AppHandle<R>,
    plugins: &Arc<Plugins>,
    server_id: mumcord_engine::ServerId,
) {
    let engine = app.state::<Engine>().inner().clone();
    let plugins = Arc::clone(plugins);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        update_relay_availability(&app, &engine, &plugins, server_id).await;
    });
}

async fn update_relay_availability<R: Runtime>(
    app: &AppHandle<R>,
    engine: &Engine,
    plugins: &Arc<Plugins>,
    server_id: mumcord_engine::ServerId,
) {
    use mumcord_engine::plugin_relay::PluginRelayAvailability as A;
    use mumcord_plugins::api::relay::Availability;
    let availability = match engine.plugin_relay_availability(server_id).await {
        A::NoRelay => Availability::NoRelay,
        A::UseNotAllowed => Availability::UseNotAllowed,
        A::NotAllowedHere => Availability::NotAllowedHere,
        A::Available { kbps } => Availability::Available { kbps },
    };
    let result = plugins
        .call(move |service| {
            let changed = service.relay_availability(server_id) != availability;
            service.set_relay_availability(server_id, availability);
            Ok(changed)
        })
        .await;
    match result {
        Ok(true) => {
            let event = PluginRelayAvailabilityChanged {
                server_id: crate::commands::types::to_api_server_id(server_id),
                availability: availability.into(),
            };
            if let Err(e) = event.emit(app) {
                tracing::warn!(error = %e, "emitting the relay availability failed");
            }
        }
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %e, "updating the relay plugin data status failed"),
    }
}

/// Plugins see the server the user is on; identity-scoped storage follows its identity.
fn focus<R: Runtime>(
    app: &AppHandle<R>,
    plugins: &Arc<Plugins>,
    server: Option<mumcord_engine::ServerId>,
) {
    let app = app.clone();
    let plugins = Arc::clone(plugins);
    tauri::async_runtime::spawn(async move {
        if let Err(e) = focus_on(&app, &plugins, server).await {
            tracing::warn!(error = %e, "telling plugins about the server failed");
        }
    });
}

async fn focus_on<R: Runtime>(
    app: &AppHandle<R>,
    plugins: &Arc<Plugins>,
    server: Option<mumcord_engine::ServerId>,
) -> ApiResult<()> {
    let identity = identity_of(app, server).await;
    plugins
        .call(move |service| {
            service.set_focused_server(server);
            service.set_identity(identity);
            Ok(())
        })
        .await
}

/// The identity used on `server`, else the default one.
pub(crate) async fn identity_of<R: Runtime>(
    app: &AppHandle<R>,
    server: Option<mumcord_engine::ServerId>,
) -> Option<mumcord_engine::IdentityId> {
    let engine = app.try_state::<Engine>()?;
    let identities = match engine.identity_list().await {
        Ok(identities) => identities,
        Err(e) => {
            tracing::warn!(error = %e, "reading the identities for plugins failed");
            return None;
        }
    };
    server
        .and_then(|s| identities.iter().find(|i| i.server_ids.contains(&s)))
        .or_else(|| identities.iter().find(|i| i.is_default))
        .map(|i| i.id)
}

/// Do Not Disturb holds back plugin notifications.
pub fn set_quiet<R: Runtime>(app: &AppHandle<R>, quiet: bool) {
    let Ok(plugins) = state(app) else {
        return;
    };
    spawn_call(
        &plugins,
        "passing Do Not Disturb to plugins failed",
        move |service| {
            service.set_quiet(quiet);
            Ok(())
        },
    );
}

/// Developer mode turned on or off: developer plugins are unloaded when it goes off.
pub fn developer_mode_changed<R: Runtime>(app: &AppHandle<R>, on: bool) {
    let Ok(plugins) = state(app) else {
        return;
    };
    spawn_call(
        &plugins,
        "applying Developer mode to plugins failed",
        move |service| service.developer_mode_changed(on),
    );
}

/// Plugin state on a throwaway folder for the command and glue tests, and tiny developer plugins
/// built from the plugins crate's test fixture.
#[cfg(test)]
pub(crate) mod testing {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    use mumcord_engine::Engine;
    use mumcord_plugins::service::{PluginService, ServiceConfig, ServiceEvent};
    use serde::de::DeserializeOwned;
    use tauri::test::MockRuntime;
    use tauri::{App, Manager};
    use tauri_specta::Event;
    use tokio::sync::mpsc::UnboundedReceiver;

    use super::Plugins;

    pub struct TestPlugins {
        pub plugins: Arc<Plugins>,
        /// What the service would hand to the app (kept open, so it can also be read).
        pub events: UnboundedReceiver<ServiceEvent>,
        dir: tempfile::TempDir,
    }

    impl TestPlugins {
        /// A started service on `engine`'s store, also managed by `app` like the real one.
        pub fn new(app: &App<MockRuntime>, engine: &Engine) -> Self {
            let dir = tempfile::tempdir().expect("temp dir");
            let config = ServiceConfig {
                plugins_dir: dir.path().join("plugins"),
                cache_dir: None,
                app_version: super::app_version(),
                no_plugins: false,
            };
            let (mut service, _host_events, events) =
                PluginService::new(config, engine.store_handle(), None).expect("service");
            service.start().expect("service starts");
            let plugins = Arc::new(Plugins::new(service, dir.path().join("registry")));
            app.manage(Arc::clone(&plugins));
            Self {
                plugins,
                events,
                dir,
            }
        }

        /// Turns Developer mode on and loads the API 1.0 developer plugin `id` (see
        /// [`dev_folder`]). It runs: `start` succeeds.
        pub fn load_dev(&self, engine: &Engine, id: &str, manifest_extra: &str) -> String {
            self.load_dev_with(engine, id, "1.0", manifest_extra, OK_START, &[])
        }

        /// Like [`Self::load_dev`] with the API version, the WAT body of `start` and extra
        /// package files.
        pub fn load_dev_with(
            &self,
            engine: &Engine,
            id: &str,
            api: &str,
            manifest_extra: &str,
            start: &str,
            files: &[(&str, &[u8])],
        ) -> String {
            {
                let store = engine.store_handle();
                let store = store.lock().expect("store");
                let mut settings = store.settings().expect("settings");
                settings.developer_mode = true;
                store.save_settings(&settings).expect("settings saved");
            }
            let folder = dev_folder(self.dir.path(), id, api, manifest_extra, start, files);
            let mut service = self.plugins.service().lock().expect("service");
            service.load_dev(&folder).expect("the plugin loads")
        }
    }

    /// `start` returns `ok`.
    pub const OK_START: &str = "(i32.store8 (i32.const 64) (i32.const 0)) (i32.const 64)";

    /// The plugin component of the plugins crate's test fixture for API `api` ("1.0" or "1.1")
    /// with `start` as the body of its `start`; events and `stop` do nothing.
    pub fn component(api: &str, start: &str) -> Vec<u8> {
        let core = include_str!("../../../crates/plugins/tests/fixtures/plugin.wat")
            .replace("@1.0.0", &format!("@{api}.0"))
            .replace("{{START}}", start)
            .replace("{{EVENT}}", "")
            .replace("{{STOP}}", "");
        let mut module = wat::parse_str(core).expect("fixture is valid WAT");
        // wit-component does not re-export the WIT parser's `Resolve`; decoding an empty
        // component hands one out, and the plugin world is added to it.
        let empty = wat::parse_str("(component)").expect("empty component");
        let wit_component::DecodedWasm::Component(mut resolve, _) =
            wit_component::decode(&empty).expect("decodes")
        else {
            panic!("an empty component decodes as a component");
        };
        let wit = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../crates/plugins/wit")
            .join(format!("{api}.0"));
        let (package, _) = resolve.push_dir(wit).expect("WIT parses");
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
        wit_component::ComponentEncoder::default()
            .validate(true)
            .module(&module)
            .expect("module is accepted")
            .encode()
            .expect("component encodes")
    }

    /// An unpacked plugin `id` in `root/id`. `manifest_extra` is appended to the manifest's
    /// fields (start it with a comma); without its own `permissions` the plugin asks for none.
    pub fn dev_folder(
        root: &Path,
        id: &str,
        api: &str,
        manifest_extra: &str,
        start: &str,
        files: &[(&str, &[u8])],
    ) -> PathBuf {
        let dir = root.join(id);
        std::fs::create_dir_all(dir.join("i18n")).expect("mkdir");
        let permissions = if manifest_extra.contains(r#""permissions""#) {
            ""
        } else {
            r#","permissions":{"required":[]}"#
        };
        let manifest = format!(
            r#"{{"manifest":1,"id":"{id}","name":"Test {id}","version":"1.0.0","api":"^{api}",
               "authors":["Tests"],"description":"A test plugin","categories":["tools"],
               "license":"MIT"{permissions}{manifest_extra}}}"#
        );
        std::fs::write(dir.join("manifest.json"), manifest).expect("manifest");
        std::fs::write(dir.join("plugin.wasm"), component(api, start)).expect("wasm");
        std::fs::write(dir.join("i18n/en.json"), "{}").expect("i18n");
        for (name, data) in files {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            std::fs::write(path, data).expect("file");
        }
        dir
    }

    /// Collects every `E` the app emits from now on.
    pub fn capture<E>(app: &App<MockRuntime>) -> Arc<Mutex<Vec<E>>>
    where
        E: Event + specta::Type + DeserializeOwned + Send + 'static,
    {
        tauri_specta::Builder::<MockRuntime>::new()
            .events(tauri_specta::collect_events![E])
            .mount_events(app)
            .expect("events mount");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        E::listen_any(app, move |event| {
            sink.lock().expect("events").push(event.payload);
        });
        seen
    }

    /// Takes what [`capture`] collected so far.
    pub fn taken<E>(seen: &Arc<Mutex<Vec<E>>>) -> Vec<E> {
        std::mem::take(&mut *seen.lock().expect("events"))
    }

    /// A third-party plugin repository on 127.0.0.1, signed with a key made for the test. Plain
    /// http to localhost is only fetched in Developer mode, which [`TestRegistry::trust`] turns
    /// on.
    pub struct TestRegistry {
        pub base: String,
        pub key: minisign::KeyPair,
        files: Arc<Mutex<std::collections::HashMap<String, Vec<u8>>>>,
    }

    impl TestRegistry {
        pub fn start() -> Self {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
            let base = format!(
                "http://127.0.0.1:{}/",
                listener.local_addr().expect("address").port()
            );
            let files = Arc::new(Mutex::new(std::collections::HashMap::new()));
            let served = Arc::clone(&files);
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    serve(stream, &served);
                }
            });
            Self {
                base,
                key: minisign::KeyPair::generate_unencrypted_keypair(
                    minisign::KeyAlgorithm::Ed25519,
                )
                .expect("key"),
                files,
            }
        }

        /// Turns Developer mode on, so the client may fetch from this server.
        pub fn trust(&self, engine: &Engine) {
            let store = engine.store_handle();
            let store = store.lock().expect("store");
            let mut settings = store.settings().expect("settings");
            settings.developer_mode = true;
            store.save_settings(&settings).expect("settings saved");
        }

        pub fn public_key(&self) -> String {
            self.key.pk.to_base64()
        }

        pub fn url(&self, path: &str) -> String {
            format!("{}{path}", self.base)
        }

        /// Serves `body` at `path` and its signature next to it.
        pub fn publish(&self, path: &str, body: &[u8]) {
            let signature = minisign::sign(Some(&self.key.pk), &self.key.sk, body, None, None)
                .expect("sign")
                .into_string();
            let mut files = self.files.lock().expect("files");
            files.insert(format!("/{path}"), body.to_vec());
            files.insert(format!("/{path}.minisig"), signature.into_bytes());
        }

        /// Publishes a package of plugin `id` (API 1.0, `start` succeeds) with `required` and
        /// `optional` permissions at `packages/<id>-<version>.mcplugin` and returns its index
        /// version entry.
        pub fn release(
            &self,
            id: &str,
            version: &str,
            required: &[&str],
            optional: &[&str],
        ) -> serde_json::Value {
            let optional_ids: Vec<_> = optional
                .iter()
                .map(|p| serde_json::json!({"id": p, "suggested": true}))
                .collect();
            let permissions = serde_json::json!({"required": required, "optional": optional_ids});
            let manifest = format!(
                r#"{{"manifest":1,"id":"{id}","name":"Test {id}","version":"{version}","api":"^1.0",
                   "authors":["Tests"],"description":"A test plugin","categories":["tools"],
                   "license":"MIT","permissions":{permissions}}}"#
            );
            let wasm = component("1.0", OK_START);
            let bytes = stored_zip(&[
                ("manifest.json", manifest.as_bytes()),
                ("plugin.wasm", &wasm),
                ("i18n/en.json", b"{}"),
            ]);
            let path = format!("packages/{id}-{version}.mcplugin");
            self.publish(&path, &bytes);
            let sha256: String = sha2::Sha256::digest(&bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            serde_json::json!({"version": version, "api": 1, "url": self.url(&path),
                "size": bytes.len(), "sha256": sha256,
                "permissions": required.iter().chain(optional).collect::<Vec<_>>()})
        }

        /// The index entry of plugin `id` with `versions`, signed by this registry's key.
        pub fn listing(&self, id: &str, versions: Vec<serde_json::Value>) -> serde_json::Value {
            serde_json::json!({"id": id, "name": {"en": format!("Test {id}")},
                "summary": {"en": "A test"}, "author_keys": [self.public_key()],
                "updated": "2026-10-01", "versions": versions})
        }

        /// Publishes the repository index at `repo/index.json` and returns its URL.
        pub fn publish_index(&self, sequence: u64, plugins: Vec<serde_json::Value>) -> String {
            let index = serde_json::json!({"format": 1, "sequence": sequence,
                "repository": {"name": "Test Repo", "homepage": "https://repo.example",
                               "contact": "repo@example.org", "public_key": self.public_key()},
                "plugins": plugins});
            self.publish(
                "repo/index.json",
                &serde_json::to_vec(&index).expect("index json"),
            );
            self.url("repo/index.json")
        }
    }

    use sha2::Digest as _;

    fn serve(
        stream: std::net::TcpStream,
        files: &Mutex<std::collections::HashMap<String, Vec<u8>>>,
    ) {
        use std::io::{BufRead, Write};
        let mut reader = std::io::BufReader::new(&stream);
        let mut request = String::new();
        if reader.read_line(&mut request).is_err() {
            return;
        }
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                break;
            }
        }
        let path = request.split(' ').nth(1).unwrap_or("/");
        let body = files.lock().expect("files").get(path).cloned();
        let response = match body {
            None => {
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
            }
            Some(body) => {
                let mut out = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .into_bytes();
                out.extend_from_slice(&body);
                out
            }
        };
        let _ = (&stream).write_all(&response);
    }

    /// A zip without compression: the app crate has no zip writer, and a package only needs
    /// stored entries.
    pub fn stored_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        fn crc32(data: &[u8]) -> u32 {
            let mut crc = !0u32;
            for byte in data {
                crc ^= u32::from(*byte);
                for _ in 0..8 {
                    crc = if crc & 1 == 1 {
                        (crc >> 1) ^ 0xEDB8_8320
                    } else {
                        crc >> 1
                    };
                }
            }
            !crc
        }
        let u16_ = |n: usize| u16::try_from(n).expect("fits").to_le_bytes();
        let u32_ = |n: usize| u32::try_from(n).expect("fits").to_le_bytes();
        let (mut out, mut central) = (Vec::new(), Vec::new());
        for (name, data) in files {
            let offset = out.len();
            // Version 2.0, no flags, stored, 1980-01-01 00:00.
            let common = [
                &20u16.to_le_bytes()[..],
                &[0, 0, 0, 0, 0, 0, 0x21, 0],
                &crc32(data).to_le_bytes(),
                &u32_(data.len()),
                &u32_(data.len()),
                &u16_(name.len()),
                &[0, 0],
            ]
            .concat();
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&common);
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);
            central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&common);
            central.extend_from_slice(&[0; 10]);
            central.extend_from_slice(&u32_(offset));
            central.extend_from_slice(name.as_bytes());
        }
        let central_offset = out.len();
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&u16_(files.len()));
        out.extend_from_slice(&u16_(files.len()));
        out.extend_from_slice(&u32_(central.len()));
        out.extend_from_slice(&u32_(central_offset));
        out.extend_from_slice(&[0, 0]);
        out
    }
}

#[cfg(test)]
mod tests {
    use mumcord_plugins::api::relay::Availability;
    use mumcord_plugins::service::UiUpdate;

    use super::testing::{TestPlugins, capture, taken};
    use super::*;
    use crate::commands::plugins::PluginRelayAvailability;
    use crate::test_support::TestApp;

    #[test]
    fn service_errors_map_to_app_error_codes() {
        let code = |e: ServiceError| service_error(e).code;
        assert_eq!(
            code(ServiceError::NotInstalled("x".into())),
            ErrorCode::NotFound
        );
        assert_eq!(
            code(ServiceError::Io(std::io::Error::other("disk"))),
            ErrorCode::Io
        );
        assert_eq!(
            code(ServiceError::DeveloperModeOff),
            ErrorCode::InvalidInput
        );
        assert_eq!(app_version().to_string(), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn the_image_cache_starts_over_when_full() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let plugins = &fx.plugins;
        assert_eq!(plugins.cached_image("u0"), None);
        for i in 0..MAX_CACHED_IMAGES {
            plugins.cache_image(&format!("u{i}"), "data:a");
        }
        assert_eq!(plugins.cached_image("u0").as_deref(), Some("data:a"));
        plugins.cache_image("new", "data:b");
        assert_eq!(
            plugins.cached_image("u0"),
            None,
            "the full cache was cleared"
        );
        assert_eq!(plugins.cached_image("new").as_deref(), Some("data:b"));
        assert!(Arc::ptr_eq(
            &state(t.app.handle()).expect("managed"),
            plugins
        ));
        assert!(plugins.registry_cache().ends_with("registry"));
    }

    #[test]
    fn without_the_service_the_state_is_an_error() {
        let app = tauri::test::mock_app();
        assert_eq!(
            state(app.handle()).err().map(|e| e.code),
            Some(ErrorCode::Internal)
        );
    }

    #[test]
    fn service_events_reach_the_ui_as_app_events() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let notices = capture::<PluginNotification>(&t.app);
        let progress = capture::<PluginInstallProgress>(&t.app);
        let activity = capture::<PluginActivityEvent>(&t.app);
        let supersede = capture::<PluginSupersede>(&t.app);
        let refused = capture::<StageRefused>(&t.app);
        let ui = capture::<PluginUi>(&t.app);
        let menu = capture::<AppMenuChanged>(&t.app);
        let stage = capture::<StageChanged>(&t.app);
        let send = |event| {
            t.block_on(on_service_event(
                t.app.handle(),
                &fx.plugins,
                &t.engine(),
                event,
            ))
            .expect("forwarded");
        };

        send(ServiceEvent::Notify {
            id: "poll".into(),
            title: "Vote".into(),
            body: "Now".into(),
        });
        send(ServiceEvent::AutoOff { id: "poll".into() });
        send(ServiceEvent::UpdateAvailable {
            id: "poll".into(),
            name: "Poll".into(),
            version: "2.0.0".into(),
        });
        assert_eq!(
            taken(&notices)
                .into_iter()
                .map(|n| n.notice)
                .collect::<Vec<_>>(),
            [
                PluginNotice::Message {
                    title: "Vote".into(),
                    body: "Now".into()
                },
                PluginNotice::AutoOff,
                PluginNotice::UpdateAvailable {
                    name: "Poll".into(),
                    version: "2.0.0".into()
                },
            ]
        );

        send(ServiceEvent::InstallProgress {
            id: "poll".into(),
            stage: InstallStage::Downloading {
                received: 5,
                total: u64::MAX,
            },
        });
        assert_eq!(
            taken(&progress),
            [PluginInstallProgress {
                id: "poll".into(),
                progress: PluginInstallStage::Downloading {
                    received: 5,
                    total: u32::MAX
                },
            }]
        );

        send(ServiceEvent::Activity {
            plugin: "poll".into(),
            server: Some(3),
            text: "Voted".into(),
            action: Some(("Open".into(), "open".into())),
        });
        send(ServiceEvent::Activity {
            plugin: "poll".into(),
            server: None,
            text: "Plain".into(),
            action: None,
        });
        let rows = taken(&activity);
        assert_eq!(rows[0].server_id, Some(3));
        assert_eq!(rows[0].action_label.as_deref(), Some("Open"));
        assert_eq!(rows[0].action_id.as_deref(), Some("open"));
        assert_eq!((rows[1].server_id, rows[1].action_id.clone()), (None, None));

        send(ServiceEvent::Supersede {
            plugin: "poll".into(),
            card: None,
            message: 42,
        });
        assert_eq!(taken(&supersede)[0].message_id, "42");

        send(ServiceEvent::StageRefused {
            plugin: "poll".into(),
            reason: mumcord_plugins::stage::Refusal::Full,
        });
        assert_eq!(taken(&refused)[0].reason, ui::StageRefusal::Full);

        send(ServiceEvent::AppMenuChanged);
        send(ServiceEvent::StageChanged);
        assert_eq!(taken(&menu).len(), 1);
        assert_eq!(taken(&stage).len(), 1);

        send(ServiceEvent::Ui {
            plugin: "poll".into(),
            update: UiUpdate::OpenDialog {
                title: "Poll".into(),
                subtitle: None,
            },
        });
        let change = ui::PluginUiChange::OpenDialog {
            title: "Poll".into(),
            subtitle: None,
        };
        assert_eq!(
            taken(&ui),
            [PluginUi {
                plugin: "poll".into(),
                change: change.clone()
            }]
        );
        assert!(
            fx.plugins
                .trees()
                .snapshot()
                .iter()
                .any(|u| u.plugin == "poll" && u.change == change),
            "the dialog is kept for a reloaded UI"
        );
    }

    #[test]
    fn a_running_plugin_keeps_its_ui_when_the_service_reports_a_change() {
        let t = TestApp::new();
        let mut fx = TestPlugins::new(&t.app, &t.engine());
        let changed = capture::<PluginsChanged>(&t.app);
        let id = fx.load_dev(&t.engine(), "poll", "");
        let dialog = ui::PluginUiChange::OpenDialog {
            title: "Poll".into(),
            subtitle: None,
        };
        fx.plugins.trees().apply(&id, &dialog);
        fx.plugins.trees().apply("gone", &dialog);
        let mut forwarded = 0;
        while let Ok(event) = fx.events.try_recv() {
            t.block_on(on_service_event(
                t.app.handle(),
                &fx.plugins,
                &t.engine(),
                event,
            ))
            .expect("forwarded");
            forwarded += 1;
        }
        assert!(forwarded > 0, "loading the plugin is a change");
        assert_eq!(taken(&changed).len(), forwarded);
        let kept: Vec<_> = fx
            .plugins
            .trees()
            .snapshot()
            .into_iter()
            .map(|ui| ui.plugin)
            .collect();
        assert_eq!(kept, vec![id]);
    }

    #[test]
    fn a_change_forgets_the_ui_of_plugins_that_stopped() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let changed = capture::<PluginsChanged>(&t.app);
        fx.plugins.trees().apply(
            "gone",
            &ui::PluginUiChange::OpenDialog {
                title: "Gone".into(),
                subtitle: None,
            },
        );
        t.block_on(on_service_event(
            t.app.handle(),
            &fx.plugins,
            &t.engine(),
            ServiceEvent::Changed,
        ))
        .expect("forwarded");
        assert_eq!(taken(&changed).len(), 1);
        assert!(fx.plugins.trees().snapshot().is_empty());
    }

    #[test]
    fn sends_without_a_connection_and_closed_surfaces_end_quietly() {
        use mumcord_plugins::api::webview::WebviewPlace;
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let ui = capture::<PluginUi>(&t.app);
        let events = [
            ServiceEvent::SurfaceClosed {
                plugin: "poll".into(),
                place: WebviewPlace::Dialog,
            },
            ServiceEvent::PeerSend {
                server: 1,
                plugin: "poll".into(),
                outgoing: mumcord_plugins::messaging::Outgoing {
                    data_id: "poll".into(),
                    receivers: vec![4],
                    bytes: vec![1],
                    direct: true,
                },
            },
            ServiceEvent::RelaySend {
                server: 1,
                plugin: "poll".into(),
                session: 4,
                api: (1, 0),
                data: vec![1],
            },
            ServiceEvent::RelayBroadcast {
                server: 1,
                plugin: "poll".into(),
                api: (1, 0),
                data: vec![1],
                receivers: vec![4],
                fell_back: false,
            },
        ];
        for event in events {
            t.block_on(on_service_event(
                t.app.handle(),
                &fx.plugins,
                &t.engine(),
                event,
            ))
            .expect("nothing to deliver is no error");
        }
        assert!(taken(&ui).is_empty());
    }

    #[test]
    fn a_chat_line_that_cannot_be_posted_shows_nothing() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let received = capture::<crate::commands::chat::MessageReceived>(&t.app);
        t.block_on(on_service_event(
            t.app.handle(),
            &fx.plugins,
            &t.engine(),
            ServiceEvent::ChatPost {
                plugin: "poll".into(),
                server: 1,
                line: "hi".into(),
            },
        ))
        .expect("a failed post is only logged");
        assert!(taken(&received).is_empty());
    }

    #[test]
    fn relay_availability_changes_are_announced_once() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let announced = capture::<PluginRelayAvailabilityChanged>(&t.app);
        let service = Arc::clone(fx.plugins.service());
        service
            .lock()
            .expect("service")
            .set_relay_availability(7, Availability::UseNotAllowed);
        let update = || {
            t.block_on(update_relay_availability(
                t.app.handle(),
                &t.engine(),
                &fx.plugins,
                7,
            ))
        };
        update();
        assert_eq!(
            taken(&announced),
            [PluginRelayAvailabilityChanged {
                server_id: 7,
                availability: PluginRelayAvailability::NoRelay,
            }]
        );
        assert_eq!(
            service.lock().expect("service").relay_availability(7),
            Availability::NoRelay
        );
        update();
        assert!(taken(&announced).is_empty(), "unchanged: nothing to tell");
    }

    #[test]
    fn plugins_use_the_default_identity_off_its_servers() {
        let t = TestApp::new();
        assert_eq!(t.block_on(identity_of(t.app.handle(), None)), None);
        let created = t
            .block_on(t.engine().identity_create("Me".into(), None))
            .expect("identity");
        let id = t
            .block_on(t.engine().identity_list())
            .expect("list")
            .into_iter()
            .find(|i| i.is_default)
            .map(|i| i.id);
        assert_eq!(id, Some(created.id));
        assert_eq!(t.block_on(identity_of(t.app.handle(), Some(9))), id);
        assert_eq!(
            t.block_on(identity_of(tauri::test::mock_app().handle(), None)),
            None,
            "no engine"
        );
    }

    #[test]
    fn only_plugin_events_become_work_for_the_service() {
        use mumcord_engine::ConversationRef;
        use mumcord_engine::EngineEvent as E;
        use mumcord_engine::plugin_relay::{Opaque, PluginBroadcastState};
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let channel = ConversationRef::Channel { channel_id: 3 };
        let events = [
            E::MessageReceived(Box::new(feed::tests::message("42", channel, Some(4)))),
            E::FriendsChanged(Vec::new()),
            E::PluginRelayJoined { joined: vec![4] },
            E::PluginRelayBroadcast(PluginBroadcastState::Live),
            E::PluginRelayData {
                session: 4,
                plugin: "poll".into(),
                api: (1, 0),
                data: Opaque(vec![1]),
            },
        ];
        let mut service = fx.plugins.service().lock().expect("service");
        let failures: Vec<&str> = events
            .iter()
            .map(|event| {
                let (failure, work) = engine_work(7, event).expect("a plugin event");
                work(&mut service).expect("the service takes it");
                failure
            })
            .collect();
        assert_eq!(
            failures,
            [
                "the plugin supersede check failed",
                "updating the plugins' friends failed",
                "updating the relay broadcast receivers failed",
                "updating the relay broadcast state failed",
                "delivering relay plugin data failed",
            ]
        );
        let private = ConversationRef::PrivateSession { session: 4 };
        let direct = E::MessageReceived(Box::new(feed::tests::message("42", private, Some(4))));
        assert!(engine_work(7, &direct).is_none(), "only channel lines");
        assert!(engine_work(7, &E::VoiceServerChanged(None)).is_none());
    }

    #[test]
    fn relay_broadcast_states_keep_their_meaning() {
        use mumcord_engine::plugin_relay::PluginBroadcastState as Engine;
        use mumcord_plugins::api::relay::BroadcastState;
        let retry_in = std::time::Duration::from_secs(5);
        assert_eq!(broadcast_state(Engine::Live), BroadcastState::Live);
        assert_eq!(
            broadcast_state(Engine::Down { retry_in }),
            BroadcastState::Down { retry_in }
        );
        assert_eq!(broadcast_state(Engine::Ended), BroadcastState::Ended);
    }

    #[test]
    fn background_work_reaches_the_service_and_a_relay_change_is_announced() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let (done, ran) = std::sync::mpsc::channel();
        spawn_call(&fx.plugins, "unused", move |service| {
            done.send(service.relay_availability(1)).expect("sent");
            Ok(())
        });
        assert_eq!(ran.recv().expect("the work ran"), Availability::NoRelay);

        t.block_on(focus_on(t.app.handle(), &fx.plugins, Some(9)))
            .expect("the focused server reaches the service");

        // A relay change re-checks the availability, which the UI hears about once it changed.
        fx.plugins
            .service()
            .lock()
            .expect("service")
            .set_relay_availability(7, Availability::UseNotAllowed);
        let (heard, announced) = std::sync::mpsc::channel();
        tauri_specta::Builder::<tauri::test::MockRuntime>::new()
            .events(tauri_specta::collect_events![
                PluginRelayAvailabilityChanged
            ])
            .mount_events(&t.app)
            .expect("events mount");
        PluginRelayAvailabilityChanged::listen_any(&t.app, move |event| {
            let _ = heard.send(event.payload);
        });
        on_engine_event(
            t.app.handle(),
            7,
            &mumcord_engine::EngineEvent::RelayChanged(Default::default()),
        );
        assert_eq!(
            announced.recv().expect("announced"),
            PluginRelayAvailabilityChanged {
                server_id: 7,
                availability: PluginRelayAvailability::NoRelay,
            }
        );
    }

    #[test]
    fn quitting_stops_the_running_plugins() {
        // Without the plugin service there is nothing to stop.
        let bare = tauri::test::mock_app();
        tauri::async_runtime::block_on(stop_all(bare.handle()));
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let id = fx.load_dev(&t.engine(), "poll", "");
        let status = || {
            let service = fx.plugins.service().lock().expect("service");
            service
                .list()
                .expect("list")
                .into_iter()
                .find(|p| p.id == id)
                .map(|p| p.status)
        };
        assert_eq!(status(), Some(Status::Running));
        t.block_on(stop_all(t.app.handle()));
        assert_ne!(status(), Some(Status::Running));
    }

    #[test]
    fn check_now_without_a_reachable_registry_keeps_the_plugins() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let registry = testing::TestRegistry::start();
        registry.trust(&t.engine());
        {
            let store = t.engine().store_handle();
            let store = store.lock().expect("store");
            let mut settings = store.settings().expect("settings");
            settings.plugins_mirror_url = Some(registry.url("v1/"));
            store.save_settings(&settings).expect("saved");
        }
        let checked = t.block_on(fx.plugins.check_now(true));
        assert!(checked.is_ok(), "{checked:?}");
        assert!(
            t.block_on(fx.plugins.call(|s| Ok(s.updates())))
                .expect("updates")
                .is_empty()
        );
    }

    /// On a connected server a plugin's chat line goes into the user's channel as escaped plain
    /// text and shows as the user's own message; the relay availability is checked again on every
    /// connected server, and a server without a relay has none.
    fn chat_and_relay_on_a_connected_server(t: &TestApp, server: mumcord_engine::ServerId) {
        let fx = TestPlugins::new(&t.app, &t.engine());
        let received = capture::<crate::commands::chat::MessageReceived>(&t.app);
        t.block_on(on_service_event(
            t.app.handle(),
            &fx.plugins,
            &t.engine(),
            ServiceEvent::ChatPost {
                plugin: "poll".into(),
                server,
                line: "[Poll] 2 < 3".into(),
            },
        ))
        .expect("posted");
        let shown = taken(&received);
        assert_eq!(shown.len(), 1);
        assert_eq!(
            shown[0].server_id,
            crate::commands::types::to_api_server_id(server)
        );
        assert!(shown[0].message.own);
        assert!(shown[0].message.body.contains("[Poll] 2 &lt; 3"));

        let announced = capture::<PluginRelayAvailabilityChanged>(&t.app);
        let service = Arc::clone(fx.plugins.service());
        service
            .lock()
            .expect("service")
            .set_relay_availability(server, Availability::UseNotAllowed);
        refresh_all_relay_availability(t.app.handle());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while service.lock().expect("service").relay_availability(server) != Availability::NoRelay {
            assert!(
                std::time::Instant::now() < deadline,
                "the relay availability was not checked again"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // The service changes before the app announces it.
        while announced.lock().expect("events").is_empty() {
            assert!(
                std::time::Instant::now() < deadline,
                "the change was not announced"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(
            taken(&announced),
            [PluginRelayAvailabilityChanged {
                server_id: crate::commands::types::to_api_server_id(server),
                availability: PluginRelayAvailability::NoRelay,
            }]
        );
    }

    #[test]
    fn chat_lines_and_relay_checks_reach_the_fake_server() {
        use mumble_client_protocol::framing::MessageType;
        use mumble_client_protocol::proto;
        use mumcord_engine::test_server::{FakeServer, Welcome};
        let server = FakeServer::start(Welcome::default());
        let mut t = TestApp::new();
        let id = t.connect(server.port, "Poller");
        chat_and_relay_on_a_connected_server(&t, id);
        let sent: proto::TextMessage = server.expect(MessageType::TextMessage);
        assert_eq!(sent.channel_id, vec![0], "the user's own channel");
        assert!(sent.message.contains("[Poll] 2 &lt; 3"));
    }

    #[test]
    fn chat_lines_and_relay_checks_reach_the_local_test_server() {
        let Some(port) = crate::test_support::live_port() else {
            return;
        };
        let mut t = TestApp::new();
        let id = t.connect(port, &crate::test_support::unique_name("poller"));
        chat_and_relay_on_a_connected_server(&t, id);
    }
}
