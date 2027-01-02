//! A server's connection supervisor against the fake server: ending a connection, a changed
//! certificate, a missing identity and a server that cannot be reached.

use super::lock;
use super::test_support::connected_with_audio;
use crate::chat::test_support::connect;
use crate::test_server::{Connected, Welcome};
use crate::{CertQuestion, ConnState, EngineEvent};

fn welcome() -> Welcome {
    Welcome::default().channel(1, 0, "Lobby")
}

async fn disconnected(c: &mut Connected) -> Option<crate::EngineError> {
    c.event(|e| match e {
        EngineEvent::StateChanged(ConnState::Disconnected { error }) => Some(error),
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disconnecting_in_voice_ends_voice_and_the_connection() {
    let (mut c, _devices) = connected_with_audio(welcome(), "Me").await;
    c.engine.join_channel(c.server_id, 1).expect("join");
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(Some(_))).then_some(()))
        .await;
    c.engine.disconnect(c.server_id);
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(None)).then_some(()))
        .await;
    assert!(disconnected(&mut c).await.is_none(), "a requested end");
    assert!(c.engine.snapshot_of(c.server_id).is_none());
    assert_eq!(c.engine.voice_server(), None);
    // Disconnecting again is a no-op.
    c.engine.disconnect(c.server_id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_certificate_asks_again_and_a_refusal_ends_the_connection() {
    let mut c = connect(welcome(), "Me").await;
    lock(&c.engine.inner.store)
        .set_trusted_cert(c.server_id, "AA:BB")
        .expect("trust");
    c.engine.reconnect_now(c.server_id).expect("reconnect");
    let (fingerprint, previous) = c
        .event(|e| match e {
            EngineEvent::CertTrustRequired {
                fingerprint,
                previous_fingerprint,
                ..
            } => Some((fingerprint, previous_fingerprint)),
            _ => None,
        })
        .await;
    assert_eq!(previous.as_deref(), Some("AA:BB"));
    assert_ne!(fingerprint, "AA:BB");
    // A UI that was not listening yet can still ask for the question.
    assert_eq!(
        c.engine.cert_trust_pending(),
        vec![CertQuestion {
            server_id: c.server_id,
            fingerprint: fingerprint.clone(),
            previous_fingerprint: Some("AA:BB".into()),
        }]
    );
    c.engine
        .cert_trust_decide(c.server_id, &fingerprint, false)
        .expect("refuse");
    disconnected(&mut c).await;
    assert!(c.engine.cert_trust_pending().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_server_identity_falls_back_to_the_default() {
    let mut c = connect(welcome(), "Me").await;
    let other = c
        .engine
        .identity_create("Other".into(), None)
        .await
        .expect("identity");
    c.engine
        .server_set_identity(c.server_id, Some(other.id))
        .await
        .expect("set");
    c.engine
        .inner
        .secrets
        .delete_identity(other.id)
        .expect("delete");
    c.engine.reconnect_now(c.server_id).expect("reconnect");
    let server_id = c.server_id;
    c.event(|e| {
        matches!(e, EngineEvent::ServerIdentityMissing { server_id: s } if s == server_id)
            .then_some(())
    })
    .await;
    c.event(|e| matches!(e, EngineEvent::ServerSynced(_)).then_some(()))
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_server_that_cannot_be_reached_is_retried_until_cancelled() {
    let mut c = connect(welcome(), "Me").await;
    // The server moves to a port nobody listens on.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("bind")
        .local_addr()
        .expect("addr")
        .port();
    {
        let store = lock(&c.engine.inner.store);
        let mut server = store.server(c.server_id).expect("store").expect("server");
        server.port = port;
        store.update_server(&server).expect("update");
    }
    c.engine.reconnect_now(c.server_id).expect("reconnect");
    let attempt = c
        .event(|e| match e {
            EngineEvent::StateChanged(ConnState::Reconnecting { attempt, .. }) => Some(attempt),
            _ => None,
        })
        .await;
    assert_eq!(attempt, 1);
    // The next attempt follows after the first back-off of a second.
    c.event(|e| {
        matches!(
            e,
            EngineEvent::StateChanged(ConnState::Reconnecting { attempt: 2, .. })
        )
        .then_some(())
    })
    .await;
    // A request while waiting tries again at once instead of after two seconds.
    c.engine.reconnect_now(c.server_id).expect("again");
    c.event(|e| {
        matches!(
            e,
            EngineEvent::StateChanged(ConnState::Reconnecting { attempt: 3, .. })
        )
        .then_some(())
    })
    .await;
    c.engine.reconnect_cancel(c.server_id);
    assert!(disconnected(&mut c).await.is_none());
    assert!(
        c.engine
            .inner
            .reconnects
            .load(std::sync::atomic::Ordering::Relaxed)
            >= 2
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_readable_identity_the_connection_ends() {
    let mut c = connect(welcome(), "Me").await;
    let default = c
        .engine
        .identity()
        .await
        .expect("identity")
        .expect("default")
        .id;
    c.engine
        .inner
        .secrets
        .delete_identity(default)
        .expect("delete");
    c.engine.reconnect_now(c.server_id).expect("reconnect");
    let error = disconnected(&mut c).await.expect("an error");
    assert_eq!(error.kind, crate::ErrorKind::NotFound);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_the_server_identity_or_a_default_the_connection_ends() {
    let mut c = connect(welcome(), "Me").await;
    let default = c
        .engine
        .identity()
        .await
        .expect("identity")
        .expect("default")
        .id;
    let other = c
        .engine
        .identity_create("Other".into(), None)
        .await
        .expect("identity");
    c.engine
        .server_set_identity(c.server_id, Some(other.id))
        .await
        .expect("set");
    for id in [other.id, default] {
        c.engine.inner.secrets.delete_identity(id).expect("delete");
    }
    c.engine.reconnect_now(c.server_id).expect("reconnect");
    let error = disconnected(&mut c).await.expect("an error");
    assert_eq!(error.kind, crate::ErrorKind::NotFound);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_watch_party_ends_with_the_connection() {
    let mut c = connect(welcome(), "Me").await;
    let view = c
        .engine
        .watch_party_start(c.server_id, "dQw4w9WgXcQ")
        .expect("start");
    assert!(view.joined);
    c.engine.disconnect(c.server_id);
    c.event(|e| matches!(e, EngineEvent::WatchPartyChanged(None)).then_some(()))
        .await;
    assert!(disconnected(&mut c).await.is_none(), "a requested end");
}
