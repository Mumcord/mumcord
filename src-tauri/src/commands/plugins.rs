//! Plugin commands (spec 06, §8): thin wrappers around the plugin service. The UI never talks
//! to plugins or the network itself.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine as _;
use mumcord_engine::Engine;
use mumcord_engine::store::PluginVisibility;
use mumcord_plugins::Incompatibility;
use mumcord_plugins::api::page_theme::PageTheme;
use mumcord_plugins::i18n::PurposeTexts;
use mumcord_plugins::manifest::Visibility as ManifestVisibility;
use mumcord_plugins::package::Package;
use mumcord_plugins::registry::Download;
use mumcord_plugins::registry::{
    Choice, Client, Freshness, Index, IndexPlugin, MAX_ICON_BYTES, MAX_SCREENSHOT_BYTES,
    OFFLINE_TEXT, UrlPolicy, fetch_official, official_base,
};
use mumcord_plugins::score::Scored;
use mumcord_plugins::service::{
    Approval, CommandOutcome, InstallCheck, InstallRequest, InstallStage, PeerInfo, PluginInfo,
    PluginService, ScoreFrom, ServiceError, ServiceEvent, Status, StoredLine, UiInput, fetch,
    load_repository, manifest_purposes,
};
use mumcord_plugins::verify::verify_package;
use mumcord_plugins::version::{Release, needs_mumcord_text};
use mumcord_plugins::wit::events::{ActionSource, ActionValue};
use mumcord_plugins::wit::theme::Mode;
use mumcord_plugins::{Level, Manifest, Source};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime, State};

use super::plugin_safety::{
    PluginInstallCheck, PluginNetworkDay, PluginScoreSource, PluginScored, PluginUpdateHold,
    PluginUpdateReview, PluginWebsite, PluginWebsites,
};
use super::types::{
    ApiError, ApiResult, ChannelId, ErrorCode, ServerId, SessionId, to_engine_server_id,
};
use crate::plugins::ui::{
    ActionKind, AppMenuItem, FrameMuteStore, PluginFrameMute, PluginFrameMuteState,
    PluginPanelVisibility, PluginSlot, PluginUi, PluginUiChange, PluginWebviewPlace,
    StageActivityView, StageJoinError,
};
use crate::plugins::{self, Plugins, PluginsChanged, PreparedInstall, RepoIndex};
use tauri_specta::Event as _;

/// Who sees that the user has a plugin (FR-6.35).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PluginVisibilityChoice {
    Everyone,
    Friends,
    Nobody,
}

impl From<PluginVisibility> for PluginVisibilityChoice {
    fn from(v: PluginVisibility) -> Self {
        match v {
            PluginVisibility::Everyone => Self::Everyone,
            PluginVisibility::Friends => Self::Friends,
            PluginVisibility::Nobody => Self::Nobody,
        }
    }
}

impl From<PluginVisibilityChoice> for PluginVisibility {
    fn from(v: PluginVisibilityChoice) -> Self {
        match v {
            PluginVisibilityChoice::Everyone => Self::Everyone,
            PluginVisibilityChoice::Friends => Self::Friends,
            PluginVisibilityChoice::Nobody => Self::Nobody,
        }
    }
}

/// Where an installed plugin came from.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PluginSourceInfo {
    Official,
    Repo {
        repository_id: u32,
        /// Shown as "Unofficial · <name>"; empty when the repository was removed.
        name: String,
    },
    /// "Developer plugin", loaded from `folder`.
    Dev {
        folder: String,
    },
}

/// Where a plugin is in its life.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PluginStatus {
    Running,
    /// Off; see `disabledReason`.
    Off,
    /// Crashed; starts again by itself.
    BackingOff {
        error: String,
    },
    /// "Turned off after repeated crashes".
    AutoOff {
        error: String,
    },
    /// "Turn off all plugins" is on.
    AllOff,
    /// Started with `--no-plugins`.
    NoPlugins,
    /// The installed files could not be loaded.
    NotLoaded {
        error: String,
    },
}

impl From<Status> for PluginStatus {
    fn from(s: Status) -> Self {
        match s {
            Status::Running => Self::Running,
            Status::Off => Self::Off,
            Status::BackingOff { error } => Self::BackingOff { error },
            Status::AutoOff { error } => Self::AutoOff { error },
            Status::AllOff => Self::AllOff,
            Status::NoPlugins => Self::NoPlugins,
            Status::NotLoaded { error } => Self::NotLoaded { error },
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PluginOptionalPermission {
    pub id: String,
    /// Preselected in the install prompt.
    pub suggested: bool,
}

/// One installed plugin.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPlugin {
    pub id: String,
    /// Empty when the plugin could not be loaded.
    pub name: String,
    pub version: String,
    pub source: PluginSourceInfo,
    pub status: PluginStatus,
    /// Whether the user wants it on.
    pub enabled: bool,
    /// `crashes`, `revoked`, `tampered`, `user` or `permission`.
    pub disabled_reason: Option<String>,
    pub required: Vec<String>,
    pub optional: Vec<PluginOptionalPermission>,
    pub granted: Vec<String>,
    pub visibility: PluginVisibilityChoice,
    pub pinned: bool,
    pub notifications: bool,
    /// Unix milliseconds.
    pub installed_at: f64,
    /// This plugin's badge is the one shown next to names.
    pub badge: bool,
    /// The reason from Mumcord's revocation list for the installed version, in the UI language.
    /// With `disabledReason` `revoked` the plugin was turned off; otherwise it is a warning.
    pub revocation: Option<String>,
    /// The manifest icon (a path under `assets/`, loaded with `plugin_asset`).
    pub icon: Option<String>,
    /// The manifest's one-line description (empty when the plugin could not be loaded).
    pub description: String,
    /// The manifest's authors.
    pub authors: Vec<String>,
    /// What the plugin's chat patterns recognise, in the app language (shown with
    /// `chat.patterns`). Plugin text: plain, untrusted.
    pub chat_patterns: Vec<String>,
    /// Optional permissions an update added and the user has not answered yet; they are off.
    /// Answering means `plugin_set_permissions` (which clears this).
    pub offered: Vec<String>,
    /// How many Apps-menu items the plugin declares (Details → Places).
    pub app_menu_items: u32,
    /// Size in bytes of the plugin's web pages (its `web/` files); `None` when it has none.
    pub web_size: Option<f64>,
}

/// The name of a third-party repository; empty when it was removed.
fn repository_name(repositories: &[(i64, String)], id: i64) -> String {
    repositories
        .iter()
        .find(|(repo, _)| *repo == id)
        .map(|(_, name)| name.clone())
        .unwrap_or_default()
}

impl InstalledPlugin {
    /// `repositories` maps repository ids to names for the "Unofficial · <name>" label.
    fn new(p: PluginInfo, repositories: &[(i64, String)]) -> Self {
        let source = match (p.source, p.developer_folder) {
            (Source::Dev, folder) => PluginSourceInfo::Dev {
                folder: folder.map(|f| f.display().to_string()).unwrap_or_default(),
            },
            (Source::Repo { repository_id }, _) => PluginSourceInfo::Repo {
                repository_id: u32::try_from(repository_id).unwrap_or(u32::MAX),
                name: repository_name(repositories, repository_id),
            },
            (Source::Official, _) => PluginSourceInfo::Official,
        };
        Self {
            id: p.id,
            name: p.name,
            version: p.version,
            source,
            status: p.status.into(),
            enabled: p.enabled,
            disabled_reason: p.disabled_reason,
            required: p.required,
            optional: p
                .optional
                .into_iter()
                .map(|o| PluginOptionalPermission {
                    id: o.id,
                    suggested: o.suggested,
                })
                .collect(),
            granted: p.granted,
            visibility: p.visibility.into(),
            pinned: p.pinned,
            notifications: p.notifications,
            installed_at: p.installed_at as f64,
            badge: p.badge,
            revocation: p.revocation.map(|r| r.reason),
            icon: p.icon,
            description: p.description,
            chat_patterns: p.chat_patterns,
            authors: p.authors,
            offered: p.offered,
            app_menu_items: p.app_menu_items,
            web_size: p.web_size.map(|bytes| bytes as f64),
        }
    }
}

/// Settings → Plugins.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PluginsOverview {
    /// Started with `--no-plugins`: show the banner.
    pub no_plugins: bool,
    /// "Turn off all plugins" is on.
    pub all_off: bool,
    pub plugins: Vec<InstalledPlugin>,
    /// Plugins refused at their first load in this run, which have no stored record (FR-9.90).
    pub refused: Vec<RefusedPlugin>,
}

/// A plugin refused before it was stored, as Diagnostics lists it. Carries only the id or folder
/// name, the fixed reason and the time, never the plugin's own text.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct RefusedPlugin {
    /// The plugin id, or the folder name of a developer plugin.
    pub name: String,
    pub issue: PluginLoadIssue,
    /// When it was refused, in milliseconds since 1970.
    pub at_millis: f64,
}

/// How fresh the store's plugin list is.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum IndexFreshness {
    Fresh,
    NotModified,
    /// The last known list (`notice` says so).
    Offline,
    /// A new list failed a check; the last known one is shown.
    Rejected,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct IndexScreenshot {
    pub url: String,
    pub alt: String,
}

/// Which list a store plugin comes from.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum IndexSource {
    Official,
    /// "Unofficial · <name>" (FR-6.61).
    Repo {
        repository_id: u32,
        name: String,
    },
}

/// One plugin of the store (official or a repository), texts in the asked language (English fallback).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct IndexedPlugin {
    pub id: String,
    pub source: IndexSource,
    pub name: String,
    pub summary: String,
    pub description_md_url: Option<String>,
    pub icon: Option<String>,
    pub screenshots: Vec<IndexScreenshot>,
    pub categories: Vec<String>,
    pub authors: Vec<String>,
    pub reviewed: bool,
    /// Where the source code lives.
    pub source_url: Option<String>,
    /// SPDX licence expression.
    pub license: Option<String>,
    /// Lowest Mumcord version the plugin needs.
    pub min_mumcord: Option<String>,
    /// Day the maintainers reviewed it (`YYYY-MM-DD`).
    pub reviewed_on: Option<String>,
    /// Day it was added to the index (`YYYY-MM-DD`).
    pub added_on: Option<String>,
    /// Fingerprint (minisign key id) of the key the plugin's packages are signed with.
    pub signing_key: Option<String>,
    pub updated: String,
    /// The latest version.
    pub version: String,
    /// Package size in bytes.
    pub size: f64,
    /// Every permission (required and optional) the version may ask for.
    pub permissions: Vec<String>,
    /// FR-9.18: set (e.g. "0.8.0") when no version of the plugin runs on this Mumcord yet.
    /// The card says "Needs Mumcord 0.8.0 or newer" and Install is disabled.
    pub needs_mumcord: Option<String>,
    /// The websites the shown version declares (`net.origins`); plain, untrusted text.
    pub origins: Vec<String>,
}

impl IndexedPlugin {
    /// `None` for a plugin built for an API this Mumcord does not know: it is not listed
    /// (FR-9.16). One that needs a newer Mumcord is listed with its newest version.
    fn new(p: &IndexPlugin, source: IndexSource, language: &str) -> Option<Self> {
        let mut needs_mumcord = None;
        let latest = match p.choose(&crate::plugins::app_version()) {
            Choice::Runnable(version) => version,
            Choice::NeedsMumcord(release) => {
                needs_mumcord = Some(release.to_string());
                p.latest()
            }
            Choice::Unsupported => return None,
        };
        let alt = |texts: &std::collections::BTreeMap<String, String>| {
            texts
                .get(language)
                .or_else(|| texts.get("en"))
                .cloned()
                .unwrap_or_default()
        };
        Some(Self {
            id: p.id.clone(),
            source,
            name: p.name(language).to_owned(),
            summary: p.summary(language).to_owned(),
            description_md_url: p.description_md_url.clone(),
            icon: p.icon.clone(),
            screenshots: p
                .screenshots
                .iter()
                .map(|s| IndexScreenshot {
                    url: s.url.clone(),
                    alt: alt(&s.alt),
                })
                .collect(),
            categories: p.categories.clone(),
            authors: p.authors.clone(),
            reviewed: p.reviewed,
            source_url: p.source_url.clone(),
            license: p.license.clone(),
            min_mumcord: p.min_mumcord.clone(),
            reviewed_on: p.reviewed_on.clone(),
            added_on: p.added_on.clone(),
            signing_key: p
                .author_keys
                .first()
                .and_then(|key| mumcord_plugins::registry::key_fingerprint(key)),
            updated: p.updated.clone(),
            version: latest.version.clone(),
            size: latest.size as f64,
            permissions: latest.permissions.clone(),
            needs_mumcord,
            origins: latest.origins.clone(),
        })
    }
}

/// The store's official plugin list.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PluginIndex {
    pub freshness: IndexFreshness,
    /// A user-facing text when the list is not fresh.
    pub notice: Option<String>,
    pub plugins: Vec<IndexedPlugin>,
}

/// The value of a `ui-action` as the UI sends it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PluginActionValue {
    None,
    Boolean {
        value: bool,
    },
    Number {
        value: f32,
    },
    /// Also the typed text of a password field (it goes into the secret, never to the plugin).
    Text {
        value: String,
    },
    /// A list row moved from `from` to `to`.
    Reorder {
        from: u32,
        to: u32,
    },
    /// The path the user picked in a file picker.
    File {
        path: String,
    },
}

/// A user input for a plugin's UI other than an action.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PluginUiInput {
    ProfileCardOpened {
        session: SessionId,
    },
    PanelVisibility {
        visibility: PluginPanelVisibility,
    },
    UserMenuRequested {
        session: SessionId,
    },
    DialogClosed,
    /// A bridge message from the plugin's page in `place` (≤ 16 KiB, 64 KiB from the stage,
    /// ≤ 60/s; dropped otherwise, or when that frame is not open).
    WebviewMessage {
        place: PluginWebviewPlace,
        text: String,
    },
    /// A genuine click or key press inside the plugin's page in `place` (FR-9.45), reported by
    /// the page's bootstrap with the frame's key, which the UI checked. Counts as a user gesture
    /// for the plugin; dropped when that frame is not open or the reports come too fast.
    WebviewGesture {
        place: PluginWebviewPlace,
    },
    /// The user closed the plugin's frame in `place` (its close button).
    SurfaceClosed {
        place: PluginWebviewPlace,
    },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PluginLogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PluginLogLine {
    pub level: PluginLogLevel,
    pub text: String,
}

