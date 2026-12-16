//! Third-party Mumble plugins (spec 19, phase A): the list for the settings page, the install
//! flow with its consent step and the switch of each plugin. The global switch lives in the
//! settings record (`settings_update`, `mumblePluginsAllowed`).
//!
//! Every text of a plugin or its file (names, versions, author, description) is untrusted and
//! goes to the UI as a plain string; the UI shows it as text only (FR-19.22).
//!
//! A file reaches the install flow in two ways only: the user picks it in a dialog that Rust
//! opens (`mumble_plugins_pick`), or drops it onto the window (`mumble_plugins_inspect`, which
//! takes nothing but a path of such a drop). The page can therefore not make Mumcord read a
//! file the user did not hand over.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::time::Instant;

use mumcord_engine::Engine;
use mumcord_engine::mumble_plugins::{
    InstalledMumblePlugin, MumblePluginAbilities, MumblePluginCandidate, MumblePluginError,
    MumblePluginFileError, MumblePluginFileLimit, MumblePluginManager, MumblePluginPermission,
    MumblePluginSandboxLimits, MumblePluginSandboxNote, MumblePluginState, MumblePluginView,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, State, WebviewWindow};
use tauri_specta::Event;

use super::dropped::DroppedFiles;
use super::file_dialog;
use super::positional;
use super::types::{ApiError, ApiResult, ErrorCode, ServerId, to_engine_server_id};

/// Starts Mumcord with all Mumble plugins stopped for this run; stored settings stay as they
/// are (FR-19.4).
pub const NO_MUMBLE_PLUGINS_FLAG: &str = "--no-mumble-plugins";

/// File extension of a Mumble plugin bundle (FR-19.6).
const BUNDLE_EXTENSION: &str = "mumble_plugin";

/// Whether these program arguments ask for a run without Mumble plugins.
pub fn no_mumble_plugins<I>(args: I) -> bool
where
    I: IntoIterator,
    I::Item: AsRef<OsStr>,
{
    args.into_iter()
        .any(|arg| arg.as_ref() == NO_MUMBLE_PLUGINS_FLAG)
}

/// How this run of Mumcord was started.
pub struct MumblePluginsRun {
    /// Started with [`NO_MUMBLE_PLUGINS_FLAG`].
    disabled_for_run: bool,
}

/// `mumble-plugins://changed`: the list of Mumble plugins or the state of one changed, e.g. a
/// plugin started, crashed or stopped answering; reload `mumble_plugins_list`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "mumble-plugins://changed")]
pub struct MumblePluginsChanged {}

/// A Mumble plugin with "Act for me" changed Mumcord's settings (FR-19.48); the settings page
/// reads them again.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "mumble-plugins://settings-changed")]
pub struct MumblePluginsSettingsChanged {}

/// Why a request about Mumble plugins failed. It travels as the `message` of an error with
/// the code `mumblePlugin`; the UI has a text for each.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum MumblePluginFailure {
    /// The setting `mumblePluginsAllowed` is off.
    NotAllowed,
    /// This run was started with `--no-mumble-plugins`.
    DisabledForRun,
    /// The Mumble plugins could not be opened at the start of Mumcord, or are still opening.
    Unavailable,
    /// No plugin with this id is installed.
    UnknownPlugin,
    /// The inspected file is no longer waiting for a decision; inspect it again.
    UnknownToken,
    /// The path is not one the user just dropped onto the window.
    NotDropped,
    /// Neither a `.mumble_plugin` bundle nor a library of this system.
    UnsupportedFile,
    FileTooLarge,
    /// A library without the functions every Mumble plugin has (FR-19.10).
    NotAMumblePlugin,
    /// The bundle has no library for this system and processor (FR-19.9).
    NoVersionForThisComputer,
    /// The file name gives no usable plugin id; renaming the file helps.
    InvalidId,
    /// The bundle was refused (FR-19.8): it is not a readable zip file.
    BundleUnreadable,
    BundleTooLarge,
    BundleTooManyEntries,
    /// A file in the bundle has a path that could leave it.
    BundleUnsafePath,
    BundleLink,
    BundleUnpackedTooLarge,
    /// `manifest.xml` is missing or not valid.
    BundleManifest,
    /// Reading or writing a plugin file failed.
    Io,
    Internal,
}

impl MumblePluginFailure {
    /// The reason code the UI gets, equal to the name in the generated TypeScript type.
    pub fn code(self) -> &'static str {
        match self {
            Self::NotAllowed => "notAllowed",
            Self::DisabledForRun => "disabledForRun",
            Self::Unavailable => "unavailable",
            Self::UnknownPlugin => "unknownPlugin",
            Self::UnknownToken => "unknownToken",
            Self::NotDropped => "notDropped",
            Self::UnsupportedFile => "unsupportedFile",
            Self::FileTooLarge => "fileTooLarge",
            Self::NotAMumblePlugin => "notAMumblePlugin",
            Self::NoVersionForThisComputer => "noVersionForThisComputer",
            Self::InvalidId => "invalidId",
            Self::BundleUnreadable => "bundleUnreadable",
            Self::BundleTooLarge => "bundleTooLarge",
            Self::BundleTooManyEntries => "bundleTooManyEntries",
            Self::BundleUnsafePath => "bundleUnsafePath",
            Self::BundleLink => "bundleLink",
            Self::BundleUnpackedTooLarge => "bundleUnpackedTooLarge",
            Self::BundleManifest => "bundleManifest",
            Self::Io => "io",
            Self::Internal => "internal",
        }
    }
}

impl From<MumblePluginFailure> for ApiError {
    fn from(failure: MumblePluginFailure) -> Self {
        ApiError::new(ErrorCode::MumblePlugin, failure.code())
    }
}

