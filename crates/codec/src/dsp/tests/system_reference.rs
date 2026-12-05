//! Offline tests of the system reference (specs/20, AC-20.1 to AC-20.8): no devices and no sound
//! server, only signals pushed into the two reference rings.

use super::*;
use crate::dsp::system_ref::{RETURN_FRAMES, STALL_FRAMES, Selector, Source};

/// Frames the own reference is ahead of the system reference when both are fed: the playback tap
/// sees a frame before the device plays it.
const OWN_AHEAD_FRAMES: usize = 3;
/// Extra sound after the last microphone frame, for the rounding of drift and for the tap.
const TAIL_FRAMES: usize = OWN_AHEAD_FRAMES + 2;

/// Frames of one run: six seconds, measured over the last one, as the echo test of the own
/// reference does.
const FRAMES: usize = 600;

/// Floor for the leak reduction without drift. Measured 30.4 dB at a lead of 0 ms and 44 to
/// 52 dB at 20, 80 and 150 ms (`measure_attenuation`); the floor is the lowest figure minus a
/// 6 dB margin, as specs/20 section 11.1 sets it, and above the 15 dB the specification demands.
const ATTENUATION_DB: f32 = 24.0;
/// Floor with the clocks 100 ppm apart: measured 28.4 dB or more, minus the same margin.
const DRIFT_ATTENUATION_DB: f32 = 22.0;
/// Floor with the clocks 1000 ppm apart, ten times what real devices show: measured 18.9 dB or
/// more, minus the same margin. The specification sets no figure for this case.
const EXTREME_DRIFT_ATTENUATION_DB: f32 = 13.0;

/// "Music" as specified: broadband noise plus a few tones, peaking at 0.3 of full scale.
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

/// A small room between loudspeaker and microphone: direct sound, three reflections and a
/// loudspeaker that loses treble.
fn room(input: &[f32]) -> Vec<f32> {
    const TAPS: [(usize, f32); 4] = [(0, 1.0), (149, 0.4), (350, -0.25), (624, 0.15)];
    let mut low_pass = 0.0f32;
    (0..input.len())
        .map(|i| {
            let sum: f32 = TAPS
                .iter()
                .filter(|(delay, _)| i >= *delay)
                .map(|(delay, gain)| gain * input[i - delay])
                .sum();
            low_pass += 0.5 * (sum - low_pass);
            low_pass
        })
        .collect()
}

/// What the microphone hears of `played`: half level, `lead_ms` later, sampled by a microphone
/// clock that runs `drift_ppm` faster than the output device (linear interpolation).
fn leak(played: &[f32], lead_ms: f32, drift_ppm: f32) -> Vec<f32> {
    leak_of(played, FRAMES, lead_ms, drift_ppm)
}

fn leak_of(played: &[f32], frames: usize, lead_ms: f32, drift_ppm: f32) -> Vec<f32> {
    let lead = lead_ms * SAMPLE_RATE as f32 / 1000.0;
    let ratio = 1.0 / (1.0 + f64::from(drift_ppm) * 1e-6);
    (0..frames * FRAME_SAMPLES)
        .map(|k| {
            let position = k as f64 * ratio - f64::from(lead);
            if position < 0.0 {
                return 0.0;
            }
            let index = position as usize;
            let fraction = (position - index as f64) as f32;
            match (played.get(index), played.get(index + 1)) {
                (Some(a), Some(b)) => 0.5 * (a + fraction * (b - a)),
                _ => 0.0,
            }
        })
        .collect()
}

/// Which ring receives the played sound.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Feed {
    System,
    Own,
    /// Both, the own ring [`OWN_AHEAD_FRAMES`] earlier, as with a real capture.
    Both,
}

struct Rig {
    chain: DspChain,
    own: EchoRefProducer,
    system: EchoRefProducer,
    /// Device frames handed out so far.
    pushed: usize,
}

impl Rig {
    /// Echo cancellation only, so nothing but the canceller is measured.
    fn new(option: bool) -> Self {
        let controls = Arc::new(DspControls::default());
        controls.set_echo_cancellation(true);
        controls.set_noise_suppression(false);
        controls.set_auto_gain(false);
        controls.set_system_echo_reference(option);
        let (own, own_consumer) = echo_reference();
        let (system, system_consumer) = echo_reference();
        Self {
            chain: DspChain::new(controls, own_consumer).with_system_reference(system_consumer),
            own,
            system,
            pushed: 0,
        }
    }

