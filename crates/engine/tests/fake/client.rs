//! Engines for tests against a [`FakeServer`](super::FakeServer): each in its own temporary
//! directory, with an identity, the null audio backend and an event receiver to wait on.

use std::sync::Once;
use std::time::Duration;

use mumcord_engine::{
    Engine, EngineEvent, EventReceiver, PasswordChange, SecretStore, ServerFields, ServerId,
    Settings, Snapshot,
};
use tempfile::TempDir;

use super::FakeServer;

/// How long [`Client::wait_for`] waits before the test fails. Generous, as a loaded CI machine
/// can be slow; a passing test never waits for it.
pub const WAIT: Duration = Duration::from_secs(20);

/// One engine, optionally connected to a fake server.
pub struct Client {
    pub engine: Engine,
    pub events: EventReceiver,
    pub name: String,
    /// The server entry, once [`Client::connect`]ed.
    pub server_id: ServerId,
    /// Own session on the server, once connected.
    pub session: u32,
    dir: TempDir,
}

impl Client {
    /// An engine with an identity called `name`, not connected yet. Change settings with
    /// [`Client::settings`] before [`Client::connect`] when a test needs them.
    pub async fn new(name: &str) -> Self {
        static AUDIO: Once = Once::new();
        // SAFETY: set once, before the first engine (and so any audio thread) exists; the test
        // harness threads only read the environment through std, which locks it.
        AUDIO.call_once(|| unsafe { std::env::set_var("MUMCORD_AUDIO_BACKEND", "null") });
        let dir = tempfile::tempdir().expect("temp dir");
        let (engine, events) = Engine::new(
            dir.path(),
            SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        engine
            .identity_create(name.to_owned(), None)
            .await
            .expect("identity");
        Self {
            engine,
            events,
            name: name.to_owned(),
            server_id: 0,
            session: 0,
            dir,
        }
    }

    /// A new engine called `name`, connected to `server`.
    pub async fn connected(server: &FakeServer, name: &str) -> Self {
        let mut client = Self::new(name).await;
        client.connect(server).await;
        client
    }

    /// Changes the settings.
    pub async fn settings(&self, change: impl FnOnce(&mut Settings)) {
        let mut settings = self.engine.settings().expect("settings");
        change(&mut settings);
        self.engine
            .update_settings(settings)
            .await
            .expect("settings saved");
    }

    /// Adds `server`, connects, trusts its certificate and waits until the login is through.
    pub async fn connect(&mut self, server: &FakeServer) -> Box<Snapshot> {
        let view = self
            .engine
            .server_add(ServerFields {
                label: format!("fake {}", server.port()),
                address: "127.0.0.1".into(),
                port: server.port(),
                username: self.name.clone(),
                password: PasswordChange::Keep,
            })
            .await
            .expect("server added");
        self.server_id = view.id;
        self.engine.connect(view.id, None).expect("connect");
        loop {
            let event = self
                .wait_for("the login", |e| match e {
                    EngineEvent::CertTrustRequired { .. } | EngineEvent::ServerSynced(_) => {
                        Some(e.clone())
                    }
                    _ => None,
                })
                .await;
            match event {
                EngineEvent::CertTrustRequired {
                    server_id,
                    fingerprint,
                    ..
                } => self
                    .engine
                    .cert_trust_decide(server_id, &fingerprint, true)
                    .expect("trust"),
                EngineEvent::ServerSynced(snapshot) => {
                    self.session = snapshot.self_session;
                    return snapshot;
                }
                _ => unreachable!(),
            }
        }
    }

    /// The first event `pick` accepts, skipping all others; fails the test after [`WAIT`].
    pub async fn wait_for<T>(
        &mut self,
        what: &str,
        pick: impl FnMut(&EngineEvent) -> Option<T>,
    ) -> T {
        wait_for(&mut self.events, what, pick).await
    }

    /// Waits until the Mumcord hello of `session` with `feature` has arrived.
    pub async fn wait_for_mumcord_peer(&mut self, session: u32, feature: &str) {
        if self
            .engine
            .mumcord_user_has_feature(self.server_id, session, feature)
        {
            return;
        }
        self.wait_for("the Mumcord hello", |e| match e {
            EngineEvent::UserUpserted(user)
                if user.session == session
                    && user
                        .mumcord_features
                        .as_ref()
                        .is_some_and(|f| f.iter().any(|x| x == feature)) =>
            {
                Some(())
            }
            _ => None,
        })
        .await;
    }

    /// The engine's data directory.
    pub fn dir(&self) -> &std::path::Path {
        self.dir.path()
    }
}

/// The first event from `events` that `pick` accepts; fails the test after [`WAIT`].
pub async fn wait_for<T>(
    events: &mut EventReceiver,
    what: &str,
    mut pick: impl FnMut(&EngineEvent) -> Option<T>,
) -> T {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let event = tokio::time::timeout_at(deadline, events.recv())
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for {what}"))
            .expect("event stream open");
        if let Some(found) = pick(&event) {
            return found;
        }
    }
}
