//! Places 10 ms frames from the playback and the capture thread on one timeline that starts
//! when the recording started (spec 26, 6.2). Both threads stamp frames with the same
//! monotonic clock, so placing by time keeps their devices' clocks from drifting apart.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use mumcord_codec::recording::{RECORDING_FRAME, RecordFrame};

const SLOT: Duration = Duration::from_millis(10);
/// Frames further ahead than this are bogus (a clock jump) and dropped.
const MAX_AHEAD_SLOTS: u64 = 1000;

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
        Self {
            start,
            written: 0,
            slots: VecDeque::new(),
            last: HashMap::new(),
        }
    }

    /// Adds a frame to its slot. Returns the slot, or `None` if the frame came too late (its
    /// slot was written already) or would land more than one slot after its time.
    pub(crate) fn push(&mut self, frame: &RecordFrame) -> Option<u64> {
        let natural = self.slot_at(frame.at)?;
        let mut slot = natural;
        if let Some(&last) = self.last.get(&frame.session)
            && slot <= last
        {
            // A frame on an already filled slot of the same source moves to the next one,
            // but never more than one slot away from its time: a source with a fast clock
            // loses a frame now and then instead of drifting.
            if last > natural {
                return None;
            }
            slot = last + 1;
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
    fn late_frames_are_dropped() {
        let start = Instant::now();
        let mut timeline = Timeline::new(start);
        timeline.drain(start + SLOT * 5, |_| {});
        assert_eq!(timeline.push(&frame(start + SLOT * 2, 1, 1)), None);
        assert_eq!(timeline.push(&frame(start + SLOT * 5, 1, 1)), Some(5));
    }

    #[test]
    fn loud_sums_are_limited_instead_of_wrapping() {
        assert_eq!(soft_limit(1000), 1000);
        assert!(soft_limit(3 * 30_000) > 30_000);
        assert!(soft_limit(-3 * 30_000) < -30_000);
        assert!(soft_limit(10 * 32_767) > 32_000);
    }

    /// AC-26.3: clocks drifting by 0.1 % stay within 10 ms of their time over an hour.
    fn drift_stays_bounded(period_us: u64) {
        let start = Instant::now();
        let mut timeline = Timeline::new(start);
        let hour_us = 3_600_000_000u64;
        let (mut a, mut b) = (0u64, 0u64);
        let mut worst = 0f64;
        // Frames of both sources arrive in time order; the writer drains 200 ms behind.
        while a * 10_000 < hour_us {
            let (at_us, session) = if a * 10_000 <= b * period_us {
                a += 1;
                ((a - 1) * 10_000, 1)
            } else {
                b += 1;
                ((b - 1) * period_us, 2)
            };
            let at = start + Duration::from_micros(at_us);
            if let Some(slot) = timeline.push(&frame(at, session, 1)) {
                let exact = at_us as f64 / 10_000.0;
                worst = worst.max((slot as f64 - exact).abs());
            }
            if a % 100 == 0 && at_us > 200_000 {
                timeline.drain(at - Duration::from_millis(200), |_| {});
            }
        }
        assert!(worst <= 1.0, "offset {worst} slots");
    }

    #[test]
    fn a_slow_clock_stays_within_one_slot_over_an_hour() {
        drift_stays_bounded(10_010);
    }

    #[test]
    fn a_fast_clock_stays_within_one_slot_over_an_hour() {
        drift_stays_bounded(9_990);
    }
}