    fn controls(&self) -> &DspControls {
        self.chain.controls()
    }

    /// Processes microphone frame `index`. Before it, every frame the output device has
    /// finished by then goes to the rings of `feed`; with drift that is sometimes none and
    /// sometimes two, as with two real devices.
    fn step(
        &mut self,
        index: usize,
        played: &[f32],
        mic: &[f32],
        drift_ppm: f32,
        feed: Feed,
    ) -> Frame {
        let ratio = 1.0 / (1.0 + f64::from(drift_ppm) * 1e-6);
        let due = ((index + 1) as f64 * ratio + 1e-9) as usize;
        while self.pushed < due {
            let frame = |ahead: usize| {
                played[(self.pushed + ahead) * FRAME_SAMPLES..]
                    .first_chunk::<FRAME_SAMPLES>()
                    .expect("played sound covers the run")
            };
            match feed {
                Feed::System => {
                    self.system.push(frame(0));
                }
                Feed::Own => {
                    self.own.push(frame(0));
                }
                Feed::Both => {
                    self.system.push(frame(0));
                    self.own.push(frame(OWN_AHEAD_FRAMES));
                }
            }
            self.pushed += 1;
        }
        let mut out = [0.0; FRAME_SAMPLES];
        let frame = mic[index * FRAME_SAMPLES..]
            .first_chunk::<FRAME_SAMPLES>()
            .expect("microphone frame");
        self.chain.process(frame, &mut out);
        out
    }

    fn run(&mut self, played: &[f32], mic: &[f32], drift_ppm: f32, feed: Feed) -> Vec<f32> {
        let mut out = Vec::with_capacity(mic.len());
        for index in 0..mic.len() / FRAME_SAMPLES {
            out.extend_from_slice(&self.step(index, played, mic, drift_ppm, feed));
        }
        out
    }
}

fn played_music() -> Vec<f32> {
    music((FRAMES + TAIL_FRAMES) * FRAME_SAMPLES)
}

/// Reduction of the leak in the last second, in dB.
fn reduction(feed: Feed, played: &[f32], mic: &[f32], drift_ppm: f32) -> f32 {
    let out = Rig::new(true).run(played, mic, drift_ppm, feed);
    db(energy(last_seconds(mic, 1.0)) / energy(last_seconds(&out, 1.0)))
}

/// Energy of the samples of the last second at which the 4 Hz syllable rhythm of
/// [`speech_like`] is `talking` (well inside a syllable) or not (well inside a pause).
fn syllable_energy(samples: &[f32], talking: bool) -> f32 {
    let start = samples.len() - SAMPLE_RATE as usize;
    let picked: Vec<f32> = samples[start..]
        .iter()
        .enumerate()
        .filter(|(i, _)| {
            let rhythm = (2.0 * PI * 4.0 * (start + i) as f32 / SAMPLE_RATE as f32).sin();
            if talking { rhythm > 0.5 } else { rhythm < -0.5 }
        })
        .map(|(_, sample)| *sample)
        .collect();
    energy(&picked)
}

/// Prints the measured reduction for every lead, drift and room. The thresholds of the tests
/// below are these figures minus a 6 dB margin (specs/20, section 11.1). Run with
/// `cargo test -p mumcord-codec --lib measure_attenuation -- --ignored --nocapture`.
#[test]
#[ignore = "measurement, prints a table"]
fn measure_attenuation() {
    let played = played_music();
    let roomy = room(&played);
    println!("lead ms | drift ppm | room | system dB | own dB");
    for lead in [0.0, 20.0, 80.0, 150.0] {
        for drift in [0.0, 100.0, -100.0, 1000.0, -1000.0] {
            for (name, source) in [("no", &played), ("yes", &roomy)] {
                let mic = leak(source, lead, drift);
                println!(
                    "{lead:7} | {drift:9} | {name:4} | {:9.1} | {:6.1}",
                    reduction(Feed::System, &played, &mic, drift),
                    reduction(Feed::Own, &played, &mic, drift),
                );
            }
        }
    }
}

