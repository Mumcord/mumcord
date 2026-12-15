//! The audio exchange of phase C (spec 19, FR-19.51a … FR-19.51d): Mumcord's taps against the
//! helper's audio thread, here in the same process with callbacks written in Rust. The real
//! helper with the test plugin is covered in `plugin_process.rs`.
//!
//! The taps are driven like the audio threads drive them: one frame every 10 ms.

use std::slice;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mumcord_mumble_plugins::audio::serve::{AudioThread, Callbacks};
use mumcord_mumble_plugins::audio::{AudioBridge, AudioHub, FRAME_SAMPLES, SILENCE_FRAMES};

type Frame = [f32; FRAME_SAMPLES];

const FRAME: Duration = Duration::from_millis(10);

/// # Safety
/// `pcm` holds `samples × channels` values.
unsafe extern "C" fn halve_input(
    pcm: *mut i16,
    samples: u32,
    channels: u16,
    _rate: u32,
    _speech: bool,
) -> bool {
    // SAFETY: see the function contract.
    let pcm = unsafe { slice::from_raw_parts_mut(pcm, samples as usize * usize::from(channels)) };
    pcm.iter_mut().for_each(|s| *s /= 2);
    true
}

/// # Safety
/// `pcm` holds `samples × channels` values.
unsafe extern "C" fn halve_source(
    pcm: *mut f32,
    samples: u32,
    channels: u16,
    _rate: u32,
    _speech: bool,
    _user: u32,
) -> bool {
    // SAFETY: see the function contract.
    let pcm = unsafe { slice::from_raw_parts_mut(pcm, samples as usize * usize::from(channels)) };
    pcm.iter_mut().for_each(|s| *s /= 2.0);
    true
}

/// # Safety
/// `pcm` holds `samples × channels` values.
unsafe extern "C" fn halve_output(pcm: *mut f32, samples: u32, channels: u16, _rate: u32) -> bool {
    // SAFETY: see the function contract.
    let pcm = unsafe { slice::from_raw_parts_mut(pcm, samples as usize * usize::from(channels)) };
    pcm.iter_mut().for_each(|s| *s /= 2.0);
    true
}

/// Writes values Mumcord must never play: not numbers, and far out of range.
///
/// # Safety
/// `pcm` holds `samples × channels` values.
unsafe extern "C" fn break_output(pcm: *mut f32, samples: u32, channels: u16, _rate: u32) -> bool {
    // SAFETY: see the function contract.
    let pcm = unsafe { slice::from_raw_parts_mut(pcm, samples as usize * usize::from(channels)) };
    for (i, s) in pcm.iter_mut().enumerate() {
        *s = match i % 3 {
            0 => f32::NAN,
            1 => 5.0,
            _ => f32::NEG_INFINITY,
        };
    }
    true
}

/// Far over the budget and longer than a frame.
unsafe extern "C" fn slow_input(_: *mut i16, _: u32, _: u16, _: u32, _: bool) -> bool {
    std::thread::sleep(Duration::from_millis(20));
    false
}

/// Over the 2 ms budget but done well before the next frame: still a miss.
unsafe extern "C" fn over_budget_input(
    pcm: *mut i16,
    samples: u32,
    channels: u16,
    rate: u32,
    speech: bool,
) -> bool {
    std::thread::sleep(Duration::from_millis(4));
    // SAFETY: the caller's contract.
    unsafe { halve_input(pcm, samples, channels, rate, speech) }
}

struct Setup {
    hub: AudioHub,
    bridge: Arc<AudioBridge>,
    thread: Option<AudioThread>,
    _dir: tempfile::TempDir,
}

fn setup(callbacks: Callbacks) -> Setup {
    let dir = tempfile::tempdir().expect("a folder for the shared file");
    let bridge = Arc::new(AudioBridge::create_in(dir.path()).expect("the shared file"));
    let path = bridge.path().expect("a new bridge has its file");
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .expect("the shared file opens");
    // SAFETY: the callbacks are plain functions of this test.
    let thread = unsafe { AudioThread::start(&file, callbacks) }.expect("the audio thread");
    bridge.remove_file();
    bridge.activate(callbacks.lanes());
    let hub = AudioHub::default();
    assert!(hub.add(bridge.clone()));
    Setup {
        hub,
        bridge,
        thread: Some(thread),
        _dir: dir,
    }
}

fn level(frame: u64) -> f32 {
    // Different for every frame and exact in 16 bits after halving.
    (frame % 13 + 1) as f32 * 2048.0 / 32768.0
}

fn frame_of(value: f32) -> Frame {
    [value; FRAME_SAMPLES]
}

fn is(frame: &Frame, value: f32) -> bool {
    // 16-bit samples for the microphone round a little.
    frame.iter().all(|s| (s - value).abs() < 1e-4)
}

