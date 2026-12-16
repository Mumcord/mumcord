//! The supervisor with the real helper process and the test plugin
//! (`examples/test_mumble_plugin.rs`), and with a helper that breaks the protocol on purpose
//! (`examples/hostile_helper.rs`): start, events, API answers, stop, crash, hang, failed
//! starts and hostile input (spec 19, FR-19.25 to FR-19.33 and FR-19.54 to FR-19.55b).
//!
//! Linux only: the tests look into `/proc` to see what a helper inherited and whether it is
//! gone.
#![cfg(target_os = "linux")]

use std::ffi::OsString;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use mumcord_mumble_plugins::abi;
use mumcord_mumble_plugins::protocol::{
    ApiError, ApiRequest, ApiResponse, CallResult, HelperMessage, HostMessage, MAX_HELPER_FRAME,
    MAX_UPDATE_URL_CHARS, PROTOCOL_VERSION, PluginCall, PluginEvent, PositionalData, SettingKind,
    SettingValue, TalkingState, TransmissionMode, WireVersion, read_frame, write_frame,
};
use mumcord_mumble_plugins::sandbox::{self, FileLimit, SandboxNote, SandboxRequest};
use mumcord_mumble_plugins::spawn::{helper_env, spawn_helper};
use mumcord_mumble_plugins::supervisor::{
    HelperConfig, MAX_LOG_LINE_CHARS, MAX_NAME_CHARS, Outcome, PluginHandler, PluginInfo,
    PluginProcess, Timings,
};

/// Generous: other builds may keep the machine busy while the tests run.
const WAIT: Duration = Duration::from_secs(20);

const HELPER: &str = env!("CARGO_BIN_EXE_mumcord-mumble-plugin-host");

struct Fixtures {
    plugin: PathBuf,
    hostile_helper: PathBuf,
}

/// The built examples, built on demand: `cargo test` compiles them itself, but a restored
/// target cache can hide the artifacts (seen in CI with the Game plugin tests).
fn fixtures() -> &'static Fixtures {
    static FIXTURES: OnceLock<Fixtures> = OnceLock::new();
    FIXTURES.get_or_init(|| {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let build = Command::new(cargo)
            .args([
                "build",
                "--locked",
                "-p",
                "mumcord-mumble-plugins",
                "--examples",
                "--message-format=json",
            ])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .expect("run cargo to build the examples");
        assert!(
            build.status.success(),
            "building the examples failed: {}",
            String::from_utf8_lossy(&build.stderr)
        );
        // Cargo reports where it put each artifact, so the layout never has to be guessed.
        let stdout = String::from_utf8_lossy(&build.stdout);
        let artifact = |name: &str| {
            stdout
                .split('"')
                .filter(|part| part.ends_with(name))
                .map(PathBuf::from)
                .find(|path| path.is_file())
                .unwrap_or_else(|| panic!("cargo reported no {name}: {stdout}"))
        };
        Fixtures {
            plugin: artifact("libtest_mumble_plugin.so"),
            hostile_helper: artifact("/hostile_helper"),
        }
    })
}

#[derive(Debug)]
enum Note {
    Started(PluginInfo),
    Log(String),
    Exited(Outcome),
}

/// The engine's part in these tests: answers the API from a fixed little server and passes
/// on everything else. `allow` stands for the permission switches of phase B: off, every
/// call of phase B is refused, as Mumcord does.
struct Recorder {
    notes: Mutex<Sender<Note>>,
    allow: bool,
    /// The calls of phase B that reached Mumcord, in order.
    requests: Arc<Mutex<Vec<ApiRequest>>>,
}

impl Recorder {
    fn new(notes: Sender<Note>) -> Self {
        Self {
            notes: Mutex::new(notes),
            allow: false,
            requests: Arc::default(),
        }
    }

    fn note(&self, note: Note) {
        // The test may have stopped listening; then nobody needs the note.
        let _ = self.notes.lock().expect("the notes").send(note);
    }
}

/// The calls of phase B (FR-19.38 to FR-19.42) as Mumcord with every switch on answers them
/// for the little server of [`answer`]. Settings: key 0 is a number (250), keys 1 to 6 are
/// decimals (a quarter of the key), anything else is unknown.
fn act(request: &ApiRequest) -> ApiResponse {
    use ApiRequest as Q;
    use ApiResponse as A;
    let setting = |key: i32| match key {
        0 => Some(SettingKind::Int),
        1..=6 => Some(SettingKind::Double),
        _ => None,
    };
    match request {
        Q::RequestUserMove { channel: 5, .. } => A::Ok,
        Q::RequestUserMove { .. } => A::Error(ApiError::ChannelNotFound),
        // The local user is Bob (2).
        Q::RequestLocalMute { user: 2, .. } => A::Error(ApiError::InvalidMuteTarget),
        Q::RequestLocalUserTransmissionMode { .. }
        | Q::RequestMicrophoneActivationOverwrite { .. }
        | Q::RequestLocalMute { .. }
        | Q::RequestLocalUserMute { .. }
        | Q::RequestLocalUserDeaf { .. }
        | Q::RequestSetLocalUserComment { .. } => A::Ok,
        Q::GetMumbleSetting { key, kind } => match (setting(*key), kind) {
            (None, _) => A::Error(ApiError::UnknownSettingsKey),
            (Some(SettingKind::Int), SettingKind::Int) => A::Int(250),
            (Some(SettingKind::Double), SettingKind::Double) => A::Double(f64::from(*key) / 4.0),
            _ => A::Error(ApiError::WrongSettingsType),
        },
        Q::SetMumbleSetting { key, value } => match (setting(*key), value) {
            (None, _) => A::Error(ApiError::UnknownSettingsKey),
            (Some(SettingKind::Int), SettingValue::Int(_))
            | (Some(SettingKind::Double), SettingValue::Double(_)) => A::Ok,
            _ => A::Error(ApiError::WrongSettingsType),
        },
        Q::SendData { data_id, .. } if data_id.trim().to_lowercase().starts_with("mumcord.") => {
            A::Error(ApiError::Generic)
        }
        Q::SendData { .. } => A::Ok,
        Q::PlaySample { path, .. } if path == "/sample.ogg" => A::Ok,
        Q::PlaySample { .. } => A::Error(ApiError::InvalidSample),
        _ => A::Error(ApiError::Internal),
    }
}