/// AC-20.1 and AC-20.2: music of another application is removed through the system reference,
/// for every supported lead of the reference, and as well as through the own reference.
#[test]
fn system_reference_removes_the_leak() {
    let played = played_music();
    for lead in [0.0, 20.0, 80.0, 150.0] {
        let mic = leak(&played, lead, 0.0);
        let system = reduction(Feed::System, &played, &mic, 0.0);
        let own = reduction(Feed::Own, &played, &mic, 0.0);
        println!("lead {lead} ms: system {system:.1} dB, own {own:.1} dB");
        assert!(
            system >= ATTENUATION_DB,
            "lead {lead} ms: leak only reduced by {system:.1} dB"
        );
        assert!(
            system >= own - 3.0,
            "lead {lead} ms: {system:.1} dB with the system reference, {own:.1} dB with the own"
        );
    }
}

/// The same through a small room: reflections and a loudspeaker that loses treble.
#[test]
fn system_reference_removes_a_filtered_leak() {
    let played = played_music();
    let mic = leak(&room(&played), 20.0, 0.0);
    let system = reduction(Feed::System, &played, &mic, 0.0);
    println!("filtered leak: {system:.1} dB");
    assert!(system >= ATTENUATION_DB, "only reduced by {system:.1} dB");
}

/// Microphone and output device run on different clocks (section 6.2): the reference then
/// delivers a frame more or less now and then. 100 ppm is what real devices show, 1000 ppm is
/// far beyond them.
#[test]
fn clock_drift_keeps_the_leak_removed() {
    let played = played_music();
    let roomy = room(&played);
    for (drift, floor) in [
        (100.0, DRIFT_ATTENUATION_DB),
        (-100.0, DRIFT_ATTENUATION_DB),
        (1000.0, EXTREME_DRIFT_ATTENUATION_DB),
        (-1000.0, EXTREME_DRIFT_ATTENUATION_DB),
    ] {
        for lead in [0.0, 20.0, 150.0] {
            for source in [&played, &roomy] {
                let mic = leak(source, lead, drift);
                let system = reduction(Feed::System, &played, &mic, drift);
                assert!(
                    system >= floor,
                    "drift {drift} ppm, lead {lead} ms: only reduced by {system:.1} dB"
                );
            }
        }
    }
}

/// AC-20.3: the voice of the user survives while the music is removed. The canceller changes
/// the phase of what it passes, so levels are compared instead of samples: the voice inside its
/// syllables against what the chain makes of the voice alone, the music in the pauses between
/// them, and the music while the voice sounds in a band the voice does not reach.
#[test]
fn speech_survives_next_to_the_leak() {
    let played = played_music();
    let music_leak = leak(&played, 20.0, 0.0);
    let speech = speech_like(music_leak.len(), 0.3);
    let mic: Vec<f32> = music_leak.iter().zip(&speech).map(|(m, s)| m + s).collect();
    let (mut alone, _reference) = chain_with(true, false, false);
    let clean = run(&mut alone, &speech);
    let treble = |samples: &[f32]| band_pass(samples, 8000.0, 2.0);
    assert!(
        syllable_energy(&treble(&clean), true) < 0.01 * syllable_energy(&treble(&music_leak), true),
        "the treble band must hold music only"
    );

    for feed in [Feed::System, Feed::Own] {
        let out = Rig::new(true).run(&played, &mic, 0.0, feed);
        let speech_loss = db(syllable_energy(&clean, true) / syllable_energy(&out, true));
        let music_in_pauses =
            db(syllable_energy(&music_leak, false) / syllable_energy(&out, false));
        let music_under_speech =
            db(syllable_energy(&treble(&music_leak), true) / syllable_energy(&treble(&out), true));
        println!(
            "speech reduced by {speech_loss:.1} dB, music by {music_in_pauses:.1} dB in the \
             pauses and by {music_under_speech:.1} dB under the voice"
        );
        assert!(speech_loss <= 3.0, "speech reduced by {speech_loss:.1} dB");
        assert!(
            music_in_pauses >= 10.0,
            "music in the pauses only reduced by {music_in_pauses:.1} dB"
        );
        assert!(
            music_under_speech >= 10.0,
            "music under the voice only reduced by {music_under_speech:.1} dB"
        );
    }
}

