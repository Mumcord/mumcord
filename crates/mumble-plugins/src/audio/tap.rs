//! Mumcord's side of the audio exchange.
//!
//! - [`AudioBridge`]: the shared file of one plugin and its counters; made and ended by the
//!   engine, never on an audio thread.
//! - [`AudioHub`]: the bridges in use, handed to every audio thread that wants them.
//! - [`InputTap`] (capture thread) and [`MixTap`] (playback thread): what the audio threads
//!   call for every frame. They allocate nothing, take no lock, make no system call and never
//!   wait for a plugin; with no bridge in use they leave the audio untouched.
//!
//! Each lane has one user at a time: the first tap that uses it claims it. A second
//! connection's audio thread passes its audio on unchanged while another one holds the lane.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::map::{Mapping, exchange_dir};
use super::{
    BUDGET, FLAG_MODIFIED, FLAG_SPEECH, FRAME_SAMPLES, JOB_SAMPLES, LaneKind, LaneView, MAGIC,
    MAX_CHANNELS, MAX_SOURCES, clean,
};

/// Plugins with audio access whose audio runs at the same time; each one adds a frame of delay
/// on the paths it uses.
pub const MAX_AUDIO_PLUGINS: usize = 4;

const LANES: usize = 3;
const BUDGET_US: u32 = BUDGET.as_micros() as u32;
/// Room for bridge changes queued for one audio thread.
const UPDATE_QUEUE: usize = 8;

type Frame = [f32; FRAME_SAMPLES];
type BridgeSet = [Option<Arc<AudioBridge>>; MAX_AUDIO_PLUGINS];

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Counters of one bridge, written by the audio threads.
#[derive(Debug, Default)]
pub struct AudioStats {
    frames: AtomicU64,
    misses: AtomicU64,
    stalled: [AtomicU32; LANES],
}

impl AudioStats {
    /// Frames that went through a lane of this plugin.
    pub fn frames(&self) -> u64 {
        self.frames.load(Ordering::Relaxed)
    }

    /// Frames that passed unchanged because the plugin was too slow (FR-19.51b).
    pub fn misses(&self) -> u64 {
        self.misses.load(Ordering::Relaxed)
    }

    /// Frames in a row for which a lane waited on the same unfinished batch: the longest of
    /// the lanes.
    pub fn stalled_frames(&self) -> u32 {
        self.stalled
            .iter()
            .map(|s| s.load(Ordering::Relaxed))
            .max()
            .unwrap_or(0)
    }

    fn miss(&self) {
        self.misses.fetch_add(1, Ordering::Relaxed);
    }
}

/// The shared audio file of one plugin's helper.
pub struct AudioBridge {
    mapping: Mapping,
    /// The file, until it is deleted.
    file: Mutex<Option<PathBuf>>,
    /// Lanes in use (`LANE_*`); none until the helper confirmed it serves the file.
    lanes: AtomicU32,
    /// The last batch handed over per lane; the copy in the file is the helper's to read.
    submitted: [AtomicU64; LANES],
    /// The tap that uses a lane; 0 for none.
    owners: [AtomicU64; LANES],
    stats: AudioStats,
}

impl AudioBridge {
    /// Creates the shared file in the user's private runtime or temporary folder.
    pub fn create() -> io::Result<Self> {
        Self::create_in(&exchange_dir())
    }

    pub fn create_in(dir: &Path) -> io::Result<Self> {
        let (mapping, path) = Mapping::create(dir)?;
        mapping.layout().magic.store(MAGIC, Ordering::Release);
        Ok(Self {
            mapping,
            file: Mutex::new(Some(path)),
            lanes: AtomicU32::new(0),
            submitted: Default::default(),
            owners: Default::default(),
            stats: AudioStats::default(),
        })
    }

    /// The file to name to the helper; `None` once it was deleted.
    pub fn path(&self) -> Option<PathBuf> {
        lock(&self.file).clone()
    }