/// Why a plugin was refused at load, as Diagnostics lists it (FR-9.90). Only fixed names, never
/// the plugin's own text.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PluginLoadIssue {
    /// A manifest field was used without the permission it needs.
    FieldWithoutPermission { field: String, permission: String },
    /// An Apps-menu label equal to a built-in one or starting with "Mumcord".
    RefusedAppMenuLabel,
}

impl From<mumcord_plugins::LoadIssue> for PluginLoadIssue {
    fn from(issue: mumcord_plugins::LoadIssue) -> Self {
        match issue {
            mumcord_plugins::LoadIssue::FieldWithoutPermission { field, permission } => {
                Self::FieldWithoutPermission {
                    field: field.to_owned(),
                    permission: permission.to_owned(),
                }
            }
            mumcord_plugins::LoadIssue::RefusedAppMenuLabel => Self::RefusedAppMenuLabel,
        }
    }
}

/// The Diagnostics section of a plugin (counts only, never payloads).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PluginDiagnostics {
    pub cpu_time_ms: f64,
    pub memory_bytes: f64,
    pub peak_memory_bytes: f64,
    pub dropped_events: f64,
    pub dropped_messages: f64,
    pub restarts: f64,
    pub messages_sent: f64,
    pub messages_rate_limited: f64,
    pub messages_expired: f64,
    pub messages_received: f64,
    pub incoming_rate_dropped: f64,
    pub incoming_invalid: f64,
    /// Times the window stopped answering while a frame of this plugin was open (FR-9.42).
    pub ui_freezes: f64,
    /// The plugin's web content is turned off after a freeze, until the user re-enables it.
    pub web_disabled: bool,
    /// Why the plugin was refused at load, when Diagnostics lists that reason.
    pub load_issue: Option<PluginLoadIssue>,
    /// The plugin's own log lines (in memory only).
    pub log: Vec<PluginLogLine>,
}

pub(super) fn plugins_of<R: Runtime>(app: &AppHandle<R>) -> ApiResult<Arc<Plugins>> {
    plugins::state(app)
}

pub(super) fn overview(service: &mut PluginService) -> Result<PluginsOverview, ServiceError> {
    Ok(PluginsOverview {
        no_plugins: service.no_plugins(),
        all_off: service.all_off()?,
        plugins: {
            let repositories = service.repository_names()?;
            service
                .list()?
                .into_iter()
                .map(|p| InstalledPlugin::new(p, &repositories))
                .collect()
        },
        refused: service
            .refused_plugins()
            .into_iter()
            .map(|r| RefusedPlugin {
                name: r.name,
                issue: r.issue.into(),
                at_millis: r.at_millis as f64,
            })
            .collect(),
    })
}

/// Every installed plugin, developer plugins included.
#[tauri::command]
pub async fn plugins_list(app: AppHandle) -> ApiResult<PluginsOverview> {
    plugins_of(&app)?.call(overview).await
}

/// Loads the official plugin list (cached copy when offline, FR-6.55) followed by the plugins of
/// every switched-on repository (FR-6.61, FR-6.74). A repository that cannot be loaded is left
/// out; one whose key changed is paused and its plugins turned off (FR-6.75).
#[tauri::command]
pub async fn plugins_index(
    app: AppHandle,
    engine: State<'_, Engine>,
    language: String,
) -> ApiResult<PluginIndex> {
    let plugins = plugins_of(&app)?;
    let settings = engine.settings()?;
    let client = registry_client(settings.developer_mode)?;
    let base = official_base(settings.plugins_mirror_url.as_deref()).map_err(registry_error)?;
    let cache = plugins.registry_cache().join("official");
    std::fs::create_dir_all(&cache).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
    let last_seen = u64::try_from(settings.plugins_last_official_sequence)
        .ok()
        .filter(|s| *s > 0);
    let loaded = fetch_official(
        &client,
        &cache,
        &base,
        last_seen,
        settings.plugin_registry_cache,
    )
    .await
    .map_err(registry_error)?;
    list_index(&plugins, &engine, &client, loaded, &language).await
}

/// How fresh the official list is, and the notice the store shows for it.
fn freshness_of(freshness: &Freshness) -> (IndexFreshness, Option<String>) {
    match freshness {
        Freshness::Fresh => (IndexFreshness::Fresh, None),
        Freshness::NotModified => (IndexFreshness::NotModified, None),
        Freshness::Offline => (IndexFreshness::Offline, Some(OFFLINE_TEXT.to_owned())),
        Freshness::Rejected(e) => (IndexFreshness::Rejected, Some(e.to_string())),
    }
}

/// Everything `plugins_index` does once the official list is loaded: remembers its sequence,
/// loads the switched-on repositories and lists the store cards.
pub(super) async fn list_index(
    plugins: &Arc<Plugins>,
    engine: &Engine,
    client: &Client,
    loaded: mumcord_plugins::registry::Loaded,
    language: &str,
) -> ApiResult<PluginIndex> {
    let settings = engine.settings()?;
    let (freshness, notice) = freshness_of(&loaded.freshness);
    if matches!(loaded.freshness, Freshness::Fresh) {
        let sequence = i64::try_from(loaded.index.sequence).unwrap_or(i64::MAX);
        if sequence > settings.plugins_last_official_sequence {
            let mut stored = engine.settings()?;
            stored.plugins_last_official_sequence = sequence;
            engine.update_settings(stored).await?;
        }
    }
    let noted = loaded.index.clone();
    plugins
        .call(move |service| service.note_index(Source::Official, &noted))
        .await?;
    let repositories = {
        let store = engine.store_handle();
        let store = store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        store
            .plugin_repositories()
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
    };
    let official_ids: BTreeSet<String> =
        loaded.index.plugins.iter().map(|p| p.id.clone()).collect();
    let is_official_id = |id: &str| official_ids.contains(id);
    let mut repo_indexes = Vec::new();
    for repository in repositories
        .iter()
        .filter(|r| r.enabled && r.paused_reason.is_none())
    {
        let index = load_repository(
            client,
            plugins.service(),
            plugins.registry_cache(),
            repository,
            &is_official_id,
            settings.plugin_registry_cache,
        )
        .await
        .map_err(plugins::service_error)?;
        if let Some(index) = index {
            repo_indexes.push(RepoIndex {
                repository_id: repository.id,
                name: repository.name.clone(),
                index,
            });
        }
    }
    let mut listed: Vec<IndexedPlugin> = loaded
        .index
        .plugins
        .iter()
        .filter_map(|p| IndexedPlugin::new(p, IndexSource::Official, language))
        .collect();
    listed.extend(
        repo_plugins(Some(&loaded.index), &repo_indexes)
            .into_iter()
            .filter_map(|(repo, p)| {
                let source = IndexSource::Repo {
                    repository_id: u32::try_from(repo.repository_id).unwrap_or(u32::MAX),
                    name: repo.name.clone(),
                };
                IndexedPlugin::new(p, source, language)
            }),
    );
    *plugins.index() = Some(loaded.index);
    *plugins.repo_indexes() = repo_indexes;
    Ok(PluginIndex {
        freshness,
        notice,
        plugins: listed,
    })
}

/// The repository plugins Browse lists: an id the official list has, or an older repository
/// already lists, is skipped, so official plugins are never shadowed (FR-6.76).
fn repo_plugins<'a>(
    official: Option<&Index>,
    repositories: &'a [RepoIndex],
) -> Vec<(&'a RepoIndex, &'a IndexPlugin)> {
    let mut seen: BTreeSet<&str> = official
        .map(|i| i.plugins.iter().map(|p| p.id.as_str()).collect())
        .unwrap_or_default();
    let mut listed = Vec::new();
    for repository in repositories {
        for plugin in &repository.index.plugins {
            if seen.insert(plugin.id.as_str()) {
                listed.push((repository, plugin));
            }
        }
    }
    listed
}

/// A plugin of the loaded store lists with the source it installs from.
fn find_indexed(plugins: &Plugins, id: &str) -> ApiResult<(Source, IndexPlugin)> {
    let index = plugins.index();
    if let Some(plugin) = index.as_ref().and_then(|i| i.plugin(id)) {
        return Ok((Source::Official, plugin.clone()));
    }
    let repositories = plugins.repo_indexes();
    repo_plugins(index.as_ref(), &repositories)
        .into_iter()
        .find(|(_, p)| p.id == id)
        .map(|(repo, p)| {
            let source = Source::Repo {
                repository_id: repo.repository_id,
            };
            (source, p.clone())
        })
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "plugin not in the list"))
}

/// What the install prompt shows, read from the verified package's manifest (the index only
/// lists every permission, not which are required).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PluginInstallOffer {
    pub id: String,
    pub version: String,
    pub authors: Vec<String>,
    pub required: Vec<String>,
    pub optional: Vec<PluginOptionalPermission>,
    /// Preselected in the visibility choice (shown when `peers.messages` is requested).
    pub default_visibility: PluginVisibilityChoice,
    /// What the plugin's chat patterns recognise, in the app language (shown with
    /// `chat.patterns`). Plugin text: plain, untrusted.
    pub chat_patterns: Vec<String>,
    /// The websites the package declares, each with its reason in the app language (the
    /// plugin's own text; the key itself when it has none). Plugin text: plain, untrusted.
    pub origins: Vec<PluginWebsite>,
    /// The score, the one confirmation box and the safety setting for this package, or the
    /// hard stop that refuses it (`refused`: no Install button, the other fields are empty).
    pub check: PluginInstallCheck,
}

/// Which store image of an index plugin to load.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PluginIndexImage {
    Icon,
    Screenshot { index: u32 },
}

fn refused(text: &str) -> ApiError {
    ApiError::new(ErrorCode::InvalidInput, text)
}

/// FR-9.17: why the index version `chosen` cannot run on this Mumcord, if it cannot.
fn refusal_of(
    plugin: &IndexPlugin,
    chosen: &mumcord_plugins::registry::IndexVersion,
) -> Option<String> {
    let here = Release::of(&crate::plugins::app_version());
    match plugin.required_release(chosen) {
        Some(required) if required <= here => None,
        Some(required) => Some(needs_mumcord_text(required)),
        None => Some(Incompatibility::NeedsNewerMumcord.to_string()),
    }
}

/// The source, latest version's index entry, download URL and size of a plugin in the loaded
/// lists.
fn indexed_latest(
    plugins: &Plugins,
    id: &str,
) -> ApiResult<(Source, mumcord_plugins::verify::IndexEntry, String, u64)> {
    let (source, plugin) = find_indexed(plugins, id)?;
    let chosen = match plugin.choose(&crate::plugins::app_version()) {
        Choice::Runnable(version) => version,
        Choice::NeedsMumcord(release) => return Err(refused(&needs_mumcord_text(release))),
        Choice::Unsupported => {
            return Err(refused(&Incompatibility::NeedsNewerMumcord.to_string()));
        }
    };
    Ok((
        source,
        plugin.entry(chosen),
        chosen.url.clone(),
        chosen.size,
    ))
}

/// The websites a manifest declares, each with its purpose resolved in `texts`.
fn websites(manifest: &Manifest, texts: &PurposeTexts) -> Vec<PluginWebsite> {
    manifest
        .net
        .iter()
        .flat_map(|net| net.origins.iter())
        .map(|o| PluginWebsite {
            origin: o.origin.clone(),
            purpose: texts.resolve(&o.purpose),
        })
        .collect()
}

fn package_websites(package: &Package, language: &str) -> Vec<PluginWebsite> {
    websites(
        &package.manifest,
        &PurposeTexts::from_package(package, language),
    )
}

fn install_offer(
    id: &str,
    manifest: &Manifest,
    chat_patterns: Vec<String>,
    origins: Vec<PluginWebsite>,
    check: PluginInstallCheck,
) -> PluginInstallOffer {
    PluginInstallOffer {
        id: id.to_owned(),
        version: manifest.version.to_string(),
        authors: manifest.authors.clone(),
        required: manifest.permissions.required.clone(),
        optional: manifest
            .permissions
            .optional
            .iter()
            .map(|o| PluginOptionalPermission {
                id: o.id.clone(),
                suggested: o.suggested,
            })
            .collect(),
        default_visibility: match manifest.messaging.default_visibility {
            Some(ManifestVisibility::Friends) => PluginVisibilityChoice::Friends,
            Some(ManifestVisibility::Nobody) => PluginVisibilityChoice::Nobody,
            Some(ManifestVisibility::Everyone) | None => PluginVisibilityChoice::Everyone,
        },
        chat_patterns,
        origins,
        check,
    }
}

/// The offer of a package that was refused before it could be read: only the hard stop.
fn refused_offer(id: &str, version: &str, check: PluginInstallCheck) -> PluginInstallOffer {
    PluginInstallOffer {
        id: id.to_owned(),
        version: version.to_owned(),
        authors: Vec::new(),
        required: Vec::new(),
        optional: Vec::new(),
        default_visibility: PluginVisibilityChoice::Everyone,
        chat_patterns: Vec::new(),
        origins: Vec::new(),
        check,
    }
}

/// Downloads and verifies the latest version of a store plugin (official or from a repository)
/// before the install prompt
/// opens, so the prompt can show the manifest's required and optional permissions. Nothing is
/// unpacked or run; `plugin_install` installs this package once the user agrees.
#[tauri::command]
pub async fn plugin_install_prepare(
    app: AppHandle,
    engine: State<'_, Engine>,
    id: String,
) -> ApiResult<PluginInstallOffer> {
    install_prepare(&plugins_of(&app)?, &engine, id).await
}

pub(super) async fn install_prepare(
    plugins: &Arc<Plugins>,
    engine: &Engine,
    id: String,
) -> ApiResult<PluginInstallOffer> {
    let (source, entry, url, size) = indexed_latest(plugins, &id)?;
    let client = registry_client(engine.settings()?.developer_mode)?;
    let (events, language) = plugins
        .call(|service| Ok((service.events(), service.language().to_owned())))
        .await?;
    let download = fetch(&client, &events, &id, &url, size)
        .await
        .map_err(plugins::service_error)?;
    let _ = events.send(ServiceEvent::InstallProgress {
        id: id.clone(),
        stage: InstallStage::Verifying,
    });
    let version = entry.version.clone();
    let checked = {
        let entry = entry.clone();
        plugins
            .call(move |service| {
                let check = service.install_check(source, &entry, &download)?;
                Ok((check, download))
            })
            .await?
    };
    let (check, download) = checked;
    let check = PluginInstallCheck::from(check);
    if matches!(check, PluginInstallCheck::Refused { .. }) {
        return Ok(refused_offer(&id, &version, check));
    }
    let (download, offer) = tauri::async_runtime::spawn_blocking(move || {
        let verified = verify_package(&download.bytes, &entry, &download.signature, source)
            .map_err(|e| plugins::service_error(e.into()))?;
        let package = &verified.package;
        let chat_patterns = mumcord_plugins::i18n::chat_pattern_descriptions(package, &language);
        let origins = package_websites(package, &language);
        let offer = install_offer(&entry.id, &package.manifest, chat_patterns, origins, check);
        Ok::<_, ApiError>((download, offer))
    })
    .await
    .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))??;
    *plugins.prepared() = Some(PreparedInstall {
        id,
        version: offer.version.clone(),
        download,
    });
    Ok(offer)
}

