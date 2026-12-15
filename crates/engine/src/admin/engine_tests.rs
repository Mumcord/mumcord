//! Kick, ban and the admin actions on a person through a connected engine and the fake server:
//! what goes out, and how the server's answer (or refusal) ends the wait.

use std::net::{IpAddr, Ipv4Addr};

use mumble_client_protocol::ban::{self, Ban};
use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto::permission_denied::DenyType;
use mumble_client_protocol::{permissions, proto};

use super::{ActionOutcome, BanOutcome, BanRequest, MassMoveOutcome, ModerateAction};
use crate::chat::test_support::{ExpectWhere, connect};
use crate::session::ErrorKind;
use crate::test_server::{Connected, FakeServer, OWN_SESSION, Welcome};

const ALEX: u32 = 2;
const ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 7));

fn with_alex() -> Welcome {
    Welcome::default().user(ALEX, "Alex", 0, Some("admin-tests-alex"))
}

/// Mumble 1.6, which reads the two ban fields of `UserRemove`.
fn mumble_1_6(welcome: Welcome) -> Welcome {
    Welcome {
        version_v2: (1u64 << 48) | (6u64 << 32),
        ..welcome
    }
}

/// Answers the next ban list query with `list`.
fn answer_ban_query(server: &FakeServer, list: &[Ban]) {
    let query: proto::BanList = server.expect(MessageType::BanList);
    assert_eq!(query.query, Some(true));
    server.send(MessageType::BanList, &ban::to_message(list));
}

/// Answers the client's `UserStats` request for `session` with an address and online time.
fn answer_stats(server: &FakeServer, session: u32) {
    let asked: proto::UserStats = server.expect(MessageType::UserStats);
    assert_eq!(asked.session, Some(session));
    let IpAddr::V4(v4) = ADDRESS else {
        unreachable!()
    };
    server.send(
        MessageType::UserStats,
        &proto::UserStats {
            session: Some(session),
            address: Some(v4.to_ipv6_mapped().octets().to_vec()),
            onlinesecs: Some(60),
            ..Default::default()
        },
    );
}

fn removed(server: &FakeServer, session: u32) {
    server.send(
        MessageType::UserRemove,
        &proto::UserRemove {
            session,
            ..Default::default()
        },
    );
}

fn request() -> BanRequest {
    BanRequest {
        reason: Some("spam".into()),
        duration_secs: 3600,
        by_cert: true,
        by_ip: true,
        mask: 32,
        remove_now: true,
        force: false,
        quick: false,
    }
}