/// AC-20.4: with the option off the system ring is drained and ignored, sample for sample.
#[test]
fn option_off_changes_nothing() {
    let played = played_music();
    let mic = leak(&played, 20.0, 0.0);
    let frames = &mic[..200 * FRAME_SAMPLES];

    let (mut plain, _reference) = chain_with(true, false, false);
    let expected = run(&mut plain, frames);

    let mut rig = Rig::new(false);
    let out = rig.run(&played, frames, 0.0, Feed::System);
    assert!(
        out == expected,
        "the unused system reference changed the output"
    );
    assert!(!rig.controls().system_reference_active());
    assert_eq!(rig.controls().system_reference_frames(), 0);
    assert_eq!(
        rig.system.dropped(),
        0,
        "the unused ring must still be drained"
    );
}

/// FR-20.2: without echo cancellation, or in low-latency mode, the option has no effect.
#[test]
fn option_needs_echo_cancellation_and_normal_latency() {
    let played = played_music();
    let mic = leak(&played, 20.0, 0.0);
    let frames = &mic[..50 * FRAME_SAMPLES];
    for low_latency in [false, true] {
        let mut rig = Rig::new(true);
        rig.controls().set_echo_cancellation(low_latency);
        rig.controls().set_low_latency(low_latency);
        let out = rig.run(&played, frames, 0.0, Feed::System);
        assert!(out == frames, "the signal must pass untouched");
        assert!(!rig.controls().system_reference_active());
        assert_eq!(rig.controls().system_reference_frames(), 0);
        assert_eq!(rig.system.dropped(), 0);
    }
}

/// The rule of FR-20.11 on its own.
#[test]
fn selector_follows_the_counting_rule() {
    let mut selector = Selector::default();
    // No capture: the own reference, for ever.
    for _ in 0..1000 {
        assert_eq!(selector.update(0), Source::Own);
    }
    // A capture that starts is used from its first frame.
    assert_eq!(selector.update(1), Source::System);
    // Gaps shorter than the stall limit do not matter, however often they come.
    for _ in 0..10 {
        for _ in 0..STALL_FRAMES - 1 {
            assert_eq!(selector.update(0), Source::System);
        }
        assert_eq!(selector.update(2), Source::System);
    }
    // The stall limit is exact.
    for _ in 0..STALL_FRAMES - 1 {
        assert_eq!(selector.update(0), Source::System);
    }
    assert_eq!(selector.update(0), Source::Own);
    // The way back needs the full count of delivered frames ...
    for _ in 0..RETURN_FRAMES {
        assert_eq!(selector.update(1), Source::Own);
    }
    assert_eq!(selector.update(1), Source::System);
    // ... which a capture delivering in bursts reaches as well ...
    for _ in 0..STALL_FRAMES {
        selector.update(0);
    }
    for _ in 0..RETURN_FRAMES / 4 {
        assert_eq!(selector.update(4), Source::Own);
        assert_eq!(selector.update(0), Source::Own);
    }
    assert_eq!(selector.update(4), Source::System);
    // ... and a new stall starts the count again.
    for _ in 0..STALL_FRAMES {
        selector.update(0);
    }
    for _ in 0..RETURN_FRAMES - 1 {
        assert_eq!(selector.update(1), Source::Own);
    }
    for _ in 0..STALL_FRAMES {
        assert_eq!(selector.update(0), Source::Own);
    }
    for _ in 0..RETURN_FRAMES {
        assert_eq!(selector.update(1), Source::Own);
    }
    assert_eq!(selector.update(1), Source::System);
}

