//! The system capture against a real PipeWire (specs/20, AC-20.10): a tone played into a
//! private null sink arrives as the echo canceller's system reference.
//!
//! Ignored by default because it loads a null sink into the running sound server (and removes
//! it again); it makes no sound and leaves the default devices alone. Run it with
//! `cargo test -p mumcord-audio --test system_capture_pipewire -- --ignored`. Needs `pactl` and
//! `pw-cat`.
#![cfg(target_os = "linux")]

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use mumcord_audio::FRAME_SAMPLES;
use mumcord_audio::dsp::{DspChain, DspControls, echo_reference};
use mumcord_audio::io::system_capture::{self, SystemCapture};

/// A null sink that is unloaded again when the test ends, also when it fails.
struct NullSink {
    module: String,
    name: String,
}

impl NullSink {
    fn load(tag: &str) -> Self {
        let name = format!("mumcord-echo-test-{tag}-{}", std::process::id());
        let output = Command::new("pactl")
            .args(["load-module", "module-null-sink"])
            .arg(format!("sink_name={name}"))
            .output()
            .expect("pactl runs");
        assert!(output.status.success(), "null sink loads");
        let module = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        Self { module, name }
    }
}

impl Drop for NullSink {
    fn drop(&mut self) {
        let _ = Command::new("pactl")
            .args(["unload-module", &self.module])
            .status();
    }
}

struct Player(Child);

impl Player {
    fn start(sink: &NullSink, file: &PathBuf) -> Self {
        let child = Command::new("pw-cat")
            .args(["--playback", "--target", &sink.name])
            .arg(file)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("pw-cat runs");
        Self(child)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn tone(seconds: u32) -> PathBuf {
    let path = std::env::temp_dir().join(format!("mumcord-echo-test-{}.wav", std::process::id()));
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 44_100,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&path, spec).expect("create wav");
    for n in 0..44_100 * seconds {
        let sample = ((n as f32 * 0.06).sin() * 8000.0) as i16;
        writer.write_sample(sample).expect("left");
        writer.write_sample(sample).expect("right");
    }
    writer.finalize().expect("finalize");
    path
}

/// Runs the send chain for `time` at real-time pace.
fn run_chain(chain: &mut DspChain, time: Duration) {
    let (input, mut output) = ([0.0; FRAME_SAMPLES], [0.0; FRAME_SAMPLES]);
    let end = Instant::now() + time;
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
        chain.process(&input, &mut output);
    }
}

#[test]
#[ignore = "loads a null sink into the running PipeWire"]
fn a_tone_on_the_sink_becomes_the_system_reference() {
    assert_eq!(system_capture::availability(), Ok(()), "PipeWire runs");
    let sink = NullSink::load("a");
    let file = tone(20);
    // The sink runs at its own rate (the file is 44.1 kHz stereo): PipeWire converts.
    let _player = Player::start(&sink, &file);

    let controls = Arc::new(DspControls::default());
    controls.set_system_echo_reference(true);
    let (_own, own_consumer) = echo_reference();
    let (producer, consumer) = echo_reference();
    let mut chain = DspChain::new(controls.clone(), own_consumer).with_system_reference(consumer);

    let device = format!("pipewire:{}", sink.name);
    let capture = SystemCapture::open(producer, Some(&device))
        .map_err(|(_, e)| e)
        .expect("capture opens");
    run_chain(&mut chain, Duration::from_secs(3));

    let stats = capture.stats();
    eprintln!(
        "capture: {stats:?}; fed to the canceller: {}; fallbacks: {}",
        controls.system_reference_frames(),
        controls.system_reference_fallbacks()
    );
    assert_eq!(capture.failure(), None);
    assert!(controls.system_reference_active(), "the canceller uses it");
    // Three seconds are 300 frames; the stream needs a moment to be linked.
    assert!(stats.frames >= 200, "frames arrive in real time");
    assert!(stats.frames <= 320, "at 48 kHz, not faster");
    assert!(
        stats.frames_with_signal * 2 >= stats.frames,
        "with the tone"
    );
    assert_eq!(stats.frames_dropped, 0);
    assert_eq!(controls.system_reference_fallbacks(), 0);

    // Closing returns the ring end, and a second capture on another sink feeds the same ring:
    // what a change of the output device does.
    let producer = capture.close().expect("ring end comes back");
    let other = NullSink::load("b");
    let _other_player = Player::start(&other, &file);
    let before = controls.system_reference_frames();
    let device = format!("pipewire:{}", other.name);
    let capture = SystemCapture::open(producer, Some(&device))
        .map_err(|(_, e)| e)
        .expect("capture reopens");
    run_chain(&mut chain, Duration::from_secs(3));
    assert!(controls.system_reference_active(), "active on the new sink");
    assert!(controls.system_reference_frames() - before >= 200);
    assert!(capture.stats().frames_with_signal > 0);

    drop(capture.close());
    let _ = std::fs::remove_file(file);
}