/// Opens the ban dialog on Alex, so the engine knows the address.
async fn open_dialog(c: &Connected) -> super::PersonView {
    let engine = c.engine.clone();
    let server_id = c.server_id;
    let view = tokio::spawn(async move { engine.admin_target(server_id, ALEX).await });
    answer_stats(&c.server, ALEX);
    answer_ban_query(&c.server, &[]);
    view.await.unwrap().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kick_is_confirmed_by_the_removal_or_ended_by_a_refusal() {
    let c = connect(with_alex(), "Me").await;
    let server_id = c.server_id;
    assert!(c.engine.can_kick(server_id).unwrap());
    let own = c
        .engine
        .kick_person(server_id, OWN_SESSION, None)
        .await
        .unwrap_err();
    assert_eq!(own.kind, ErrorKind::InvalidInput);

    let engine = c.engine.clone();
    let kick = tokio::spawn(async move { engine.kick_person(server_id, ALEX, Some("bye")).await });
    let sent: proto::UserRemove = c.server.expect(MessageType::UserRemove);
    assert_eq!(sent.session, ALEX);
    assert_eq!(sent.reason.as_deref(), Some("bye"));
    assert_eq!(sent.ban, Some(false));
    removed(&c.server, ALEX);
    assert_eq!(kick.await.unwrap().unwrap(), ActionOutcome::Confirmed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_kick_names_the_servers_reason() {
    let c = connect(with_alex(), "Me").await;
    let server_id = c.server_id;
    let engine = c.engine.clone();
    let kick = tokio::spawn(async move { engine.kick_person(server_id, ALEX, None).await });
    let _: proto::UserRemove = c.server.expect(MessageType::UserRemove);
    c.server.send(
        MessageType::PermissionDenied,
        &proto::PermissionDenied {
            r#type: Some(DenyType::Permission as i32),
            permission: Some(permissions::KICK),
            session: Some(ALEX),
            channel_id: Some(0),
            ..Default::default()
        },
    );
    let error = kick.await.unwrap().unwrap_err();
    assert_eq!(error.kind, ErrorKind::PermissionDenied);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_the_rights_nothing_is_offered_or_sent() {
    let welcome = Welcome {
        permissions: Some(0),
        ..with_alex()
    };
    let c = connect(welcome, "Me").await;
    let server_id = c.server_id;
    assert!(!c.engine.can_kick(server_id).unwrap());
    let target = c.engine.admin_target(server_id, ALEX).await.unwrap_err();
    assert_eq!(target.kind, ErrorKind::PermissionDenied);
    let kick = c
        .engine
        .kick_person(server_id, ALEX, None)
        .await
        .unwrap_err();
    assert_eq!(kick.kind, ErrorKind::PermissionDenied);
    let ban = c
        .engine
        .ban_person(server_id, ALEX, &request())
        .await
        .unwrap_err();
    assert_eq!(ban.kind, ErrorKind::PermissionDenied);
    let mute = c
        .engine
        .person_set_server_mute(server_id, ALEX, true)
        .await
        .unwrap_err();
    assert_eq!(mute.kind, ErrorKind::PermissionDenied);
    let moved = c.engine.move_all(server_id, 0).await.unwrap_err();
    assert_eq!(moved.kind, ErrorKind::PermissionDenied);
    // The client's own state goes out after the login; nothing about Alex does.
    assert!(c.server.drain().iter().all(|f| {
        let about_alex = f.kind == MessageType::UserState as u16
            && <proto::UserState as prost::Message>::decode(f.payload.clone())
                .is_ok_and(|m| m.session == Some(ALEX));
        f.kind != MessageType::UserRemove as u16 && !about_alex
    }));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_ban_is_saved_in_the_list_and_removes_the_person() {
    let c = connect(with_alex(), "Me").await;
    let server_id = c.server_id;
    let view = open_dialog(&c).await;
    assert_eq!(view.address, Some(ADDRESS));
    assert_eq!(view.online_secs, Some(60));
    assert!(view.ban_list_readable && view.can_kick && view.can_ban);
    assert_eq!(view.cert_hash.as_deref(), Some("admin-tests-alex"));
    assert!(!view.cert_only_ban);

    let own = c
        .engine
        .ban_person(server_id, OWN_SESSION, &request())
        .await
        .unwrap_err();
    assert_eq!(own.kind, ErrorKind::InvalidInput);
    let too_wide = c
        .engine
        .ban_person(
            server_id,
            ALEX,
            &BanRequest {
                mask: 33,
                ..request()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(too_wide.kind, ErrorKind::InvalidInput);

    let engine = c.engine.clone();
    let ban = tokio::spawn(async move { engine.ban_person(server_id, ALEX, &request()).await });
    answer_ban_query(&c.server, &[]);
    let written: proto::BanList = c.server.expect(MessageType::BanList);
    let entries = ban::from_message(&written);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].address, ADDRESS);
    assert_eq!(entries[0].hash.as_deref(), Some("admin-tests-alex"));
    assert_eq!(entries[0].duration, 3600);
    answer_ban_query(&c.server, &entries);
    let kick: proto::UserRemove = c.server.expect(MessageType::UserRemove);
    assert_eq!(kick.reason.as_deref(), Some("spam"));
    removed(&c.server, ALEX);
    assert_eq!(
        ban.await.unwrap().unwrap(),
        BanOutcome::Saved {
            key: "192.0.2.7/32|admin-tests-alex".into(),
            removed: true,
        }
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_ban_that_already_stands_otherwise_is_a_conflict() {
    let c = connect(with_alex(), "Me").await;
    let server_id = c.server_id;
    open_dialog(&c).await;
    let standing = Ban {
        address: ADDRESS,
        mask: 32,
        name: Some("Alex".into()),
        hash: Some("admin-tests-alex".into()),
        reason: Some("other".into()),
        start: None,
        duration: 0,
    };
    let engine = c.engine.clone();
    let ban = tokio::spawn(async move {
        engine
            .ban_person(
                server_id,
                ALEX,
                &BanRequest {
                    remove_now: false,
                    ..request()
                },
            )
            .await
    });
    answer_ban_query(&c.server, std::slice::from_ref(&standing));
    let BanOutcome::Conflict { key, fresh } = ban.await.unwrap().unwrap() else {
        panic!("expected a conflict");
    };
    assert_eq!(key, standing.key());
    assert_eq!(fresh[0].reason.as_deref(), Some("other"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_ban_without_kicking_leaves_the_person() {
    let c = connect(with_alex(), "Me").await;
    let server_id = c.server_id;
    // Without a known address the list cannot take a ban.
    let unknown = c
        .engine
        .ban_person(server_id, ALEX, &request())
        .await
        .unwrap_err();
    assert_eq!(unknown.kind, ErrorKind::InvalidInput);
    open_dialog(&c).await;
    let engine = c.engine.clone();
    let ban = tokio::spawn(async move {
        engine
            .ban_person(
                server_id,
                ALEX,
                &BanRequest {
                    by_cert: false,
                    remove_now: false,
                    ..request()
                },
            )
            .await
    });
    answer_ban_query(&c.server, &[]);
    let written: proto::BanList = c.server.expect(MessageType::BanList);
    let entries = ban::from_message(&written);
    assert_eq!(entries[0].hash, None);
    answer_ban_query(&c.server, &entries);
    assert_eq!(
        ban.await.unwrap().unwrap(),
        BanOutcome::Saved {
            key: "192.0.2.7/32|admin-tests-alex".into(),
            removed: false,
        }
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_quick_ban_is_the_servers_own_ban() {
    let c = connect(with_alex(), "Me").await;
    let server_id = c.server_id;
    let engine = c.engine.clone();
    let ban = tokio::spawn(async move {
        engine
            .ban_person(
                server_id,
                ALEX,
                &BanRequest {
                    quick: true,
                    ..request()
                },
            )
            .await
    });
    let sent: proto::UserRemove = c.server.expect(MessageType::UserRemove);
    assert_eq!(sent.ban, Some(true));
    assert_eq!(sent.ban_certificate, None);
    removed(&c.server, ALEX);
    assert_eq!(ban.await.unwrap().unwrap(), BanOutcome::QuickBanned);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mumble_1_6_bans_the_certificate_alone() {
    let c = connect(mumble_1_6(with_alex()), "Me").await;
    let server_id = c.server_id;
    let view = open_dialog(&c).await;
    assert!(view.cert_only_ban);
    let engine = c.engine.clone();
    let ban = tokio::spawn(async move {
        engine
            .ban_person(
                server_id,
                ALEX,
                &BanRequest {
                    by_ip: false,
                    ..request()
                },
            )
            .await
    });
    let sent: proto::UserRemove = c.server.expect(MessageType::UserRemove);
    assert_eq!(sent.ban, Some(true));
    assert_eq!(sent.ban_ip, Some(false));
    removed(&c.server, ALEX);
    assert_eq!(ban.await.unwrap().unwrap(), BanOutcome::QuickBanned);
}

/// Runs one state change on Alex and lets the server echo `echo`.
async fn changed<F>(
    c: &Connected,
    change: impl FnOnce(crate::session::Engine) -> F,
    echo: proto::UserState,
) -> proto::UserState
where
    F: Future<Output = crate::session::EngineResult<ActionOutcome>> + Send + 'static,
{
    let task = tokio::spawn(change(c.engine.clone()));
    let sent: proto::UserState = c
        .server
        .expect_where(MessageType::UserState, |m: &proto::UserState| {
            m.session == Some(ALEX)
        });
    c.server.send(MessageType::UserState, &echo);
    assert_eq!(task.await.unwrap().unwrap(), ActionOutcome::Confirmed);
    sent
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn state_changes_name_the_person_and_end_with_the_echo() {
    let c = connect(with_alex(), "Me").await;
    let id = c.server_id;
    let echo = |m: proto::UserState| proto::UserState {
        session: Some(ALEX),
        ..m
    };
    let mute = changed(
        &c,
        move |e| async move { e.person_set_server_mute(id, ALEX, true).await },
        echo(proto::UserState {
            mute: Some(true),
            ..Default::default()
        }),
    )
    .await;
    assert_eq!((mute.session, mute.mute), (Some(ALEX), Some(true)));
    let deaf = changed(
        &c,
        move |e| async move { e.person_set_server_deafen(id, ALEX, true).await },
        echo(proto::UserState {
            deaf: Some(true),
            mute: Some(true),
            ..Default::default()
        }),
    )
    .await;
    assert_eq!((deaf.deaf, deaf.mute), (Some(true), Some(true)));
    let priority = changed(
        &c,
        move |e| async move { e.person_set_priority(id, ALEX, true).await },
        echo(proto::UserState {
            priority_speaker: Some(true),
            ..Default::default()
        }),
    )
    .await;
    assert_eq!(priority.priority_speaker, Some(true));
    let register = changed(
        &c,
        move |e| async move { e.person_register(id, ALEX).await },
        echo(proto::UserState {
            user_id: Some(12),
            ..Default::default()
        }),
    )
    .await;
    assert_eq!(register.user_id, Some(0));

    // Now registered, a second registration is refused before anything is sent.
    let again = c.engine.person_register(id, ALEX).await.unwrap_err();
    assert_eq!(again.kind, ErrorKind::InvalidInput);
    let own = c
        .engine
        .person_set_server_mute(id, OWN_SESSION, true)
        .await
        .unwrap_err();
    assert_eq!(own.kind, ErrorKind::InvalidInput);
    let nobody = c
        .engine
        .person_set_priority(id, 99, true)
        .await
        .unwrap_err();
    assert_eq!(nobody.kind, ErrorKind::NotFound);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guest_cannot_be_registered() {
    let c = connect(Welcome::default().user(ALEX, "Guest", 0, None), "Me").await;
    let error = c
        .engine
        .person_register(c.server_id, ALEX)
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidInput);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn moderation_sends_one_state_for_the_person() {
    let c = connect(with_alex(), "Me").await;
    let id = c.server_id;
    let unknown = c
        .engine
        .person_moderate(id, 99, ModerateAction::Unsuppress)
        .unwrap_err();
    assert_eq!(unknown.kind, ErrorKind::NotFound);
    for action in [
        ModerateAction::Mute(false),
        ModerateAction::Deafen(true),
        ModerateAction::PrioritySpeaker(true),
        ModerateAction::Unsuppress,
        ModerateAction::ResetComment,
        ModerateAction::ResetAvatar,
    ] {
        c.engine.person_moderate(id, ALEX, action).unwrap();
        let sent: proto::UserState = c
            .server
            .expect_where(MessageType::UserState, |m: &proto::UserState| {
                m.session == Some(ALEX)
            });
        assert_eq!(sent.session, Some(ALEX));
        assert_eq!(sent, action.message(ALEX));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mass_move_counts_who_arrived() {
    let c = connect(
        with_alex()
            .channel(51, 0, "admin-tests-target")
            .user(3, "Bo", 0, Some("admin-tests-bo")),
        "Me",
    )
    .await;
    let id = c.server_id;
    assert_eq!(
        c.engine.move_all(id, 0).await.unwrap(),
        MassMoveOutcome::Done { moved: 0, total: 3 }
    );
    let engine = c.engine.clone();
    let moving = tokio::spawn(async move { engine.move_all(id, 51).await });
    let mut asked = Vec::new();
    for _ in 0..3 {
        let sent: proto::UserState = c
            .server
            .expect_where(MessageType::UserState, |m: &proto::UserState| {
                m.channel_id.is_some()
            });
        assert_eq!(sent.channel_id, Some(51));
        asked.push(sent.session.unwrap());
    }
    asked.sort_unstable();
    assert_eq!(asked, [OWN_SESSION, ALEX, 3]);
    // One mass move per server at a time.
    assert_eq!(
        c.engine.move_all(id, 51).await.unwrap(),
        MassMoveOutcome::AlreadyRunning
    );
    // Bo stays behind: the server refuses that move silently.
    for session in [OWN_SESSION, ALEX] {
        c.server.send(
            MessageType::UserState,
            &proto::UserState {
                session: Some(session),
                channel_id: Some(51),
                ..Default::default()
            },
        );
    }
    assert_eq!(
        moving.await.unwrap().unwrap(),
        MassMoveOutcome::Done { moved: 2, total: 3 }
    );
    c.engine.admin_close(id);
}
