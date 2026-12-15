//! Opening an engine, its event stream and its error mapping.

use mumcord_store::Error as StoreError;

use super::store_error;
use crate::chat::test_support::connect;
use crate::test_server::Welcome;
use crate::{ConnState, Engine, EngineEvent, ErrorKind, SecretStore};

#[tokio::test]
async fn a_data_folder_that_cannot_be_created_is_reported() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("taken");
    std::fs::write(&file, b"x").expect("file");
    let err = Engine::new(
        &file.join("data"),
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .err()
    .expect("not a folder");
    assert_eq!(err.kind, ErrorKind::Io);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn events_carry_their_server() {
    let mut c = connect(Welcome::default().channel(1, 0, "Lobby"), "Me").await;
    c.server.send(
        mumble_client_protocol::framing::MessageType::ChannelRemove,
        &mumble_client_protocol::proto::ChannelRemove { channel_id: 1 },
    );
    let server = loop {
        let (server, event) = c.events.recv_tagged().await.expect("open");
        if matches!(event, EngineEvent::ChannelRemoved(1)) {
            break server;
        }
    };
    assert_eq!(server, Some(c.server_id));

    let weak = c.engine.downgrade();
    assert!(weak.is(&c.engine));
    assert!(weak.upgrade().is_some());
}

#[test]
fn store_errors_map_to_the_ui_codes() {
    for (err, kind) in [
        (
            StoreError::CorruptStoredIdentity,
            ErrorKind::SecureStorageUnavailable,
        ),
        (
            StoreError::SecretUnavailable,
            ErrorKind::SecureStorageUnavailable,
        ),
        (StoreError::Pkcs12WrongPassword, ErrorKind::WrongPassword),
        (StoreError::Pkcs12NoIdentity, ErrorKind::InvalidInput),
        (StoreError::EmptyIdentityName, ErrorKind::InvalidInput),
        (
            StoreError::InvalidIdentityLabel { max: 3 },
            ErrorKind::InvalidInput,
        ),
        (StoreError::LastIdentity, ErrorKind::InvalidInput),
        (StoreError::DuplicateIdentity, ErrorKind::DuplicateIdentity),
        (StoreError::UnknownIdentity(1), ErrorKind::NotFound),
        (StoreError::InvalidVolume(300), ErrorKind::InvalidInput),
        (StoreError::InvalidPort, ErrorKind::InvalidInput),
        (StoreError::InvalidBackgroundImage, ErrorKind::InvalidInput),
        (StoreError::UnknownServer(1), ErrorKind::NotFound),
        (
            StoreError::UnknownBackgroundImage("x".into()),
            ErrorKind::NotFound,
        ),
        (StoreError::RollbackUnavailable, ErrorKind::Internal),
    ] {
        assert_eq!(store_error(err).kind, kind);
    }
}

#[test]
fn errors_read_with_their_kind_and_states_name_their_server() {
    let err = crate::EngineError::new(ErrorKind::NotFound, "unknown channel");
    assert_eq!(err.to_string(), "NotFound: unknown channel");
    assert_eq!(ConnState::Disconnected { error: None }.server_id(), None);
    assert_eq!(ConnState::Connecting { server_id: 4 }.server_id(), Some(4));
    let retrying = ConnState::Reconnecting {
        server_id: 5,
        attempt: 1,
        max_attempts: 3,
        next_retry_secs: 2,
    };
    assert_eq!(retrying.server_id(), Some(5));
}
