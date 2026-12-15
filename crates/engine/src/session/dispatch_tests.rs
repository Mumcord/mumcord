//! How the events of a synced connection reach the engine state and the UI, driven by the
//! fake server.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::{permissions, proto};

use super::lock;
use super::test_support::connected_with_audio;
use crate::chat::test_support::connect;
use crate::test_server::{Connected, OWN_SESSION, Welcome};
use crate::{DenialKind, EngineEvent};

const ALEX: u32 = 2;

fn welcome() -> Welcome {
    Welcome::default()
        .channel(1, 0, "Lobby")
        .user(ALEX, "Alex", 1, Some("aa11"))
}

fn admin_welcome() -> Welcome {
    Welcome {
        permissions: Some(u64::from(u32::MAX)),
        ..welcome()
    }
}

/// The next `ServerDenied` as `(handled, kind, channel_id)`.
async fn denied(c: &mut Connected) -> (bool, DenialKind, Option<u32>) {
    c.event(|e| match e {
        EngineEvent::ServerDenied {
            handled,
            kind,
            channel_id,
            ..
        } => Some((handled, kind, channel_id)),
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_channel_created_after_the_sync_is_shown_asked_about_and_removed() {
    let mut c = connect(welcome(), "Me").await;
    c.server.send(
        MessageType::ChannelState,
        &proto::ChannelState {
            channel_id: Some(5),
            parent: Some(0),
            name: Some("Games".into()),
            ..Default::default()
        },
    );
    let view = c
        .event(|e| match e {
            EngineEvent::ChannelUpserted(v) if v.id == 5 => Some(v),
            _ => None,
        })
        .await;
    assert_eq!(view.name, "Games");
    // Its rights are unknown, so the client asks for them.
    let query = loop {
        let q: proto::PermissionQuery = c.server.expect(MessageType::PermissionQuery);
        if q.channel_id == Some(5) {
            break q;
        }
    };
    assert_eq!(query.permissions, None);
    c.server.send(
        MessageType::PermissionQuery,
        &proto::PermissionQuery {
            channel_id: Some(5),
            permissions: Some(permissions::ENTER | permissions::TRAVERSE),
            flush: None,
        },
    );
    let views = c
        .event(|e| match e {
            EngineEvent::ChannelsUpserted(v) if v.iter().any(|c| c.id == 5) => Some(v),
            _ => None,
        })
        .await;
    assert!(views.iter().all(|v| v.id == 5));

    c.server.send(
        MessageType::ChannelRemove,
        &proto::ChannelRemove { channel_id: 5 },
    );
    c.event(|e| matches!(e, EngineEvent::ChannelRemoved(5)).then_some(()))
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn people_who_come_and_get_banned_are_reported() {
    let mut c = connect(welcome(), "Me").await;
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(4),
            name: Some("Cleo".into()),
            channel_id: Some(1),
            ..Default::default()
        },
    );
    let cleo = c
        .event(|e| match e {
            EngineEvent::UserUpserted(u) if u.session == 4 => Some(u),
            _ => None,
        })
        .await;
    assert_eq!((cleo.name.as_str(), cleo.channel_id), ("Cleo", 1));
    c.server.send(
        MessageType::UserRemove,
        &proto::UserRemove {
            session: 4,
            actor: Some(ALEX),
            reason: Some("spam".into()),
            ban: Some(true),
            ..Default::default()
        },
    );
    let removed = c
        .event(|e| match e {
            EngineEvent::UserRemoved {
                session: 4,
                actor,
                reason,
                ban,
            } => Some((actor, reason, ban)),
            _ => None,
        })
        .await;
    assert_eq!(removed, (Some(ALEX), Some("spam".into()), true));
    assert!(
        c.engine
            .snapshot_of(c.server_id)
            .expect("snapshot")
            .users
            .iter()
            .all(|u| u.session != 4)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn being_moved_by_someone_else_is_reported_and_remembered() {
    let mut c = connect(welcome(), "Me").await;
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(OWN_SESSION),
            actor: Some(ALEX),
            channel_id: Some(1),
            ..Default::default()
        },
    );
    let moved = c
        .event(|e| match e {
            EngineEvent::MovedByOther { actor, channel_id } => Some((actor, channel_id)),
            _ => None,
        })
        .await;
    assert_eq!(moved, (ALEX, 1));
    c.event(|e| match e {
        EngineEvent::UserUpserted(u) if u.session == OWN_SESSION => Some(()),
        _ => None,
    })
    .await;
    let stored = lock(&c.engine.inner.store)
        .server(c.server_id)
        .expect("store")
        .expect("server");
    assert_eq!(stored.last_channel.as_deref(), Some("Lobby"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refusals_say_whether_a_dialog_already_shows_them() {
    let mut c = connect(welcome(), "Me").await;
    let refuse =
        |session: Option<u32>, channel: Option<u32>, permission: u32| proto::PermissionDenied {
            permission: Some(permission),
            channel_id: channel,
            session,
            r#type: Some(proto::permission_denied::DenyType::Permission as i32),
            ..Default::default()
        };
    // A kick refusal answers the kick dialog.
    c.server.send(
        MessageType::PermissionDenied,
        &refuse(Some(ALEX), Some(0), permissions::KICK),
    );
    let (handled, kind, _) = denied(&mut c).await;
    assert!(handled);
    assert_eq!(kind, DenialKind::Permission);
    // A refused ban list read answers the Bans tab.
    c.server.send(
        MessageType::PermissionDenied,
        &refuse(None, Some(0), permissions::BAN),
    );
    assert!(denied(&mut c).await.0);
    // A refused channel entry nobody asked a dialog for is shown by the UI.
    c.server.send(
        MessageType::PermissionDenied,
        &refuse(None, Some(1), permissions::ENTER),
    );
    let (handled, _, channel) = denied(&mut c).await;
    assert!(!handled);
    assert_eq!(channel, Some(1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_ban_list_and_the_registered_users_come_from_the_answers() {
    let c = connect(admin_welcome(), "Me").await;
    let engine = c.engine.clone();
    let server_id = c.server_id;
    let bans = tokio::spawn(async move { engine.ban_list_open(server_id).await });
    let query: proto::BanList = c.server.expect(MessageType::BanList);
    assert_eq!(query.query, Some(true));
    c.server.send(
        MessageType::BanList,
        &proto::BanList {
            bans: vec![proto::ban_list::BanEntry {
                address: vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 10, 0, 0, 1],
                mask: 128,
                name: Some("Troll".into()),
                ..Default::default()
            }],
            query: None,
        },
    );
    let bans = bans.await.expect("task").expect("bans");
    assert_eq!(bans.len(), 1);
    assert_eq!(bans[0].name.as_deref(), Some("Troll"));

    let engine = c.engine.clone();
    let users = tokio::spawn(async move { engine.registered_open(server_id).await });
    let _: proto::UserList = c.server.expect(MessageType::UserList);
    c.server.send(
        MessageType::UserList,
        &proto::UserList {
            users: vec![proto::user_list::User {
                user_id: 7,
                name: Some("Dana".into()),
                ..Default::default()
            }],
        },
    );
    let users = users.await.expect("task").expect("users");
    assert!(users.iter().any(|u| u.name == "Dana"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn watched_people_get_their_stats() {
    let mut c = connect(welcome(), "Me").await;
    c.engine
        .user_stats_watch(c.server_id, vec![ALEX])
        .expect("watch");
    let asked: proto::UserStats = c.server.expect(MessageType::UserStats);
    assert_eq!(asked.session, Some(ALEX));
    c.server.send(
        MessageType::UserStats,
        &proto::UserStats {
            session: Some(ALEX),
            tcp_ping_avg: Some(42.0),
            ..Default::default()
        },
    );
    let stats = c
        .event(|e| match e {
            EngineEvent::UserStatsChanged(s) if s.session == ALEX => Some(s),
            _ => None,
        })
        .await;
    assert_eq!(stats.session, ALEX);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn context_actions_from_the_server_are_listed() {
    let mut c = connect(welcome(), "Me").await;
    c.server.send(
        MessageType::ContextActionModify,
        &proto::ContextActionModify {
            action: "dice".into(),
            text: Some("Roll dice".into()),
            context: Some(proto::context_action_modify::Context::Channel as u32),
            operation: Some(proto::context_action_modify::Operation::Add as i32),
        },
    );
    let actions = c
        .event(|e| match e {
            EngineEvent::ContextActionsChanged(a) if !a.is_empty() => Some(a),
            _ => None,
        })
        .await;
    assert_eq!(actions[0].label, "Roll dice");
    assert!(actions[0].channel);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn people_in_voice_keep_their_volume_when_they_come_back() {
    let (mut c, _devices) = connected_with_audio(welcome(), "Me").await;
    c.engine.join_channel(c.server_id, 1).expect("join");
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(Some(_))).then_some(()))
        .await;
    c.engine
        .person_set_volume(c.server_id, ALEX, 60)
        .expect("volume");
    c.server.send(
        MessageType::UserRemove,
        &proto::UserRemove {
            session: ALEX,
            ..Default::default()
        },
    );
    c.event(|e| matches!(e, EngineEvent::UserRemoved { session: ALEX, .. }).then_some(()))
        .await;
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(5),
            name: Some("Alex".into()),
            channel_id: Some(1),
            hash: Some("aa11".into()),
            ..Default::default()
        },
    );
    let back = c
        .event(|e| match e {
            EngineEvent::UserUpserted(u) if u.session == 5 => Some(u),
            _ => None,
        })
        .await;
    assert_eq!(back.volume, 60);
}

fn hello_from(session: u32) -> proto::PluginDataTransmission {
    proto::PluginDataTransmission {
        sender_session: Some(session),
        receiver_sessions: vec![OWN_SESSION],
        data: Some(crate::mumcord::encode(true)),
        data_id: Some(crate::mumcord::DATA_ID.into()),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mumcord_hello_marks_the_person_and_is_answered() {
    let mut c = connect(welcome(), "Me").await;
    c.server
        .send(MessageType::PluginDataTransmission, &hello_from(ALEX));
    let alex = c
        .event(|e| match e {
            EngineEvent::UserUpserted(u) if u.session == ALEX && u.mumcord_features.is_some() => {
                Some(u)
            }
            _ => None,
        })
        .await;
    assert!(alex.mumcord_bot.is_none());
    let answer = loop {
        let data: proto::PluginDataTransmission =
            c.server.expect(MessageType::PluginDataTransmission);
        if data.receiver_sessions == vec![ALEX] {
            break data;
        }
    };
    assert_eq!(answer.data_id.as_deref(), Some(crate::mumcord::DATA_ID));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_a_blocked_person_sends_reaches_the_features() {
    let mut c = connect(welcome().user(3, "Bea", 1, None), "Me").await;
    c.engine.block_session(c.server_id, ALEX).expect("block");
    c.server
        .send(MessageType::PluginDataTransmission, &hello_from(ALEX));
    // Bea's message comes after the hello, so the hello was handled once it arrives.
    c.server.send(
        MessageType::TextMessage,
        &proto::TextMessage {
            actor: Some(3),
            channel_id: vec![0],
            message: "after".into(),
            ..Default::default()
        },
    );
    c.event(|e| matches!(e, EngineEvent::MessageReceived(_)).then_some(()))
        .await;
    let snapshot = c.engine.snapshot_of(c.server_id).expect("snapshot");
    let alex = snapshot
        .users
        .iter()
        .find(|u| u.session == ALEX)
        .expect("alex");
    assert!(alex.mumcord_features.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_description_known_by_hash_is_asked_for_once() {
    let mut c = connect(welcome(), "Me").await;
    assert!(c.engine.channel_description_request(999, 1).is_err());
    assert!(
        c.engine
            .channel_description_request(c.server_id, 42)
            .is_err()
    );
    c.server.send(
        MessageType::ChannelState,
        &proto::ChannelState {
            channel_id: Some(1),
            description_hash: Some(vec![7; 20]),
            ..Default::default()
        },
    );
    c.event(|e| match e {
        EngineEvent::ChannelUpserted(v) if v.id == 1 && v.has_description => Some(()),
        _ => None,
    })
    .await;
    c.engine
        .channel_description_request(c.server_id, 1)
        .expect("request");
    c.engine
        .channel_description_request(c.server_id, 1)
        .expect("no-op");
    let asked: proto::RequestBlob = c.server.expect(MessageType::RequestBlob);
    assert_eq!(asked.channel_description, vec![1]);
    c.server.send(
        MessageType::ChannelState,
        &proto::ChannelState {
            channel_id: Some(1),
            description: Some("<b>Welcome</b>".into()),
            ..Default::default()
        },
    );
    let lobby = c
        .event(|e| match e {
            EngineEvent::ChannelUpserted(v) if v.id == 1 && v.description.is_some() => Some(v),
            _ => None,
        })
        .await;
    assert!(lobby.description.expect("text").contains("Welcome"));
    assert!(
        c.server
            .try_expect::<proto::RequestBlob>(
                MessageType::RequestBlob,
                std::time::Duration::from_millis(100)
            )
            .is_none(),
        "asked only once"
    );
}
