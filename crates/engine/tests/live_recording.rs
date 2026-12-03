//! Call recording against the local 1.5 test server (spec 26): two engines whose audio is
//! supplied by the test, as on a phone. The other person sees the recording flag (AC-26.10),
//! the saved Opus and WAV files have the recorded length and the other person's speech
//! (AC-26.12, AC-26.13), a recording killed with `SIGKILL` is repaired on the next start
//! (AC-26.17), and a slow disk warns, keeps voice playing and reports lost audio (AC-26.19).
//! Phase B: one file per person, for the user and a bot playing a tone, of equal length and
//! each with only that person's voice (AC-26.14, AC-26.15).
//! Phase C: a server restarted with recording forbidden stops the recording when Mumcord
//! reconnects, without the server kicking Mumcord for the flag (FR-26.7). That test restarts
//! the server, so it runs only against a private instance (see its comment).
//! `testenv/up.sh v15`, then:
//! `MUMCORD_LIVE=1 cargo test -p mumcord-engine --test live_recording -- --ignored --test-threads=1 --nocapture`
#![cfg(not(target_os = "freebsd"))]

mod common;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::host::{Host, rms};
use mumbot::voice::{BotVoice, Clip, PlayOptions};
use mumbot::{Bot, BotConfig, env};
use mumcord_engine::recording::{RecordingEnd, RecordingFormat, RecordingMode, RecordingSaved};
use mumcord_engine::store::TalkMode;
use mumcord_engine::{
    ConnState, Engine, EngineEvent, EventReceiver, PasswordChange, SecretStore, ServerFields,
    ServerId, Snapshot,
};

const WAIT: Duration = Duration::from_secs(20);
/// How fast the other person must see the flag change (AC-26.10).
const FLAG_DELAY: Duration = Duration::from_secs(1);
/// Length of the recordings of AC-26.12 and AC-26.13.
const RECORD_FOR: Duration = Duration::from_secs(20);
/// When, after the start, the other person starts speaking.
const SPEECH_AT: Duration = Duration::from_secs(8);
/// Set in the child process that records until it is killed (AC-26.17).
const KILL_CHILD: &str = "MUMCORD_TEST_RECORDING_KILL_CHILD";
/// The shell command that restarts the test server with recording forbidden.
const FORBID_CMD: &str = "MUMCORD_RECORDING_FORBID_CMD";
/// How long the server may take to come back after the restart.
const RESTART_WAIT: Duration = Duration::from_secs(90);
/// How long Mumcord must then stay connected, unkicked.
const STAY_CONNECTED: Duration = Duration::from_secs(10);
/// The slow-disk hook of the recording writer (AC-26.19); read in debug builds only.
const WRITE_DELAY: &str = "MUMCORD_RECORDING_WRITE_DELAY_MS";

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
        .map_or(0, |d| d.subsec_nanos());
    format!("{prefix}-{nanos:x}")
}

fn work_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("work dir");
    dir
}

async fn wait_for<T>(
    rx: &mut EventReceiver,
    what: &str,
    within: Duration,
    mut pick: impl FnMut(&EngineEvent) -> Option<T>,
) -> T {
    let deadline = tokio::time::Instant::now() + within;
    loop {
        let event = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for {what}"))
            .expect("event stream open");
        if let Some(found) = pick(&event) {
            return found;
        }
    }
}

/// One "phone": an engine fed by a [`Host`], connected and in the Lobby.
struct Phone {
    engine: Engine,
    events: EventReceiver,
    host: Host,
    server: ServerId,
    session: u32,
    name: String,
    data_dir: PathBuf,
}

