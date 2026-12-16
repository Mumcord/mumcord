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
    links: Mutex<Vec<String>>,
    talking: AtomicBool,
    connected: AtomicBool,
}

struct FakeHost(Arc<Fake>);

impl Host for FakeHost {
    fn own_mute_state(&self) -> OwnMuteState {
        *self.0.voice.lock().expect("lock")
    }
    fn voice_server(&self) -> Option<ServerId> {
        *self.0.voice_server.lock().expect("lock")
    }
    fn connected(&self) -> bool {
        self.0.connected.load(Ordering::SeqCst)
    }
    fn talking(&self) -> bool {
        let voice = self.0.voice.lock().expect("lock");
        self.0.talking.load(Ordering::SeqCst) && !voice.muted && !voice.deafened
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
    fn open_link(&self, link: Url) {
        self.0.links.lock().expect("lock").push(link.into());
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

const DEAF: OwnMuteState = OwnMuteState {
    muted: true,
    deafened: true,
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
    setup_with(settings, limit_ms, |_| {})
}

/// As [`setup`], with `configure` adjusting remote control before the settings apply.
fn setup_with(
    settings: &Settings,
    limit_ms: Option<u64>,
    configure: impl FnOnce(&mut RemoteControl),
) -> Setup {
    let dir = tempfile::tempdir().expect("temp dir");
    let socket = dir.path().join("rpc.sock");
    let fake = Arc::new(Fake::default());
    *fake.voice_server.lock().expect("lock") = Some(1);
    let talking = fake.clone();
    let path = socket.clone();
    let mut remote = RemoteControl {
        host: Box::new(FakeHost(fake.clone())),
        ptt: Arc::new(PttSwitch::new(move |open| {
            talking.talking.store(open, Ordering::SeqCst);
        })),
        runtime: Handle::current(),
        listen: Box::new(move |runtime, handler| channel::bind(runtime, &path, handler)),
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        bus: None,
        talk_limit_override_ms: limit_ms,
        state: Mutex::new(State::default()),
    };
    configure(&mut remote);
    let remote = Arc::new(remote);
    remote.apply_settings(settings);
    Setup {
        _dir: dir,
        socket,
        fake,
        remote,
    }
}

impl Setup {
    async fn send(&self, call: &Call) -> Result<Response, ClientError> {
        channel::request_at(&self.socket, &protocol::encode_request(call)).await
    }

    async fn exit(&self, command: Command) -> i32 {
        self.exit_call(&Call::new(command)).await
    }

    async fn exit_call(&self, call: &Call) -> i32 {
        match self.send(call).await {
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

/// The mute button sends "unmute" while deafened, and that undeafens too; the remote command
/// does exactly the same and says so (FR-23.20, FR-23.37).
#[tokio::test(flavor = "multi_thread")]
async fn unmuting_while_deafened_undeafens_like_the_button() {
    for command in [Command::Unmute, Command::ToggleMute] {
        let s = setup(&settings(true, true), None);
        s.set_voice(DEAF);
        assert_eq!(s.exit(command).await, 0, "{command:?}");
        assert_eq!(
            *s.fake.changes.lock().expect("lock"),
            [VoiceChange::Mute(false)],
            "{command:?} sends what the button sends"
        );
        assert_eq!(s.voice(), OwnMuteState::default(), "{command:?}");
        assert_eq!(s.notices(), [RemoteNoticeKind::Unmuted], "{command:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_remote_undeafen_says_so() {
    let s = setup(&settings(true, true), None);
    s.set_voice(DEAF);
    assert_eq!(s.exit(Command::Undeaf).await, 0);
    assert_eq!(
        *s.fake.changes.lock().expect("lock"),
        [VoiceChange::Deaf(false)]
    );
    assert!(!s.voice().deafened);
    assert_eq!(s.notices(), [RemoteNoticeKind::Undeafened]);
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
async fn quitting_closes_the_channel_and_releases_a_hold() {
    let s = setup(&settings(true, true), None);
    assert_eq!(s.exit(Command::StartTalking).await, 0);
    assert!(s.held());
    s.remote.shut_down();
    assert!(!socket_exists(&s.socket), "the socket goes with the app");
    assert!(!s.talking() && !s.held(), "the microphone never stays open");
}

#[tokio::test]
async fn refused_connections_are_logged_once_per_interval() {
    let s = setup(&Settings::default(), None);
    s.remote.refused(Refusal::OtherUser, Via::CommandLine);
    s.remote.refused(Refusal::Malformed, Via::CommandLine);
    let now = Instant::now();
    let mut state = s.remote.lock();
    // Both kinds were logged just now; each has its own interval.
    assert!(
        state
            .log_other_user
            .as_mut()
            .is_some_and(|once| !once.pass(now))
    );
    assert!(
        state
            .log_malformed
            .as_mut()
            .is_some_and(|once| !once.pass(now))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_safety_limit_ends_a_forgotten_hold() {
    // The checks are placed from measured instants, not from sleeps added up: on a busy runner
    // each request round trip and each wake-up can be late by tens of milliseconds, and with a
    // 50 ms margin that once made the "still held" check land after the restarted limit.
    const LIMIT: Duration = Duration::from_millis(1000);
    let s = setup(&settings(true, true), Some(1000));
    assert_eq!(s.exit(Command::StartTalking).await, 0);
    // The answer came after the start, so the first limit is up by then at the latest.
    let first_ends = Instant::now() + LIMIT;
    tokio::time::sleep(LIMIT / 2).await;
    assert!(s.talking());
    // A second start restarts the limit (AC-23.7); it was sent after this instant, so the
    // restarted limit is up by then at the earliest.
    let second_ends = Instant::now() + LIMIT;
    assert_eq!(s.exit(Command::StartTalking).await, 0);
    // Midway between both ends, about 250 ms from each.
    tokio::time::sleep_until((first_ends + (second_ends - first_ends) / 2).into()).await;
    assert!(s.talking(), "still held past the first limit");
    // The notice comes last, after the hold ended.
    let give_up = second_ends + Duration::from_secs(10);
    while s.notices().is_empty() && Instant::now() < give_up {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        Instant::now() >= second_ends,
        "ended before the restarted limit"
    );
    assert!(!s.talking() && !s.held(), "ended by itself");
    assert_eq!(s.notices(), [RemoteNoticeKind::TalkLimit]);
    assert_eq!(s.fake.notices.lock().expect("lock")[0].limit_ms, Some(1000));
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

#[tokio::test(flavor = "multi_thread")]
async fn open_hands_a_mumble_link_to_the_link_handling() {
    let s = setup(&settings(true, false), None);
    let open = |link: &str| Call {
        command: Command::Open,
        link: Some(link.to_owned()),
    };
    assert_eq!(
        s.exit_call(&open("mumble://localhost:64738/Lobby")).await,
        0,
        "only the main switch is needed (AC-23.24)"
    );
    assert_eq!(
        s.exit_call(&open("https://example.org")).await,
        2,
        "not one of the two link types"
    );
    assert_eq!(
        *s.fake.links.lock().expect("lock"),
        ["mumble://localhost:64738/Lobby"]
    );
    assert!(
        s.fake.windows.lock().expect("lock").is_empty(),
        "the link handling shows the window itself"
    );

    s.remote.apply_settings(&settings(false, false));
    assert_eq!(
        s.exit_call(&open("mumble://localhost/")).await,
        3,
        "off means off"
    );
    assert_eq!(s.fake.links.lock().expect("lock").len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn status_reports_only_the_own_state() {
    let s = setup(&settings(true, false), None);
    s.fake.connected.store(true, Ordering::SeqCst);
    let status = async |s: &Setup| {
        let response = s.send(&Call::new(Command::Status)).await.expect("answer");
        assert!(response.ok);
        response.status.expect("status")
    };
    let first = status(&s).await;
    assert_eq!(
        first,
        protocol::Status {
            connected: true,
            voice: true,
            muted: false,
            deafened: false,
            talking: false,
            talk_mode: protocol::TalkMode::PushToTalk,
            remote_talk: false,
        },
        "AC-23.26"
    );
    assert_eq!(s.exit(Command::Deaf).await, 0);
    let deaf = status(&s).await;
    assert!(deaf.muted && deaf.deafened);

    s.remote.apply_settings(&settings(true, true));
    s.set_voice(OwnMuteState::default());
    assert_eq!(s.exit(Command::StartTalking).await, 0);
    let talking = status(&s).await;
    assert!(talking.remote_talk && talking.talking);

    *s.fake.voice_server.lock().expect("lock") = None;
    s.remote.engine_changed();
    let left = status(&s).await;
    assert!(!left.voice && !left.remote_talk);

    s.remote.apply_settings(&Settings {
        talk_mode: TalkMode::Continuous,
        ..settings(true, true)
    });
    assert_eq!(status(&s).await.talk_mode, protocol::TalkMode::Continuous);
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

/// The D-Bus door on a private session bus of its own, as `dbus-run-session` gives one
/// (AC-23.22 – AC-23.25).
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod over_dbus {
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Stdio};

    use zbus::Connection;
    use zbus::fdo::{DBusProxy, IntrospectableProxy};

    use super::*;

    /// A private session bus; `None` where `dbus-daemon` is not installed.
    struct PrivateBus {
        daemon: Child,
        address: String,
    }

    impl PrivateBus {
        fn start() -> Option<Self> {
            let mut daemon = std::process::Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address=1"])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .ok()?;
            let mut address = String::new();
            BufReader::new(daemon.stdout.take()?)
                .read_line(&mut address)
                .ok()?;
            let address = address.trim().to_owned();
            if address.is_empty() {
                let _ = daemon.kill();
                return None;
            }
            Some(Self { daemon, address })
        }

        async fn client(&self) -> Connection {
            zbus::connection::Builder::address(self.address.as_str())
                .build()
                .await
                .expect("connects to the private bus")
        }
    }

    impl Drop for PrivateBus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
        }
    }

    fn private_bus() -> Option<PrivateBus> {
        let bus = PrivateBus::start();
        if bus.is_none() {
            eprintln!("skipped: dbus-daemon is not installed");
        }
        bus
    }

    fn on_bus(bus: &PrivateBus, settings: &Settings, limit_ms: Option<u64>) -> Setup {
        let address = bus.address.clone();
        setup_with(settings, limit_ms, move |remote| {
            remote.bus = Some(dbus::Bus::Address(address));
        })
    }

    async fn has_owner(client: &Connection) -> bool {
        DBusProxy::new(client)
            .await
            .expect("bus proxy")
            .name_has_owner(dbus::NAME.try_into().expect("name"))
            .await
            .expect("asks the bus")
    }

    /// Waits until the D-Bus status of the settings card is `ready`.
    async fn wait_ready(s: &Setup, ready: bool) {
        for _ in 0..100 {
            if s.remote.ui_state().dbus_ready == Some(ready) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("D-Bus did not become ready={ready}");
    }

    /// Calls a method; `Err` carries the D-Bus error name.
    async fn call<B>(client: &Connection, method: &str, body: &B) -> Result<(), String>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        match client
            .call_method(
                Some(dbus::NAME),
                dbus::PATH,
                Some(dbus::INTERFACE),
                method,
                body,
            )
            .await
        {
            Ok(_) => Ok(()),
            Err(zbus::Error::MethodError(name, _, _)) => Err(name.to_string()),
            // Standard errors come back decoded.
            Err(zbus::Error::FDO(e)) => Err(zbus::DBusError::name(&*e).to_string()),
            Err(e) => panic!("{method}: {e}"),
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_name_is_owned_exactly_while_the_main_switch_is_on() {
        let Some(bus) = private_bus() else { return };
        let client = bus.client().await;
        let s = on_bus(&bus, &Settings::default(), None);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!has_owner(&client).await, "off: no owner (AC-23.22)");
        assert_eq!(s.remote.ui_state().dbus_ready, Some(false));

        s.remote.apply_settings(&settings(true, false));
        wait_ready(&s, true).await;
        assert!(has_owner(&client).await, "on: owned");
        let xml = IntrospectableProxy::builder(&client)
            .destination(dbus::NAME)
            .path(dbus::PATH)
            .build()
            .await
            .expect("proxy")
            .introspect()
            .await
            .expect("introspectable");
        for property in [
            "Connected",
            "Voice",
            "Muted",
            "Deafened",
            "Talking",
            "TalkMode",
            "RemoteTalk",
        ] {
            assert!(
                xml.contains(&format!("<property name=\"{property}\"")),
                "{property} in {xml}"
            );
        }
        for method in [
            "Mute",
            "Unmute",
            "ToggleMute",
            "Deafen",
            "Undeafen",
            "ToggleDeafen",
            "StartTalking",
            "StopTalking",
            "ShowWindow",
            "HideWindow",
            "ToggleWindow",
            "OpenUrl",
        ] {
            assert!(
                xml.contains(&format!("<method name=\"{method}\"")),
                "{method} in {xml}"
            );
        }
        assert!(xml.contains(dbus::INTERFACE));

        s.remote.apply_settings(&settings(false, false));
        wait_ready(&s, false).await;
        assert!(!has_owner(&client).await, "off releases the name at once");

        s.remote.apply_settings(&settings(true, false));
        wait_ready(&s, true).await;
        assert!(has_owner(&client).await, "and on owns it again");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn methods_follow_the_rules_of_the_command_line() {
        let Some(bus) = private_bus() else { return };
        let client = bus.client().await;
        let s = on_bus(&bus, &settings(true, false), Some(300));
        wait_ready(&s, true).await;

        assert_eq!(call(&client, "Mute", &()).await, Ok(()));
        assert!(s.voice().muted, "AC-23.23");
        let not_allowed = Err(format!("{}.Error.NotAllowed", dbus::INTERFACE));
        for method in ["Unmute", "Undeafen", "StartTalking", "ToggleMute"] {
            assert_eq!(call(&client, method, &()).await, not_allowed, "{method}");
        }
        assert!(s.voice().muted, "refusals change nothing");
        s.set_voice(DEAF);
        for method in ["Unmute", "ToggleMute"] {
            assert_eq!(call(&client, method, &()).await, not_allowed, "{method}");
        }
        assert_eq!(s.voice(), DEAF, "unmuting while deafened opens too");
        assert_eq!(call(&client, "StopTalking", &()).await, Ok(()));
        for method in ["ShowWindow", "HideWindow", "ToggleWindow"] {
            assert_eq!(call(&client, method, &()).await, Ok(()), "{method}");
        }
        assert_eq!(
            *s.fake.windows.lock().expect("lock"),
            [WindowAction::Show, WindowAction::Hide, WindowAction::Toggle]
        );

        s.remote.apply_settings(&settings(true, true));
        for method in ["Unmute", "ToggleMute"] {
            s.set_voice(DEAF);
            next_server_slot().await;
            assert_eq!(call(&client, method, &()).await, Ok(()), "{method}");
            assert_eq!(s.voice(), OwnMuteState::default(), "{method} undeafens too");
        }
        assert_eq!(call(&client, "StartTalking", &()).await, Ok(()));
        assert!(s.talking() && s.held());
        assert_eq!(call(&client, "StopTalking", &()).await, Ok(()));
        assert!(!s.talking());
        assert_eq!(call(&client, "StartTalking", &()).await, Ok(()));
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!s.talking(), "the safety limit applies to D-Bus too");

        s.remote.apply_settings(&Settings {
            talk_mode: TalkMode::VoiceActivation,
            ..settings(true, true)
        });
        assert_eq!(
            call(&client, "StartTalking", &()).await,
            Err(format!("{}.Error.NotApplicable", dbus::INTERFACE))
        );
        *s.fake.voice_server.lock().expect("lock") = None;
        s.remote.apply_settings(&settings(true, true));
        assert_eq!(
            call(&client, "StartTalking", &()).await,
            Err(format!("{}.Error.NotInVoice", dbus::INTERFACE))
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn open_url_takes_only_mumble_links() {
        let Some(bus) = private_bus() else { return };
        let client = bus.client().await;
        let s = on_bus(&bus, &settings(true, false), None);
        wait_ready(&s, true).await;
        assert_eq!(
            call(&client, "OpenUrl", &("https://example.org",)).await,
            Err("org.freedesktop.DBus.Error.InvalidArgs".to_owned()),
            "AC-23.24"
        );
        assert!(s.fake.links.lock().expect("lock").is_empty());
        assert_eq!(
            call(&client, "OpenUrl", &("mumble://localhost/Lobby",)).await,
            Ok(())
        );
        assert_eq!(
            *s.fake.links.lock().expect("lock"),
            ["mumble://localhost/Lobby"]
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_taken_name_leaves_the_command_line_working() {
        let Some(bus) = private_bus() else { return };
        let squatter = bus.client().await;
        squatter
            .request_name(dbus::NAME)
            .await
            .expect("the helper takes the name first");
        let s = on_bus(&bus, &settings(true, false), None);
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(
            s.remote.ui_state().dbus_ready,
            Some(false),
            "D-Bus: not available (AC-23.25)"
        );
        assert!(s.remote.ui_state().command_line_ready);
        assert_eq!(s.exit(Command::Mute).await, 0, "the command line works");
        let owner = DBusProxy::new(&squatter)
            .await
            .expect("bus proxy")
            .get_name_owner(dbus::NAME.try_into().expect("name"))
            .await
            .expect("owned");
        assert_eq!(
            owner.as_str(),
            squatter.unique_name().expect("unique name").as_str(),
            "nothing was taken from the helper"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn properties_follow_the_status_and_signal_changes() {
        use futures_util::StreamExt;

        let Some(bus) = private_bus() else { return };
        let client = bus.client().await;
        let s = on_bus(&bus, &settings(true, true), None);
        wait_ready(&s, true).await;
        // No property cache: every read asks the service. A caching proxy answers from a copy
        // that its own background task updates from `PropertiesChanged`, so a read right after
        // this test saw the signal on its own stream could still return the old value.
        let proxy: zbus::Proxy<'_> = zbus::proxy::Builder::new(&client)
            .destination(dbus::NAME)
            .path(dbus::PATH)
            .interface(dbus::INTERFACE)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .expect("proxy");
        let muted: bool = proxy.get_property("Muted").await.expect("Muted");
        assert!(!muted);
        let mode: String = proxy.get_property("TalkMode").await.expect("TalkMode");
        assert_eq!(mode, "push_to_talk", "AC-23.28");
        let voice: bool = proxy.get_property("Voice").await.expect("Voice");
        assert!(voice);

        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.DBus.Properties")
            .member("PropertiesChanged")
            .path(dbus::PATH)
            .build()
            .expect("match rule");
        let mut signals = zbus::MessageStream::for_match_rule(rule, &client, None)
            .await
            .expect("subscribed");

        // Muted in the window: the engine reports it.
        s.set_voice(MUTED);
        s.remote.engine_changed();
        let signal = tokio::time::timeout(Duration::from_secs(5), signals.next())
            .await
            .expect("a PropertiesChanged signal")
            .expect("message")
            .expect("valid");
        let (interface, changed, _): (
            String,
            std::collections::HashMap<String, zbus::OwnedVariant>,
            Vec<String>,
        ) = signal.body().deserialize().expect("PropertiesChanged body");
        assert_eq!(interface, dbus::INTERFACE);
        assert_eq!(
            changed.get("Muted").map(|v| bool::try_from(v.clone())),
            Some(Ok(true))
        );
        let muted: bool = proxy.get_property("Muted").await.expect("Muted");
        assert!(muted);
    }
}