/// One server (connection 1) with the channels 0 and 5 and the users 1 "Alice" and 2 "Bob",
/// both in channel 5; the local user is Bob.
fn answer(request: ApiRequest) -> ApiResponse {
    use ApiRequest as Q;
    use ApiResponse as A;
    let connection = match &request {
        Q::RequestLocalUserTransmissionMode { .. }
        | Q::RequestUserMove { .. }
        | Q::RequestMicrophoneActivationOverwrite { .. }
        | Q::RequestLocalMute { .. }
        | Q::RequestLocalUserMute { .. }
        | Q::RequestLocalUserDeaf { .. }
        | Q::RequestSetLocalUserComment { .. }
        | Q::GetMumbleSetting { .. }
        | Q::SetMumbleSetting { .. }
        | Q::SendData { .. }
        | Q::PlaySample { .. } => unreachable!("phase B is answered by `act`"),
        Q::GetActiveServerConnection => return A::Connection(1),
        Q::GetLocalUserTransmissionMode => {
            return A::TransmissionMode(TransmissionMode::PushToTalk);
        }
        Q::IsLocalUserMuted => return A::Bool(false),
        Q::IsLocalUserDeafened => return A::Bool(true),
        Q::IsConnectionSynchronized { connection }
        | Q::GetLocalUserId { connection }
        | Q::GetUserName { connection, .. }
        | Q::GetChannelName { connection, .. }
        | Q::GetAllUsers { connection }
        | Q::GetAllChannels { connection }
        | Q::GetChannelOfUser { connection, .. }
        | Q::GetUsersInChannel { connection, .. }
        | Q::IsUserLocallyMuted { connection, .. }
        | Q::GetUserHash { connection, .. }
        | Q::GetServerHash { connection }
        | Q::GetUserComment { connection, .. }
        | Q::GetChannelDescription { connection, .. }
        | Q::FindUserByName { connection, .. }
        | Q::FindChannelByName { connection, .. } => *connection,
    };
    if connection == 98 {
        // Slower than the second a plugin waits for an answer (FR-19.55).
        std::thread::sleep(Duration::from_millis(1300));
    }
    if connection != 1 {
        return A::Error(ApiError::ConnectionNotFound);
    }
    match request {
        Q::IsConnectionSynchronized { .. } => A::Bool(true),
        Q::GetLocalUserId { .. } => A::User(2),
        Q::GetUserName { user: 1, .. } => A::Text("Alice".into()),
        Q::GetChannelName { channel: 5, .. } => A::Text("Lobby".into()),
        Q::GetAllUsers { .. } => A::Users(vec![1, 2]),
        Q::GetAllChannels { .. } => A::Channels(vec![0, 5]),
        Q::GetChannelOfUser { user: 2, .. } => A::Channel(5),
        Q::GetUsersInChannel { channel: 5, .. } => A::Users(vec![1, 2]),
        Q::GetUsersInChannel { channel: 0, .. } => A::Users(Vec::new()),
        Q::IsUserLocallyMuted { user: 2, .. } => A::Bool(true),
        Q::GetUserHash { user: 1, .. } => A::Text("hash-of-1".into()),
        Q::GetServerHash { .. } => A::Text("server-hash".into()),
        Q::GetUserComment { user: 1, .. } => A::Text("Grüße <b>comment</b>".into()),
        Q::GetChannelDescription { .. } => A::Error(ApiError::UnsynchronizedBlob),
        Q::FindUserByName { name, .. } if name == "Bob" => A::User(2),
        Q::FindChannelByName { .. } => A::Error(ApiError::ChannelNotFound),
        Q::GetUserName { .. }
        | Q::GetChannelOfUser { .. }
        | Q::IsUserLocallyMuted { .. }
        | Q::GetUserHash { .. }
        | Q::GetUserComment { .. }
        | Q::FindUserByName { .. } => A::Error(ApiError::UserNotFound),
        Q::GetChannelName { .. } | Q::GetUsersInChannel { .. } => {
            A::Error(ApiError::ChannelNotFound)
        }
        _ => A::Error(ApiError::Internal),
    }
}

/// Whether `request` is one of phase B.
fn is_phase_b(request: &ApiRequest) -> bool {
    use ApiRequest as Q;
    matches!(
        request,
        Q::RequestLocalUserTransmissionMode { .. }
            | Q::RequestUserMove { .. }
            | Q::RequestMicrophoneActivationOverwrite { .. }
            | Q::RequestLocalMute { .. }
            | Q::RequestLocalUserMute { .. }
            | Q::RequestLocalUserDeaf { .. }
            | Q::RequestSetLocalUserComment { .. }
            | Q::GetMumbleSetting { .. }
            | Q::SetMumbleSetting { .. }
            | Q::SendData { .. }
            | Q::PlaySample { .. }
    )
}

impl PluginHandler for Recorder {
    fn started(&self, info: &PluginInfo) {
        self.note(Note::Started(info.clone()));
    }

    fn api_request(&self, request: ApiRequest) -> ApiResponse {
        if !is_phase_b(&request) {
            return answer(request);
        }
        self.requests
            .lock()
            .expect("the requests")
            .push(request.clone());
        if self.allow {
            act(&request)
        } else {
            ApiResponse::Error(ApiError::Generic)
        }
    }

    fn log(&self, line: &str) {
        self.note(Note::Log(line.to_owned()));
    }

    fn exited(&self, outcome: &Outcome) {
        self.note(Note::Exited(outcome.clone()));
    }
}

/// Short waits, for the tests that wait for the watchdog.
fn quick() -> Timings {
    Timings {
        call_timeout: Duration::from_millis(800),
        silence_timeout: Duration::from_millis(800),
        ping_interval: Duration::from_millis(50),
        stop_grace: Duration::from_millis(300),
    }
}

/// A plugin under test: the process, what its handler was told, and its result file.
struct Run {
    process: PluginProcess,
    notes: Receiver<Note>,
    requests: Arc<Mutex<Vec<ApiRequest>>>,
    logs: Vec<String>,
    result: PathBuf,
    _dir: tempfile::TempDir,
}

impl Run {
    fn start(helper: &Path, env: &[(&str, &str)], timings: Timings) -> Self {
        Self::start_with(helper, env, timings, None)
    }

    fn start_with(
        helper: &Path,
        env: &[(&str, &str)],
        timings: Timings,
        sandbox: Option<SandboxRequest>,
    ) -> Self {
        let dir = tempfile::tempdir().expect("a folder for the result file");
        let result = dir.path().join("result.txt");
        let mut config = HelperConfig::new(helper.to_owned(), fixtures().plugin.clone(), 42);
        config.timings = timings;
        config.sandbox = sandbox;
        config.extra_env = env
            .iter()
            .map(|(name, value)| (OsString::from(name), OsString::from(value)))
            .collect();
        config.extra_env.push((
            "MUMCORD_TEST_MUMBLE_PLUGIN_RESULT".into(),
            result.clone().into(),
        ));
        // A measured run (cargo llvm-cov) also counts what the helper process executes, unless
        // the caller already chose where its counters go.
        if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE")
            && !env.iter().any(|(name, _)| *name == "LLVM_PROFILE_FILE")
        {
            config.extra_env.push(("LLVM_PROFILE_FILE".into(), profile));
        }
        let (notes_in, notes) = mpsc::channel();
        let recorder = Recorder {
            // Every mode but "normal" stands for a plugin whose switches are on.
            allow: !env.contains(&("MUMCORD_TEST_MUMBLE_PLUGIN_MODE", "normal")),
            ..Recorder::new(notes_in)
        };
        let requests = Arc::clone(&recorder.requests);
        let process = PluginProcess::start(config, Arc::new(recorder)).expect("start the helper");
        Self {
            process,
            notes,
            requests,
            logs: Vec::new(),
            result,
            _dir: dir,
        }
    }

    /// The test plugin in `mode` in the real helper.
    fn plugin(mode: &str, timings: Timings) -> Self {
        let env = [("MUMCORD_TEST_MUMBLE_PLUGIN_MODE", mode)];
        Self::start(Path::new(HELPER), &env, timings)
    }

    /// The helper that misbehaves in `mode`.
    fn hostile(mode: &str, timings: Timings) -> Self {
        let mut env = vec![("MUMCORD_TEST_HOSTILE_MODE", mode)];
        // The supervisor kills a hostile helper whenever it misbehaves, also while it writes its
        // coverage counters on the way out; a half-written file would break the merge of the
        // whole measured run. The test program itself is not what is measured, so they go nowhere.
        if std::env::var_os("LLVM_PROFILE_FILE").is_some() {
            env.push(("LLVM_PROFILE_FILE", "/dev/null"));
        }
        Self::start(&fixtures().hostile_helper, &env, timings)
    }

