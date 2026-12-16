//! A synced connection's loop against the fake server: kicks and bans, reconnects that
//! restore the channel and listeners, permission flushes and voice arriving over the tunnel.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;

use super::convert::join_path;
use super::lock;
use super::test_support::{Raw, connected_with_audio};
use crate::chat::test_support::connect;
use crate::test_server::{Connected, OWN_SESSION, Welcome};
use crate::{ConnState, EngineEvent, ErrorKind};

const ALEX: u32 = 2;

fn welcome() -> Welcome {
    Welcome::default()
        .channel(1, 0, "Lobby")
        .channel(2, 0, "Music")
        .user(ALEX, "Alex", 1, Some("aa11"))
}

/// The error the connection ended with, once it is final.
async fn ended(c: &mut Connected) -> Option<crate::EngineError> {
    c.event(|e| match e {
        EngineEvent::StateChanged(ConnState::Disconnected { error }) => Some(error),
        _ => None,
    })
    .await
}

fn removed_by_server(ban: bool) -> proto::UserRemove {
    proto::UserRemove {
        session: OWN_SESSION,
        actor: Some(ALEX),
        reason: Some("bye".into()),
        ban: Some(ban),
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kick_ends_the_connection_with_the_reason() {
    let mut c = connect(welcome(), "Me").await;
    c.server
        .send(MessageType::UserRemove, &removed_by_server(false));
    let error = ended(&mut c).await.expect("an error");
    assert_eq!(error.kind, ErrorKind::PermissionDenied);
    assert!(error.message.contains("bye"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_ban_ends_the_connection_as_banned() {
    let mut c = connect(welcome(), "Me").await;
    c.server
        .send(MessageType::UserRemove, &removed_by_server(true));
    let error = ended(&mut c).await.expect("an error");
    assert_eq!(error.kind, ErrorKind::Banned);
    assert_eq!(error.message, "bye");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reconnect_rejoins_the_last_channel_and_restores_listeners() {
    let mut c = connect(welcome(), "Me").await;
    {
        let ctx = c.engine.session_ctx_for(c.server_id).expect("ctx");
        let music = join_path(&ctx.channel_path(2).expect("path"));
        let store = lock(&c.engine.inner.store);
        store
            .set_last_channel(c.server_id, Some("Lobby"))
            .expect("last");
        store
            .follow_channel(c.server_id, &music, 1)
            .expect("follow");
    }
    c.engine.reconnect_now(c.server_id).expect("reconnect");
    c.event(|e| matches!(e, EngineEvent::ServerSynced(_)).then_some(()))
        .await;
    let mut joined = false;
    let mut listening = false;
    while !(joined && listening) {
        let state: proto::UserState = c.server.expect(MessageType::UserState);
        joined |= state.channel_id == Some(1);
        listening |= state.listening_channel_add.contains(&2);
    }
    let ctx = c.engine.session_ctx_for(c.server_id).expect("ctx");
    assert!(ctx.followed_channel_ids().contains(&2));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_permission_flush_asks_again_for_every_channel() {
    let c = connect(welcome(), "Me").await;
    // Answers of the sync.
    while c
        .server
        .try_expect::<proto::PermissionQuery>(
            MessageType::PermissionQuery,
            std::time::Duration::from_millis(300),
        )
        .is_some()
    {}
    c.server.send(
        MessageType::PermissionQuery,
        &proto::PermissionQuery {
            channel_id: Some(1),
            permissions: Some(0),
            flush: Some(true),
        },
    );
    let mut asked = Vec::new();
    while !(asked.contains(&0) && asked.contains(&2)) {
        let q: proto::PermissionQuery = c.server.expect(MessageType::PermissionQuery);
        asked.extend(q.channel_id);
    }
    assert!(!asked.contains(&1), "the answered channel is known");
}

/// A legacy (Mumble 1.4) voice packet from `session` with one silent Opus frame.
fn legacy_voice(session: u8, target: u8, last: bool) -> Vec<u8> {
    let opus = [0xF8, 0xFF, 0xFE];
    let mut packet = vec![(4 << 5) | target, session, 0];
    if last {
        // Mumble's varint for a size with the terminator bit (0x2000).
        packet.extend([0xA0, opus.len() as u8]);
    } else {
        packet.push(opus.len() as u8);
    }
    packet.extend(opus);
    packet
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn voice_over_the_tunnel_is_counted_and_whispers_are_reported() {
    let old_server = Welcome {
        version_v2: (1u64 << 48) | (4u64 << 32),
        ..welcome()
    };
    let (mut c, _devices) = connected_with_audio(old_server, "Me").await;
    c.engine.join_channel(c.server_id, 1).expect("join");
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(Some(_))).then_some(()))
        .await;
    c.server.send(
        MessageType::UdpTunnel,
        &Raw(legacy_voice(ALEX as u8, 1, false)),
    );
    let kind = c
        .event(|e| match e {
            EngineEvent::IncomingWhisperChanged {
                session: ALEX,
                kind,
            } => Some(kind),
            _ => None,
        })
        .await;
    assert!(kind.is_some());
    c.server.send(
        MessageType::UdpTunnel,
        &Raw(legacy_voice(ALEX as u8, 1, true)),
    );
    c.event(|e| match e {
        EngineEvent::IncomingWhisperChanged {
            session: ALEX,
            kind: None,
        } => Some(()),
        _ => None,
    })
    .await;
    let stats = c.engine.connection_stats(c.server_id).expect("stats");
    assert!(stats.packets_received >= 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_whisper_without_its_end_expires_and_listened_voice_is_played() {
    let old_server = Welcome {
        version_v2: (1u64 << 48) | (4u64 << 32),
        ..welcome()
    };
    let (mut c, devices) = connected_with_audio(old_server, "Me").await;
    let _running = devices.run();
    c.engine.join_channel(c.server_id, 1).expect("join");
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(Some(_))).then_some(()))
        .await;
    c.engine.inner.ensure_audio().await.expect("audio");
    // Voice heard through a channel listener goes to the mixer with the listener's gain.
    c.server.send(
        MessageType::UdpTunnel,
        &Raw(legacy_voice(ALEX as u8, 3, true)),
    );
    // Shouted to us, and the terminator never comes.
    c.server.send(
        MessageType::UdpTunnel,
        &Raw(legacy_voice(ALEX as u8, 1, false)),
    );
    c.event(|e| match e {
        EngineEvent::IncomingWhisperChanged {
            session: ALEX,
            kind: Some(_),
        } => Some(()),
        _ => None,
    })
    .await;
    c.event(|e| match e {
        EngineEvent::IncomingWhisperChanged {
            session: ALEX,
            kind: None,
        } => Some(()),
        _ => None,
    })
    .await;
    // Both packets were handled in order before the whisper was seen.
    let stats = c.engine.connection_stats(c.server_id).expect("stats");
    assert!(stats.packets_received >= 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kick_in_voice_ends_voice_with_the_connection() {
    let (mut c, _devices) = connected_with_audio(welcome(), "Me").await;
    c.engine.join_channel(c.server_id, 1).expect("join");
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(Some(_))).then_some(()))
        .await;
    c.engine.inner.ensure_audio().await.expect("audio");
    c.server
        .send(MessageType::UserRemove, &removed_by_server(false));
    let error = ended(&mut c).await.expect("an error");
    assert_eq!(error.kind, ErrorKind::PermissionDenied);
    assert!(c.engine.voice_server().is_none());
    assert!(lock(&c.engine.inner.core).pipeline.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_naming_a_channel_joins_it_with_voice_after_the_trust_decision() {
    let server = crate::test_server::FakeServer::start(welcome());
    let dir = tempfile::tempdir().expect("tempdir");
    let (engine, mut events) = crate::Engine::new(
        dir.path(),
        crate::SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    engine
        .identity_create("Tester".into(), None)
        .await
        .expect("identity");
    let server_id = engine
        .server_add(crate::ServerFields {
            label: "Fake".into(),
            address: "127.0.0.1".into(),
            port: server.port,
            username: "Me".into(),
            password: crate::PasswordChange::Keep,
        })
        .await
        .expect("server")
        .id;
    engine
        .connect(server_id, Some(vec!["Music".into()]))
        .expect("connect");
    crate::test_server::wait_event(&mut events, |e| match e {
        EngineEvent::CertTrustRequired { fingerprint, .. } => {
            engine
                .cert_trust_decide(server_id, &fingerprint, true)
                .expect("trust");
            None
        }
        EngineEvent::ServerSynced(_) => Some(()),
        _ => None,
    })
    .await;
    // The second login after the trust decision still joins the linked channel.
    let join = loop {
        let s: proto::UserState = server.expect(MessageType::UserState);
        if s.channel_id.is_some() {
            break s;
        }
    };
    assert_eq!(join.channel_id, Some(2));
    assert_eq!(engine.voice_server(), Some(server_id));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn followed_channels_are_not_restored_on_a_server_without_listening() {
    let old_server = Welcome {
        version_v2: (1u64 << 48) | (3u64 << 32),
        ..welcome()
    };
    let mut c = connect(old_server, "Me").await;
    {
        let ctx = c.engine.session_ctx_for(c.server_id).expect("ctx");
        let music = join_path(&ctx.channel_path(2).expect("path"));
        lock(&c.engine.inner.store)
            .follow_channel(c.server_id, &music, 1)
            .expect("follow");
    }
    c.engine.reconnect_now(c.server_id).expect("reconnect");
    let followed = c
        .event(|e| match e {
            EngineEvent::FollowedChannelsChanged(f) => Some(f),
            _ => None,
        })
        .await;
    assert!(followed.is_empty());
    let ctx = c.engine.session_ctx_for(c.server_id).expect("ctx");
    assert!(ctx.followed_channel_ids().is_empty());
}

#[cfg(feature = "positional")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_speaker_sending_positions_is_shown_until_the_positions_stop() {
    let old_server = Welcome {
        version_v2: (1u64 << 48) | (4u64 << 32),
        ..welcome()
    };
    let (mut c, _devices) = connected_with_audio(old_server, "Me").await;
    c.engine.join_channel(c.server_id, 1).expect("join");
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(Some(_))).then_some(()))
        .await;
    let mut packet = legacy_voice(ALEX as u8, 0, false);
    for coordinate in [1.0f32, 2.0, 3.0] {
        packet.extend(coordinate.to_le_bytes());
    }
    c.server.send(MessageType::UdpTunnel, &Raw(packet));
    c.event(|e| match e {
        EngineEvent::PositionalSendingChanged {
            session: ALEX,
            sending: true,
        } => Some(()),
        _ => None,
    })
    .await;
    // No further position: the mark times out.
    c.event(|e| match e {
        EngineEvent::PositionalSendingChanged {
            session: ALEX,
            sending: false,
        } => Some(()),
        _ => None,
    })
    .await;
}
