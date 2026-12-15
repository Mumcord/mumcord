//! The helper's side of the audio exchange: one thread that runs the plugin's audio callbacks
//! for every batch Mumcord hands over (FR-19.51a).
//!
//! Upstream calls the audio callbacks from its audio threads, not from the plugin's main
//! thread, and so does the helper. The thread checks the lanes every [`POLL`]; a frame is due
//! every 10 ms, so a batch waits at most that long before its callback starts.

use std::fs::File;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::map::Mapping;
use super::{
    FLAG_MODIFIED, FLAG_SPEECH, FRAME_SAMPLES, JOB_SAMPLES, LANE_INPUT, LANE_OUTPUT, LANE_SOURCES,
    LaneKind, LaneView, MAGIC, MAX_CHANNELS, SAMPLE_RATE,
};
use crate::abi::{OnAudioInputFn, OnAudioOutputAboutToPlayFn, OnAudioSourceFetchedFn};

/// How often the audio thread looks for work while it has none.
const POLL: Duration = Duration::from_micros(500);

/// The plugin's audio callbacks, as far as it has them.
#[derive(Clone, Copy, Default)]
pub struct Callbacks {
    pub input: Option<OnAudioInputFn>,
    pub source: Option<OnAudioSourceFetchedFn>,
    pub output: Option<OnAudioOutputAboutToPlayFn>,
}

impl Callbacks {
    /// The lanes these callbacks serve (`LANE_*`).
    pub fn lanes(&self) -> u32 {
        let mut lanes = 0;
        if self.input.is_some() {
            lanes |= LANE_INPUT;
        }
        if self.source.is_some() {
            lanes |= LANE_SOURCES;
        }
        if self.output.is_some() {
            lanes |= LANE_OUTPUT;
        }
        lanes
    }
}

/// The running audio thread; ends it when dropped.
pub struct AudioThread {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl AudioThread {
    /// Maps the file Mumcord handed over and starts serving it with `callbacks`.
    ///
    /// # Safety
    ///
    /// The callbacks must stay callable until the returned value is dropped.
    pub unsafe fn start(file: &File, callbacks: Callbacks) -> io::Result<Self> {
        let mapping = Mapping::open(file)?;
        if mapping.layout().magic.load(Ordering::Acquire) != MAGIC {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        let stop = Arc::new(AtomicBool::new(false));
        let thread = thread::Builder::new().name("audio".to_owned()).spawn({
            let stop = stop.clone();
            move || serve(&mapping, callbacks, &stop)
        })?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for AudioThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            // Waits for the callback that runs right now, at most; a plugin that hangs in it
            // is ended by Mumcord's watchdog.
            let _ = thread.join();
        }
    }
}

fn serve(mapping: &Mapping, callbacks: Callbacks, stop: &AtomicBool) {
    let layout = mapping.layout();
    let mut scratch = Scratch {
        floats: [0.0; JOB_SAMPLES],
        shorts: [0; JOB_SAMPLES],
    };
    while !stop.load(Ordering::Relaxed) {
        let mut worked = false;
        for kind in [LaneKind::Input, LaneKind::Sources, LaneKind::Output] {
            worked |= serve_lane(&layout.lane(kind), kind, callbacks, &mut scratch);
        }
        if !worked {
            thread::sleep(POLL);
        }
    }
}

struct Scratch {
    floats: [f32; JOB_SAMPLES],
    shorts: [i16; JOB_SAMPLES],
}

/// Runs the callback for every job of a new batch; `false` if there was none.
fn serve_lane(
    lane: &LaneView<'_>,
    kind: LaneKind,
    callbacks: Callbacks,
    scratch: &mut Scratch,
) -> bool {
    let batch = lane.submitted.load(Ordering::Acquire);
    if batch == lane.done.load(Ordering::Relaxed) {
        return false;
    }
    let started = Instant::now();
    let jobs = (lane.jobs.load(Ordering::Relaxed) as usize).min(lane.job.len());
    for job in &lane.job[..jobs] {
        let samples = (job.samples.load(Ordering::Relaxed) as usize).min(FRAME_SAMPLES);
        let channels = (job.channels.load(Ordering::Relaxed) as usize).clamp(1, MAX_CHANNELS);
        let flags = job.flags.load(Ordering::Relaxed);
        let speech = flags & FLAG_SPEECH != 0;
        let count = samples * channels;
        for (i, value) in scratch.floats[..count].iter_mut().enumerate() {
            *value = job.sample(i);
        }
        // SAFETY: each callback gets a buffer of `samples × channels` values of its type, as
        // upstream's interface defines (`MumblePlugin.h`), and may change them in place.
        let modified = unsafe {
            match kind {
                LaneKind::Input => callbacks.input.is_some_and(|input| {
                    for (short, &value) in scratch.shorts.iter_mut().zip(&scratch.floats[..count]) {
                        *short = to_short(value);
                    }
                    let modified = input(
                        scratch.shorts.as_mut_ptr(),
                        samples as u32,
                        channels as u16,
                        SAMPLE_RATE,
                        speech,
                    );
                    for (value, &short) in scratch.floats.iter_mut().zip(&scratch.shorts[..count]) {
                        *value = f32::from(short) / 32768.0;
                    }
                    modified
                }),
                LaneKind::Sources => callbacks.source.is_some_and(|source| {
                    source(
                        scratch.floats.as_mut_ptr(),
                        samples as u32,
                        channels as u16,
                        SAMPLE_RATE,
                        speech,
                        job.user.load(Ordering::Relaxed),
                    )
                }),
                LaneKind::Output => callbacks.output.is_some_and(|output| {
                    output(
                        scratch.floats.as_mut_ptr(),
                        samples as u32,
                        channels as u16,
                        SAMPLE_RATE,
                    )
                }),
            }
        };
        if modified {
            for (i, &value) in scratch.floats[..count].iter().enumerate() {
                job.set_sample(i, value);
            }
            job.flags.store(flags | FLAG_MODIFIED, Ordering::Relaxed);
        } else {
            job.flags.store(flags & !FLAG_MODIFIED, Ordering::Relaxed);
        }
    }
    let elapsed = u32::try_from(started.elapsed().as_micros()).unwrap_or(u32::MAX);
    lane.elapsed_us.store(elapsed, Ordering::Relaxed);
    lane.done.store(batch, Ordering::Release);
    true
}

fn to_short(value: f32) -> i16 {
    (value.clamp(-1.0, 1.0) * 32767.0).round() as i16
}
