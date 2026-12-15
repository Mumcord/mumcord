//! The send path of a live voice pipeline: test-fed devices, the fake server, push-to-talk.

use std::sync::atomic::Ordering;
use std::time::Duration;

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;

use crate::EngineEvent;
use crate::session::test_support::connected_with_audio;
use crate::test_server::{Connected, OWN_SESSION, WAIT, Welcome};

fn welcome() -> Welcome {
    Welcome::default().channel(1, 0, "Lobby")
}

async fn talking(c: &mut Connected) -> bool {
    c.event(|e| match e {
        EngineEvent::TalkStateChanged {
            session: OWN_SESSION,
            talking,
        } => Some(talking),
        _ => None,
    })
    .await
}

fn packets_sent(c: &Connected) -> u64 {
    c.engine.voice_shared().packets_sent.load(Ordering::Relaxed)
}

/// Waits until the capture thread sent more than `than` voice packets.
async fn sent_more_than(c: &Connected, than: u64) {
    let deadline = tokio::time::Instant::now() + WAIT;
    while packets_sent(c) <= than {
        assert!(tokio::time::Instant::now() < deadline, "no voice was sent");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn push_to_talk_sends_voice_and_ends_it_with_a_terminator() {
    let (mut c, devices) = connected_with_audio(welcome(), "Me").await;
    let _running = devices.run();
    let mut settings = c.engine.settings().expect("settings");
    settings.talk_mode = crate::store::TalkMode::PushToTalk;
    c.engine
        .update_settings(settings.clone())
        .await
        .expect("save");
    c.engine.join_channel(c.server_id, 1).expect("join");
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(Some(_))).then_some(()))
        .await;
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(OWN_SESSION),
            channel_id: Some(1),
            ..Default::default()
        },
    );

    let controls = c.engine.dsp_controls();
    controls.set_ptt_pressed(true);
    assert!(talking(&mut c).await);
    sent_more_than(&c, 0).await;
    controls.set_ptt_pressed(false);
    assert!(!talking(&mut c).await);

    // Low-latency mode switches the encoder live; voice keeps going.
    settings.low_latency = true;
    c.engine.update_settings(settings).await.expect("save");
    let before = packets_sent(&c);
    controls.set_ptt_pressed(true);
    assert!(talking(&mut c).await);
    sent_more_than(&c, before + 5).await;
    controls.set_ptt_pressed(false);
    assert!(!talking(&mut c).await);
}