    /// Deletes the file; both mappings stay valid. Called once the helper mapped it.
    pub fn remove_file(&self) {
        if let Some(path) = lock(&self.file).take()
            && let Err(error) = std::fs::remove_file(&path)
        {
            // Windows keeps a mapped file; it is tried again when the bridge ends.
            tracing::debug!(error = ?error.kind(), "the plugin audio file stays until the end");
            *lock(&self.file) = Some(path);
        }
    }

    /// Starts using these lanes (`LANE_*`), as far as the helper serves them.
    pub fn activate(&self, lanes: u32) {
        self.lanes
            .store(lanes & super::ALL_LANES, Ordering::Release);
    }

    /// Stops using every lane; the audio threads pass audio on unchanged from their next
    /// frame.
    pub fn deactivate(&self) {
        self.lanes.store(0, Ordering::Release);
    }

    pub fn lanes(&self) -> u32 {
        self.lanes.load(Ordering::Acquire)
    }

    pub fn stats(&self) -> &AudioStats {
        &self.stats
    }

    fn uses(&self, kind: LaneKind) -> bool {
        self.lanes() & kind.bit() != 0
    }

    /// Whether the tap `id` holds the lane, claiming it if it is free.
    fn claim(&self, kind: LaneKind, id: u64) -> bool {
        let owner = &self.owners[kind as usize];
        let current = owner.load(Ordering::Acquire);
        current == id
            || (current == 0
                && owner
                    .compare_exchange(0, id, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok())
    }

    fn release(&self, id: u64) {
        for owner in &self.owners {
            let _ = owner.compare_exchange(id, 0, Ordering::AcqRel, Ordering::Acquire);
        }
    }

    fn lane(&self, kind: LaneKind) -> LaneView<'_> {
        self.mapping.layout().lane(kind)
    }

    /// Whether the helper finished the last batch of the lane.
    fn idle(&self, kind: LaneKind) -> bool {
        self.lane(kind).done.load(Ordering::Acquire)
            == self.submitted[kind as usize].load(Ordering::Relaxed)
    }

    /// Hands the batch written into the lane over to the helper; returns its number.
    fn submit(&self, kind: LaneKind, jobs: usize) -> u64 {
        let lane = self.lane(kind);
        lane.jobs.store(jobs as u32, Ordering::Relaxed);
        let batch = self.submitted[kind as usize].load(Ordering::Relaxed) + 1;
        self.submitted[kind as usize].store(batch, Ordering::Relaxed);
        lane.submitted.store(batch, Ordering::Release);
        batch
    }

    /// Whether `batch` is finished, and if so whether in time (FR-19.51b).
    fn finished(&self, kind: LaneKind, batch: u64) -> Option<bool> {
        let lane = self.lane(kind);
        (lane.done.load(Ordering::Acquire) == batch)
            .then(|| lane.elapsed_us.load(Ordering::Relaxed) <= BUDGET_US)
    }

    fn stall(&self, kind: LaneKind, busy: bool) {
        let stalled = &self.stats.stalled[kind as usize];
        if busy {
            stalled.fetch_add(1, Ordering::Relaxed);
        } else {
            stalled.store(0, Ordering::Relaxed);
        }
    }
}

impl Drop for AudioBridge {
    fn drop(&mut self) {
        if let Some(path) = lock(&self.file).take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The bridges in use and the audio threads that use them.
#[derive(Default)]
pub struct AudioHub {
    state: Mutex<HubState>,
}

impl std::fmt::Debug for AudioHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioHub").finish_non_exhaustive()
    }
}

#[derive(Default)]
struct HubState {
    bridges: BridgeSet,
    taps: Vec<Subscriber>,
    /// Bridges no longer in use but maybe still held by an audio thread; freed here once
    /// nobody else holds them, so an audio thread never frees one.
    retired: Vec<Arc<AudioBridge>>,
}

struct Subscriber {
    updates: rtrb::Producer<BridgeSet>,
    /// The latest set did not fit into its queue yet.
    behind: bool,
}

