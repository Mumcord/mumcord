//! The audio exchange with the real helper in the sandbox on Windows (#1095): the sandboxed
//! helper runs with a low-integrity token, which cannot open the exchange file in `%TEMP%`
//! for writing, so Mumcord has to hand it over open. `plugin_process.rs` covers the helper on
//! Linux.
#![cfg(windows)]

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use mumcord_mumble_plugins::audio::{ALL_LANES, AudioBridge, AudioHub, FRAME_SAMPLES};
use mumcord_mumble_plugins::protocol::{ApiError, ApiRequest, ApiResponse, CallResult, PluginCall};
use mumcord_mumble_plugins::sandbox::SandboxRequest;
use mumcord_mumble_plugins::supervisor::{
    HelperConfig, Outcome, PluginHandler, PluginInfo, PluginProcess, Timings,
};

/// Generous: CI runners are slow.
const WAIT: Duration = Duration::from_secs(20);

const HELPER: &str = env!("CARGO_BIN_EXE_mumcord-mumble-plugin-host");

/// The test plugin, built on demand: `cargo test` compiles the examples itself, but a restored
/// target cache can hide the artifacts.
fn test_plugin() -> PathBuf {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let build = Command::new(cargo)
        .args([
            "build",
            "--locked",
            "-p",
            "mumcord-mumble-plugins",
            "--example",
            "test_mumble_plugin",
            "--message-format=json",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run cargo to build the test plugin");
    assert!(
        build.status.success(),
        "building the test plugin failed: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    // Cargo reports where it put the library, escaped as JSON.
    String::from_utf8_lossy(&build.stdout)
        .split('"')
        .filter(|part| part.ends_with("test_mumble_plugin.dll"))
        .map(|part| PathBuf::from(part.replace("\\\\", "\\")))
        .find(|path| path.is_file())
        .expect("cargo reported the test plugin")
}

#[derive(Debug)]
enum Note {
    Started,
    Exited(Outcome),
}

/// The engine's part: refuses every API call and reports the start and the end.
struct Handler(std::sync::Mutex<Sender<Note>>);

impl Handler {
    fn note(&self, note: Note) {
        // The test may have stopped listening; then nobody needs the note.
        let _ = self.0.lock().expect("the notes").send(note);
    }
}

impl PluginHandler for Handler {
    fn started(&self, _info: &PluginInfo) {
        self.note(Note::Started);
    }

    fn api_request(&self, _request: ApiRequest) -> ApiResponse {
        ApiResponse::Error(ApiError::Generic)
    }

    fn log(&self, _line: &str) {}

    fn exited(&self, outcome: &Outcome) {
        self.note(Note::Exited(outcome.clone()));
    }
}

/// One frame of the microphone at `level`, in 16-bit steps so halving is exact.
fn mic(level: i16) -> [f32; FRAME_SAMPLES] {
    [f32::from(level) / 32768.0; FRAME_SAMPLES]
}

/// The exchange file lives in `%TEMP%` (medium integrity), as in Mumcord; the sandboxed
/// helper still gets every lane and its callbacks change the audio.
#[test]
fn audio_callbacks_run_inside_the_sandbox() {
    let mut config = HelperConfig::new(PathBuf::from(HELPER), test_plugin(), 42);
    config.timings = Timings::default();
    config.sandbox = Some(SandboxRequest { game_memory: false });
    config.extra_env = vec![(
        OsString::from("MUMCORD_TEST_MUMBLE_PLUGIN_MODE"),
        OsString::from("audio_gain"),
    )];
    let (notes_in, notes) = mpsc::channel();
    let process =
        PluginProcess::start(config, Arc::new(Handler(notes_in.into()))).expect("start the helper");
    match notes.recv_timeout(WAIT).expect("the helper started") {
        Note::Started => {}
        note => panic!("expected the start, got {note:?}"),
    }

    let exchange = tempfile::tempdir().expect("an exchange folder in %TEMP%");
    let bridge = Arc::new(AudioBridge::create_in(exchange.path()).expect("the shared file"));
    let path = bridge.path().expect("its file");
    let result = process
        .call_with_result(PluginCall::StartAudio { path, file: None })
        .expect("the plugin runs")
        .recv_timeout(WAIT)
        .expect("the plugin returned from the call");
    assert_eq!(result, Some(CallResult::Audio { lanes: ALL_LANES }));
    bridge.remove_file();
    bridge.activate(ALL_LANES);
    let hub = AudioHub::default();
    assert!(hub.add(bridge.clone()));

    let mut tap = hub.input_tap();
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

    drop((tap, hub, bridge));
    process.stop();
    match notes.recv_timeout(WAIT).expect("the helper ended") {
        Note::Exited(outcome) => assert_eq!(outcome, Outcome::Stopped),
        note => panic!("expected the end, got {note:?}"),
    }
}