/// Loads a store image of a plugin in the loaded list as a data URL. It takes an index id, not
/// a URL, so the UI cannot use it to fetch anything else; SVG and oversized files are refused.
#[tauri::command]
pub async fn plugin_index_image(
    app: AppHandle,
    engine: State<'_, Engine>,
    id: String,
    image: PluginIndexImage,
) -> ApiResult<String> {
    index_image(&plugins_of(&app)?, &engine, id, image).await
}

async fn index_image(
    plugins: &Arc<Plugins>,
    engine: &Engine,
    id: String,
    image: PluginIndexImage,
) -> ApiResult<String> {
    let (_, plugin) = find_indexed(plugins, &id)?;
    let (url, max) = image_url(&plugin, image)
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "the plugin has no such image"))?;
    if let Some(cached) = plugins.cached_image(&url) {
        return Ok(cached);
    }
    let client = registry_client(engine.settings()?.developer_mode)?;
    let fetched = client
        .fetch_image(&url, max)
        .await
        .map_err(registry_error)?;
    let data_url = format!(
        "data:{};base64,{}",
        fetched.mime,
        base64::engine::general_purpose::STANDARD.encode(&fetched.bytes)
    );
    plugins.cache_image(&url, &data_url);
    Ok(data_url)
}

/// The URL and size cap of one store image.
fn image_url(plugin: &IndexPlugin, image: PluginIndexImage) -> Option<(String, usize)> {
    match image {
        PluginIndexImage::Icon => plugin.icon.clone().map(|url| (url, MAX_ICON_BYTES)),
        PluginIndexImage::Screenshot { index } => plugin
            .screenshots
            .get(usize::try_from(index).ok()?)
            .map(|s| (s.url.clone(), MAX_SCREENSHOT_BYTES)),
    }
}

/// Installs a plugin from the lists loaded by `plugins_index` (official or a repository) (latest version unless
/// `version` is given), with the optional permissions the user left on. `confirmed` is the tick
/// of the prompt's confirmation box (`check.gate.confirm` of the offer); without it a gated
/// plugin is refused, and "Don't allow high-risk plugins" refuses a High one even with it.
#[tauri::command]
pub async fn plugin_install(
    app: AppHandle,
    engine: State<'_, Engine>,
    id: String,
    version: Option<String>,
    optional: Vec<String>,
    visibility: PluginVisibilityChoice,
    confirmed: bool,
) -> ApiResult<()> {
    let plugins = plugins_of(&app)?;
    install(
        &plugins, &engine, id, version, optional, visibility, confirmed,
    )
    .await
}

pub(super) async fn install(
    plugins: &Arc<Plugins>,
    engine: &Engine,
    id: String,
    version: Option<String>,
    optional: Vec<String>,
    visibility: PluginVisibilityChoice,
    confirmed: bool,
) -> ApiResult<()> {
    let (source, entry, url, size) = {
        let (source, plugin) = find_indexed(plugins, &id)?;
        let chosen = match &version {
            Some(v) => plugin
                .version(v)
                .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "version not in the list"))?,
            None => match plugin.choose(&crate::plugins::app_version()) {
                Choice::Runnable(version) => version,
                Choice::NeedsMumcord(release) => {
                    return Err(refused(&needs_mumcord_text(release)));
                }
                Choice::Unsupported => {
                    return Err(refused(&Incompatibility::NeedsNewerMumcord.to_string()));
                }
            },
        };
        if let Some(text) = refusal_of(&plugin, chosen) {
            return Err(refused(&text));
        }
        (
            source,
            plugin.entry(chosen),
            chosen.url.clone(),
            chosen.size,
        )
    };
    // The package the install prompt already verified, unless it was for another version.
    let prepared = plugins
        .prepared()
        .take()
        .filter(|p| p.id == id && p.version == entry.version);
    let download = match prepared {
        Some(prepared) => prepared.download,
        None => {
            let client = registry_client(engine.settings()?.developer_mode)?;
            let events = plugins.call(|service| Ok(service.events())).await?;
            fetch(&client, &events, &id, &url, size)
                .await
                .map_err(plugins::service_error)?
        }
    };
    let request = InstallRequest {
        source,
        entry,
        optional,
        visibility: visibility.into(),
        confirmed,
    };
    plugins
        .call(move |service| service.install(&request, &download))
        .await
}

#[tauri::command]
pub async fn plugin_set_enabled(app: AppHandle, id: String, enabled: bool) -> ApiResult<()> {
    plugins_of(&app)?
        .call(move |service| service.set_enabled(&id, enabled))
        .await
}

/// The granted optional permissions (required ones are always granted).
#[tauri::command]
pub async fn plugin_set_permissions(
    app: AppHandle,
    id: String,
    granted: Vec<String>,
) -> ApiResult<()> {
    plugins_of(&app)?
        .call(move |service| service.set_permissions(&id, &granted))
        .await
}

#[tauri::command]
pub async fn plugin_set_visibility(
    app: AppHandle,
    id: String,
    visibility: PluginVisibilityChoice,
) -> ApiResult<()> {
    plugins_of(&app)?
        .call(move |service| service.set_visibility(&id, visibility.into()))
        .await
}

/// The plugin's "notifications" switch.
#[tauri::command]
pub async fn plugin_set_notifications(app: AppHandle, id: String, on: bool) -> ApiResult<()> {
    plugins_of(&app)?
        .call(move |service| service.set_notifications(&id, on))
        .await
}

/// Why an update waits for the user (FR-6.67).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PluginUpdateApproval {
    /// The new version asks for these permissions on top of what is granted.
    NewPermissions { permissions: Vec<String> },
    /// The new version is signed by a different author key.
    NewAuthorKey,
}

/// One update on offer in Settings → Plugins → Updates.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PluginUpdate {
    pub id: String,
    /// From the signed list; untrusted text.
    pub name: String,
    pub from: String,
    pub to: String,
    pub source: PluginSourceInfo,
    /// Download size in bytes.
    pub size: u32,
    /// `None`: may install without asking.
    pub approval: Option<PluginUpdateApproval>,
    /// This version was installed, failed to start and was rolled back: the reason.
    pub failed: Option<String>,
    /// FR-9.18: set (e.g. "0.8.0") when the newest version needs a newer Mumcord. The plugin
    /// stays on its version; show "Update available after updating Mumcord" and no install.
    pub needs_mumcord: Option<String>,
    /// FR-9.81, FR-9.82: why the update does not install by itself although `approval` would let
    /// it (new websites, the risk went up, the safety setting). The plugin stays on its version.
    pub hold: Option<PluginUpdateHold>,
    /// Websites and score before/after, for the review (FR-9.83).
    pub review: PluginUpdateReview,
}

/// The updates waiting for the user.
#[tauri::command]
pub async fn plugin_updates(app: AppHandle) -> ApiResult<Vec<PluginUpdate>> {
    plugins_of(&app)?.call(updates).await
}

fn updates(service: &mut PluginService) -> Result<Vec<PluginUpdate>, ServiceError> {
    let repositories = service.repository_names()?;
    let language = service.language().to_owned();
    Ok(service
        .updates()
        .into_iter()
        .map(|u| {
            // A new website has no purpose yet: its package is not downloaded
            // (`plugin_update_review_prepare` fills it in).
            let mut review = PluginUpdateReview::from(u.review);
            if let Some(dir) = service.dir(&u.id) {
                review.resolve_purposes(&PurposeTexts::from_dir(dir, &language), None);
            }
            PluginUpdate {
                id: u.id,
                name: u.name,
                from: u.from,
                to: u.to,
                source: match u.source {
                    Source::Repo { repository_id } => PluginSourceInfo::Repo {
                        repository_id: u32::try_from(repository_id).unwrap_or(u32::MAX),
                        name: repository_name(&repositories, repository_id),
                    },
                    _ => PluginSourceInfo::Official,
                },
                size: u32::try_from(u.size).unwrap_or(u32::MAX),
                approval: u.approval.map(|a| match a {
                    Approval::NewPermissions(permissions) => {
                        PluginUpdateApproval::NewPermissions { permissions }
                    }
                    Approval::NewAuthorKey => PluginUpdateApproval::NewAuthorKey,
                }),
                failed: u.failed,
                needs_mumcord: u.needs_mumcord.map(|r| r.to_string()),
                hold: u.hold.map(Into::into),
                review,
            }
        })
        .collect())
}

/// The review of the waiting update of `id` to `version` with every website's purpose, new
/// ones included. Their purposes are plugin text that only the new package holds, so this
/// downloads and verifies it first (as `plugin_install_prepare` does) and reads nothing else
/// from it. Nothing is unpacked or run.
#[tauri::command]
pub async fn plugin_update_review_prepare(
    app: AppHandle,
    engine: State<'_, Engine>,
    id: String,
    version: String,
) -> ApiResult<PluginUpdateReview> {
    update_review_prepare(&plugins_of(&app)?, &engine, id, version).await
}

async fn update_review_prepare(
    plugins: &Arc<Plugins>,
    engine: &Engine,
    id: String,
    version: String,
) -> ApiResult<PluginUpdateReview> {
    let target = id.clone();
    let (update, events, language) = plugins
        .call(move |service| {
            let update = service
                .updates()
                .into_iter()
                .find(|u| u.id == target && u.to == version)
                .ok_or(ServiceError::NoUpdate(target))?;
            Ok((update, service.events(), service.language().to_owned()))
        })
        .await?;
    let client = registry_client(engine.settings()?.developer_mode)?;
    let download = fetch(&client, &events, &id, &update.url, update.size)
        .await
        .map_err(plugins::service_error)?;
    tauri::async_runtime::spawn_blocking(move || {
        let verified = verify_package(
            &download.bytes,
            &update.entry,
            &download.signature,
            update.source,
        )
        .map_err(|e| plugins::service_error(e.into()))?;
        let package = &verified.package;
        let declared = manifest_purposes(&package.manifest);
        let mut review = PluginUpdateReview::from(update.review);
        review.resolve_purposes(
            &PurposeTexts::from_package(package, &language),
            Some(&declared),
        );
        Ok(review)
    })
    .await
    .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
}

/// The security score of a store plugin version (FR-9.72). `listing` scores the signed index
/// entry, as Browse shows it; `package` scores the package the install prompt downloaded for
/// this version (so `plugin_install_prepare` ran first), as the prompt shows it; `developer`
/// scores a loaded developer plugin's folder (`version` is ignored). `version` defaults to the
/// one the store offers. Never scored in the UI.
#[tauri::command]
pub async fn plugin_score(
    app: AppHandle,
    id: String,
    version: Option<String>,
    from: PluginScoreSource,
) -> ApiResult<PluginScored> {
    score(&plugins_of(&app)?, id, version, from).await
}

async fn score(
    plugins: &Arc<Plugins>,
    id: String,
    version: Option<String>,
    from: PluginScoreSource,
) -> ApiResult<PluginScored> {
    let from_listing = match from {
        PluginScoreSource::Developer => {
            let scored = plugins.call(move |service| service.dev_score(&id)).await?;
            return Ok(scored.into());
        }
        PluginScoreSource::Listing => true,
        PluginScoreSource::Package => false,
    };
    // The service's listings, not Browse's catalogue: the update check refreshes only the former,
    // and the Installed list asks for the version an update just installed.
    let wanted = id.clone();
    let (source, plugin) = plugins
        .call(move |service| service.find_listed(&wanted))
        .await?
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "plugin not in the list"))?;
    let chosen = match &version {
        Some(v) => plugin
            .version(v)
            .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "version not in the list"))?,
        None => match plugin.choose(&crate::plugins::app_version()) {
            Choice::Runnable(version) => version,
            Choice::NeedsMumcord(_) => plugin.latest(),
            Choice::Unsupported => {
                return Err(refused(&Incompatibility::NeedsNewerMumcord.to_string()));
            }
        },
    };
    let parsed = semver::Version::parse(&chosen.version)
        .map_err(|e| ApiError::new(ErrorCode::InvalidInput, e.to_string()))?;
    let scored = if from_listing {
        let target = id.clone();
        plugins
            .call(move |service| {
                service.plugin_score(&source, &target, &parsed, ScoreFrom::Listing)
            })
            .await?
    } else {
        let entry = plugin.entry(chosen);
        let download = {
            let prepared = plugins.prepared();
            let prepared = prepared
                .as_ref()
                .filter(|p| p.id == id && p.version == entry.version)
                .ok_or_else(|| {
                    ApiError::new(ErrorCode::NotFound, "the package was not downloaded yet")
                })?;
            Download {
                bytes: prepared.download.bytes.clone(),
                signature: prepared.download.signature.clone(),
            }
        };
        let check = plugins
            .call(move |service| service.install_check(source, &entry, &download))
            .await?;
        match check {
            InstallCheck::Ready { score, .. } => score.score,
            InstallCheck::Refused { refusal } => Scored::Refused(refusal.stop),
        }
    };
    Ok(scored.into())
}

/// FR-9.83: the tick "I understand the risk went up and I still trust the author" for the
/// waiting update of `id` to `version`. `plugin_apply_update` needs it for an update that makes
/// the plugin High (`review.needsHighRiskConfirm`); the updates list shows it as
/// `review.highRiskConfirmed` afterwards.
#[tauri::command]
pub async fn plugin_confirm_update_high_risk(
    app: AppHandle,
    id: String,
    version: String,
) -> ApiResult<()> {
    plugins_of(&app)?
        .call(move |service| service.confirm_update_high_risk(&id, &version))
        .await
}

/// FR-9.83 "Skip this version": the waiting update of `id` to `version` is no longer offered or
/// installed automatically; a newer version is offered again.
#[tauri::command]
pub async fn plugin_skip_update_version(
    app: AppHandle,
    id: String,
    version: String,
) -> ApiResult<()> {
    plugins_of(&app)?
        .call(move |service| service.skip_update_version(&id, &version))
        .await
}