async fn phone(dir: &Path, prefix: &str) -> Phone {
    let name = unique(prefix);
    let data_dir = dir.join(&name);
    let (host, audio) = Host::start();
    let (engine, mut events) = Engine::with_external_audio(
        &data_dir,
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
        audio,
    )
    .expect("engine");
    engine
        .identity_create(name.clone(), None)
        .await
        .expect("identity");
    let server = engine
        .server_add(ServerFields {
            label: "v15".into(),
            address: env::HOST.into(),
            port: common::v15(),
            username: name.clone(),
            password: match env::testenv_var("SERVER_PASSWORD") {
                Some(p) => PasswordChange::Set(p),
                None => PasswordChange::Keep,
            },
        })
        .await
        .expect("server");
    engine.connect(server.id, None).expect("connect");
    let snapshot: Snapshot = wait_for(&mut events, "synced", WAIT, |e| match e {
        EngineEvent::CertTrustRequired { fingerprint, .. } => {
            engine
                .cert_trust_decide(server.id, fingerprint, true)
                .expect("trust");
            None
        }
        EngineEvent::ServerSynced(s) => Some((**s).clone()),
        _ => None,
    })
    .await;
    let lobby = snapshot
        .channels
        .iter()
        .find(|c| c.name == "Lobby")
        .expect("Lobby")
        .id;
    engine.join_channel(server.id, lobby).expect("join Lobby");
    Phone {
        engine,
        events,
        host,
        server: server.id,
        session: snapshot.self_session,
        name,
        data_dir,
    }
}

/// Waits until `observer` sees the recording flag of `session` set to `on`.
async fn flag_seen(observer: &mut Phone, session: u32, on: bool) {
    let what = format!("the recording flag {on} of session {session}");
    wait_for(&mut observer.events, &what, FLAG_DELAY, |e| match e {
        EngineEvent::UserUpserted(u) if u.session == session && u.recording == on => Some(()),
        _ => None,
    })
    .await;
}

async fn saved(phone: &mut Phone) -> RecordingSaved {
    wait_for(
        &mut phone.events,
        "the recording saved",
        WAIT,
        |e| match e {
            EngineEvent::RecordingSaved(s) => Some((**s).clone()),
            _ => None,
        },
    )
    .await
}

/// `testenv/audio/speech.wav`: 6 s of speech, 48 kHz mono 16-bit.
fn speech() -> Vec<f32> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testenv/audio/speech.wav");
    let wav = Wav::read(&path);
    assert_eq!((wav.rate, wav.channels, wav.bits), (48_000, 1, 16));
    wav.samples
}

struct Wav {
    rate: u32,
    channels: u16,
    bits: u16,
    samples: Vec<f32>,
}

impl Wav {
    /// Reads a 16-bit PCM WAV file by walking its chunks.
    fn read(path: &Path) -> Self {
        let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(&bytes[0..4], b"RIFF", "not a WAV file");
        assert_eq!(&bytes[8..12], b"WAVE", "not a WAV file");
        let (mut rate, mut channels, mut bits) = (0, 0, 0);
        let mut at = 12;
        while at + 8 <= bytes.len() {
            let id = &bytes[at..at + 4];
            let len =
                u32::from_le_bytes(bytes[at + 4..at + 8].try_into().expect("4 bytes")) as usize;
            let body = &bytes[at + 8..(at + 8 + len).min(bytes.len())];
            match id {
                b"fmt " => {
                    channels = u16::from_le_bytes([body[2], body[3]]);
                    rate = u32::from_le_bytes(body[4..8].try_into().expect("4 bytes"));
                    bits = u16::from_le_bytes([body[14], body[15]]);
                }
                b"data" => {
                    assert_eq!(body.len(), len, "the data chunk is longer than the file");
                    let samples = body
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|&s| f32::from(i16::from_le_bytes(s)) / 32768.0)
                        .collect();
                    return Self {
                        rate,
                        channels,
                        bits,
                        samples,
                    };
                }
                _ => {}
            }
            at += 8 + len + len % 2;
        }
        panic!("{}: no data chunk", path.display());
    }

    fn seconds(&self) -> f64 {
        self.samples.len() as f64 / f64::from(self.rate) / f64::from(self.channels.max(1))
    }

    /// Level between `from` and `to` seconds.
    fn level(&self, from: f64, to: f64) -> f32 {
        let at = |s: f64| ((s * f64::from(self.rate)) as usize).min(self.samples.len());
        rms(&self.samples[at(from)..at(to)])
    }
}

/// Playing length of an Ogg Opus file: the last page's granule position minus the pre-skip.
fn ogg_opus_seconds(path: &Path) -> f64 {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let head = bytes
        .windows(8)
        .position(|w| w == b"OpusHead")
        .expect("an OpusHead packet");
    let pre_skip = u16::from_le_bytes([bytes[head + 10], bytes[head + 11]]);
    let last_page = bytes
        .windows(4)
        .rposition(|w| w == b"OggS")
        .expect("an Ogg page");
    let granule = u64::from_le_bytes(
        bytes[last_page + 6..last_page + 14]
            .try_into()
            .expect("8 bytes"),
    );
    (granule - u64::from(pre_skip)) as f64 / 48_000.0
}