impl From<&MumblePluginFileError> for MumblePluginFailure {
    fn from(error: &MumblePluginFileError) -> Self {
        match error {
            MumblePluginFileError::Io(_) => Self::Io,
            MumblePluginFileError::UnsupportedFile => Self::UnsupportedFile,
            MumblePluginFileError::FileTooLarge => Self::FileTooLarge,
            MumblePluginFileError::BundleUnreadable => Self::BundleUnreadable,
            MumblePluginFileError::BundleTooLarge => Self::BundleTooLarge,
            MumblePluginFileError::BundleTooManyEntries => Self::BundleTooManyEntries,
            MumblePluginFileError::BundleUnsafePath => Self::BundleUnsafePath,
            MumblePluginFileError::BundleLink => Self::BundleLink,
            MumblePluginFileError::BundleUnpackedTooLarge => Self::BundleUnpackedTooLarge,
            MumblePluginFileError::BundleManifest(_) => Self::BundleManifest,
            MumblePluginFileError::NoVersionForThisComputer => Self::NoVersionForThisComputer,
            MumblePluginFileError::NotAMumblePlugin => Self::NotAMumblePlugin,
            MumblePluginFileError::InvalidId => Self::InvalidId,
            // Fingerprints are made by Mumcord itself, never typed in by the user.
            MumblePluginFileError::InvalidFingerprint => Self::Internal,
        }
    }
}

impl From<&MumblePluginError> for MumblePluginFailure {
    fn from(error: &MumblePluginError) -> Self {
        match error {
            MumblePluginError::NotAllowed => Self::NotAllowed,
            MumblePluginError::DisabledForRun => Self::DisabledForRun,
            MumblePluginError::UnknownPlugin => Self::UnknownPlugin,
            MumblePluginError::UnknownToken => Self::UnknownToken,
            MumblePluginError::File(file) => file.into(),
            MumblePluginError::Store(_) | MumblePluginError::Internal(_) => Self::Internal,
        }
    }
}

impl From<MumblePluginError> for ApiError {
    fn from(error: MumblePluginError) -> Self {
        let failure = MumblePluginFailure::from(&error);
        // The UI gets the reason code only, so the detail of an unexpected failure is kept
        // here. These texts name no file and nothing of a plugin.
        if matches!(
            failure,
            MumblePluginFailure::Io
                | MumblePluginFailure::Internal
                | MumblePluginFailure::BundleManifest
        ) {
            tracing::warn!(%error, "a Mumble plugin request failed");
        }
        failure.into()
    }
}

/// What the approved library of a plugin can ask for (FR-19.11).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MumblePluginAbilityList {
    /// Audio access: at least one of the three audio callbacks.
    pub audio: bool,
    pub keyboard: bool,
    pub positional: bool,
    pub plugin_messages: bool,
    pub self_reported_updates: bool,
}

impl From<MumblePluginAbilities> for MumblePluginAbilityList {
    fn from(a: MumblePluginAbilities) -> Self {
        Self {
            audio: a.audio,
            keyboard: a.keyboard,
            positional: a.positional,
            plugin_messages: a.plugin_messages,
            self_reported_updates: a.self_reported_updates,
        }
    }
}

/// The state of an installed Mumble plugin (spec 19, section 5).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum MumblePluginStatus {
    Off,
    Starting,
    Running,
    /// Built for a plugin interface version Mumcord does not offer.
    Incompatible,
    /// Its library is missing, could not be loaded or refused to start; also when this
    /// installation of Mumcord lacks the program that runs Mumble plugins.
    CannotLoad,
    StoppedAfterCrash,
    NotResponding,
    /// The installed file is not the one the user approved (FR-19.52); `mumble_plugins_approve_changed`
    /// starts the review.
    Changed,
}

impl From<MumblePluginState> for MumblePluginStatus {
    fn from(state: MumblePluginState) -> Self {
        match state {
            MumblePluginState::Off => Self::Off,
            MumblePluginState::Starting => Self::Starting,
            MumblePluginState::Running => Self::Running,
            MumblePluginState::Incompatible => Self::Incompatible,
            MumblePluginState::CannotLoad => Self::CannotLoad,
            MumblePluginState::StoppedAfterCrash => Self::StoppedAfterCrash,
            MumblePluginState::NotResponding => Self::NotResponding,
            MumblePluginState::Changed => Self::Changed,
        }
    }
}

/// Sizes go to the UI as `u32`: a plugin file is far below 4 GiB, and the UI's number type
/// holds no 64-bit integers.
fn clamp(size: u64) -> u32 {
    u32::try_from(size).unwrap_or(u32::MAX)
}

/// An installed Mumble plugin. Every text is untrusted plain text from the plugin or its file.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MumblePlugin {
    /// Stable identifier, from the library's file name (FR-19.12).
    pub id: String,
    /// What the plugin called itself when it last ran; `null` before its first start.
    pub reported_name: Option<String>,
    /// The name in the bundle it was installed from, if any.
    pub bundle_name: Option<String>,
    pub reported_version: Option<String>,
    pub bundle_version: Option<String>,
    pub author: Option<String>,
    pub description: Option<String>,
    /// The plugin interface version the plugin was built for.
    pub api_version: Option<String>,
    pub file_name: String,
    /// Size of the library in bytes.
    pub size: u32,
    /// The approved fingerprint: SHA-256 as 64 lower-case hex digits.
    pub sha256: String,
    /// `null` if the installed file is missing or not the approved one.
    pub abilities: Option<MumblePluginAbilityList>,
    pub status: MumblePluginStatus,
    /// The user's switch. It stays on while the global switch keeps the plugin stopped.
    pub enabled: bool,
    /// The permission switches; all off after install.
    pub permissions: MumblePluginPermissionSet,
    /// The one-time confirmation of "Audio access" was shown (FR-19.51e); until then the UI
    /// asks before it turns the switch on.
    pub audio_confirmed: bool,
    /// Mumcord turned "Audio access" off because the plugin was too slow (FR-19.51b); stays
    /// until the user turns it on again.
    pub audio_too_slow: bool,
    /// It runs and delivers positions for positional audio (FR-19.49).
    pub delivering_positions: bool,
    /// The plugin says an update is available here (FR-19.57): an `https://` address of at
    /// most 500 characters. Untrusted plain text; Mumcord never opens or fetches it.
    pub update_url: Option<String>,
    /// The user's sandbox switch (#981); off after install.
    pub sandbox: bool,
    /// What the sandbox blocks on this computer: reported by the running plugin's helper,
    /// else what it will block with the current switches.
    pub sandbox_limits: MumblePluginSandboxInfo,
}