/// The websites an installed plugin declares and what it did with them over the last 7 days
/// (FR-9.30). Both are empty for a plugin without websites.
#[tauri::command]
pub async fn plugin_websites(
    app: AppHandle,
    engine: State<'_, Engine>,
    id: String,
) -> ApiResult<PluginWebsites> {
    websites_of(&plugins_of(&app)?, &engine, id).await
}

async fn websites_of(
    plugins: &Arc<Plugins>,
    engine: &Engine,
    id: String,
) -> ApiResult<PluginWebsites> {
    let target = id.clone();
    let (dir, language) = plugins
        .call(move |service| {
            Ok((
                service.dir(&target).map(std::path::Path::to_path_buf),
                service.language().to_owned(),
            ))
        })
        .await?;
    let dir = dir.ok_or_else(|| ApiError::new(ErrorCode::NotFound, "plugin not installed"))?;
    let origins = tauri::async_runtime::spawn_blocking(move || {
        std::fs::read(dir.join(mumcord_plugins::package::MANIFEST_FILE))
            .map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))
            .and_then(|bytes| {
                Manifest::parse(&bytes)
                    .map_err(|e| ApiError::new(ErrorCode::InvalidInput, e.to_string()))
            })
            .map(|manifest| websites(&manifest, &PurposeTexts::from_dir(&dir, &language)))
    })
    .await
    .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))??;
    let counters = {
        let store = engine.store_handle();
        let store = store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        store
            .plugin_origin_counters(&id)
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
    };
    let count = |n: i64| u32::try_from(n).unwrap_or(0);
    let days = counters
        .into_iter()
        .map(|c| PluginNetworkDay {
            day: c.day,
            requests: count(c.requests),
            blocked: count(c.blocked),
            last_request_at: c.last_request_at.map(|at| at as f64),
            last_host: c.last_host,
        })
        .collect();
    Ok(PluginWebsites { origins, days })
}

/// The plugin platform's own settings (Settings → Plugins).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PluginPlatformSettings {
    /// "Don't allow high-risk plugins" (FR-9.81). Off by default.
    pub block_high_risk: bool,
    /// Plugins may send and receive data through the relay. On by default.
    pub relay_data_enabled: bool,
    /// Plugin sound volume in percent, 0–100.
    pub sound_volume: u8,
    pub sound_muted: bool,
}

#[tauri::command]
pub fn plugin_platform_settings(engine: State<'_, Engine>) -> ApiResult<PluginPlatformSettings> {
    let plugins = engine.settings()?.plugins;
    Ok(PluginPlatformSettings {
        block_high_risk: plugins.block_high_risk,
        relay_data_enabled: plugins.relay_data_enabled,
        sound_volume: plugins.sound_volume,
        sound_muted: plugins.sound_muted,
    })
}

/// Current output level (0.0 … 1.0) of plugin sounds, for the debug audio meter (AC-9.23).
#[tauri::command]
pub fn plugin_sound_meter(engine: State<'_, Engine>) -> f32 {
    engine.sound_hub().plugin_sounds().meter()
}

/// Saves the plugin platform's settings; the volume is clamped to 0–100.
#[tauri::command]
pub async fn plugin_set_platform_settings(
    app: AppHandle,
    engine: State<'_, Engine>,
    settings: PluginPlatformSettings,
) -> ApiResult<()> {
    set_platform_settings(&app, &engine, settings).await
}

async fn set_platform_settings<R: Runtime>(
    app: &AppHandle<R>,
    engine: &Engine,
    settings: PluginPlatformSettings,
) -> ApiResult<()> {
    let mut stored = engine.settings()?;
    let relay_was = stored.plugins.relay_data_enabled;
    stored.plugins.block_high_risk = settings.block_high_risk;
    stored.plugins.relay_data_enabled = settings.relay_data_enabled;
    stored.plugins.sound_volume = settings.sound_volume.min(100);
    stored.plugins.sound_muted = settings.sound_muted;
    engine.update_settings(stored).await?;
    plugins::sound::apply_settings(
        &engine.sound_hub(),
        settings.sound_volume,
        settings.sound_muted,
    );
    if relay_was != settings.relay_data_enabled {
        // FR-9.63: off ends the relay streams at once and plugins hear the new status.
        let enabled = settings.relay_data_enabled;
        engine.plugin_relay_set_enabled(enabled);
        plugins_of(app)?
            .call(move |service| {
                service.set_relay_data_enabled(enabled);
                Ok(())
            })
            .await?;
    }
    Ok(())
}

/// The width in rem the user last gave `plugin`'s side panel (FR-9.39), if any.
#[tauri::command]
pub fn plugin_side_panel_width(
    engine: State<'_, Engine>,
    plugin: String,
) -> ApiResult<Option<f32>> {
    Ok(engine
        .settings()?
        .plugins
        .side_panel_width
        .get(&plugin)
        .copied())
}

/// Remembers `plugin`'s side panel width; the store clamps it to 18–32 rem.
#[tauri::command]
pub async fn plugin_set_side_panel_width(
    engine: State<'_, Engine>,
    plugin: String,
    width: f32,
) -> ApiResult<()> {
    let mut stored = engine.settings()?;
    stored.plugins.side_panel_width.insert(plugin, width);
    engine.update_settings(stored).await?;
    Ok(())
}

/// Whether `server`'s relay can carry plugin data right now (FR-9.57), before the global
/// switch and a plugin's own permission.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PluginRelayAvailability {
    /// No relay is connected on this server.
    NoRelay,
    /// The relay does not announce `plugin_data`.
    UseNotAllowed,
    /// The P2P mode does not allow the relay, or there is no client certificate.
    NotAllowedHere,
    /// `kbps`: the relay's per-sender cap, when it announces one.
    #[serde(rename_all = "camelCase")]
    Available { kbps: Option<u32> },
}

impl From<mumcord_plugins::api::relay::Availability> for PluginRelayAvailability {
    fn from(a: mumcord_plugins::api::relay::Availability) -> Self {
        use mumcord_plugins::api::relay::Availability as A;
        match a {
            A::NoRelay => Self::NoRelay,
            A::UseNotAllowed => Self::UseNotAllowed,
            A::NotAllowedHere => Self::NotAllowedHere,
            A::Available { kbps } => Self::Available { kbps },
        }
    }
}

/// Plugin data a plugin sent and received through relays in this app session (FR-9.64).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PluginRelayUsage {
    pub plugin_id: String,
    pub bytes: f64,
}

/// The relay's plugin-data availability on `server_id`; kept current by the
/// `plugins://relay-availability` event.
#[tauri::command]
pub async fn plugin_relay_availability(
    app: AppHandle,
    server_id: ServerId,
) -> ApiResult<PluginRelayAvailability> {
    let server = to_engine_server_id(server_id);
    plugins_of(&app)?
        .call(move |service| Ok(service.relay_availability(server).into()))
        .await
}

/// Relay data used this session, one entry per installed plugin (zero when unused).
#[tauri::command]
pub async fn plugin_relay_usage(app: AppHandle) -> ApiResult<Vec<PluginRelayUsage>> {
    plugins_of(&app)?
        .call(|service| {
            Ok(service
                .list()?
                .into_iter()
                .map(|p| PluginRelayUsage {
                    bytes: service.relay_usage(&p.id) as f64,
                    plugin_id: p.id,
                })
                .collect())
        })
        .await
}

/// Installs the waiting update of `id`; `optional` are the optional permissions to keep on.
#[tauri::command]
pub async fn plugin_apply_update(
    app: AppHandle,
    engine: State<'_, Engine>,
    id: String,
    optional: Vec<String>,
) -> ApiResult<()> {
    apply_update(&plugins_of(&app)?, &engine, id, optional).await
}

async fn apply_update(
    plugins: &Arc<Plugins>,
    engine: &Engine,
    id: String,
    optional: Vec<String>,
) -> ApiResult<()> {
    let target = id.clone();
    let (url, size) = plugins
        .call(move |service| {
            service
                .updates()
                .into_iter()
                .find(|u| u.id == target)
                .map(|u| (u.url, u.size))
                .ok_or(ServiceError::NoUpdate(target))
        })
        .await?;
    let client = registry_client(engine.settings()?.developer_mode)?;
    let events = plugins.call(|service| Ok(service.events())).await?;
    let download = fetch(&client, &events, &id, &url, size)
        .await
        .map_err(plugins::service_error)?;
    plugins
        .call(move |service| service.apply_update(&id, &download, Some(&optional)))
        .await
}

/// "Check now": looks for plugin updates and revocations right away.
#[tauri::command]
pub async fn plugin_check_now(app: AppHandle, engine: State<'_, Engine>) -> ApiResult<()> {
    plugins_of(&app)?
        .check_now(engine.settings()?.developer_mode)
        .await
}

/// "Pin version": a pinned plugin is not offered updates (FR-6.67).
#[tauri::command]
pub async fn plugin_set_pinned(app: AppHandle, id: String, pinned: bool) -> ApiResult<()> {
    plugins_of(&app)?
        .call(move |service| service.set_pinned(&id, pinned))
        .await
}

/// Removes a plugin; its data is kept for 30 days unless `deleteData`.
#[tauri::command]
pub async fn plugin_remove(app: AppHandle, id: String, delete_data: bool) -> ApiResult<()> {
    plugins_of(&app)?
        .call(move |service| service.remove(&id, delete_data))
        .await
}

/// The plugin's stored data as JSON (never secrets); the UI saves it with `save_text`.
#[tauri::command]
pub async fn plugin_export_data(app: AppHandle, id: String) -> ApiResult<String> {
    plugins_of(&app)?
        .call(move |service| service.export_data(&id))
        .await
}

#[tauri::command]
pub async fn plugin_reset_data(app: AppHandle, id: String) -> ApiResult<()> {
    plugins_of(&app)?
        .call(move |service| service.reset_data(&id))
        .await
}

/// Developer mode: loads an unpacked plugin folder and returns its id.
#[tauri::command]
pub async fn plugin_dev_load(app: AppHandle, folder: String) -> ApiResult<String> {
    plugins_of(&app)?
        .call(move |service| service.load_dev(&PathBuf::from(folder)))
        .await
}

#[tauri::command]
pub async fn plugin_dev_reload(app: AppHandle, id: String) -> ApiResult<()> {
    plugins_of(&app)?
        .call(move |service| service.reload_dev(&id))
        .await
}

/// Unloads a developer plugin and deletes its data.
#[tauri::command]
pub async fn plugin_dev_unload(app: AppHandle, id: String) -> ApiResult<()> {
    plugins_of(&app)?
        .call(move |service| service.unload_dev(&id))
        .await
}

/// "Turn off all plugins" (FR-6.6); kept across restarts.
#[tauri::command]
pub async fn plugins_set_all_off(app: AppHandle, all_off: bool) -> ApiResult<()> {
    plugins_of(&app)?
        .call(move |service| service.set_all_off(all_off))
        .await
}

/// Which plugin's member badge is shown (`None`: no badge).
#[tauri::command]
pub async fn plugin_set_badge(app: AppHandle, id: Option<String>) -> ApiResult<()> {
    plugins_of(&app)?
        .call(move |service| service.set_badge_plugin(id))
        .await
}

#[tauri::command]
pub async fn plugin_diagnostics(app: AppHandle, id: String) -> ApiResult<PluginDiagnostics> {
    plugins_of(&app)?
        .call(move |service| Ok(diagnostics(service, &id)))
        .await
}

/// What Settings → Plugins → Diagnostics shows for `id`; zeros for an unknown plugin.
fn diagnostics(service: &PluginService, id: &str) -> PluginDiagnostics {
    let d = service.diagnostics(id).unwrap_or_default();
    let m = service.messaging_counters(id);
    let log = service
        .log_lines(id)
        .into_iter()
        .map(|(level, text)| PluginLogLine {
            level: match level {
                Level::Debug => PluginLogLevel::Debug,
                Level::Info => PluginLogLevel::Info,
                Level::Warn => PluginLogLevel::Warn,
                Level::Error => PluginLogLevel::Error,
            },
            text,
        })
        .collect();
    PluginDiagnostics {
        cpu_time_ms: d.cpu_time_ms as f64,
        memory_bytes: d.memory_bytes as f64,
        peak_memory_bytes: d.peak_memory_bytes as f64,
        dropped_events: d.dropped_events as f64,
        dropped_messages: d.dropped_messages as f64,
        restarts: d.restarts as f64,
        messages_sent: m.sent as f64,
        messages_rate_limited: m.rate_limited as f64,
        messages_expired: m.expired as f64,
        messages_received: m.received as f64,
        incoming_rate_dropped: m.incoming_rate_dropped as f64,
        incoming_invalid: m.incoming_invalid as f64,
        ui_freezes: d.ui_freezes as f64,
        web_disabled: service.web_disabled(id),
        load_issue: service.load_issue(id).map(PluginLoadIssue::from),
        log,
    }
}

/// The user turned a plugin's web content on again in Settings → Plugins (FR-9.42); it was off
/// after the window froze while one of its frames was open.
#[tauri::command]
pub async fn plugin_reenable_web(app: AppHandle, id: String) -> ApiResult<()> {
    plugins_of(&app)?
        .call(move |service| service.re_enable_web(&id))
        .await?;
    PluginsChanged {}
        .emit(&app)
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))
}

/// Mutes or unmutes the sound of plugin frames: one plugin's (`plugin` set, the frame's mute
/// button) or all of them (`plugin` empty, deafen). The frame hosts forward it to the page as
/// `{mumcordWebview:"mute", muted}`.
#[tauri::command]
pub fn plugin_frames_mute(app: AppHandle, plugin: Option<String>, muted: bool) -> ApiResult<()> {
    let change = PluginFrameMute { plugin, muted };
    app.state::<FrameMuteStore>().apply(&change);
    change
        .emit(&app)
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))
}

/// The current frame mute state. A window that opens later (a popped-out stage) reads it once and
/// then follows `plugin://frame-mute`.
#[tauri::command]
pub fn plugin_frames_mute_state(app: AppHandle) -> PluginFrameMuteState {
    app.state::<FrameMuteStore>().snapshot()
}

/// The plugin activities in the user's channel on the focused server (activity lines, stage
/// tabs and header). Re-fetch on `plugins://stage-changed`.
#[tauri::command]
pub async fn stage_activities(app: AppHandle) -> ApiResult<Vec<StageActivityView>> {
    let activities = plugins_of(&app)?
        .call(|service| Ok(service.stage_activities()))
        .await?;
    Ok(activities.into_iter().map(Into::into).collect())
}