fn assert_close(what: &str, got: f64, want: f64, tolerance: f64) {
    eprintln!("{what}: {got:.2} s (expected {want:.2} s)");
    assert!(
        (got - want).abs() <= tolerance,
        "{what} is {got:.2} s, expected {want:.2} s ± {tolerance} s"
    );
}

/// Records for [`RECORD_FOR`] while `speaker` talks from [`SPEECH_AT`] on, checks the flag at
/// both ends of the recording and returns what was saved.
async fn record_call(
    recorder: &mut Phone,
    speaker: &mut Phone,
    folder: &Path,
    format: RecordingFormat,
) -> RecordingSaved {
    let started = Instant::now();
    recorder
        .engine
        .start_recording(folder, format, RecordingMode::Mixed)
        .expect("start recording");
    flag_seen(speaker, recorder.session, true).await;
    eprintln!(
        "the other person saw the flag after {:?}",
        started.elapsed()
    );

    tokio::time::sleep(SPEECH_AT.saturating_sub(started.elapsed())).await;
    speaker.host.speak(&speech());
    tokio::time::sleep(RECORD_FOR.saturating_sub(started.elapsed())).await;

    recorder.engine.stop_recording();
    let stopped = Instant::now();
    flag_seen(speaker, recorder.session, false).await;
    eprintln!("the flag cleared after {:?}", stopped.elapsed());
    let saved = saved(recorder).await;
    assert_eq!(saved.end, RecordingEnd::Stopped);
    assert_eq!(saved.files, 1);
    assert_eq!(saved.channel, "Lobby");
    assert!(!saved.lost_audio, "audio was lost");
    let name = saved.file.file_name().expect("file name").to_string_lossy();
    assert!(name.contains("Lobby"), "file name {name}");
    assert_eq!(
        saved.file.parent().and_then(Path::file_name),
        Some("v15".as_ref()),
        "the file is not in the server's folder"
    );
    assert_close(
        "reported length",
        saved.duration_ms as f64 / 1000.0,
        RECORD_FOR.as_secs_f64(),
        1.0,
    );
    saved
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn others_see_the_flag_and_the_files_have_the_recorded_length() {
    if !live() {
        return;
    }
    let dir = work_dir("engine-live-recording");
    let folder = dir.join("Recordings");
    let mut recorder = phone(&dir, "mc-rec-a").await;
    let mut speaker = phone(&dir, "mc-rec-b").await;
    // Both are in the Lobby and the voice paths are up.
    tokio::time::sleep(Duration::from_secs(3)).await;

    // AC-26.10, AC-26.12: Opus.
    let opus = record_call(&mut recorder, &mut speaker, &folder, RecordingFormat::Opus).await;
    assert_eq!(opus.file.extension(), Some("opus".as_ref()));
    assert_close(
        "Opus file length",
        ogg_opus_seconds(&opus.file),
        RECORD_FOR.as_secs_f64(),
        1.0,
    );

    // AC-26.10, AC-26.13: WAV, which also shows where the speech is.
    let wav = record_call(&mut recorder, &mut speaker, &folder, RecordingFormat::Wav).await;
    assert_eq!(wav.file.extension(), Some("wav".as_ref()));
    let file = Wav::read(&wav.file);
    assert_eq!((file.rate, file.channels, file.bits), (48_000, 1, 16));
    assert_close(
        "WAV file length",
        file.seconds(),
        RECORD_FOR.as_secs_f64(),
        1.0,
    );
    let at = SPEECH_AT.as_secs_f64();
    let (quiet, spoken) = (file.level(1.0, at - 0.5), file.level(at + 0.5, at + 5.5));
    eprintln!("level before the speech {quiet:.4}, during it {spoken:.4}");
    assert!(spoken > 0.02, "the speech is missing (level {spoken})");
    assert!(
        quiet < spoken / 10.0,
        "the file is not quiet before the speech"
    );
}

/// AC-26.14, AC-26.15 (phase B): per-person mode writes one file for the user and one for a
/// bot in the same channel, of equal length (±10 ms); the user's file holds only the user's
/// speech, the bot's only the bot's tone. The folder and the files are private.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn per_person_files_have_equal_lengths_and_only_their_persons_voice() {
    if !live() {
        return;
    }
    let dir = work_dir("engine-live-recording-people");
    let folder = dir.join("Recordings");
    let mut recorder = phone(&dir, "mc-rec-me").await;
    // The own voice is recorded only while it is sent: always send, as in AC-26.14's setup.
    let mut settings = recorder.engine.settings().expect("settings");
    settings.talk_mode = TalkMode::Continuous;
    recorder
        .engine
        .update_settings(settings)
        .await
        .expect("continuous");
    let bot = Bot::connect(BotConfig {
        data_dir: Some(dir.join("bot")),
        ..BotConfig::new(&unique("mc-rec-bot"), common::v15())
    })
    .await
    .expect("bot");
    bot.join("Lobby").await.expect("bot joins Lobby");
    let bot_voice = BotVoice::start(&bot).await.expect("bot voice");
    let bot_name = bot.own_user().expect("bot user").name;
    let own_name = recorder.name.clone();
    tokio::time::sleep(Duration::from_secs(3)).await;

    // The user speaks from 2 s to 8 s, the bot plays a tone from 10 s to 14 s.
    const OWN_AT: f64 = 2.0;
    const TONE_AT: f64 = 10.0;
    const TONE_FOR: f64 = 4.0;
    let tone = Clip::from_samples(
        (0..(48_000.0 * TONE_FOR) as usize)
            .map(|i| 0.3 * (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin())
            .collect(),
    );
    let started = Instant::now();
    recorder
        .engine
        .start_recording(&folder, RecordingFormat::Wav, RecordingMode::PerPerson)
        .expect("start recording");
    let until = |s: f64| Duration::from_secs_f64(s).saturating_sub(started.elapsed());
    tokio::time::sleep(until(OWN_AT)).await;
    recorder.host.speak(&speech());
    tokio::time::sleep(until(TONE_AT)).await;
    bot_voice
        .play(&tone, PlayOptions::default())
        .await
        .expect("bot plays the tone");
    tokio::time::sleep(RECORD_FOR.saturating_sub(started.elapsed())).await;
    recorder.engine.stop_recording();
    let saved = saved(&mut recorder).await;
    assert_eq!(saved.end, RecordingEnd::Stopped);
    assert_eq!(saved.files, 2, "one file for the user and one for the bot");
    assert!(!saved.lost_audio, "audio was lost");
    let name = saved
        .file
        .file_name()
        .expect("folder name")
        .to_string_lossy();
    assert!(name.ends_with(" Lobby"), "folder name {name}");
    assert_eq!(
        saved.file.parent().and_then(Path::file_name),
        Some("v15".as_ref())
    );

    let own = Wav::read(&saved.file.join(format!("{own_name}.wav")));
    let other = Wav::read(&saved.file.join(format!("{bot_name}.wav")));
    eprintln!(
        "own file {} samples, bot file {} samples",
        own.samples.len(),
        other.samples.len()
    );
    assert!(
        own.samples.len().abs_diff(other.samples.len()) <= 480,
        "the files differ by more than 10 ms"
    );
    assert_close(
        "per-person length",
        own.seconds(),
        RECORD_FOR.as_secs_f64(),
        1.0,
    );
    let own_speech = own.level(OWN_AT + 0.5, OWN_AT + 5.5);
    let own_during_tone = own.level(TONE_AT + 0.5, TONE_AT + TONE_FOR - 0.5);
    let bot_tone = other.level(TONE_AT + 0.5, TONE_AT + TONE_FOR - 0.5);
    let bot_during_speech = other.level(OWN_AT + 0.5, OWN_AT + 5.5);
    eprintln!(
        "own: speech {own_speech:.4}, during the tone {own_during_tone:.4}; \
         bot: tone {bot_tone:.4}, during the speech {bot_during_speech:.4}"
    );
    assert!(
        own_speech > 0.02,
        "the own speech is missing ({own_speech})"
    );
    assert!(
        own_during_tone < own_speech / 10.0,
        "the bot's tone is in the own file"
    );
    assert!(bot_tone > 0.05, "the bot's tone is missing ({bot_tone})");
    assert!(
        bot_during_speech < bot_tone / 10.0,
        "the own speech is in the bot's file"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode(&saved.file), 0o700, "AC-26.15: folder");
        for entry in std::fs::read_dir(&saved.file).expect("folder") {
            let path = entry.expect("entry").path();
            assert_eq!(mode(&path), 0o600, "AC-26.15: {}", path.display());
        }
    }
    bot.disconnect().await.expect("bot leaves");
}

