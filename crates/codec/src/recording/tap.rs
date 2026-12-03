use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use super::RECORDING_FRAME;

/// Each queue holds 2 seconds of audio (FR-26.27).
pub const TAP_SECONDS: usize = 2;
/// The playback queue holds 2 seconds for up to this many people at once (spec 26, 6.3).
pub const TAP_MAX_PEOPLE: usize = 32;
const FRAMES_PER_SECOND: usize = 100;

/// One 10 ms mono frame handed from an audio thread to the recording writer.
#[derive(Clone, Copy)]
pub struct RecordFrame {
    /// When the frame was produced, on the monotonic clock both audio threads share.
    pub at: Instant,
    /// Whose voice it is (the own session for the microphone).
    pub session: u32,
    pub samples: [i16; RECORDING_FRAME],
}

/// State shared between a tap and the writer thread.
#[derive(Debug, Default)]
pub struct TapShared {
    /// Frames dropped because the writer fell behind (slow disk).
    pub dropped: AtomicU64,
    /// While set, the tap hands nothing over (the user is deafened, FR-26.11).
    pub paused: AtomicBool,
}

/// Producer side of a recording queue, owned by one audio thread. Pushing never blocks or
/// allocates: a full queue drops the frame and counts it.
pub struct RecordTap {
    producer: rtrb::Producer<RecordFrame>,
    shared: Arc<TapShared>,
}

impl RecordTap {
    /// A queue for one source (the microphone): 2 seconds.
    pub fn single(shared: Arc<TapShared>) -> (Self, rtrb::Consumer<RecordFrame>) {
        Self::with_frames(TAP_SECONDS * FRAMES_PER_SECOND, shared)
    }

    /// A queue for everyone the user hears: 2 seconds for up to [`TAP_MAX_PEOPLE`].
    pub fn people(shared: Arc<TapShared>) -> (Self, rtrb::Consumer<RecordFrame>) {
        Self::with_frames(TAP_SECONDS * FRAMES_PER_SECOND * TAP_MAX_PEOPLE, shared)
    }

    pub fn with_frames(
        frames: usize,
        shared: Arc<TapShared>,
    ) -> (Self, rtrb::Consumer<RecordFrame>) {
        let (producer, consumer) = rtrb::RingBuffer::new(frames);
        (Self { producer, shared }, consumer)
    }

    pub fn paused(&self) -> bool {
        self.shared.paused.load(Ordering::Relaxed)
    }

    /// Hands a frame over (float samples in −1..1 are converted to 16 bit).
    pub fn push(&mut self, session: u32, at: Instant, frame: &[f32]) {
        if self.producer.is_full() {
            self.shared.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let mut samples = [0i16; RECORDING_FRAME];
        for (out, &s) in samples.iter_mut().zip(frame) {
            *out = (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
        }
        // Cannot fail: this thread is the only producer and the queue was not full.
        let _ = self.producer.push(RecordFrame {
            at,
            session,
            samples,
        });
    }
}