/// The user clicked Join on an activity line or the stage (FR-9.45).
#[tauri::command]
pub async fn stage_join(app: AppHandle, activity: String) -> Result<(), StageJoinError> {
    let plugins = plugins_of(&app).map_err(|_| StageJoinError::Failed)?;
    plugins
        .call(move |service| Ok(service.stage_join(&activity)))
        .await
        .map_err(|_| StageJoinError::Failed)?
        .map_err(Into::into)
}

/// The user clicked Leave in the stage header.
#[tauri::command]
pub async fn stage_leave(app: AppHandle, activity: String) -> ApiResult<()> {
    plugins_of(&app)?
        .call(move |service| {
            service.stage_leave(&activity);
            Ok(())
        })
        .await
}

/// The plugin's stage tab became visible or hidden: the plugin gets `stage-visibility-changed`.
#[tauri::command]
pub async fn stage_visibility(app: AppHandle, plugin: String, visible: bool) -> ApiResult<()> {
    let delivered = plugins_of(&app)?
        .call(move |service| Ok(service.stage_visibility(&plugin, visible)))
        .await?;
    delivered_or_error(delivered)
}

/// The Apps-menu items of the running plugins, in menu order. Re-fetch on
/// `plugins://app-menu-changed` and `plugins://changed`.
#[tauri::command]
pub async fn app_menu(app: AppHandle) -> ApiResult<Vec<AppMenuItem>> {
    let items = plugins_of(&app)?
        .call(|service| Ok(service.app_menu()))
        .await?;
    Ok(items.into_iter().map(Into::into).collect())
}

/// The user picked an Apps-menu item: the plugin gets `app-menu-activated` and an 8 s chat
/// gesture window.
#[tauri::command]
pub async fn app_menu_activate(app: AppHandle, plugin: String, item: String) -> ApiResult<()> {
    let delivered = plugins_of(&app)?
        .call(move |service| Ok(service.app_menu_activate(&plugin, &item)))
        .await?;
    delivered_or_error(delivered)
}

/// Every plugin UI currently on screen, as `plugin://ui` changes; for a window that mounts
/// after the plugins started. Reload it after `plugins://changed` (stopped plugins lose
/// their UI).
#[tauri::command]
pub fn plugins_ui_trees(app: AppHandle) -> ApiResult<Vec<PluginUi>> {
    Ok(plugins_of(&app)?.trees().snapshot())
}

/// An image from a plugin's `assets/` folder for the UI renderer (SVG already sanitised at
/// install). The UI turns it into a blob URL; it never reads plugin files itself.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PluginAsset {
    pub mime_type: String,
    /// The file's bytes, base64-encoded.
    pub base64: String,
}

/// The media type of an asset the package format allows (FR-6.42).
fn asset_mime(path: &str) -> Option<&'static str> {
    let (_, ext) = path.rsplit_once('.')?;
    match ext.to_ascii_lowercase().as_str() {
        "svg" => Some("image/svg+xml"),
        "png" => Some("image/png"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

#[tauri::command]
pub async fn plugin_asset(app: AppHandle, id: String, path: String) -> ApiResult<PluginAsset> {
    asset(&app, id, path).await
}

async fn asset<R: Runtime>(app: &AppHandle<R>, id: String, path: String) -> ApiResult<PluginAsset> {
    use base64::Engine as _;
    let mime = asset_mime(&path)
        .filter(|_| mumcord_plugins::api::ui::is_asset_path(&path))
        .ok_or_else(|| invalid("not an image inside assets/"))?;
    let dir = plugins_of(app)?
        .call(move |service| Ok(service.files_dir(&id)))
        .await?
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "plugin is not installed"))?;
    let not_found = |_| ApiError::new(ErrorCode::NotFound, "no such asset");
    let assets = tokio::fs::canonicalize(dir.join("assets"))
        .await
        .map_err(not_found)?;
    let file = tokio::fs::canonicalize(dir.join(&path))
        .await
        .map_err(not_found)?;
    // A link must not lead out of the package's assets.
    if !file.starts_with(&assets) {
        return Err(invalid("not an image inside assets/"));
    }
    let bytes = tokio::fs::read(&file).await.map_err(not_found)?;
    Ok(PluginAsset {
        mime_type: mime.to_owned(),
        base64: base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

/// The resolved app language and theme for plugins (the UI knows the system values).
#[tauri::command]
pub async fn plugins_set_appearance(
    app: AppHandle,
    language: String,
    dark: bool,
    reduced_motion: bool,
) -> ApiResult<()> {
    plugins_of(&app)?
        .call(move |service| {
            set_appearance(service, &language, dark, reduced_motion);
            Ok(())
        })
        .await
}

fn set_appearance(service: &mut PluginService, language: &str, dark: bool, reduced_motion: bool) {
    service.set_language(language);
    service.set_theme(if dark { Mode::Dark } else { Mode::Light }, reduced_motion);
}

/// The app's theme as plugin web pages see it (#691): `--mumcord-*` CSS variables read from the
/// app window and the mode (`dark`, `light` or `high-contrast`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PluginPageTheme {
    pub mode: String,
    pub tokens: BTreeMap<String, String>,
}

/// Pages that load from now on start with this theme; the UI hands it to open pages itself.
#[tauri::command]
pub async fn plugins_set_page_theme(app: AppHandle, theme: PluginPageTheme) -> ApiResult<()> {
    set_page_theme(&plugins_of(&app)?, theme)
}

fn set_page_theme(plugins: &Arc<Plugins>, theme: PluginPageTheme) -> ApiResult<()> {
    let theme = PageTheme {
        mode: theme.mode,
        tokens: theme.tokens,
    };
    if plugins.webviews().set_page_theme(theme) {
        Ok(())
    } else {
        Err(invalid("a malformed page theme"))
    }
}

/// The user acted in a plugin's UI (`slot`) or typed one of its slash commands (`slot`
/// `None`: `action` is the command, `value` the rest of the line as text). Actions must
/// belong to an enabled component on screen. Server addresses become reachable for the
/// plugin, password text goes into the secret, a picked file becomes a handle. `server_id`:
/// the server whose chat the action came from (a chat card), where a reply goes.
#[tauri::command]
pub async fn plugin_ui_action(
    app: AppHandle,
    id: String,
    slot: Option<PluginSlot>,
    action: String,
    value: PluginActionValue,
    server_id: Option<ServerId>,
) -> ApiResult<()> {
    ui_action(&plugins_of(&app)?, id, slot, action, value, server_id).await
}

async fn ui_action(
    plugins: &Arc<Plugins>,
    id: String,
    slot: Option<PluginSlot>,
    action: String,
    value: PluginActionValue,
    server_id: Option<ServerId>,
) -> ApiResult<()> {
    let kind = match &slot {
        Some(slot) => plugins
            .trees()
            .action_kind(&id, slot, &action)
            .ok_or_else(|| ApiError::new(ErrorCode::InvalidInput, "no such action on screen"))?,
        None => ActionKind::Plain,
    };
    let stage = slot == Some(PluginSlot::Stage);
    let source = match slot.map(PluginSlot::into_wit) {
        Some(Some(slot)) => ActionSource::Slot(slot),
        // The stage has no 1.0 slot; its action goes out as a 1.1 event below.
        Some(None) | None => ActionSource::Command,
    };
    if let (ActionKind::Password { secret }, PluginActionValue::Text { value }) = (&kind, &value) {
        save_secret(plugins, &id, secret, value).await?;
    }
    let delivered = plugins
        .call_api(move |service| {
            let ctx = service.context();
            let value = match (kind, value) {
                (ActionKind::ServerAddress, PluginActionValue::Text { value }) => {
                    ctx.http.allow(&id, &value).map_err(invalid)?;
                    ActionValue::Text(value)
                }
                // Saved above, outside the service lock.
                (ActionKind::Password { .. }, PluginActionValue::Text { .. }) => ActionValue::None,
                (ActionKind::File, PluginActionValue::File { path }) => {
                    ctx.grants
                        .check(&id, "net.http")
                        .map_err(|_| invalid("not permitted"))?;
                    let handle = ctx
                        .files
                        .register(&id, std::path::Path::new(&path))
                        .map_err(invalid)?;
                    ActionValue::File(handle)
                }
                (ActionKind::Password { .. } | ActionKind::File, _) => {
                    return Err(invalid("wrong value for this action"));
                }
                (_, value) => action_value(value),
            };
            if stage {
                return Ok(service.stage_action(&id, action, value));
            }
            Ok(service.ui_input(
                &id,
                UiInput::Action {
                    source,
                    action,
                    value,
                    server: server_id.map(to_engine_server_id),
                },
            ))
        })
        .await?;
    delivered_or_error(delivered)
}

/// Stores the text of a plugin's `password` field in the OS keychain. The keychain may wait
/// for the user (a wallet unlock or keychain permission prompt), so the write runs on a
/// blocking thread without the plugin-service lock: other plugin calls go on meanwhile.
async fn save_secret(plugins: &Arc<Plugins>, id: &str, secret: &str, value: &str) -> ApiResult<()> {
    let plugin = id.to_owned();
    let secrets = plugins
        .call_api(move |service| {
            let ctx = service.context();
            ctx.grants
                .check(&plugin, "secrets")
                .ok()
                .and(ctx.secrets.clone())
                .ok_or_else(|| invalid("secrets are not available"))
        })
        .await?;
    let (id, secret, value) = (id.to_owned(), secret.to_owned(), value.to_owned());
    tauri::async_runtime::spawn_blocking(move || secrets.set(&id, &secret, &value))
        .await
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
        .map_err(invalid)
}

/// Other user inputs for a plugin's UI.
#[tauri::command]
pub async fn plugin_ui_event(app: AppHandle, id: String, input: PluginUiInput) -> ApiResult<()> {
    ui_event(&plugins_of(&app)?, id, input).await
}

async fn ui_event(plugins: &Arc<Plugins>, id: String, input: PluginUiInput) -> ApiResult<()> {
    // The user is always in control: Esc or Close ends the dialog on the host side at once (state
    // and web view), whatever the plugin does with the event. A later `close-dialog` is a no-op.
    if matches!(input, PluginUiInput::DialogClosed) {
        plugins.trees().apply(&id, &PluginUiChange::CloseDialog);
        plugins.webviews().dialog_closed(&id);
    }
    let input = match input {
        PluginUiInput::ProfileCardOpened { session } => UiInput::ProfileCardOpened(session),
        PluginUiInput::PanelVisibility { visibility } => {
            UiInput::PanelVisibility(visibility.into())
        }
        PluginUiInput::UserMenuRequested { session } => UiInput::UserMenuRequested(session),
        PluginUiInput::DialogClosed => UiInput::DialogClosed,
        PluginUiInput::WebviewMessage { place, text } => UiInput::WebviewMessage {
            place: place.into(),
            text,
        },
        PluginUiInput::WebviewGesture { place } => UiInput::WebviewGesture(place.into()),
        PluginUiInput::SurfaceClosed { place } => {
            plugins.trees().surface_closed(&id, place);
            if place == PluginWebviewPlace::Dialog {
                plugins.webviews().dialog_closed(&id);
            }
            UiInput::SurfaceClosed(place.into())
        }
    };
    let delivered = plugins
        .call(move |service| Ok(service.ui_input(&id, input)))
        .await?;
    delivered_or_error(delivered)
}

/// The UI found a mention of the user in a message from `session` (plugins get `mentioned`,
/// never the text).
#[tauri::command]
pub fn plugins_mentioned(
    engine: State<'_, Engine>,
    server_id: ServerId,
    session: SessionId,
) -> ApiResult<()> {
    Ok(engine.plugin_mentioned(to_engine_server_id(server_id), session)?)
}

/// How many stored messages of a channel a replay looks at; plugins get at most
/// `REPLAY_PER_PLUGIN` of them each.
const REPLAY_LINES: u32 = 100;

/// The UI showed the history of a channel, or the plugins changed while it is open: plugins see
/// its stored messages again, render only, so old messages get their cards too (FR-6.45). Only
/// the user's current channel on the focused server is replayed; each message at most once per
/// plugin, so calling this often is cheap.
#[tauri::command]
pub async fn plugins_replay_chat(
    app: AppHandle,
    server_id: ServerId,
    channel_id: ChannelId,
) -> ApiResult<()> {
    let plugins = plugins_of(&app)?;
    let engine = app.state::<Engine>().inner().clone();
    replay_chat(&plugins, engine, server_id, channel_id).await
}

async fn replay_chat(
    plugins: &Arc<Plugins>,
    engine: Engine,
    server_id: ServerId,
    channel_id: ChannelId,
) -> ApiResult<()> {
    let server = to_engine_server_id(server_id);
    let stored = tauri::async_runtime::spawn_blocking(move || {
        engine.plugin_stored_lines(server, channel_id, REPLAY_LINES)
    })
    .await
    .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))??;
    let lines: Vec<StoredLine> = stored.into_iter().map(stored_line).collect();
    plugins
        .call(move |service| {
            service.replay_chat(server, channel_id, &lines);
            Ok(())
        })
        .await?;
    Ok(())
}

/// A stored chat line as a replay hands it to the plugins.
fn stored_line(line: mumcord_engine::plugins::PluginStoredLine) -> StoredLine {
    StoredLine {
        message: line.message_id,
        sender: PeerInfo {
            session: line.sender.session,
            name: line.sender.name,
            cert_hash: line.sender.cert_hash,
            is_friend: false,
        },
        text: line.text,
        trigger: line.trigger,
    }
}

/// Whether the server passes plugin data (FR-6.38); the answer so far, kept current by the
/// `plugins://shared-state` event.
#[tauri::command]
pub fn plugins_shared_supported(engine: State<'_, Engine>, server_id: ServerId) -> bool {
    engine.plugin_shared_supported(to_engine_server_id(server_id))
}

/// A slash command of an active plugin (FR-6.43).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PluginCommand {
    pub plugin_id: String,
    pub plugin_name: String,
    /// Without the leading `/`.
    pub name: String,
    pub description: String,
    pub usage: Option<String>,
    /// Who owns this name instead: show "Command taken by <takenBy>" in the plugin's settings.
    /// `null` when this plugin owns the command (only those are offered in the chat box).
    pub taken_by: Option<String>,
}

