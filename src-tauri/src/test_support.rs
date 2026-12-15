//! Test helpers: an engine on a throwaway profile, managed by Tauri's mock app, so tests can
//! call the commands that only need `State<'_, Engine>` and check what they return and store.
//! [`TestApp::connect`] connects it to a server: the engine's in-process fake server, or the local
//! test server of `testenv/` for the live tests ([`live_port`]).

use mumcord_engine::test_server::wait_event;
use mumcord_engine::{Engine, EngineEvent, EventReceiver, PasswordChange, ServerFields, ServerId};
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

    /// Creates an identity, saves the server on `127.0.0.1:port`, connects as `username`, trusts its certificate and
    /// waits until the session is synced. The server may be the fake one or a real Mumble server.
    pub fn connect(&mut self, port: u16, username: &str) -> ServerId {
        let engine = self.app.state::<Engine>().inner().clone();
        self.rt.block_on(async {
            engine
                .identity_create("Tester".into(), None)
                .await
                .expect("identity");
            let server_id = engine
                .server_add(ServerFields {
                    label: "Test".into(),
                    address: "127.0.0.1".into(),
                    port,
                    username: username.into(),
                    password: PasswordChange::Keep,
                })
                .await
                .expect("server saved")
                .id;
            engine.connect(server_id, None).expect("connect");
            wait_event(&mut self.events, |event| match event {
                EngineEvent::CertTrustRequired {
                    server_id,
                    fingerprint,
                    ..
                } => {
                    engine
                        .cert_trust_decide(server_id, &fingerprint, true)
                        .expect("trust");
                    None
                }
                EngineEvent::ServerSynced(_) => Some(()),
                _ => None,
            })
            .await;
            server_id
        })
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

/// The port of the local test server (`testenv/up.sh v15`) when the live tests are on
/// (`MUMCORD_LIVE=1`; `MUMCORD_PORT_BASE` as in `testenv/env.sh`, default 64738). Without it the
/// live tests are skipped with a message, so a plain `cargo test` needs no server.
pub fn live_port() -> Option<u16> {
    if std::env::var("MUMCORD_LIVE").is_ok_and(|v| v == "1") {
        Some(
            std::env::var("MUMCORD_PORT_BASE")
                .ok()
                .and_then(|p| p.parse().ok())
                .unwrap_or(64738),
        )
    } else {
        eprintln!("skipped: set MUMCORD_LIVE=1 and start the test server (testenv/up.sh v15)");
        None
    }
}

/// A user name that no other test run uses at the same time on the shared test server.
pub fn unique_name(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    format!("{prefix}-{:06x}", (nanos ^ std::process::id()) & 0xff_ffff)
}

/// A password made at run time, so no fixed secret sits in the tests.
pub fn random_password() -> String {
    format!("{:032x}", rand::random::<u128>())
}
