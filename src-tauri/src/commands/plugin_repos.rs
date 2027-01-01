//! Third-party plugin repositories (spec 06, FR-6.74 – FR-6.76): add, list, switch on or off,
//! remove and review a key change. The UI never fetches anything itself; every address is
//! checked and fetched here.

use mumcord_engine::Engine;
use mumcord_engine::store::{Error as StoreError, NewPluginRepository, PluginRepository};
use mumcord_plugins::registry::{
    RepoOutcome, RepositoryInfo, fetch_repository, key_fingerprint, preview_repository,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Runtime, State};
use tauri_specta::Event;

use super::plugins::{plugins_of, registry_client, registry_error};
use super::types::{ApiError, ApiResult, ErrorCode};
use crate::plugins::Plugins;
use crate::plugins::suggestions::ensure_index;
use std::sync::Arc;

/// `paused_reason` the update check stores after a key change (FR-6.75).
const KEY_CHANGED: &str = "key-changed";

/// One added repository as the Repositories tab shows it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryView {
    pub id: u32,
    pub url: String,
    pub name: String,
    /// The pinned key's id, e.g. `1CB49831E26E61AD`.
    pub fingerprint: String,
    pub enabled: bool,
    /// Paused after the repository started signing with another key.
    pub key_changed: bool,
    /// Milliseconds since the epoch of the last successful check.
    pub last_checked: Option<f64>,
    /// Plugins installed from this repository.
    pub installed_plugins: u32,
}

/// What the Add dialog shows before the user confirms (FR-6.74).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryPreview {
    pub url: String,
    pub name: String,
    pub homepage: Option<String>,
    pub contact: Option<String>,
    pub fingerprint: String,
    pub plugin_count: u32,
    /// Entries left out of the list, as plain-text notes (FR-6.76).
    pub notes: Vec<String>,
}

/// The key a paused repository signs with now (FR-6.75).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct KeyChangeReview {
    pub name: String,
    pub old_fingerprint: String,
    pub new_fingerprint: String,
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::InvalidInput, message)
}

fn store_error(error: StoreError) -> ApiError {
    match error {
        StoreError::TooManyPluginRepositories { .. } | StoreError::DuplicatePluginRepository => {
            invalid(error.to_string())
        }
        other => ApiError::new(ErrorCode::Internal, other.to_string()),
    }
}

fn repository_id(id: u32) -> i64 {
    i64::from(id)
}

fn source_of(id: i64) -> String {
    format!("repo:{id}")
}

fn find(engine: &Engine, id: u32) -> ApiResult<PluginRepository> {
    let store = engine.store_handle();
    let store = store
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    store
        .plugin_repositories()
        .map_err(store_error)?
        .into_iter()
        .find(|r| r.id == repository_id(id))
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "no such repository"))
}

fn view(repository: &PluginRepository, installed_plugins: usize) -> RepositoryView {
    RepositoryView {
        id: u32::try_from(repository.id).unwrap_or(u32::MAX),
        url: repository.url.clone(),
        name: repository.name.clone(),
        fingerprint: key_fingerprint(&repository.public_key).unwrap_or_default(),
        enabled: repository.enabled,
        key_changed: repository.paused_reason.as_deref() == Some(KEY_CHANGED),
        #[allow(clippy::cast_precision_loss)]
        last_checked: repository.last_checked.map(|t| t as f64),
        installed_plugins: count(installed_plugins),
    }
}

fn preview_of(preview: mumcord_plugins::registry::RepoPreview) -> RepositoryPreview {
    let RepositoryInfo {
        name,
        homepage,
        contact,
        ..
    } = preview.info;
    RepositoryPreview {
        url: preview.url,
        name,
        homepage,
        contact,
        fingerprint: preview.fingerprint,
        plugin_count: count(preview.plugin_count),
        notes: preview.ignored.iter().map(ToString::to_string).collect(),
    }
}

