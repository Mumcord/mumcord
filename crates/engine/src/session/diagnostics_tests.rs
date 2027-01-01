//! Link figures, latency, diagnostic info and the packet inspector against the fake server.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;

use super::test_support::connected_with_audio;
use crate::EngineEvent;
use crate::chat::test_support::connect;
use crate::test_server::Welcome;

fn welcome() -> Welcome {
    Welcome::default().channel(1, 0, "Lobby")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connection_has_link_figures() {
    let c = connect(welcome(), "Me").await;
    let stats = c.engine.connection_stats(c.server_id).expect("connected");
    assert_eq!(stats.server_max_bandwidth_bps, Some(558_000));
    assert_eq!(stats.packets_received, 0);
    assert!(c.engine.connection_stats(999).is_none());

    let info = c.engine.diagnostic_info("1.2.3");
    assert_eq!(info.app_version, "1.2.3");
    assert!(info.connection.connected);
    assert_eq!(info.connection.reconnect_count, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn voice_adds_counters_latency_and_the_device_list() {
    let (mut c, _devices) = connected_with_audio(welcome(), "Me").await;
    c.engine.join_channel(c.server_id, 1).expect("join");
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(Some(_))).then_some(()))
        .await;
    // Returns once the devices run.
    c.engine.inner.ensure_audio().await.expect("audio");
    let stats = c.engine.connection_stats(c.server_id).expect("connected");
    assert!(stats.transport.is_some());
    assert!(stats.latency.is_some());
    assert!(c.engine.latency_estimate().is_some());

    let info = c.engine.diagnostic_info("1.2.3");
    assert!(info.connection.connected);
    assert!(info.connection.transport.is_some());
    assert_eq!(info.connection.server_max_bandwidth_kbps, Some(558));
    assert!(info.audio_devices.iter().any(|d| d.is_input));
    assert!(info.audio_devices.iter().any(|d| !d.is_input));

    let poll = c.engine.poll_packet_capture(None);
    assert_eq!(poll.voice.len(), 1);
    assert_eq!(poll.voice[0].server_id, c.server_id);
    assert!(poll.voice[0].rating.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_packet_inspector_captures_only_while_on() {
    let mut c = connect(welcome(), "Me").await;
    assert!(!c.engine.poll_packet_capture(None).capturing);
    c.engine.set_packet_capture(true);
    c.server.send(
        MessageType::TextMessage,
        &proto::TextMessage {
            actor: Some(1),
            channel_id: vec![0],
            message: "ping".into(),
            ..Default::default()
        },
    );
    c.event(|e| matches!(e, EngineEvent::MessageReceived(_)).then_some(()))
        .await;
    let poll = c.engine.poll_packet_capture(None);
    assert!(poll.capturing);
    assert!(!poll.packets.is_empty());
    assert!(c.engine.inspector().poll(None, Vec::new()).capturing);
    let last = poll.packets.iter().map(|p| p.id).max().expect("a packet");
    c.engine.clear_packet_capture();
    // Only what was captured before is gone: a ping may arrive right after clearing.
    let cleared = c.engine.poll_packet_capture(None);
    assert!(cleared.packets.iter().all(|p| p.id > last));
    c.engine.set_packet_capture(false);
    assert!(!c.engine.poll_packet_capture(None).capturing);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn diagnostic_info_lists_devices_without_a_connection() {
    let format = mumcord_audio::io::ExternalFormat {
        sample_rate: 48_000,
        channels: 1,
    };
    let (audio, _capture, _playback) =
        mumcord_audio::io::external(format, format).expect("external");
    let dir = tempfile::tempdir().expect("dir");
    let (engine, _events) = crate::Engine::with_external_audio(
        dir.path(),
        crate::SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
        audio,
    )
    .expect("engine");
    // No device runs yet, so nothing is measured.
    assert!(engine.latency_estimate().is_none());
    let info = engine.diagnostic_info("1.0.0");
    assert!(!info.audio_devices.is_empty());
    assert!(!info.connection.connected);
}