/// How far the sandbox limits the user's files.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum MumblePluginFileAccess {
    /// Neither read nor changed.
    Blocked,
    /// Readable, but not changed.
    ChangesBlocked,
    /// Not limited.
    Open,
}

/// Why the sandbox blocks less than it could.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum MumblePluginSandboxReason {
    /// The Linux kernel has no Landlock.
    NoLandlock,
    /// "Positional data" needs the sandbox to leave more open.
    GameMemory,
    /// This system has no sandbox for plugins.
    Unsupported,
}

/// What the sandbox blocks.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MumblePluginSandboxInfo {
    pub files: MumblePluginFileAccess,
    /// Network connections are blocked.
    pub network: bool,
    /// Starting other programs is blocked.
    pub programs: bool,
    pub reason: Option<MumblePluginSandboxReason>,
}

impl From<MumblePluginSandboxLimits> for MumblePluginSandboxInfo {
    fn from(limits: MumblePluginSandboxLimits) -> Self {
        Self {
            files: match limits.files {
                MumblePluginFileLimit::Blocked => MumblePluginFileAccess::Blocked,
                MumblePluginFileLimit::ChangesBlocked => MumblePluginFileAccess::ChangesBlocked,
                MumblePluginFileLimit::Open => MumblePluginFileAccess::Open,
            },
            network: limits.network,
            programs: limits.programs,
            reason: limits.note.map(|note| match note {
                MumblePluginSandboxNote::NoLandlock => MumblePluginSandboxReason::NoLandlock,
                MumblePluginSandboxNote::GameMemory => MumblePluginSandboxReason::GameMemory,
                MumblePluginSandboxNote::Unsupported => MumblePluginSandboxReason::Unsupported,
            }),
        }
    }
}

/// The per-plugin switches of phases B and C (spec 19, section 3).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MumblePluginPermissionSet {
    /// "Act for me": actions on the user's behalf and changed settings.
    pub act: bool,
    /// "Plugin messages": sending and receiving plugin data.
    pub messages: bool,
    /// "Keyboard": key presses and releases.
    pub keyboard: bool,
    /// "Positional data": a game's position for positional audio.
    pub positional: bool,
    /// "Audio access": the microphone, every voice and the final mix (phase C).
    pub audio: bool,
}

/// One switch of [`MumblePluginPermissionSet`].
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum MumblePluginPermissionKind {
    Act,
    Messages,
    Keyboard,
    Positional,
    Audio,
}

impl From<MumblePluginPermissionKind> for MumblePluginPermission {
    fn from(kind: MumblePluginPermissionKind) -> Self {
        match kind {
            MumblePluginPermissionKind::Act => Self::Act,
            MumblePluginPermissionKind::Messages => Self::Messages,
            MumblePluginPermissionKind::Keyboard => Self::Keyboard,
            MumblePluginPermissionKind::Positional => Self::Positional,
            MumblePluginPermissionKind::Audio => Self::Audio,
        }
    }
}

impl From<MumblePluginView> for MumblePlugin {
    fn from(v: MumblePluginView) -> Self {
        Self {
            id: v.id,
            reported_name: v.reported_name,
            bundle_name: v.bundle_name,
            reported_version: v.reported_version,
            bundle_version: v.bundle_version,
            author: v.author,
            description: v.description,
            api_version: v.api_version,
            file_name: v.file_name,
            size: clamp(v.size),
            sha256: v.sha256,
            abilities: v.abilities.map(Into::into),
            status: v.state.into(),
            enabled: v.enabled,
            permissions: MumblePluginPermissionSet {
                act: v.permissions.act,
                messages: v.permissions.messages,
                keyboard: v.permissions.keyboard,
                positional: v.permissions.positional,
                audio: v.permissions.audio,
            },
            audio_confirmed: v.audio_confirmed,
            audio_too_slow: v.audio_too_slow,
            delivering_positions: v.delivering_positions,
            update_url: v.update_url,
            sandbox: v.sandbox,
            sandbox_limits: v.sandbox_limits.into(),
        }
    }
}

/// What the "Mumble plugins" group of the settings shows.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MumblePluginsOverview {
    /// The setting `mumblePluginsAllowed`.
    pub allowed: bool,
    /// This run was started with `--no-mumble-plugins`: nothing runs and nothing can be
    /// installed or switched on until Mumcord is started without it (FR-19.4).
    pub disabled_for_run: bool,
    /// Ordered by id.
    pub plugins: Vec<MumblePlugin>,
}

/// The installed plugin an inspected file would replace.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MumblePluginReplaced {
    /// The version the installed plugin reported when it last ran, else its bundle's.
    pub version: Option<String>,
    /// The fingerprint approved so far.
    pub sha256: String,
}

impl From<InstalledMumblePlugin> for MumblePluginReplaced {
    fn from(p: InstalledMumblePlugin) -> Self {
        Self {
            version: p.version,
            sha256: p.sha256,
        }
    }
}

