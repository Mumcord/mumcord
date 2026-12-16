//! The usage report of a connection against the fake server: previewed while it runs, sent
//! when it ends while "Usage measurements" is on.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

use crate::chat::test_support::connect;
use crate::telemetry::TelemetryPreviewSource;
use crate::test_server::{WAIT, Welcome};
use crate::{ConnState, EngineEvent};

/// A local telemetry endpoint that answers 204 and hands over the request lines it gets.
fn endpoint() -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!(
        "http://{}/api/v1/telemetry",
        listener.local_addr().expect("addr")
    );
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            stream
                .set_read_timeout(Some(Duration::from_millis(500)))
                .expect("timeout");
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).into_owned();
            let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n");
            let line = request.lines().next().unwrap_or_default().to_owned();
            if tx.send(line).is_err() {
                return;
            }
        }
    });
    (url, rx)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connection_is_previewed_while_it_runs_and_reported_when_it_ends() {
    let mut c = connect(Welcome::default(), "Me").await;
    let (url, requests) = endpoint();
    c.engine
        .inner
        .telemetry
        .base_url
        .set(url)
        .expect("base url");
    let mut settings = c.engine.settings().expect("settings");
    settings.telemetry_metrics = true;
    c.engine.update_settings(settings).await.expect("save");
    c.engine.telemetry_start("0.14.0");
    // A second start keeps the first version.
    c.engine.telemetry_start("9.9.9");

    let engine = c.engine.clone();
    let preview = tokio::task::spawn_blocking(move || engine.telemetry_preview())
        .await
        .expect("preview");
    if crate::telemetry::arch_name().is_some() {
        assert_eq!(preview.metrics_source, TelemetryPreviewSource::Current);
        assert_eq!(
            preview.metrics.expect("metrics").system.app_version,
            "0.14.0"
        );
    }

    c.engine.disconnect(c.server_id);
    c.event(|e| {
        matches!(e, EngineEvent::StateChanged(ConnState::Disconnected { .. })).then_some(())
    })
    .await;
    if crate::telemetry::arch_name().is_some() {
        let line = tokio::task::spawn_blocking(move || requests.recv_timeout(WAIT))
            .await
            .expect("task")
            .expect("a report");
        assert!(
            line.starts_with("POST /api/v1/telemetry/metrics "),
            "{line}"
        );
        let engine = c.engine.clone();
        let preview = tokio::task::spawn_blocking(move || engine.telemetry_preview())
            .await
            .expect("preview");
        assert_eq!(preview.metrics_source, TelemetryPreviewSource::Last);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_pending_install_report_the_preview_shows_an_example() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (engine, _events) = crate::Engine::new(
        dir.path(),
        crate::SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    let preview = tokio::task::spawn_blocking(move || engine.telemetry_preview())
        .await
        .expect("preview");
    assert_eq!(preview.install_source, TelemetryPreviewSource::Example);
    assert_eq!(preview.metrics_source, TelemetryPreviewSource::Example);
}