#[test]
fn without_a_plugin_the_audio_is_untouched() {
    let hub = AudioHub::default();
    let mut input = hub.input_tap();
    let mut mix = hub.mix_tap();
    for n in 0..5 {
        let original: Frame = std::array::from_fn(|i| (i as f32 * 0.001 + n as f32).sin() * 0.5);
        let mut mic = original;
        assert!(input.process(&mut mic, true));
        assert!(!input.process(&mut mic, false));
        let (mut voice, mut left, mut right) = (original, original, original);
        mix.begin();
        mix.source(0, 7, &mut voice);
        mix.end();
        mix.output(&mut left, &mut right);
        for frame in [mic, voice, left, right] {
            let same = frame
                .iter()
                .zip(&original)
                .all(|(a, b)| a.to_bits() == b.to_bits());
            assert!(same, "the audio changed without a plugin");
        }
    }
}

#[test]
fn the_microphone_comes_back_changed_one_frame_later() {
    let setup = setup(Callbacks {
        input: Some(halve_input),
        ..Callbacks::default()
    });
    let mut tap = setup.hub.input_tap();
    let mut first = frame_of(level(0));
    assert!(!tap.process(&mut first, true));
    assert!(is(&first, 0.0), "nothing came before the first frame");
    let mut halved = 0;
    for n in 1..50 {
        std::thread::sleep(FRAME);
        let mut frame = frame_of(level(n));
        let speech = tap.process(&mut frame, n % 2 == 0);
        // Speech flag and audio travel together: the flag of frame 0 was `true`.
        assert_eq!(speech, (n - 1) % 2 == 0);
        let previous = level(n - 1);
        if is(&frame, previous / 2.0) {
            halved += 1;
        } else {
            assert!(
                is(&frame, previous),
                "frame {n} is neither changed nor the original"
            );
        }
    }
    // A loaded test machine may let a frame pass unchanged now and then.
    assert!(halved >= 40, "only {halved} of 49 frames were changed");
    assert_eq!(setup.bridge.stats().misses(), 49 - halved);
}

#[test]
fn voices_and_the_mix_come_back_changed() {
    let setup = setup(Callbacks {
        source: Some(halve_source),
        output: Some(halve_output),
        ..Callbacks::default()
    });
    let mut tap = setup.hub.mix_tap();
    let (mut voices, mut mixes) = (0, 0);
    for n in 0..40 {
        std::thread::sleep(FRAME);
        let (mut voice, mut other) = (frame_of(level(n)), frame_of(level(n + 1)));
        tap.begin();
        tap.source(0, 7, &mut voice);
        tap.source(3, 9, &mut other);
        tap.end();
        let (mut left, mut right) = (frame_of(level(n)), frame_of(-level(n)));
        tap.output(&mut left, &mut right);
        if n == 0 {
            assert!(is(&voice, 0.0) && is(&left, 0.0) && is(&right, 0.0));
            continue;
        }
        if is(&voice, level(n - 1) / 2.0) && is(&other, level(n) / 2.0) {
            voices += 1;
        }
        if is(&left, level(n - 1) / 2.0) && is(&right, -level(n - 1) / 2.0) {
            mixes += 1;
        }
    }
    assert!(
        voices >= 32,
        "only {voices} of 39 voice frames were changed"
    );
    assert!(mixes >= 32, "only {mixes} of 39 mixes were changed");
}

#[test]
fn a_new_voice_in_a_slot_never_gets_the_previous_voice() {
    let setup = setup(Callbacks {
        source: Some(halve_source),
        ..Callbacks::default()
    });
    let mut tap = setup.hub.mix_tap();
    let mut voice = frame_of(0.5);
    tap.begin();
    tap.source(0, 7, &mut voice);
    tap.end();
    std::thread::sleep(FRAME);
    let mut newcomer = frame_of(0.25);
    tap.begin();
    tap.source(0, 8, &mut newcomer);
    tap.end();
    assert!(is(&newcomer, 0.0), "session 8 got audio of session 7");
}

#[test]
fn a_slow_plugin_never_holds_up_the_audio_thread() {
    let setup = setup(Callbacks {
        input: Some(slow_input),
        ..Callbacks::default()
    });
    let mut tap = setup.hub.input_tap();
    let mut worst = Duration::ZERO;
    for n in 0..60 {
        let mut frame = frame_of(level(n));
        let started = Instant::now();
        tap.process(&mut frame, true);
        worst = worst.max(started.elapsed());
        if n > 0 {
            assert!(is(&frame, level(n - 1)), "frame {n} did not pass unchanged");
        }
        std::thread::sleep(FRAME);
    }
    // Copying a frame takes microseconds; a wait for the plugin would take 20 ms.
    assert!(worst < Duration::from_millis(2), "a frame took {worst:?}");
    // Every frame but the first passed without the plugin.
    assert_eq!(setup.bridge.stats().misses(), 59);
}