/// An inspected plugin file for the consent dialog (FR-19.21). Nothing of it has run. Untrusted
/// plain text, like [`MumblePlugin`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MumblePluginInstallCandidate {
    /// Names this file in `mumble_plugins_install` and `mumble_plugins_cancel`; valid once.
    pub token: String,
    pub id: String,
    /// The bundle's name, else the file name.
    pub display_name: String,
    pub file_name: String,
    pub bundle_version: Option<String>,
    /// Size of the library in bytes.
    pub size: u32,
    /// The fingerprint the user is asked to approve: SHA-256 as 64 lower-case hex digits.
    pub sha256: String,
    pub abilities: MumblePluginAbilityList,
    /// Set if a plugin with this id is installed; approving replaces it.
    pub replaces: Option<MumblePluginReplaced>,
}

impl From<MumblePluginCandidate> for MumblePluginInstallCandidate {
    fn from(c: MumblePluginCandidate) -> Self {
        Self {
            token: c.token,
            id: c.id,
            display_name: c.display_name,
            file_name: c.file_name,
            bundle_version: c.bundle_version,
            size: clamp(c.size),
            sha256: c.sha256,
            abilities: c.abilities.into(),
            replaces: c.installed.map(Into::into),
        }
    }
}

/// Opens the Mumble plugins of this installation and starts those the user switched on, and
/// tells the UI whenever their list or a state changes. The helper processes end with
/// [`stop`], which the quit paths call.
pub fn start(app: &AppHandle, engine: &Engine, disabled_for_run: bool) {
    if disabled_for_run {
        tracing::info!("started without Mumble plugins for this run");
    }
    app.manage(MumblePluginsRun { disabled_for_run });
    // What the Game plugins were told when they opened; nothing is installed in between.
    let mut managed = installed_ids(engine);
    let app = app.clone();
    let engine = engine.clone();
    tauri::async_runtime::spawn(async move {
        let mut changes = match engine.open_mumble_plugins(disabled_for_run).await {
            Ok(manager) => {
                follow_settings_changes(&app, &engine);
                // The position sources may have been handed out before the manager was open.
                positional::apply_sources(&engine);
                manager.subscribe()
            }
            Err(error) => {
                tracing::error!(%error, "opening the Mumble plugins failed");
                return;
            }
        };
        loop {
            release_or_claim_game_plugins(&engine, &mut managed).await;
            // The first round tells a settings page that asked before the plugins were open.
            if let Err(e) = (MumblePluginsChanged {}).emit(&app) {
                tracing::warn!(error = %e, "telling the UI about the Mumble plugins failed");
            }
            if changes.changed().await.is_err() {
                // The engine is gone: the app is ending.
                return;
            }
        }
    });
}

/// Tells the UI whenever a Mumble plugin changed the settings.
fn follow_settings_changes(app: &AppHandle, engine: &Engine) {
    let mut changes = engine.mumble_plugins_settings_changes();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        while changes.changed().await.is_ok() {
            if let Err(e) = (MumblePluginsSettingsChanged {}).emit(&app) {
                tracing::warn!(error = %e, "telling the UI about changed settings failed");
            }
        }
    });
}

/// The identifiers of the installed Mumble plugins, as the store has them (lower case,
/// FR-19.12). They are read from the store and not from the manager because the Game plugins
/// need them before they start anything, when the manager may not be open yet (FR-19.62).
/// If the store cannot be read the answer is empty: the manager then starts no plugin either.
pub fn installed_ids(engine: &Engine) -> Vec<String> {
    let store = engine.store_handle();
    let store = store
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match store.mumble_plugins() {
        Ok(records) => records.into_iter().map(|record| record.id).collect(),
        Err(error) => {
            tracing::error!(%error, "reading the installed Mumble plugins failed");
            Vec::new()
        }
    }
}

/// After an install or a removal: the Game plugin with the id of an installed Mumble plugin
/// stops, the one of a removed plugin runs again as the settings say (FR-19.62).
async fn release_or_claim_game_plugins(engine: &Engine, managed: &mut Vec<String>) {
    let installed = installed_ids(engine);
    if installed == *managed {
        return;
    }
    // Before the Game plugins are open they read the installed ids themselves.
    if let Some(game_plugins) = engine.game_plugins().cloned() {
        game_plugins.set_managed_elsewhere(&installed).await;
    }
    *managed = installed;
}

/// Ends every helper process of a Mumble plugin; for the end of the app. Returns when they
/// are gone; calling it again does nothing.
pub async fn stop(app: &AppHandle) {
    let Some(engine) = app.try_state::<Engine>() else {
        return;
    };
    // Game plugins run in the same helper program (spec 19 section 16).
    positional::stop(&engine).await;
    let Some(manager) = engine.mumble_plugins().cloned() else {
        return;
    };
    manager.shutdown().await;
}

fn manager(engine: &Engine) -> ApiResult<MumblePluginManager> {
    engine
        .mumble_plugins()
        .cloned()
        .ok_or_else(|| MumblePluginFailure::Unavailable.into())
}

/// The installed Mumble plugins with their states, and whether they may run at all.
#[tauri::command]
pub async fn mumble_plugins_list(
    engine: State<'_, Engine>,
    run: State<'_, MumblePluginsRun>,
) -> ApiResult<MumblePluginsOverview> {
    let allowed = engine.settings()?.mumble_plugins_allowed;
    let plugins = manager(&engine)?.list().await?;
    Ok(MumblePluginsOverview {
        allowed,
        disabled_for_run: run.disabled_for_run,
        plugins: plugins.into_iter().map(Into::into).collect(),
    })
}