impl AudioHub {
    /// Puts a bridge into use; `false` if [`MAX_AUDIO_PLUGINS`] are in use already.
    pub fn add(&self, bridge: Arc<AudioBridge>) -> bool {
        let mut state = lock(&self.state);
        let Some(free) = state.bridges.iter_mut().find(|b| b.is_none()) else {
            return false;
        };
        *free = Some(bridge);
        state.publish();
        true
    }

    /// Takes a bridge out of use. The audio threads let go of it with their next frame.
    pub fn remove(&self, bridge: &Arc<AudioBridge>) {
        let mut state = lock(&self.state);
        let Some(slot) = state
            .bridges
            .iter_mut()
            .find(|b| b.as_ref().is_some_and(|b| Arc::ptr_eq(b, bridge)))
        else {
            return;
        };
        if let Some(bridge) = slot.take() {
            state.retired.push(bridge);
        }
        state.publish();
    }

    /// Whether no bridge is in use.
    pub fn is_empty(&self) -> bool {
        lock(&self.state).bridges.iter().all(Option::is_none)
    }

    /// Retries what did not reach an audio thread and frees what nobody uses any more. Called
    /// now and then while bridges come and go.
    pub fn sweep(&self) {
        lock(&self.state).sweep();
    }

    /// A tap for a capture thread.
    pub fn input_tap(&self) -> InputTap {
        InputTap {
            core: self.subscribe(),
            stages: (0..MAX_AUDIO_PLUGINS)
                .map(|_| Box::new(SingleStage::default()))
                .collect::<Vec<_>>()
                .try_into()
                .unwrap_or_else(|_| unreachable!("one stage per bridge")),
        }
    }

    /// A tap for a playback thread.
    pub fn mix_tap(&self) -> MixTap {
        MixTap {
            core: self.subscribe(),
            sources: (0..MAX_AUDIO_PLUGINS)
                .map(|_| Box::new(SourceStage::default()))
                .collect::<Vec<_>>()
                .try_into()
                .unwrap_or_else(|_| unreachable!("one stage per bridge")),
            outputs: (0..MAX_AUDIO_PLUGINS)
                .map(|_| Box::new(SingleStage::default()))
                .collect::<Vec<_>>()
                .try_into()
                .unwrap_or_else(|_| unreachable!("one stage per bridge")),
        }
    }

    fn subscribe(&self) -> TapCore {
        static NEXT_TAP: AtomicU64 = AtomicU64::new(1);
        let (mut producer, updates) = rtrb::RingBuffer::new(UPDATE_QUEUE);
        let mut state = lock(&self.state);
        let behind = producer.push(state.bridges.clone()).is_err();
        state.taps.push(Subscriber {
            updates: producer,
            behind,
        });
        TapCore {
            id: NEXT_TAP.fetch_add(1, Ordering::Relaxed),
            updates,
            bridges: BridgeSet::default(),
            frame: 0,
        }
    }
}

impl HubState {
    fn publish(&mut self) {
        for tap in &mut self.taps {
            tap.behind = true;
        }
        self.sweep();
    }

    fn sweep(&mut self) {
        self.taps.retain(|tap| !tap.updates.is_abandoned());
        for tap in &mut self.taps {
            if tap.behind {
                tap.behind = tap.updates.push(self.bridges.clone()).is_err();
            }
        }
        self.retired.retain(|bridge| Arc::strong_count(bridge) > 1);
    }
}

/// What every tap has: its id, the bridges it uses and the frame count.
struct TapCore {
    id: u64,
    updates: rtrb::Consumer<BridgeSet>,
    bridges: BridgeSet,
    frame: u64,
}

impl TapCore {
    /// Takes the newest set of bridges, letting go of lanes of bridges no longer in it.
    fn refresh(&mut self) {
        while let Ok(set) = self.updates.pop() {
            for old in self.bridges.iter().flatten() {
                let kept = set.iter().flatten().any(|new| Arc::ptr_eq(old, new));
                if !kept {
                    old.release(self.id);
                }
            }
            // Only drops references: the hub keeps every bridge until nobody else holds it.
            self.bridges = set;
        }
        self.frame += 1;
    }

