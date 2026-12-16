//! Server-suggested plugins (FR-6.77–6.79): a registered bot's `mumcord.srvplugins` list goes
//! through the B34 logic and the survivors reach the notification centre. Nothing is ever
//! sent back to the bot.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use mumcord_engine::plugins::PluginPeer;
use mumcord_engine::{Engine, ServerId};
use mumcord_plugins::registry::{Client, UrlPolicy, fetch_official, official_base};
use mumcord_plugins::service::cached_revocations;
use mumcord_plugins::suggestions::{self, Environment, Suggestion, SuggestionSource};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Runtime, State};
use tauri_specta::Event;

use super::{Plugins, identity_of};
use crate::commands::types::{
    ApiError, ApiResult, ErrorCode, ServerId as ApiServerId, to_api_server_id, to_engine_server_id,
};

/// Where a suggested plugin comes from.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PluginSuggestionSource {
    /// The official list: Install or Details.
    Official { version: String },
    /// A third-party repository: opens the Add repository dialog with `key` as Expected key.
    Repository { url: String, key: Option<String> },
}

/// `plugins://suggestion`: the server suggests a plugin. Every text is untrusted plain text.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "plugins://suggestion")]
pub struct PluginSuggestion {
    pub server_id: ApiServerId,
    pub plugin: String,
    /// The plugin's name from the official list; the id for third-party plugins.
    pub name: String,
    /// Why the server suggests it, written by the server.
    pub reason: String,
    /// The announcement number as text (a new one makes "Not now" lapse).
    pub seq: String,
    pub source: PluginSuggestionSource,
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

/// Makes sure the official list is known; the UI may not have opened the store yet. A cached
/// copy is good enough, so an offline start still resolves suggestions.
pub(crate) async fn ensure_index(plugins: &Arc<Plugins>, engine: &Engine) {
    if plugins.index().is_some() {
        return;
    }
    let result = async {
        let settings = engine.settings().map_err(|e| e.to_string())?;
        let client =
            Client::new(UrlPolicy::new(settings.developer_mode)).map_err(|e| e.to_string())?;
        let base =
            official_base(settings.plugins_mirror_url.as_deref()).map_err(|e| e.to_string())?;
        let cache = plugins.registry_cache().join("official");
        std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
        let last_seen = u64::try_from(settings.plugins_last_official_sequence)
            .ok()
            .filter(|s| *s > 0);
        fetch_official(
            &client,
            &cache,
            &base,
            last_seen,
            settings.plugin_registry_cache,
        )
        .await
        .map_err(|e| e.to_string())
    }
    .await;
    match result {
        Ok(loaded) => *plugins.index() = Some(loaded.index),
        Err(e) => tracing::info!(error = %e, "official plugin list unavailable for suggestions"),
    }
}

/// Handles one `mumcord.srvplugins` message from the pinned, registered sender.
pub async fn handle<R: Runtime>(
    app: &AppHandle<R>,
    plugins: &Arc<Plugins>,
    engine: &Engine,
    server: ServerId,
    sender: PluginPeer,
    data: Vec<u8>,
) {
    let Some(pin) = sender.cert_hash else {
        return;
    };
    let settings = match engine.settings() {
        Ok(settings) => settings,
        Err(e) => {
            tracing::warn!(error = %e, "reading settings for plugin suggestions failed");
            return;
        }
    };
    let Some(announcement) = suggestions::parse(&data, settings.developer_mode) else {
        return;
    };
    let Some(identity) = identity_of(app, Some(server)).await else {
        return;
    };
    ensure_index(plugins, engine).await;
    let installed: Vec<String> = match plugins
        .call(|s| Ok(s.list()?.into_iter().map(|p| p.id).collect()))
        .await
    {
        Ok(ids) => ids,
        Err(e) => {
            tracing::warn!(error = %e.message, "listing plugins for suggestions failed");
            return;
        }
    };
    let language = settings.language.clone().unwrap_or_else(|| "en".to_owned());
    let store = engine.store_handle();
    let worker = Arc::clone(plugins);
    let processed = tauri::async_runtime::spawn_blocking(move || {
        let revoked = cached_revocations(&worker.registry_cache().join("official"));
        let index = worker.index();
        let is_installed = |id: &str| installed.iter().any(|i| i == id);
        let app_version = super::app_version();
        let env = Environment {
            index: index.as_ref(),
            revoked: &revoked,
            installed: &is_installed,
            app: &app_version,
        };
        let store = store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let shown = suggestions::process(
            &store,
            server,
            identity,
            &pin,
            &announcement,
            &env,
            now_millis(),
        )?;
        Ok::<_, mumcord_engine::store::Error>(
            shown
                .into_iter()
                .map(|s| {
                    let name = index
                        .as_ref()
                        .and_then(|i| i.plugin(&s.plugin_id))
                        .map_or_else(|| s.plugin_id.clone(), |p| p.name(&language).to_owned());
                    (s, name)
                })
                .collect::<Vec<_>>(),
        )
    })
    .await;
    let shown = match processed {
        Ok(Ok(shown)) => shown,
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "processing plugin suggestions failed");
            return;
        }
        Err(e) => {
            tracing::warn!(error = %e, "processing plugin suggestions failed");
            return;
        }
    };
    for (suggestion, name) in shown {
        let event = notice(server, suggestion, name);
        if let Err(e) = event.emit(app) {
            tracing::warn!(error = %e, "emitting a plugin suggestion failed");
        }
    }
}