/// AC-20.5: a capture that stops is replaced by the own reference after exactly 20 frames, the
/// leak the own reference knows is cancelled again, and a capture that comes back is used again
/// after 100 delivered frames.
#[test]
fn stalled_system_reference_falls_back_and_returns() {
    const STOP: usize = 400;
    const FALLBACK: usize = STOP + STALL_FRAMES as usize - 1;
    const RESUME: usize = FALLBACK + 301;
    const BACK: usize = RESUME + RETURN_FRAMES as usize;
    const END: usize = BACK + 100;

    let played = music((END + TAIL_FRAMES) * FRAME_SAMPLES);
    let mic = leak_of(&played, END, 20.0, 0.0);
    let mut rig = Rig::new(true);
    let mut out = Vec::with_capacity(mic.len());
    for index in 0..END {
        // The own reference never stops (FR-20.12); here it carries the same sound at the same
        // time, so the leak stays the one the canceller has to remove.
        let feed = if (STOP..RESUME).contains(&index) {
            Feed::Own
        } else {
            Feed::System
        };
        if feed == Feed::System {
            rig.own.push(
                played[rig.pushed * FRAME_SAMPLES..]
                    .first_chunk::<FRAME_SAMPLES>()
                    .expect("frame"),
            );
        }
        out.extend_from_slice(&rig.step(index, &played, &mic, 0.0, feed));
        let active = rig.controls().system_reference_active();
        let expected = !(FALLBACK..BACK).contains(&index);
        assert_eq!(active, expected, "frame {index}");
        assert_eq!(
            rig.controls().system_reference_fallbacks(),
            u32::from(index >= FALLBACK),
            "frame {index}"
        );
    }
    // Frames fed to the canceller: all up to the stop, and all from the return on.
    assert_eq!(
        rig.controls().system_reference_frames(),
        (STOP + END - BACK) as u64
    );
    let third_second = (FALLBACK + 200) * FRAME_SAMPLES..(FALLBACK + 300) * FRAME_SAMPLES;
    let cancelled = db(energy(&mic[third_second.clone()]) / energy(&out[third_second]));
    println!("three seconds after the fallback: {cancelled:.1} dB");
    assert!(cancelled >= 10.0, "only reduced by {cancelled:.1} dB");
    let after_return = db(energy(last_seconds(&mic, 1.0)) / energy(last_seconds(&out, 1.0)));
    println!("after the return: {after_return:.1} dB");
    assert!(after_return >= 10.0, "only reduced by {after_return:.1} dB");
}

/// AC-20.6: while the system reference delivers, the own reference is drained and ignored, so
/// sound that both hold is not counted twice.
#[test]
fn own_reference_is_ignored_while_the_system_reference_delivers() {
    let played = played_music();
    let mic = leak(&played, 20.0, 0.0);
    let frames = &mic[..300 * FRAME_SAMPLES];
    let only_system = Rig::new(true).run(&played, frames, 0.0, Feed::System);
    let mut rig = Rig::new(true);
    let both = rig.run(&played, frames, 0.0, Feed::Both);
    assert!(
        both == only_system,
        "the own reference reached the canceller"
    );
    assert_eq!(
        rig.own.dropped(),
        0,
        "the unused ring must still be drained"
    );
}

/// Only own reference frames that carry sound count as Mumcord playing, whichever reference
/// feeds the canceller.
#[test]
fn own_playback_with_sound_is_counted() {
    let mut rig = Rig::new(true);
    let mut out = [0.0; FRAME_SAMPLES];
    assert!(rig.own.push(&[0.0; FRAME_SAMPLES]));
    assert!(rig.own.push(&[0.25; FRAME_SAMPLES]));
    assert!(rig.system.push(&[0.25; FRAME_SAMPLES]));
    rig.chain.process(&[0.0; FRAME_SAMPLES], &mut out);
    assert_eq!(rig.controls().own_reference_signal_frames(), 1);
    assert!(rig.own.push(&[-0.25; FRAME_SAMPLES]));
    rig.chain.process(&[0.0; FRAME_SAMPLES], &mut out);
    assert_eq!(rig.controls().own_reference_signal_frames(), 2);
}

/// Steady-state allocations per frame with the rings of `feed` delivering.
fn allocations_with(option: bool, echo_cancellation: bool, feed: Feed) -> usize {
    let played = music((400 + TAIL_FRAMES) * FRAME_SAMPLES);
    let mic = leak_of(&played, 400, 20.0, 0.0);
    let mut rig = Rig::new(option);
    rig.controls().set_echo_cancellation(echo_cancellation);
    let mut before = 0;
    for index in 0..400 {
        // The first second is warm-up: lazily sized buffers settle.
        if index == 100 {
            before = allocations();
        }
        rig.step(index, &played, &mic, 0.0, feed);
    }
    allocations() - before
}

