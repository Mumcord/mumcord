//! Opening the Mumble and Game plugin managers once per engine (spec 19).

use crate::game_plugins::GamePluginsConfig;
use crate::{Engine, SecretStore};

fn engine() -> (tempfile::TempDir, Engine) {
    let dir = tempfile::tempdir().expect("tempdir");
    let (engine, _events) = Engine::new(
        dir.path(),
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    (dir, engine)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_mumble_plugins_open_once() {
    let (_dir, engine) = engine();
    assert!(engine.mumble_plugins().is_none());
    let first = engine.open_mumble_plugins(true).await.expect("open");
    assert!(first.list().await.expect("list").is_empty());
    assert!(engine.mumble_plugins().is_some());
    engine.open_mumble_plugins(true).await.expect("again");
    assert_eq!(*engine.mumble_plugins_settings_changes().borrow(), 0);
    engine.mumble_plugins_select_server(None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_game_plugins_open_once() {
    let (dir, engine) = engine();
    assert!(engine.game_plugins().is_none());
    let config = GamePluginsConfig {
        dirs: Vec::new(),
        ..GamePluginsConfig::new(dir.path().join("plugins"), true)
    };
    let manager = engine.open_game_plugins(config, &[]).await.expect("open");
    assert!(manager.list().await.expect("list").is_empty());
    let again = GamePluginsConfig {
        dirs: Vec::new(),
        ..GamePluginsConfig::new(dir.path().join("plugins"), true)
    };
    engine.open_game_plugins(again, &[]).await.expect("again");
    assert!(engine.game_plugins().is_some());
}