fn notice(server: ServerId, suggestion: Suggestion, name: String) -> PluginSuggestion {
    PluginSuggestion {
        server_id: to_api_server_id(server),
        plugin: suggestion.plugin_id,
        name,
        reason: suggestion.reason,
        seq: suggestion.seq.to_string(),
        source: match suggestion.source {
            SuggestionSource::Official { version } => PluginSuggestionSource::Official { version },
            SuggestionSource::Repository { url, key } => {
                PluginSuggestionSource::Repository { url, key }
            }
        },
    }
}

async fn identity_for<R: Runtime>(
    app: &AppHandle<R>,
    server_id: ApiServerId,
) -> ApiResult<(ServerId, mumcord_engine::IdentityId)> {
    let server = to_engine_server_id(server_id);
    identity_of(app, Some(server))
        .await
        .map(|identity| (server, identity))
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "no identity for this server"))
}

/// "Not now": the suggestion stays hidden until the server's list changes or 30 days pass.
#[tauri::command]
pub async fn plugin_suggestion_not_now(
    app: AppHandle,
    engine: State<'_, Engine>,
    server_id: ApiServerId,
    plugin: String,
) -> ApiResult<()> {
    not_now(&app, &engine, server_id, &plugin).await
}

async fn not_now<R: Runtime>(
    app: &AppHandle<R>,
    engine: &Engine,
    server_id: ApiServerId,
    plugin: &str,
) -> ApiResult<()> {
    let (server, identity) = identity_for(app, server_id).await?;
    let store = engine.store_handle();
    let store = store
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    suggestions::not_now(&store, server, identity, plugin, now_millis())
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))
}

/// "Don't ask again for this server".
#[tauri::command]
pub async fn plugin_suggestions_dismiss_server(
    app: AppHandle,
    engine: State<'_, Engine>,
    server_id: ApiServerId,
) -> ApiResult<()> {
    dismiss_server(&app, &engine, server_id).await
}

async fn dismiss_server<R: Runtime>(
    app: &AppHandle<R>,
    engine: &Engine,
    server_id: ApiServerId,
) -> ApiResult<()> {
    let (server, identity) = identity_for(app, server_id).await?;
    let store = engine.store_handle();
    let store = store
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    suggestions::dismiss_server(&store, server, identity)
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))
}

/// The user installed a plugin from a suggestion: remember it, so the suggestion does not come
/// back if the plugin is removed before the server's next announcement (AC-6.26).
#[tauri::command]
pub async fn plugin_suggestion_installed(
    app: AppHandle,
    engine: State<'_, Engine>,
    server_id: ApiServerId,
    plugin: String,
) -> ApiResult<()> {
    installed_from_suggestion(&app, &engine, server_id, &plugin).await
}

async fn installed_from_suggestion<R: Runtime>(
    app: &AppHandle<R>,
    engine: &Engine,
    server_id: ApiServerId,
    plugin: &str,
) -> ApiResult<()> {
    let (server, identity) = identity_for(app, server_id).await?;
    let store = engine.store_handle();
    let store = store
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    record_installed(&store, server, identity, plugin)
}

