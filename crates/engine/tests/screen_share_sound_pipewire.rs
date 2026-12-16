//! The share's sound against a real PipeWire with WirePlumber (FR-7.81, FR-7.82, FR-7.83),
//! playing test tones with `pw-play`. Runs only with `MUMCORD_PIPEWIRE_LIVE=1`, so `cargo test`
//! never makes noise on a desktop; skipped without a daemon or `pw-play`.
#![cfg(all(target_os = "linux", feature = "screen-capture"))]
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use mumcord_audio::{FRAME_SAMPLES, SAMPLE_RATE};
use mumcord_engine::screen_share::capture::SoundSource;
use mumcord_engine::screen_share::sound::linux::{
    PipeWireSound, SoundTarget, playback_streams, running,
};
use mumcord_engine::screen_share::sound::matcher::MatchedApp;

const LOW: f32 = 440.0;
const MID: f32 = 1000.0;
const HIGH: f32 = 2500.0;
/// Starts only after the capture did.
const LATE: f32 = 1600.0;

fn wanted() -> bool {
    if std::env::var("MUMCORD_PIPEWIRE_LIVE").as_deref() != Ok("1") {
        eprintln!("skipped: MUMCORD_PIPEWIRE_LIVE is not 1");
        return false;
    }
    if !running() || Command::new("pw-play").arg("--version").output().is_err() {
        eprintln!("skipped: no PipeWire or no pw-play");
        return false;
    }
    true
}

/// A 16-bit mono WAV of `hz` lasting `seconds`.
fn tone(path: &Path, hz: f32, seconds: u32) {
    let samples = SAMPLE_RATE * seconds;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + samples * 2).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(SAMPLE_RATE.to_le_bytes());
    wav.extend((SAMPLE_RATE * 2).to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((samples * 2).to_le_bytes());
    for n in 0..samples {
        let t = n as f32 / SAMPLE_RATE as f32;
        let v = (std::f32::consts::TAU * hz * t).sin() * 0.3;
        wav.extend(((v * f32::from(i16::MAX)) as i16).to_le_bytes());
    }
    std::fs::write(path, wav).unwrap();
}

/// `pw-play` outside this process tree (the shell exits, so it is re-parented): to
/// Mumcord it is another app. Returns its pid.
fn foreign_player(file: &Path, name: &str) -> u32 {
    foreign_player_as(Path::new("pw-play"), file, name)
}

