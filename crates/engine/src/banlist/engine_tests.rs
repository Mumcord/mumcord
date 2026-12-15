//! The ban list window through a connected engine and the fake server: reading, the safe save
//! that re-reads the list first, refusals and the end of the connection.

use std::net::{IpAddr, Ipv4Addr};

use mumble_client_protocol::ban::{self, Ban};
use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto::permission_denied::DenyType;
use mumble_client_protocol::{permissions, proto};

use super::{BanChange, BanSaveOutcome};
use crate::chat::test_support::connect;
use crate::session::ErrorKind;
use crate::test_server::{FakeServer, Welcome};

fn entry(last: u8, reason: &str) -> Ban {
    Ban {
        address: IpAddr::V4(Ipv4Addr::new(198, 51, 100, last)),
        mask: 32,
        name: Some("Some\u{7}one".into()),
        hash: None,
        reason: Some(reason.into()),
        start: Some("2026-01-01T00:00:00".into()),
        duration: 60,
    }
}

/// Answers the next ban list query with `list`.
fn answer_query(server: &FakeServer, list: &[Ban]) {
    let query: proto::BanList = server.expect(MessageType::BanList);
    assert_eq!(query.query, Some(true));
    server.send(MessageType::BanList, &ban::to_message(list));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_list_is_read_edited_and_written_back_whole() {
    let c = connect(Welcome::default(), "Me").await;
    let id = c.server_id;
    assert!(c.engine.can_ban(id).unwrap());
    let old = entry(1, "old");
    let gone = entry(2, "gone");

    let engine = c.engine.clone();
    let open = tokio::spawn(async move { engine.ban_list_open(id).await });
    answer_query(&c.server, &[old.clone(), gone.clone()]);
    let views = open.await.unwrap().unwrap();
    assert_eq!(views.len(), 2);
    // Control characters of server text never reach the window; the ban ran out long ago.
    assert_eq!(views[0].name.as_deref(), Some("Someone"));
    assert!(views[0].expired);

    let changes = vec![
        BanChange::Edit {
            key: old.key(),
            reason: Some("new".into()),
            duration_secs: 0,
        },
        BanChange::Remove { key: gone.key() },
        BanChange::Add {
            name: None,
            cert_hash: Some("ban-tests-hash".into()),
            address: IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9)),
            mask: 24,
            reason: None,
            duration_secs: 0,
        },
    ];
    let engine = c.engine.clone();
    let save = tokio::spawn(async move { engine.ban_list_save(id, &changes, false).await });
    answer_query(&c.server, &[old.clone(), gone.clone()]);
    let written = ban::from_message(&c.server.expect::<proto::BanList>(MessageType::BanList));
    assert_eq!(written.len(), 2);
    assert_eq!(written[0].reason.as_deref(), Some("new"));
    assert_eq!(written[0].duration, 0);
    assert_eq!(written[1].hash.as_deref(), Some("ban-tests-hash"));
    answer_query(&c.server, &written);
    let BanSaveOutcome::Saved(saved) = save.await.unwrap().unwrap() else {
        panic!("expected the save to go through");
    };
    assert_eq!(saved.len(), 2);
    assert!(!saved[0].expired);

    // Saving nothing reads the list again.
    let engine = c.engine.clone();
    let nothing = tokio::spawn(async move { engine.ban_list_save(id, &[], false).await });
    answer_query(&c.server, &written);
    assert!(matches!(
        nothing.await.unwrap().unwrap(),
        BanSaveOutcome::Saved(list) if list.len() == 2
    ));
    c.engine.ban_list_close(id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_entry_that_vanished_meanwhile_is_a_conflict_unless_forced() {
    let c = connect(Welcome::default(), "Me").await;
    let id = c.server_id;
    let old = entry(3, "old");
    let engine = c.engine.clone();
    let open = tokio::spawn(async move { engine.ban_list_open(id).await });
    answer_query(&c.server, std::slice::from_ref(&old));
    open.await.unwrap().unwrap();

    let remove = vec![BanChange::Remove { key: old.key() }];
    let engine = c.engine.clone();
    let changes = remove.clone();
    let save = tokio::spawn(async move { engine.ban_list_save(id, &changes, false).await });
    answer_query(&c.server, &[]);
    assert_eq!(
        save.await.unwrap().unwrap(),
        BanSaveOutcome::Conflict {
            key: old.key(),
            fresh: Vec::new(),
        }
    );

    let engine = c.engine.clone();
    let forced = tokio::spawn(async move { engine.ban_list_save(id, &remove, true).await });
    answer_query(&c.server, &[]);
    let written = ban::from_message(&c.server.expect::<proto::BanList>(MessageType::BanList));
    assert!(written.is_empty());
    answer_query(&c.server, &[]);
    assert_eq!(
        forced.await.unwrap().unwrap(),
        BanSaveOutcome::Saved(Vec::new())
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_query_names_the_reason() {
    let c = connect(Welcome::default(), "Me").await;
    let id = c.server_id;
    let engine = c.engine.clone();
    let open = tokio::spawn(async move { engine.ban_list_open(id).await });
    let _: proto::BanList = c.server.expect(MessageType::BanList);
    c.server.send(
        MessageType::PermissionDenied,
        &proto::PermissionDenied {
            r#type: Some(DenyType::Permission as i32),
            permission: Some(permissions::BAN),
            channel_id: Some(0),
            ..Default::default()
        },
    );
    let error = open.await.unwrap().unwrap_err();
    assert_eq!(error.kind, ErrorKind::PermissionDenied);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_the_ban_right_the_list_stays_closed() {
    let welcome = Welcome {
        permissions: Some(u64::from(permissions::KICK)),
        ..Welcome::default()
    };
    let c = connect(welcome, "Me").await;
    assert!(!c.engine.can_ban(c.server_id).unwrap());
    let error = c.engine.ban_list_open(c.server_id).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::PermissionDenied);
    assert!(
        c.server
            .try_expect::<proto::BanList>(MessageType::BanList, std::time::Duration::ZERO)
            .is_none()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_end_of_the_connection_ends_the_wait() {
    let c = connect(Welcome::default(), "Me").await;
    let id = c.server_id;
    let engine = c.engine.clone();
    let open = tokio::spawn(async move { engine.ban_list_open(id).await });
    let _: proto::BanList = c.server.expect(MessageType::BanList);
    c.engine.disconnect(id);
    let error = open.await.unwrap().unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotConnected);
}
