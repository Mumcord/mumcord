//! Test helpers: an engine on a throwaway profile, managed by Tauri's mock app, so tests can
//! call the commands that only need `State<'_, Engine>` and check what they return and store.

use mumcord_engine::{Engine, EventReceiver};
use mumcord_store::SecretStore;
use tauri::test::{MockRuntime, mock_app};
use tauri::{App, Manager, State};

/// A mock app that manages an [`Engine`] whose profile lives in a temporary folder.
pub struct TestApp {
    pub app: App<MockRuntime>,
    /// The engine's events, for tests that check what a command announces.
    #[allow(dead_code)]
    pub events: EventReceiver,
    pub rt: tokio::runtime::Runtime,
    /// Keeps the profile folder until the app is dropped.
    _dir: tempfile::TempDir,
}

impl TestApp {
    pub fn new() -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");
        let dir = tempfile::tempdir().expect("temp dir");
        let (engine, events) = Engine::without_encoder_probe(
            dir.path(),
            SecretStore::in_memory(),
            rt.handle().clone(),
        )
        .expect("engine");
        let app = mock_app();
        app.manage(engine);
        Self {
            app,
            events,
            rt,
            _dir: dir,
        }
    }

    pub fn engine(&self) -> State<'_, Engine> {
        self.app.state::<Engine>()
    }

    /// Runs an async command to completion.
    pub fn block_on<F: std::future::Future>(&self, future: F) -> F::Output {
        self.rt.block_on(future)
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        let quit = self.engine().shutdown();
        self.rt.block_on(quit);
    }
}
