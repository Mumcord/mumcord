//! Saving the settings and applying them at once (DSP, talk mode, audio devices, features).

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;

use crate::read_aloud::{
    Availability, HostFuture, HostSpeech, NotRead, ReadAloudAvailability, ReadAloudItem,
    Unavailable, Utterance, Voice, clear_host_speech, set_host_speech,
};
use crate::session::test_support::connected_with_audio;
use crate::store::{CameraShow, Consent, FilesMaxSize, P2pMode, TalkMode};
use crate::test_server::Welcome;
use crate::{Engine, EngineEvent, SecretStore};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_feature_switch_is_saved_and_returned() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (engine, _events) = Engine::new(
        dir.path(),
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    let mut wanted = engine.settings().expect("settings");
    wanted.preview_cache_days = Some(3);
    wanted.history_max_age_days = Some(30);
    wanted.camera_show = CameraShow::Never;
    wanted.camera_data_saver = !wanted.camera_data_saver;
    wanted.now_playing = !wanted.now_playing;
    wanted.now_gaming = !wanted.now_gaming;
    wanted.allow_direct_connections = Consent::Yes;
    wanted.files_receive = !wanted.files_receive;
    wanted.files_max_size = FilesMaxSize::M100;
    wanted.p2p_mode = P2pMode::DirectRelay;
    wanted.positional.enabled = !wanted.positional.enabled;
    wanted.mumble_plugins_allowed = !wanted.mumble_plugins_allowed;
    wanted.talk_mode = TalkMode::PushToTalk;
    wanted.telemetry_install = true;
    // The engine keeps its own install report state; an older copy cannot overwrite it.
    wanted.last_run_version = Some("0.0.1".into());
    let saved = engine.update_settings(wanted.clone()).await.expect("save");
    assert_eq!(saved.last_run_version, None);
    let read = engine.settings().expect("settings");
    assert_eq!(read, saved);
    assert_eq!(read.camera_show, CameraShow::Never);
    assert_eq!(read.p2p_mode, P2pMode::DirectRelay);

    // Leaving push-to-talk releases a held key.
    engine.dsp_controls().set_ptt_pressed(true);
    let voice = crate::Settings {
        talk_mode: TalkMode::VoiceActivation,
        ..read
    };
    engine.update_settings(voice).await.expect("save");
    assert!(!engine.dsp_controls().ptt_pressed());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn running_audio_follows_latency_volume_and_device_changes() {
    let (mut c, _devices) =
        connected_with_audio(Welcome::default().channel(1, 0, "Lobby"), "Me").await;
    c.engine.join_channel(c.server_id, 1).expect("join");
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(Some(_))).then_some(()))
        .await;
    let _: proto::UserState = c.server.expect(MessageType::UserState);
    let mut settings = c.engine.settings().expect("settings");
    settings.low_latency = !settings.low_latency;
    settings.output_volume_percent = 50;
    settings.input_device = Some("app".into());
    let saved = c.engine.update_settings(settings).await.expect("save");
    assert_eq!(c.engine.dsp_controls().low_latency(), saved.low_latency);
    assert_eq!(saved.output_volume_percent, 50);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_aloud_says_nothing_while_it_is_off() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (engine, _events) = Engine::new(
        dir.path(),
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    let item = ReadAloudItem {
        server: None,
        sender: None,
        names: Vec::new(),
        line: "hello".into(),
        id: None,
        burst: None,
    };
    assert!(matches!(
        engine.read_aloud_say(item.clone()),
        Err(NotRead::Off)
    ));
    engine.set_do_not_disturb(true);
    assert!(engine.read_aloud_say(item).is_err());
    // Stopping with nothing queued leaves nothing queued; a blank test line says nothing.
    engine.read_aloud_skip();
    engine.read_aloud_stop_all();
    engine.read_aloud_test("   ");
    // "Check again" asks the system and the card shows that answer from then on.
    let (checked, _voices) = engine.read_aloud_check().await;
    assert_eq!(engine.read_aloud_status(), checked);
}

/// A phone whose utterances never end by themselves; notes what it was asked to do.
#[derive(Clone, Default)]
struct Phone(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl Phone {
    async fn did(&self, calls: &[&str]) {
        let deadline = tokio::time::Instant::now() + crate::test_server::WAIT;
        while *self.0.lock().expect("calls") != calls {
            assert!(
                tokio::time::Instant::now() < deadline,
                "{:?} instead of {calls:?}",
                self.0.lock().expect("calls")
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }
}

impl HostSpeech for Phone {
    fn voices(&self) -> HostFuture<Availability> {
        Box::pin(async {
            Ok(vec![Voice {
                id: "phone".into(),
                name: "Phone".into(),
                language: "en-US".into(),
            }])
        })
    }

    fn speak(&self, utterance: Utterance) -> HostFuture<Result<(), Unavailable>> {
        self.0.lock().expect("calls").push(utterance.text);
        Box::pin(std::future::pending())
    }

    fn stop(&self) {
        self.0.lock().expect("calls").push("<stop>".into());
    }
}

/// The app's voices speak through the engine's queue and obey Do Not Disturb (FR-5.165,
/// FR-5.166).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_aloud_speaks_with_the_voices_of_the_application() {
    let phone = Phone::default();
    set_host_speech(phone.clone());
    let dir = tempfile::tempdir().expect("tempdir");
    let (engine, _events) = Engine::new(
        dir.path(),
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    let mut settings = engine.settings().expect("settings");
    settings.read_aloud.enabled = true;
    engine.update_settings(settings).await.expect("save");
    let (status, voices) = engine.read_aloud_check().await;
    assert_eq!(status.availability, ReadAloudAvailability::Available);
    assert_eq!(voices[0].id, "phone");

    let say = |line: &str| {
        engine.read_aloud_say(ReadAloudItem {
            line: line.into(),
            ..ReadAloudItem::default()
        })
    };
    say("one").expect("queued");
    phone.did(&["one"]).await;
    say("two").expect("queued");
    say("three").expect("queued");
    engine.read_aloud_skip();
    phone.did(&["one", "<stop>", "two"]).await;
    // Stops at once and drops what waits.
    engine.set_do_not_disturb(true);
    phone.did(&["one", "<stop>", "two", "<stop>"]).await;
    assert_eq!(say("four"), Err(NotRead::Silenced));
    engine.set_do_not_disturb(false);
    say("five").expect("queued");
    phone.did(&["one", "<stop>", "two", "<stop>", "five"]).await;
    clear_host_speech();
}
