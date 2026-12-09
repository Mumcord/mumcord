//! Places 10 ms frames from the playback and the capture thread on one timeline that starts
//! when the recording started (spec 26, 6.2). Both threads stamp frames with the same
//! monotonic clock, so placing by time keeps their devices' clocks from drifting apart.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use mumcord_codec::recording::{RECORDING_FRAME, RecordFrame};

const SLOT: Duration = Duration::from_millis(10);
/// Frames further ahead than this are bogus (a clock jump) and dropped.
const MAX_AHEAD_SLOTS: u64 = 1000;
/// How far (in slots) a source's frames may sit from their time while they still follow each
/// other back to back. Covers the largest burst a device callback hands over (a few tens of
/// milliseconds); a source further behind starts again at its time (after a pause, or a slow
/// clock), a source further ahead loses a frame (a fast clock).
const TOLERANCE_SLOTS: u64 = 5;

pub(crate) struct Timeline {
    start: Instant,
    /// Index of the first slot not handed out yet.
    written: u64,
    /// Sums of the slots from `written` on.
    slots: VecDeque<[i32; RECORDING_FRAME]>,
    /// The last slot each source filled.
    last: HashMap<u32, u64>,
}

impl Timeline {
    pub(crate) fn new(start: Instant) -> Self {
        Self::starting_at(start, 0)
    }

    /// A timeline whose first `written` slots were handed out already, e.g. for a person who
    /// joins a running recording; the file in front of it is padded with silence instead.
    pub(crate) fn starting_at(start: Instant, written: u64) -> Self {
        Self {
            start,
            written,
            slots: VecDeque::new(),
            last: HashMap::new(),
        }
    }

    /// Adds a frame to its slot. Returns the slot, or `None` if the frame came too late (its
    /// slot was written already) or its source ran more than [`TOLERANCE_SLOTS`] ahead.
    pub(crate) fn push(&mut self, frame: &RecordFrame) -> Option<u64> {
        let natural = self.slot_at(frame.at)?;
        let mut slot = natural;
        if let Some(&last) = self.last.get(&frame.session) {
            // A source's frames follow each other without a gap as long as they stay near their
            // time: devices hand over several frames per callback, all stamped at about the same
            // moment, so placing each by its own time would drop and spread them (#1041).
            let next = last + 1;
            if next > natural + TOLERANCE_SLOTS {
                // A fast clock: lose a frame now and then instead of drifting.
                return None;
            }
            if next + TOLERANCE_SLOTS >= natural {
                slot = next;
            }
        }
        if slot < self.written || slot >= self.written + MAX_AHEAD_SLOTS {
            return None;
        }
        let index = usize::try_from(slot - self.written).ok()?;
        if self.slots.len() <= index {
            self.slots.resize(index + 1, [0; RECORDING_FRAME]);
        }
        for (sum, &sample) in self.slots[index].iter_mut().zip(&frame.samples) {
            *sum += i32::from(sample);
        }
        self.last.insert(frame.session, slot);
        Some(slot)
    }

    /// Hands out every slot that ended before `until`, mixed and limited, in order; slots
    /// nobody filled are silence.
    pub(crate) fn drain(&mut self, until: Instant, mut out: impl FnMut(&[i16; RECORDING_FRAME])) {
        let end = self.slot_at(until).unwrap_or(0);
        let mut frame = [0i16; RECORDING_FRAME];
        while self.written < end {
            let sums = self.slots.pop_front().unwrap_or([0; RECORDING_FRAME]);
            for (out, &sum) in frame.iter_mut().zip(&sums) {
                *out = soft_limit(sum);
            }
            out(&frame);
            self.written += 1;
        }
    }

    /// Slots handed out so far, i.e. the recorded length in 10 ms.
    pub(crate) fn written(&self) -> u64 {
        self.written
    }

    fn slot_at(&self, at: Instant) -> Option<u64> {
        let since = at.checked_duration_since(self.start)?;
        // The slot the frame's time falls in: with the move to the next slot this keeps every
        // frame within one slot (10 ms) of its time.
        Some((since.as_micros() / SLOT.as_micros()) as u64)
    }
}