/// What happened to a line typed into the chat box.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PluginCommandOutcome {
    /// A plugin received it; the line is never posted as chat.
    Plugin,
    /// Not a plugin command: send the line as normal text.
    Unknown,
}

/// The slash commands of all running plugins that hold `commands`, in install order.
#[tauri::command]
pub async fn plugin_commands(app: AppHandle) -> ApiResult<Vec<PluginCommand>> {
    plugins_of(&app)?.call(slash_commands).await
}

fn slash_commands(service: &mut PluginService) -> Result<Vec<PluginCommand>, ServiceError> {
    Ok(service
        .commands()?
        .into_iter()
        .map(|c| PluginCommand {
            plugin_id: c.plugin,
            plugin_name: c.plugin_name,
            name: c.name,
            description: c.description,
            usage: c.usage,
            taken_by: c.taken_by,
        })
        .collect())
}

/// Hands a typed line starting with `/` to the plugin that owns the command, as a `ui-action`
/// with source `command` (action = command name, value = the rest of the line). `server_id`: the
/// server whose chat the line was typed in, where a reply goes.
#[tauri::command]
pub async fn plugin_run_command(
    app: AppHandle,
    line: String,
    server_id: Option<ServerId>,
) -> ApiResult<PluginCommandOutcome> {
    let server = server_id.map(to_engine_server_id);
    plugins_of(&app)?
        .call(move |service| run_command(service, &line, server))
        .await
}

fn run_command(
    service: &mut PluginService,
    line: &str,
    server: Option<mumcord_engine::ServerId>,
) -> Result<PluginCommandOutcome, ServiceError> {
    Ok(match service.run_command(line, server)? {
        CommandOutcome::Plugin => PluginCommandOutcome::Plugin,
        CommandOutcome::Unknown => PluginCommandOutcome::Unknown,
    })
}

fn action_value(value: PluginActionValue) -> ActionValue {
    match value {
        PluginActionValue::None | PluginActionValue::File { .. } => ActionValue::None,
        PluginActionValue::Boolean { value } => ActionValue::Boolean(value),
        PluginActionValue::Number { value } => ActionValue::Number(value),
        PluginActionValue::Text { value } => ActionValue::Text(value),
        PluginActionValue::Reorder { from, to } => ActionValue::Reorder((from, to)),
    }
}

fn delivered_or_error(delivered: bool) -> ApiResult<()> {
    if delivered {
        Ok(())
    } else {
        Err(ApiError::new(
            ErrorCode::InvalidInput,
            "the plugin is not running or may not get this",
        ))
    }
}

/// A user-facing refusal; never contains the typed text.
fn invalid(error: impl std::fmt::Display) -> ApiError {
    ApiError::new(ErrorCode::InvalidInput, error.to_string())
}

pub(super) fn registry_client(developer_mode: bool) -> ApiResult<Client> {
    Client::new(UrlPolicy::new(developer_mode)).map_err(registry_error)
}