/// The child half of [`a_killed_recording_is_repaired_on_the_next_start`]: records into the
/// folder named by [`KILL_CHILD`] until the parent kills the process.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "started by a_killed_recording_is_repaired_on_the_next_start"]
async fn recording_until_killed() {
    let Ok(dir) = std::env::var(KILL_CHILD) else {
        return;
    };
    let dir = PathBuf::from(dir);
    let recorder = phone(&dir, "mc-rec-kill").await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    recorder
        .engine
        .start_recording(
            &dir.join("Recordings"),
            RecordingFormat::Wav,
            RecordingMode::Mixed,
        )
        .expect("start recording");
    println!("DATA_DIR={}", recorder.data_dir.display());
    println!("RECORDING");
    tokio::time::sleep(Duration::from_secs(120)).await;
    panic!("the parent did not kill this process");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_killed_recording_is_repaired_on_the_next_start() {
    if !live() {
        return;
    }
    // AC-26.17: a real SIGKILL needs its own process.
    let dir = work_dir("engine-live-recording-kill");
    let mut child = Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--exact",
            "recording_until_killed",
            "--ignored",
            "--nocapture",
        ])
        .env(KILL_CHILD, &dir)
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the recording process");
    let mut lines = BufReader::new(child.stdout.take().expect("stdout")).lines();
    let mut data_dir = None;
    for line in lines.by_ref() {
        let line = line.expect("child output");
        if let Some(path) = line.strip_prefix("DATA_DIR=") {
            data_dir = Some(PathBuf::from(path));
        }
        if line == "RECORDING" {
            break;
        }
    }
    let started = Instant::now();
    let data_dir = data_dir.expect("the child did not start recording");
    tokio::time::sleep(Duration::from_secs(8)).await;
    // `Child::kill` sends SIGKILL: no destructor and no file close runs.
    child.kill().expect("kill");
    let recorded = started.elapsed();
    child.wait().expect("wait");

    let (_host, audio) = Host::start();
    let (engine, _events) = Engine::with_external_audio(
        &data_dir,
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
        audio,
    )
    .expect("engine after the kill");
    let repaired = engine.repair_interrupted_recordings();
    assert_eq!(repaired.len(), 1, "one recording to repair: {repaired:?}");
    let file = Wav::read(&repaired[0].path);
    assert_close(
        "repaired WAV length",
        file.seconds(),
        recorded.as_secs_f64(),
        1.0,
    );
    assert!(
        engine.repair_interrupted_recordings().is_empty(),
        "the repair ran twice"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_slow_disk_warns_keeps_voice_playing_and_reports_lost_audio() {
    if !live() {
        return;
    }
    // The hook is read from the environment, so the test runs again in its own process with
    // it set instead of changing this process's environment under the other tests.
    if std::env::var(WRITE_DELAY).is_err() {
        let status = Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "a_slow_disk_warns_keeps_voice_playing_and_reports_lost_audio",
                "--ignored",
                "--nocapture",
            ])
            .env(WRITE_DELAY, "3000")
            .status()
            .expect("start the slow-disk process");
        assert!(status.success(), "the slow-disk test failed");
        return;
    }
    // AC-26.19.
    let dir = work_dir("engine-live-recording-slow");
    let mut recorder = phone(&dir, "mc-rec-slow-a").await;
    let speaker = phone(&dir, "mc-rec-slow-b").await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let underruns = |phone: &Phone| {
        phone
            .engine
            .connection_stats(phone.server)
            .and_then(|s| s.audio)
            .map_or(0, |a| a.playback_underruns)
    };
    let before = underruns(&recorder);

    recorder
        .engine
        .start_recording(
            &dir.join("Recordings"),
            RecordingFormat::Wav,
            RecordingMode::Mixed,
        )
        .expect("start recording");
    let heard_from = recorder.host.played_len();
    speaker.host.speak(&speech());
    speaker.host.speak(&speech());
    // The own microphone's queue holds 2 s and the people's 2 s per person for 32 people, so
    // a 3 s write delay overflows the microphone's first: the recorder talks as well.
    recorder.host.speak(&speech());
    recorder.host.speak(&speech());
    wait_for(
        &mut recorder.events,
        "the slow-disk warning",
        WAIT,
        |e| match e {
            EngineEvent::RecordingChanged(Some(s)) if s.slow_disk => Some(()),
            _ => None,
        },
    )
    .await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let heard = recorder.host.played_from(heard_from);
    let level = rms(&heard);
    let after = underruns(&recorder);
    recorder.engine.stop_recording();
    let saved = saved(&mut recorder).await;

    eprintln!("playback level {level:.4}, underruns {before} -> {after}");
    assert!(level > 0.01, "voice stopped playing (level {level})");
    assert_eq!(after, before, "the slow disk caused playback underruns");
    assert!(
        saved.lost_audio,
        "the saved message does not mention lost audio"
    );
    assert!(saved.file.exists(), "nothing was saved");
}