/// Keeps the sum of several voices from clipping: linear up to 90 % of full scale, then a soft
/// knee that approaches full scale (FR-26.13).
fn soft_limit(sum: i32) -> i16 {
    const KNEE: f32 = 0.9;
    if sum.unsigned_abs() <= (KNEE * 32767.0) as u32 {
        return sum as i16;
    }
    let x = sum as f32 / 32767.0;
    let magnitude = x.abs();
    let limited = if magnitude <= KNEE {
        magnitude
    } else {
        KNEE + (1.0 - KNEE) * ((magnitude - KNEE) / (1.0 - KNEE)).tanh()
    };
    (limited.copysign(x) * 32767.0) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(at: Instant, session: u32, value: i16) -> RecordFrame {
        RecordFrame {
            at,
            session,
            samples: [value; RECORDING_FRAME],
        }
    }

    #[test]
    fn two_sources_are_summed_and_gaps_are_silence() {
        let start = Instant::now();
        let mut timeline = Timeline::new(start);
        timeline.push(&frame(start + SLOT * 2, 1, 100));
        timeline.push(&frame(start + SLOT * 2, 2, 50));
        let mut frames = Vec::new();
        timeline.drain(start + SLOT * 4, |f| frames.push(f[0]));
        assert_eq!(frames, vec![0, 0, 150, 0]);
        assert_eq!(timeline.written(), 4);
    }

    #[test]
    fn a_timeline_started_late_hands_out_only_the_slots_after_its_start() {
        let start = Instant::now();
        let mut timeline = Timeline::starting_at(start, 3);
        assert_eq!(timeline.push(&frame(start + SLOT * 2, 1, 1)), None);
        assert_eq!(timeline.push(&frame(start + SLOT * 4, 1, 7)), Some(4));
        let mut frames = Vec::new();
        timeline.drain(start + SLOT * 6, |f| frames.push(f[0]));
        assert_eq!(frames, vec![0, 7, 0]);
        assert_eq!(timeline.written(), 6);
    }

    #[test]
    fn late_frames_are_dropped() {
        let start = Instant::now();
        let mut timeline = Timeline::new(start);
        timeline.drain(start + SLOT * 5, |_| {});
        assert_eq!(timeline.push(&frame(start + SLOT * 2, 1, 1)), None);
        assert_eq!(timeline.push(&frame(start + SLOT * 5, 1, 1)), Some(5));
    }

    /// #1041: audio devices hand over several 10 ms frames per callback, all stamped at about
    /// the same time. Every frame must still land on its own slot, back to back, or the
    /// recording clicks (dropped frames) and stutters (silent slots in between).
    fn bursts_play_back_to_back(frames_per_callback: u32) {
        let start = Instant::now();
        let mut timeline = Timeline::new(start);
        let mut slots = Vec::new();
        for callback in 0..50u32 {
            let at = start + SLOT * (callback * frames_per_callback);
            for _ in 0..frames_per_callback {
                slots.extend(timeline.push(&frame(at, 1, 1)));
            }
        }
        let expected: Vec<u64> = (0..u64::from(50 * frames_per_callback)).collect();
        assert_eq!(slots, expected);
    }

    #[test]
    fn frames_handed_over_in_bursts_are_neither_dropped_nor_spread_out() {
        for frames in [2, 3, 4, 5] {
            bursts_play_back_to_back(frames);
        }
    }

    #[test]
    fn a_source_that_starts_again_after_a_pause_lands_at_its_time() {
        let start = Instant::now();
        let mut timeline = Timeline::new(start);
        assert_eq!(timeline.push(&frame(start, 1, 1)), Some(0));
        assert_eq!(timeline.push(&frame(start + SLOT * 50, 1, 1)), Some(50));
    }

    #[test]
    fn loud_sums_are_limited_instead_of_wrapping() {
        assert_eq!(soft_limit(1000), 1000);
        assert!(soft_limit(3 * 30_000) > 30_000);
        assert!(soft_limit(-3 * 30_000) < -30_000);
        assert!(soft_limit(10 * 32_767) > 32_000);
    }

    /// AC-26.3: sources whose clocks drift by up to 0.1 % against the timeline stay within
    /// [`TOLERANCE_SLOTS`] of their time over an hour. `periods_us` are the sources' frame periods.
    fn drift_stays_bounded(periods_us: &[u64]) {
        let start = Instant::now();
        let mut timeline = Timeline::new(start);
        let hour_us = 3_600_000_000u64;
        let mut next = vec![0u64; periods_us.len()];
        let mut worst = 0f64;
        let mut last_drain = 0u64;
        loop {
            // Frames of all sources arrive in time order; the writer drains 200 ms behind.
            let Some((source, at_us)) = periods_us
                .iter()
                .zip(&next)
                .map(|(period, n)| n * period)
                .enumerate()
                .min_by_key(|&(_, at)| at)
            else {
                return;
            };
            if at_us >= hour_us {
                break;
            }
            next[source] += 1;
            let at = start + Duration::from_micros(at_us);
            if let Some(slot) = timeline.push(&frame(at, source as u32, 1)) {
                let exact = at_us as f64 / 10_000.0;
                worst = worst.max((slot as f64 - exact).abs());
            }
            if at_us >= last_drain + 1_000_000 {
                last_drain = at_us;
                timeline.drain(at - Duration::from_millis(200), |_| {});
            }
        }
        assert!(
            worst <= TOLERANCE_SLOTS as f64 + 1.0,
            "offset {worst} slots"
        );
    }

    #[test]
    fn a_slow_clock_stays_near_its_time_over_an_hour() {
        drift_stays_bounded(&[10_000, 10_010]);
    }

    #[test]
    fn a_fast_clock_stays_near_its_time_over_an_hour() {
        drift_stays_bounded(&[10_000, 9_990]);
    }

    /// Phase B: many people at once, each with its own clock (per-person files line up by the
    /// same rule).
    #[test]
    fn many_drifting_clocks_stay_near_their_time_over_an_hour() {
        drift_stays_bounded(&[10_000, 10_010, 9_990, 10_005, 9_995, 10_002, 9_998, 10_007]);
    }
}