pub(super) fn registry_error(error: mumcord_plugins::registry::RegistryError) -> ApiError {
    plugins::service_error(error.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::plugin_safety::PluginHardStop;
    use mumcord_plugins::registry::Severity;
    use mumcord_plugins::service::RevocationNotice;

    fn info(source: Source) -> PluginInfo {
        PluginInfo {
            id: "foo".into(),
            name: "Foo".into(),
            version: "1.0.0".into(),
            source,
            developer_folder: None,
            status: Status::Off,
            enabled: false,
            disabled_reason: Some("revoked".into()),
            required: Vec::new(),
            optional: Vec::new(),
            granted: Vec::new(),
            visibility: PluginVisibility::Everyone,
            pinned: false,
            notifications: true,
            installed_at: 0,
            badge: false,
            revocation: Some(RevocationNotice {
                severity: Severity::Disable,
                reason: "Leaks data".into(),
            }),
            icon: None,
            description: String::new(),
            authors: Vec::new(),
            chat_patterns: Vec::new(),
            offered: Vec::new(),
            app_menu_items: 0,
            web_size: None,
        }
    }

    #[test]
    fn installed_plugins_carry_their_repository_name_and_revocation_reason() {
        let repositories = vec![(3, "Foo Repo".to_string())];
        let row = InstalledPlugin::new(info(Source::Repo { repository_id: 3 }), &repositories);
        assert_eq!(
            row.source,
            PluginSourceInfo::Repo {
                repository_id: 3,
                name: "Foo Repo".into()
            }
        );
        assert_eq!(row.revocation.as_deref(), Some("Leaks data"));
        let gone = InstalledPlugin::new(info(Source::Repo { repository_id: 9 }), &repositories);
        assert_eq!(
            gone.source,
            PluginSourceInfo::Repo {
                repository_id: 9,
                name: String::new()
            }
        );
    }

    #[test]
    fn assets_are_only_images() {
        assert_eq!(asset_mime("assets/egg.SVG"), Some("image/svg+xml"));
        assert_eq!(asset_mime("assets/pet.png"), Some("image/png"));
        assert_eq!(asset_mime("assets/pet.webp"), Some("image/webp"));
        assert_eq!(asset_mime("assets/notes.txt"), None);
        assert_eq!(asset_mime("assets/noext"), None);
    }

    #[test]
    fn action_values_map_to_wit() {
        assert!(matches!(
            action_value(PluginActionValue::Reorder { from: 1, to: 3 }),
            ActionValue::Reorder((1, 3))
        ));
        assert!(matches!(
            action_value(PluginActionValue::File { path: "/x".into() }),
            ActionValue::None
        ));
        let json = serde_json::json!({"type": "text", "value": "2d6"});
        let value: PluginActionValue = serde_json::from_value(json).expect("parses");
        assert!(matches!(action_value(value), ActionValue::Text(t) if t == "2d6"));
    }

    #[test]
    fn plugin_slots_round_trip_through_json() {
        let slot = PluginSlot::MemberBadge { session: 7 };
        let json = serde_json::to_value(&slot).expect("serialises");
        assert_eq!(
            json,
            serde_json::json!({"kind": "memberBadge", "session": 7})
        );
        assert_eq!(
            serde_json::from_value::<PluginSlot>(json).expect("parses"),
            slot
        );
    }

    fn indexed(icon: Option<&str>) -> IndexPlugin {
        serde_json::from_value(serde_json::json!({
            "id": "dice",
            "name": {"en": "Dice"},
            "summary": {"en": "Roll dice"},
            "icon": icon,
            "screenshots": [{"url": "https://example.org/a.png", "alt": {"en": "A roll"}}],
            "author_keys": [],
            "reviewed": true,
            "updated": "2026-10-01",
            "versions": [{"version": "1.0.0", "api": 1, "url": "https://example.org/d.mcplugin",
                          "size": 10, "sha256": "ab".repeat(32), "permissions": []}]
        }))
        .expect("test step")
    }

    #[test]
    fn store_images_come_only_from_the_index_entry() {
        let plugin = indexed(Some("https://example.org/icon.png"));
        assert_eq!(
            image_url(&plugin, PluginIndexImage::Icon),
            Some(("https://example.org/icon.png".to_owned(), MAX_ICON_BYTES))
        );
        assert_eq!(
            image_url(&plugin, PluginIndexImage::Screenshot { index: 0 }),
            Some(("https://example.org/a.png".to_owned(), MAX_SCREENSHOT_BYTES))
        );
        assert_eq!(
            image_url(&plugin, PluginIndexImage::Screenshot { index: 1 }),
            None
        );
        assert_eq!(image_url(&indexed(None), PluginIndexImage::Icon), None);
    }

    #[test]
    fn install_offer_splits_required_and_optional() {
        let manifest = Manifest::parse(
            serde_json::json!({
                "manifest": 1, "id": "poll", "name": "Poll", "description": "Polls",
                "version": "1.1.0", "api": "^1.0", "authors": ["Mumcord"],
                "license": "MIT", "categories": ["chat"],
                "permissions": {
                    "required": ["ui.chat-card", "peers.messages"],
                    "optional": ["notify", {"id": "ui.panel", "suggested": true}]
                },
                "messaging": {"max_payload": 256, "default_visibility": "friends"}
            })
            .to_string()
            .as_bytes(),
        )
        .expect("test step");
        let offer = install_offer(
            "poll",
            &manifest,
            vec!["Recognise polls".into()],
            Vec::new(),
            PluginInstallCheck::Refused {
                stop: PluginHardStop::Revoked,
                reason: "Turned off".into(),
            },
        );
        assert_eq!(offer.version, "1.1.0");
        assert_eq!(offer.required, ["ui.chat-card", "peers.messages"]);
        assert_eq!(
            offer.optional,
            [
                PluginOptionalPermission {
                    id: "notify".into(),
                    suggested: false
                },
                PluginOptionalPermission {
                    id: "ui.panel".into(),
                    suggested: true
                },
            ]
        );
        assert_eq!(offer.default_visibility, PluginVisibilityChoice::Friends);
        assert_eq!(offer.chat_patterns, ["Recognise polls"]);
    }

    fn store_index(ids: &[&str]) -> Index {
        let plugins: Vec<serde_json::Value> = ids
            .iter()
            .map(|id| {
                serde_json::json!({
                    "id": id,
                    "name": {"en": id},
                    "summary": {"en": "A plugin"},
                    "author_keys": ["RWStYW7iMZi0HAbHe+TL+GQ4NH70MYE6hJMKZDGGvpbqucV6UpbYwVXz"],
                    "updated": "2026-10-01",
                    "versions": [{"version": "1.0.0", "api": 1,
                        "url": format!("https://example.org/{id}.mcplugin"),
                        "size": 10, "sha256": "ab".repeat(32), "permissions": []}]
                })
            })
            .collect();
        let bytes = serde_json::to_vec(
            &serde_json::json!({"format": 1, "sequence": 1, "plugins": plugins}),
        )
        .expect("index json");
        Index::parse(&bytes, &mumcord_plugins::registry::IndexKind::Official).expect("index")
    }

    fn repo(repository_id: i64, ids: &[&str]) -> RepoIndex {
        RepoIndex {
            repository_id,
            name: format!("Repo {repository_id}"),
            index: store_index(ids),
        }
    }

    #[test]
    fn repositories_never_shadow_official_plugins_and_the_oldest_repository_wins() {
        let official = store_index(&["dice"]);
        let repositories = [repo(1, &["dice", "radio"]), repo(2, &["radio", "quiz"])];
        let listed: Vec<(i64, &str)> = repo_plugins(Some(&official), &repositories)
            .into_iter()
            .map(|(r, p)| (r.repository_id, p.id.as_str()))
            .collect();
        assert_eq!(listed, vec![(1, "radio"), (2, "quiz")]);
    }

    use crate::plugins::testing::TestPlugins;
    use crate::plugins::ui::{PluginComponent, PluginInputPurpose, PluginNode};
    use crate::test_support::TestApp;

    fn listing(id: &str, versions: serde_json::Value) -> Index {
        let bytes = serde_json::to_vec(&serde_json::json!({"format": 1, "sequence": 1,
        "plugins": [{
            "id": id,
            "name": {"en": "Dice", "de": "Würfel"},
            "summary": {"en": "Roll dice"},
            "screenshots": [{"url": "https://example.org/a.png",
                             "alt": {"en": "A roll", "de": "Ein Wurf"}}],
            "author_keys": ["RWStYW7iMZi0HAbHe+TL+GQ4NH70MYE6hJMKZDGGvpbqucV6UpbYwVXz"],
            "updated": "2026-10-01",
            "versions": versions,
        }]}))
        .expect("index json");
        Index::parse(&bytes, &mumcord_plugins::registry::IndexKind::Official).expect("index")
    }

    fn version(version: &str, extra: serde_json::Value) -> serde_json::Value {
        let mut v = serde_json::json!({"version": version, "api": 1,
            "url": format!("https://example.org/{version}.mcplugin"),
            "size": 10, "sha256": "ab".repeat(32), "permissions": ["notify"]});
        v.as_object_mut()
            .expect("object")
            .extend(extra.as_object().expect("object").clone());
        v
    }

    #[test]
    fn store_cards_show_the_newest_runnable_version_in_the_asked_language() {
        let index = listing(
            "dice",
            serde_json::json!([
                version("1.0.0", serde_json::json!({})),
                version("2.0.0", serde_json::json!({"min_mumcord": "99.0"})),
            ]),
        );
        let plugin = &index.plugins[0];
        let card = IndexedPlugin::new(plugin, IndexSource::Official, "de").expect("listed");
        assert_eq!(card.name, "Würfel");
        assert_eq!(card.summary, "Roll dice", "English fallback");
        assert_eq!(card.screenshots[0].alt, "Ein Wurf");
        assert_eq!(card.version, "1.0.0");
        assert_eq!(card.needs_mumcord, None);
        assert_eq!(card.permissions, ["notify"]);
        assert_eq!(refusal_of(plugin, &plugin.versions[0]), None);
        assert!(refusal_of(plugin, &plugin.versions[1]).is_some_and(|t| t.contains("99")));

        let newer = listing(
            "dice",
            serde_json::json!([version("2.0.0", serde_json::json!({"min_mumcord": "99.0"}))]),
        );
        let card = IndexedPlugin::new(&newer.plugins[0], IndexSource::Official, "fr")
            .expect("listed with its newest version");
        assert_eq!(card.version, "2.0.0");
        assert!(card.needs_mumcord.is_some_and(|r| r.starts_with("99")));
        assert_eq!(card.screenshots[0].alt, "A roll");

        let unknown_api = listing(
            "dice",
            serde_json::json!([version("1.0.0", serde_json::json!({"api": 99}))]),
        );
        assert_eq!(
            IndexedPlugin::new(&unknown_api.plugins[0], IndexSource::Official, "en"),
            None
        );
    }

    #[test]
    fn installs_come_only_from_the_loaded_lists_and_runnable_versions() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let plugins = &fx.plugins;
        let code = |r: ApiResult<()>| r.err().map(|e| e.code);
        let install_ = |id: &str, version: Option<&str>| {
            t.block_on(install(
                plugins,
                &t.engine(),
                id.into(),
                version.map(Into::into),
                Vec::new(),
                PluginVisibilityChoice::Everyone,
                false,
            ))
        };
        assert_eq!(code(install_("dice", None)), Some(ErrorCode::NotFound));
        assert_eq!(
            indexed_latest(plugins, "dice").err().map(|e| e.code),
            Some(ErrorCode::NotFound)
        );

        *plugins.index() = Some(listing(
            "dice",
            serde_json::json!([
                version("1.0.0", serde_json::json!({})),
                version("2.0.0", serde_json::json!({"min_mumcord": "99.0"})),
            ]),
        ));
        assert_eq!(
            code(install_("dice", Some("3.0.0"))),
            Some(ErrorCode::NotFound)
        );
        assert_eq!(
            code(install_("dice", Some("2.0.0"))),
            Some(ErrorCode::InvalidInput),
            "needs a newer Mumcord"
        );
        let (source, entry, url, size) = indexed_latest(plugins, "dice").expect("listed");
        assert_eq!(source, Source::Official);
        assert_eq!(entry.version, "1.0.0");
        assert_eq!(
            (url.as_str(), size),
            ("https://example.org/1.0.0.mcplugin", 10)
        );

        // The package the prompt verified is used without downloading again; a broken one is
        // refused by the service and nothing is installed.
        *plugins.prepared() = Some(PreparedInstall {
            id: "dice".into(),
            version: "1.0.0".into(),
            download: Download {
                bytes: b"not a package".to_vec(),
                signature: "nope".into(),
            },
        });
        assert!(install_("dice", None).is_err());
        assert!(
            plugins.prepared().is_none(),
            "the prepared package was used"
        );
        let listed = t.block_on(plugins.call(overview)).expect("overview");
        assert!(listed.plugins.is_empty());
        assert!(!listed.no_plugins);

        *plugins.index() = Some(listing(
            "dice",
            serde_json::json!([version("2.0.0", serde_json::json!({"min_mumcord": "99.0"}))]),
        ));
        assert_eq!(code(install_("dice", None)), Some(ErrorCode::InvalidInput));
        assert_eq!(
            indexed_latest(plugins, "dice").err().map(|e| e.code),
            Some(ErrorCode::InvalidInput)
        );
        *plugins.index() = Some(listing(
            "dice",
            serde_json::json!([version("1.0.0", serde_json::json!({"api": 99}))]),
        ));
        assert_eq!(code(install_("dice", None)), Some(ErrorCode::InvalidInput));
        assert_eq!(
            indexed_latest(plugins, "dice").err().map(|e| e.code),
            Some(ErrorCode::InvalidInput)
        );
    }

    #[test]
    fn store_images_are_served_from_the_cache_and_only_for_listed_plugins() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let plugins = &fx.plugins;
        let image = |image| t.block_on(index_image(plugins, &t.engine(), "dice".into(), image));
        assert_eq!(
            image(PluginIndexImage::Icon).err().map(|e| e.code),
            Some(ErrorCode::NotFound)
        );
        *plugins.index() = Some(listing(
            "dice",
            serde_json::json!([version("1.0.0", serde_json::json!({}))]),
        ));
        assert_eq!(
            image(PluginIndexImage::Icon).err().map(|e| e.code),
            Some(ErrorCode::NotFound),
            "no icon"
        );
        plugins.cache_image("https://example.org/a.png", "data:image/png;base64,AA==");
        assert_eq!(
            image(PluginIndexImage::Screenshot { index: 0 }).expect("cached"),
            "data:image/png;base64,AA=="
        );
    }

    #[test]
    fn plugin_settings_round_trip_through_the_commands() {
        let t = TestApp::new();
        let _fx = TestPlugins::new(&t.app, &t.engine());
        let defaults = plugin_platform_settings(t.engine()).expect("settings");
        assert!(!defaults.block_high_risk);
        assert!(defaults.relay_data_enabled);
        let wanted = PluginPlatformSettings {
            block_high_risk: true,
            relay_data_enabled: false,
            sound_volume: 150,
            sound_muted: true,
        };
        t.block_on(set_platform_settings(t.app.handle(), &t.engine(), wanted))
            .expect("saved");
        assert_eq!(
            plugin_platform_settings(t.engine()).expect("settings"),
            PluginPlatformSettings {
                sound_volume: 100,
                ..wanted
            }
        );
        assert_eq!(plugin_sound_meter(t.engine()), 0.0);

        assert_eq!(
            plugin_side_panel_width(t.engine(), "poll".into()).expect("width"),
            None
        );
        t.block_on(plugin_set_side_panel_width(t.engine(), "poll".into(), 24.0))
            .expect("saved");
        assert_eq!(
            plugin_side_panel_width(t.engine(), "poll".into()).expect("width"),
            Some(24.0)
        );
        assert!(!plugins_shared_supported(t.engine(), 1));
    }

    #[test]
    fn unknown_plugins_have_empty_diagnostics_and_no_updates() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let service = Arc::clone(fx.plugins.service());
        let mut service = service.lock().expect("service");
        let d = diagnostics(&service, "ghost");
        assert_eq!(
            (d.restarts, d.messages_sent, d.cpu_time_ms),
            (0.0, 0.0, 0.0)
        );
        assert!(d.log.is_empty());
        assert!(!d.web_disabled);
        assert_eq!(d.load_issue, None);
        assert!(updates(&mut service).expect("updates").is_empty());
    }

    fn node(component: PluginComponent) -> PluginNode {
        PluginNode {
            component,
            animation: None,
            children: vec![],
        }
    }

    #[test]
    fn ui_actions_are_checked_before_they_reach_the_plugin() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let plugins = &fx.plugins;
        plugins.trees().apply(
            "poll",
            &PluginUiChange::SetTree {
                slot: PluginSlot::Settings,
                nodes: vec![
                    node(PluginComponent::Password {
                        label: "Key".into(),
                        secret: "api-key".into(),
                        action: "save-key".into(),
                        disabled: false,
                        help: None,
                        help_tone: None,
                        error: None,
                    }),
                    node(PluginComponent::FilePicker {
                        label: "File".into(),
                        accept: Vec::new(),
                        action: "pick".into(),
                        disabled: false,
                    }),
                ],
                server_id: None,
            },
        );
        let act = |slot: Option<PluginSlot>, action: &str, value: PluginActionValue| {
            t.block_on(ui_action(
                plugins,
                "poll".into(),
                slot,
                action.into(),
                value,
                Some(1),
            ))
            .expect_err("refused")
            .message
        };
        let text = || PluginActionValue::Text {
            value: "secret".into(),
        };
        assert_eq!(
            act(Some(PluginSlot::Settings), "other", PluginActionValue::None),
            "no such action on screen"
        );
        assert_eq!(
            act(Some(PluginSlot::Settings), "save-key", text()),
            "secrets are not available"
        );
        assert_eq!(
            act(
                Some(PluginSlot::Settings),
                "save-key",
                PluginActionValue::None
            ),
            "wrong value for this action"
        );
        assert_eq!(
            act(
                Some(PluginSlot::Settings),
                "pick",
                PluginActionValue::File { path: "/x".into() }
            ),
            "not permitted"
        );
        let not_running = "the plugin is not running or may not get this";
        assert_eq!(act(None, "roll", PluginActionValue::None), not_running);
        assert_eq!(
            act(Some(PluginSlot::Stage), "roll", PluginActionValue::None),
            "no such action on screen"
        );
    }

    #[test]
    fn closing_the_dialog_ends_it_on_the_host_even_if_the_plugin_is_gone() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let plugins = &fx.plugins;
        let open = PluginUiChange::OpenDialog {
            title: "Poll".into(),
            subtitle: None,
        };
        plugins.trees().apply("poll", &open);
        let send = |input| t.block_on(ui_event(plugins, "poll".into(), input));
        assert!(send(PluginUiInput::DialogClosed).is_err(), "not running");
        assert!(plugins.trees().snapshot().is_empty());

        plugins.trees().apply("poll", &open);
        assert!(
            send(PluginUiInput::SurfaceClosed {
                place: PluginWebviewPlace::Dialog
            })
            .is_err()
        );
        for input in [
            PluginUiInput::ProfileCardOpened { session: 1 },
            PluginUiInput::PanelVisibility {
                visibility: PluginPanelVisibility::Inline,
            },
            PluginUiInput::UserMenuRequested { session: 1 },
            PluginUiInput::WebviewMessage {
                place: PluginWebviewPlace::SidePanel,
                text: "hi".into(),
            },
            PluginUiInput::WebviewGesture {
                place: PluginWebviewPlace::SidePanel,
            },
        ] {
            assert_eq!(
                send(input).err().map(|e| e.code),
                Some(ErrorCode::InvalidInput)
            );
        }
    }

    #[test]
    fn assets_are_only_images_inside_an_installed_plugins_assets() {
        let t = TestApp::new();
        let _fx = TestPlugins::new(&t.app, &t.engine());
        let asset_ = |path: &str| {
            t.block_on(asset(t.app.handle(), "poll".into(), path.into()))
                .err()
                .map(|e| e.code)
        };
        assert_eq!(asset_("assets/a.txt"), Some(ErrorCode::InvalidInput));
        assert_eq!(asset_("../a.png"), Some(ErrorCode::InvalidInput));
        assert_eq!(asset_("assets/icon.png"), Some(ErrorCode::NotFound));
    }

    /// A running developer plugin that shows a panel and a dialog and owns `/roll`.
    const RUNNING: &str = r#","permissions":{"required":["ui.panel","ui.dialog","commands"]},
        "commands":[{"name":"roll","description":"Roll dice","usage":"/roll 2d6"}]"#;

    #[test]
    fn a_running_plugin_gets_the_ui_actions_on_its_screen() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let id = fx.load_dev(&t.engine(), "poll", RUNNING);
        let plugins = &fx.plugins;
        plugins.trees().apply(
            &id,
            &PluginUiChange::SetTree {
                slot: PluginSlot::Settings,
                nodes: vec![
                    node(PluginComponent::TextInput {
                        label: "Bot".into(),
                        value: String::new(),
                        placeholder: String::new(),
                        max_bytes: 64,
                        purpose: PluginInputPurpose::ServerAddress,
                        action: "address".into(),
                        disabled: false,
                        help: None,
                        help_tone: None,
                        error: None,
                    }),
                    node(PluginComponent::FilePicker {
                        label: "File".into(),
                        accept: Vec::new(),
                        action: "pick".into(),
                        disabled: false,
                    }),
                    node(PluginComponent::Toggle {
                        label: "On".into(),
                        value: false,
                        action: "on".into(),
                        disabled: false,
                    }),
                ],
                server_id: None,
            },
        );
        let act = |slot: Option<PluginSlot>, action: &str, value: PluginActionValue| {
            t.block_on(ui_action(
                plugins,
                id.clone(),
                slot,
                action.into(),
                value,
                Some(1),
            ))
            .map_err(|e| e.message)
        };
        let text = |value: &str| PluginActionValue::Text {
            value: value.into(),
        };
        let settings = Some(PluginSlot::Settings);
        assert_eq!(act(None, "roll", text("2d6")), Ok(()));
        assert_eq!(
            act(
                settings.clone(),
                "on",
                PluginActionValue::Boolean { value: true }
            ),
            Ok(())
        );
        assert_eq!(
            act(settings.clone(), "address", text("bot.example.org:8080")),
            Ok(())
        );
        assert!(act(settings.clone(), "address", text("ftp://bot.example.org")).is_err());

        // Files go only to plugins that may send them somewhere (official ones).
        let picked = tempfile::NamedTempFile::new().expect("temp file");
        let path = picked.path().to_string_lossy().into_owned();
        assert_eq!(
            act(settings.clone(), "pick", PluginActionValue::File { path }),
            Err("not permitted".into())
        );
        assert_eq!(
            act(settings, "pick", text("x")),
            Err("wrong value for this action".into())
        );
        // A 1.0 plugin has no stage, so a stage action finds no one to take it.
        let stage_tree = PluginUiChange::StageTree {
            nodes: vec![node(PluginComponent::Toggle {
                label: "Go".into(),
                value: false,
                action: "go".into(),
                disabled: false,
            })],
        };
        plugins.trees().apply(&id, &stage_tree);
        assert_eq!(
            act(Some(PluginSlot::Stage), "go", PluginActionValue::None),
            Err("the plugin is not running or may not get this".into())
        );
        let game = fx.load_dev_with(
            &t.engine(),
            "game",
            "1.1",
            r#","permissions":{"required":["ui.stage"]},"stage":{"title":"Game"}"#,
            crate::plugins::testing::OK_START,
            &[],
        );
        plugins.trees().apply(&game, &stage_tree);
        let played = t.block_on(ui_action(
            plugins,
            game,
            Some(PluginSlot::Stage),
            "go".into(),
            PluginActionValue::Boolean { value: true },
            None,
        ));
        assert_eq!(played, Ok(()));
    }

    #[test]
    fn a_running_plugin_gets_its_ui_events_and_the_dialog_closes_first() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let id = fx.load_dev(&t.engine(), "poll", RUNNING);
        let plugins = &fx.plugins;
        let send = |input| t.block_on(ui_event(plugins, id.clone(), input));
        plugins.trees().apply(
            &id,
            &PluginUiChange::OpenDialog {
                title: "Poll".into(),
                subtitle: None,
            },
        );
        assert_eq!(send(PluginUiInput::DialogClosed), Ok(()));
        assert!(plugins.trees().snapshot().is_empty());
        assert_eq!(
            send(PluginUiInput::PanelVisibility {
                visibility: PluginPanelVisibility::Expanded,
            }),
            Ok(())
        );
        // Session 1 is nobody the plugin may see (no server is focused).
        assert!(send(PluginUiInput::ProfileCardOpened { session: 1 }).is_err());
    }

    #[test]
    fn slash_commands_reach_the_plugin_that_owns_them() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let id = fx.load_dev(&t.engine(), "dice", RUNNING);
        let mut service = fx.plugins.service().lock().expect("service");
        assert_eq!(
            slash_commands(&mut service).expect("commands"),
            vec![PluginCommand {
                plugin_id: id,
                plugin_name: "Test dice".into(),
                name: "roll".into(),
                description: "Roll dice".into(),
                usage: Some("/roll 2d6".into()),
                taken_by: None,
            }]
        );
        assert_eq!(
            run_command(&mut service, "/roll 2d6", Some(1)).expect("ran"),
            PluginCommandOutcome::Plugin
        );
        assert_eq!(
            run_command(&mut service, "/shrug", None).expect("ran"),
            PluginCommandOutcome::Unknown
        );
    }

    #[test]
    fn diagnostics_show_what_a_running_plugin_logged() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        // Logs "nope" (the fixture's text at offset 32) at level info, then starts.
        let start = format!(
            "(call $log (i32.const 1) (i32.const 32) (i32.const 4)) {}",
            crate::plugins::testing::OK_START
        );
        let id = fx.load_dev_with(&t.engine(), "talker", "1.0", "", &start, &[]);
        let service = fx.plugins.service().lock().expect("service");
        let d = diagnostics(&service, &id);
        assert_eq!(
            d.log,
            vec![PluginLogLine {
                level: PluginLogLevel::Info,
                text: "nope".into(),
            }]
        );
        assert_eq!(d.restarts, 0.0);
        assert!(!d.web_disabled);
    }

    #[test]
    fn developer_plugins_are_scored_and_store_scores_need_a_listing() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let id = fx.load_dev(&t.engine(), "poll", RUNNING);
        let score_ = |from| t.block_on(score(&fx.plugins, id.clone(), None, from));
        assert!(matches!(
            score_(PluginScoreSource::Developer),
            Ok(PluginScored::Scored { .. })
        ));
        for from in [PluginScoreSource::Listing, PluginScoreSource::Package] {
            let error = score_(from).expect_err("not listed");
            assert_eq!(
                (error.code, error.message.as_str()),
                (ErrorCode::NotFound, "plugin not in the list")
            );
        }

        let index = |id: &str, versions| (id.to_owned(), listing(id, versions));
        let listed = [
            index(
                "dice",
                serde_json::json!([
                    version("1.0.0", serde_json::json!({})),
                    version("2.0.0", serde_json::json!({"min_mumcord": "99.0"})),
                ]),
            ),
            index(
                "later",
                serde_json::json!([version("2.0.0", serde_json::json!({"min_mumcord": "99.0"}))]),
            ),
            index(
                "alien",
                serde_json::json!([version("1.0.0", serde_json::json!({"api": 99}))]),
            ),
        ];
        let score_of = |id: &str, version: Option<&str>, from| {
            let (_, index) = listed.iter().find(|(i, _)| i == id).expect("listed");
            let index = index.clone();
            fx.plugins
                .service()
                .lock()
                .expect("service")
                .note_index(Source::Official, &index)
                .expect("noted");
            t.block_on(score(
                &fx.plugins,
                id.into(),
                version.map(str::to_owned),
                from,
            ))
        };
        let listing_score = PluginScoreSource::Listing;
        assert_eq!(
            score_of("dice", None, listing_score),
            Ok(PluginScored::Official)
        );
        assert_eq!(
            score_of("dice", Some("2.0.0"), listing_score),
            Ok(PluginScored::Official),
            "a version Mumcord cannot run yet is still scored"
        );
        assert_eq!(
            score_of("later", None, listing_score),
            Ok(PluginScored::Official),
            "the newest version stands in"
        );
        assert_eq!(
            score_of("dice", Some("9.9.9"), listing_score).map_err(|e| e.message),
            Err("version not in the list".into())
        );
        assert!(score_of("alien", None, listing_score).is_err());
        assert_eq!(
            score_of("dice", None, PluginScoreSource::Package).map_err(|e| e.message),
            Err("the package was not downloaded yet".into())
        );
    }

    #[test]
    fn websites_come_from_the_manifest_with_their_translated_purpose() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let extra = r#","permissions":{"required":["net.origins"]},
            "net":{"origins":[{"origin":"https://api.example.org","purpose":"origins.api"}]}"#;
        let i18n = br#"{"origins.api":"Weather data"}"#;
        let id = fx.load_dev_with(
            &t.engine(),
            "weather",
            "1.1",
            extra,
            crate::plugins::testing::OK_START,
            &[("i18n/en.json", i18n)],
        );
        let sites = t
            .block_on(websites_of(&fx.plugins, &t.engine(), id))
            .expect("websites");
        assert_eq!(
            sites.origins,
            vec![PluginWebsite {
                origin: "https://api.example.org".into(),
                purpose: "Weather data".into(),
            }]
        );
        assert!(sites.days.is_empty());
        let missing = t
            .block_on(websites_of(&fx.plugins, &t.engine(), "ghost".into()))
            .expect_err("not installed");
        assert_eq!(missing.code, ErrorCode::NotFound);
    }

    #[test]
    fn assets_of_a_plugin_are_served_and_links_out_of_assets_are_not() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let id = fx.load_dev_with(
            &t.engine(),
            "pics",
            "1.0",
            "",
            crate::plugins::testing::OK_START,
            &[("assets/icon.png", &[1, 2, 3]), ("secret.png", b"no")],
        );
        let get = |path: &str| t.block_on(asset(t.app.handle(), id.clone(), path.into()));
        assert_eq!(
            get("assets/icon.png").expect("served"),
            PluginAsset {
                mime_type: "image/png".into(),
                base64: "AQID".into(),
            }
        );
        #[cfg(unix)]
        {
            let dir = fx
                .plugins
                .service()
                .lock()
                .expect("service")
                .files_dir(&id)
                .expect("folder");
            std::os::unix::fs::symlink(dir.join("secret.png"), dir.join("assets/link.png"))
                .expect("link");
            assert_eq!(
                get("assets/link.png").map_err(|e| e.code),
                Err(ErrorCode::InvalidInput)
            );
        }
    }

    #[test]
    fn the_official_list_freshness_has_its_notice() {
        assert_eq!(
            freshness_of(&Freshness::Fresh),
            (IndexFreshness::Fresh, None)
        );
        assert_eq!(
            freshness_of(&Freshness::NotModified),
            (IndexFreshness::NotModified, None)
        );
        assert_eq!(
            freshness_of(&Freshness::Offline),
            (IndexFreshness::Offline, Some(OFFLINE_TEXT.to_owned()))
        );
        let rejected = mumcord_plugins::registry::RegistryError::InvalidUrl;
        let text = rejected.to_string();
        assert_eq!(
            freshness_of(&Freshness::Rejected(rejected)),
            (IndexFreshness::Rejected, Some(text))
        );
    }

    #[test]
    fn repository_plugins_are_listed_offered_installed_and_updated() {
        use crate::plugins::testing::TestRegistry;
        use mumcord_engine::store::NewPluginRepository;
        use mumcord_engine::store::PluginUpdates;

        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let plugins = &fx.plugins;
        let registry = TestRegistry::start();
        registry.trust(&t.engine());
        let repository_id = {
            let store = t.engine().store_handle();
            let store = store.lock().expect("store");
            let new = NewPluginRepository {
                url: registry.url("repo/index.json"),
                name: "Test Repo".into(),
                public_key: registry.public_key(),
            };
            store.add_plugin_repository(&new, 0).expect("added")
        };
        let mut dice = registry.listing(
            "dice",
            vec![registry.release("dice", "1.0.0", &[], &["notify"])],
        );
        registry.publish("img/icon.png", b"\x89PNG\r\n\x1a\nicon");
        dice["icon"] = serde_json::json!(registry.url("img/icon.png"));
        registry.publish_index(1, vec![dice]);
        let client = registry_client(true).expect("client");
        let list = || {
            let official = mumcord_plugins::registry::Loaded {
                index: store_index(&["poll"]),
                freshness: Freshness::Offline,
            };
            t.block_on(list_index(plugins, &t.engine(), &client, official, "en"))
                .expect("listed")
        };

        let listed = list();
        assert_eq!(listed.freshness, IndexFreshness::Offline);
        assert_eq!(listed.notice.as_deref(), Some(OFFLINE_TEXT));
        let cards: Vec<_> = listed
            .plugins
            .iter()
            .map(|p| (p.id.as_str(), p.source.clone()))
            .collect();
        let repo_source = IndexSource::Repo {
            repository_id: u32::try_from(repository_id).expect("id"),
            name: "Test Repo".into(),
        };
        assert_eq!(
            cards,
            [("poll", IndexSource::Official), ("dice", repo_source)]
        );
        assert_eq!(
            t.engine()
                .settings()
                .expect("settings")
                .plugins_last_official_sequence,
            0,
            "only a fresh list moves the sequence"
        );

        let icon = t
            .block_on(index_image(
                plugins,
                &t.engine(),
                "dice".into(),
                PluginIndexImage::Icon,
            ))
            .expect("icon");
        assert!(icon.starts_with("data:image/png;base64,"));
        assert_eq!(
            plugins.cached_image(&registry.url("img/icon.png")),
            Some(icon)
        );

        let offer = t
            .block_on(install_prepare(plugins, &t.engine(), "dice".into()))
            .expect("offer");
        assert_eq!(
            (offer.id.as_str(), offer.version.as_str()),
            ("dice", "1.0.0")
        );
        assert!(offer.required.is_empty());
        assert_eq!(
            offer.optional,
            [PluginOptionalPermission {
                id: "notify".into(),
                suggested: true
            }]
        );
        assert!(matches!(offer.check, PluginInstallCheck::Ready { .. }));
        assert!(plugins.prepared().is_some());
        // The prompt scores the package it downloaded, without downloading it again.
        let scored = t
            .block_on(score(
                plugins,
                "dice".into(),
                None,
                PluginScoreSource::Package,
            ))
            .expect("scored");
        assert!(matches!(scored, PluginScored::Scored { .. }), "{scored:?}");
        t.block_on(install(
            plugins,
            &t.engine(),
            "dice".into(),
            None,
            vec!["notify".into()],
            PluginVisibilityChoice::Friends,
            true,
        ))
        .expect("installed");
        assert!(plugins.prepared().is_none());
        let installed = || {
            t.block_on(plugins.call(overview))
                .expect("overview")
                .plugins
                .into_iter()
                .find(|p| p.id == "dice")
                .expect("installed")
        };
        assert_eq!(installed().version, "1.0.0");

        // A new version asking for a new permission waits for the user.
        registry.publish_index(
            2,
            vec![registry.listing(
                "dice",
                vec![registry.release("dice", "2.0.0", &["chat.send"], &["notify"])],
            )],
        );
        list();
        let index = plugins.repo_indexes()[0].index.clone();
        let source = Source::Repo { repository_id };
        fx.plugins
            .service()
            .lock()
            .expect("service")
            .plan_updates(&[(source, index)], PluginUpdates::Auto)
            .expect("planned");
        let waiting = t.block_on(plugins.call(updates)).expect("updates");
        assert_eq!(waiting.len(), 1);
        assert_eq!(
            (waiting[0].from.as_str(), waiting[0].to.as_str()),
            ("1.0.0", "2.0.0")
        );
        assert_eq!(
            waiting[0].approval,
            Some(PluginUpdateApproval::NewPermissions {
                permissions: vec!["chat.send".into()]
            })
        );
        assert!(matches!(
            &waiting[0].source,
            PluginSourceInfo::Repo { name, .. } if name == "Test Repo"
        ));
        assert!(
            t.block_on(update_review_prepare(
                plugins,
                &t.engine(),
                "dice".into(),
                "9.0.0".into()
            ))
            .is_err(),
            "no such update"
        );
        t.block_on(update_review_prepare(
            plugins,
            &t.engine(),
            "dice".into(),
            "2.0.0".into(),
        ))
        .expect("the new package is verified for the review");
        t.block_on(apply_update(
            plugins,
            &t.engine(),
            "dice".into(),
            Vec::new(),
        ))
        .expect("updated");
        assert_eq!(installed().version, "2.0.0");
        assert_eq!(
            t.block_on(apply_update(
                plugins,
                &t.engine(),
                "dice".into(),
                Vec::new()
            ))
            .err()
            .map(|e| e.code),
            Some(ErrorCode::InvalidInput),
            "nothing waits any more"
        );
    }

    #[test]
    fn appearance_page_theme_mentions_and_chat_replays_reach_the_plugins() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let plugins = &fx.plugins;
        {
            let mut service = plugins.service().lock().expect("service");
            set_appearance(&mut service, "de", true, false);
            assert_eq!(service.language(), "de");
        }

        let theme = |mode: &str| PluginPageTheme {
            mode: mode.into(),
            tokens: BTreeMap::from([("--mumcord-bg".into(), "#101010".into())]),
        };
        set_page_theme(plugins, theme("dark")).expect("a valid theme");
        let element = plugins.webviews().page_theme_element().expect("kept");
        assert!(element.contains("dark"), "{element}");
        assert_eq!(
            set_page_theme(plugins, theme("purple"))
                .err()
                .map(|e| e.code),
            Some(ErrorCode::InvalidInput)
        );

        assert!(
            plugins_mentioned(t.engine(), 1, 5).is_err(),
            "no connection to tell"
        );
        let replayed = t.block_on(replay_chat(plugins, t.engine().inner().clone(), 1, 0));
        assert!(replayed.is_err(), "no connection: no channel to replay");
    }

    #[test]
    fn a_replayed_line_keeps_its_sender_and_trigger() {
        let line = stored_line(mumcord_engine::plugins::PluginStoredLine {
            message_id: 42,
            sender: mumcord_engine::plugins::PluginPeer {
                session: 0,
                name: "Anna".into(),
                cert_hash: Some("ab".into()),
            },
            text: "!roll 2d6".into(),
            trigger: Some(("roll".into(), "2d6".into())),
        });
        assert_eq!(line.message, 42);
        assert_eq!(
            (line.sender.session, line.sender.name.as_str()),
            (0, "Anna")
        );
        assert_eq!(line.sender.cert_hash.as_deref(), Some("ab"));
        assert!(!line.sender.is_friend);
        assert_eq!(line.text, "!roll 2d6");
        assert_eq!(line.trigger, Some(("roll".into(), "2d6".into())));
    }

    #[test]
    fn a_refused_package_offers_only_its_hard_stop_and_load_issues_keep_their_names() {
        let check = PluginInstallCheck::Refused {
            stop: PluginHardStop::HashMismatch,
            reason: "Damaged".into(),
        };
        let offer = refused_offer("dice", "1.0.0", check.clone());
        assert_eq!(
            (offer.id.as_str(), offer.version.as_str()),
            ("dice", "1.0.0")
        );
        assert!(offer.authors.is_empty() && offer.required.is_empty());
        assert!(offer.optional.is_empty() && offer.origins.is_empty());
        assert!(offer.chat_patterns.is_empty());
        assert_eq!(offer.default_visibility, PluginVisibilityChoice::Everyone);
        assert_eq!(offer.check, check);

        assert_eq!(
            PluginLoadIssue::from(mumcord_plugins::LoadIssue::FieldWithoutPermission {
                field: "app_menu",
                permission: "ui.panel",
            }),
            PluginLoadIssue::FieldWithoutPermission {
                field: "app_menu".into(),
                permission: "ui.panel".into(),
            }
        );
        assert_eq!(
            PluginLoadIssue::from(mumcord_plugins::LoadIssue::RefusedAppMenuLabel),
            PluginLoadIssue::RefusedAppMenuLabel
        );
    }
}
