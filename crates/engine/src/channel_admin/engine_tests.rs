//! Creating, editing and deleting channels through a connected engine and the fake server: one
//! message each, ended by the server's answer or its refusal.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;
use mumble_client_protocol::proto::permission_denied::DenyType;

use super::{ChannelChange, ChannelCreate, ChannelOutcome};
use crate::chat::test_support::connect;
use crate::session::{DenialKind, ErrorKind};
use crate::test_server::Welcome;

fn create(name: &str) -> ChannelCreate {
    ChannelCreate {
        parent: 0,
        name: name.into(),
        description: Some("talk".into()),
        position: 3,
        max_users: 5,
        temporary: false,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_channel_is_created_edited_and_deleted_on_the_servers_answer() {
    let c = connect(Welcome::default(), "Me").await;
    let id = c.server_id;

    let engine = c.engine.clone();
    let created =
        tokio::spawn(async move { engine.channel_create(id, &create(" New room ")).await });
    let sent: proto::ChannelState = c.server.expect(MessageType::ChannelState);
    assert_eq!(sent.channel_id, None);
    assert_eq!(sent.name.as_deref(), Some("New room"));
    assert_eq!((sent.position, sent.max_users), (Some(3), Some(5)));
    c.server.send(
        MessageType::ChannelState,
        &proto::ChannelState {
            channel_id: Some(70),
            parent: Some(0),
            name: Some("New room".into()),
            ..Default::default()
        },
    );
    assert_eq!(
        created.await.unwrap().unwrap(),
        ChannelOutcome::Confirmed { channel_id: 70 }
    );

    let engine = c.engine.clone();
    let edited = tokio::spawn(async move {
        let change = ChannelChange {
            name: Some(" Renamed ".into()),
            links_add: vec![0],
            ..Default::default()
        };
        engine.channel_edit(id, 70, &change).await
    });
    let sent: proto::ChannelState = c.server.expect(MessageType::ChannelState);
    assert_eq!(sent.channel_id, Some(70));
    assert_eq!(sent.name.as_deref(), Some("Renamed"));
    assert_eq!(sent.links_add, vec![0]);
    c.server.send(
        MessageType::ChannelState,
        &proto::ChannelState {
            channel_id: Some(70),
            name: Some("Renamed".into()),
            ..Default::default()
        },
    );
    assert_eq!(
        edited.await.unwrap().unwrap(),
        ChannelOutcome::Confirmed { channel_id: 70 }
    );

    let engine = c.engine.clone();
    let removed = tokio::spawn(async move { engine.channel_remove(id, 70).await });
    let sent: proto::ChannelRemove = c.server.expect(MessageType::ChannelRemove);
    assert_eq!(sent.channel_id, 70);
    c.server.send(
        MessageType::ChannelRemove,
        &proto::ChannelRemove { channel_id: 70 },
    );
    assert_eq!(
        removed.await.unwrap().unwrap(),
        ChannelOutcome::Confirmed { channel_id: 70 }
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refusal_carries_the_servers_reason() {
    let c = connect(Welcome::default(), "Me").await;
    let id = c.server_id;
    let engine = c.engine.clone();
    let created = tokio::spawn(async move { engine.channel_create(id, &create("bad/name")).await });
    let _: proto::ChannelState = c.server.expect(MessageType::ChannelState);
    c.server.send(
        MessageType::PermissionDenied,
        &proto::PermissionDenied {
            r#type: Some(DenyType::ChannelName as i32),
            reason: Some("invalid name".into()),
            ..Default::default()
        },
    );
    let ChannelOutcome::Refused { kind, reason, .. } = created.await.unwrap().unwrap() else {
        panic!("expected a refusal");
    };
    assert_eq!(kind, DenialKind::ChannelName);
    assert_eq!(reason.as_deref(), Some("invalid name"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn requests_that_cannot_work_are_refused_before_sending() {
    let c = connect(Welcome::default().channel(71, 0, "Room"), "Me").await;
    let id = c.server_id;
    let unnamed = c
        .engine
        .channel_create(id, &create("  "))
        .await
        .unwrap_err();
    assert_eq!(unnamed.kind, ErrorKind::InvalidInput);
    let renamed_empty = ChannelChange {
        name: Some(" ".into()),
        ..Default::default()
    };
    let error = c
        .engine
        .channel_edit(id, 71, &renamed_empty)
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidInput);
    let own_parent = ChannelChange {
        parent: Some(71),
        ..Default::default()
    };
    let error = c
        .engine
        .channel_edit(id, 71, &own_parent)
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidInput);
    let root = c.engine.channel_remove(id, 0).await.unwrap_err();
    assert_eq!(root.kind, ErrorKind::InvalidInput);
    // Nothing to change is done at once.
    assert_eq!(
        c.engine
            .channel_edit(id, 71, &ChannelChange::default())
            .await
            .unwrap(),
        ChannelOutcome::Confirmed { channel_id: 71 }
    );
    assert!(c.server.drain().iter().all(|f| {
        f.kind != MessageType::ChannelState as u16 && f.kind != MessageType::ChannelRemove as u16
    }));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_end_of_the_connection_ends_the_wait() {
    let c = connect(Welcome::default(), "Me").await;
    let id = c.server_id;
    let engine = c.engine.clone();
    let created = tokio::spawn(async move { engine.channel_create(id, &create("Later")).await });
    let _: proto::ChannelState = c.server.expect(MessageType::ChannelState);
    c.engine.disconnect(id);
    let error = created.await.unwrap().unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotConnected);
}
