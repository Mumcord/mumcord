//! The link-preview privacy switch in front of every lookup on the web (FR-1.49, #175, #260).

use std::net::TcpListener;

use crate::server_query::QueryOutcome;
use crate::{Engine, SecretStore};

async fn engine(previews: bool) -> (tempfile::TempDir, Engine) {
    let dir = tempfile::tempdir().expect("tempdir");
    let (engine, _events) = Engine::new(
        dir.path(),
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    let mut settings = engine.settings().expect("settings");
    settings.link_previews = previews;
    engine.update_settings(settings).await.expect("save");
    (dir, engine)
}

/// A local web server that must never be asked, and a link to it.
fn listener() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.set_nonblocking(true).expect("nonblocking");
    let url = format!("http://{}/song.mp3", listener.local_addr().expect("addr"));
    (listener, url)
}

fn untouched(listener: &TcpListener) -> bool {
    listener.accept().is_err()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_is_fetched_while_previews_are_off() {
    let (_dir, engine) = engine(false).await;
    let (listener, url) = listener();
    assert!(engine.link_preview(&url).await.is_none());
    assert!(engine.inline_image(&url).await.is_none());
    assert!(engine.audio_info(&url).await.is_none());
    assert!(engine.audio_file(&url).await.is_none());
    assert_eq!(
        engine.server_query("127.0.0.1", 1, false).await,
        QueryOutcome::NotAllowed
    );
    assert!(untouched(&listener));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn links_into_the_own_network_are_not_fetched_with_previews_on() {
    let (_dir, engine) = engine(true).await;
    let (listener, url) = listener();
    assert!(engine.link_preview(&url).await.is_none());
    assert!(engine.inline_image(&url).await.is_none());
    assert!(engine.audio_info(&url).await.is_none());
    assert!(engine.audio_file(&url).await.is_none());
    assert!(untouched(&listener));
    // The server query asks; nothing answers on that port.
    assert_eq!(
        engine.server_query("127.0.0.1", 1, false).await,
        QueryOutcome::Unreachable
    );
    // A listed public server that resolves into the own network is never asked.
    assert!(engine.public_server_ping("127.0.0.1", 1).await.is_none());
}