fn record_installed(
    store: &mumcord_engine::store::Store,
    server: ServerId,
    identity: mumcord_engine::IdentityId,
    plugin: &str,
) -> ApiResult<()> {
    suggestions::mark_installed(store, server, identity, plugin)
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_install_from_a_suggestion_is_remembered() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = mumcord_engine::store::Store::open(dir.path()).expect("store");
        let server = store
            .add_server(&mumcord_engine::store::NewServer::new(
                "A",
                "localhost",
                "Tester",
            ))
            .expect("server")
            .id;
        let identity = store
            .add_identity(&mumcord_engine::store::NewIdentity::new(
                "One", "one", "h1", 1,
            ))
            .expect("identity")
            .id;
        record_installed(&store, server, identity, "dice").expect("recorded");
        let rows = store.plugin_suggestions(server, identity).expect("rows");
        assert!(
            rows.iter()
                .any(|r| r.plugin_id == "dice" && r.state == "installed")
        );
    }

    #[test]
    fn a_repository_suggestion_keeps_its_expected_key() {
        let shown = notice(
            ServerId::from(3),
            Suggestion {
                plugin_id: "other".into(),
                reason: "Fun".into(),
                seq: 9_007_199_254_740_993,
                source: SuggestionSource::Repository {
                    url: "https://example.org/r".into(),
                    key: Some("abc".into()),
                },
            },
            "other".into(),
        );
        assert_eq!(shown.seq, "9007199254740993");
        assert_eq!(
            shown.source,
            PluginSuggestionSource::Repository {
                url: "https://example.org/r".into(),
                key: Some("abc".into())
            }
        );
    }

    fn official_index() -> mumcord_plugins::registry::Index {
        use mumcord_plugins::registry::{Index, IndexKind};
        let version = serde_json::json!({"version": "1.2.0", "api": 1,
            "url": "https://example.org/dice.mcplugin", "size": 12,
            "sha256": "cd".repeat(32), "permissions": []});
        let bytes = serde_json::to_vec(&serde_json::json!({"format": 1, "sequence": 1,
            "plugins": [{"id": "dice", "name": {"en": "Dice"}, "summary": {"en": "S"},
                "author_keys": ["RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3"],
                "reviewed": true, "updated": "2026-10-01", "versions": [version]}]}))
        .expect("json");
        Index::parse(&bytes, &IndexKind::Official).expect("index")
    }

    fn announcement(seq: i64) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({"v": 1, "seq": seq, "plugins": [
            {"id": "dice", "min": "1.0.0", "src": "official", "for": "Game night"},
            {"id": "ghost", "min": "1.0.0", "src": "official", "for": "Not listed"}]}))
        .expect("json")
    }

    #[test]
    fn a_bots_suggestions_reach_the_notification_centre_until_the_user_says_no() {
        use super::super::testing::{TestPlugins, capture, taken};
        let t = crate::test_support::TestApp::new();
        let engine = t.engine();
        let fx = TestPlugins::new(&t.app, &engine);
        // The store already knows the official list: nothing is downloaded.
        *fx.plugins.index() = Some(official_index());
        let server = engine
            .store_handle()
            .lock()
            .expect("store")
            .add_server(&mumcord_engine::store::NewServer::new(
                "A",
                "localhost",
                "Tester",
            ))
            .expect("server")
            .id;
        let seen = capture::<PluginSuggestion>(&t.app);
        let bot = |hash: Option<&str>| PluginPeer {
            session: 9,
            name: "Bot".into(),
            cert_hash: hash.map(str::to_owned),
        };
        let announce = |sender, data| {
            t.block_on(handle(
                t.app.handle(),
                &fx.plugins,
                &engine,
                server,
                sender,
                data,
            ));
        };
        announce(bot(Some("pin")), announcement(1));
        assert!(
            taken(&seen).is_empty(),
            "no identity to remember answers by"
        );

        t.block_on(engine.identity_create("Me".into(), None))
            .expect("identity");
        announce(bot(None), announcement(1));
        announce(bot(Some("pin")), b"not json".to_vec());
        assert!(taken(&seen).is_empty(), "unpinned or malformed");
        announce(bot(Some("pin")), announcement(1));
        assert_eq!(
            taken(&seen),
            vec![PluginSuggestion {
                server_id: to_api_server_id(server),
                plugin: "dice".into(),
                name: "Dice".into(),
                reason: "Game night".into(),
                seq: "1".into(),
                source: PluginSuggestionSource::Official {
                    version: "1.2.0".into()
                },
            }]
        );

        let api_server = to_api_server_id(server);
        t.block_on(not_now(t.app.handle(), &engine, api_server, "dice"))
            .expect("not now");
        announce(bot(Some("pin")), announcement(1));
        assert!(taken(&seen).is_empty(), "hidden until the list changes");
        t.block_on(installed_from_suggestion(
            t.app.handle(),
            &engine,
            api_server,
            "dice",
        ))
        .expect("installed");
        t.block_on(dismiss_server(t.app.handle(), &engine, api_server))
            .expect("dismissed");
        announce(bot(Some("pin")), announcement(2));
        assert!(taken(&seen).is_empty(), "the server is dismissed");
        assert_eq!(
            t.block_on(not_now(
                tauri::test::mock_app().handle(),
                &engine,
                api_server,
                "dice"
            ))
            .map_err(|e| e.code),
            Err(ErrorCode::NotFound),
            "no identity without the engine"
        );
    }

    #[test]
    fn without_an_official_list_suggestions_go_on_and_a_known_list_is_kept() {
        use crate::plugins::testing::{TestPlugins, TestRegistry};
        let t = crate::test_support::TestApp::new();
        let fx = TestPlugins::new(&t.app, &t.engine());
        let registry = TestRegistry::start();
        registry.trust(&t.engine());
        let set_mirror = |mirror: &str| {
            let store = t.engine().store_handle();
            let store = store.lock().expect("store");
            let mut settings = store.settings().expect("settings");
            settings.plugins_mirror_url = Some(mirror.to_owned());
            store.save_settings(&settings).expect("saved");
        };

        // The mirror has no list and nothing is cached: the start goes on without one.
        set_mirror(&registry.url("v1/"));
        t.block_on(ensure_index(&fx.plugins, &t.engine()));
        assert!(fx.plugins.index().is_none());
        set_mirror("not a url");
        t.block_on(ensure_index(&fx.plugins, &t.engine()));
        assert!(fx.plugins.index().is_none());

        *fx.plugins.index() = Some(official_index());
        t.block_on(ensure_index(&fx.plugins, &t.engine()));
        assert_eq!(
            fx.plugins.index().as_ref().map(|i| i.plugins.len()),
            Some(official_index().plugins.len()),
            "a loaded list is not fetched again"
        );
    }
}
