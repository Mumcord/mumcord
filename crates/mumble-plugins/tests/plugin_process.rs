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
    ApiError, ApiRequest, ApiResponse, HelperMessage, HostMessage, MAX_HELPER_FRAME,
    PROTOCOL_VERSION, PluginCall, PluginEvent, TalkingState, TransmissionMode, WireVersion,
    read_frame, write_frame,
};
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
/// target cache can hide the artifacts (see `crates/positional/tests/plugin_host.rs`).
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
/// on everything else.
struct Recorder(Mutex<Sender<Note>>);

impl Recorder {
    fn note(&self, note: Note) {
        // The test may have stopped listening; then nobody needs the note.
        let _ = self.0.lock().expect("the notes").send(note);
    }
}

/// One server (connection 1) with the channels 0 and 5 and the users 1 "Alice" and 2 "Bob",
/// both in channel 5; the local user is Bob.
fn answer(request: ApiRequest) -> ApiResponse {
    use ApiRequest as Q;
    use ApiResponse as A;
    let connection = match &request {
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
        Q::GetActiveServerConnection
        | Q::GetLocalUserTransmissionMode
        | Q::IsLocalUserMuted
        | Q::IsLocalUserDeafened => A::Error(ApiError::Internal),
    }
}

impl PluginHandler for Recorder {
    fn started(&self, info: &PluginInfo) {
        self.note(Note::Started(info.clone()));
    }

    fn api_request(&self, request: ApiRequest) -> ApiResponse {
        answer(request)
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
    logs: Vec<String>,
    result: PathBuf,
    _dir: tempfile::TempDir,
}

impl Run {
    fn start(helper: &Path, env: &[(&str, &str)], timings: Timings) -> Self {
        let dir = tempfile::tempdir().expect("a folder for the result file");
        let result = dir.path().join("result.txt");
        let mut config = HelperConfig::new(helper.to_owned(), fixtures().plugin.clone(), 42);
        config.timings = timings;
        config.extra_env = env
            .iter()
            .map(|(name, value)| (OsString::from(name), OsString::from(value)))
            .collect();
        config.extra_env.push((
            "MUMCORD_TEST_MUMBLE_PLUGIN_RESULT".into(),
            result.clone().into(),
        ));
        let (notes_in, notes) = mpsc::channel();
        let process = PluginProcess::start(config, Arc::new(Recorder(Mutex::new(notes_in))))
            .expect("start the helper");
        Self {
            process,
            notes,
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
        let env = [("MUMCORD_TEST_HOSTILE_MODE", mode)];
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
    let process = PluginProcess::start(config, Arc::new(Recorder(Mutex::new(notes_in))))
        .expect("start the helper");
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
    // direction). The file opened above would show up here with its path.
    assert!((4..=5).contains(&open.len()), "{open:?}");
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
