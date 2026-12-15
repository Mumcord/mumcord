//! Reading and saving a channel's rules through a connected engine and the fake server: the
//! names of the people the rules name, the re-read before and after a save, and refusals.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto::permission_denied::DenyType;
use mumble_client_protocol::{permissions, proto};

use super::{AclRule, AclSaveOutcome, ChannelAcl, PasswordState};
use crate::chat::test_support::connect;
use crate::session::ErrorKind;
use crate::test_server::{FakeServer, FakeUser, Welcome};

const ROOM: u32 = 81;

/// Alex is online with account 7.
fn welcome() -> Welcome {
    let mut welcome = Welcome::default().channel(ROOM, 0, "Rules");
    welcome.users.push(FakeUser {
        session: 2,
        name: "Alex".into(),
        channel: ROOM,
        hash: Some("acl-tests-alex".into()),
        user_id: Some(7),
    });
    welcome
}

/// The rules on the server: group `admin` with Alex (7) and Zoe (20, offline), a rule for Zoe.
fn rules(grant: u32) -> proto::Acl {
    proto::Acl {
        channel_id: ROOM,
        inherit_acls: Some(true),
        groups: vec![proto::acl::ChanGroup {
            name: "admin".into(),
            inherited: Some(false),
            add: vec![7, 20],
            ..Default::default()
        }],
        acls: vec![proto::acl::ChanAcl {
            apply_here: Some(true),
            apply_subs: Some(false),
            inherited: Some(false),
            user_id: Some(20),
            grant: Some(grant),
            deny: Some(0),
            ..Default::default()
        }],
        query: None,
    }
}

/// Answers the next ACL query with `answer`.
fn answer_query(server: &FakeServer, answer: &proto::Acl) {
    let query: proto::Acl = server.expect(MessageType::Acl);
    assert_eq!((query.channel_id, query.query), (ROOM, Some(true)));
    server.send(MessageType::Acl, answer);
}

fn refuse_write(server: &FakeServer) {
    server.send(
        MessageType::PermissionDenied,
        &proto::PermissionDenied {
            r#type: Some(DenyType::Permission as i32),
            permission: Some(permissions::WRITE),
            channel_id: Some(ROOM),
            ..Default::default()
        },
    );
}

async fn read(c: &crate::test_server::Connected, answer: &proto::Acl) -> ChannelAcl {
    let engine = c.engine.clone();
    let id = c.server_id;
    let task = tokio::spawn(async move { engine.channel_acl_read(id, ROOM).await });
    answer_query(&c.server, answer);
    let asked: proto::QueryUsers = c.server.expect(MessageType::QueryUsers);
    assert_eq!(asked.ids, vec![20]);
    c.server.send(
        MessageType::QueryUsers,
        &proto::QueryUsers {
            ids: vec![20],
            names: vec!["Zoe".into()],
        },
    );
    task.await.unwrap().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_rules_come_with_the_names_of_the_people_they_name() {
    let c = connect(welcome(), "Me").await;
    let acl = read(&c, &rules(permissions::SPEAK)).await;
    assert_eq!(acl.channel_id, ROOM);
    assert_eq!(acl.groups[0].add, vec![7, 20]);
    assert_eq!(acl.rules[0].user_id, Some(20));
    assert_eq!(acl.user_names.get(&7).map(String::as_str), Some("Alex"));
    assert_eq!(acl.user_names.get(&20).map(String::as_str), Some("Zoe"));
    assert_eq!(super::password_of(&acl), PasswordState::None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_save_reads_before_and_after_writing() {
    let c = connect(welcome(), "Me").await;
    let id = c.server_id;
    let start = read(&c, &rules(permissions::SPEAK)).await;
    let mut edited = start.clone();
    edited.rules.push(AclRule {
        inherited: false,
        apply_here: true,
        apply_subs: true,
        user_id: None,
        group: Some("all".into()),
        grant: 0,
        deny: permissions::SPEAK,
    });

    let engine = c.engine.clone();
    let (acl, from) = (edited.clone(), start.clone());
    let save = tokio::spawn(async move { engine.channel_acl_save(id, &acl, &from, false).await });
    answer_query(&c.server, &rules(permissions::SPEAK));
    let written: proto::Acl = c.server.expect(MessageType::Acl);
    assert_eq!(written.query, Some(false));
    assert_eq!(written.acls.len(), 2);
    assert_eq!(written.acls[1].group.as_deref(), Some("all"));
    let mut after = rules(permissions::SPEAK);
    after.acls = written.acls.clone();
    answer_query(&c.server, &after);
    let AclSaveOutcome::Saved(saved) = save.await.unwrap().unwrap() else {
        panic!("expected the save to go through");
    };
    assert_eq!(saved.rules.len(), 2);

    // Someone changed the rules meanwhile: the save stops and hands the fresh ones back.
    let engine = c.engine.clone();
    let save =
        tokio::spawn(async move { engine.channel_acl_save(id, &edited, &start, false).await });
    answer_query(&c.server, &rules(permissions::SPEAK | permissions::MOVE));
    let AclSaveOutcome::Conflict(fresh) = save.await.unwrap().unwrap() else {
        panic!("expected a conflict");
    };
    assert_eq!(fresh.rules[0].grant, permissions::SPEAK | permissions::MOVE);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_password_save_after_which_the_rules_cannot_be_read_counts_as_saved() {
    let c = connect(welcome(), "Me").await;
    let id = c.server_id;
    let start = read(&c, &rules(permissions::SPEAK)).await;
    let other = ChannelAcl {
        channel_id: 1,
        ..start.clone()
    };
    let wrong = c
        .engine
        .channel_password_save(id, ROOM, Some("pw"), &other, false)
        .await
        .unwrap_err();
    assert_eq!(wrong.kind, ErrorKind::InvalidInput);

    let engine = c.engine.clone();
    let from = start.clone();
    let save = tokio::spawn(async move {
        engine
            .channel_password_save(id, ROOM, Some("pw"), &from, true)
            .await
    });
    answer_query(&c.server, &rules(0));
    let written: proto::Acl = c.server.expect(MessageType::Acl);
    assert!(
        written
            .acls
            .iter()
            .any(|a| a.group.as_deref() == Some("#pw") && a.grant.unwrap_or(0) != 0)
    );
    let _: proto::Acl = c.server.expect(MessageType::Acl);
    refuse_write(&c.server);
    let AclSaveOutcome::Saved(saved) = save.await.unwrap().unwrap() else {
        panic!("expected the save to count");
    };
    assert_eq!(super::password_of(&saved), PasswordState::Set("pw".into()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_read_names_the_right_and_a_disconnect_ends_it() {
    let c = connect(welcome(), "Me").await;
    let id = c.server_id;
    let engine = c.engine.clone();
    let task = tokio::spawn(async move { engine.channel_acl_read(id, ROOM).await });
    let _: proto::Acl = c.server.expect(MessageType::Acl);
    refuse_write(&c.server);
    assert_eq!(
        task.await.unwrap().unwrap_err().kind,
        ErrorKind::PermissionDenied
    );

    let engine = c.engine.clone();
    let task = tokio::spawn(async move { engine.channel_acl_read(id, ROOM).await });
    let _: proto::Acl = c.server.expect(MessageType::Acl);
    c.engine.disconnect(id);
    assert_eq!(
        task.await.unwrap().unwrap_err().kind,
        ErrorKind::NotConnected
    );
}