    /// The bridge in `slot` if this tap may use its `kind` lane for this frame.
    fn usable(&self, slot: usize, kind: LaneKind) -> Option<&Arc<AudioBridge>> {
        self.bridges[slot]
            .as_ref()
            .filter(|bridge| bridge.uses(kind) && bridge.claim(kind, self.id))
    }
}

impl Drop for TapCore {
    fn drop(&mut self) {
        for bridge in self.bridges.iter().flatten() {
            bridge.release(self.id);
        }
    }
}

/// Identifies a bridge for a stage without holding it.
fn identity(bridge: &Arc<AudioBridge>) -> usize {
    Arc::as_ptr(bridge) as usize
}

/// One single-job lane (microphone or output mix) of one bridge, for one tap.
struct SingleStage {
    /// The bridge this state belongs to.
    bridge: usize,
    /// The previous frame as it was handed in, interleaved; replaced by the plugin's result
    /// when that came in time.
    held: [f32; JOB_SAMPLES],
    held_speech: bool,
    has_held: bool,
    /// `held` is the plugin's result (or the plugin had nothing to change).
    held_ok: bool,
    /// The batch handed over for `held`, if any.
    waiting: Option<(u64, u64)>,
}

impl Default for SingleStage {
    fn default() -> Self {
        Self {
            bridge: 0,
            held: [0.0; JOB_SAMPLES],
            held_speech: false,
            has_held: false,
            held_ok: false,
            waiting: None,
        }
    }
}

impl SingleStage {
    fn reset(&mut self, bridge: usize) {
        self.bridge = bridge;
        self.has_held = false;
        self.held_ok = false;
        self.waiting = None;
    }

    /// Hands `channels` (one frame each) to the plugin and replaces them with the previous
    /// frame, as the plugin changed it if it was in time. Returns the speech flag of the
    /// returned frame.
    fn run(
        &mut self,
        bridge: &Arc<AudioBridge>,
        kind: LaneKind,
        frame: u64,
        channels: &mut [&mut Frame],
        speech: bool,
    ) -> bool {
        if self.bridge != identity(bridge) {
            self.reset(identity(bridge));
        }
        let count = channels.len().min(MAX_CHANNELS);
        let lane = bridge.lane(kind);
        let job = &lane.job[0];
        if let Some((batch, of_frame)) = self.waiting
            && let Some(in_time) = bridge.finished(kind, batch)
        {
            self.waiting = None;
            if in_time && of_frame + 1 == frame {
                self.held_ok = true;
                if job.flags.load(Ordering::Relaxed) & FLAG_MODIFIED != 0 {
                    for (i, held) in self.held[..FRAME_SAMPLES * count].iter_mut().enumerate() {
                        *held = clean(job.sample(i));
                    }
                }
            }
        }

        let out_speech = self.held_speech;
        let had = self.has_held;
        for (c, channel) in channels.iter_mut().take(count).enumerate() {
            for (s, sample) in channel.iter_mut().enumerate() {
                let held = &mut self.held[s * count + c];
                let previous = if had { *held } else { 0.0 };
                *held = *sample;
                *sample = previous;
            }
        }
        if had && !self.held_ok {
            bridge.stats.miss();
        }
        bridge.stats.frames.fetch_add(1, Ordering::Relaxed);
        self.has_held = true;
        self.held_ok = false;
        self.held_speech = speech;

        let idle = bridge.idle(kind);
        bridge.stall(kind, !idle);
        if idle {
            job.user.store(0, Ordering::Relaxed);
            job.samples.store(FRAME_SAMPLES as u32, Ordering::Relaxed);
            job.channels.store(count as u32, Ordering::Relaxed);
            job.flags
                .store(if speech { FLAG_SPEECH } else { 0 }, Ordering::Relaxed);
            for (i, &sample) in self.held[..FRAME_SAMPLES * count].iter().enumerate() {
                job.set_sample(i, sample);
            }
            self.waiting = Some((bridge.submit(kind, 1), frame));
        }
        had && out_speech
    }
}

