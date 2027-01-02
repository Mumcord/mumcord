use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;
use crate::SAMPLE_RATE;
use crate::jitter::tests::{TestPacket, tone_packets, tone_packets_at};

const FRAME_MS: u64 = 10;

fn packet(session: u32, p: &TestPacket, via_listener: bool) -> VoicePacket {
    VoicePacket::new(
        session,
        p.seq,
        &p.payload,
        p.is_last,
        via_listener,
        Instant::now(),
    )
    .expect("payload fits")
}

struct Speech<'a> {
    session: u32,
    packets: &'a [TestPacket],
    start_ms: u64,
    via_listener: bool,
}

/// Feeds every speaker's packets on a clean 20 ms schedule and mixes until
/// `end_ms`. Returns the mixed (mono) output and the talk events with their time.
fn run(
    mixer: &mut Mixer,
    speech: &[Speech<'_>],
    mix_in: Option<&Frame>,
    end_ms: u64,
) -> (Vec<f32>, Vec<(u64, TalkEvent)>) {
    let (left, right, events) = run_stereo(mixer, speech, &[], mix_in, end_ms);
    assert_eq!(left, right, "voices without position play centered");
    (left, events)
}

/// [`run`] with speaker positions (session, position); returns both channels.
fn run_stereo(
    mixer: &mut Mixer,
    speech: &[Speech<'_>],
    positions: &[(u32, [f32; 3])],
    mix_in: Option<&Frame>,
    end_ms: u64,
) -> (Vec<f32>, Vec<f32>, Vec<(u64, TalkEvent)>) {
    let mut out = Vec::new();
    let mut out_right = Vec::new();
    let mut events = Vec::new();
    let mut frame = [0.0; FRAME_SAMPLES];
    let mut right = [0.0; FRAME_SAMPLES];
    let mut now = 0;
    while now < end_ms {
        for s in speech {
            let first_seq = s.packets[0].seq;
            for p in s.packets {
                let arrival = s.start_ms + (p.seq - first_seq) * FRAME_MS + 1;
                if arrival + FRAME_MS > now && arrival <= now {
                    let position = positions
                        .iter()
                        .find(|(session, _)| *session == s.session)
                        .map(|(_, p)| *p);
                    let pkt = packet(s.session, p, s.via_listener).with_position(position);
                    mixer.push_packet(&pkt, arrival);
                }
            }
        }
        mixer.mix(&mut frame, &mut right, mix_in, now, &mut |e| {
            events.push((now, e))
        });
        out.extend_from_slice(&frame);
        out_right.extend_from_slice(&right);
        now += FRAME_MS;
    }
    (out, out_right, events)
}

/// [`run`] for one stretch of time, so a test can change the mixer in between.
fn run_from(mixer: &mut Mixer, speech: &[Speech<'_>], from_ms: u64, end_ms: u64) -> Vec<f32> {
    let mut out = Vec::new();
    let mut frame = [0.0; FRAME_SAMPLES];
    let mut right = [0.0; FRAME_SAMPLES];
    let mut now = from_ms;
    while now < end_ms {
        for s in speech {
            let first_seq = s.packets[0].seq;
            for p in s.packets {
                let arrival = s.start_ms + (p.seq - first_seq) * FRAME_MS + 1;
                if arrival + FRAME_MS > now && arrival <= now {
                    mixer.push_packet(&packet(s.session, p, s.via_listener), arrival);
                }
            }
        }
        mixer.mix(&mut frame, &mut right, None, now, &mut |_| {});
        out.extend_from_slice(&frame);
        now += FRAME_MS;
    }
    out
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

/// RMS of the steady middle of a one-second burst starting at 0 ms.
fn steady_rms(out: &[f32]) -> f32 {
    rms(&out[200 * 48..800 * 48])
}

fn one_speaker(configure: impl FnOnce(&mut Mixer), via_listener: bool) -> Vec<f32> {
    speaker_at(0.4, configure, via_listener)
}

/// The session of [`speaker_at`]'s speaker.
const SESSION: u32 = 7;

/// One speaker playing a tone with peak `amplitude`.
fn speaker_at(amplitude: f32, configure: impl FnOnce(&mut Mixer), via_listener: bool) -> Vec<f32> {
    let packets = tone_packets_at(amplitude, 50, 0);
    let mut mixer = Mixer::new().expect("mixer");
    configure(&mut mixer);
    let speech = [Speech {
        session: SESSION,
        packets: &packets,
        start_ms: 0,
        via_listener,
    }];
    run(&mut mixer, &speech, None, 1_200).0
}

/// Loudness change of the steady tone in dB relative to `normal`.
fn db(level: f32, normal: f32) -> f32 {
    20.0 * (level / normal).log10()
}

#[test]
fn volume_follows_a_perceptual_curve_and_mute_silences() {
    let normal = steady_rms(&one_speaker(|_| {}, false));
    let full = steady_rms(&one_speaker(|m| assert!(m.set_volume(7, 1.0)), false));
    let half = steady_rms(&one_speaker(|m| assert!(m.set_volume(7, 0.5)), false));
    let quarter = steady_rms(&one_speaker(|m| assert!(m.set_volume(7, 0.25)), false));
    let muted = steady_rms(&one_speaker(|m| assert!(m.set_muted(7, true)), false));
    let zero = steady_rms(&one_speaker(|m| assert!(m.set_volume(7, 0.0)), false));
    assert!(normal > 0.2, "tone audible: {normal}");
    assert!(db(full, normal).abs() < 0.1, "100 % is unity");
    // A linear slider only takes 6 dB off at 50 %, which is barely audible.
    assert!(
        (db(half, normal) + 18.0).abs() < 0.5,
        "50 %: {} dB",
        db(half, normal)
    );
    assert!(
        (db(quarter, normal) + 36.0).abs() < 1.0,
        "25 %: {} dB",
        db(quarter, normal)
    );
    assert_eq!(muted, 0.0);
    assert_eq!(zero, 0.0);
}

#[test]
fn volume_boosts_a_quiet_speaker_by_18_db_at_200_percent() {
    let normal = steady_rms(&speaker_at(0.04, |_| {}, false));
    let double = steady_rms(&speaker_at(0.04, |m| assert!(m.set_volume(7, 2.0)), false));
    let over = steady_rms(&speaker_at(0.04, |m| assert!(m.set_volume(7, 9.0)), false));
    assert!(
        (db(double, normal) - 18.0).abs() < 0.5,
        "200 %: {} dB",
        db(double, normal)
    );
    assert!((db(over, normal) - 18.0).abs() < 0.5, "clamped to 200 %");
}

#[test]
fn listener_audio_is_silent_until_the_speaker_gets_a_listen_gain() {
    // Followed-only channels stay muted (FR-1.31, FR-17.3).
    assert_eq!(steady_rms(&one_speaker(|_| {}, true)), 0.0);
    let normal = steady_rms(&one_speaker(|_| {}, false));
    let listened = |configure: fn(&mut Mixer)| steady_rms(&one_speaker(configure, true));
    // A listened channel plays at the level of the own channel.
    let heard = listened(|m| assert!(m.set_listen_gain(SESSION, 1.0, false)));
    assert!((db(heard, normal)).abs() < 0.5, "{heard} vs {normal}");
    // It multiplies with the person's volume, and a local mute wins.
    let quieter = listened(|m| {
        m.set_listen_gain(SESSION, 1.0, false);
        m.set_volume(SESSION, 0.5);
    });
    assert!((db(quieter, normal) + 18.0).abs() < 1.0, "{quieter}");
    let muted = listened(|m| {
        m.set_listen_gain(SESSION, 1.0, false);
        m.set_muted(SESSION, true);
    });
    assert_eq!(muted, 0.0);
    // Switching it back off silences the speaker again.
    let off = listened(|m| {
        m.set_listen_gain(SESSION, 1.0, false);
        m.set_listen_gain(SESSION, 0.0, false);
    });
    assert_eq!(off, 0.0);
}

#[test]
fn the_listen_gain_never_touches_audio_from_the_own_channel() {
    let normal = steady_rms(&one_speaker(|_| {}, false));
    let with_gain = steady_rms(&one_speaker(
        |m| assert!(m.set_listen_gain(SESSION, 0.0, false)),
        false,
    ));
    assert_eq!(normal, with_gain);
}

#[test]
fn a_listened_channels_volume_uses_the_slider_curve_and_multiplies_with_the_person() {
    // FR-17.21: the channel volume is given to the mixer as the gain of `volume_gain`.
    let quiet = |configure: fn(&mut Mixer)| steady_rms(&speaker_at(0.04, configure, true));
    let normal = quiet(|m| assert!(m.set_listen_gain(SESSION, volume_gain(1.0), false)));
    let half = quiet(|m| assert!(m.set_listen_gain(SESSION, volume_gain(0.5), false)));
    let boosted = quiet(|m| assert!(m.set_listen_gain(SESSION, volume_gain(1.5), false)));
    assert!((db(half, normal) + 18.0).abs() < 0.5, "50 %: {half}");
    assert!((db(boosted, normal) - 10.6).abs() < 0.5, "150 %: {boosted}");
    // FR-17.19: channel at 50 % and person at 50 % is quieter than either alone.
    let both = quiet(|m| {
        m.set_listen_gain(SESSION, volume_gain(0.5), false);
        m.set_volume(SESSION, 0.5);
    });
    assert!((db(both, normal) + 36.0).abs() < 1.0, "both: {both}");
    // FR-17.20: 0 % is silent.
    assert_eq!(
        quiet(|m| assert!(m.set_listen_gain(SESSION, 0.0, false))),
        0.0
    );
}

#[test]
fn a_listen_volume_change_fades_without_a_click() {
    let packets = tone_packets(50, 0);
    let mut mixer = Mixer::new().expect("mixer");
    mixer.set_listen_gain(SESSION, 1.0, false);
    let speech = [Speech {
        session: SESSION,
        packets: &packets,
        start_ms: 0,
        via_listener: true,
    }];
    let (mut out, _) = run(&mut mixer, &speech, None, 500);
    let steady_step = out[200 * 48..]
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max);
    // Muting the channel in the middle of the tone.
    mixer.set_listen_gain(SESSION, 0.0, false);
    let mut frame = [0.0; FRAME_SAMPLES];
    let mut right = [0.0; FRAME_SAMPLES];
    for now in (500..600).step_by(FRAME_MS as usize) {
        mixer.mix(&mut frame, &mut right, None, now, &mut |_| {});
        out.extend_from_slice(&frame);
    }
    let fade_step = out[499 * 48..]
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max);
    // A hard cut would jump by up to the tone's peak; the fade stays near the tone's own slope.
    assert!(
        fade_step < steady_step * 1.5,
        "{fade_step} vs {steady_step}"
    );
    assert_eq!(rms(&out[520 * 48..]), 0.0, "silent after the fade");
}

/// A listened tone from 0 ms whose duck level is set to each `(at_ms, level)` in turn.
fn ducked_tone(lower: bool, via_listener: bool, steps: &[(u64, f32)], end_ms: u64) -> Vec<f32> {
    let packets = tone_packets(end_ms as usize / 20 + 5, 0);
    let duck = Arc::new(share::ShareGain::default());
    let mut mixer = Mixer::new().expect("mixer");
    mixer.set_listen_duck(Arc::clone(&duck));
    mixer.set_listen_gain(SESSION, 1.0, lower);
    let speech = [Speech {
        session: SESSION,
        packets: &packets,
        start_ms: 0,
        via_listener,
    }];
    let mut out = Vec::new();
    let mut from = 0;
    for (at_ms, level) in steps.iter().copied().chain([(end_ms, 1.0)]) {
        out.extend(run_from(&mut mixer, &speech, from, at_ms));
        duck.set(level);
        from = at_ms;
    }
    out
}

/// RMS of the 20 ms starting at `ms`.
fn level_at(out: &[f32], ms: usize) -> f32 {
    rms(&out[ms * 48..(ms + 20) * 48])
}

#[test]
fn auto_lower_drops_only_listened_voices_that_ask_for_it() {
    // FR-17.24, FR-17.26: the lowered level is a share of the channel's own volume.
    let steps = [(300, 0.3)];
    let lowered = ducked_tone(true, true, &steps, 1_000);
    let normal = level_at(&lowered, 250);
    assert!(normal > 0.2, "audible: {normal}");
    let ratio = level_at(&lowered, 800) / normal;
    assert!((ratio - 0.3).abs() < 0.02, "lowered to 30 %: {ratio}");
    // A channel with the switch off keeps its level.
    let kept = ducked_tone(false, true, &steps, 1_000);
    assert!((level_at(&kept, 800) / normal - 1.0).abs() < 0.02);
    // FR-17.27: the own channel is never lowered.
    let own = ducked_tone(true, false, &steps, 1_000);
    assert!((level_at(&own, 800) / normal - 1.0).abs() < 0.02);
}

#[test]
fn auto_lower_fades_with_the_timing_of_the_video_ducking() {
    // FR-17.25: a full swing takes 150 ms down and 300 ms up, so 1 → 0.3 takes 105 ms and
    // the way back 210 ms.
    let out = ducked_tone(true, true, &[(300, 0.3), (700, 1.0)], 1_200);
    let normal = level_at(&out, 250);
    let at = |ms| level_at(&out, ms) / normal;
    assert!(
        (0.5..0.9).contains(&at(340)),
        "on the way down: {}",
        at(340)
    );
    assert!(
        (at(420) - 0.3).abs() < 0.02,
        "down after 105 ms: {}",
        at(420)
    );
    assert!((at(680) - 0.3).abs() < 0.02, "stays down");
    assert!((0.5..0.8).contains(&at(790)), "on the way up: {}", at(790));
    assert!(
        (at(930) - 1.0).abs() < 0.02,
        "back after 210 ms: {}",
        at(930)
    );
    // No click: the fade never jumps more than the tone itself does.
    let step = |range: std::ops::Range<usize>| {
        out[range]
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    };
    assert!(step(290 * 48..950 * 48) <= step(200 * 48..290 * 48) * 1.05);
}

#[test]
fn listened_voices_play_flat_even_with_a_position() {
    let packets = tone_packets(50, 0);
    let listener = Arc::new(crate::spatial::Listener::default());
    listener.set_pose([0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]);
    let mut mixer = Mixer::new().expect("mixer");
    mixer.set_listener(Arc::clone(&listener));
    mixer.set_listen_gain(1, 1.0, false);
    let speech = Speech {
        session: 1,
        packets: &packets,
        start_ms: 0,
        via_listener: true,
    };
    let (left, right, _) = run_stereo(&mut mixer, &[speech], &[(1, [-3.0, 0.0, 0.0])], None, 1_200);
    let (l, r) = (steady_rms(&left), steady_rms(&right));
    assert!(l > 0.1, "heard: {l}");
    assert!((l - r).abs() < 1e-6, "flat: {l} {r}");
}

#[test]
fn limiter_keeps_loud_mix_below_full_scale() {
    let packets = tone_packets(50, 0);
    let mut mixer = Mixer::new().expect("mixer");
    let speech: Vec<_> = (1..=4)
        .map(|session| {
            assert!(mixer.set_volume(session, 2.0));
            Speech {
                session,
                packets: &packets,
                start_ms: 0,
                via_listener: false,
            }
        })
        .collect();
    let loud_mix_in = [1.5; FRAME_SAMPLES];
    let (out, _) = run(&mut mixer, &speech, Some(&loud_mix_in), 1_200);
    let peak = out.iter().fold(0.0f32, |p, s| p.max(s.abs()));
    assert!(peak <= 1.0, "peak {peak}");
    assert!(steady_rms(&out) > 0.5, "still loud after limiting");
}

#[test]
fn mix_in_is_added_without_speakers() {
    let mut mixer = Mixer::new().expect("mixer");
    let beep = [0.25; FRAME_SAMPLES];
    let mut out = [0.0; FRAME_SAMPLES];
    let mut right = [0.0; FRAME_SAMPLES];
    mixer.mix(&mut out, &mut right, Some(&beep), 0, &mut |_| {});
    assert!(out.iter().all(|s| (s - 0.25).abs() < 1e-6));
    assert_eq!(out, right);
}

#[test]
fn talk_events_follow_bursts_within_budget() {
    let packets = tone_packets(25, 0);
    let mut mixer = Mixer::new().expect("mixer");
    assert!(mixer.set_muted(3, true));
    let speech = [
        Speech {
            session: 3,
            packets: &packets,
            start_ms: 100,
            via_listener: false,
        },
        Speech {
            session: 4,
            packets: &packets,
            start_ms: 300,
            via_listener: true,
        },
    ];
    let (_, events) = run(&mut mixer, &speech, None, 1_500);
    let at = |session, talking| {
        events
            .iter()
            .find(|(_, e)| *e == TalkEvent { session, talking })
            .map(|(t, _)| *t)
            .unwrap_or_else(|| panic!("no event {session} {talking}"))
    };
    // Muted and discarded speakers still show as talking (FR-1.15 indicators).
    assert!(
        at(3, true) - 100 <= 200,
        "start latency {}",
        at(3, true) - 100
    );
    assert!(at(4, true) - 300 <= 200);
    // 500 ms of audio each: stop shortly after the last frame played.
    let stop_latency = at(3, false) - (100 + 500);
    assert!(stop_latency <= 200, "stop latency {stop_latency}");
    assert!(at(4, false) > at(4, true));
    assert_eq!(events.len(), 4);
}

/// Who counts as talking for half duplex (FR-5.169): only people the user really hears.
#[test]
fn only_audible_people_count_as_heard() {
    let packets = tone_packets(25, 0);
    let heard = |setup: &dyn Fn(&mut Mixer), via_listener: bool| {
        let mut mixer = Mixer::new().expect("mixer");
        setup(&mut mixer);
        let (mut left, mut right) = ([0.0; FRAME_SAMPLES], [0.0; FRAME_SAMPLES]);
        for (i, p) in packets.iter().take(5).enumerate() {
            mixer.push_packet(&packet(3, p, via_listener), i as u64 * 20);
        }
        mixer.mix(&mut left, &mut right, None, 100, &mut |_| {});
        mixer.voice_heard()
    };
    assert!(heard(&|_| {}, false));
    assert!(!heard(&|m| assert!(m.set_muted(3, true)), false));
    assert!(!heard(&|m| assert!(m.set_volume(3, 0.0)), false));
    assert!(!heard(&|m| assert!(m.set_bot(3, true)), false));
    // A merely followed channel is silent; a listened one counts.
    assert!(!heard(&|_| {}, true));
    assert!(heard(&|m| assert!(m.set_listen_gain(3, 1.0, false)), true));

    // Notification sounds are no talking, and it ends with the burst.
    let mut mixer = Mixer::new().expect("mixer");
    let (mut left, mut right) = ([0.0; FRAME_SAMPLES], [0.0; FRAME_SAMPLES]);
    mixer.mix(
        &mut left,
        &mut right,
        Some(&[0.25; FRAME_SAMPLES]),
        0,
        &mut |_| {},
    );
    assert!(!mixer.voice_heard());
    let speech = [Speech {
        session: 3,
        packets: &packets,
        start_ms: 0,
        via_listener: false,
    }];
    run(&mut mixer, &speech, None, 300);
    assert!(mixer.voice_heard());
    run_from(&mut mixer, &speech, 300, 1_500);
    assert!(!mixer.voice_heard());
}

#[test]
fn forget_speaker_frees_slot_with_stop_event() {
    let packets = tone_packets(50, 0);
    let mut mixer = Mixer::new().expect("mixer");
    let mut frame = [0.0; FRAME_SAMPLES];
    let mut right = [0.0; FRAME_SAMPLES];
    let mut events = Vec::new();
    for (i, p) in packets.iter().take(3).enumerate() {
        mixer.push_packet(&packet(9, p, false), i as u64 * 20);
    }
    mixer.mix(&mut frame, &mut right, None, 10, &mut |e| events.push(e));
    mixer.forget_speaker(9);
    mixer.mix(&mut frame, &mut right, None, 20, &mut |e| events.push(e));
    assert_eq!(
        events,
        [
            TalkEvent {
                session: 9,
                talking: true
            },
            TalkEvent {
                session: 9,
                talking: false
            },
        ]
    );
    assert!(mixer.speakers.iter().all(|s| s.session.is_none()));
}

#[test]
fn positional_voices_are_placed_around_the_listener() {
    let packets = tone_packets(50, 0);
    let speech = |session| Speech {
        session,
        packets: &packets,
        start_ms: 0,
        via_listener: false,
    };
    let listener = Arc::new(crate::spatial::Listener::default());
    listener.set_pose([0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]);
    let side = |session: u32, position: [f32; 3], listener: &Arc<_>| {
        let mut mixer = Mixer::new().expect("mixer");
        mixer.set_listener(Arc::clone(listener));
        let (left, right, _) = run_stereo(
            &mut mixer,
            &[speech(session)],
            &[(session, position)],
            None,
            1_200,
        );
        (steady_rms(&left), steady_rms(&right))
    };

    let (l, r) = side(1, [-3.0, 0.0, 0.0], &listener);
    assert!(l > 2.0 * r, "left voice: {l} {r}");
    let (l, r) = side(2, [3.0, 0.0, 0.0], &listener);
    assert!(r > 2.0 * l, "right voice: {l} {r}");
    let (near, _) = side(3, [-2.0, 0.0, 0.0], &listener);
    let (far, _) = side(3, [-10.0, 0.0, 0.0], &listener);
    assert!(near > 2.0 * far, "distance: {near} {far}");

    // Without a listener pose (no game), positions are ignored.
    listener.clear();
    let (l, r) = side(1, [-3.0, 0.0, 0.0], &listener);
    assert!((l - r).abs() < 1e-6, "unplaced: {l} {r}");
}

#[test]
fn speakers_beyond_capacity_are_counted() {
    let packets = tone_packets(5, 0);
    let mut mixer = Mixer::new().expect("mixer");
    for session in 0..MAX_SPEAKERS as u32 + 3 {
        mixer.push_packet(&packet(session, &packets[0], false), 0);
    }
    assert_eq!(mixer.stats().packets_no_slot, 3);
}

/// Consumes queued audio in real time, like a device.
struct RealTimeSink {
    started: Instant,
    written: usize,
    frames: Arc<Mutex<Vec<Frame>>>,
}

impl PlaybackSink for RealTimeSink {
    fn write_frame(&mut self, frame: &Frame) -> bool {
        self.written += FRAME_SAMPLES;
        if let Ok(mut frames) = self.frames.lock() {
            frames.push(*frame);
        }
        true
    }

    fn queued_samples(&mut self) -> usize {
        let played = self.started.elapsed().as_micros() as usize * 48 / 1000;
        self.written.saturating_sub(played)
    }
}

#[test]
fn playback_thread_mixes_paces_and_taps() {
    let packets = tone_packets(20, 0);
    let frames = Arc::new(Mutex::new(Vec::new()));
    let sink_started = Instant::now();
    let sink = RealTimeSink {
        started: sink_started,
        written: 0,
        frames: Arc::clone(&frames),
    };
    let tapped = Arc::new(Mutex::new(0usize));
    let tap_count = Arc::clone(&tapped);
    let config = PlaybackConfig {
        far_end_tap: Some(Box::new(move |_| {
            if let Ok(mut n) = tap_count.lock() {
                *n += 1;
            }
        })),
        ..PlaybackConfig::default()
    };
    let (playback, mut ports) = Playback::start(sink, config).expect("playback");

    // Packets are sent on a 20 ms schedule but kept up to 200 ms ahead of
    // it (well inside the jitter buffer's slots), so a stall of this thread
    // on a loaded machine does not starve the playback thread.
    const LEAD: Duration = Duration::from_millis(200);
    let started = Instant::now();
    for (i, p) in packets.iter().enumerate() {
        let due = started + Duration::from_millis(20 * i as u64);
        if let Some(wait) = due.checked_duration_since(Instant::now() + LEAD) {
            std::thread::sleep(wait);
        }
        let pkt = VoicePacket::new(5, p.seq, &p.payload, p.is_last, false, Instant::now())
            .expect("payload fits");
        assert!(ports.packets.push(pkt));
    }

    // The burst ends (talking: false) once all of it has been played.
    let mut events = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while events.len() < 2 {
        assert!(Instant::now() < deadline, "burst never ended: {events:?}");
        while let Ok(e) = ports.talk_events.pop() {
            events.push(e);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    // Keeps up with real time: about one frame per 10 ms since the sink
    // started. Re-evaluated until the thread has caught up after a stall.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let expected = sink_started.elapsed().as_millis() as usize / 10;
        let played = frames.lock().expect("frames").len();
        if played + 5 >= expected {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "{played} frames, expected {expected}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(playback);
    let elapsed_ms = sink_started.elapsed().as_millis() as usize;

    let frames = frames.lock().expect("frames");
    let tapped = *tapped.lock().expect("tap");
    assert_eq!(tapped, frames.len(), "tap sees every played frame");
    // Never ahead of real time by more than the 25 ms queue (plus slack).
    assert!(
        frames.len() <= elapsed_ms / 10 + 10,
        "{} frames in {elapsed_ms} ms",
        frames.len()
    );
    let audible = frames.iter().filter(|f| rms(&f[..]) > 0.1).count();
    assert!(audible >= 30, "{audible} audible frames");

    while let Ok(e) = ports.talk_events.pop() {
        events.push(e);
    }
    assert_eq!(
        events,
        [
            TalkEvent {
                session: 5,
                talking: true
            },
            TalkEvent {
                session: 5,
                talking: false
            },
        ]
    );
}

#[test]
fn playback_thread_plays_share_sound_at_its_level() {
    use super::share::{ShareStats, share_channel, share_encoder};

    const AMPLITUDE: f32 = 0.25;
    let frames = Arc::new(Mutex::new(Vec::new()));
    let sink = RealTimeSink {
        started: Instant::now(),
        written: 0,
        frames: Arc::clone(&frames),
    };
    let (playback, mut ports) = Playback::start(sink, PlaybackConfig::default()).expect("playback");
    let stats = Arc::new(ShareStats::default());
    let (mut writer, source) = share_channel(stats.clone(), Arc::default()).expect("channel");
    assert!(ports.shares.add(source).is_ok());

    let mut encoder = share_encoder().expect("encoder");
    let mut out = [0u8; crate::codec::MAX_PACKET_BYTES];
    // The feeder follows the playback thread instead of the wall clock: on a loaded runner a
    // starved playback thread would otherwise let the backlog pass the ring's cap, which skips
    // ahead by design and is not what this test is about.
    const KEEP_AHEAD: u64 = 15 * FRAME_SAMPLES as u64; // 150 ms, below the 200 ms cap
    let mut pushed = 0u64;
    for n in 0..100 {
        let mut frame = [0.0; FRAME_SAMPLES];
        for (i, s) in frame.iter_mut().enumerate() {
            let t = (n * FRAME_SAMPLES + i) as f32 / 48_000.0;
            *s = AMPLITUDE * (std::f32::consts::TAU * 440.0 * t).sin();
        }
        if let Some(len) = encoder.push_frame(&frame, &mut out).expect("encode") {
            let wait_until = Instant::now() + Duration::from_secs(10);
            while pushed.saturating_sub(stats.snapshot().played_samples) > KEEP_AHEAD {
                assert!(Instant::now() < wait_until, "{:?}", stats.snapshot());
                std::thread::sleep(Duration::from_millis(1));
            }
            writer.push_packet(&out[..len]).expect("decode");
            pushed += 2 * FRAME_SAMPLES as u64;
        }
    }
    drop(writer);
    let deadline = Instant::now() + Duration::from_secs(5);
    while stats.snapshot().played_samples < 90 * FRAME_SAMPLES as u64 {
        assert!(Instant::now() < deadline, "{:?}", stats.snapshot());
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(100));
    // The ring was played out and handed back for freeing.
    ports.shares.collect();
    drop(playback);

    let frames = frames.lock().expect("frames");
    let expected = AMPLITUDE / std::f32::consts::SQRT_2;
    let audible: Vec<f32> = frames
        .iter()
        .map(|f| rms(&f[..]))
        .filter(|level| *level > 0.05)
        .collect();
    assert_eq!(stats.snapshot().skipped_samples, 0, "nothing was skipped");
    assert!(audible.len() >= 80, "{} audible frames", audible.len());
    let steady = &audible[10..audible.len() - 5];
    let level = steady.iter().sum::<f32>() / steady.len() as f32;
    assert!(
        (level - expected).abs() < expected * 0.1,
        "level {level}, expected {expected}"
    );
}

#[test]
fn jitter_delay_is_reported_while_someone_talks_and_kept_afterwards() {
    let packets = tone_packets(40, 0);
    let mut mixer = Mixer::new().expect("mixer");
    let (mut left, mut right) = ([0.0; FRAME_SAMPLES], [0.0; FRAME_SAMPLES]);
    assert_eq!(mixer.stats().jitter_delay_ms, 0, "nobody talked yet");
    let mut talking_delay = 0;
    for now in (0..1_500).step_by(10) {
        if let Some(p) = packets.get(now as usize / 20).filter(|_| now % 20 == 0) {
            // Every fourth packet arrives 30 ms late: jitter.
            let delay = if (now / 20) % 4 == 3 { 30 } else { 0 };
            mixer.push_packet(&packet(3, p, false), now + 1 + delay);
        }
        mixer.mix(&mut left, &mut right, None, now + 1, &mut |_| {});
        if now == 600 {
            talking_delay = mixer.stats().jitter_delay_ms;
        }
    }
    assert!(
        talking_delay > 20,
        "more than one packet under jitter: {talking_delay}"
    );
    assert!(
        mixer.stats().jitter_delay_ms > 0,
        "the last stream's buffer is still shown between bursts"
    );
}

#[test]
fn idle_silence_and_stream_ends_are_not_concealment() {
    let mut mixer = Mixer::new().expect("mixer");
    let (mut left, mut right) = ([0.0; FRAME_SAMPLES], [0.0; FRAME_SAMPLES]);
    for now in (0..5_000).step_by(10) {
        assert!(!mixer.mix(&mut left, &mut right, None, now, &mut |_| {}));
    }
    assert_eq!(mixer.stats().concealed_frames, 0, "nobody talked");

    // A stream that ends without the last-frame flag (lost, or a client that never sets it),
    // followed by a long silence.
    let mut packets = tone_packets(20, 0);
    if let Some(last) = packets.last_mut() {
        last.is_last = false;
    }
    let (_, events) = run(
        &mut mixer,
        &[Speech {
            session: 4,
            packets: &packets,
            start_ms: 0,
            via_listener: false,
        }],
        None,
        5_000,
    );
    assert_eq!(events.len(), 2, "the stream started and ended: {events:?}");
    let stats = mixer.stats();
    assert_eq!(stats.concealed_frames, 0, "{stats:?}");
    assert_eq!(stats.received_frames, 40);
}

#[test]
fn a_gap_inside_a_stream_is_concealment() {
    let packets = tone_packets(40, 0);
    // Packets 10–12 (60 ms) are lost; the stream goes on afterwards.
    let kept: Vec<_> = packets
        .into_iter()
        .enumerate()
        .filter(|(i, _)| !(10..13).contains(i))
        .map(|(_, p)| p)
        .collect();
    let mut mixer = Mixer::new().expect("mixer");
    let (mut left, mut right) = ([0.0; FRAME_SAMPLES], [0.0; FRAME_SAMPLES]);
    for now in (0..1_500).step_by(10) {
        for p in kept.iter().filter(|p| p.seq * FRAME_MS == now) {
            mixer.push_packet(&packet(5, p, false), now + 1);
        }
        mixer.mix(&mut left, &mut right, None, now + 1, &mut |_| {});
    }
    let stats = mixer.stats();
    assert!(stats.concealed_frames >= 4, "{stats:?}");
    assert_eq!(stats.received_frames, 74);
}

/// A device queue the test drains at will, like a device whose feeder thread ran late.
struct DrainableSink {
    queued: Arc<std::sync::atomic::AtomicUsize>,
}

impl PlaybackSink for DrainableSink {
    fn write_frame(&mut self, _: &Frame) -> bool {
        self.queued
            .fetch_add(FRAME_SAMPLES, std::sync::atomic::Ordering::Relaxed);
        true
    }

    fn queued_samples(&mut self) -> usize {
        self.queued.load(std::sync::atomic::Ordering::Relaxed)
    }
}

struct DropFlag(Arc<std::sync::atomic::AtomicBool>);

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[test]
fn playback_thread_counts_late_wakeups_and_keeps_its_setup() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let queued = Arc::new(AtomicUsize::new(0));
    let setup_dropped = Arc::new(AtomicBool::new(false));
    let setup_thread = Arc::new(Mutex::new(None));
    let config = PlaybackConfig {
        on_thread_start: Some({
            let (dropped, thread) = (Arc::clone(&setup_dropped), Arc::clone(&setup_thread));
            Box::new(move || {
                *thread.lock().expect("thread") = std::thread::current().name().map(str::to_owned);
                Box::new(DropFlag(dropped))
            })
        }),
        ..PlaybackConfig::default()
    };
    let sink = DrainableSink {
        queued: Arc::clone(&queued),
    };
    let (playback, mut ports) = Playback::start(sink, config).expect("playback");
    let wait_until = |what: &str, done: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(Instant::now() < deadline, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let filled = || queued.load(Ordering::Relaxed) >= 1200;
    wait_until("queue filled", &filled);
    assert_eq!(playback.stats().late_wakeups, 0, "a full queue is on time");
    // The device played all the queued silence before the thread woke up again: not heard.
    queued.store(0, Ordering::Relaxed);
    wait_until("queue refilled", &filled);
    assert_eq!(
        playback.stats().late_wakeups,
        0,
        "running late over silence is not heard"
    );
    // Now with sound queued, the device runs dry part-way through it.
    for _ in 0..4_800 {
        ports.mix_in.push(0.5).expect("mix-in");
    }
    queued.store(0, Ordering::Relaxed);
    wait_until("sound queued", &filled);
    queued.store(0, Ordering::Relaxed);
    wait_until("late wake-up counted", &|| {
        playback.stats().late_wakeups >= 1
    });
    assert!(playback.stats().mix_time_max_us >= playback.stats().mix_time_avg_us);
    assert_eq!(
        setup_thread.lock().expect("thread").as_deref(),
        Some("mumcord-playback")
    );
    assert!(
        !setup_dropped.load(Ordering::Relaxed),
        "setup lives with the thread"
    );
    drop(playback);
    assert!(
        setup_dropped.load(Ordering::Relaxed),
        "setup ends with the thread"
    );
}

#[test]
fn low_latency_reaches_every_jitter_buffer() {
    let mut mixer = Mixer::new().expect("mixer");
    mixer.set_low_latency(true);
    assert!(mixer.speakers.iter().all(|s| s.jitter.low_latency()));
    mixer.set_low_latency(false);
    assert!(mixer.speakers.iter().all(|s| !s.jitter.low_latency()));
}

/// Records the queue level the playback thread saw before each write (issue #156).
struct QueueProbe {
    started: Instant,
    written: usize,
    levels: Arc<Mutex<Vec<usize>>>,
}

impl PlaybackSink for QueueProbe {
    fn write_frame(&mut self, _frame: &Frame) -> bool {
        let level = self.queued_samples();
        if let Ok(mut levels) = self.levels.lock() {
            levels.push(level);
        }
        self.written += FRAME_SAMPLES;
        true
    }

    fn queued_samples(&mut self) -> usize {
        let played = self.started.elapsed().as_micros() as usize * 48 / 1000;
        self.written.saturating_sub(played)
    }
}

#[test]
fn queue_target_can_be_lowered_while_playing() {
    let levels = Arc::new(Mutex::new(Vec::new()));
    let sink = QueueProbe {
        started: Instant::now(),
        written: 0,
        levels: Arc::clone(&levels),
    };
    let (mut playback, _ports) = Playback::start(sink, PlaybackConfig::default()).expect("start");
    std::thread::sleep(Duration::from_millis(300));
    let before = std::mem::take(&mut *levels.lock().expect("levels"));
    assert!(playback.set_queue_target_ms(LOW_LATENCY_QUEUE_MS));
    // Let the command land and the queue drain to the new target.
    std::thread::sleep(Duration::from_millis(100));
    levels.lock().expect("levels").clear();
    std::thread::sleep(Duration::from_millis(300));
    let after = levels.lock().expect("levels").clone();
    drop(playback);

    let samples = |ms: u32| ms as usize * 48;
    assert!(
        before.iter().any(|&l| l > samples(LOW_LATENCY_QUEUE_MS)),
        "{before:?}"
    );
    assert!(!after.is_empty());
    // A frame is only written while the queue is below the target.
    assert!(
        after.iter().all(|&l| l < samples(LOW_LATENCY_QUEUE_MS)),
        "{after:?}"
    );
}

/// A device that takes a whole period per callback, as PipeWire delivers when another app
/// playing sound makes the sound server run a larger quantum than the small buffer we asked
/// for. A queue below one period leaves part of the buffer silent: the gap that is heard as
/// stutter.
///
/// The device runs on a simulated clock that advances one poll interval per pass of the
/// playback loop, so a slow or busy test runner cannot fake a gap by waking the thread late.
struct PeriodSink {
    written: usize,
    played: usize,
    /// Samples the device takes per callback.
    period: usize,
    /// Simulated time, in samples.
    now: usize,
    /// Simulated time of the next callback, in samples.
    next_callback: usize,
    /// Whether the queued frames carry sound; silence running dry is not heard.
    sound: bool,
    gaps: Arc<Mutex<usize>>,
    /// Simulated time shared with the test, in samples.
    clock: Arc<AtomicUsize>,
}

impl PlaybackSink for PeriodSink {
    fn write_frame(&mut self, frame: &Frame) -> bool {
        self.sound |= frame.iter().any(|&sample| sample != 0.0);
        self.written += FRAME_SAMPLES;
        true
    }

    fn queued_samples(&mut self) -> usize {
        while self.next_callback <= self.now {
            let taken = (self.written - self.played).min(self.period);
            if taken < self.period && self.sound {
                *self.gaps.lock().expect("gaps") += self.period - taken;
            }
            self.played += taken;
            self.next_callback += self.period;
        }
        self.written - self.played
    }

    /// Called once at the start of every pass of the playback loop: one pass is one tick.
    fn device_period_samples(&mut self) -> usize {
        // The playback loop sleeps 2 ms between passes.
        self.now += 2 * SAMPLE_RATE as usize / 1000;
        self.clock.store(self.now, Ordering::Relaxed);
        self.period
    }
}

/// Plays speech for 1.5 s of simulated device time through a device that takes `period` samples
/// per callback, at a queue target of `target_queue_ms`; returns the stats and the silent gaps.
fn play_with_device_period(period: usize, target_queue_ms: u32) -> (PlaybackStats, usize) {
    let gaps = Arc::new(Mutex::new(0usize));
    let clock = Arc::new(AtomicUsize::new(0));
    let sink = PeriodSink {
        written: 0,
        played: 0,
        period,
        now: 0,
        next_callback: 0,
        sound: false,
        gaps: Arc::clone(&gaps),
        clock: Arc::clone(&clock),
    };
    let config = PlaybackConfig {
        target_queue_ms,
        ..PlaybackConfig::default()
    };
    let (playback, mut ports) = Playback::start(sink, config).expect("playback");
    for p in tone_packets(120, 0) {
        assert!(ports.packets.push(packet(0, &p, false)));
    }
    // 1.5 s of simulated device time, while the 2.4 s of speech is still playing.
    let deadline = Instant::now() + Duration::from_secs(60);
    while clock.load(Ordering::Relaxed) < SAMPLE_RATE as usize * 3 / 2 {
        assert!(Instant::now() < deadline, "playback loop stalled");
        std::thread::sleep(Duration::from_millis(10));
    }
    let stats = playback.stats();
    drop(playback);
    let gaps = *gaps.lock().expect("gaps");
    (stats, gaps)
}

#[test]
fn output_queue_covers_one_device_period() {
    // PipeWire runs the graph at quantum 1024 while another app plays: 21 ms per callback.
    let (stats, gaps) = play_with_device_period(1024, LOW_LATENCY_QUEUE_MS);
    assert_eq!(stats.frames_refused, 0, "{stats:?}");
    assert_eq!(gaps, 0, "{stats:?}");
}

/// A sound server quantum of 1024 or 2048 samples drains far more than a frame per callback;
/// a thread that refills in time after each one is not late (issue #1070).
#[test]
fn a_large_device_period_is_not_a_late_wakeup() {
    for period in [1024, 2048] {
        for target_queue_ms in [
            LOW_LATENCY_QUEUE_MS,
            PlaybackConfig::default().target_queue_ms,
        ] {
            let (stats, gaps) = play_with_device_period(period, target_queue_ms);
            assert_eq!(gaps, 0, "{period} samples, {target_queue_ms} ms: {stats:?}");
            assert_eq!(
                stats.late_wakeups, 0,
                "{period} samples, {target_queue_ms} ms: {stats:?}"
            );
        }
    }
}

/// Plays `speech` for one second with a recording tap and returns what the tap received.
fn recorded(
    configure: impl FnOnce(&mut Mixer),
    speech: &[Speech<'_>],
    paused: bool,
) -> Vec<crate::recording::RecordFrame> {
    let shared = Arc::new(crate::recording::TapShared::default());
    shared.paused.store(paused, Ordering::Relaxed);
    let (tap, mut frames) = RecordTap::people(shared);
    let mut mixer = Mixer::new().expect("mixer");
    configure(&mut mixer);
    mixer.set_record_tap(Some(tap));
    run_from(&mut mixer, speech, 0, 1000);
    std::iter::from_fn(|| frames.pop().ok()).collect()
}

fn whisper_speech(packets: &[TestPacket], session: u32, mixer: &mut Mixer, whisper: bool) {
    for (i, p) in packets.iter().enumerate() {
        let packet = packet(session, p, false).with_whisper(whisper);
        mixer.push_packet(&packet, i as u64 * FRAME_MS + 1);
    }
}

#[test]
fn the_record_tap_gets_channel_voices_at_their_original_level() {
    let packets = tone_packets(50, 0);
    let speech = [Speech {
        session: SESSION,
        packets: &packets,
        start_ms: 0,
        via_listener: false,
    }];
    // A low local volume does not change the recording (FR-26.11).
    let frames = recorded(|m| assert!(m.set_volume(SESSION, 0.2)), &speech, false);
    assert!(frames.len() >= 40, "got {} frames", frames.len());
    assert!(frames.iter().all(|f| f.session == SESSION));
    let peak = frames
        .iter()
        .flat_map(|f| f.samples)
        .map(i16::unsigned_abs)
        .max()
        .unwrap_or(0);
    assert!(peak > 8000, "peak {peak}");
}

#[test]
fn the_record_tap_skips_listened_muted_and_deafened_audio() {
    let packets = tone_packets(50, 0);
    let listened = [Speech {
        session: SESSION,
        packets: &packets,
        start_ms: 0,
        via_listener: true,
    }];
    let channel = [Speech {
        via_listener: false,
        ..listened[0]
    }];
    assert!(
        recorded(
            |m| assert!(m.set_listen_gain(SESSION, 1.0, false)),
            &listened,
            false
        )
        .is_empty()
    );
    assert!(recorded(|m| assert!(m.set_muted(SESSION, true)), &channel, false).is_empty());
    assert!(recorded(|_| {}, &channel, true).is_empty());
}

#[test]
fn the_record_tap_skips_whispers() {
    let packets = tone_packets(50, 0);
    for whisper in [true, false] {
        let shared = Arc::new(crate::recording::TapShared::default());
        let (tap, mut frames) = RecordTap::people(shared);
        let mut mixer = Mixer::new().expect("mixer");
        mixer.set_record_tap(Some(tap));
        whisper_speech(&packets, SESSION, &mut mixer, whisper);
        let mut left = [0.0; FRAME_SAMPLES];
        let mut right = [0.0; FRAME_SAMPLES];
        for i in 0..100 {
            mixer.mix(&mut left, &mut right, None, i * FRAME_MS, &mut |_| {});
        }
        assert_eq!(frames.pop().is_err(), whisper, "whisper {whisper}");
    }
}

#[test]
fn a_full_record_queue_drops_and_counts_without_blocking() {
    let shared = Arc::new(crate::recording::TapShared::default());
    let (mut tap, mut frames) = RecordTap::with_frames(3, shared.clone());
    let frame = [0.1; FRAME_SAMPLES];
    for _ in 0..10 {
        tap.push(1, Instant::now(), &frame);
    }
    assert_eq!(shared.dropped.load(Ordering::Relaxed), 7);
    assert_eq!(std::iter::from_fn(|| frames.pop().ok()).count(), 3);
}

/// Per-person files (FR-26.14): every person's frames arrive separately with their session,
/// never summed with the others.
#[test]
fn the_record_tap_hands_each_person_over_separately() {
    let loud = tone_packets_at(0.4, 50, 0);
    let quiet = tone_packets_at(0.05, 50, 0);
    let speech = [
        Speech {
            session: SESSION,
            packets: &loud,
            start_ms: 0,
            via_listener: false,
        },
        Speech {
            session: SESSION + 1,
            packets: &quiet,
            start_ms: 0,
            via_listener: false,
        },
    ];
    let frames = recorded(|_| {}, &speech, false);
    let peak = |session: u32| {
        frames
            .iter()
            .filter(|f| f.session == session)
            .flat_map(|f| f.samples)
            .map(i16::unsigned_abs)
            .max()
            .unwrap_or(0)
    };
    let count = |session: u32| frames.iter().filter(|f| f.session == session).count();
    assert!(
        count(SESSION) >= 40 && count(SESSION + 1) >= 40,
        "{}",
        frames.len()
    );
    assert!(peak(SESSION) > 8000, "loud peak {}", peak(SESSION));
    assert!(peak(SESSION + 1) < 3000, "quiet peak {}", peak(SESSION + 1));
}

#[test]
fn mixing_with_a_running_recording_does_not_allocate() {
    let packets = tone_packets(100, 0);
    let shared = Arc::new(crate::recording::TapShared::default());
    let (tap, mut frames) = RecordTap::people(shared);
    let mut mixer = Mixer::new().expect("mixer");
    mixer.set_record_tap(Some(tap));
    let mut left = [0.0; FRAME_SAMPLES];
    let mut right = [0.0; FRAME_SAMPLES];
    // Four people speak at once, as in per-person recordings (AC-26.5).
    let people = [SESSION, SESSION + 1, SESSION + 2, SESSION + 3];
    let before = crate::dsp::tests::allocations();
    for (i, p) in packets.iter().enumerate() {
        let now = i as u64 * FRAME_MS;
        for &session in &people {
            mixer.push_packet(&packet(session, p, false), now + 1);
        }
        mixer.mix(&mut left, &mut right, None, now, &mut |_| {});
    }
    assert_eq!(crate::dsp::tests::allocations(), before);
    let sessions: std::collections::HashSet<u32> = std::iter::from_fn(|| frames.pop().ok())
        .map(|f| f.session)
        .collect();
    assert_eq!(sessions.len(), people.len());
}

/// The voices (slot, session) a [`ScalingHook`] saw in its 20th frame.
type Seen = Arc<Mutex<Vec<(usize, u32)>>>;

/// Scales every voice and the mix and counts what it saw; allocates nothing.
struct ScalingHook {
    voice: f32,
    mix: f32,
    seen: Seen,
    frames: Arc<AtomicUsize>,
    open: bool,
}

impl MixHook for ScalingHook {
    fn begin(&mut self) {
        assert!(!self.open, "begin twice without end");
        self.open = true;
        self.frames.fetch_add(1, Ordering::Relaxed);
    }

    fn source(&mut self, slot: usize, session: u32, frame: &mut Frame) {
        assert!(self.open, "a voice outside of begin and end");
        // Only one frame is noted: a lock here is fine in a test, a list growing on the
        // mixing thread is not.
        if self.frames.load(Ordering::Relaxed) == 20
            && let Ok(mut seen) = self.seen.try_lock()
        {
            seen.push((slot, session));
        }
        frame.iter_mut().for_each(|s| *s *= self.voice);
    }

    fn end(&mut self) {
        self.open = false;
    }

    fn output(&mut self, left: &mut Frame, right: &mut Frame) {
        assert!(!self.open, "the mix before end");
        for s in left.iter_mut().chain(right.iter_mut()) {
            *s *= self.mix;
        }
    }
}

fn scaling_hook(voice: f32, mix: f32) -> (ScalingHook, Seen) {
    let seen = Arc::new(Mutex::new(Vec::with_capacity(8)));
    let hook = ScalingHook {
        voice,
        mix,
        seen: seen.clone(),
        frames: Arc::default(),
        open: false,
    };
    (hook, seen)
}

#[test]
fn a_mix_hook_sees_each_voice_and_the_mix_and_may_change_them() {
    let plain = steady_rms(&one_speaker(|_| {}, false));
    let (hook, seen) = scaling_hook(0.5, 1.0);
    let voices_halved = steady_rms(&one_speaker(|m| m.set_hook(Some(Box::new(hook))), false));
    assert!(
        (db(voices_halved, plain) + 6.0).abs() < 0.5,
        "{}",
        db(voices_halved, plain)
    );
    assert_eq!(seen.lock().expect("seen").as_slice(), &[(0, SESSION)]);

    let (hook, _) = scaling_hook(1.0, 0.5);
    let mix_halved = steady_rms(&one_speaker(|m| m.set_hook(Some(Box::new(hook))), false));
    assert!(
        (db(mix_halved, plain) + 6.0).abs() < 0.5,
        "{}",
        db(mix_halved, plain)
    );
}

#[test]
fn a_mix_hook_that_changes_nothing_leaves_the_mix_bit_for_bit() {
    let plain = one_speaker(|_| {}, false);
    let (hook, _) = scaling_hook(1.0, 1.0);
    let hooked = one_speaker(|m| m.set_hook(Some(Box::new(hook))), false);
    assert!(
        plain
            .iter()
            .zip(&hooked)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
}

#[test]
fn mixing_with_a_hook_does_not_allocate() {
    let packets = tone_packets(100, 0);
    let mut mixer = Mixer::new().expect("mixer");
    let (hook, seen) = scaling_hook(0.5, 0.5);
    mixer.set_hook(Some(Box::new(hook)));
    let mut left = [0.0; FRAME_SAMPLES];
    let mut right = [0.0; FRAME_SAMPLES];
    let people = [SESSION, SESSION + 1, SESSION + 2];
    // The test hook records into a std `Mutex`, which on macOS allocates its pthread mutex on
    // the first lock; that is the test's own bookkeeping, not the mixer, so it happens first.
    drop(seen.lock().expect("seen"));
    let before = crate::dsp::tests::allocations();
    for (i, p) in packets.iter().enumerate() {
        let now = i as u64 * FRAME_MS;
        for &session in &people {
            mixer.push_packet(&packet(session, p, false), now + 1);
        }
        mixer.mix(&mut left, &mut right, None, now, &mut |_| {});
    }
    assert_eq!(crate::dsp::tests::allocations(), before);
}

#[test]
fn frame_time_counts_frames_slower_than_their_length() {
    let time = FrameTime::default();
    time.record(Duration::from_micros(300));
    time.record(Duration::from_micros(10_000));
    time.record(Duration::from_micros(10_300));
    assert_eq!(time.slow_frames(), 1, "only frames over 10 ms are slow");
    assert_eq!(time.max_us(), 10_300);
    time.reset();
    assert_eq!(time.slow_frames(), 0);
}

#[test]
fn frame_time_p99_leaves_out_the_slowest_percent() {
    let time = FrameTime::default();
    assert_eq!(time.p99_us(), 0, "no frames yet");
    for _ in 0..990 {
        time.record(Duration::from_micros(420));
    }
    for _ in 0..10 {
        time.record(Duration::from_micros(7_000));
    }
    assert_eq!(
        time.p99_us(),
        500,
        "rounded up to the end of the 400-500 µs bucket"
    );
    time.record(Duration::from_micros(7_000));
    assert_eq!(time.p99_us(), 7_100, "now more than 1 % are slow");
    time.reset();
    assert_eq!(time.p99_us(), 0);
}

#[test]
fn frame_time_p99_of_frames_over_10_ms_is_the_worst_time() {
    let time = FrameTime::default();
    for _ in 0..10 {
        time.record(Duration::from_micros(25_000));
    }
    assert_eq!(time.p99_us(), 25_000);
}

#[test]
fn frame_time_record_does_not_allocate() {
    let time = FrameTime::default();
    let before = crate::dsp::tests::allocations();
    for us in [0, 99, 100, 4_999, 10_000, 1_000_000] {
        time.record(Duration::from_micros(us));
    }
    assert_eq!(crate::dsp::tests::allocations(), before);
}
