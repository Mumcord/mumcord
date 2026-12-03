//! The system echo reference through the whole client (specs/20): with the option on, sound of
//! other applications that leaks into the microphone is cancelled before it reaches a listener
//! (AC-20.9), a capture that breaks is a silent fallback and comes back by itself (AC-20.16),
//! and nothing is captured while disconnected (FR-20.4).
//!
//! The microphone is a file (speech plus "leaked" music) and the sound of the output device is
//! a second file (the music), played in step with the first, so the leak always lags the
//! reference by the same time. A bot in the channel records what a listener receives.
//! `testenv/up.sh v15`, then:
//! `MUMCORD_LIVE=1 cargo test -p mumcord-engine --features test-backend --test live_echo_reference -- --ignored --nocapture`
#![cfg(feature = "test-backend")]

mod common;

use std::f32::consts::PI;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use mumbot::voice::{BotVoice, Clip};
use mumbot::{Bot, BotConfig, env};
use mumcord_engine::echo_reference::{SystemEchoReferenceStatus, SystemEchoReferenceUnavailable};
use mumcord_engine::store::TalkMode;
use mumcord_engine::{Engine, EngineEvent, EventReceiver, PasswordChange, SecretStore};
use mumcord_engine::{ServerFields, ServerId, Settings, Snapshot};

const WAIT: Duration = Duration::from_secs(20);
const SAMPLE_RATE: usize = 48_000;
/// Length of both files. The longest test needs about a minute of running audio.
const FILE_SECONDS: usize = 180;
/// How far the leak in the microphone lags the reference: loudspeaker, air and device buffers.
const LEAK_DELAY_SAMPLES: usize = SAMPLE_RATE * 60 / 1000;
/// The leak is the music at half level (−6 dB).
const LEAK_GAIN: f32 = 0.5;
/// Amplitude of the speech signal.
const SPEECH_LEVEL: f32 = 0.3;
/// Time the echo canceller gets to adapt before a measurement.
const SETTLE: Duration = Duration::from_secs(6);
/// Length of one measurement.
const MEASURE: Duration = Duration::from_secs(3);
/// The speech signal ends at 3.2 kHz, so this band holds music only.
const MUSIC_BAND: (f32, f32) = (5000.0, 7000.0);
/// Where the speech signal has nearly all of its energy.
const SPEECH_BAND: (f32, f32) = (300.0, 3000.0);
/// The engine retries a failed capture every 30 s; some room for the start on top.
const RETRY_WAIT: Duration = Duration::from_secs(45);

/// The file backend and its position are one per process, so the tests take turns.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn live() -> bool {
    let on = std::env::var("MUMCORD_LIVE").is_ok_and(|v| v == "1");
    if !on {
        eprintln!("skipped: set MUMCORD_LIVE=1 and start testenv/up.sh v15");
    }
    on
}

fn unique(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    format!("{prefix}-{:06x}", (nanos ^ std::process::id()) & 0xff_ffff)
}

/// Deterministic white noise in [-1, 1].
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1 << 23) as f32 * 2.0 - 1.0
    }
}

/// "Music" as in the offline tests of the canceller: broadband noise plus a few tones, peaking
/// at 0.3 of full scale.
fn music(len: usize) -> Vec<f32> {
    let mut noise = Noise(42);
    (0..len)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let tones: f32 = [220.0, 440.0, 1000.0]
                .iter()
                .map(|hz| (2.0 * PI * hz * t).sin())
                .sum();
            0.2 * noise.next() + 0.1 * tones / 3.0
        })
        .collect()
}

/// Voiced, syllable-like signal as in the offline tests: a 140 Hz harmonic series with a
/// falling spectrum, gliding pitch and a 4 Hz on/off envelope. Nothing above 3.2 kHz.
fn speech_like(len: usize, amplitude: f32) -> Vec<f32> {
    let mut phase = 0.0f32;
    (0..len)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let f0 = 140.0 + 20.0 * (2.0 * PI * 0.7 * t).sin();
            phase = (phase + 2.0 * PI * f0 / SAMPLE_RATE as f32) % (2.0 * PI);
            let voiced: f32 = (1..=20)
                .map(|h| (h as f32 * phase).sin() / h as f32)
                .sum::<f32>()
                / 2.0;
            let envelope = (2.0 * PI * 4.0 * t).sin().max(0.0).sqrt();
            amplitude * envelope * voiced
        })
        .collect()
}