/// Opens the system file picker for "Install from file" (FR-19.6) and inspects the chosen
/// `.mumble_plugin` bundle or library without running it; `null` when the user cancelled.
/// `title` and `filter_name` are the dialog's translated texts. Fails with `notAllowed` or
/// `disabledForRun` before any dialog opens, else as `mumble_plugins_inspect`.
#[tauri::command]
pub async fn mumble_plugins_pick(
    window: WebviewWindow,
    engine: State<'_, Engine>,
    run: State<'_, MumblePluginsRun>,
    title: String,
    filter_name: String,
) -> ApiResult<Option<MumblePluginInstallCandidate>> {
    let manager = pick_allowed(&engine, &run)?;
    let extensions = [BUNDLE_EXTENSION, std::env::consts::DLL_EXTENSION];
    let path = file_dialog::pick_file(&window, &title, &filter_name, &extensions).await?;
    inspect_picked(&manager, path).await
}

/// The manager, when "Install from file…" may open its dialog at all.
fn pick_allowed(engine: &Engine, run: &MumblePluginsRun) -> ApiResult<MumblePluginManager> {
    let manager = manager(engine)?;
    if run.disabled_for_run {
        return Err(MumblePluginFailure::DisabledForRun.into());
    }
    if !manager.allowed() {
        return Err(MumblePluginFailure::NotAllowed.into());
    }
    Ok(manager)
}

/// The file the dialog answered with, inspected without running it (`None`: cancelled).
async fn inspect_picked(
    manager: &MumblePluginManager,
    path: Option<std::path::PathBuf>,
) -> ApiResult<Option<MumblePluginInstallCandidate>> {
    let Some(path) = path else {
        return Ok(None);
    };
    Ok(Some(manager.inspect(&path).await?.into()))
}

/// Inspects a file the user just dropped onto the window (once per drop) without running it,
/// for the consent dialog. Fails with the reason code `notDropped` for any other path, and
/// with the reason why the file is refused: `unsupportedFile`, `notAMumblePlugin`,
/// `noVersionForThisComputer`, `invalidId`, `fileTooLarge` or one of the `bundle…` codes.
#[tauri::command]
pub async fn mumble_plugins_inspect(
    engine: State<'_, Engine>,
    dropped: State<'_, DroppedFiles>,
    path: String,
) -> ApiResult<MumblePluginInstallCandidate> {
    let path = PathBuf::from(path);
    if !dropped.take(&path, Instant::now()) {
        return Err(MumblePluginFailure::NotDropped.into());
    }
    Ok(manager(&engine)?.inspect(&path).await?.into())
}

/// Reads the installed file of a plugin in the state `changed` again (FR-19.52). The result
/// goes through the same consent dialog as an install; `mumble_plugins_install` then approves
/// the new fingerprint.
#[tauri::command]
pub async fn mumble_plugins_approve_changed(
    engine: State<'_, Engine>,
    id: String,
) -> ApiResult<MumblePluginInstallCandidate> {
    Ok(manager(&engine)?.approve_changed(&id).await?.into())
}

/// Installs the inspected file the user approved in the consent dialog and returns the
/// plugin's id. The plugin is off afterwards (FR-19.15), unless it replaces an installed one
/// and the user chose `keep_settings` (FR-19.56): then its switch and permission switches stay,
/// except those for abilities the replaced file did not have.
#[tauri::command]
pub async fn mumble_plugins_install(
    engine: State<'_, Engine>,
    token: String,
    keep_settings: bool,
) -> ApiResult<String> {
    Ok(manager(&engine)?.install(&token, keep_settings).await?)
}

/// Turns one permission switch of a plugin on or off, also while it runs (spec 19, section 3).
#[tauri::command]
pub async fn mumble_plugins_set_permission(
    engine: State<'_, Engine>,
    id: String,
    permission: MumblePluginPermissionKind,
    on: bool,
) -> ApiResult<()> {
    Ok(manager(&engine)?
        .set_permission(&id, permission.into(), on)
        .await?)
}

/// Switches the OS sandbox of a plugin on or off (#981). A running plugin starts again.
#[tauri::command]
pub async fn mumble_plugins_set_sandbox(
    engine: State<'_, Engine>,
    id: String,
    on: bool,
) -> ApiResult<()> {
    Ok(manager(&engine)?.set_sandbox(&id, on).await?)
}

/// A key of the main window was pressed or released outside its text fields (FR-19.104 …
/// FR-19.106); `key` is the web's key name. Goes to the running plugins with "Keyboard" on and
/// never waits for a plugin. The key is never logged (FR-19.110).
#[tauri::command]
pub async fn mumble_plugins_key_event(
    engine: State<'_, Engine>,
    key: String,
    pressed: bool,
) -> ApiResult<()> {
    // Async so the main thread never waits for the manager's lock.
    if let Some(manager) = engine.mumble_plugins() {
        manager.window_key_event(&key, pressed);
    }
    Ok(())
}

/// Forgets an inspected file the user declined.
#[tauri::command]
pub fn mumble_plugins_cancel(engine: State<'_, Engine>, token: String) -> ApiResult<()> {
    manager(&engine)?.cancel(&token);
    Ok(())
}

/// Stops the plugin and deletes its file, approval and switches (FR-19.16).
#[tauri::command]
pub async fn mumble_plugins_remove(engine: State<'_, Engine>, id: String) -> ApiResult<()> {
    Ok(manager(&engine)?.remove(&id).await?)
}

/// The switch of one plugin. Turning it on returns once its start was tried; how that went
/// shows in the plugin's `status` (`mumble-plugins://changed`).
#[tauri::command]
pub async fn mumble_plugins_set_enabled(
    engine: State<'_, Engine>,
    id: String,
    enabled: bool,
) -> ApiResult<()> {
    Ok(manager(&engine)?.set_enabled(&id, enabled).await?)
}

