//! The rules of remote control end to end through the real control socket, with a fake engine
//! and window: switch gating, the microphone permission, the rate limits and the safety limit.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use super::channel::ClientError;
use super::*;

#[derive(Default)]
struct Fake {
    voice: Mutex<OwnMuteState>,
    voice_server: Mutex<Option<ServerId>>,
    changes: Mutex<Vec<VoiceChange>>,
    notices: Mutex<Vec<RemoteControlNotice>>,
    windows: Mutex<Vec<WindowAction>>,
    talking: AtomicBool,
}

struct FakeHost(Arc<Fake>);

impl Host for FakeHost {
    fn own_mute_state(&self) -> OwnMuteState {
        *self.0.voice.lock().expect("lock")
    }
    fn voice_server(&self) -> Option<ServerId> {
        *self.0.voice_server.lock().expect("lock")
    }
    fn change_voice(&self, change: VoiceChange) -> Result<(), String> {
        let mut voice = self.0.voice.lock().expect("lock");
        *voice = change.applied_to(*voice);
        self.0.changes.lock().expect("lock").push(change);
        Ok(())
    }
    fn window(&self, action: WindowAction) {
        self.0.windows.lock().expect("lock").push(action);
    }
    fn state_changed(&self, _state: RemoteControlState) {}
    fn notice(&self, notice: RemoteControlNotice) {
        self.0.notices.lock().expect("lock").push(notice);
    }
}

struct Setup {
    _dir: tempfile::TempDir,
    socket: PathBuf,
    fake: Arc<Fake>,
    remote: Arc<RemoteControl>,
}

const MUTED: OwnMuteState = OwnMuteState {
    muted: true,
    deafened: false,
};

fn settings(enabled: bool, microphone: bool) -> Settings {
    Settings {
        remote_control: enabled,
        remote_control_microphone: microphone,
        talk_mode: TalkMode::PushToTalk,
        ..Settings::default()
    }
}

fn setup(settings: &Settings, limit_ms: Option<u64>) -> Setup {
    let dir = tempfile::tempdir().expect("temp dir");
    let socket = dir.path().join("rpc.sock");
    let fake = Arc::new(Fake::default());
    *fake.voice_server.lock().expect("lock") = Some(1);
    let talking = fake.clone();
    let path = socket.clone();
    let remote = Arc::new(RemoteControl {
        host: Box::new(FakeHost(fake.clone())),
        ptt: Arc::new(PttSwitch::new(move |open| {
            talking.talking.store(open, Ordering::SeqCst);
        })),
        runtime: Handle::current(),
        listen: Box::new(move |runtime, handler| channel::bind(runtime, &path, handler)),
        talk_limit_override_ms: limit_ms,
        state: Mutex::new(State::default()),
    });
    remote.apply_settings(settings);
    Setup {
        _dir: dir,
        socket,
        fake,
        remote,
    }
}

impl Setup {
    async fn send(&self, command: Command) -> Result<Response, ClientError> {
        channel::request_at(&self.socket, &protocol::encode_request(command)).await
    }

    async fn exit(&self, command: Command) -> i32 {
        match self.send(command).await {
            Ok(response) => protocol::Exit::from_response(response).code(),
            Err(ClientError::NotRunning) => protocol::Exit::NotRunning.code(),
            Err(ClientError::NoAnswer) => protocol::Exit::NoAnswer.code(),
        }
    }

    fn voice(&self) -> OwnMuteState {
        *self.fake.voice.lock().expect("lock")
    }

    fn set_voice(&self, state: OwnMuteState) {
        *self.fake.voice.lock().expect("lock") = state;
    }

    fn changes(&self) -> usize {
        self.fake.changes.lock().expect("lock").len()
    }

    fn talking(&self) -> bool {
        self.fake.talking.load(Ordering::SeqCst)
    }

    fn held(&self) -> bool {
        self.remote.ui_state().talk_held
    }

    fn notices(&self) -> Vec<RemoteNoticeKind> {
        self.fake
            .notices
            .lock()
            .expect("lock")
            .iter()
            .map(|n| n.kind)
            .collect()
    }
}

/// Waits until the server may send the next mute or deafen change.
async fn next_server_slot() {
    tokio::time::sleep(ServerPace::SPACING + Duration::from_millis(30)).await;
}

fn socket_exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