/// [`foreign_player`] run as `program`, a link to `pw-play` under another binary name.
fn foreign_player_as(program: &Path, file: &Path, name: &str) -> u32 {
    let out = Command::new("sh")
        .arg("-c")
        .arg(format!(
            "'{}' -P '{{ application.name = {name} }}' '{}' >/dev/null 2>&1 & echo $!",
            program.display(),
            file.display()
        ))
        .output()
        .unwrap();
    String::from_utf8(out.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

/// `pw-play` as a child of this process: to Mumcord it is its own sound.
fn own_player(file: &Path) -> Child {
    Command::new("pw-play").arg(file).spawn().unwrap()
}

fn kill(pid: u32) {
    let _ = Command::new("kill").arg(pid.to_string()).status();
}

/// Relative power of `hz` in `samples` (Goertzel).
fn power(samples: &[f32], hz: f32) -> f32 {
    let coeff = 2.0 * (std::f32::consts::TAU * hz / SAMPLE_RATE as f32).cos();
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for x in samples {
        let s = x + coeff * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    (s1 * s1 + s2 * s2 - coeff * s1 * s2) / samples.len() as f32
}

/// Half a second of the capture, after `started` ran and the links settled.
fn record(target: SoundTarget, started: impl FnOnce()) -> Vec<f32> {
    let mut sound = PipeWireSound::start(target).unwrap();
    started();
    listen(&mut sound)
}

/// Half a second of `sound`, after the links settled.
fn listen(sound: &mut dyn SoundSource) -> Vec<f32> {
    let mut frame = [0.0; FRAME_SAMPLES];
    let settle = Instant::now() + Duration::from_millis(300);
    while Instant::now() < settle {
        sound.next_frame(&mut frame, Duration::from_millis(20));
    }
    let mut samples = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    while samples.len() < SAMPLE_RATE as usize / 2 && Instant::now() < deadline {
        if sound.next_frame(&mut frame, Duration::from_millis(50)) {
            samples.extend(frame);
        }
    }
    assert!(!sound.failed());
    samples
}

fn heard(samples: &[f32], hz: f32) -> bool {
    power(samples, hz) > 1.0
}

#[test]
fn desktop_and_app_sound_leave_mumcord_out() {
    if !wanted() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("mumcord-pw-live-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let files = [LOW, MID, HIGH, LATE].map(|hz| {
        let file = dir.join(format!("{hz}.wav"));
        tone(&file, hz, 8);
        file
    });
    let low = foreign_player(&files[0], "mumcord-test-low");
    let mid = foreign_player(&files[1], "mumcord-test-mid");
    let mut own = own_player(&files[2]);
    std::thread::sleep(Duration::from_millis(700));

    let streams = playback_streams().unwrap();
    let pids: Vec<_> = streams.iter().filter_map(|s| s.pid).collect();
    let mut late = None;
    let desktop = record(SoundTarget::Desktop, || {
        late = Some(foreign_player(&files[3], "mumcord-test-late"));
        std::thread::sleep(Duration::from_millis(500));
    });
    let app = record(
        SoundTarget::App(MatchedApp {
            app_name: Some("mumcord-test-low".into()),
            binary: None,
            icon_name: None,
            pids: vec![low],
        }),
        || {},
    );

    kill(low);
    kill(mid);
    late.into_iter().for_each(kill);
    let _ = own.kill();
    let _ = own.wait();
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        pids.contains(&low) && pids.contains(&mid),
        "foreign players listed"
    );
    assert!(
        !pids.contains(&own.id()),
        "Mumcord's own player never listed"
    );
    assert!(
        heard(&desktop, LOW) && heard(&desktop, MID),
        "desktop mixes both apps"
    );
    assert!(
        heard(&desktop, LATE),
        "a stream that starts during the share is added"
    );
    assert!(!heard(&desktop, HIGH), "desktop leaves Mumcord out");
    assert!(heard(&app, LOW), "the app is heard");
    assert!(!heard(&app, MID) && !heard(&app, HIGH), "only the app");
}

/// The window path of the capture files (FR-7.82, FR-7.83): a hint that matches one
/// app shares it right away; without one the list offers both apps, and the chosen
/// one is shared.
#[test]
fn a_window_share_takes_the_matched_or_the_chosen_app() {
    use mumcord_engine::screen_share::sound::pick;
    use mumcord_engine::screen_share::sound::{SoundOutcome, SoundRequest};

    if !wanted() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("mumcord-pw-window-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = Command::new("sh")
        .args(["-c", "command -v pw-play"])
        .output()
        .unwrap();
    let pw_play = String::from_utf8(out.stdout).unwrap();
    // Distinct binaries, so the players are two apps and not one app's two streams.
    let [p1, p2] = [(LOW, "mumcord-test-p1"), (MID, "mumcord-test-p2")].map(|(hz, name)| {
        let file = dir.join(format!("{hz}.wav"));
        tone(&file, hz, 8);
        let program = dir.join(name);
        std::os::unix::fs::symlink(pw_play.trim(), &program).unwrap();
        foreign_player_as(&program, &file, name)
    });
    std::thread::sleep(Duration::from_millis(700));

    let clear = pick::take(SoundRequest::Window, &["mumcord-test-p1"]);
    let SoundOutcome::Choose(listed) = pick::take(SoundRequest::Window, &[]) else {
        panic!("no hint asks the user");
    };
    let names: Vec<_> = listed.iter().map(|a| a.name.as_str().to_owned()).collect();
    let p2_id = listed
        .iter()
        .find(|a| a.name.as_str() == "mumcord-test-p2")
        .map(|a| a.id.clone())
        .unwrap();
    let SoundOutcome::Captured {
        source: mut matched,
        ..
    } = clear
    else {
        panic!("a clear hint captures the app");
    };
    let matched = listen(matched.as_mut());
    let Some(SoundOutcome::Captured {
        source: mut chosen, ..
    }) = pick::start_chosen(&p2_id).unwrap()
    else {
        panic!("the chosen app is captured");
    };
    let chosen = listen(chosen.as_mut());

    kill(p1);
    kill(p2);
    let _ = std::fs::remove_dir_all(&dir);

    assert!(names.iter().any(|n| n == "mumcord-test-p1") && names.len() >= 2);
    assert!(
        heard(&matched, LOW) && !heard(&matched, MID),
        "only the matched app"
    );
    assert!(
        heard(&chosen, MID) && !heard(&chosen, LOW),
        "only the chosen app"
    );
}
