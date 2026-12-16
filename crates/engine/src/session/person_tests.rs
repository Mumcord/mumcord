//! What the UI asks about other people, against the fake server.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;

use super::test_support::connected_with_audio;
use crate::chat::test_support::connect;
use crate::test_server::{Connected, OWN_SESSION, Welcome};
use crate::{ActionOutcome, EngineEvent, ErrorKind, UserView};

const ALEX: u32 = 2;
const BEA: u32 = 3;

fn welcome() -> Welcome {
    Welcome::default()
        .channel(1, 0, "Lobby")
        .user(ALEX, "Alex", 1, Some("aa11"))
        .user(BEA, "Bea", 1, None)
}

async fn upserted(c: &mut Connected, session: u32) -> UserView {
    c.event(|e| match e {
        EngineEvent::UserUpserted(u) if u.session == session => Some(u),
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn volume_and_local_mute_are_saved_and_published() {
    let mut c = connect(welcome(), "Me").await;
    let err = c
        .engine
        .person_set_volume(c.server_id, ALEX, 201)
        .expect_err("too loud");
    assert_eq!(err.kind, ErrorKind::InvalidInput);
    c.engine
        .person_set_volume(c.server_id, ALEX, 150)
        .expect("volume");
    assert_eq!(upserted(&mut c, ALEX).await.volume, 150);
    c.engine
        .person_set_local_mute(c.server_id, ALEX, true)
        .expect("mute");
    let alex = upserted(&mut c, ALEX).await;
    assert!(alex.local_mute);
    assert_eq!(alex.volume, 150, "the volume stays");

    assert!(
        c.engine
            .person_set_share_volume(c.server_id, ALEX, 300)
            .is_err()
    );
    c.engine
        .person_set_share_volume(c.server_id, ALEX, 40)
        .expect("share volume");
    assert_eq!(upserted(&mut c, ALEX).await.share_volume, 40);
    assert_eq!(c.engine.person_share_volume(c.server_id, ALEX), 40);
    assert_eq!(c.engine.person_share_volume(c.server_id, 99), 100);

    let unknown = c
        .engine
        .person_set_volume(c.server_id, 99, 100)
        .expect_err("unknown person");
    assert_eq!(unknown.kind, ErrorKind::NotFound);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_person_in_voice_reaches_the_pipeline() {
    let (mut c, _devices) = connected_with_audio(welcome(), "Me").await;
    c.engine.join_channel(c.server_id, 1).expect("join");
    let _: proto::UserState = c.server.expect(MessageType::UserState);
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(Some(_))).then_some(()))
        .await;
    c.engine
        .person_set_volume(c.server_id, ALEX, 80)
        .expect("volume");
    assert_eq!(upserted(&mut c, ALEX).await.volume, 80);
    // Blocking someone in voice mutes their voice; the block is kept.
    c.engine.block_session(c.server_id, ALEX).expect("block");
    assert!(
        c.engine
            .blocked_users()
            .expect("blocked")
            .iter()
            .any(|b| b.cert_hash.as_deref() == Some("aa11"))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_note_is_kept_and_shown_in_the_profile() {
    let c = connect(welcome(), "Me").await;
    c.engine
        .person_set_note(c.server_id, ALEX, "met at the meetup")
        .expect("note");
    let profile = c
        .engine
        .person_profile(c.server_id, ALEX)
        .await
        .expect("profile");
    assert_eq!(profile.note, "met at the meetup");
    assert_eq!(profile.comment, None);
    assert!(c.engine.person_set_note(c.server_id, 99, "nobody").is_err());
    let err = c
        .engine
        .person_profile(c.server_id, 99)
        .await
        .expect_err("unknown");
    assert_eq!(err.kind, ErrorKind::NotFound);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_announced_by_hash_is_fetched_from_the_server() {
    let mut c = connect(welcome(), "Me").await;
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(ALEX),
            comment_hash: Some(vec![1; 20]),
            ..Default::default()
        },
    );
    // Once the engine knows the hash, the profile asks for the comment.
    c.event(|e| match e {
        EngineEvent::UserUpserted(u) if u.session == ALEX && u.has_comment => Some(()),
        _ => None,
    })
    .await;
    let engine = c.engine.clone();
    let server_id = c.server_id;
    let ask = tokio::spawn(async move { engine.person_profile(server_id, ALEX).await });
    let request: proto::RequestBlob = c.server.expect(MessageType::RequestBlob);
    assert_eq!(request.session_comment, vec![ALEX]);
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(ALEX),
            comment: Some("<b>hi</b> there".into()),
            ..Default::default()
        },
    );
    let profile = ask.await.expect("task").expect("profile");
    assert!(profile.comment.expect("comment").contains("there"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_own_profile_leaves_out_the_status_lines() {
    let mut c = connect(welcome(), "Me").await;
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(OWN_SESSION),
            comment: Some("about me".into()),
            ..Default::default()
        },
    );
    c.event(|e| match e {
        EngineEvent::UserUpserted(u) if u.session == OWN_SESSION && u.has_comment => Some(()),
        _ => None,
    })
    .await;
    let profile = c
        .engine
        .person_profile(c.server_id, OWN_SESSION)
        .await
        .expect("profile");
    assert_eq!(profile.comment.as_deref(), Some("about me"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn friends_need_a_certificate_and_are_not_the_user() {
    let mut c = connect(welcome(), "Me").await;
    assert!(c.engine.friend_add(c.server_id, OWN_SESSION).is_err());
    assert!(c.engine.friend_add(c.server_id, BEA).is_err(), "no cert");
    assert!(c.engine.friend_add(c.server_id, 99).is_err());
    c.engine.friend_add(c.server_id, ALEX).expect("friend");
    let friends = c
        .event(|e| match e {
            EngineEvent::FriendsChanged(f) => Some(f),
            _ => None,
        })
        .await;
    assert_eq!(friends.len(), 1);
    assert_eq!(c.engine.friends().len(), 1);
    c.engine.friend_remove("aa11").expect("remove");
    let friends = c
        .event(|e| match e {
            EngineEvent::FriendsChanged(f) => Some(f),
            _ => None,
        })
        .await;
    assert!(friends.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_move_is_confirmed_by_the_echo() {
    let c = connect(welcome(), "Me").await;
    let not_found = c
        .engine
        .person_move(c.server_id, ALEX, 42)
        .await
        .expect_err("unknown channel");
    assert_eq!(not_found.kind, ErrorKind::NotFound);
    assert!(c.engine.person_move(c.server_id, 99, 1).await.is_err());

    let engine = c.engine.clone();
    let server_id = c.server_id;
    let moving = tokio::spawn(async move { engine.person_move(server_id, ALEX, 0).await });
    let sent = loop {
        let s: proto::UserState = c.server.expect(MessageType::UserState);
        if s.session == Some(ALEX) {
            break s;
        }
    };
    assert_eq!(sent.channel_id, Some(0));
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(ALEX),
            actor: Some(OWN_SESSION),
            channel_id: Some(0),
            ..Default::default()
        },
    );
    let outcome = moving.await.expect("task").expect("move");
    assert_eq!(outcome, ActionOutcome::Confirmed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_friend_who_comes_back_is_shown_online() {
    let mut c = connect(welcome(), "Me").await;
    c.engine.friend_add(c.server_id, ALEX).expect("friend");
    c.server.send(
        MessageType::UserRemove,
        &proto::UserRemove {
            session: ALEX,
            ..Default::default()
        },
    );
    c.event(|e| match e {
        EngineEvent::FriendsChanged(f) if f.iter().all(|f| f.online.is_none()) => Some(()),
        _ => None,
    })
    .await;
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(7),
            name: Some("Alex".into()),
            channel_id: Some(1),
            hash: Some("aa11".into()),
            ..Default::default()
        },
    );
    let friends = c
        .event(|e| match e {
            EngineEvent::FriendsChanged(f) if f.iter().any(|f| f.online.is_some()) => Some(f),
            _ => None,
        })
        .await;
    assert_eq!(friends.len(), 1);
}