/// The files of the audio stand-ins, shared by all tests of this binary.
struct Fixture {
    root: PathBuf,
    audio: PathBuf,
    reference: PathBuf,
}

impl Fixture {
    /// Creating this file breaks the capture; removing it lets it open again.
    fn fail_marker(&self) -> PathBuf {
        let mut marker = self.reference.clone().into_os_string();
        marker.push(".fail");
        PathBuf::from(marker)
    }
}

/// Writes the files and selects them through the environment, once per process. Callers hold
/// [`SERIAL`], and no engine of this process exists before the first call.
fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("engine-live-echo-reference");
        let _ = std::fs::remove_dir_all(&root);
        let audio = root.join("audio");
        std::fs::create_dir_all(&audio).expect("work dir");
        let (input, output) = (audio.join("in.wav"), audio.join("out.wav"));
        let reference = audio.join("reference.wav");

        let len = SAMPLE_RATE * FILE_SECONDS;
        let played = music(len);
        let speech = speech_like(len, SPEECH_LEVEL);
        let microphone: Vec<f32> = (0..len)
            .map(|i| {
                let leak = i
                    .checked_sub(LEAK_DELAY_SAMPLES)
                    .map_or(0.0, |at| LEAK_GAIN * played[at]);
                speech[i] + leak
            })
            .collect();
        Clip::from_samples(microphone)
            .save(&input)
            .expect("save microphone file");
        Clip::from_samples(played)
            .save(&reference)
            .expect("save reference file");
        // SAFETY: set before any engine or audio thread of this process exists, under SERIAL;
        // nothing else reads the environment at this point.
        unsafe {
            std::env::set_var(
                "MUMCORD_AUDIO_BACKEND",
                format!("file:{}:{}", input.display(), output.display()),
            );
            std::env::set_var(
                "MUMCORD_ECHO_REFERENCE",
                format!("file:{}", reference.display()),
            );
        }
        Fixture {
            root,
            audio,
            reference,
        }
    })
}

/// Only the echo canceller may change the sound: always transmitting, no noise suppression,
/// no automatic volume.
fn test_settings(mut settings: Settings, option: bool) -> Settings {
    settings.talk_mode = TalkMode::Continuous;
    settings.noise_suppression = false;
    settings.auto_gain = false;
    settings.music_quality = false;
    settings.low_latency = false;
    settings.echo_cancellation = true;
    settings.system_echo_reference = option;
    settings
}

type StatusLog = Arc<Mutex<Vec<(Instant, SystemEchoReferenceStatus)>>>;

/// Keeps the event stream drained and notes every status change of the echo reference.
fn log_status_events(mut rx: EventReceiver) -> StatusLog {
    let log = StatusLog::default();
    let writer = log.clone();
    tokio::spawn(async move {
        while let Some(event) = rx.recv().await {
            if let EngineEvent::SystemEchoReferenceChanged(status) = event {
                writer
                    .lock()
                    .expect("status log")
                    .push((Instant::now(), status));
            }
        }
    });
    log
}

fn logged(log: &StatusLog, since: Instant, status: SystemEchoReferenceStatus) -> bool {
    log.lock()
        .expect("status log")
        .iter()
        .any(|(at, logged)| *at >= since && *logged == status)
}

/// The engine as client A and a bot as the listener B, in one channel.
struct Call {
    engine: Engine,
    server: ServerId,
    data: PathBuf,
    statuses: StatusLog,
    // Dropping the bot would end its recording.
    _listener: Bot,
    voice: BotVoice,
    /// The engine's session, as the listener knows it.
    session: u32,
}