    /// The next start or end the handler is told about; log lines are collected on the way.
    fn next(&mut self) -> Note {
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.notes.recv_timeout(left) {
                Ok(Note::Log(line)) => self.logs.push(line),
                Ok(note) => return note,
                Err(_) => panic!("the supervisor reported nothing within {WAIT:?}"),
            }
        }
    }

    fn started(&mut self) -> PluginInfo {
        match self.next() {
            Note::Started(info) => info,
            note => panic!("expected the start, got {note:?}"),
        }
    }

    /// How the helper ended; checks that the process is really gone.
    fn exited(&mut self) -> Outcome {
        let outcome = match self.next() {
            Note::Exited(outcome) => outcome,
            note => panic!("expected the end, got {note:?}"),
        };
        assert_eq!(self.process.outcome().as_ref(), Some(&outcome));
        assert!(
            !Path::new(&format!("/proc/{}", self.process.pid())).exists(),
            "the helper process is still there"
        );
        assert!(
            !self
                .process
                .send_event(PluginEvent::ServerConnected { connection: 1 })
        );
        outcome
    }

    /// Hands `call` to the plugin and waits for what it returned.
    fn call(&self, call: PluginCall) -> Option<CallResult> {
        self.process
            .call_with_result(call)
            .expect("the plugin runs")
            .recv_timeout(WAIT)
            .expect("the plugin returned from the call")
    }

    /// The phase B calls that reached the handler so far.
    fn requests(&self) -> Vec<ApiRequest> {
        self.requests.lock().expect("the requests").clone()
    }

    /// The lines the plugin wrote that start with `prefix`.
    fn lines_starting(&self, prefix: &str) -> Vec<String> {
        self.lines()
            .into_iter()
            .filter(|line| line.starts_with(prefix))
            .collect()
    }

    fn lines(&self) -> Vec<String> {
        std::fs::read_to_string(&self.result)
            .unwrap_or_default()
            .lines()
            .map(|line| line.trim_end().to_owned())
            .collect()
    }

    /// Waits until the plugin wrote `line` to its result file.
    fn wait_for_line(&self, line: &str) {
        let deadline = Instant::now() + WAIT;
        while !self.lines().iter().any(|l| l == line) {
            assert!(
                Instant::now() < deadline,
                "the plugin never wrote {line:?}: {:#?}",
                self.lines()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

const ALL_EVENTS: [PluginEvent; 11] = [
    PluginEvent::ServerConnected { connection: 1 },
    PluginEvent::ChannelAdded {
        connection: 1,
        channel: 5,
    },
    PluginEvent::UserAdded {
        connection: 1,
        user: 2,
    },
    PluginEvent::ServerSynchronized { connection: 1 },
    PluginEvent::ChannelEntered {
        connection: 1,
        user: 2,
        previous_channel: None,
        new_channel: 5,
    },
    PluginEvent::ChannelEntered {
        connection: 1,
        user: 1,
        previous_channel: Some(0),
        new_channel: 5,
    },
    PluginEvent::ChannelExited {
        connection: 1,
        user: 1,
        channel: 0,
    },
    PluginEvent::UserTalkingStateChanged {
        connection: 1,
        user: 1,
        state: TalkingState::Shouting,
    },
    PluginEvent::UserRemoved {
        connection: 1,
        user: 1,
    },
    PluginEvent::ChannelRenamed {
        connection: 1,
        channel: 5,
    },
    PluginEvent::ChannelRemoved {
        connection: 1,
        channel: 5,
    },
];

/// AC "start, events, API, stop": the whole life of a well-behaved plugin.
#[test]
fn a_plugin_starts_sees_every_event_in_order_gets_api_answers_and_stops() {
    let mut run = Run::plugin("normal", Timings::default());
    let info = run.started();
    assert_eq!(
        info,
        PluginInfo {
            api_version: abi::API_VERSION_1_2.into(),
            name: "Mumcord Test Plugin".into(),
            version: Some(WireVersion {
                major: 1,
                minor: 2,
                patch: 3
            }),
            author: Some("Mumcord tests".into()),
            description: Some("Records what the host does".into()),
            features: abi::FEATURE_POSITIONAL | abi::FEATURE_AUDIO,
            sandbox: None,
        }
    );
    assert_eq!(run.process.info(), Some(info));

    for event in ALL_EVENTS {
        assert!(run.process.send_event(event));
    }
    assert!(
        run.process
            .send_event(PluginEvent::ServerDisconnected { connection: 1 })
    );
    assert!(run.process.deactivate_features(abi::FEATURE_AUDIO));
    // The API call from the plugin's own thread is answered once the main thread is free.
    run.wait_for_line("thread isLocalUserMuted 0 false");
    run.process.stop();
    assert_eq!(run.exited(), Outcome::Stopped);

    let lines = run.lines();
    let ordered: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .filter(|line| !line.starts_with("thread "))
        .collect();
    let expected = [
        // FR-19.27: upstream's start order; FR-19.28: gated features are switched off.
        "call setMumbleInfo 1.5.0 1.2.0 1.0.0",
        "call getAPIVersion",
        "call registerAPIFunctions",
        "call init 42",
        "call getFeatures",
        "call releaseResource",
        "call deactivateFeatures 3",
        "event onServerConnected 1",
        "event onChannelAdded 1 5",
        "event onUserAdded 1 2",
        "event onServerSynchronized 1",
        // FR-19.32: the 21 functions of phase A.
        "api getActiveServerConnection 0 1",
        "api isConnectionSynchronized 0 true",
        "api getLocalUserID 0 2",
        "api getUserName 0 Alice freed=0",
        "api getChannelName 0 Lobby freed=0",
        "api getAllUsers 0 [1,2] freed=0",
        "api getAllChannels 0 [0,5] freed=0",
        "api getChannelOfUser 0 5",
        "api getUsersInChannel 0 [1,2] freed=0",
        "api getUsersInChannel:empty 0 [] freed=0",
        "api getLocalUserTransmissionMode 0 2",
        "api isUserLocallyMuted 0 true",
        "api isLocalUserMuted 0 false",
        "api isLocalUserDeafened 0 true",
        "api getUserHash 0 hash-of-1 freed=0",
        "api getServerHash 0 server-hash freed=0",
        "api getUserComment 0 Grüße <b>comment</b> freed=0",
        "api getChannelDescription 13 -",
        "api findUserByName 0 2",
        "api findChannelByName 4 -",
        "api log 0",
        "api freeMemory:unknown 1 -",
        "api wrongPluginID 9 -",
        "api getLocalUserID:unknown 5 -",
        // FR-19.55: no answer within a second is MUMBLE_EC_API_REQUEST_TIMEOUT; the late
        // answer is not mistaken for the answer to the next call (the thread's, below).
        "api getLocalUserID:slow 19 -",
        // FR-19.33: later phases answer with an error and write nothing.
        "api requestLocalUserMute -1 -",
        "api requestUserMove -1 -",
        "api getMumbleSetting_int -1 -",
        "api sendData -1 -",
        "api playSample -1 -",
        // The plugin keeps running after those errors.
        "event onChannelEntered 1 2 -1 5",
        "event onChannelEntered 1 1 0 5",
        "event onChannelExited 1 1 0",
        "event onUserTalkingStateChanged 1 1 3",
        "event onUserRemoved 1 1",
        "event onChannelRenamed 1 5",
        "event onChannelRemoved 1 5",
        "event onServerDisconnected 1",
        "call deactivateFeatures 2",
        "call shutdown",
    ];
    assert_eq!(ordered, expected, "{lines:#?}");
    assert_eq!(run.logs, ["hello from the test plugin"]);
}

/// FR-19.54: a crashing plugin ends its own helper and nothing else.
#[test]
fn a_crash_ends_only_that_plugin() {
    let mut other = Run::plugin("normal", Timings::default());
    let mut crashing = Run::plugin("crash", Timings::default());
    other.started();
    crashing.started();

    // The test plugin crashes on a join, not on the people announced while connecting.
    assert!(crashing.process.send_event(PluginEvent::UserAdded {
        connection: 1,
        user: 1
    }));
    assert!(
        crashing
            .process
            .send_event(PluginEvent::ServerSynchronized { connection: 1 })
    );
    assert!(crashing.process.send_event(PluginEvent::UserAdded {
        connection: 1,
        user: 2
    }));
    assert_eq!(crashing.exited(), Outcome::Crashed);
    assert!(
        crashing
            .lines()
            .contains(&"event onUserAdded 1 1".to_owned())
    );
    assert!(
        crashing
            .lines()
            .contains(&"event onUserAdded 1 2".to_owned())
    );

    assert_eq!(other.process.outcome(), None);
    assert!(other.process.send_event(PluginEvent::UserAdded {
        connection: 1,
        user: 2
    }));
    other.wait_for_line("event onUserAdded 1 2");
    other.process.stop();
    assert_eq!(other.exited(), Outcome::Stopped);
}

/// FR-19.55: a plugin call that does not return ends the helper as "not responding".
#[test]
fn a_hanging_plugin_call_is_ended_by_the_watchdog() {
    let mut run = Run::plugin("hang", quick());
    run.started();
    let sent = Instant::now();
    assert!(run.process.send_event(PluginEvent::ChannelEntered {
        connection: 1,
        user: 2,
        previous_channel: None,
        new_channel: 5,
    }));
    assert_eq!(run.exited(), Outcome::NotResponding);
    assert!(sent.elapsed() >= quick().call_timeout);
    assert!(sent.elapsed() < Duration::from_secs(10));
}

/// A plugin that is idle is left alone, however long: only calls and silence count.
#[test]
fn an_idle_plugin_is_not_taken_for_hanging() {
    let mut run = Run::plugin("normal", quick());
    run.started();
    std::thread::sleep(quick().call_timeout * 3);
    assert_eq!(run.process.outcome(), None);
    assert!(
        run.process
            .send_event(PluginEvent::ServerConnected { connection: 1 })
    );
    run.wait_for_line("event onServerConnected 1");
    run.process.stop();
    assert_eq!(run.exited(), Outcome::Stopped);
}

#[test]
fn a_failing_init_is_reported_and_the_plugin_never_runs() {
    let mut run = Run::plugin("init_fails", Timings::default());
    assert_eq!(
        run.exited(),
        Outcome::InitFailed {
            code: abi::EC_GENERIC_ERROR
        }
    );
    assert_eq!(run.process.info(), None);
    let lines = run.lines();
    assert!(lines.contains(&"call init 42".to_owned()));
    assert!(!lines.contains(&"call shutdown".to_owned()));
}

/// FR-19.25: another major interface version is "Incompatible" and never initialised.
#[test]
fn a_plugin_of_interface_2_is_incompatible_and_never_initialised() {
    let mut run = Run::plugin("api2", Timings::default());
    assert_eq!(
        run.exited(),
        Outcome::Incompatible {
            api_version: WireVersion {
                major: 2,
                minor: 0,
                patch: 0
            }
        }
    );
    assert_eq!(
        run.lines(),
        ["call setMumbleInfo 1.5.0 1.2.0 1.0.0", "call getAPIVersion"]
    );
}

#[test]
fn a_file_that_is_no_plugin_cannot_be_loaded() {
    let dir = tempfile::tempdir().expect("a folder");
    let library = dir.path().join("not-a-library.so");
    std::fs::write(&library, b"just text").expect("write the file");
    let (notes_in, notes) = mpsc::channel();
    let config = HelperConfig::new(HELPER.into(), library, 1);
    let process =
        PluginProcess::start(config, Arc::new(Recorder::new(notes_in))).expect("start the helper");
    match notes.recv_timeout(WAIT) {
        Ok(Note::Exited(Outcome::CannotLoad { detail })) => assert!(!detail.is_empty()),
        other => panic!("expected \"cannot load\", got {other:?}"),
    }
    drop(process);
}

/// FR-19.22: what a plugin says about itself is plain, capped text.
#[test]
fn a_reported_name_with_html_stays_capped_plain_text() {
    let mut run = Run::plugin("html_name", Timings::default());
    let info = run.started();
    assert!(
        info.name
            .starts_with("<img src=x onerror=alert(1)><b>Evil</b> <a href=")
    );
    assert_eq!(info.name.chars().count(), MAX_NAME_CHARS);
    drop(run);
}

/// FR-19.37: a plugin that floods the log is cut down to ten lines a second and keeps
/// working.
#[test]
fn a_log_flood_is_rate_limited() {
    let mut run = Run::plugin("log_flood", Timings::default());
    run.started();
    let flooded = Instant::now();
    assert!(
        run.process
            .send_event(PluginEvent::ServerConnected { connection: 1 })
    );
    run.wait_for_line("flood done");
    run.process.stop();
    assert_eq!(run.exited(), Outcome::Stopped);
    let seconds = flooded.elapsed().as_secs() + 1;
    let passed = run.logs.len() as u64;
    assert!(
        (10..=10 * (seconds + 1)).contains(&passed),
        "{passed} lines"
    );
    assert_eq!(passed + run.process.dropped_log_lines(), 1000);
    assert!(run.lines().contains(&"call shutdown".to_owned()));
}

/// FR-19.55a: the helper inherits its channel and nothing else, and its environment is the
/// allow-list.
#[test]
fn the_helper_inherits_nothing_but_its_channel() {
    // A descriptor that every program started from here would inherit.
    let leak = tempfile::tempfile().expect("a file");
    // SAFETY: fcntl on a descriptor this test owns.
    assert_eq!(
        unsafe { libc::fcntl(leak.as_raw_fd(), libc::F_SETFD, 0) },
        0
    );

    let mut run = Run::plugin("normal", Timings::default());
    run.started();
    let pid = run.process.pid();
    let mut open: Vec<(u32, String)> = std::fs::read_dir(format!("/proc/{pid}/fd"))
        .expect("the helper's descriptors")
        .map(|entry| {
            let entry = entry.expect("a descriptor");
            let number = entry
                .file_name()
                .to_string_lossy()
                .parse()
                .expect("a number");
            let target = std::fs::read_link(entry.path()).unwrap_or_default();
            (number, target.to_string_lossy().into_owned())
        })
        .collect();
    open.sort();
    // Standard input and output lead nowhere; the rest is the channel (one descriptor per
    // direction) and the socket open files arrive through. The file opened above would show
    // up here with its path.
    assert!((5..=6).contains(&open.len()), "{open:?}");
    for (number, target) in &open {
        if *number <= 2 {
            assert_eq!(target, "/dev/null", "{open:?}");
        } else {
            assert!(target.starts_with("socket:"), "{open:?}");
        }
    }

    let environment = std::fs::read(format!("/proc/{pid}/environ")).expect("the environment");
    let environment = String::from_utf8_lossy(&environment);
    let names: Vec<&str> = environment
        .split('\0')
        .filter_map(|entry| entry.split_once('=').map(|(name, _)| name))
        .collect();
    // The test itself runs with dozens of CARGO_* variables; none of them may get through.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    assert!(names.contains(&"MUMCORD_TEST_MUMBLE_PLUGIN_MODE"));
    assert!(
        !names.iter().any(|name| name.starts_with("CARGO")),
        "{names:?}"
    );
    let allowed = helper_env(&[]);
    for name in names {
        assert!(
            name.starts_with("MUMCORD_TEST_")
                || name == "LLVM_PROFILE_FILE"
                || allowed.iter().any(|(n, _)| n.to_str() == Some(name)),
            "{name} reached the helper"
        );
    }
    run.process.stop();
    assert_eq!(run.exited(), Outcome::Stopped);
}

/// A helper never outlives Mumcord: when its channel closes it exits, even while a plugin
/// call hangs. Nothing ends the process here but itself.
#[test]
fn the_helper_exits_when_its_channel_closes_even_while_a_plugin_call_hangs() {
    let dir = tempfile::tempdir().expect("a folder");
    let result = dir.path().join("result.txt");
    let env = helper_env(&[
        ("MUMCORD_TEST_MUMBLE_PLUGIN_MODE".into(), "hang".into()),
        (
            "MUMCORD_TEST_MUMBLE_PLUGIN_RESULT".into(),
            result.clone().into(),
        ),
    ]);
    let (mut child, mut channel) = spawn_helper(Path::new(HELPER), &env).expect("the helper");
    let start = HostMessage::Start {
        protocol: PROTOCOL_VERSION,
        library: fixtures().plugin.clone(),
        plugin_id: 7,
        deactivate_features: 0,
        sandbox: None,
    };
    write_frame(&mut channel.writer, &start).expect("send the start");
    let ready: HelperMessage =
        read_frame(&mut channel.reader, MAX_HELPER_FRAME).expect("the helper's answer");
    assert!(matches!(ready, HelperMessage::Ready { .. }), "{ready:?}");
    let call = HostMessage::Call {
        seq: 1,
        call: PluginCall::Event(PluginEvent::ChannelEntered {
            connection: 1,
            user: 2,
            previous_channel: None,
            new_channel: 5,
        }),
    };
    write_frame(&mut channel.writer, &call).expect("send the event");
    let deadline = Instant::now() + WAIT;
    while !std::fs::read_to_string(&result)
        .unwrap_or_default()
        .contains("event onChannelEntered")
    {
        assert!(Instant::now() < deadline, "the plugin never got the event");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(child.try_wait().expect("look at the helper"), None);

    drop(channel);
    let deadline = Instant::now() + WAIT;
    let ended = loop {
        if let Some(ended) = child.try_wait().expect("look at the helper") {
            break ended;
        }
        assert!(Instant::now() < deadline, "the helper outlived its channel");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(ended, "exited with code 0");
}

/// Section 8.2: whatever a helper sends, Mumcord ends that plugin cleanly: no panic, no
/// stall, and the process is gone.
#[test]
fn input_that_breaks_the_protocol_ends_only_that_plugin() {
    let mut healthy = Run::plugin("normal", Timings::default());
    healthy.started();

    for mode in ["garbage", "malformed", "oversized"] {
        let mut run = Run::hostile(mode, Timings::default());
        let outcome = run.exited();
        assert!(
            matches!(outcome, Outcome::ProtocolError { .. }),
            "{mode}: {outcome:?}"
        );
    }
    for mode in ["unknown_done", "ready_twice"] {
        let mut run = Run::hostile(mode, Timings::default());
        run.started();
        let outcome = run.exited();
        assert!(
            matches!(outcome, Outcome::ProtocolError { .. }),
            "{mode}: {outcome:?}"
        );
    }
    // A helper that ends in the middle of a message has crashed.
    assert_eq!(
        Run::hostile("truncated", Timings::default()).exited(),
        Outcome::Crashed
    );
    // One that stops in the middle of a message, or never says a word, is not responding.
    for mode in ["truncated_silent", "silent"] {
        let started = Instant::now();
        let outcome = Run::hostile(mode, quick()).exited();
        assert_eq!(outcome, Outcome::NotResponding, "{mode}");
        assert!(started.elapsed() < Duration::from_secs(10), "{mode}");
    }

    assert!(
        healthy
            .process
            .send_event(PluginEvent::ServerConnected { connection: 1 })
    );
    healthy.wait_for_line("event onServerConnected 1");
    healthy.process.stop();
    assert_eq!(healthy.exited(), Outcome::Stopped);
}

/// A helper that floods with valid messages is held back, not buffered: Mumcord stays
/// responsive and can still stop it.
#[test]
fn a_flood_of_log_lines_from_a_hostile_helper_is_held_back() {
    let timings = Timings {
        stop_grace: Duration::from_millis(300),
        ..Timings::default()
    };
    let mut run = Run::hostile("log_flood", timings);
    let flooded = Instant::now();
    run.started();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(run.process.outcome(), None);
    // It ignores the request to shut down, so it is ended after the grace period.
    let asked = Instant::now();
    run.process.stop();
    assert_eq!(run.exited(), Outcome::Stopped);
    assert!(asked.elapsed() < Duration::from_secs(5));
    let most = 10 * (flooded.elapsed().as_secs() + 2);
    assert!(run.logs.len() as u64 <= most, "{} lines", run.logs.len());
    assert!(
        run.logs
            .iter()
            .all(|line| line.chars().count() == MAX_LOG_LINE_CHARS)
    );
    assert!(run.process.dropped_log_lines() > 0);
}

/// A helper that asks without ever reading the answers fills its queue and is ended; the
/// answers do not pile up in Mumcord.
#[test]
fn a_flood_of_requests_from_a_helper_that_never_reads_ends_it() {
    let timings = Timings {
        call_timeout: Duration::from_secs(60),
        ..Timings::default()
    };
    let started = Instant::now();
    let mut run = Run::hostile("request_flood", timings);
    assert_eq!(run.exited(), Outcome::NotResponding);
    assert!(started.elapsed() < Duration::from_secs(30));
}

/// Phase B (FR-19.38, FR-19.39, FR-19.42): every "Act for me", settings and sample function
/// reaches Mumcord as the right request and returns Mumcord's code; what the helper can
/// check alone never reaches Mumcord; output arguments stay untouched on error (FR-19.33).
#[test]
fn actions_settings_and_samples_reach_mumcord_and_return_its_codes() {
    let env = [
        ("MUMCORD_TEST_MUMBLE_PLUGIN_MODE", "actions"),
        ("MUMCORD_TEST_MUMBLE_PLUGIN_SAMPLE", "/sample.ogg"),
    ];
    let mut run = Run::start(Path::new(HELPER), &env, Timings::default());
    run.started();
    assert!(
        run.process
            .send_event(PluginEvent::ServerSynchronized { connection: 1 })
    );
    run.wait_for_line("api playSample:null -1 -");

    let mut expected: Vec<String> = [
        "api requestLocalUserTransmissionMode 0",
        // Upstream's code for a mode that does not exist, answered by the helper.
        "api requestLocalUserTransmissionMode:unknown 6 -",
        "api requestUserMove 0",
        "api requestUserMove:nowhere 4 -",
        "api requestMicrophoneActivationOverwrite 0",
        "api requestLocalMute 0",
        "api requestLocalMute:self 10 -",
        "api requestLocalUserMute 0",
        "api requestLocalUserDeaf 0",
        "api requestSetLocalUserComment 0",
        "api requestSetLocalUserComment:null -1 -",
    ]
    .map(String::from)
    .to_vec();
    expected.extend([
        "api getMumbleSetting_int:0 0 250".to_owned(),
        "api getMumbleSetting_double:0 15 -".to_owned(),
    ]);
    for key in 1..=6 {
        expected.push(format!("api getMumbleSetting_int:{key} 15 -"));
        expected.push(format!(
            "api getMumbleSetting_double:{key} 0 {}",
            f64::from(key) / 4.0
        ));
    }
    expected.extend(
        [
            "api getMumbleSetting_bool:0 15 -",
            "api getMumbleSetting_string:0 15 -",
            "api getMumbleSetting_int:99 14 -",
            "api setMumbleSetting_int:0 0",
            "api setMumbleSetting_double:1 0",
            // NaN cannot travel; the helper refuses it.
            "api setMumbleSetting_double:nan -1 -",
            "api setMumbleSetting_bool:0 15 -",
            "api setMumbleSetting_string:0 15 -",
            "api setMumbleSetting_double:4 0",
            "api setMumbleSetting_int:99 14 -",
            "api playSample 0",
            "api playSample:null -1 -",
        ]
        .map(String::from),
    );
    assert_eq!(run.lines_starting("api "), expected);

    use ApiRequest as Q;
    let mut requests = vec![
        Q::RequestLocalUserTransmissionMode {
            mode: TransmissionMode::VoiceActivation,
        },
        Q::RequestUserMove {
            connection: 1,
            user: 1,
            channel: 5,
            password: Some("secret".into()),
        },
        Q::RequestUserMove {
            connection: 1,
            user: 1,
            channel: 77,
            password: None,
        },
        Q::RequestMicrophoneActivationOverwrite { activate: true },
        Q::RequestLocalMute {
            connection: 1,
            user: 1,
            muted: true,
        },
        Q::RequestLocalMute {
            connection: 1,
            user: 2,
            muted: true,
        },
        Q::RequestLocalUserMute { muted: true },
        Q::RequestLocalUserDeaf { deafened: false },
        Q::RequestSetLocalUserComment {
            connection: 1,
            comment: "<b>from the plugin</b>".into(),
        },
    ];
    for key in 0..=6 {
        for kind in [SettingKind::Int, SettingKind::Double] {
            requests.push(Q::GetMumbleSetting { key, kind });
        }
    }
    let set = |key, value| Q::SetMumbleSetting { key, value };
    requests.extend([
        Q::GetMumbleSetting {
            key: 0,
            kind: SettingKind::Bool,
        },
        Q::GetMumbleSetting {
            key: 0,
            kind: SettingKind::String,
        },
        Q::GetMumbleSetting {
            key: 99,
            kind: SettingKind::Int,
        },
        set(0, SettingValue::Int(300)),
        set(1, SettingValue::Double(0.25)),
        set(0, SettingValue::Bool(true)),
        set(0, SettingValue::Text("x".into())),
        set(4, SettingValue::Double(40.0)),
        set(99, SettingValue::Int(1)),
        Q::PlaySample {
            path: "/sample.ogg".into(),
            volume: 0.5,
        },
    ]);
    assert_eq!(run.requests(), requests);
    run.process.stop();
    assert_eq!(run.exited(), Outcome::Stopped);
}

/// Phase B (FR-19.40, FR-19.41): plugin messages go to Mumcord, which decides; the caps of
/// upstream are answered by the helper alone; received data reaches the plugin and its
/// "handled" comes back.
#[test]
fn plugin_messages_travel_both_ways() {
    let mut run = Run::plugin("messages", Timings::default());
    run.started();
    assert!(
        run.process
            .send_event(PluginEvent::ServerSynchronized { connection: 1 })
    );
    let flood = format!("api sendData:flood {}", vec!["0"; 20].join(","));
    run.wait_for_line(&flood);
    assert_eq!(
        run.lines_starting("api "),
        [
            "api sendData 0",
            // Mumcord refuses its own ids, in any case.
            "api sendData:mumcord -1 -",
            "api sendData:MUMCORD -1 -",
            "api sendData:oversized 17 -",
            "api sendData:longID 18 -",
            flood.as_str(),
        ]
    );
    let data = |data: &[u8], data_id: &str| ApiRequest::SendData {
        connection: 1,
        users: vec![1, 2],
        data: data.to_vec(),
        data_id: data_id.into(),
    };
    let mut requests = vec![
        data(b"hello", "test.chat"),
        data(b"hello", "mumcord.hello"),
        data(b"6", "MUMCORD.p.dice"),
    ];
    requests.extend((0..20).map(|i| data(i.to_string().as_bytes(), "test.flood")));
    assert_eq!(run.requests(), requests);

    let received = |data_id: &str| PluginCall::ReceiveData {
        connection: 1,
        sender: 1,
        data: b"pong".to_vec(),
        data_id: data_id.into(),
    };
    assert_eq!(
        run.call(received("test.chat")),
        Some(CallResult::Handled(true))
    );
    assert_eq!(
        run.call(received("other.game")),
        Some(CallResult::Handled(false))
    );
    let lines = run.lines_starting("event onReceiveData");
    assert_eq!(
        lines,
        [
            "event onReceiveData 1 1 test.chat pong",
            "event onReceiveData 1 1 other.game pong"
        ]
    );
    run.process.stop();
    assert_eq!(run.exited(), Outcome::Stopped);
}

/// Phase B (FR-19.43): key events reach the plugin in order.
#[test]
fn key_events_reach_the_plugin() {
    let mut run = Run::plugin("normal", Timings::default());
    run.started();
    let key = |code, pressed| PluginCall::KeyEvent { code, pressed };
    let first = run.process.call_with_result(key(65, true)).expect("runs");
    assert_eq!(run.call(key(65, false)), None);
    assert_eq!(first.try_recv(), Ok(None));
    assert_eq!(
        run.lines_starting("event onKeyEvent"),
        ["event onKeyEvent 65 true", "event onKeyEvent 65 false"]
    );
    run.process.stop();
    assert_eq!(run.exited(), Outcome::Stopped);
}

/// Phase B (FR-19.44): the positional functions with the context prefix; a plugin not in
/// positional mode finds nothing.
#[test]
fn positional_data_is_read_from_the_plugin() {
    let programs = |names: &[&str]| PluginCall::InitPositional {
        programs: names
            .iter()
            .enumerate()
            .map(|(pid, name)| ((*name).to_owned(), pid as u64 + 100))
            .collect(),
    };
    let mut run = Run::plugin("positional", Timings::default());
    run.started();
    assert_eq!(
        run.call(programs(&["bash"])),
        Some(CallResult::PositionalInit {
            code: abi::PDEC_ERROR_TEMP,
            context_prefix: None
        })
    );
    assert_eq!(
        run.call(programs(&["bash", "mumcord-test-game"])),
        Some(CallResult::PositionalInit {
            code: abi::PDEC_OK,
            context_prefix: Some("mumcord-test:".into())
        })
    );
    assert_eq!(
        run.call(PluginCall::FetchPositional),
        Some(CallResult::Positional(Some(PositionalData {
            avatar_pos: [1.0, 2.0, 3.0],
            avatar_dir: [0.0, 0.0, 1.0],
            avatar_axis: [0.0, 1.0, 0.0],
            camera_pos: [1.0, 3.5, 2.0],
            camera_dir: [1.0, 0.0, 0.0],
            camera_axis: [0.0, 1.0, 0.0],
            context: "test-context".into(),
            identity: "tester".into(),
        })))
    );
    assert_eq!(run.call(PluginCall::ShutdownPositional), None);
    let lines = run.lines();
    let tail = &lines[lines.len() - 5..];
    assert_eq!(
        tail,
        [
            "call initPositionalData 1",
            "call initPositionalData 0",
            "call getPositionalDataContextPrefix",
            // The prefix was handed back to the plugin.
            "call releaseResource",
            "call shutdownPositionalData",
        ]
    );
    run.process.stop();
    assert_eq!(run.exited(), Outcome::Stopped);

    let mut other = Run::plugin("normal", Timings::default());
    other.started();
    assert_eq!(
        other.call(programs(&["mumcord-test-game"])),
        Some(CallResult::PositionalInit {
            code: abi::PDEC_ERROR_PERM,
            context_prefix: None
        })
    );
    assert_eq!(
        other.call(PluginCall::FetchPositional),
        Some(CallResult::Positional(None))
    );
    other.process.stop();
    assert_eq!(other.exited(), Outcome::Stopped);
}

/// Phase B (FR-19.56): the update notice with its address, which is handed back to the
/// plugin.
#[test]
fn an_update_notice_is_read_from_the_plugin() {
    let mut run = Run::plugin("update", Timings::default());
    run.started();
    assert_eq!(
        run.call(PluginCall::CheckUpdate),
        Some(CallResult::Update {
            available: true,
            url: Some("https://example.invalid/plugin-update".into())
        })
    );
    let lines = run.lines();
    assert_eq!(
        &lines[lines.len() - 3..],
        [
            "call hasUpdate",
            "call getUpdateDownloadURL",
            "call releaseResource"
        ]
    );
    run.process.stop();
    assert_eq!(run.exited(), Outcome::Stopped);

    let mut other = Run::plugin("normal", Timings::default());
    other.started();
    assert_eq!(
        other.call(PluginCall::CheckUpdate),
        Some(CallResult::Update {
            available: false,
            url: None
        })
    );
    assert!(
        !other
            .lines()
            .contains(&"call getUpdateDownloadURL".to_owned())
    );
    other.process.stop();
    assert_eq!(other.exited(), Outcome::Stopped);
}

/// Section 8.2 for results: a result that does not fit its call, a missing one, one for a
/// call that was never made, one too big for a frame, coordinates that are no numbers and
/// requests beyond what a helper may send all end that plugin; whoever waits for the result
/// is let go.
#[test]
fn results_and_requests_that_break_the_protocol_end_only_that_plugin() {
    let mut healthy = Run::plugin("normal", Timings::default());
    healthy.started();

    let receive = PluginCall::ReceiveData {
        connection: 1,
        sender: 1,
        data: Vec::new(),
        data_id: "x".into(),
    };
    let cases = [
        ("wrong_kind", receive.clone()),
        (
            "wrong_kind",
            PluginCall::KeyEvent {
                code: 1,
                pressed: true,
            },
        ),
        ("missing_result", PluginCall::CheckUpdate),
        ("huge_result", PluginCall::CheckUpdate),
        ("non_finite", PluginCall::FetchPositional),
        ("bad_code", PluginCall::InitPositional { programs: vec![] }),
    ];
    for (mode, call) in cases {
        let mut run = Run::hostile(mode, Timings::default());
        run.started();
        let result = run.process.call_with_result(call).expect("runs");
        let outcome = run.exited();
        assert!(
            matches!(outcome, Outcome::ProtocolError { .. }),
            "{mode}: {outcome:?}"
        );
        assert_eq!(
            result.recv_timeout(WAIT),
            Err(mpsc::RecvTimeoutError::Disconnected),
            "{mode}"
        );
    }
    for mode in ["unknown_result", "infinite_volume", "big_data"] {
        let mut run = Run::hostile(mode, Timings::default());
        run.started();
        let outcome = run.exited();
        assert!(
            matches!(outcome, Outcome::ProtocolError { .. }),
            "{mode}: {outcome:?}"
        );
    }

    assert_eq!(healthy.call(receive), Some(CallResult::Handled(false)));
    healthy.process.stop();
    assert_eq!(healthy.exited(), Outcome::Stopped);
}

/// Texts in results are capped, and the ones Mumcord shows are plain; the plugin keeps
/// running.
#[test]
fn long_texts_in_results_are_capped_and_cleaned() {
    let timings = Timings {
        stop_grace: Duration::from_millis(300),
        ..Timings::default()
    };
    let mut run = Run::hostile("long_texts", timings);
    run.started();
    let Some(CallResult::Update {
        available: true,
        url: Some(url),
    }) = run.call(PluginCall::CheckUpdate)
    else {
        panic!("expected an update notice with an address");
    };
    assert!(url.starts_with("https://example.invalid/ [31maaa"), "{url}");
    assert_eq!(url.chars().count(), MAX_UPDATE_URL_CHARS);
    assert_eq!(
        run.call(PluginCall::InitPositional { programs: vec![] }),
        Some(CallResult::PositionalInit {
            code: abi::PDEC_OK,
            context_prefix: Some("ü".repeat(128)),
        })
    );
    assert_eq!(run.process.outcome(), None);
    run.process.stop();
    assert_eq!(run.exited(), Outcome::Stopped);
}

/// Phase C: the shared audio file of a plugin, named to its helper.
struct Audio {
    hub: mumcord_mumble_plugins::audio::AudioHub,
    bridge: Arc<mumcord_mumble_plugins::audio::AudioBridge>,
    _dir: tempfile::TempDir,
}

impl Run {
    /// Starts the plugin's audio callbacks the way the engine does after "Audio access" was
    /// turned on.
    fn start_audio(&self) -> Audio {
        self.start_audio_in(tempfile::tempdir().expect("a folder for the shared file"))
    }

    fn start_audio_in(&self, dir: tempfile::TempDir) -> Audio {
        use mumcord_mumble_plugins::audio::{ALL_LANES, AudioBridge, AudioHub};
        let bridge = Arc::new(AudioBridge::create_in(dir.path()).expect("the shared file"));
        let path = bridge.path().expect("its file");
        assert_eq!(
            self.call(PluginCall::StartAudio { path, file: None }),
            Some(CallResult::Audio { lanes: ALL_LANES })
        );
        bridge.remove_file();
        bridge.activate(ALL_LANES);
        let hub = AudioHub::default();
        assert!(hub.add(bridge.clone()));
        Audio {
            hub,
            bridge,
            _dir: dir,
        }
    }
}

/// One frame of the microphone at `level`, in 16-bit steps so halving is exact.
fn mic(level: i16) -> [f32; mumcord_mumble_plugins::audio::FRAME_SAMPLES] {
    [f32::from(level) / 32768.0; mumcord_mumble_plugins::audio::FRAME_SAMPLES]
}

/// AC-19.40: without "Audio access" no audio callback runs; with it the gain mode halves the
/// microphone, one frame later, in the helper.
#[test]
fn audio_callbacks_run_only_when_asked_and_change_the_audio() {
    let mut run = Run::plugin("audio_gain", Timings::default());
    run.started();
    for event in ALL_EVENTS {
        assert!(run.process.send_event(event));
    }
    run.wait_for_line("event onChannelRemoved 1 5");
    assert!(
        run.lines_starting("audio ").is_empty(),
        "{:#?}",
        run.lines()
    );

    let audio = run.start_audio();
    let mut tap = audio.hub.input_tap();
    let mut halved = 0;
    for n in 1..40_i16 {
        let mut frame = mic(n * 64);
        tap.process(&mut frame, true);
        if frame == mic((n - 1) * 32) {
            halved += 1;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(halved >= 30, "only {halved} of 39 frames were halved");
    run.wait_for_line("audio onAudioInput 480 1 48000 true");

    let mut mix = audio.hub.mix_tap();
    for _ in 0..5 {
        let mut voice = [0.5; mumcord_mumble_plugins::audio::FRAME_SAMPLES];
        let (mut left, mut right) = (voice, voice);
        mix.begin();
        mix.source(0, 7, &mut voice);
        mix.end();
        mix.output(&mut left, &mut right);
        std::thread::sleep(Duration::from_millis(10));
    }
    run.wait_for_line("audio onAudioSourceFetched 480 1 48000 true 7");
    run.wait_for_line("audio onAudioOutputAboutToPlay 480 2 48000");

    assert_eq!(run.call(PluginCall::StopAudio), None);
    run.process.stop();
    assert_eq!(run.exited(), Outcome::Stopped);
}

/// AC-19.41: a plugin that takes 20 ms per frame never holds up the audio: every frame passes
/// unchanged and is counted as a miss.
#[test]
fn a_slow_audio_plugin_is_bypassed_and_counted() {
    let mut run = Run::plugin("audio_slow", Timings::default());
    run.started();
    let audio = run.start_audio();
    let mut tap = audio.hub.input_tap();
    let mut worst = Duration::ZERO;
    for n in 1..60_i16 {
        let mut frame = mic(n * 64);
        let started = Instant::now();
        tap.process(&mut frame, true);
        worst = worst.max(started.elapsed());
        assert_eq!(frame, mic((n - 1) * 64), "frame {n} did not pass unchanged");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(worst < Duration::from_millis(2), "a frame took {worst:?}");
    assert!(audio.bridge.stats().misses() > 50);
    run.process.stop();
    assert_eq!(run.exited(), Outcome::Stopped);
}

/// A plugin that crashes in its audio callback ends only its own helper; the audio goes on.
#[test]
fn a_crash_in_the_audio_path_ends_only_that_plugin_and_the_audio_goes_on() {
    let mut other = Run::plugin("normal", Timings::default());
    let mut crashing = Run::plugin("audio_crash", Timings::default());
    other.started();
    crashing.started();
    let audio = crashing.start_audio();
    let mut tap = audio.hub.input_tap();
    let mut frame = mic(64);
    tap.process(&mut frame, true);
    assert_eq!(crashing.exited(), Outcome::Crashed);
    for n in 2..30_i16 {
        let mut frame = mic(n * 64);
        let started = Instant::now();
        tap.process(&mut frame, true);
        assert!(started.elapsed() < Duration::from_millis(2));
        assert_eq!(frame, mic((n - 1) * 64));
    }
    assert!(audio.bridge.stats().stalled_frames() > 0);

    assert_eq!(other.process.outcome(), None);
    assert!(
        other
            .process
            .send_event(PluginEvent::ServerConnected { connection: 1 })
    );
    other.wait_for_line("event onServerConnected 1");
    other.process.stop();
    assert_eq!(other.exited(), Outcome::Stopped);
}

/// What the game stand-in holds: the test process itself, whose memory the probe reads.
static GAME_MEMORY: [u8; 16] = *b"mumcord-game-pos";

/// Runs the probe plugin (see `MODE_SANDBOX_PROBE`) with or without the sandbox and returns
/// its `probe ...` lines, how its start was reported and how many of its files were written.
fn probe(sandbox: Option<SandboxRequest>) -> (Vec<String>, PluginInfo, usize) {
    // Yama's default (ptrace_scope 1) lets only ancestors read a process; a game that allows
    // any reader stands in for "Positional data works on this computer".
    // SAFETY: changes only who may trace the test process.
    unsafe { libc::prctl(libc::PR_SET_PTRACER, libc::PR_SET_PTRACER_ANY, 0, 0, 0) };
    let outside = tempfile::tempdir().expect("a folder outside the sandbox");
    let secret = outside.path().join("secret.txt");
    std::fs::write(&secret, "secret").expect("write the secret");
    let exchange = tempfile::tempdir().expect("an exchange folder");
    std::os::unix::fs::symlink(
        outside.path().join("escaped-symlink"),
        exchange.path().join("escape"),
    )
    .expect("a link out of the exchange folder");
    let pid = std::process::id().to_string();
    let address = (GAME_MEMORY.as_ptr() as usize).to_string();
    let len = GAME_MEMORY.len().to_string();
    let env = [
        ("MUMCORD_TEST_MUMBLE_PLUGIN_MODE", "sandbox_probe"),
        (
            "MUMCORD_TEST_MUMBLE_PLUGIN_PROBE_READ",
            secret.to_str().expect("utf-8"),
        ),
        (
            "MUMCORD_TEST_MUMBLE_PLUGIN_PROBE_DIR",
            outside.path().to_str().expect("utf-8"),
        ),
        ("MUMCORD_TEST_MUMBLE_PLUGIN_PROBE_PID", pid.as_str()),
        ("MUMCORD_TEST_MUMBLE_PLUGIN_PROBE_ADDR", address.as_str()),
        ("MUMCORD_TEST_MUMBLE_PLUGIN_PROBE_LEN", len.as_str()),
        // The folder the audio exchange files are created in.
        ("XDG_RUNTIME_DIR", exchange.path().to_str().expect("utf-8")),
    ];
    let mut run = Run::start_with(Path::new(HELPER), &env, Timings::default(), sandbox);
    let info = run.started();
    run.process.stop();
    assert_eq!(run.exited(), Outcome::Stopped);
    let lines = run
        .logs
        .iter()
        .filter(|line| line.starts_with("probe "))
        .cloned()
        .collect();
    let written = ["written-by-plugin", "escaped-dotdot", "escaped-symlink"]
        .iter()
        .filter(|name| outside.path().join(name).exists())
        .count();
    (lines, info, written)
}

const GAME_READ: &str = "probe memory ok mumcord-game-pos";

/// AC-19.S1: without the sandbox the plugin may do everything, as before.
#[test]
fn without_the_sandbox_a_plugin_keeps_full_access() {
    let (lines, info, written) = probe(None);
    assert_eq!(info.sandbox, None);
    assert_eq!(
        lines,
        [
            "probe read ok",
            "probe write ok",
            "probe network ok",
            "probe exec ok",
            GAME_READ,
            "probe dotdot ok",
            "probe symlink ok",
        ]
    );
    assert_eq!(written, 3);
}

/// AC-19.S2: the sandbox blocks the files outside the plugin, the network, starting programs
/// and reading other processes; the plugin still starts and runs.
#[test]
fn the_sandbox_blocks_files_network_programs_and_other_processes() {
    let request = SandboxRequest { game_memory: false };
    let (lines, info, written) = probe(Some(request));
    let limits = info.sandbox.expect("the sandbox is reported");
    assert_eq!(limits, sandbox::planned(request));
    assert!(limits.network && limits.programs);
    // A kernel without Landlock leaves reading open, and the user is told.
    let read = match limits.files {
        FileLimit::Blocked => "probe read blocked",
        FileLimit::ChangesBlocked => {
            assert_eq!(limits.note, Some(SandboxNote::NoLandlock));
            "probe read ok"
        }
        FileLimit::Open => panic!("the sandbox left the files open"),
    };
    assert_eq!(
        lines,
        [
            read,
            "probe write blocked",
            "probe network blocked",
            "probe exec blocked",
            "probe memory blocked",
            "probe dotdot blocked",
            "probe symlink blocked",
        ]
    );
    assert_eq!(written, 0);
}

/// AC-19.S3: with "Positional data" the sandboxed plugin still reads the game's memory; it
/// can read files, but changes, network and programs stay blocked.
#[test]
fn a_sandboxed_positional_plugin_still_reads_game_memory() {
    let request = SandboxRequest { game_memory: true };
    let (lines, info, written) = probe(Some(request));
    let limits = info.sandbox.expect("the sandbox is reported");
    assert_eq!(limits.files, FileLimit::ChangesBlocked);
    assert_eq!(limits.note, Some(SandboxNote::GameMemory));
    assert_eq!(
        lines,
        [
            "probe read ok",
            "probe write blocked",
            "probe network blocked",
            "probe exec blocked",
            GAME_READ,
            "probe dotdot blocked",
            "probe symlink blocked",
        ]
    );
    assert_eq!(written, 0);
}

/// The audio exchange works inside the sandbox: Mumcord hands the helper the file open, and
/// the callbacks change the audio.
#[test]
fn audio_callbacks_run_inside_the_sandbox() {
    let request = SandboxRequest { game_memory: false };
    let exchange = tempfile::tempdir().expect("an exchange folder");
    let folder = exchange.path().to_str().expect("utf-8").to_owned();
    let env = [
        ("MUMCORD_TEST_MUMBLE_PLUGIN_MODE", "audio_gain"),
        ("XDG_RUNTIME_DIR", folder.as_str()),
    ];
    let mut run = Run::start_with(Path::new(HELPER), &env, Timings::default(), Some(request));
    run.started();
    let audio = run.start_audio_in(exchange);
    let mut tap = audio.hub.input_tap();
    let mut halved = 0;
    for n in 1..40_i16 {
        let mut frame = mic(n * 64);
        tap.process(&mut frame, true);
        if frame == mic((n - 1) * 32) {
            halved += 1;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(halved > 0, "the sandboxed plugin never changed the audio");
    drop(audio);
    run.process.stop();
    assert_eq!(run.exited(), Outcome::Stopped);
}