/// Tells the Mumble plugins which server the window shows: it is their "active server
/// connection" (FR-19.34). `null`, or a server that is not connected, lets the server
/// connected for the longest time stand in.
#[tauri::command]
pub fn mumble_plugins_select_server(engine: State<'_, Engine>, server_id: Option<ServerId>) {
    engine.mumble_plugins_select_server(server_id.map(to_engine_server_id));
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_FAILURES: [MumblePluginFailure; 20] = [
        MumblePluginFailure::NotAllowed,
        MumblePluginFailure::DisabledForRun,
        MumblePluginFailure::Unavailable,
        MumblePluginFailure::UnknownPlugin,
        MumblePluginFailure::UnknownToken,
        MumblePluginFailure::NotDropped,
        MumblePluginFailure::UnsupportedFile,
        MumblePluginFailure::FileTooLarge,
        MumblePluginFailure::NotAMumblePlugin,
        MumblePluginFailure::NoVersionForThisComputer,
        MumblePluginFailure::InvalidId,
        MumblePluginFailure::BundleUnreadable,
        MumblePluginFailure::BundleTooLarge,
        MumblePluginFailure::BundleTooManyEntries,
        MumblePluginFailure::BundleUnsafePath,
        MumblePluginFailure::BundleLink,
        MumblePluginFailure::BundleUnpackedTooLarge,
        MumblePluginFailure::BundleManifest,
        MumblePluginFailure::Io,
        MumblePluginFailure::Internal,
    ];

    fn abilities() -> MumblePluginAbilities {
        MumblePluginAbilities {
            audio: true,
            keyboard: false,
            positional: true,
            plugin_messages: false,
            self_reported_updates: true,
        }
    }

    #[test]
    fn recognises_the_switch_for_a_run_without_mumble_plugins() {
        assert!(no_mumble_plugins(["mumcord", NO_MUMBLE_PLUGINS_FLAG]));
        assert!(no_mumble_plugins([
            "mumcord",
            "--autostart",
            "--no-mumble-plugins",
            "mumble://host"
        ]));
        assert!(!no_mumble_plugins(["mumcord"]));
        assert!(!no_mumble_plugins(["mumcord", "--autostart"]));
        assert!(!no_mumble_plugins(["mumcord", "--no-mumble-plugins=0"]));
        assert!(!no_mumble_plugins([
            "mumcord",
            "mumble://host/--no-mumble-plugins"
        ]));
    }

    #[test]
    fn the_switch_is_no_autostart_flag() {
        // A second launch hands its arguments to the running Mumcord, which looks only for
        // the autostart flag and links: this switch must read as neither.
        assert!(!crate::autostart::launched_at_login([
            NO_MUMBLE_PLUGINS_FLAG
        ]));
        assert!(NO_MUMBLE_PLUGINS_FLAG.parse::<tauri::Url>().is_err());
    }

    #[test]
    fn the_reason_code_is_the_name_in_the_bindings() {
        for failure in ALL_FAILURES {
            assert_eq!(
                serde_json::to_value(failure).expect("serializes"),
                serde_json::Value::String(failure.code().to_owned())
            );
            let error = ApiError::from(failure);
            assert_eq!(error.code, ErrorCode::MumblePlugin);
            assert_eq!(error.message, failure.code());
        }
    }

    #[test]
    fn manager_refusals_become_reason_codes() {
        let cases = [
            (MumblePluginError::NotAllowed, "notAllowed"),
            (MumblePluginError::DisabledForRun, "disabledForRun"),
            (MumblePluginError::UnknownPlugin, "unknownPlugin"),
            (MumblePluginError::UnknownToken, "unknownToken"),
            (MumblePluginError::Internal("boom".into()), "internal"),
        ];
        for (error, code) in cases {
            let api = ApiError::from(error);
            assert_eq!(
                (api.code, api.message.as_str()),
                (ErrorCode::MumblePlugin, code)
            );
        }
    }

    #[test]
    fn refused_files_become_reason_codes() {
        let cases = [
            (
                MumblePluginFileError::Io(std::io::Error::other("disk")),
                "io",
            ),
            (MumblePluginFileError::UnsupportedFile, "unsupportedFile"),
            (MumblePluginFileError::FileTooLarge, "fileTooLarge"),
            (MumblePluginFileError::BundleUnreadable, "bundleUnreadable"),
            (MumblePluginFileError::BundleTooLarge, "bundleTooLarge"),
            (
                MumblePluginFileError::BundleTooManyEntries,
                "bundleTooManyEntries",
            ),
            (MumblePluginFileError::BundleUnsafePath, "bundleUnsafePath"),
            (MumblePluginFileError::BundleLink, "bundleLink"),
            (
                MumblePluginFileError::BundleUnpackedTooLarge,
                "bundleUnpackedTooLarge",
            ),
            (
                MumblePluginFileError::BundleManifest("no name"),
                "bundleManifest",
            ),
            (
                MumblePluginFileError::NoVersionForThisComputer,
                "noVersionForThisComputer",
            ),
            (MumblePluginFileError::NotAMumblePlugin, "notAMumblePlugin"),
            (MumblePluginFileError::InvalidId, "invalidId"),
            (MumblePluginFileError::InvalidFingerprint, "internal"),
        ];
        for (error, code) in cases {
            let api = ApiError::from(MumblePluginError::File(error));
            assert_eq!(
                (api.code, api.message.as_str()),
                (ErrorCode::MumblePlugin, code)
            );
        }
    }

    #[test]
    fn the_reason_code_carries_no_detail_of_the_failure() {
        let api = ApiError::from(MumblePluginError::Internal("secret detail".into()));
        assert_eq!(api.message, "internal");
    }

    #[test]
    fn an_installed_plugin_keeps_its_untrusted_texts_as_they_are() {
        let view = MumblePluginView {
            id: "afkmover".into(),
            reported_name: Some("<b>AFK</b> mover".into()),
            bundle_name: Some("AFK mover".into()),
            reported_version: Some("1.2.0".into()),
            bundle_version: None,
            author: Some("<script>".into()),
            description: Some("[link](https://example.org)".into()),
            api_version: Some("1.2.0".into()),
            file_name: "libafkmover.so".into(),
            size: 48_128,
            sha256: "ab".repeat(32),
            abilities: Some(abilities()),
            state: MumblePluginState::StoppedAfterCrash,
            enabled: false,
            permissions: mumcord_engine::mumble_plugins::MumblePluginPermissions {
                act: true,
                keyboard: true,
                audio: true,
                ..Default::default()
            },
            audio_confirmed: true,
            audio_too_slow: false,
            delivering_positions: false,
            update_url: Some("https://example.org/<b>new</b>".into()),
            sandbox: true,
            sandbox_limits: MumblePluginSandboxLimits {
                files: MumblePluginFileLimit::ChangesBlocked,
                network: true,
                programs: true,
                note: Some(MumblePluginSandboxNote::NoLandlock),
            },
        };
        let plugin = MumblePlugin::from(view);
        assert!(plugin.permissions.act && plugin.permissions.keyboard);
        assert!(!plugin.permissions.messages && !plugin.permissions.positional);
        assert!(plugin.permissions.audio && plugin.audio_confirmed && !plugin.audio_too_slow);
        assert!(plugin.sandbox);
        assert_eq!(
            plugin.sandbox_limits,
            MumblePluginSandboxInfo {
                files: MumblePluginFileAccess::ChangesBlocked,
                network: true,
                programs: true,
                reason: Some(MumblePluginSandboxReason::NoLandlock),
            }
        );
        assert_eq!(
            plugin.update_url.as_deref(),
            Some("https://example.org/<b>new</b>")
        );
        assert_eq!(plugin.id, "afkmover");
        assert_eq!(plugin.reported_name.as_deref(), Some("<b>AFK</b> mover"));
        assert_eq!(plugin.author.as_deref(), Some("<script>"));
        assert_eq!(
            plugin.description.as_deref(),
            Some("[link](https://example.org)")
        );
        assert_eq!(plugin.size, 48_128);
        assert_eq!(plugin.sha256.len(), 64);
        assert_eq!(plugin.status, MumblePluginStatus::StoppedAfterCrash);
        let abilities = plugin.abilities.expect("abilities");
        assert!(abilities.audio && abilities.positional && abilities.self_reported_updates);
        assert!(!abilities.keyboard && !abilities.plugin_messages);
    }

    #[test]
    fn every_state_has_a_status() {
        let cases = [
            (MumblePluginState::Off, MumblePluginStatus::Off),
            (MumblePluginState::Starting, MumblePluginStatus::Starting),
            (MumblePluginState::Running, MumblePluginStatus::Running),
            (
                MumblePluginState::Incompatible,
                MumblePluginStatus::Incompatible,
            ),
            (
                MumblePluginState::CannotLoad,
                MumblePluginStatus::CannotLoad,
            ),
            (
                MumblePluginState::StoppedAfterCrash,
                MumblePluginStatus::StoppedAfterCrash,
            ),
            (
                MumblePluginState::NotResponding,
                MumblePluginStatus::NotResponding,
            ),
            (MumblePluginState::Changed, MumblePluginStatus::Changed),
        ];
        for (state, status) in cases {
            assert_eq!(MumblePluginStatus::from(state), status);
        }
    }

    #[test]
    fn a_candidate_names_the_plugin_it_replaces() {
        let candidate = MumblePluginInstallCandidate::from(MumblePluginCandidate {
            token: "t1".into(),
            id: "radio".into(),
            display_name: "Radio sim".into(),
            file_name: "radio.mumble_plugin".into(),
            bundle_version: Some("0.9.2".into()),
            size: u64::MAX,
            sha256: "cd".repeat(32),
            abilities: abilities(),
            installed: Some(InstalledMumblePlugin {
                version: Some("0.9.1".into()),
                sha256: "ef".repeat(32),
            }),
        });
        assert_eq!(candidate.token, "t1");
        assert_eq!(candidate.display_name, "Radio sim");
        assert_eq!(candidate.size, u32::MAX, "a hostile size is clamped");
        let replaces = candidate.replaces.expect("replaces");
        assert_eq!(replaces.version.as_deref(), Some("0.9.1"));
        assert_eq!(replaces.sha256, "ef".repeat(32));
    }

    #[test]
    fn sandbox_limits_and_permission_switches_keep_their_meaning() {
        let info = MumblePluginSandboxInfo::from(MumblePluginSandboxLimits {
            files: MumblePluginFileLimit::ChangesBlocked,
            network: true,
            programs: false,
            note: Some(MumblePluginSandboxNote::GameMemory),
        });
        assert_eq!(info.files, MumblePluginFileAccess::ChangesBlocked);
        assert!(info.network && !info.programs);
        assert_eq!(info.reason, Some(MumblePluginSandboxReason::GameMemory));
        let files: Vec<MumblePluginFileAccess> =
            [MumblePluginFileLimit::Blocked, MumblePluginFileLimit::Open]
                .into_iter()
                .map(|files| {
                    MumblePluginSandboxInfo::from(MumblePluginSandboxLimits {
                        files,
                        network: false,
                        programs: false,
                        note: None,
                    })
                    .files
                })
                .collect();
        assert_eq!(
            files,
            [
                MumblePluginFileAccess::Blocked,
                MumblePluginFileAccess::Open
            ]
        );
        for (note, reason) in [
            (
                MumblePluginSandboxNote::NoLandlock,
                MumblePluginSandboxReason::NoLandlock,
            ),
            (
                MumblePluginSandboxNote::Unsupported,
                MumblePluginSandboxReason::Unsupported,
            ),
        ] {
            let info = MumblePluginSandboxInfo::from(MumblePluginSandboxLimits {
                files: MumblePluginFileLimit::Open,
                network: false,
                programs: false,
                note: Some(note),
            });
            assert_eq!(info.reason, Some(reason));
        }
        let permissions: Vec<MumblePluginPermission> = [
            MumblePluginPermissionKind::Act,
            MumblePluginPermissionKind::Messages,
            MumblePluginPermissionKind::Keyboard,
            MumblePluginPermissionKind::Positional,
            MumblePluginPermissionKind::Audio,
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        assert_eq!(
            permissions,
            [
                MumblePluginPermission::Act,
                MumblePluginPermission::Messages,
                MumblePluginPermission::Keyboard,
                MumblePluginPermission::Positional,
                MumblePluginPermission::Audio,
            ]
        );
    }

    fn reason(error: ApiError) -> String {
        assert_eq!(error.code, ErrorCode::MumblePlugin);
        error.message
    }

    #[test]
    fn every_request_is_unavailable_before_the_plugins_are_open() {
        let t = crate::test_support::TestApp::new();
        t.app.manage(MumblePluginsRun {
            disabled_for_run: false,
        });
        let unavailable = [
            t.block_on(mumble_plugins_list(
                t.engine(),
                t.app.state::<MumblePluginsRun>(),
            ))
            .expect_err("list"),
            t.block_on(mumble_plugins_approve_changed(t.engine(), "x".into()))
                .expect_err("approve"),
            t.block_on(mumble_plugins_install(t.engine(), "t".into(), false))
                .expect_err("install"),
            mumble_plugins_cancel(t.engine(), "t".into()).expect_err("cancel"),
        ];
        for error in unavailable {
            assert_eq!(reason(error), "unavailable");
        }
        // Keys and the shown server go nowhere while nothing runs.
        t.block_on(mumble_plugins_key_event(t.engine(), "a".into(), true))
            .expect("key");
        mumble_plugins_select_server(t.engine(), Some(1));
        assert!(installed_ids(&t.engine()).is_empty());
    }

    #[test]
    fn a_run_without_mumble_plugins_refuses_changes_once_open() {
        let t = crate::test_support::TestApp::new();
        t.block_on(t.engine().open_mumble_plugins(true))
            .expect("open");
        t.app.manage(MumblePluginsRun {
            disabled_for_run: true,
        });
        t.app.manage(DroppedFiles::default());
        let overview = t
            .block_on(mumble_plugins_list(
                t.engine(),
                t.app.state::<MumblePluginsRun>(),
            ))
            .expect("list");
        assert!(overview.disabled_for_run);
        assert!(overview.plugins.is_empty());

        let not_dropped = t
            .block_on(mumble_plugins_inspect(
                t.engine(),
                t.app.state::<DroppedFiles>(),
                "/tmp/never-dropped.mumble_plugin".into(),
            ))
            .expect_err("inspect");
        assert_eq!(reason(not_dropped), "notDropped");

        // This run was started without Mumble plugins: nothing may be switched on, checked
        // or installed.
        let gated = [
            t.block_on(mumble_plugins_set_enabled(t.engine(), "x".into(), true))
                .expect_err("enable"),
            t.block_on(mumble_plugins_approve_changed(t.engine(), "x".into()))
                .expect_err("approve"),
            t.block_on(mumble_plugins_install(t.engine(), "t".into(), true))
                .expect_err("install"),
        ];
        for error in gated {
            assert_eq!(reason(error), "disabledForRun");
        }
        let unknown_plugin = [
            t.block_on(mumble_plugins_set_permission(
                t.engine(),
                "x".into(),
                MumblePluginPermissionKind::Audio,
                true,
            ))
            .expect_err("permission"),
            t.block_on(mumble_plugins_set_sandbox(t.engine(), "x".into(), false))
                .expect_err("sandbox"),
        ];
        for error in unknown_plugin {
            assert_eq!(reason(error), "unknownPlugin");
        }
        mumble_plugins_cancel(t.engine(), "t".into()).expect("cancel");
        // Removing what is not installed leaves nothing behind either.
        t.block_on(mumble_plugins_remove(t.engine(), "x".into()))
            .expect("remove");
        t.block_on(mumble_plugins_key_event(t.engine(), "a".into(), false))
            .expect("key");

        let mut managed = vec!["gone".to_owned()];
        t.block_on(release_or_claim_game_plugins(&t.engine(), &mut managed));
        assert!(
            managed.is_empty(),
            "the removed plugin is no longer managed"
        );
    }

    #[test]
    fn install_from_file_opens_its_dialog_only_when_plugins_may_run() {
        let t = crate::test_support::TestApp::new();
        let run = |disabled_for_run| MumblePluginsRun { disabled_for_run };
        let refused =
            |run: &MumblePluginsRun| reason(pick_allowed(&t.engine(), run).err().expect("refused"));
        assert_eq!(refused(&run(false)), "unavailable");

        t.block_on(t.engine().open_mumble_plugins(false))
            .expect("open");
        let opened = manager(&t.engine()).expect("open");
        t.block_on(opened.set_allowed(false));
        assert_eq!(refused(&run(true)), "disabledForRun");
        assert_eq!(refused(&run(false)), "notAllowed");

        t.block_on(opened.set_allowed(true));
        let manager = pick_allowed(&t.engine(), &run(false)).expect("allowed");
        assert_eq!(
            t.block_on(inspect_picked(&manager, None))
                .expect("cancelled"),
            None
        );
        let dir = tempfile::tempdir().expect("dir");
        let text = dir.path().join("notes.txt");
        std::fs::write(&text, "no plugin").expect("write");
        let error = t
            .block_on(inspect_picked(&manager, Some(text)))
            .expect_err("not a plugin");
        assert_eq!(reason(error), "unsupportedFile");
    }
}
