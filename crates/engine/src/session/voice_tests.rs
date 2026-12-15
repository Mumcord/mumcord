//! Voice-side features with test-fed audio: the mic test, the device list and channel audio
//! profiles.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;

use super::test_support::{Devices, connected_with_audio};
use super::{MicTestDevices, MicTestPhase};
use crate::store::ChannelAudioProfile;
use crate::test_server::{Connected, OWN_SESSION, Welcome};
use crate::{EngineEvent, ErrorKind};

fn welcome() -> Welcome {
    Welcome::default()
        .channel(1, 0, "Lobby")
        .channel(2, 0, "Studio")
}

async fn phase(c: &mut Connected) -> MicTestPhase {
    c.event(|e| match e {
        EngineEvent::MicTestPhaseChanged(p) => Some(p),
        _ => None,
    })
    .await
}

/// In voice in `channel`, as the server confirmed.
async fn in_channel(channel: u32) -> (Connected, Devices) {
    let (mut c, devices) = connected_with_audio(welcome(), "Me").await;
    c.engine.join_channel(c.server_id, channel).expect("join");
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(Some(_))).then_some(()))
        .await;
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(OWN_SESSION),
            channel_id: Some(channel),
            ..Default::default()
        },
    );
    c.event(|e| match e {
        EngineEvent::UserUpserted(u) if u.session == OWN_SESSION && u.channel_id == channel => {
            Some(())
        }
        _ => None,
    })
    .await;
    (c, devices)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_mic_test_pauses_voice_and_gives_it_back() {
    let (mut c, _devices) = in_channel(1).await;
    c.engine.mic_test_start(None).await.expect("start");
    assert_eq!(phase(&mut c).await, MicTestPhase::Recording);
    assert!(c.engine.inner.core.lock().expect("core").pipeline.is_none());
    // A second start while one runs changes nothing.
    c.engine.mic_test_start(None).await.expect("again");
    c.engine.mic_test_stop_recording();
    c.engine.mic_test_stop();
    assert_eq!(phase(&mut c).await, MicTestPhase::Done);
    assert!(c.engine.inner.core.lock().expect("core").pipeline.is_some());
    // Stopping again is a no-op.
    c.engine.mic_test_stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mic_test_records_plays_back_and_ends_by_itself() {
    let (mut c, devices) = in_channel(1).await;
    let _running = devices.run();
    c.engine.mic_test_start(None).await.expect("start");
    assert_eq!(phase(&mut c).await, MicTestPhase::Recording);
    // The whole 5 s are recorded and played back, long enough for the phase checks to see
    // the playback.
    assert_eq!(phase(&mut c).await, MicTestPhase::Playing);
    assert_eq!(phase(&mut c).await, MicTestPhase::Done);
    assert!(c.engine.inner.core.lock().expect("core").pipeline.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mic_test_on_unsaved_devices_ends_on_the_saved_ones() {
    let (mut c, _devices) = in_channel(1).await;
    c.engine
        .mic_test_start(Some(MicTestDevices {
            input: None,
            output: None,
        }))
        .await
        .expect("start");
    assert_eq!(phase(&mut c).await, MicTestPhase::Recording);
    c.engine.mic_test_stop();
    assert_eq!(phase(&mut c).await, MicTestPhase::Done);
    let list = c.engine.audio_devices().await.expect("devices");
    assert!(!list.inputs.is_empty() && !list.outputs.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_device_list_needs_no_open_stream() {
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
    let list = engine.audio_devices().await.expect("devices");
    assert!(!list.inputs.is_empty() && !list.outputs.is_empty());
    assert!(engine.inner.core.lock().expect("core").audio.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_channel_profile_applies_while_the_user_is_in_the_channel() {
    let (mut c, _devices) = in_channel(1).await;
    assert!(
        c.engine
            .channel_audio_profiles(c.server_id)
            .expect("none")
            .is_empty()
    );
    let live = ChannelAudioProfile {
        music_quality: Some(true),
        low_latency: Some(true),
        bitrate_kbps: Some(96),
    };
    let too_fast = ChannelAudioProfile {
        bitrate_kbps: Some(9999),
        ..live
    };
    let err = c
        .engine
        .channel_audio_profile_set(c.server_id, 1, Some(too_fast))
        .expect_err("bitrate");
    assert_eq!(err.kind, ErrorKind::InvalidInput);
    assert!(
        c.engine
            .channel_audio_profile_set(c.server_id, 42, Some(live))
            .is_err()
    );

    c.engine
        .channel_audio_profile_set(c.server_id, 1, Some(live))
        .expect("set");
    let views = c
        .event(|e| match e {
            EngineEvent::ChannelAudioProfilesChanged(v) => Some(v),
            _ => None,
        })
        .await;
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].channel_id, 1);
    let active = c
        .event(|e| match e {
            EngineEvent::ActiveAudioProfileChanged(a) => Some(a),
            _ => None,
        })
        .await
        .expect("active");
    assert_eq!((active.channel_id, active.profile), (1, live));
    assert_eq!(c.engine.active_audio_profile(), Some(active));
    assert!(c.engine.inner.controls.low_latency());

    // A profile of another channel does not apply here.
    c.engine
        .channel_audio_profile_set(c.server_id, 2, Some(ChannelAudioProfile::default()))
        .expect("other");
    assert_eq!(
        c.engine
            .channel_audio_profiles(c.server_id)
            .expect("list")
            .len(),
        2
    );
    assert_eq!(c.engine.active_audio_profile(), Some(active));

    c.engine
        .channel_audio_profile_set(c.server_id, 1, None)
        .expect("remove");
    c.event(|e| matches!(e, EngineEvent::ActiveAudioProfileChanged(None)).then_some(()))
        .await;
    assert!(!c.engine.inner.controls.low_latency());
}

/// Waits until the client sends a user state that `sent` accepts.
fn sent(c: &Connected, sent: impl Fn(&proto::UserState) -> bool) {
    while !sent(&c.server.expect(MessageType::UserState)) {}
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mute_and_deafen_act_on_the_voice_server() {
    let (c, _devices) = in_channel(1).await;
    c.engine.set_self_deaf(true).expect("deaf");
    sent(&c, |s| s.self_deaf == Some(true));
    assert_eq!(
        c.engine.own_mute_state(),
        crate::OwnMuteState {
            muted: true,
            deafened: true
        }
    );
    // Undeafening unmutes too unless the user muted.
    c.engine.set_self_deaf_in_voice(false).expect("undeaf");
    sent(&c, |s| s.self_deaf == Some(false));
    sent(&c, |s| s.self_mute == Some(false));
    c.engine.set_self_mute_in_voice(true).expect("mute");
    sent(&c, |s| s.self_mute == Some(true));
    c.engine.set_self_mute(false).expect("unmute");
    sent(&c, |s| s.self_mute == Some(false));
    assert_eq!(c.engine.own_mute_state(), crate::OwnMuteState::default());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_voice_only_the_choice_for_the_next_join_changes() {
    let (c, _devices) = connected_with_audio(welcome(), "Me").await;
    // A read-only server stays read-only for the "in voice" variants.
    c.engine.set_self_deaf_in_voice(true).expect("remember");
    assert!(c.engine.voice_server().is_none());
    assert_eq!(
        c.engine.own_mute_state(),
        crate::OwnMuteState {
            muted: true,
            deafened: true
        }
    );
    c.engine.set_self_mute_in_voice(false).expect("remember");
    c.engine.set_self_deaf_in_voice(false).expect("remember");
    assert_eq!(c.engine.own_mute_state(), crate::OwnMuteState::default());
    // The plain variant turns voice on on the only connected server.
    c.engine.set_self_deaf(false).expect("undeafen");
    assert_eq!(c.engine.voice_server(), Some(c.server_id));
    sent(&c, |s| s.self_deaf == Some(false));
    c.engine.leave_voice();
    assert!(c.engine.voice_server().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_app_supplied_audio_cancels_its_own_echo() {
    let (c, _devices) = connected_with_audio(welcome(), "Me").await;
    assert_eq!(
        c.engine.echo_cancellation_mode(),
        crate::EchoCancellationMode::System
    );
    // The system's own echo cancellation needs no echo reference.
    assert!(matches!(
        c.engine.system_echo_reference_status(),
        crate::echo_reference::SystemEchoReferenceStatus::Off
            | crate::echo_reference::SystemEchoReferenceStatus::Unavailable(_)
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_bitrate_limit_lowers_the_cap_and_voice_publishes_its_maximum() {
    let (mut c, _devices) = in_channel(1).await;
    c.engine.dsp_controls().set_bitrate_cap_kbps(None);
    assert_eq!(c.engine.inner.user_cap_bps(), None, "Max");
    c.engine.set_bitrate_limit_kbps(Some(24));
    assert_eq!(c.engine.inner.user_cap_bps(), Some(24_000));
    c.engine.dsp_controls().set_bitrate_cap_kbps(Some(16));
    assert_eq!(
        c.engine.inner.user_cap_bps(),
        Some(16_000),
        "the lower one wins"
    );
    c.engine.set_bitrate_limit_kbps(None);
    assert_eq!(c.engine.inner.user_cap_bps(), Some(16_000));
    // The connection's tick publishes what the slider can reach on this server; 10 ms
    // packets carry more header overhead, so switching them changes it.
    let low_latency = c.engine.dsp_controls().low_latency();
    c.engine.dsp_controls().set_low_latency(!low_latency);
    let max = c
        .event(|e| match e {
            EngineEvent::BitrateMaxChanged(Some(max)) => Some(max),
            _ => None,
        })
        .await;
    assert!(max > 0);
    assert!(c.engine.bitrate_max().is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_test_sound_and_the_theme_preview_are_played() {
    let (c, devices) = in_channel(1).await;
    let running = devices.run();
    c.engine.inner.ensure_audio().await.expect("audio");
    running.reset();
    c.engine.audio_test_sound();
    running.sound_played().await;
    running.reset();
    c.engine
        .preview_sound_theme(crate::store::SoundTheme::default());
    running.sound_played().await;
    assert!(std::sync::Arc::ptr_eq(
        &c.engine.sound_hub(),
        c.engine.inner.events.sounds()
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn switching_channels_in_voice_moves_the_remembered_voice_channel() {
    let (c, _devices) = in_channel(1).await;
    let err = c.engine.join_channel(c.server_id, 42).expect_err("unknown");
    assert_eq!(err.kind, ErrorKind::NotFound);
    // Joining where the user already is sends no move.
    c.engine.join_channel(c.server_id, 1).expect("here");
    c.engine.join_channel(c.server_id, 2).expect("switch");
    loop {
        let s: proto::UserState = c.server.expect(MessageType::UserState);
        if s.channel_id == Some(2) {
            break;
        }
    }
    assert_eq!(c.engine.voice_server(), Some(c.server_id));
    let stored = super::lock(&c.engine.inner.store)
        .voice_channels()
        .expect("voice channels");
    assert_eq!(stored, vec![(c.server_id, "Studio".to_owned())]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_mic_test_starts_at_once_run_one_test() {
    let (mut c, _devices) = in_channel(1).await;
    let unsaved = || {
        Some(MicTestDevices {
            input: None,
            output: None,
        })
    };
    let (a, b) = tokio::join!(
        c.engine.mic_test_start(unsaved()),
        c.engine.mic_test_start(unsaved())
    );
    a.expect("first");
    b.expect("second");
    assert_eq!(phase(&mut c).await, MicTestPhase::Recording);
    c.engine.mic_test_stop();
    assert_eq!(phase(&mut c).await, MicTestPhase::Done);
    // Only one test ran: no second recording phase follows.
    c.engine.mic_test_stop();
    assert!(c.engine.inner.core.lock().expect("core").mic_test.is_none());
}