/// FR-26.7, FR-26.5: the server is restarted with recording forbidden while Mumcord records.
/// Mumcord reconnects, stops and saves the recording with the reason, and does not set the flag
/// for the new session, so the server does not kick it ("Recording is not allowed on this
/// server") and the automatic reconnect cannot repeat that in a loop. It restarts the server,
/// so it needs a private instance and the command that restarts it with recording forbidden:
/// `MUMCORD_PROJECT=rec MUMCORD_PORT_BASE=65100 testenv/up.sh v15`, then
/// `MUMCORD_LIVE=1 MUMCORD_PORT_BASE=65100 MUMCORD_RECORDING_FORBID_CMD='ALLOW_RECORDING=false
/// MUMCORD_PROJECT=rec MUMCORD_PORT_BASE=65100 testenv/up.sh v15' cargo test -p mumcord-engine
/// --test live_recording a_server_restarted -- --ignored --nocapture`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "restarts a private testenv v15 (MUMCORD_LIVE=1, MUMCORD_RECORDING_FORBID_CMD)"]
async fn a_server_restarted_with_recording_forbidden_stops_it_without_a_kick_loop() {
    if !live() {
        return;
    }
    let Ok(forbid) = std::env::var(FORBID_CMD) else {
        eprintln!("skipped: set {FORBID_CMD} to restart a private test server");
        return;
    };
    let dir = work_dir("engine-live-recording-forbidden");
    let folder = dir.join("Recordings");
    let mut recorder = phone(&dir, "mc-rec-forbid").await;
    let server = recorder.server;
    recorder
        .engine
        .start_recording(&folder, RecordingFormat::Opus, RecordingMode::Mixed)
        .expect("start recording");
    // The flag is on the server well before the restart.
    tokio::time::sleep(Duration::from_secs(3)).await;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let status = tokio::task::spawn_blocking(move || {
        Command::new("sh")
            .arg("-c")
            .arg(&forbid)
            .current_dir(root)
            .stdout(Stdio::null())
            .status()
    })
    .await
    .expect("join")
    .expect("run the restart command");
    assert!(status.success(), "the restart command failed: {status}");

    let mut saved_at = None;
    let mut reconnected = false;
    let deadline = tokio::time::Instant::now() + RESTART_WAIT;
    loop {
        let until = saved_at.map_or(deadline, |at: tokio::time::Instant| at + STAY_CONNECTED);
        let Ok(event) = tokio::time::timeout_at(until, recorder.events.recv()).await else {
            break;
        };
        match event.expect("event stream open") {
            EngineEvent::RecordingSaved(saved) => {
                assert_eq!(saved.end, RecordingEnd::ServerRefused);
                assert!(saved.file.exists(), "nothing was saved");
                saved_at = Some(tokio::time::Instant::now());
            }
            EngineEvent::StateChanged(ConnState::Connected { server_id })
                if server_id == server =>
            {
                reconnected = true;
            }
            EngineEvent::StateChanged(ConnState::Disconnected { error }) => {
                panic!("Mumcord lost the server instead of reconnecting: {error:?}");
            }
            EngineEvent::UserUpserted(u) if u.recording && saved_at.is_some() => {
                panic!("the flag was set again after the recording stopped");
            }
            _ => {}
        }
    }
    assert!(
        saved_at.is_some(),
        "the recording did not stop after the restart"
    );
    assert!(reconnected, "Mumcord did not reconnect");
    assert!(recorder.engine.recording_status().is_none());
}
