//! Own avatar, comment, registration and the default avatar through a connected engine and the
//! fake server: what is sent, and that only the server's echo (or refusal) ends the wait.

use image::{DynamicImage, RgbaImage};
use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;
use mumble_client_protocol::proto::permission_denied::DenyType;

use super::{DEFAULT_AVATAR_FILE, encode_png, restore_avatar};
use crate::SecretStore;
use crate::chat::test_support::{ExpectWhere, connect, connect_with};
use crate::session::{Engine, EngineEvent, EngineResult, ErrorKind};
use crate::test_server::{Connected, FakeServer, OWN_SESSION, Welcome};

fn png(w: u32, h: u32) -> Vec<u8> {
    encode_png(&DynamicImage::ImageRgba8(RgbaImage::new(w, h))).expect("png")
}

/// Echoes the user's own state with `change` applied.
fn echo_own(server: &FakeServer, change: proto::UserState) {
    server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(OWN_SESSION),
            ..change
        },
    );
}

/// Waits for the next own `UserState` the client sends that `wanted` accepts and echoes it back
/// as the server.
fn echo_next(server: &FakeServer, wanted: impl Fn(&proto::UserState) -> bool) -> proto::UserState {
    let sent: proto::UserState = server.expect_where(MessageType::UserState, wanted);
    echo_own(server, sent.clone());
    sent
}