#[tokio::test(flavor = "multi_thread")]
async fn off_by_default_means_nothing_listens() {
    let s = setup(&Settings::default(), None);
    assert!(!socket_exists(&s.socket), "no socket while off (AC-23.1)");
    assert_eq!(s.exit(Command::Mute).await, 3);
    assert_eq!(s.voice(), OwnMuteState::default(), "nothing changed");
    assert!(!s.remote.ui_state().command_line_ready);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_main_switch_opens_and_closes_the_channel_at_once() {
    let s = setup(&settings(true, false), None);
    assert!(socket_exists(&s.socket));
    assert!(s.remote.ui_state().command_line_ready);
    assert_eq!(s.exit(Command::Mute).await, 0);
    assert_eq!(
        s.exit(Command::Mute).await,
        0,
        "repeating is fine (AC-23.3)"
    );
    assert!(s.voice().muted);

    s.remote.apply_settings(&settings(false, false));
    assert!(
        !socket_exists(&s.socket),
        "off removes the socket (AC-23.15)"
    );
    assert_eq!(s.exit(Command::Deaf).await, 3);
    assert!(!s.voice().deafened);

    s.remote.apply_settings(&settings(true, false));
    assert!(socket_exists(&s.socket), "on creates it again");
    next_server_slot().await;
    assert_eq!(s.exit(Command::Deaf).await, 0);
    assert!(s.voice().deafened);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_microphone_switch_nothing_opens_the_microphone() {
    let s = setup(&settings(true, false), None);
    s.set_voice(MUTED);
    for command in [Command::Unmute, Command::Undeaf, Command::StartTalking] {
        assert_eq!(s.exit(command).await, 4, "{command:?} (AC-23.4)");
    }
    assert_eq!(s.exit(Command::ToggleMute).await, 4, "would unmute");
    assert_eq!(s.voice(), MUTED, "refusals change nothing");
    assert_eq!(s.changes(), 0);
    assert!(!s.talking());

    // Unmuted in the window: now the toggle mutes, which needs no permission.
    s.set_voice(OwnMuteState::default());
    assert_eq!(s.exit(Command::ToggleMute).await, 0);
    assert_eq!(s.voice(), MUTED);
    next_server_slot().await;
    assert_eq!(s.exit(Command::ToggleDeaf).await, 0, "deafening is closing");
    assert!(s.voice().deafened);
    assert_eq!(
        s.exit(Command::ToggleDeaf).await,
        4,
        "undeafening is opening"
    );
    assert_eq!(
        s.exit(Command::StopTalking).await,
        0,
        "stoptalking is always safe (AC-23.10)"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_remote_unmute_shows_one_notice_per_ten_seconds() {
    let s = setup(&settings(true, true), None);
    s.set_voice(MUTED);
    assert_eq!(s.exit(Command::Unmute).await, 0);
    assert_eq!(s.voice(), OwnMuteState::default());
    for _ in 0..4 {
        assert_eq!(s.exit(Command::Mute).await, 0);
        assert_eq!(s.exit(Command::Unmute).await, 0);
    }
    assert_eq!(
        s.notices(),
        [RemoteNoticeKind::Unmuted],
        "five pairs, one notice (AC-23.5)"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_notice_switch_silences_the_unmute_notice() {
    let s = setup(
        &Settings {
            remote_control_notice: false,
            ..settings(true, true)
        },
        None,
    );
    s.set_voice(MUTED);
    assert_eq!(s.exit(Command::Unmute).await, 0);
    assert!(s.notices().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_push_to_talk_holds_and_releases_the_microphone() {
    let s = setup(&settings(true, true), None);
    assert_eq!(s.exit(Command::StartTalking).await, 0);
    assert!(s.talking() && s.held(), "AC-23.6");
    assert_eq!(s.exit(Command::StopTalking).await, 0);
    assert!(!s.talking() && !s.held());
}

#[tokio::test(flavor = "multi_thread")]
async fn start_talking_needs_voice_push_to_talk_and_no_mute() {
    let s = setup(
        &Settings {
            talk_mode: TalkMode::VoiceActivation,
            ..settings(true, true)
        },
        None,
    );
    assert_eq!(s.exit(Command::StartTalking).await, 6, "AC-23.8");
    s.remote.apply_settings(&settings(true, true));
    *s.fake.voice_server.lock().expect("lock") = None;
    assert_eq!(s.exit(Command::StartTalking).await, 5);
    *s.fake.voice_server.lock().expect("lock") = Some(1);
    s.set_voice(MUTED);
    assert_eq!(s.exit(Command::StartTalking).await, 0, "mute wins");
    assert!(!s.talking());
    assert_eq!(s.voice(), MUTED, "never unmutes");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_safety_limit_ends_a_forgotten_hold() {
    let s = setup(&settings(true, true), Some(300));
    assert_eq!(s.exit(Command::StartTalking).await, 0);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(s.talking());
    // A second start restarts the limit (AC-23.7).
    assert_eq!(s.exit(Command::StartTalking).await, 0);
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(s.talking(), "still held past the first limit");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!s.talking() && !s.held(), "ended by itself");
    assert_eq!(s.notices(), [RemoteNoticeKind::TalkLimit]);
    assert_eq!(s.fake.notices.lock().expect("lock")[0].limit_ms, Some(300));
}

#[tokio::test(flavor = "multi_thread")]
async fn muting_switching_off_or_leaving_voice_ends_a_hold() {
    let s = setup(&settings(true, true), None);
    let start = async |s: &Setup| {
        assert_eq!(s.exit(Command::StartTalking).await, 0);
        assert!(s.talking());
    };

    start(&s).await;
    assert_eq!(s.exit(Command::Mute).await, 0);
    assert!(!s.talking(), "a remote mute");

    s.set_voice(OwnMuteState::default());
    start(&s).await;
    s.set_voice(MUTED);
    s.remote.engine_changed();
    assert!(!s.talking(), "muted in the window (AC-23.9)");

    s.set_voice(OwnMuteState::default());
    start(&s).await;
    *s.fake.voice_server.lock().expect("lock") = Some(2);
    s.remote.engine_changed();
    assert!(!s.talking(), "voice moved to another server");

    start(&s).await;
    s.remote.apply_settings(&settings(true, false));
    assert!(!s.talking(), "microphone switch off");

    s.remote.apply_settings(&settings(true, true));
    start(&s).await;
    s.remote.apply_settings(&Settings {
        talk_mode: TalkMode::Continuous,
        ..settings(true, true)
    });
    assert!(!s.talking(), "talk mode changed");

    s.remote.apply_settings(&settings(true, true));
    start(&s).await;
    s.remote.apply_settings(&settings(false, true));
    assert!(!s.talking(), "main switch off");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_flood_is_limited_but_mute_always_gets_through() {
    let s = setup(&settings(true, true), None);
    let started = Instant::now();
    let mut busy = 0;
    for _ in 0..150 {
        if s.exit(Command::ToggleMute).await == 7 {
            busy += 1;
        }
    }
    assert_eq!(
        s.exit(Command::Mute).await,
        0,
        "mute gets through a flood (AC-23.18)"
    );
    let elapsed = started.elapsed();
    if elapsed < Duration::from_millis(900) {
        assert!(busy >= 40, "{busy} busy answers");
    }
    let allowed = elapsed.as_millis() / ServerPace::SPACING.as_millis() + 2;
    let sent = s.changes() as u128;
    assert!(sent <= allowed, "{sent} changes in {elapsed:?}");
    next_server_slot().await;
    assert!(
        s.voice().muted,
        "queued changes collapse into the last one: mute"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn window_commands_reach_the_window() {
    let s = setup(&settings(true, false), None);
    for command in [Command::Show, Command::Hide, Command::ToggleWindow] {
        assert_eq!(s.exit(command).await, 0, "{command:?} (AC-23.13)");
    }
    assert_eq!(
        *s.fake.windows.lock().expect("lock"),
        [WindowAction::Show, WindowAction::Hide, WindowAction::Toggle]
    );
}

#[test]
fn the_microphone_is_open_while_the_key_or_the_remote_hold_is_down() {
    let open = Arc::new(AtomicBool::new(false));
    let switch = {
        let open = open.clone();
        PttSwitch::new(move |pressed| open.store(pressed, Ordering::SeqCst))
    };
    switch.set_remote(true);
    assert!(open.load(Ordering::SeqCst));
    switch.set_key(true);
    switch.set_remote(false);
    assert!(open.load(Ordering::SeqCst), "the real key still holds it");
    switch.set_key(false);
    assert!(!open.load(Ordering::SeqCst));
    switch.set_remote(true);
    switch.set_key(false);
    assert!(
        open.load(Ordering::SeqCst),
        "releasing the real key does not release the remote hold"
    );
}

#[test]
fn the_switches_are_off_by_default() {
    let gate = Gate::from_settings(&Settings::default());
    assert!(!gate.enabled, "remote control is off by default");
    assert!(!gate.microphone, "the microphone switch is off by default");
    assert!(gate.notice);
    assert_eq!(gate.limit_secs, rules::DEFAULT_TALK_LIMIT_SECS);
}