/// The capture thread's tap: the microphone for `mumble_onAudioInput`.
pub struct InputTap {
    core: TapCore,
    stages: [Box<SingleStage>; MAX_AUDIO_PLUGINS],
}

impl InputTap {
    /// Runs one microphone frame (after Mumcord's own processing) through the plugins with
    /// audio access, one after the other. `speech` says whether the frame would be sent; the
    /// returned flag belongs to the frame now in `frame`. Leaves both untouched while no
    /// plugin uses the microphone.
    pub fn process(&mut self, frame: &mut Frame, speech: bool) -> bool {
        self.core.refresh();
        let mut speech = speech;
        for (slot, stage) in self.stages.iter_mut().enumerate() {
            match self.core.usable(slot, LaneKind::Input) {
                Some(bridge) => {
                    speech = stage.run(
                        bridge,
                        LaneKind::Input,
                        self.core.frame,
                        &mut [frame],
                        speech,
                    );
                }
                None => stage.reset(0),
            }
        }
        speech
    }
}

/// The voices of one bridge's sources lane, for one tap.
struct SourceStage {
    bridge: usize,
    held: [Frame; MAX_SOURCES],
    /// Session and frame of each held voice; frame 0 for none.
    held_session: [u32; MAX_SOURCES],
    held_frame: [u64; MAX_SOURCES],
    held_ok: [bool; MAX_SOURCES],
    /// The batch handed over and its frame, with the voice slot and session of each job.
    waiting: Option<(u64, u64)>,
    job_slot: [usize; MAX_SOURCES],
    job_session: [u32; MAX_SOURCES],
    waiting_jobs: usize,
    /// This frame uses the lane; jobs go into it while `open`.
    on: bool,
    open: bool,
    batch: usize,
    missed: bool,
}

impl Default for SourceStage {
    fn default() -> Self {
        Self {
            bridge: 0,
            held: [[0.0; FRAME_SAMPLES]; MAX_SOURCES],
            held_session: [0; MAX_SOURCES],
            held_frame: [0; MAX_SOURCES],
            held_ok: [false; MAX_SOURCES],
            waiting: None,
            job_slot: [0; MAX_SOURCES],
            job_session: [0; MAX_SOURCES],
            waiting_jobs: 0,
            on: false,
            open: false,
            batch: 0,
            missed: false,
        }
    }
}

impl SourceStage {
    fn reset(&mut self, bridge: usize) {
        self.bridge = bridge;
        self.held_frame = [0; MAX_SOURCES];
        self.waiting = None;
        self.on = false;
    }

    fn begin(&mut self, bridge: &Arc<AudioBridge>, frame: u64) {
        if self.bridge != identity(bridge) {
            self.reset(identity(bridge));
        }
        let kind = LaneKind::Sources;
        if let Some((batch, of_frame)) = self.waiting
            && let Some(in_time) = bridge.finished(kind, batch)
        {
            self.waiting = None;
            if in_time && of_frame + 1 == frame {
                let lane = bridge.lane(kind);
                for j in 0..self.waiting_jobs {
                    let slot = self.job_slot[j];
                    if self.held_frame[slot] != of_frame
                        || self.held_session[slot] != self.job_session[j]
                    {
                        continue;
                    }
                    self.held_ok[slot] = true;
                    let job = &lane.job[j];
                    if job.flags.load(Ordering::Relaxed) & FLAG_MODIFIED != 0 {
                        for (i, held) in self.held[slot].iter_mut().enumerate() {
                            *held = clean(job.sample(i));
                        }
                    }
                }
            }
        }
        self.on = true;
        self.open = bridge.idle(kind);
        bridge.stall(kind, !self.open);
        self.batch = 0;
        self.missed = false;
    }

