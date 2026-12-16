//! Saved servers and the test connection (FR-1.7, FR-2.7, FR-3.43).

use super::tests::fields;
use crate::session::lock;
use crate::test_server::{FakeServer, Welcome};
use crate::{
    CertificateState, Engine, ErrorKind, PasswordChange, SecretStore, ServerFields, ServerTestInput,
};

fn engine() -> (tempfile::TempDir, Engine) {
    let dir = tempfile::tempdir().expect("tempdir");
    let (engine, _events) = Engine::new(
        dir.path(),
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    (dir, engine)
}

fn input(port: u16, server_id: Option<i64>, password: PasswordChange) -> ServerTestInput {
    ServerTestInput {
        address: "127.0.0.1".into(),
        port,
        username: "Me".into(),
        password,
        server_id,
        identity_id: None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_test_connection_reports_version_and_certificate_without_trusting_it() {
    // One connection at a time: a server serves a probe once the previous one ended.
    let server = FakeServer::start(Welcome::default());
    let (_dir, engine) = engine();
    engine
        .identity_create("Tester".into(), None)
        .await
        .expect("identity");
    let fresh = engine
        .server_test_connection(input(server.port, None, PasswordChange::Set("pw".into())))
        .await
        .expect("test");
    assert_eq!(fresh.certificate, CertificateState::Unknown);
    assert!(fresh.version.starts_with("1.5"));
    assert!(!fresh.fingerprint.is_empty());

    // A changed certificate gets no password; the probe still reads the server. Another
    // server, so this probe need not wait for the previous one to be closed.
    let other = FakeServer::start(Welcome::default());
    let moved = engine
        .server_add(ServerFields {
            port: other.port,
            password: PasswordChange::Set("pw".into()),
            ..fields("Moved", "127.0.0.1", "Me")
        })
        .await
        .expect("server")
        .id;
    lock(&engine.inner.store)
        .set_trusted_cert(moved, "AA:BB")
        .expect("trust");
    let changed = engine
        .server_test_connection(input(other.port, Some(moved), PasswordChange::Keep))
        .await
        .expect("test");
    assert_eq!(changed.certificate, CertificateState::Changed);

    let saved = engine
        .server_add(ServerFields {
            port: server.port,
            password: PasswordChange::Set("pw".into()),
            ..fields("Fake", "127.0.0.1", "Me")
        })
        .await
        .expect("server")
        .id;
    lock(&engine.inner.store)
        .set_trusted_cert(saved, &fresh.fingerprint)
        .expect("trust");
    let trusted = engine
        .server_test_connection(input(server.port, Some(saved), PasswordChange::Keep))
        .await
        .expect("test");
    assert_eq!(trusted.certificate, CertificateState::Trusted);
    assert_eq!(trusted.fingerprint, fresh.fingerprint);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_test_connection_checks_its_input_and_reports_an_unreachable_server() {
    let (_dir, engine) = engine();
    for (address, port, username) in [
        ("", 1, "me"),
        ("a b", 1, "me"),
        ("host", 0, "me"),
        ("host", 1, " "),
    ] {
        let bad = ServerTestInput {
            address: address.into(),
            port,
            username: username.into(),
            ..input(1, None, PasswordChange::Keep)
        };
        let err = engine
            .server_test_connection(bad)
            .await
            .expect_err("invalid");
        assert_eq!(err.kind, ErrorKind::InvalidInput);
    }
    let no_identity = engine
        .server_test_connection(input(1, None, PasswordChange::Clear))
        .await
        .expect_err("no identity");
    assert_eq!(no_identity.kind, ErrorKind::NotFound);

    engine
        .identity_create("Tester".into(), None)
        .await
        .expect("identity");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("bind")
        .local_addr()
        .expect("addr")
        .port();
    let err = engine
        .server_test_connection(input(port, None, PasswordChange::Set(String::new())))
        .await
        .expect_err("nobody listens");
    assert_eq!(err.kind, ErrorKind::ServerUnreachable);
}

#[tokio::test]
async fn servers_are_added_changed_ordered_and_removed() {
    let (_dir, engine) = engine();
    let with_password = ServerFields {
        password: PasswordChange::Set("pw".into()),
        ..fields("A", "a.example", "me")
    };
    let a = engine.server_add(with_password).await.expect("a");
    assert!(a.has_password);
    let b = engine
        .server_add(fields("B", "b.example", "me"))
        .await
        .expect("b");
    assert!(!b.has_password);

    let cleared = ServerFields {
        password: PasswordChange::Set(String::new()),
        ..fields("A2", "a2.example", "you")
    };
    let a = engine.server_update(a.id, cleared).await.expect("update");
    assert_eq!((a.label.as_str(), a.username.as_str()), ("A2", "you"));
    assert!(!a.has_password);
    let set = ServerFields {
        password: PasswordChange::Set("again".into()),
        ..fields("A2", "a2.example", "you")
    };
    assert!(
        engine
            .server_update(a.id, set)
            .await
            .expect("set")
            .has_password
    );
    let clear = ServerFields {
        password: PasswordChange::Clear,
        ..fields("A2", "a2.example", "you")
    };
    assert!(
        !engine
            .server_update(a.id, clear)
            .await
            .expect("clear")
            .has_password
    );
    let unknown = engine
        .server_update(999, fields("x", "x.example", "me"))
        .await
        .expect_err("unknown");
    assert_eq!(unknown.kind, ErrorKind::NotFound);

    let themed = engine
        .server_set_theme(b.id, Some(" preset:ocean ".into()))
        .await
        .expect("theme");
    assert_eq!(themed.theme_id.as_deref(), Some("preset:ocean"));
    assert!(engine.server_set_theme(999, None).await.is_err());

    engine.set_save_history(b.id, false).expect("history");
    assert!(
        engine.servers_reorder(&[b.id]).is_err(),
        "every server once"
    );
    engine.servers_reorder(&[b.id, a.id]).expect("reorder");
    let listed = engine.servers().await.expect("servers");
    assert_eq!(
        listed.iter().map(|s| s.id).collect::<Vec<_>>(),
        vec![b.id, a.id]
    );
    assert!(!listed[0].save_history);

    engine.server_remove(a.id).await.expect("remove");
    assert_eq!(engine.servers().await.expect("servers").len(), 1);
}

#[tokio::test]
async fn always_connect_is_limited_to_the_connected_servers_limit() {
    let (_dir, engine) = engine();
    let max = engine.settings().expect("settings").max_connected_servers;
    let mut ids = Vec::new();
    for i in 0..=max {
        let s = engine
            .server_add(fields(&format!("S{i}"), "s.example", "me"))
            .await
            .expect("add");
        ids.push(s.id);
    }
    for id in &ids[..usize::from(max)] {
        assert!(
            engine
                .server_set_always_connect(*id, true)
                .await
                .expect("mark")
                .always_connect_at_start
        );
    }
    let last = *ids.last().expect("last");
    assert!(engine.server_set_always_connect(last, true).await.is_err());
    // Unmarking is always allowed.
    assert!(
        !engine
            .server_set_always_connect(ids[0], false)
            .await
            .expect("unmark")
            .always_connect_at_start
    );
    assert!(engine.server_set_always_connect(999, false).await.is_err());
}