async fn run<F>(c: &Connected, call: impl FnOnce(Engine) -> F) -> tokio::task::JoinHandle<F::Output>
where
    F: Future<Output = EngineResult<()>> + Send + 'static,
{
    tokio::spawn(call(c.engine.clone()))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_avatar_is_set_from_bytes_or_a_file_and_removed() {
    let c = connect(Welcome::default(), "Me").await;
    let id = c.server_id;
    let image = png(300, 150);

    let bytes = image.clone();
    let task = run(&c, move |e| async move {
        e.set_own_avatar_bytes(id, Some(bytes)).await
    })
    .await;
    let sent = echo_next(&c.server, |m| m.texture.is_some());
    let texture = sent.texture.expect("texture");
    let decoded = image::load_from_memory(&texture).expect("decode");
    assert_eq!((decoded.width(), decoded.height()), (128, 64));
    task.await.unwrap().unwrap();
    // The full copy is kept for this server, to send again after a reconnect.
    let kept = c
        .engine
        .store_handle()
        .lock()
        .unwrap()
        .server_avatar(id)
        .unwrap();
    assert!(kept.is_some());

    let file = c.dir.path().join("avatar.png");
    std::fs::write(&file, &image).unwrap();
    let task = run(&c, move |e| async move {
        e.set_own_avatar(id, Some(file)).await
    })
    .await;
    assert!(
        echo_next(&c.server, |m| m.texture.is_some())
            .texture
            .is_some()
    );
    task.await.unwrap().unwrap();

    let task = run(&c, move |e| async move { e.set_own_avatar(id, None).await }).await;
    assert_eq!(
        echo_next(&c.server, |m| m.texture.is_some()).texture,
        Some(Vec::new())
    );
    task.await.unwrap().unwrap();
    let kept = c
        .engine
        .store_handle()
        .lock()
        .unwrap()
        .server_avatar(id)
        .unwrap();
    assert!(kept.is_none());

    let missing = c
        .engine
        .set_own_avatar(id, Some(c.dir.path().join("missing.png")))
        .await
        .unwrap_err();
    assert_eq!(missing.kind, ErrorKind::Io);
    let garbage = c
        .engine
        .set_own_avatar_bytes(id, Some(b"not an image".to_vec()))
        .await
        .unwrap_err();
    assert_eq!(garbage.kind, ErrorKind::InvalidInput);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_comment_is_confirmed_by_its_echo_and_ended_by_a_refusal() {
    let c = connect(Welcome::default(), "Me").await;
    let id = c.server_id;
    let task = run(&c, move |e| async move {
        e.set_own_comment(id, "<b>hi</b>".into()).await
    })
    .await;
    let sent = echo_next(&c.server, |m| m.comment.is_some());
    assert_eq!(sent.comment.as_deref(), Some("<b>hi</b>"));
    task.await.unwrap().unwrap();

    let task = run(&c, move |e| async move {
        e.set_own_comment(id, String::new()).await
    })
    .await;
    assert_eq!(
        echo_next(&c.server, |m| m.comment.is_some())
            .comment
            .as_deref(),
        Some("")
    );
    task.await.unwrap().unwrap();

    let task = run(&c, move |e| async move {
        e.set_own_comment(id, "long".into()).await
    })
    .await;
    let _: proto::UserState = c
        .server
        .expect_where(MessageType::UserState, |m: &proto::UserState| {
            m.comment.is_some()
        });
    c.server.send(
        MessageType::PermissionDenied,
        &proto::PermissionDenied {
            r#type: Some(DenyType::TextTooLong as i32),
            ..Default::default()
        },
    );
    assert_eq!(
        task.await.unwrap().unwrap_err().kind,
        ErrorKind::MessageTooLarge
    );

    // Above the server's limit nothing is sent.
    let error = c
        .engine
        .set_own_comment(id, "x".repeat(5001))
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::MessageTooLarge);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn registering_waits_for_the_account() {
    let c = connect(Welcome::default(), "Me").await;
    let id = c.server_id;
    let task = run(&c, move |e| async move { e.register_self(id).await }).await;
    let sent: proto::UserState = c
        .server
        .expect_where(MessageType::UserState, |m: &proto::UserState| {
            m.user_id.is_some()
        });
    assert_eq!(sent.user_id, Some(0));
    echo_own(
        &c.server,
        proto::UserState {
            user_id: Some(4),
            ..Default::default()
        },
    );
    task.await.unwrap().unwrap();
    // Registered now: nothing more to do.
    c.engine.register_self(id).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn registering_needs_the_right_and_a_certificate() {
    let no_right = connect(
        Welcome {
            permissions: Some(0),
            ..Welcome::default()
        },
        "Me",
    )
    .await;
    let error = no_right
        .engine
        .register_self(no_right.server_id)
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::PermissionDenied);

    let no_cert = connect(
        Welcome {
            own_hash: None,
            ..Welcome::default()
        },
        "Me",
    )
    .await;
    let error = no_cert
        .engine
        .register_self(no_cert.server_id)
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::PermissionDenied);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_default_avatar_is_stored_shown_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = Engine::new(
        dir.path(),
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .unwrap();
    assert_eq!(engine.default_avatar_get().unwrap(), None);
    let source = dir.path().join("source.png");
    std::fs::write(&source, png(200, 200)).unwrap();
    let url = engine
        .default_avatar_set(Some(source))
        .await
        .unwrap()
        .expect("data url");
    assert!(url.starts_with("data:image/png"));
    assert_eq!(engine.default_avatar_get().unwrap(), Some(url));
    assert_eq!(engine.default_avatar_set(None).await.unwrap(), None);
    assert!(!dir.path().join(DEFAULT_AVATAR_FILE).exists());
    assert_eq!(engine.default_avatar_set(None).await.unwrap(), None);
    let missing = engine
        .default_avatar_set(Some(dir.path().join("missing.png")))
        .await
        .unwrap_err();
    assert_eq!(missing.kind, ErrorKind::Io);
}

/// A connection whose engine had `default_avatar` saved as the default avatar before the first
/// connect.
async fn connected_with_default(default_avatar: &[u8]) -> Connected {
    connect_with(Welcome::default(), "Me", |dir| {
        std::fs::write(dir.join(DEFAULT_AVATAR_FILE), default_avatar).unwrap();
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_default_avatar_goes_to_a_new_server_once_and_is_resent_later() {
    let mut c = connected_with_default(&png(64, 64)).await;
    let id = c.server_id;
    let sent = echo_next(&c.server, |m| m.texture.is_some());
    assert!(sent.texture.is_some_and(|t| !t.is_empty()));
    // Remembered once the echo came: a later connect without an avatar sends it again.
    let remembered = loop {
        let kept = c
            .engine
            .store_handle()
            .lock()
            .unwrap()
            .server_avatar(id)
            .unwrap();
        if kept.is_some() {
            break kept;
        }
        tokio::task::yield_now().await;
    };
    assert!(remembered.is_some());
    assert!(
        c.engine
            .store_handle()
            .lock()
            .unwrap()
            .default_avatar_sent(id)
            .unwrap()
    );

    // The server forgets the avatar (as it does for guests on a reconnect). A text message
    // after it marks the moment the engine has seen that.
    echo_own(
        &c.server,
        proto::UserState {
            texture: Some(Vec::new()),
            ..Default::default()
        },
    );
    c.server.send(
        MessageType::TextMessage,
        &proto::TextMessage {
            session: vec![OWN_SESSION],
            message: "avatar gone".into(),
            ..Default::default()
        },
    );
    c.event(|e| match e {
        EngineEvent::MessageReceived(m) if m.body.contains("avatar gone") => Some(()),
        _ => None,
    })
    .await;
    let ctx = c.engine.session_ctx_for(id).unwrap();
    let default_file = c.dir.path().join(DEFAULT_AVATAR_FILE);
    let task = tokio::spawn(restore_avatar(ctx, default_file));
    assert!(
        echo_next(&c.server, |m| m.texture.is_some())
            .texture
            .is_some()
    );
    task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_default_avatar_that_is_not_an_image_is_skipped() {
    let c = connected_with_default(b"not an image").await;
    // An unreadable default is not too large, so it is tried again on the next connect.
    let ctx = c.engine.session_ctx_for(c.server_id).unwrap();
    let default_file = c.dir.path().join(DEFAULT_AVATAR_FILE);
    restore_avatar(ctx, default_file).await;
    assert!(
        !c.engine
            .store_handle()
            .lock()
            .unwrap()
            .default_avatar_sent(c.server_id)
            .unwrap()
    );
    // Removing it by hand counts the server as seen.
    std::fs::remove_file(c.dir.path().join(DEFAULT_AVATAR_FILE)).unwrap();
    let ctx = c.engine.session_ctx_for(c.server_id).unwrap();
    restore_avatar(ctx, c.dir.path().join(DEFAULT_AVATAR_FILE)).await;
    assert!(
        c.engine
            .store_handle()
            .lock()
            .unwrap()
            .default_avatar_sent(c.server_id)
            .unwrap()
    );
}

#[test]
fn only_refusals_about_the_own_profile_end_the_wait() {
    use mumble_client_protocol::{DenyKind, PermissionDenied};
    let denial = |kind, session| PermissionDenied {
        kind,
        permission: None,
        channel_id: None,
        session,
        reason: None,
        name: None,
    };
    let own = Some(OWN_SESSION);
    for kind in [
        DenyKind::TextTooLong,
        DenyKind::Text,
        DenyKind::MissingCertificate,
    ] {
        assert!(super::is_profile_denial(&denial(kind, Some(9)), own));
    }
    for kind in [DenyKind::Permission, DenyKind::UserName] {
        assert!(super::is_profile_denial(&denial(kind, None), own));
        assert!(super::is_profile_denial(&denial(kind, own), own));
        assert!(!super::is_profile_denial(&denial(kind, Some(9)), own));
    }
    assert!(!super::is_profile_denial(
        &denial(DenyKind::ChannelName, None),
        own
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_default_avatar_too_large_for_the_server_is_skipped_once() {
    // A directory where the default avatar belongs cannot be read: the start and the first
    // connect leave the server unmarked instead of failing.
    let mut c = connect_with(Welcome::default(), "Me", |dir| {
        std::fs::create_dir(dir.join(DEFAULT_AVATAR_FILE)).unwrap();
    })
    .await;
    let default_file = c.dir.path().join(DEFAULT_AVATAR_FILE);
    let sent = |c: &Connected| {
        c.engine
            .store_handle()
            .lock()
            .unwrap()
            .default_avatar_sent(c.server_id)
            .unwrap()
    };
    restore_avatar(c.engine.session_ctx_for(c.server_id).unwrap(), default_file).await;
    assert!(!sent(&c));

    // The server allows only tiny images; the text message after it marks the moment the
    // engine has seen the new limit.
    c.server.send(
        MessageType::ServerConfig,
        &proto::ServerConfig {
            image_message_length: Some(10),
            ..Default::default()
        },
    );
    c.server.send(
        MessageType::TextMessage,
        &proto::TextMessage {
            session: vec![OWN_SESSION],
            message: "limit set".into(),
            ..Default::default()
        },
    );
    c.event(|e| match e {
        EngineEvent::MessageReceived(m) if m.body.contains("limit set") => Some(()),
        _ => None,
    })
    .await;
    // A file of its own: the check the engine runs itself after the connect may still be on its
    // way, and a default avatar missing for a moment would mark the server as done.
    let too_large = c.dir.path().join("too-large.png");
    std::fs::write(&too_large, png(64, 64)).unwrap();
    restore_avatar(c.engine.session_ctx_for(c.server_id).unwrap(), too_large).await;
    let skipped = c
        .event(|e| match e {
            EngineEvent::DefaultAvatarSkipped { server_id } => Some(server_id),
            _ => None,
        })
        .await;
    assert_eq!(skipped, c.server_id);
    assert!(sent(&c));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn default_avatar_file_errors_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = Engine::new(
        dir.path(),
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .unwrap();
    let missing = dir.path().join("missing.png");
    let error = engine.default_avatar_set(Some(missing)).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Io);
    assert!(
        error.message.contains("reading the image"),
        "{}",
        error.message
    );

    // Something that is not a file in its place can be neither read nor removed.
    std::fs::create_dir(dir.path().join(DEFAULT_AVATAR_FILE)).unwrap();
    assert_eq!(engine.default_avatar_get().unwrap_err().kind, ErrorKind::Io);
    let error = engine.default_avatar_set(None).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Io);
    assert!(error.message.contains("removing"), "{}", error.message);
}