/// AC-20.7: the system reference adds no allocation to the send path. Its own code (ring,
/// selection rule, counters) allocates nothing; with the canceller running, the count is exactly
/// the one `sonora` already has with the own reference (see `processing_does_not_allocate`).
#[test]
fn system_reference_does_not_allocate() {
    assert_eq!(allocations_with(true, false, Feed::Both), 0);
    assert_eq!(allocations_with(false, false, Feed::Both), 0);
    let own = allocations_with(false, true, Feed::Own);
    let system = allocations_with(true, true, Feed::System);
    println!("allocations in 300 frames: own reference {own}, system reference {system}");
    assert_eq!(
        system, own,
        "the system reference allocates in the send path"
    );
}

/// AC-20.7 and FR-20.9: a full ring drops the new frame, counts it and returns at once.
#[test]
fn full_system_ring_drops_new_frames() {
    let (mut producer, mut consumer) = echo_reference();
    let mut frame = [0.0; FRAME_SAMPLES];
    for index in 0..20 {
        frame[0] = index as f32;
        assert!(producer.push(&frame), "frame {index} fits");
    }
    for dropped in 1..=5 {
        frame[0] = 99.0;
        assert!(!producer.push(&frame));
        assert_eq!(producer.dropped(), dropped);
    }
    // The queued frames are untouched: the oldest 200 ms, in order.
    for index in 0..20 {
        assert!(consumer.pop(&mut frame));
        assert_eq!(frame[0], index as f32);
    }
    assert!(!consumer.pop(&mut frame));
    assert_eq!(consumer.dropped(), 5);
}

fn percentile(sorted: &[Duration], percent: usize) -> Duration {
    sorted[(sorted.len() * percent / 100).min(sorted.len() - 1)]
}

/// AC-20.8, measured rather than asserted: wall-clock limits are flaky on shared CI runners.
/// Prints the cost of the hand-over (one push per 10 ms frame) and of the send path per frame
/// with the option off and on, both rings delivering in both runs. Run in release:
/// `cargo test --release -p mumcord-codec --lib measure_cpu_budget -- --ignored --nocapture`.
/// Budget of specs/20, section 9: hand-over at most 200 µs at the 99th percentile, send path at
/// most 50 µs slower in the median.
#[test]
#[ignore = "measurement, prints timings"]
fn measure_cpu_budget() {
    const RUNS: usize = 3000;
    let played = music((RUNS + TAIL_FRAMES) * FRAME_SAMPLES);
    let mic = leak_of(&played, RUNS, 20.0, 0.0);

    let (mut producer, mut consumer) = echo_reference();
    let mut scratch = [0.0; FRAME_SAMPLES];
    let mut pushes: Vec<Duration> = played
        .as_chunks::<FRAME_SAMPLES>()
        .0
        .iter()
        .map(|frame| {
            let started = Instant::now();
            producer.push(frame);
            let elapsed = started.elapsed();
            consumer.pop(&mut scratch);
            elapsed
        })
        .collect();
    pushes.sort();
    println!(
        "hand-over per frame: median {:?}, 99th percentile {:?}",
        percentile(&pushes, 50),
        percentile(&pushes, 99)
    );

    let mut medians = [Duration::ZERO; 2];
    for (option, median) in [false, true].into_iter().zip(&mut medians) {
        let mut rig = Rig::new(option);
        let mut times: Vec<Duration> = (0..RUNS)
            .map(|index| {
                let started = Instant::now();
                rig.step(index, &played, &mic, 0.0, Feed::Both);
                started.elapsed()
            })
            .collect();
        times.sort();
        *median = percentile(&times, 50);
        println!(
            "send path per frame, option {}: median {:?}, 99th percentile {:?}",
            if option { "on" } else { "off" },
            median,
            percentile(&times, 99)
        );
    }
    println!(
        "send path median with the option on: {:+.1} µs",
        (medians[1].as_secs_f64() - medians[0].as_secs_f64()) * 1e6
    );
}
