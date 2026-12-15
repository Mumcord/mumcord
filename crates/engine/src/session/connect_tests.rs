//! Connecting, the connection states, connecting at start and shutting down, against the
//! fake server (FR-2.1, FR-2.6, FR-2.7).

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;

use super::lock;
use super::test_support::connected_with_audio;
use crate::chat::test_support::connect;
use crate::test_server::{Connected, FakeServer, Welcome, wait_event};
use crate::{ConnState, Engine, EngineEvent, ErrorKind, PasswordChange, SecretStore, ServerFields};

fn welcome() -> Welcome {
    Welcome::default().channel(1, 0, "Lobby")
}

fn fields(port: u16) -> ServerFields {
    ServerFields {
        label: "Second".into(),
        address: "127.0.0.1".into(),
        port,
        username: "Me".into(),
        password: PasswordChange::Keep,
    }
}

async fn synced(c: &mut Connected, server_id: i64) {
    let engine = c.engine.clone();
    wait_event(&mut c.events, |e| match e {
        EngineEvent::CertTrustRequired {
            server_id: s,
            fingerprint,
            ..
        } if s == server_id => {
            engine
                .cert_trust_decide(s, &fingerprint, true)
                .expect("trust");
            None
        }
        EngineEvent::ServerSynced(s) if s.server_id == server_id => Some(()),
        _ => None,
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn states_of_the_connected_servers() {
    let mut c = connect(welcome(), "Me").await;
    let connected_state = ConnState::Connected {
        server_id: c.server_id,
    };
    assert_eq!(c.engine.connection_state(), connected_state);
    assert_eq!(c.engine.connection_state_of(c.server_id), connected_state);
    assert_eq!(
        c.engine.connection_state_of(999),
        ConnState::Disconnected { error: None }
    );
    assert_eq!(c.engine.connections(), vec![connected_state]);

    let err = c.engine.connect(999, None).expect_err("unknown");
    assert_eq!(err.kind, ErrorKind::NotFound);
    // Connecting a connected server again with a channel joins it; without one, nothing.
    c.engine
        .connect(c.server_id, Some(vec!["Lobby".into()]))
        .expect("join");
    let join = loop {
        let s: proto::UserState = c.server.expect(MessageType::UserState);
        if s.channel_id.is_some() {
            break s;
        }
    };
    assert_eq!(join.channel_id, Some(1));
    c.engine.connect(c.server_id, None).expect("nothing");

    c.engine.disconnect(c.server_id);
    c.event(|e| {
        matches!(e, EngineEvent::StateChanged(ConnState::Disconnected { .. })).then_some(())
    })
    .await;
    assert_eq!(
        c.engine.connection_state(),
        ConnState::Disconnected { error: None }
    );
    assert!(c.engine.connections().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_server_needs_room_and_uses_a_typed_password() {
    let mut c = connect(welcome(), "Me").await;
    let second = FakeServer::start(welcome());
    let id = c
        .engine
        .server_add(fields(second.port))
        .await
        .expect("add")
        .id;

    let mut settings = c.engine.settings().expect("settings");
    let limit = settings.max_connected_servers;
    settings.max_connected_servers = 1;
    c.engine.update_settings(settings).await.expect("save");
    assert!(c.engine.connect(id, None).is_err(), "over the limit");

    let mut settings = c.engine.settings().expect("settings");
    settings.max_connected_servers = limit;
    c.engine.update_settings(settings).await.expect("save");
    c.engine
        .connect_with_password(id, None, Some("secret".into()))
        .expect("connect");
    synced(&mut c, id).await;
    assert_eq!(second.authenticate().password.as_deref(), Some("secret"));
    assert_eq!(c.engine.connections().len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn servers_marked_always_connect_connect_at_start() {
    let server = FakeServer::start(welcome());
    let dir = tempfile::tempdir().expect("tempdir");
    let (engine, mut events) = Engine::new(
        dir.path(),
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    let id = engine
        .server_add(fields(server.port))
        .await
        .expect("add")
        .id;
    engine
        .server_set_always_connect(id, true)
        .await
        .expect("mark");
    let mut settings = engine.settings().expect("settings");
    settings.forget_local_mutes_on_start = true;
    engine.update_settings(settings).await.expect("save");

    // Before the first identity nothing connects.
    engine.connect_at_start().await.expect("start");
    assert!(engine.connections().is_empty());

    engine
        .identity_create("Tester".into(), None)
        .await
        .expect("identity");
    engine.connect_at_start().await.expect("start");
    wait_event(&mut events, |e| match e {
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
    assert_eq!(engine.connections().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutting_down_remembers_the_voice_server() {
    let (mut c, _devices) = connected_with_audio(welcome(), "Me").await;
    c.engine.join_channel(c.server_id, 1).expect("join");
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(Some(_))).then_some(()))
        .await;
    c.engine.shutdown().await;
    assert!(c.engine.connections().is_empty());
    let server = lock(&c.engine.inner.store)
        .server(c.server_id)
        .expect("store")
        .expect("server");
    assert!(server.was_voice_server_at_quit);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_next_start_offers_to_rejoin_the_last_voice_channel() {
    let (mut c, _devices) = connected_with_audio(welcome(), "Me").await;
    c.engine.join_channel(c.server_id, 1).expect("join");
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(Some(_))).then_some(()))
        .await;
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(crate::test_server::OWN_SESSION),
            channel_id: Some(1),
            ..Default::default()
        },
    );
    c.event(|e| match e {
        EngineEvent::UserUpserted(u) if u.channel_id == 1 => Some(()),
        _ => None,
    })
    .await;
    c.engine.shutdown().await;
    let secrets = c.engine.inner.secrets.reopen();
    drop(c.engine);

    let (engine, mut events) =
        Engine::new(c.dir.path(), secrets, tokio::runtime::Handle::current()).expect("restart");
    engine.connect_at_start().await.expect("start");
    let snapshot = wait_event(&mut events, |e| match e {
        EngineEvent::ServerSynced(s) => Some(s),
        _ => None,
    })
    .await;
    assert_eq!(snapshot.rejoin_channel_id, Some(1));
    // A fresh start lands read-only; the offer is the way back.
    assert!(engine.voice_server().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn joining_on_a_second_server_moves_voice_and_leaves_the_first_read_only() {
    let mut c = connect(welcome(), "Me").await;
    c.engine.join_channel(c.server_id, 1).expect("join");
    let first = c.server_id;
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(Some(s)) if s == first).then_some(()))
        .await;
    let second = FakeServer::start(Welcome::default().channel(5, 0, "Hall"));
    let id = c
        .engine
        .server_add(fields(second.port))
        .await
        .expect("add")
        .id;
    c.engine.connect(id, None).expect("connect");
    synced(&mut c, id).await;
    assert_eq!(
        c.engine.voice_server(),
        Some(first),
        "a second server lands read-only"
    );

    c.engine.join_channel(id, 5).expect("join there");
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(Some(s)) if s == id).then_some(()))
        .await;
    // The first server is deafened (and so muted) again.
    loop {
        let s: proto::UserState = c.server.expect(MessageType::UserState);
        if s.self_deaf == Some(true) {
            break;
        }
    }
    // Leaving voice makes the second one read-only too.
    c.engine.leave_voice();
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(None)).then_some(()))
        .await;
    loop {
        let s: proto::UserState = second.expect(MessageType::UserState);
        if s.self_deaf == Some(true) {
            break;
        }
    }
}
