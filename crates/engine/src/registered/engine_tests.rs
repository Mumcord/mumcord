//! The Registered users tab through a connected engine and the fake server: reading the list,
//! renaming and removing an account (each followed by a read), and the groups of an account.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto::permission_denied::DenyType;
use mumble_client_protocol::proto::{acl, user_list};
use mumble_client_protocol::{permissions, proto};

use super::{RegisteredOutcome, RegisteredView};
use crate::chat::test_support::connect;
use crate::session::ErrorKind;
use crate::test_server::{FakeServer, FakeUser, Welcome};

/// Alex is online with account 7, in channel 61.
fn welcome() -> Welcome {
    let mut welcome = Welcome::default().channel(61, 0, "Re\u{1}gistered");
    welcome.users.push(FakeUser {
        session: 2,
        name: "Alex".into(),
        channel: 61,
        hash: Some("registered-tests-alex".into()),
        user_id: Some(7),
    });
    welcome
}

fn account(user_id: u32, name: &str) -> user_list::User {
    user_list::User {
        user_id,
        name: Some(name.into()),
        last_seen: Some("2026-03-01T10:00:00".into()),
        last_channel: Some(61),
    }
}

/// Answers the next user list query with `users`.
fn answer_query(server: &FakeServer, users: Vec<user_list::User>) {
    let query: proto::UserList = server.expect(MessageType::UserList);
    assert!(query.users.is_empty());
    server.send(MessageType::UserList, &proto::UserList { users });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_list_shows_who_is_online_and_where_they_were() {
    let c = connect(welcome(), "Me").await;
    let id = c.server_id;
    assert!(c.engine.can_register(id).unwrap());
    let engine = c.engine.clone();
    let open = tokio::spawn(async move { engine.registered_open(id).await });
    answer_query(&c.server, vec![account(7, "Alex"), account(8, "Bo\u{7}")]);
    let views = open.await.unwrap().unwrap();
    assert_eq!(
        views[0],
        RegisteredView {
            user_id: 7,
            name: "Alex".into(),
            last_seen: Some("2026-03-01T10:00:00.000Z".into()),
            last_channel: Some("Registered".into()),
            online: true,
            cert_hash: Some("registered-tests-alex".into()),
        }
    );
    assert_eq!(views[1].name, "Bo");
    assert!(!views[1].online);
    assert_eq!(views[1].cert_hash, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rename_and_an_unregister_are_judged_by_the_list_afterwards() {
    let c = connect(welcome(), "Me").await;
    let id = c.server_id;
    let empty = c.engine.registered_rename(id, 8, "  ").await.unwrap_err();
    assert_eq!(empty.kind, ErrorKind::InvalidInput);
    let long = c
        .engine
        .registered_rename(id, 8, &"n".repeat(101))
        .await
        .unwrap_err();
    assert_eq!(long.kind, ErrorKind::InvalidInput);

    let engine = c.engine.clone();
    let rename = tokio::spawn(async move { engine.registered_rename(id, 8, " Bob ").await });
    let change: proto::UserList = c.server.expect(MessageType::UserList);
    assert_eq!(change.users.len(), 1);
    assert_eq!(change.users[0].user_id, 8);
    assert_eq!(change.users[0].name.as_deref(), Some("Bob"));
    answer_query(&c.server, vec![account(8, "Bob")]);
    assert!(matches!(
        rename.await.unwrap().unwrap(),
        RegisteredOutcome::Saved { .. }
    ));

    // The server kept the old name: the name another account holds is not taken.
    let engine = c.engine.clone();
    let rename = tokio::spawn(async move { engine.registered_rename(id, 8, "Alex").await });
    let _: proto::UserList = c.server.expect(MessageType::UserList);
    answer_query(&c.server, vec![account(7, "Alex"), account(8, "Bob")]);
    assert!(matches!(
        rename.await.unwrap().unwrap(),
        RegisteredOutcome::Kept { .. }
    ));

    let engine = c.engine.clone();
    let remove = tokio::spawn(async move { engine.registered_unregister(id, 8).await });
    let change: proto::UserList = c.server.expect(MessageType::UserList);
    assert_eq!(change.users[0].name, None);
    answer_query(&c.server, vec![account(7, "Alex")]);
    assert!(matches!(
        remove.await.unwrap().unwrap(),
        RegisteredOutcome::Saved { entries } if entries.len() == 1
    ));

    let engine = c.engine.clone();
    let remove = tokio::spawn(async move { engine.registered_unregister(id, 7).await });
    let _: proto::UserList = c.server.expect(MessageType::UserList);
    answer_query(&c.server, vec![account(7, "Alex")]);
    assert!(matches!(
        remove.await.unwrap().unwrap(),
        RegisteredOutcome::Kept { .. }
    ));
    c.engine.registered_close(id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_groups_come_from_the_channel_the_account_was_last_seen_in() {
    let c = connect(welcome(), "Me").await;
    let id = c.server_id;
    let engine = c.engine.clone();
    let open = tokio::spawn(async move { engine.registered_open(id).await });
    answer_query(&c.server, vec![account(7, "Alex")]);
    open.await.unwrap().unwrap();

    let engine = c.engine.clone();
    let groups = tokio::spawn(async move { engine.registered_groups(id, 7).await });
    let query: proto::Acl = c.server.expect(MessageType::Acl);
    assert_eq!(query.channel_id, 61);
    c.server.send(
        MessageType::Acl,
        &proto::Acl {
            channel_id: 61,
            groups: vec![
                acl::ChanGroup {
                    name: "mods".into(),
                    add: vec![7],
                    ..Default::default()
                },
                acl::ChanGroup {
                    name: "others".into(),
                    add: vec![9],
                    ..Default::default()
                },
            ],
            ..Default::default()
        },
    );
    assert_eq!(groups.await.unwrap().unwrap(), ["mods"]);

    // An account the list never named is looked up in the root channel; a refusal there
    // leaves the groups empty.
    let engine = c.engine.clone();
    let groups = tokio::spawn(async move { engine.registered_groups(id, 99).await });
    let query: proto::Acl = c.server.expect(MessageType::Acl);
    assert_eq!(query.channel_id, 0);
    c.server.send(
        MessageType::PermissionDenied,
        &proto::PermissionDenied {
            r#type: Some(DenyType::Permission as i32),
            permission: Some(permissions::WRITE),
            channel_id: Some(0),
            ..Default::default()
        },
    );
    assert!(groups.await.unwrap().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_query_names_the_reason_and_the_right_is_checked_first() {
    let c = connect(welcome(), "Me").await;
    let id = c.server_id;
    let engine = c.engine.clone();
    let open = tokio::spawn(async move { engine.registered_open(id).await });
    let _: proto::UserList = c.server.expect(MessageType::UserList);
    c.server.send(
        MessageType::PermissionDenied,
        &proto::PermissionDenied {
            r#type: Some(DenyType::Permission as i32),
            permission: Some(permissions::REGISTER),
            channel_id: Some(0),
            ..Default::default()
        },
    );
    let error = open.await.unwrap().unwrap_err();
    assert_eq!(error.kind, ErrorKind::PermissionDenied);

    let without = connect(
        Welcome {
            permissions: Some(0),
            ..welcome()
        },
        "Me",
    )
    .await;
    let id = without.server_id;
    assert!(!without.engine.can_register(id).unwrap());
    for error in [
        without.engine.registered_open(id).await.unwrap_err(),
        without
            .engine
            .registered_unregister(id, 7)
            .await
            .unwrap_err(),
        without.engine.registered_groups(id, 7).await.unwrap_err(),
    ] {
        assert_eq!(error.kind, ErrorKind::PermissionDenied);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_end_of_the_connection_ends_the_wait() {
    let c = connect(welcome(), "Me").await;
    let id = c.server_id;
    let engine = c.engine.clone();
    let open = tokio::spawn(async move { engine.registered_open(id).await });
    let _: proto::UserList = c.server.expect(MessageType::UserList);
    c.engine.disconnect(id);
    let error = open.await.unwrap().unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotConnected);
}
