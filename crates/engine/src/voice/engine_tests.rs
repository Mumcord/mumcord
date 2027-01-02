//! The send path of a live voice pipeline: test-fed devices, the fake server, push-to-talk.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;

use crate::EngineEvent;
use crate::session::test_support::{Raw, connected_with_audio};
use crate::test_server::{Connected, OWN_SESSION, WAIT, Welcome, frame};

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

const ALEX: u32 = 7;

/// Another person talking: a legacy (Mumble 1.4) packet with 20 ms of silent Opus every 20 ms,
/// until dropped.
struct Talking {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Talking {
    fn start(c: &Connected, session: u32) -> Self {
        let outgoing = c.server.outgoing();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || {
            let opus = [0xF8, 0xFF, 0xFE];
            let started = Instant::now();
            for packet in 0u16.. {
                if stopped.load(Ordering::Relaxed) {
                    return;
                }
                // Two 10 ms frames per packet, as a two-byte Mumble varint.
                let [high, low] = (packet * 2).to_be_bytes();
                let mut body = vec![4 << 5, session as u8, 0x80 | high, low, opus.len() as u8];
                body.extend(opus);
                let _ = outgoing.send(frame(MessageType::UdpTunnel, &Raw(body)));
                let next = started + Duration::from_millis(20) * (u32::from(packet) + 1);
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for Talking {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

async fn paused(c: &mut Connected) -> bool {
    c.event(|e| match e {
        EngineEvent::HalfDuplexPaused(paused) => Some(paused),
        _ => None,
    })
    .await
}

/// In voice in the "Lobby" together with Alex, sending all the time, with half duplex on or off.
async fn always_on(half_duplex: bool) -> (Connected, crate::session::test_support::Running) {
    let old_server = Welcome {
        version_v2: (1u64 << 48) | (4u64 << 32),
        ..welcome().user(ALEX, "Alex", 1, None)
    };
    let (mut c, devices) = connected_with_audio(old_server, "Me").await;
    let running = devices.run();
    let mut settings = c.engine.settings().expect("settings");
    settings.talk_mode = crate::store::TalkMode::Continuous;
    settings.half_duplex = half_duplex;
    c.engine.update_settings(settings).await.expect("save");
    c.engine.join_channel(c.server_id, 1).expect("join");
    assert!(talking(&mut c).await);
    (c, running)
}

/// AC-5.74: nothing is sent while the other one talks, nobody sees a mute, and the user is heard
/// again within a second.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn half_duplex_pauses_the_microphone_while_someone_talks() {
    let (mut c, _running) = always_on(true).await;
    sent_more_than(&c, 0).await;
    c.server.drain();

    let alex = Talking::start(&c, ALEX);
    assert!(paused(&mut c).await);
    assert!(!talking(&mut c).await);
    let before = packets_sent(&c);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(packets_sent(&c), before, "sent while Alex talks");
    assert!(!c.engine.voice_shared().muted.load(Ordering::Relaxed));
    // Joining voice sends its own state (not muted), which a slow machine may deliver only now.
    for f in c.server.drain() {
        if f.kind == MessageType::UserState as u16 {
            let state = <proto::UserState as prost::Message>::decode(f.payload).expect("state");
            assert_ne!(state.self_mute, Some(true), "others must not see a mute");
            assert_ne!(state.self_deaf, Some(true), "others must not see a deafen");
        }
    }

    drop(alex);
    let stopped = Instant::now();
    assert!(!paused(&mut c).await);
    sent_more_than(&c, before).await;
    assert!(stopped.elapsed() < Duration::from_secs(1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_half_duplex_both_are_heard_at_once() {
    let (mut c, _running) = always_on(false).await;
    let _alex = Talking::start(&c, ALEX);
    c.event(|e| {
        matches!(
            e,
            EngineEvent::TalkStateChanged {
                session: ALEX,
                talking: true
            }
        )
        .then_some(())
    })
    .await;
    let before = packets_sent(&c);
    sent_more_than(&c, before + 10).await;
    assert!(!c.engine.dsp_controls().half_duplex_paused());
}

/// A music bot would keep the microphone closed all the time (specs/05, section 13).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bot_does_not_pause_the_microphone() {
    let (mut c, _running) = always_on(true).await;
    c.server.send(
        MessageType::PluginDataTransmission,
        &proto::PluginDataTransmission {
            sender_session: Some(ALEX),
            data: Some(br#"{"app":"mumcord","v":1,"bot":{"name":"mumbot"}}"#.to_vec()),
            data_id: Some("mumcord.hello".into()),
            ..Default::default()
        },
    );
    c.event(|e| match e {
        EngineEvent::UserUpserted(user) if user.session == ALEX => user.mumcord_bot.map(|_| ()),
        _ => None,
    })
    .await;
    let _bot = Talking::start(&c, ALEX);
    c.event(|e| {
        matches!(
            e,
            EngineEvent::TalkStateChanged {
                session: ALEX,
                talking: true
            }
        )
        .then_some(())
    })
    .await;
    let before = packets_sent(&c);
    sent_more_than(&c, before + 10).await;
    assert!(!c.engine.dsp_controls().half_duplex_paused());
}