    fn source(
        &mut self,
        bridge: &AudioBridge,
        frame: u64,
        slot: usize,
        session: u32,
        audio: &mut Frame,
    ) {
        if !self.on || slot >= MAX_SOURCES {
            return;
        }
        let had = self.held_frame[slot] != 0
            && self.held_frame[slot] + 1 == frame
            && self.held_session[slot] == session;
        let held = &mut self.held[slot];
        for (sample, held) in audio.iter_mut().zip(held.iter_mut()) {
            let previous = if had { *held } else { 0.0 };
            *held = *sample;
            *sample = previous;
        }
        if had && !self.held_ok[slot] && !self.missed {
            // One miss per frame, however many voices were late.
            self.missed = true;
            bridge.stats.miss();
        }
        self.held_session[slot] = session;
        self.held_frame[slot] = frame;
        self.held_ok[slot] = false;
        if self.open && self.batch < MAX_SOURCES {
            let job = &bridge.lane(LaneKind::Sources).job[self.batch];
            job.user.store(session, Ordering::Relaxed);
            job.samples.store(FRAME_SAMPLES as u32, Ordering::Relaxed);
            job.channels.store(1, Ordering::Relaxed);
            job.flags.store(FLAG_SPEECH, Ordering::Relaxed);
            for (i, &sample) in self.held[slot].iter().enumerate() {
                job.set_sample(i, sample);
            }
            self.job_slot[self.batch] = slot;
            self.job_session[self.batch] = session;
            self.batch += 1;
        }
    }

    fn end(&mut self, bridge: &AudioBridge, frame: u64) {
        if self.on && self.open && self.batch > 0 {
            bridge.stats.frames.fetch_add(1, Ordering::Relaxed);
            let batch = bridge.submit(LaneKind::Sources, self.batch);
            self.waiting = Some((batch, frame));
            self.waiting_jobs = self.batch;
        }
        self.on = false;
    }
}

/// The playback thread's tap: each voice for `mumble_onAudioSourceFetched` and the final mix
/// for `mumble_onAudioOutputAboutToPlay`. Per mixed frame: [`begin`](Self::begin), then
/// [`source`](Self::source) for each voice, [`end`](Self::end) before the voices are added up
/// and [`output`](Self::output) with the result.
pub struct MixTap {
    core: TapCore,
    sources: [Box<SourceStage>; MAX_AUDIO_PLUGINS],
    outputs: [Box<SingleStage>; MAX_AUDIO_PLUGINS],
}

impl MixTap {
    pub fn begin(&mut self) {
        self.core.refresh();
        for (slot, stage) in self.sources.iter_mut().enumerate() {
            match self.core.usable(slot, LaneKind::Sources) {
                Some(bridge) => stage.begin(bridge, self.core.frame),
                None => stage.reset(0),
            }
        }
    }

    /// One voice (mixer slot and session) about to be mixed; replaced by its previous frame.
    pub fn source(&mut self, slot: usize, session: u32, audio: &mut Frame) {
        for (index, stage) in self.sources.iter_mut().enumerate() {
            if let Some(bridge) = &self.core.bridges[index] {
                stage.source(bridge, self.core.frame, slot, session, audio);
            }
        }
    }

    pub fn end(&mut self) {
        for (index, stage) in self.sources.iter_mut().enumerate() {
            if let Some(bridge) = &self.core.bridges[index] {
                stage.end(bridge, self.core.frame);
            }
        }
    }

    /// The final stereo mix; replaced by the previous one.
    pub fn output(&mut self, left: &mut Frame, right: &mut Frame) {
        for (slot, stage) in self.outputs.iter_mut().enumerate() {
            match self.core.usable(slot, LaneKind::Output) {
                Some(bridge) => {
                    stage.run(
                        bridge,
                        LaneKind::Output,
                        self.core.frame,
                        &mut [&mut *left, &mut *right],
                        false,
                    );
                }
                None => stage.reset(0),
            }
        }
    }
}