/// Fetches the repository and checks it against the official list (FR-6.76).
async fn preview<R: Runtime>(
    app: &AppHandle<R>,
    engine: &Engine,
    url: &str,
    expected_key: Option<&str>,
) -> ApiResult<mumcord_plugins::registry::RepoPreview> {
    let plugins = plugins_of(app)?;
    ensure_index(&plugins, engine).await;
    let official: Vec<String> = plugins
        .index()
        .as_ref()
        .map(|i| i.plugins.iter().map(|p| p.id.clone()).collect())
        .unwrap_or_default();
    let client = registry_client(engine.settings()?.developer_mode)?;
    preview_repository(&client, url, expected_key, &|id| {
        official.iter().any(|o| o == id)
    })
    .await
    .map_err(registry_error)
}

fn installed_per_repository(engine: &Engine) -> ApiResult<Vec<String>> {
    let store = engine.store_handle();
    let store = store
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Ok(store
        .plugins()
        .map_err(store_error)?
        .into_iter()
        .filter(|p| p.removed_at.is_none())
        .map(|p| p.source)
        .collect())
}

/// Turns off the plugins that came from `repository` (FR-6.75). A plugin that cannot be turned
/// off is logged, not fatal: the repository change itself has already happened.
async fn turn_off_plugins<R: Runtime>(
    app: &AppHandle<R>,
    engine: &Engine,
    repository: i64,
) -> ApiResult<()> {
    let ids = enabled_plugins_of(engine, repository)?;
    let plugins = plugins_of(app)?;
    for id in ids {
        let target = id.clone();
        if let Err(error) = plugins
            .call(move |service| service.set_enabled(&target, false))
            .await
        {
            tracing::warn!(plugin = %id, %error, "turning off a plugin of a repository failed");
        }
    }
    Ok(())
}

/// The installed plugins from `repository` that are switched on.
fn enabled_plugins_of(engine: &Engine, repository: i64) -> ApiResult<Vec<String>> {
    let source = source_of(repository);
    let store = engine.store_handle();
    let store = store
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Ok(store
        .plugins()
        .map_err(store_error)?
        .into_iter()
        .filter(|p| p.removed_at.is_none() && p.enabled && p.source == source)
        .map(|p| p.id)
        .collect())
}

/// Stores a verified repository with its key pinned.
fn add_checked(
    engine: &Engine,
    checked: &mumcord_plugins::registry::RepoPreview,
    expected_key: Option<&str>,
) -> ApiResult<RepositoryView> {
    let new = NewPluginRepository {
        url: checked.url.clone(),
        name: checked.info.name.clone(),
        public_key: checked.info.public_key.clone(),
    };
    let now = now_millis();
    let (id, repository) = {
        let store = engine.store_handle();
        let store = store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let id = store
            .add_plugin_repository(&new, now)
            .map_err(store_error)?;
        // The preview already rejected a key that differs, so any entered key matched.
        let key_entered = expected_key.is_some_and(|k| !k.trim().is_empty());
        if key_entered {
            store
                .set_plugin_repository_expected_key_matched(id, true)
                .map_err(store_error)?;
        }
        let repository = store
            .plugin_repositories()
            .map_err(store_error)?
            .into_iter()
            .find(|r| r.id == id)
            .ok_or_else(|| ApiError::new(ErrorCode::Internal, "the repository vanished"))?;
        (id, repository)
    };
    tracing::info!(repository = id, "added a plugin repository");
    Ok(view(&repository, 0))
}

/// Stores the switch of repository `id` and returns its row id. A repository paused for a key
/// change is only switched on through `plugin_repo_accept_key`.
fn store_enabled(engine: &Engine, id: u32, enabled: bool) -> ApiResult<i64> {
    let repository = find(engine, id)?;
    if enabled && repository.paused_reason.as_deref() == Some(KEY_CHANGED) {
        return Err(invalid("review the key change first"));
    }
    let store = engine.store_handle();
    let store = store
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    store
        .set_plugin_repository_enabled(repository.id, enabled)
        .map_err(store_error)?;
    Ok(repository.id)
}

