//! Access tokens added in the server settings (issue #870), without a server: they join the
//! same token list as channel passwords, keep an optional local label, and are never stored
//! twice.

use mumcord_engine::{Engine, ErrorKind, PasswordChange, SecretStore, ServerFields, ServerId};

async fn engine_with_server(name: &str) -> (Engine, ServerId) {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let (engine, _rx) = Engine::new(
        &dir,
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    let server = engine
        .server_add(ServerFields {
            label: "tokens".into(),
            address: "127.0.0.1".into(),
            port: 64738,
            username: "tester".into(),
            password: PasswordChange::Keep,
        })
        .await
        .expect("server")
        .id;
    (engine, server)
}

#[tokio::test(flavor = "multi_thread")]
async fn added_tokens_are_listed_with_their_label() {
    let (engine, server) = engine_with_server("access_tokens_added").await;

    engine
        .access_token_add(server, " mod-9f3k \n".into(), Some(" Moderator ".into()))
        .await
        .expect("add labelled");
    engine
        .access_token_add(server, "raid".into(), Some("  ".into()))
        .await
        .expect("add unlabelled");

    let saved = engine.channel_passwords(server).await.expect("list");
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[0].label.as_deref(), Some("Moderator"));
    assert!(saved[0].channels.is_empty());
    assert_eq!(saved[1].label, None);
    assert!(
        engine
            .access_token_known(server, "mod-9f3k".into())
            .await
            .expect("known"),
        "the token is stored trimmed"
    );
    assert!(
        !engine
            .access_token_known(server, "other".into())
            .await
            .expect("unknown")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_duplicate_is_stored_once_and_keeps_its_label() {
    let (engine, server) = engine_with_server("access_tokens_duplicate").await;

    engine
        .access_token_add(server, "mod".into(), Some("Moderator".into()))
        .await
        .expect("add");
    engine
        .access_token_add(server, "mod".into(), Some("Other".into()))
        .await
        .expect("add again");

    let saved = engine.channel_passwords(server).await.expect("list");
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].label.as_deref(), Some("Moderator"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_token_is_refused() {
    let (engine, server) = engine_with_server("access_tokens_empty").await;

    let err = engine
        .access_token_add(server, " \t".into(), None)
        .await
        .expect_err("empty");
    assert_eq!(err.kind, ErrorKind::InvalidInput);
    assert!(
        engine
            .channel_passwords(server)
            .await
            .expect("list")
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_one_keeps_the_others_label() {
    let (engine, server) = engine_with_server("access_tokens_remove").await;

    for (token, label) in [("a", "First"), ("b", "Second")] {
        engine
            .access_token_add(server, token.into(), Some(label.into()))
            .await
            .expect("add");
    }
    engine
        .channel_passwords_remove(server, vec![0])
        .await
        .expect("remove");

    let saved = engine.channel_passwords(server).await.expect("list");
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].label.as_deref(), Some("Second"));
    assert!(
        !engine
            .access_token_known(server, "a".into())
            .await
            .expect("known")
    );
}