impl Call {
    async fn start(name: &str, option: bool) -> Self {
        let fixture = fixture();
        let dir = fixture.root.join(name);
        let user = unique("mc-echo");

        let listener = Bot::connect(BotConfig {
            data_dir: Some(dir.join("listener")),
            ..BotConfig::new(&unique("mc-ear"), common::v15())
        })
        .await
        .expect("listener");
        listener.join("AFK").await.expect("listener joins");
        let voice = BotVoice::start(&listener).await.expect("listener voice");

        let data = dir.join("data");
        let (engine, mut rx) = Engine::new(
            &data,
            SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        let settings = test_settings(engine.settings().expect("settings"), option);
        engine.update_settings(settings).await.expect("settings");
        engine
            .identity_create(user.clone(), None)
            .await
            .expect("identity");
        let server = engine
            .server_add(ServerFields {
                label: "v15".into(),
                address: env::HOST.into(),
                port: common::v15(),
                username: user.clone(),
                password: match env::testenv_var("SERVER_PASSWORD") {
                    Some(p) => PasswordChange::Set(p),
                    None => PasswordChange::Keep,
                },
            })
            .await
            .expect("server");
        engine.connect(server.id, None).expect("connect");
        let deadline = tokio::time::Instant::now() + WAIT;
        let snapshot: Snapshot = loop {
            let event = tokio::time::timeout_at(deadline, rx.recv())
                .await
                .expect("timed out waiting for the server")
                .expect("event stream open");
            match event {
                EngineEvent::CertTrustRequired { fingerprint, .. } => engine
                    .cert_trust_decide(server.id, &fingerprint, true)
                    .expect("trust"),
                EngineEvent::ServerSynced(s) => break (*s).clone(),
                _ => {}
            }
        };
        let statuses = log_status_events(rx);
        let afk = snapshot
            .channels
            .iter()
            .find(|c| c.name == "AFK")
            .expect("AFK")
            .id;
        engine.join_channel(server.id, afk).expect("join AFK");

        let session = wait_until(WAIT, "the listener sees the client", || {
            voice.session_of(&user).ok()
        })
        .await;
        voice
            .wait_talking(session, true, WAIT)
            .await
            .expect("the client transmits");
        Self {
            engine,
            server: server.id,
            data,
            statuses,
            _listener: listener,
            voice,
            session,
        }
    }

    async fn set_option(&self, option: bool) {
        let mut settings = self.engine.settings().expect("settings");
        settings.system_echo_reference = option;
        self.engine
            .update_settings(settings)
            .await
            .expect("settings");
    }

    /// Waits for `status` and returns how long it took.
    async fn wait_status(&self, status: SystemEchoReferenceStatus, timeout: Duration) -> Duration {
        let start = Instant::now();
        wait_until(timeout, &format!("status {status:?}"), || {
            (self.engine.system_echo_reference_status() == status).then_some(())
        })
        .await;
        start.elapsed()
    }

    /// What the listener receives from the client over the next [`MEASURE`].
    async fn record(&self) -> Vec<f32> {
        let from = Instant::now();
        // The last packets of the window are still on their way when it ends.
        tokio::time::sleep(MEASURE + Duration::from_millis(500)).await;
        self.voice.render(Some(self.session), from, from + MEASURE)
    }

    /// Ends the call, so the next test finds the file backend free.
    async fn end(self) {
        self.engine.disconnect(self.server);
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

async fn wait_until<T>(timeout: Duration, what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Mean power of `samples` between `low` and `high` Hz, through a windowed-sinc band-pass
/// (Blackman window, about 75 dB stop band, 560 Hz wide edges).
fn band_power(samples: &[f32], (low, high): (f32, f32)) -> f64 {
    const TAPS: usize = 511;
    let middle = (TAPS / 2) as f64;
    let sinc = |cutoff: f64, m: f64| {
        if m == 0.0 {
            2.0 * cutoff
        } else {
            (2.0 * std::f64::consts::PI * cutoff * m).sin() / (std::f64::consts::PI * m)
        }
    };
    let (low, high) = (
        f64::from(low) / SAMPLE_RATE as f64,
        f64::from(high) / SAMPLE_RATE as f64,
    );
    let taps: Vec<f64> = (0..TAPS)
        .map(|n| {
            let phase = 2.0 * std::f64::consts::PI * n as f64 / (TAPS - 1) as f64;
            let window = 0.42 - 0.5 * phase.cos() + 0.08 * (2.0 * phase).cos();
            let m = n as f64 - middle;
            window * (sinc(high, m) - sinc(low, m))
        })
        .collect();
    let mut sum = 0.0;
    let mut count = 0usize;
    for window in samples.windows(TAPS) {
        let filtered: f64 = window
            .iter()
            .zip(&taps)
            .map(|(sample, tap)| f64::from(*sample) * tap)
            .sum();
        sum += filtered * filtered;
        count += 1;
    }
    sum / count.max(1) as f64
}

/// Which part of the power in the speech band of the microphone file is speech, the rest being
/// the leak. The two are uncorrelated, so their powers add.
fn speech_share_of_its_band() -> f64 {
    let len = SAMPLE_RATE * MEASURE.as_secs() as usize;
    let speech = band_power(&speech_like(len, SPEECH_LEVEL), SPEECH_BAND);
    let leak: Vec<f32> = music(len).iter().map(|m| LEAK_GAIN * m).collect();
    speech / (speech + band_power(&leak, SPEECH_BAND))
}

fn db(ratio: f64) -> f64 {
    10.0 * ratio.log10()
}

/// Every file below `dir` with its size.
fn files(dir: &Path) -> Vec<(PathBuf, u64)> {
    let mut found = Vec::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(next) = open.pop() {
        for entry in std::fs::read_dir(&next).expect("read dir").flatten() {
            let path = entry.path();
            if path.is_dir() {
                open.push(path);
            } else {
                found.push((path, entry.metadata().map_or(0, |m| m.len())));
            }
        }
    }
    found.sort();
    found
}

/// AC-20.9: the same microphone and music, first without and then with the option.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn system_reference_removes_leaked_music_for_the_listener() {
    if !live() {
        return;
    }
    let _turn = SERIAL.lock().await;
    let call = Call::start("cancelling", false).await;
    assert_eq!(
        call.engine.system_echo_reference_status(),
        SystemEchoReferenceStatus::Off
    );
    tokio::time::sleep(SETTLE).await;
    let without = call.record().await;

    call.set_option(true).await;
    let took = call
        .wait_status(SystemEchoReferenceStatus::Active, WAIT)
        .await;
    eprintln!("option on: active after {took:.1?}");
    tokio::time::sleep(SETTLE).await;
    let with = call.record().await;
    call.end().await;

    let music = (
        band_power(&without, MUSIC_BAND),
        band_power(&with, MUSIC_BAND),
    );
    let speech = (
        band_power(&without, SPEECH_BAND),
        band_power(&with, SPEECH_BAND),
    );
    // The music is broadband, so with the option off the speech band holds the leak too, about
    // as loud as the speech. Comparing the band as it is would count the removed music as lost
    // speech; only the speech's share of the level without the option is the fair reference.
    let speech_share = speech_share_of_its_band();
    let music_reduction = db(music.0 / music.1);
    let speech_change = db(speech.1 / (speech.0 * speech_share));
    eprintln!(
        "music band {:.1} dBFS off, {:.1} dBFS on: {music_reduction:.1} dB quieter",
        db(music.0),
        db(music.1)
    );
    eprintln!(
        "speech band {:.1} dBFS off ({:.1} dBFS of it speech), {:.1} dBFS on: speech {speech_change:+.1} dB",
        db(speech.0),
        db(speech.0 * speech_share),
        db(speech.1)
    );
    // The leak carries −30 dBFS in this band at the microphone; far less means it never arrived.
    assert!(
        db(music.0) > -40.0,
        "the leaked music must reach the listener with the option off: {:.1} dBFS",
        db(music.0)
    );
    assert!(
        music_reduction >= 10.0,
        "music only {music_reduction:.1} dB quieter with the option on"
    );
    assert!(
        speech_change.abs() <= 3.0,
        "speech changed by {speech_change:+.1} dB with the option on"
    );
}

/// AC-20.16: a capture that breaks is a fallback, voice goes on, and it comes back by itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn broken_capture_falls_back_and_returns() {
    if !live() {
        return;
    }
    let _turn = SERIAL.lock().await;
    let fixture = fixture();
    let marker = fixture.fail_marker();
    let call = Call::start("failure", true).await;
    let took = call
        .wait_status(SystemEchoReferenceStatus::Active, WAIT)
        .await;
    eprintln!("active after {took:.1?}");
    let data_before: u64 = files(&call.data).iter().map(|(_, size)| size).sum();

    let broken = Instant::now();
    std::fs::write(&marker, b"").expect("fail marker");
    let took = call
        .wait_status(SystemEchoReferenceStatus::Fallback, Duration::from_secs(5))
        .await;
    eprintln!("capture broken: fallback after {took:.1?}");
    wait_until(Duration::from_secs(2), "the fallback event", || {
        logged(&call.statuses, broken, SystemEchoReferenceStatus::Fallback).then_some(())
    })
    .await;
    let packets = call.voice.packet_count(call.session);
    tokio::time::sleep(Duration::from_secs(2)).await;
    let arrived = call.voice.packet_count(call.session) - packets;
    eprintln!("during the fallback: {arrived} voice packets in 2 s");
    assert!(arrived >= 50, "voice must go on: {arrived} packets in 2 s");
    assert!(
        call.engine
            .settings()
            .expect("settings")
            .system_echo_reference,
        "a failure must not change the stored setting"
    );

    let repaired = Instant::now();
    std::fs::remove_file(&marker).expect("remove fail marker");
    let took = call
        .wait_status(SystemEchoReferenceStatus::Active, RETRY_WAIT)
        .await;
    eprintln!(
        "capture repaired: active after {took:.1?} ({:.1?} after it broke)",
        broken.elapsed()
    );
    wait_until(Duration::from_secs(2), "the active event", || {
        logged(&call.statuses, repaired, SystemEchoReferenceStatus::Active).then_some(())
    })
    .await;
    let packets = call.voice.packet_count(call.session);
    tokio::time::sleep(Duration::from_secs(2)).await;
    let arrived = call.voice.packet_count(call.session) - packets;
    assert!(arrived >= 50, "voice must go on: {arrived} packets in 2 s");

    // Captured sound is only ever handed to the echo canceller (FR-20.9): the stand-ins' own
    // three files are all the audio there is, and the engine's data did not grow by a recording.
    let audio: Vec<String> = files(&fixture.audio)
        .iter()
        .filter_map(|(path, _)| Some(path.file_name()?.to_string_lossy().into_owned()))
        .collect();
    assert_eq!(audio, ["in.wav", "out.wav", "reference.wav"]);
    let data = files(&call.data);
    let sound_files: Vec<&PathBuf> = data
        .iter()
        .map(|(path, _)| path)
        .filter(|path| {
            path.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| ["wav", "pcm", "raw", "ogg", "opus", "flac"].contains(&e))
        })
        .collect();
    assert!(sound_files.is_empty(), "sound files: {sound_files:?}");
    let grown = data
        .iter()
        .map(|(_, size)| size)
        .sum::<u64>()
        .saturating_sub(data_before);
    eprintln!("engine data grew by {grown} bytes");
    // A minute of captured sound would be megabytes.
    assert!(grown < 512 * 1024, "engine data grew by {grown} bytes");
    call.end().await;
}

/// FR-20.4 and FR-20.15: nothing is captured while disconnected, settings in the way are named,
/// and the stored choice survives all of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disconnected_or_blocked_option_captures_nothing() {
    let _turn = SERIAL.lock().await;
    let fixture = fixture();
    let (engine, rx) = Engine::new(
        &fixture.root.join("disconnected").join("data"),
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    let statuses = log_status_events(rx);
    let started = Instant::now();
    let wanted = test_settings(engine.settings().expect("settings"), true);
    engine
        .update_settings(wanted.clone())
        .await
        .expect("settings");

    // A capture that opened would deliver the file and be active within its 2 s grace time.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(
        engine.system_echo_reference_status(),
        SystemEchoReferenceStatus::Off
    );
    assert!(!logged(
        &statuses,
        started,
        SystemEchoReferenceStatus::Active
    ));

    let blocked = [
        (
            Settings {
                echo_cancellation: false,
                ..wanted.clone()
            },
            SystemEchoReferenceUnavailable::EchoCancellationOff,
        ),
        (
            Settings {
                low_latency: true,
                ..wanted.clone()
            },
            SystemEchoReferenceUnavailable::LowLatency,
        ),
    ];
    for (settings, reason) in blocked {
        engine.update_settings(settings).await.expect("settings");
        assert_eq!(
            engine.system_echo_reference_status(),
            SystemEchoReferenceStatus::Unavailable(reason)
        );
        assert!(
            engine.settings().expect("settings").system_echo_reference,
            "{reason:?} must not change the stored setting"
        );
    }
    engine.update_settings(wanted).await.expect("settings");
    assert_eq!(
        engine.system_echo_reference_status(),
        SystemEchoReferenceStatus::Off
    );
    assert!(engine.settings().expect("settings").system_echo_reference);
}