fn forget(engine: &Engine, repository: i64) -> ApiResult<()> {
    let store = engine.store_handle();
    let store = store
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    store
        .remove_plugin_repository(repository)
        .map_err(store_error)
}

fn key_change_review(
    repository: PluginRepository,
    outcome: RepoOutcome,
) -> ApiResult<KeyChangeReview> {
    let new_key = match outcome {
        RepoOutcome::KeyChanged { new_key, .. } | RepoOutcome::Rotated { new_key, .. } => new_key,
        RepoOutcome::Loaded(_) => return Err(invalid("the repository key did not change")),
    };
    Ok(KeyChangeReview {
        name: repository.name,
        old_fingerprint: key_fingerprint(&repository.public_key).unwrap_or_default(),
        new_fingerprint: key_fingerprint(&new_key).unwrap_or_default(),
    })
}

fn pin_key(engine: &Engine, repository: i64, key: &str) -> ApiResult<()> {
    let now = now_millis();
    {
        let store = engine.store_handle();
        let store = store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        store
            .replace_plugin_repository_key(repository, key, now)
            .map_err(store_error)?;
    }
    tracing::info!(repository, "pinned a new repository key");
    Ok(())
}

fn announce_change<R: Runtime>(app: &AppHandle<R>) {
    if let Err(error) = (crate::plugins::PluginsChanged {}).emit(app) {
        tracing::warn!(%error, "announcing the repository change failed");
    }
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

/// Every added repository, oldest first.
#[tauri::command]
pub async fn plugin_repos_list(engine: State<'_, Engine>) -> ApiResult<Vec<RepositoryView>> {
    let sources = installed_per_repository(&engine)?;
    let repositories = {
        let store = engine.store_handle();
        let store = store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        store.plugin_repositories().map_err(store_error)?
    };
    Ok(repositories
        .iter()
        .map(|r| {
            let source = source_of(r.id);
            view(r, sources.iter().filter(|s| **s == source).count())
        })
        .collect())
}

/// Fetches a repository for the Add dialog without adding it. With an "Expected key" the
/// repository must be signed with exactly that key.
#[tauri::command]
pub async fn plugin_repo_preview(
    app: AppHandle,
    engine: State<'_, Engine>,
    url: String,
    expected_key: Option<String>,
) -> ApiResult<RepositoryPreview> {
    preview(&app, &engine, &url, expected_key.as_deref())
        .await
        .map(preview_of)
}

/// Adds the repository and pins the key it is signed with (trust on first use). The repository
/// is fetched again, so what is pinned is what was verified just now.
#[tauri::command]
pub async fn plugin_repo_add(
    app: AppHandle,
    engine: State<'_, Engine>,
    url: String,
    expected_key: Option<String>,
) -> ApiResult<RepositoryView> {
    add(&app, &engine, &url, expected_key.as_deref()).await
}

async fn add<R: Runtime>(
    app: &AppHandle<R>,
    engine: &Engine,
    url: &str,
    expected_key: Option<&str>,
) -> ApiResult<RepositoryView> {
    let checked = preview(app, engine, url, expected_key).await?;
    let added = add_checked(engine, &checked, expected_key)?;
    announce_change(app);
    Ok(added)
}

/// Switches a repository on or off. Off turns its plugins off too (FR-6.75). Switching on a
/// repository that was paused for a key change goes through `plugin_repo_accept_key`.
#[tauri::command]
pub async fn plugin_repo_set_enabled(
    app: AppHandle,
    engine: State<'_, Engine>,
    id: u32,
    enabled: bool,
) -> ApiResult<()> {
    set_enabled(&app, &engine, id, enabled).await
}

async fn set_enabled<R: Runtime>(
    app: &AppHandle<R>,
    engine: &Engine,
    id: u32,
    enabled: bool,
) -> ApiResult<()> {
    let repository = store_enabled(engine, id, enabled)?;
    if !enabled {
        turn_off_plugins(app, engine, repository).await?;
    }
    announce_change(app);
    Ok(())
}

/// Removes a repository. Its plugins are turned off and stay installed, so the user can still
/// export or delete their data; they get no updates any more.
#[tauri::command]
pub async fn plugin_repo_remove(
    app: AppHandle,
    engine: State<'_, Engine>,
    id: u32,
) -> ApiResult<()> {
    remove(&app, &engine, id).await
}

async fn remove<R: Runtime>(app: &AppHandle<R>, engine: &Engine, id: u32) -> ApiResult<()> {
    let repository = find(engine, id)?;
    turn_off_plugins(app, engine, repository.id).await?;
    forget(engine, repository.id)?;
    announce_change(app);
    Ok(())
}

/// Looks at the key a paused repository signs with now (key-change dialog, FR-6.75).
#[tauri::command]
pub async fn plugin_repo_review_key(
    app: AppHandle,
    engine: State<'_, Engine>,
    id: u32,
) -> ApiResult<KeyChangeReview> {
    review_key(&plugins_of(&app)?, &engine, id).await
}

async fn review_key(
    plugins: &Arc<Plugins>,
    engine: &Engine,
    id: u32,
) -> ApiResult<KeyChangeReview> {
    let repository = find(engine, id)?;
    ensure_index(plugins, engine).await;
    let official: Vec<String> = plugins
        .index()
        .as_ref()
        .map(|i| i.plugins.iter().map(|p| p.id.clone()).collect())
        .unwrap_or_default();
    let client = registry_client(engine.settings()?.developer_mode)?;
    let settings = engine.settings()?;
    let dir = plugins
        .registry_cache()
        .join(format!("repo-{}", repository.id));
    let outcome = fetch_repository(
        &client,
        &dir,
        &repository,
        &|id| official.iter().any(|o| o == id),
        settings.plugin_registry_cache,
    )
    .await
    .map_err(registry_error)?;
    key_change_review(repository, outcome)
}

/// The user trusts the new key: pins it and switches the repository back on. The key is read
/// again from the repository, not taken from the UI.
#[tauri::command]
pub async fn plugin_repo_accept_key(
    app: AppHandle,
    engine: State<'_, Engine>,
    id: u32,
) -> ApiResult<()> {
    accept_key(&app, &engine, id).await
}

async fn accept_key<R: Runtime>(app: &AppHandle<R>, engine: &Engine, id: u32) -> ApiResult<()> {
    let repository = find(engine, id)?;
    let checked = preview(app, engine, &repository.url, None).await?;
    pin_key(engine, repository.id, &checked.info.public_key)?;
    announce_change(app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestApp;

    fn repository(paused: Option<&str>) -> PluginRepository {
        PluginRepository {
            id: 3,
            url: "https://example.org/index.json".into(),
            name: "Example".into(),
            public_key: String::new(),
            pinned_at: 0,
            enabled: paused.is_none(),
            paused_reason: paused.map(str::to_owned),
            last_sequence: 0,
            last_checked: None,
            expected_key_matched: false,
        }
    }

    const KEY_A: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
    const KEY_B: &str = "RWStYW7iMZi0HAbHe+TL+GQ4NH70MYE6hJMKZDGGvpbqucV6UpbYwVXz";

    fn checked(url: &str, key: &str) -> mumcord_plugins::registry::RepoPreview {
        mumcord_plugins::registry::RepoPreview {
            url: url.into(),
            info: RepositoryInfo {
                name: "Friends' plugins".into(),
                homepage: Some("https://example.org".into()),
                contact: None,
                public_key: key.into(),
            },
            fingerprint: key_fingerprint(key).expect("fingerprint"),
            plugin_count: 4,
            ignored: vec![mumcord_plugins::registry::Ignored {
                id: "mumcord-chat".into(),
                reason: mumcord_plugins::registry::IgnoredReason::ReservedPrefix,
            }],
        }
    }

    fn plugin(
        id: &str,
        source: &str,
        enabled: bool,
        removed: bool,
    ) -> mumcord_engine::store::PluginRecord {
        mumcord_engine::store::PluginRecord {
            id: id.into(),
            version: "1.0.0".into(),
            previous_version: None,
            source: source.into(),
            sha256: None,
            author_key: None,
            enabled,
            disabled_reason: None,
            visibility: mumcord_engine::store::PluginVisibility::Everyone,
            granted: Vec::new(),
            pinned: false,
            notifications: false,
            removed_at: removed.then_some(1),
            installed_at: 0,
        }
    }

    fn save(t: &TestApp, record: &mumcord_engine::store::PluginRecord) {
        let store = t.engine().store_handle();
        store
            .lock()
            .expect("store")
            .save_plugin(record)
            .expect("save");
    }

    #[test]
    fn the_add_dialog_shows_name_key_and_left_out_entries() {
        let shown = preview_of(checked("https://example.org/index.json", KEY_A));
        assert_eq!(shown.name, "Friends' plugins");
        assert_eq!(shown.homepage.as_deref(), Some("https://example.org"));
        assert_eq!(
            shown.fingerprint,
            key_fingerprint(KEY_A).expect("fingerprint")
        );
        assert_eq!(shown.plugin_count, 4);
        assert_eq!(shown.notes.len(), 1);
        assert!(shown.notes[0].contains("mumcord-chat"));
    }

    #[test]
    fn added_repositories_are_listed_with_their_installed_plugins() {
        let t = TestApp::new();
        let a = add_checked(
            &t.engine(),
            &checked("https://a.example/index.json", KEY_A),
            None,
        )
        .expect("add a");
        assert_eq!(a.name, "Friends' plugins");
        assert_eq!(a.fingerprint, key_fingerprint(KEY_A).expect("fingerprint"));
        assert!(a.enabled);
        assert!(!a.key_changed);
        assert_eq!(a.installed_plugins, 0);
        let b = add_checked(
            &t.engine(),
            &checked("https://b.example/index.json", KEY_B),
            Some(KEY_B),
        )
        .expect("add b");
        let matched = find(&t.engine(), b.id).expect("find b");
        assert!(matched.expected_key_matched);
        assert!(
            !find(&t.engine(), a.id)
                .expect("find a")
                .expected_key_matched
        );

        let again = add_checked(
            &t.engine(),
            &checked("https://a.example/index.json", KEY_A),
            None,
        )
        .expect_err("duplicate");
        assert_eq!(again.code, ErrorCode::InvalidInput);

        let a_source = source_of(i64::from(a.id));
        save(&t, &plugin("one", &a_source, true, false));
        save(&t, &plugin("two", &a_source, false, false));
        save(&t, &plugin("gone", &a_source, true, true));
        save(&t, &plugin("official", "official", true, false));

        let listed = t.block_on(plugin_repos_list(t.engine())).expect("list");
        let counts: Vec<(u32, u32)> = listed.iter().map(|r| (r.id, r.installed_plugins)).collect();
        assert_eq!(counts, [(a.id, 2), (b.id, 0)]);
        assert_eq!(
            enabled_plugins_of(&t.engine(), i64::from(a.id)).expect("enabled"),
            ["one"]
        );
    }

    #[test]
    fn a_repository_paused_for_a_key_change_is_switched_on_only_by_accepting_the_key() {
        let t = TestApp::new();
        let added = add_checked(
            &t.engine(),
            &checked("https://a.example/index.json", KEY_A),
            None,
        )
        .expect("add");
        store_enabled(&t.engine(), added.id, false).expect("off");
        assert!(!find(&t.engine(), added.id).expect("find").enabled);
        store_enabled(&t.engine(), added.id, true).expect("on");
        assert!(find(&t.engine(), added.id).expect("find").enabled);

        {
            let store = t.engine().store_handle();
            store
                .lock()
                .expect("store")
                .pause_plugin_repository(i64::from(added.id), KEY_CHANGED)
                .expect("pause");
        }
        let listed = t.block_on(plugin_repos_list(t.engine())).expect("list");
        assert!(listed[0].key_changed);
        assert!(!listed[0].enabled);
        let refused = store_enabled(&t.engine(), added.id, true).expect_err("refused");
        assert_eq!(refused.code, ErrorCode::InvalidInput);

        pin_key(&t.engine(), i64::from(added.id), KEY_B).expect("pin");
        let accepted = find(&t.engine(), added.id).expect("find");
        assert_eq!(accepted.public_key, KEY_B);
        assert!(accepted.enabled);
        assert_eq!(accepted.paused_reason, None);
    }

    #[test]
    fn a_removed_repository_is_gone() {
        let t = TestApp::new();
        let added = add_checked(
            &t.engine(),
            &checked("https://a.example/index.json", KEY_A),
            None,
        )
        .expect("add");
        forget(&t.engine(), i64::from(added.id)).expect("remove");
        assert!(
            t.block_on(plugin_repos_list(t.engine()))
                .expect("list")
                .is_empty()
        );
        let missing = find(&t.engine(), added.id).expect_err("gone");
        assert_eq!(missing.code, ErrorCode::NotFound);
        let missing = store_enabled(&t.engine(), added.id, true).expect_err("gone");
        assert_eq!(missing.code, ErrorCode::NotFound);
    }

    #[test]
    fn the_key_review_names_the_old_and_the_new_key() {
        let mut paused = repository(Some(KEY_CHANGED));
        paused.public_key = KEY_A.into();
        let review = key_change_review(
            paused,
            RepoOutcome::KeyChanged {
                new_key: KEY_B.into(),
                fingerprint: String::new(),
            },
        )
        .expect("review");
        assert_eq!(review.name, "Example");
        assert_eq!(review.old_fingerprint, key_fingerprint(KEY_A).expect("a"));
        assert_eq!(review.new_fingerprint, key_fingerprint(KEY_B).expect("b"));
        assert_ne!(review.old_fingerprint, review.new_fingerprint);
    }

    #[test]
    fn too_many_repositories_is_an_input_error_and_others_are_internal() {
        let too_many = store_error(StoreError::TooManyPluginRepositories { max: 10 });
        assert_eq!(too_many.code, ErrorCode::InvalidInput);
        let other = store_error(StoreError::RollbackUnavailable);
        assert_eq!(other.code, ErrorCode::Internal);
    }

    #[test]
    fn only_a_key_change_counts_as_key_changed() {
        assert!(view(&repository(Some(KEY_CHANGED)), 0).key_changed);
        assert!(!view(&repository(Some("other")), 0).key_changed);
        assert!(!view(&repository(None), 2).key_changed);
        assert_eq!(view(&repository(None), 2).installed_plugins, 2);
    }

    use crate::commands::plugins::{PluginVisibilityChoice, install, list_index, overview};
    use crate::plugins::testing::{TestPlugins, TestRegistry, capture, taken};
    use mumcord_plugins::registry::{Freshness, Index, IndexKind, Loaded};

    /// An official list without plugins, as if just fetched.
    fn no_official_plugins() -> Loaded {
        let bytes = br#"{"format": 1, "sequence": 4, "plugins": []}"#;
        Loaded {
            index: Index::parse(bytes, &IndexKind::Official).expect("index"),
            freshness: Freshness::Fresh,
        }
    }

    #[test]
    fn a_repository_is_added_switched_paused_for_a_new_key_accepted_and_removed() {
        let t = TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let mut registry = TestRegistry::start();
        registry.trust(&t.engine());
        {
            // The official list comes from the test server too, which has none: no network.
            let store = t.engine().store_handle();
            let store = store.lock().expect("store");
            let mut settings = store.settings().expect("settings");
            settings.plugins_mirror_url = Some(registry.url("official/"));
            store.save_settings(&settings).expect("saved");
        }
        let changed = capture::<crate::plugins::PluginsChanged>(&t.app);
        let release = registry.release("dice", "1.0.0", &[], &[]);
        let url = registry.publish_index(1, vec![registry.listing("dice", vec![release])]);
        let app = t.app.handle();

        let other =
            minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
                .expect("key");
        let wrong = t.block_on(add(app, &t.engine(), &url, Some(&other.pk.to_base64())));
        assert!(wrong.is_err(), "the expected key must match");
        let added = t
            .block_on(add(app, &t.engine(), &url, Some(&registry.public_key())))
            .expect("added");
        assert_eq!((added.name.as_str(), added.enabled), ("Test Repo", true));
        assert_eq!(taken(&changed).len(), 1);
        assert!(fx.plugins.index().is_none(), "no official list was served");

        // The store lists the repository's plugin and installs it from there.
        let client = registry_client(true).expect("client");
        let listed = t
            .block_on(list_index(
                &fx.plugins,
                &t.engine(),
                &client,
                no_official_plugins(),
                "en",
            ))
            .expect("listed");
        assert_eq!(listed.plugins.len(), 1);
        assert_eq!(listed.plugins[0].id, "dice");
        assert_eq!(
            t.engine()
                .settings()
                .expect("s")
                .plugins_last_official_sequence,
            4
        );
        t.block_on(install(
            &fx.plugins,
            &t.engine(),
            "dice".into(),
            None,
            Vec::new(),
            PluginVisibilityChoice::Everyone,
            true,
        ))
        .expect("installed");
        let enabled = || {
            let listed = t.block_on(fx.plugins.call(overview)).expect("overview");
            listed
                .plugins
                .iter()
                .find(|p| p.id == "dice")
                .map(|p| p.enabled)
        };
        assert_eq!(enabled(), Some(true));
        let list = || t.block_on(plugin_repos_list(t.engine())).expect("list");
        assert_eq!(list()[0].installed_plugins, 1);

        // Off turns its plugins off; on again leaves them off.
        let id = added.id;
        t.block_on(set_enabled(app, &t.engine(), id, false))
            .expect("off");
        assert_eq!(enabled(), Some(false));
        assert!(!list()[0].enabled);
        t.block_on(set_enabled(app, &t.engine(), id, true))
            .expect("on");
        assert!(list()[0].enabled);
        assert_eq!(
            t.block_on(review_key(&fx.plugins, &t.engine(), id))
                .err()
                .map(|e| e.code),
            Some(ErrorCode::InvalidInput),
            "the key did not change"
        );

        // A new key without a rotation pauses the repository until the user accepts it.
        let old = registry.public_key();
        registry.key = other;
        registry.publish_index(2, Vec::new());
        t.block_on(list_index(
            &fx.plugins,
            &t.engine(),
            &client,
            no_official_plugins(),
            "en",
        ))
        .expect("listed");
        assert!(list()[0].key_changed);
        assert!(t.block_on(set_enabled(app, &t.engine(), id, true)).is_err());
        let review = t
            .block_on(review_key(&fx.plugins, &t.engine(), id))
            .expect("review");
        assert_eq!(review.name, "Test Repo");
        assert_eq!(
            review.old_fingerprint,
            key_fingerprint(&old).expect("fingerprint")
        );
        assert_eq!(
            review.new_fingerprint,
            key_fingerprint(&registry.public_key()).expect("fingerprint")
        );
        taken(&changed);
        t.block_on(accept_key(app, &t.engine(), id))
            .expect("accepted");
        let accepted = &list()[0];
        assert!(!accepted.key_changed);
        assert_eq!(review.new_fingerprint, accepted.fingerprint);
        assert_eq!(taken(&changed).len(), 1);

        t.block_on(remove(app, &t.engine(), id)).expect("removed");
        assert!(list().is_empty());
        assert_eq!(enabled(), Some(false), "its plugins stay installed, off");
        assert!(t.block_on(remove(app, &t.engine(), id)).is_err());
    }
}
