//! The audio callbacks of Mumble plugins (spec 19, phase C, FR-19.51a … FR-19.51d).
//!
//! A plugin's audio callbacks run in its helper process, never on one of Mumcord's audio
//! threads. The two sides share one small file mapped into both processes ([`Layout`]); it has
//! one *lane* per callback:
//!
//! - **input**: the microphone after Mumcord's own processing, for `mumble_onAudioInput`;
//! - **sources**: each voice Mumcord is about to mix, for `mumble_onAudioSourceFetched`;
//! - **output**: the final mix, for `mumble_onAudioOutputAboutToPlay`.
//!
//! A lane carries one *batch* at a time: Mumcord's audio thread writes the frames of one
//! 10 ms frame into it and publishes the batch with a counter (`submitted`); the helper's
//! audio thread runs the callbacks and publishes the result with a second counter (`done`).
//! Nobody ever waits: Mumcord's audio thread looks at the result of the previous frame when it
//! handles the next one, so a lane adds exactly one frame (10 ms) of delay while it is in use
//! (FR-19.51c), and a lane whose batch is not finished is simply not used for that frame.
//!
//! The time budget (FR-19.51b): a result counts only if the batch was finished in time for
//! the next frame and the plugin took at most [`BUDGET`] for it. Otherwise the frame passes
//! unchanged and a miss is counted ([`AudioStats`]); Mumcord turns "Audio access" off after
//! [`MISS_LIMIT`] misses within [`MISS_WINDOW`] or no answer for [`SILENCE_LIMIT`].
//!
//! Everything in the file is an atomic, so the two processes never race in the sense of the
//! memory model. What the helper writes is untrusted: counts are capped and samples that are
//! not finite numbers or out of range are cleaned before Mumcord uses them.
//!
//! [`tap`] is Mumcord's side (the parts used on the audio threads allocate nothing, take no
//! lock and make no system call), [`serve`] the helper's.

pub(crate) mod map;
pub mod serve;
pub mod tap;

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

pub use tap::{AudioBridge, AudioHub, AudioStats, InputTap, MixTap};

/// Samples per channel of one frame: 10 ms at 48 kHz, Mumcord's audio frame.
pub const FRAME_SAMPLES: usize = 480;
/// Mumcord's sample rate, as handed to the callbacks.
pub const SAMPLE_RATE: u32 = 48_000;
/// Voices one batch of the sources lane can carry; the mixer's number of voices.
pub const MAX_SOURCES: usize = 32;
/// Channels of the output mix (stereo); the microphone and each voice are mono.
pub const MAX_CHANNELS: usize = 2;
const JOB_SAMPLES: usize = FRAME_SAMPLES * MAX_CHANNELS;

/// Longest time a plugin may take for one frame (FR-19.51b).
pub const BUDGET: Duration = Duration::from_millis(2);
/// More misses than this within [`MISS_WINDOW`] turn "Audio access" off (FR-19.51b).
pub const MISS_LIMIT: u64 = 50;
pub const MISS_WINDOW: Duration = Duration::from_secs(10);
/// A lane whose batch is not finished for this long turns "Audio access" off (FR-19.51b).
pub const SILENCE_LIMIT: Duration = Duration::from_secs(1);
/// [`SILENCE_LIMIT`] in frames, as Mumcord's audio threads count it.
pub const SILENCE_FRAMES: u32 = 100;

/// Bits of the lanes in use, as Mumcord and the helper agree on them.
pub const LANE_INPUT: u32 = 1 << 0;
pub const LANE_SOURCES: u32 = 1 << 1;
pub const LANE_OUTPUT: u32 = 1 << 2;
pub const ALL_LANES: u32 = LANE_INPUT | LANE_SOURCES | LANE_OUTPUT;

/// Marks a file Mumcord set up; the helper refuses anything else.
const MAGIC: u64 = u64::from_le_bytes(*b"MCAUDIO1");

/// Job flag: the audio is speech (`isSpeech`).
const FLAG_SPEECH: u32 = 1 << 0;
/// Job flag set by the helper: the plugin changed the samples (its callback returned true).
const FLAG_MODIFIED: u32 = 1 << 1;

/// One callback's worth of audio.
#[repr(C)]
struct Job {
    /// The voice's user id (session) for the sources lane.
    user: AtomicU32,
    /// Samples per channel.
    samples: AtomicU32,
    channels: AtomicU32,
    flags: AtomicU32,
    /// Interleaved `f32` samples, stored as their bits.
    pcm: [AtomicU32; JOB_SAMPLES],
}

impl Job {
    fn sample(&self, index: usize) -> f32 {
        f32::from_bits(self.pcm[index].load(Ordering::Relaxed))
    }

    fn set_sample(&self, index: usize, value: f32) {
        self.pcm[index].store(value.to_bits(), Ordering::Relaxed);
    }
}

/// One batch at a time of one callback.
#[repr(C)]
struct Lane<const N: usize> {
    /// The last batch Mumcord handed over; only Mumcord writes it.
    submitted: AtomicU64,
    /// The last batch the helper finished; only the helper writes it.
    done: AtomicU64,
    /// Jobs in the current batch.
    jobs: AtomicU32,
    /// How long the plugin took for the finished batch, in µs.
    elapsed_us: AtomicU32,
    job: [Job; N],
}

impl<const N: usize> Lane<N> {
    /// The lane as a view without its size, for code shared by all lanes.
    fn view(&self) -> LaneView<'_> {
        LaneView {
            submitted: &self.submitted,
            done: &self.done,
            jobs: &self.jobs,
            elapsed_us: &self.elapsed_us,
            job: &self.job,
        }
    }
}

struct LaneView<'a> {
    submitted: &'a AtomicU64,
    done: &'a AtomicU64,
    jobs: &'a AtomicU32,
    elapsed_us: &'a AtomicU32,
    job: &'a [Job],
}

/// The whole shared file.
#[repr(C)]
pub struct Layout {
    magic: AtomicU64,
    input: Lane<1>,
    sources: Lane<MAX_SOURCES>,
    output: Lane<1>,
}

/// A lane by its bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LaneKind {
    Input = 0,
    Sources = 1,
    Output = 2,
}

impl LaneKind {
    fn bit(self) -> u32 {
        1 << self as u32
    }
}

impl Layout {
    fn lane(&self, kind: LaneKind) -> LaneView<'_> {
        match kind {
            LaneKind::Input => self.input.view(),
            LaneKind::Sources => self.sources.view(),
            LaneKind::Output => self.output.view(),
        }
    }
}

/// A sample a plugin handed back, made safe for Mumcord's pipeline.
fn clean(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shared_file_stays_small() {
        // Sized once per plugin with audio access; a change here is a change of the format.
        assert!(size_of::<Layout>() < 160 * 1024, "{}", size_of::<Layout>());
        assert_eq!(align_of::<Layout>(), 8);
    }

    #[test]
    fn samples_from_a_plugin_are_cleaned() {
        assert_eq!(clean(f32::NAN), 0.0);
        assert_eq!(clean(f32::INFINITY), 0.0);
        assert_eq!(clean(3.0), 1.0);
        assert_eq!(clean(-3.0), -1.0);
        assert_eq!(clean(0.25), 0.25);
    }

    #[test]
    fn the_default_bridge_is_created_in_the_private_exchange_folder() {
        assert!(AudioBridge::create().is_ok());
    }
}