#[test]
fn a_plugin_over_its_budget_is_bypassed_even_when_it_is_back_in_time() {
    let setup = setup(Callbacks {
        input: Some(over_budget_input),
        ..Callbacks::default()
    });
    let mut tap = setup.hub.input_tap();
    for n in 0..30 {
        let mut frame = frame_of(level(n));
        tap.process(&mut frame, true);
        if n > 0 {
            assert!(
                is(&frame, level(n - 1)),
                "frame {n} was not passed unchanged"
            );
        }
        std::thread::sleep(FRAME);
    }
    assert_eq!(setup.bridge.stats().misses(), 29);
}

#[test]
fn a_helper_that_stops_answering_stalls_the_lane_but_not_the_audio() {
    let mut setup = setup(Callbacks {
        input: Some(halve_input),
        ..Callbacks::default()
    });
    let mut tap = setup.hub.input_tap();
    let mut frame = frame_of(0.5);
    tap.process(&mut frame, true);
    std::thread::sleep(FRAME);
    tap.process(&mut frame, true);
    // The helper is gone; its last batch may or may not be finished.
    setup.thread = None;
    for n in 0..u64::from(SILENCE_FRAMES) + 5 {
        let mut frame = frame_of(level(n));
        tap.process(&mut frame, true);
        if n > 0 {
            assert!(is(&frame, level(n - 1)));
        }
    }
    assert!(setup.bridge.stats().stalled_frames() >= SILENCE_FRAMES);
}

#[test]
fn samples_a_plugin_breaks_are_cleaned() {
    let setup = setup(Callbacks {
        output: Some(break_output),
        ..Callbacks::default()
    });
    let mut tap = setup.hub.mix_tap();
    let mut cleaned = false;
    for _ in 0..20 {
        let (mut left, mut right) = (frame_of(0.5), frame_of(0.5));
        tap.begin();
        tap.end();
        tap.output(&mut left, &mut right);
        assert!(left.iter().chain(&right).all(|s| (-1.0..=1.0).contains(s)));
        cleaned |= left.iter().chain(&right).any(|&s| s == 1.0);
        std::thread::sleep(FRAME);
    }
    assert!(cleaned, "the plugin's result never arrived");
}

#[test]
fn a_lane_has_one_user_at_a_time() {
    let setup = setup(Callbacks {
        input: Some(halve_input),
        ..Callbacks::default()
    });
    let mut first = setup.hub.input_tap();
    let mut second = setup.hub.input_tap();
    let mut frame = frame_of(0.5);
    first.process(&mut frame, true);
    let mut other = frame_of(0.25);
    assert!(second.process(&mut other, true));
    assert!(
        is(&other, 0.25),
        "the second connection's audio was delayed or changed"
    );
    // Once the first lets go, the second takes over.
    drop(first);
    let mut other = frame_of(0.25);
    second.process(&mut other, true);
    assert!(is(&other, 0.0));
}

#[test]
fn a_removed_plugin_lets_the_audio_through_at_once_and_is_freed_off_the_audio_thread() {
    let setup = setup(Callbacks {
        input: Some(halve_input),
        ..Callbacks::default()
    });
    let mut tap = setup.hub.input_tap();
    let mut frame = frame_of(0.5);
    tap.process(&mut frame, true);
    setup.hub.remove(&setup.bridge);
    assert!(setup.hub.is_empty());
    let mut frame = frame_of(0.25);
    tap.process(&mut frame, true);
    assert!(
        is(&frame, 0.25),
        "audio was still delayed after the plugin left"
    );
    // The engine lets go of its copy too: the hub still keeps the bridge, so that no audio
    // thread could ever free it, and frees it when asked once nobody else holds it.
    let bridge = Arc::downgrade(&setup.bridge);
    let Setup {
        hub,
        bridge: engine,
        thread,
        _dir,
    } = setup;
    drop(engine);
    assert!(bridge.upgrade().is_some());
    hub.sweep();
    assert!(
        bridge.upgrade().is_none(),
        "the hub kept a bridge nobody uses"
    );
    drop(thread);
}

#[test]
fn a_deactivated_bridge_is_bypassed_and_counts_nothing() {
    let setup = setup(Callbacks {
        input: Some(halve_input),
        ..Callbacks::default()
    });
    setup.bridge.deactivate();
    let mut tap = setup.hub.input_tap();
    for n in 0..5 {
        let mut frame = frame_of(level(n));
        tap.process(&mut frame, true);
        assert!(is(&frame, level(n)));
    }
    assert_eq!(setup.bridge.stats().frames(), 0);
}
