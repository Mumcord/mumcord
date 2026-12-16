//! Helpers for the engine tests of chat, profile, admin actions and channel rules against the
//! fake server.
//!
//! Some engine state is kept per server id for the whole process: unread counts, the open
//! conversation and the stream of server refusals that waiting commands listen to. Every
//! engine's first saved server gets the same id, so tests running side by side would see each
//! other's messages and refusals. [`connect`] gives every test a server id of its own.

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use mumble_client_protocol::framing::MessageType;
use prost::Message;

use crate::session::{Engine, EngineEvent};
use crate::test_server::{Connected, FakeServer, WAIT, Welcome, wait_event};
use crate::{PasswordChange, SecretStore, ServerFields};

/// How many placeholder servers the next [`connect`] saves before the real one.
static PLACEHOLDERS: AtomicU32 = AtomicU32::new(1);

fn fields(port: u16, username: &str) -> ServerFields {
    ServerFields {
        label: "Fake".into(),
        address: "127.0.0.1".into(),
        port,
        username: username.into(),
        password: PasswordChange::Keep,
    }
}

/// Like [`crate::test_server::connected`], with a server id no other test of this process
/// uses, and `prepare` run on the data directory before the engine starts.
pub(crate) async fn connect_with(
    welcome: Welcome,
    username: &str,
    prepare: impl FnOnce(&Path),
) -> Connected {
    let server = FakeServer::start(welcome);
    let dir = tempfile::tempdir().expect("tempdir");
    prepare(dir.path());
    let (engine, mut events) = Engine::new(
        dir.path(),
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    engine
        .identity_create("Tester".into(), None)
        .await
        .expect("identity");
    for _ in 0..PLACEHOLDERS.fetch_add(1, Ordering::Relaxed) {
        engine
            .server_add(fields(1, "placeholder"))
            .await
            .expect("placeholder server");
    }
    let server_id = engine
        .server_add(fields(server.port, username))
        .await
        .expect("server")
        .id;
    engine.connect(server_id, None).expect("connect");
    wait_event(&mut events, |event| match event {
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
    Connected {
        dir,
        engine,
        events,
        server_id,
        server,
    }
}

/// [`connect_with`] without preparing anything.
pub(crate) async fn connect(welcome: Welcome, username: &str) -> Connected {
    connect_with(welcome, username, |_| {}).await
}

pub(crate) trait ExpectWhere {
    /// Waits for the next frame of `kind` that `wanted` accepts, skipping all others; fails the
    /// test after [`WAIT`]. The client also sends frames of its own accord (its own state after
    /// the login, for one), so "the next `UserState`" could be one of those.
    fn expect_where<M: Message + Default>(
        &self,
        kind: MessageType,
        wanted: impl Fn(&M) -> bool,
    ) -> M;
}

impl ExpectWhere for FakeServer {
    fn expect_where<M: Message + Default>(
        &self,
        kind: MessageType,
        wanted: impl Fn(&M) -> bool,
    ) -> M {
        let deadline = std::time::Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match self.try_expect::<M>(kind, left) {
                Some(m) if wanted(&m) => return m,
                Some(_) => {}
                None => panic!("no matching {kind:?} from the client"),
            }
        }
    }
}
