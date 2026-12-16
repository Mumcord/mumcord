//! Control thread: owns the device streams, switches devices and recovers
//! from hot-plug events without disturbing [`FrameSource`]/[`FrameSink`] users.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rtrb::{Consumer, Producer};

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use super::cpal_backend::CpalBackend;
use super::frames::{CaptureEndpoint, FrameSink, FrameSource, PlaybackEndpoint};
use super::ring::Counters;
use super::{
    BackendKind, DeviceEvent, DeviceInfo, DeviceMigration, DevicePeriods, Direction, IoError,
    IoStats,
};

/// How often the control thread checks for device changes and failed streams.
const POLL_INTERVAL: Duration = Duration::from_secs(2);
/// While on the fallback, a chosen device that is listed but does not open is tried again
/// after this delay, doubling up to `RETRY_MAX`. A device that newly appears is tried at once.
const RETRY_MIN: Duration = POLL_INTERVAL;
const RETRY_MAX: Duration = Duration::from_secs(60);
/// How long a caller waits for the control thread to answer or to stop. The thread can be
/// held up by the sound server, and callers include the UI thread, which must never hang.
const CONTROL_TIMEOUT: Duration = Duration::from_secs(2);

/// Keeps a device stream alive; dropping it stops the stream.
pub(crate) trait StreamGuard {
    /// The device reported a fatal error (e.g. it was unplugged).
    fn failed(&self) -> bool;
}

/// A started device stream and the ring end the rest of the crate uses.
pub(crate) struct Opened<R> {
    pub(crate) guard: Box<dyn StreamGuard>,
    pub(crate) ring: R,
    pub(crate) rate: u32,
    pub(crate) device: DeviceInfo,
}

/// A device backend. `id: None` opens the OS default device. `low_latency` asks for the
/// smallest safe device buffer; a backend that cannot honour it opens with its default.
pub(crate) trait Backend {
    fn devices(&self, direction: Direction) -> Result<Vec<DeviceInfo>, IoError>;
    /// Whether the device list can change at runtime and should be polled.
    fn polls_devices(&self) -> bool;
    /// Maps a saved id from an older device list onto this one (issue #183).
    fn migrate(&self, _direction: Direction, _saved: &str) -> Result<DeviceMigration, IoError> {
        Ok(DeviceMigration::Keep)
    }
    fn open_input(
        &self,
        id: Option<&str>,
        counters: &Arc<Counters>,
        low_latency: bool,
    ) -> Result<Opened<Consumer<f32>>, IoError>;
    fn open_output(
        &self,
        id: Option<&str>,
        counters: &Arc<Counters>,
        low_latency: bool,
    ) -> Result<Opened<Producer<f32>>, IoError>;
}

enum Command {
    SetDevice(Direction, Option<String>),
    SetLowLatency(bool),
    Devices(Direction, Sender<Result<Vec<DeviceInfo>, IoError>>),
    Shutdown,
}

/// Everything [`AudioIo::start`] hands out.
pub struct AudioHandles {
    pub io: AudioIo,
    /// Captured frames, for the processing chain.
    pub source: FrameSource,
    /// Playback frames, for the mixer.
    pub sink: FrameSink,
    /// Device notifications, for UI and diagnostics.
    pub events: Receiver<DeviceEvent>,
}

/// Controls audio devices. Dropping it stops all streams.
pub struct AudioIo {
    commands: Sender<Command>,
    counters: Arc<Counters>,
    thread: Option<JoinHandle<()>>,
}

impl AudioIo {
    /// Starts audio I/O on the backend chosen by
    /// [`BackendKind::from_env`]. `None` device ids mean the OS default.
    /// Succeeds even if no device can be opened yet (a
    /// [`DeviceEvent::Unavailable`] is sent and opening is retried).
    pub fn start(input: Option<String>, output: Option<String>) -> Result<AudioHandles, IoError> {
        Self::start_with(BackendKind::from_env()?, input, output)
    }

    /// Lists devices on the backend chosen by [`BackendKind::from_env`] without opening any
    /// stream, for callers that need the list while audio I/O is not running.
    pub fn list_devices(direction: Direction) -> Result<Vec<DeviceInfo>, IoError> {
        Self::list_devices_with(BackendKind::from_env()?, direction)
    }

    /// Maps a saved device id onto the device list of the backend chosen by
    /// [`BackendKind::from_env`], for settings stored by an older version (issue #183).
    pub fn migrate_device(direction: Direction, saved: &str) -> Result<DeviceMigration, IoError> {
        // Only ids from cpal's ALSA host can be outdated; the others need no sound server query.
        if !saved.starts_with("alsa:") {
            return Ok(DeviceMigration::Keep);
        }
        make_backend(BackendKind::from_env()?).migrate(direction, saved)
    }

    pub fn list_devices_with(
        kind: BackendKind,
        direction: Direction,
    ) -> Result<Vec<DeviceInfo>, IoError> {
        make_backend(kind).devices(direction)
    }

    pub fn start_with(
        kind: BackendKind,
        input: Option<String>,
        output: Option<String>,
    ) -> Result<AudioHandles, IoError> {
        Self::start_backend(move || make_backend(kind), input, output)
    }

    fn start_backend(
        make: impl FnOnce() -> Box<dyn Backend> + Send + 'static,
        input: Option<String>,
        output: Option<String>,
    ) -> Result<AudioHandles, IoError> {
        let (commands, command_rx) = mpsc::channel();
        let (events_tx, events) = mpsc::channel();
        let (capture_tx, capture_rx) = mpsc::channel();
        let (playback_tx, playback_rx) = mpsc::channel();
        let counters = Arc::new(Counters::default());
        let thread_counters = counters.clone();
        let thread = std::thread::Builder::new()
            .name("audio-ctl".to_owned())
            .spawn(move || {
                // Created on this thread: cpal hosts need not be `Send`.
                let backend = make();
                let mut control = Control {
                    backend: backend.as_ref(),
                    counters: thread_counters,
                    events: events_tx,
                    capture: capture_tx,
                    playback: playback_tx,
                    input: Slot::new(input),
                    output: Slot::new(output),
                    known_devices: None,
                    listing_failed: false,
                    last_periods: DevicePeriods::default(),
                    low_latency: false,
                };
                control.run(command_rx);
            })
            .map_err(|e| IoError::Backend(e.to_string()))?;
        Ok(AudioHandles {
            io: AudioIo {
                commands,
                counters: counters.clone(),
                thread: Some(thread),
            },
            source: FrameSource::new(capture_rx, counters.clone()),
            sink: FrameSink::new(playback_rx, counters),
            events,
        })
    }

    /// Lists devices for `direction`.
    pub fn devices(&self, direction: Direction) -> Result<Vec<DeviceInfo>, IoError> {
        let (reply, response) = mpsc::channel();
        self.send(Command::Devices(direction, reply))?;
        match response.recv_timeout(CONTROL_TIMEOUT) {
            Ok(devices) => devices,
            Err(RecvTimeoutError::Timeout) => {
                tracing::warn!("audio control thread did not answer the device list request");
                Err(IoError::ControlThreadStalled)
            }
            Err(RecvTimeoutError::Disconnected) => Err(IoError::ControlThreadGone),
        }
    }

    /// Switches the input device (`None` = OS default) while streams keep running.
    pub fn set_input_device(&self, id: Option<String>) -> Result<(), IoError> {
        self.send(Command::SetDevice(Direction::Input, id))
    }

    /// Switches the output device (`None` = OS default) while streams keep running.
    pub fn set_output_device(&self, id: Option<String>) -> Result<(), IoError> {
        self.send(Command::SetDevice(Direction::Output, id))
    }

    /// Low-latency mode (issue #156): reopens both streams with the smallest safe device buffer
    /// ([`LOW_LATENCY_BUFFER_FRAMES`](super::LOW_LATENCY_BUFFER_FRAMES)), or with the host
    /// default again. Frame handles keep working across the reopen.
    pub fn set_low_latency(&self, on: bool) -> Result<(), IoError> {
        self.send(Command::SetLowLatency(on))
    }

    pub fn stats(&self) -> IoStats {
        self.counters.snapshot()
    }

    /// The buffer periods the open device streams actually run with.
    pub fn device_periods(&self) -> DevicePeriods {
        self.counters.periods()
    }

    fn send(&self, command: Command) -> Result<(), IoError> {
        self.commands
            .send(command)
            .map_err(|_| IoError::ControlThreadGone)
    }
}

impl Drop for AudioIo {
    fn drop(&mut self) {
        // The thread may already be gone; joining below still cleans up.
        let _ = self.commands.send(Command::Shutdown);
        let Some(thread) = self.thread.take() else {
            return;
        };
        // The thread only sees the shutdown between two steps, and a step can hang in the
        // sound server (a device query, or closing a stream). Hanging up runs on the UI
        // thread, so a stuck control thread is left behind to finish on its own.
        let deadline = Instant::now() + CONTROL_TIMEOUT;
        while !thread.is_finished() {
            if Instant::now() >= deadline {
                tracing::warn!("audio control thread did not stop in time; leaving it behind");
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        if thread.join().is_err() {
            tracing::error!("audio control thread panicked");
        }
    }
}

fn make_backend(kind: BackendKind) -> Box<dyn Backend> {
    match kind {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        BackendKind::Cpal => Box::new(CpalBackend::new()),
        BackendKind::External(audio) => Box::new(audio),
        #[cfg(any(test, feature = "test-backend"))]
        BackendKind::Null { period_frames } => {
            Box::new(super::test_backend::TestBackend::Null { period_frames })
        }
        #[cfg(any(test, feature = "test-backend"))]
        BackendKind::File { input, output } => Box::new(super::test_backend::TestBackend::File {
            input,
            output,
            stereo: false,
        }),
        #[cfg(any(test, feature = "test-backend"))]
        BackendKind::StereoFile { input, output } => {
            Box::new(super::test_backend::TestBackend::File {
                input,
                output,
                stereo: true,
            })
        }
    }
}

/// State for one direction.
struct Slot {
    /// The user's choice; `None` follows the OS default.
    preferred: Option<String>,
    active: Option<Active>,
    /// Whether the last open attempt failed (to report it only once).
    unavailable: bool,
    /// Whether "chosen device unavailable" was already logged for the current choice.
    chosen_reported: bool,
    /// Whether the chosen device was in the last device list (to notice it reappearing).
    chosen_listed: bool,
    /// While on the fallback: the current retry delay and when to try the chosen device again.
    retry_delay: Duration,
    retry_at: Option<Instant>,
}

/// What a poll decided for one direction.
#[derive(Debug, PartialEq, Eq)]
enum Action {
    Keep,
    /// Stop the stream and open the chosen device, else the default.
    Reopen,
    /// Try the chosen device while the fallback keeps running; switch only if it opens.
    TryChosen,
}

struct Active {
    guard: Box<dyn StreamGuard>,
    device: DeviceInfo,
    fallback: bool,
}

impl Slot {
    fn new(preferred: Option<String>) -> Self {
        Self {
            preferred,
            active: None,
            unavailable: false,
            chosen_reported: false,
            chosen_listed: false,
            retry_delay: RETRY_MIN,
            retry_at: None,
        }
    }

    /// A new choice: report and retry it afresh.
    fn choose(&mut self, preferred: Option<String>) {
        self.preferred = preferred;
        self.chosen_reported = false;
        self.chosen_listed = false;
        self.retry_delay = RETRY_MIN;
        self.retry_at = None;
    }
}

struct Control<'a> {
    backend: &'a dyn Backend,
    counters: Arc<Counters>,
    events: Sender<DeviceEvent>,
    capture: Sender<CaptureEndpoint>,
    playback: Sender<PlaybackEndpoint>,
    input: Slot,
    output: Slot,
    /// Last seen device list (ids and default flags), to detect hot-plug.
    known_devices: Option<Vec<(String, bool)>>,
    /// Whether the last device listing failed, so a lasting failure is logged once.
    listing_failed: bool,
    /// Last device period per direction, to notice the delivered buffer changing (see
    /// [`Control::notice_period`]).
    last_periods: DevicePeriods,
    low_latency: bool,
}

impl Control<'_> {
    fn run(&mut self, commands: Receiver<Command>) {
        self.reopen(Direction::Input, Instant::now());
        self.reopen(Direction::Output, Instant::now());
        let mut next_poll = Instant::now() + POLL_INTERVAL;
        loop {
            let wait = next_poll.saturating_duration_since(Instant::now());
            match commands.recv_timeout(wait) {
                Ok(Command::SetDevice(direction, id)) => {
                    self.slot(direction).choose(id);
                    self.reopen(direction, Instant::now());
                }
                Ok(Command::SetLowLatency(on)) => {
                    if on != self.low_latency {
                        self.low_latency = on;
                        self.reopen(Direction::Input, Instant::now());
                        self.reopen(Direction::Output, Instant::now());
                    }
                }
                Ok(Command::Devices(direction, reply)) => {
                    // The caller may have given up waiting; nothing to do then.
                    let _ = reply.send(self.backend.devices(direction));
                }
                Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if Instant::now() >= next_poll {
                self.poll(Instant::now());
                next_poll = Instant::now() + POLL_INTERVAL;
            }
        }
    }

    fn slot(&mut self, direction: Direction) -> &mut Slot {
        match direction {
            Direction::Input => &mut self.input,
            Direction::Output => &mut self.output,
        }
    }

    /// Detects device list changes and reopens streams that failed, lost
    /// their device, run on a fallback whose preferred device came back, or
    /// follow an OS default that moved.
    fn poll(&mut self, now: Instant) {
        let lists = if self.backend.polls_devices() {
            match (
                self.backend.devices(Direction::Input),
                self.backend.devices(Direction::Output),
            ) {
                (Ok(inputs), Ok(outputs)) => Some((inputs, outputs)),
                (Err(e), _) | (_, Err(e)) => {
                    if !self.listing_failed {
                        tracing::warn!("listing audio devices failed: {e}");
                    }
                    None
                }
            }
        } else {
            None
        };
        self.listing_failed = self.backend.polls_devices() && lists.is_none();
        if let Some((inputs, outputs)) = &lists {
            let seen: Vec<(String, bool)> = inputs
                .iter()
                .chain(outputs)
                .map(|d| (d.id.clone(), d.is_default))
                .collect();
            if self
                .known_devices
                .as_ref()
                .is_some_and(|known| *known != seen)
            {
                self.emit(DeviceEvent::DevicesChanged);
            }
            self.known_devices = Some(seen);
        }
        for direction in [Direction::Input, Direction::Output] {
            let list = lists.as_ref().map(|(inputs, outputs)| match direction {
                Direction::Input => inputs.as_slice(),
                Direction::Output => outputs.as_slice(),
            });
            match self.check(direction, list, now) {
                Action::Keep => {}
                Action::Reopen => self.reopen(direction, now),
                Action::TryChosen => self.try_chosen(direction, now),
            }
            self.notice_period(direction);
        }
    }

    /// Logs a device period that changed. On a sound server the period is the quantum of the
    /// whole graph, which another application playing sound can grow past the small buffer we
    /// requested; the playback queue has to cover a full one of these, so a growth explains
    /// dropouts that would otherwise look like a failing device.
    fn notice_period(&mut self, direction: Direction) {
        let periods = self.counters.periods();
        let (now, last) = match direction {
            Direction::Input => (periods.input, self.last_periods.input),
            Direction::Output => (periods.output, self.last_periods.output),
        };
        if now == last {
            return;
        }
        self.last_periods = periods;
        if let (Some(now), Some(last)) = (now, last) {
            tracing::info!(
                ?direction,
                from_ms = last.as_secs_f32() * 1000.0,
                to_ms = now.as_secs_f32() * 1000.0,
                "device period changed",
            );
        }
    }

    fn check(&mut self, direction: Direction, list: Option<&[DeviceInfo]>, now: Instant) -> Action {
        let counters = self.counters.clone();
        let slot = self.slot(direction);
        // Whether the chosen device just appeared in the list (it was missing before).
        let mut reappeared = false;
        if let (Some(list), Some(chosen)) = (list, slot.preferred.as_deref()) {
            let listed = list.iter().any(|d| d.id == chosen);
            reappeared = listed && !slot.chosen_listed;
            slot.chosen_listed = listed;
        }
        let Some(active) = &slot.active else {
            return Action::Reopen;
        };
        if active.guard.failed() {
            tracing::warn!("{direction:?} audio stream failed; reopening");
            counters.stream_restart();
            return Action::Reopen;
        }
        let Some(list) = list else {
            return Action::Keep;
        };
        let follows_default = active.fallback || slot.preferred.is_none();
        let default_moved = list
            .iter()
            .any(|d| d.is_default && d.id != active.device.id);
        if !list.iter().any(|d| d.id == active.device.id) || (follows_default && default_moved) {
            return Action::Reopen;
        }
        // Listed is not the same as usable: a listed device that fails to open must not tear
        // down the running fallback every poll, so it is retried with a growing delay.
        let retry_due = slot.retry_at.is_none_or(|at| now >= at);
        if active.fallback && slot.chosen_listed && (reappeared || retry_due) {
            if reappeared {
                slot.retry_delay = RETRY_MIN;
            }
            return Action::TryChosen;
        }
        Action::Keep
    }

    /// While on the fallback: opens the chosen device and switches to it only if that works,
    /// so the fallback stream keeps running when the chosen device is still unusable.
    fn try_chosen(&mut self, direction: Direction, now: Instant) {
        let Some(chosen) = self.slot(direction).preferred.clone() else {
            return;
        };
        match self.open(direction, Some(&chosen)) {
            Ok((guard, device)) => {
                tracing::info!("chosen {direction:?} device is back; switched to it");
                self.started(direction, guard, device, false);
            }
            Err(e) => {
                tracing::debug!("chosen {direction:?} device still unavailable ({e})");
                self.schedule_retry(direction, now);
            }
        }
    }

    fn schedule_retry(&mut self, direction: Direction, now: Instant) {
        let slot = self.slot(direction);
        slot.retry_at = Some(now + slot.retry_delay);
        slot.retry_delay = (slot.retry_delay * 2).min(RETRY_MAX);
    }

    /// (Re)opens the stream for `direction`: the preferred device, else the
    /// OS default. Hands the new ring to the frame handle and reports it.
    fn reopen(&mut self, direction: Direction, now: Instant) {
        // Stop the old stream first; some devices allow only one stream.
        self.slot(direction).active = None;
        let preferred = self.slot(direction).preferred.clone();
        let result = match preferred.as_deref() {
            Some(id) => self
                .open(direction, Some(id))
                .map(|a| (a, false))
                .or_else(|e| {
                    let slot = self.slot(direction);
                    if !slot.chosen_reported {
                        slot.chosen_reported = true;
                        tracing::warn!(
                            "chosen {direction:?} device unavailable ({e}); using the default"
                        );
                    }
                    self.schedule_retry(direction, now);
                    self.open(direction, None).map(|a| (a, true))
                }),
            None => self.open(direction, None).map(|a| (a, false)),
        };
        match result {
            Ok(((guard, device), fallback)) => self.started(direction, guard, device, fallback),
            Err(e) => {
                let slot = self.slot(direction);
                if !slot.unavailable {
                    slot.unavailable = true;
                    tracing::warn!("no {direction:?} audio device available: {e}");
                    self.emit(DeviceEvent::Unavailable {
                        direction,
                        reason: e.to_string(),
                    });
                }
            }
        }
    }

    /// Records a newly started stream (replacing and stopping the old one) and reports it.
    fn started(
        &mut self,
        direction: Direction,
        guard: Box<dyn StreamGuard>,
        device: DeviceInfo,
        fallback: bool,
    ) {
        tracing::info!("{direction:?} audio stream started (fallback: {fallback})");
        let slot = self.slot(direction);
        slot.unavailable = false;
        if !fallback {
            slot.chosen_reported = false;
            slot.retry_delay = RETRY_MIN;
            slot.retry_at = None;
        }
        slot.active = Some(Active {
            guard,
            device: device.clone(),
            fallback,
        });
        self.emit(DeviceEvent::Active {
            direction,
            device,
            fallback,
        });
    }

    fn open(
        &self,
        direction: Direction,
        id: Option<&str>,
    ) -> Result<(Box<dyn StreamGuard>, DeviceInfo), IoError> {
        // A send fails only if the frame handle was dropped; the stream then
        // simply has no reader, which is harmless.
        match direction {
            Direction::Input => {
                let opened = self
                    .backend
                    .open_input(id, &self.counters, self.low_latency)?;
                self.counters.stream_opened(direction, opened.rate);
                let _ = self
                    .capture
                    .send(CaptureEndpoint::new(opened.ring, opened.rate)?);
                Ok((opened.guard, opened.device))
            }
            Direction::Output => {
                let opened = self
                    .backend
                    .open_output(id, &self.counters, self.low_latency)?;
                self.counters.stream_opened(direction, opened.rate);
                let _ = self
                    .playback
                    .send(PlaybackEndpoint::new(opened.ring, opened.rate)?);
                Ok((opened.guard, opened.device))
            }
        }
    }

    fn emit(&self, event: DeviceEvent) {
        // Nobody listening for events is fine.
        let _ = self.events.send(event);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Instant;

    use super::*;
    use crate::{FRAME_SAMPLES, Frame, SAMPLE_RATE};

    fn write_sine(path: &Path, rate: u32, channels: u16, seconds: f32) {
        let spec = hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).expect("create wav");
        for i in 0..(rate as f32 * seconds) as usize {
            let s = 0.5 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / rate as f32).sin();
            for _ in 0..channels {
                writer.write_sample((s * 32767.0) as i16).expect("write");
            }
        }
        writer.finalize().expect("finalize");
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    /// Plays `<in.wav>` through capture → frames → playback and checks the
    /// recorded `<out.wav>` carries the same tone at the same level.
    fn loopback(rate: u32, channels: u16) {
        let dir = std::env::temp_dir().join(format!("mumcord-audio-{}-{rate}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let (input, output) = (dir.join("in.wav"), dir.join("out.wav"));
        write_sine(&input, rate, channels, 0.6);

        let kind = BackendKind::File {
            input: input.clone(),
            output: output.clone(),
        };
        let AudioHandles {
            io,
            mut source,
            mut sink,
            events,
        } = AudioIo::start_with(kind, None, None).expect("start");
        // Both streams are opened on the controller thread; the sink only
        // accepts frames once the output is up, which on a loaded machine
        // can be well after the first captured frame.
        let mut active = 0;
        while active < 2 {
            match events
                .recv_timeout(Duration::from_secs(10))
                .expect("stream events")
            {
                DeviceEvent::Active { .. } => active += 1,
                other => panic!("unexpected event {other:?}"),
            }
        }
        let mut frame: Frame = [0.0; FRAME_SAMPLES];
        // Capture ran while the output opened, so some frames are already queued and read at
        // once (on Windows the output opens slowly enough to queue more than 100 ms). Only the
        // frames still to come arrive in real time.
        let backlog = (source.queued_samples() / FRAME_SAMPLES).min(50);
        let started = Instant::now();
        let mut frames = 0;
        while frames < 50 {
            assert!(
                source.wait_frame(&mut frame, Duration::from_secs(2)),
                "capture stalled"
            );
            // Paced like a real mixer: the capture and playback threads run
            // on independent clocks, and the capture backlog built up while
            // the output opened keeps the playback queue near full, so wait
            // for room instead of dropping the frame. A loaded runner can
            // deschedule the whole process for seconds and wake this thread
            // before the playback thread catches up, so only fail when the
            // queue stops draining for a long time, not on wall-clock alone.
            let mut queued = sink.queued_samples();
            let mut last_drain = Instant::now();
            while !sink.write_frame(&frame) {
                let now_queued = sink.queued_samples();
                if now_queued < queued {
                    last_drain = Instant::now();
                }
                queued = now_queued;
                assert!(
                    last_drain.elapsed() < Duration::from_secs(10),
                    "playback queue stuck full"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            frames += 1;
        }
        // The frames after the backlog arrive in real time, 10 ms each (80 % as a margin).
        let paced = u64::try_from(50 - backlog).expect("frame count");
        assert!(
            started.elapsed() >= Duration::from_millis(paced * 8),
            "{} ms for {paced} paced frames",
            started.elapsed().as_millis()
        );
        // Let the queued tail play out before the backend is closed.
        let deadline = Instant::now() + Duration::from_secs(5);
        while sink.queued_samples() > 0 {
            assert!(Instant::now() < deadline, "playback queue never drained");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(io.devices(Direction::Input).expect("devices").len(), 1);
        drop(io);

        let extra_active = events
            .try_iter()
            .filter(|e| matches!(e, DeviceEvent::Active { .. }))
            .count();
        assert_eq!(extra_active, 0, "streams reopened unexpectedly");

        let mut reader = hound::WavReader::open(&output).expect("open out.wav");
        assert_eq!(reader.spec().sample_rate, SAMPLE_RATE);
        let recorded: Vec<f32> = reader
            .samples::<i16>()
            .map(|s| f32::from(s.expect("sample")) / 32768.0)
            .collect();
        assert!(
            recorded.len() >= 50 * FRAME_SAMPLES,
            "only {} samples",
            recorded.len()
        );
        let voiced: Vec<f32> = recorded
            .iter()
            .copied()
            .filter(|s| s.abs() > 0.01)
            .collect();
        assert!(voiced.len() >= 40 * FRAME_SAMPLES);
        let level = rms(&voiced);
        assert!((level - 0.5 / 2f32.sqrt()).abs() < 0.05, "level {level}");
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn file_backend_loops_wav_through_frames() {
        loopback(SAMPLE_RATE, 1);
    }

    #[test]
    fn file_backend_resamples_and_downmixes_44_1_khz_stereo() {
        loopback(44_100, 2);
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("mumcord-audio-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    /// 48 kHz mono 16-bit silence, written directly (hound is slow for minutes of audio).
    fn write_silence(path: &Path, seconds: u32) {
        let bytes = 48_000 * 2 * seconds;
        let mut header = Vec::with_capacity(44);
        header.extend_from_slice(b"RIFF");
        header.extend_from_slice(&(36 + bytes).to_le_bytes());
        header.extend_from_slice(b"WAVEfmt ");
        header.extend_from_slice(&16u32.to_le_bytes());
        header.extend_from_slice(&1u16.to_le_bytes());
        header.extend_from_slice(&1u16.to_le_bytes());
        header.extend_from_slice(&48_000u32.to_le_bytes());
        header.extend_from_slice(&96_000u32.to_le_bytes());
        header.extend_from_slice(&2u16.to_le_bytes());
        header.extend_from_slice(&16u16.to_le_bytes());
        header.extend_from_slice(b"data");
        header.extend_from_slice(&bytes.to_le_bytes());
        header.resize(44 + bytes as usize, 0);
        std::fs::write(path, header).expect("write silence");
    }

    fn wait_active(events: &Receiver<DeviceEvent>, count: usize, within: Duration) {
        let deadline = Instant::now() + within;
        let mut active = 0;
        while active < count {
            let left = deadline.saturating_duration_since(Instant::now());
            match events.recv_timeout(left) {
                Ok(DeviceEvent::Active { .. }) => active += 1,
                Ok(other) => panic!("unexpected event {other:?}"),
                Err(_) => panic!("only {active} of {count} streams active after {within:?}"),
            }
        }
    }

    /// Plays `frames` frames of `level` and waits until they reached the output file.
    fn play(sink: &mut FrameSink, level: f32, frames: usize) {
        let frame: Frame = [level; FRAME_SAMPLES];
        let deadline = Instant::now() + Duration::from_secs(10);
        for _ in 0..frames {
            while !sink.write_frame(&frame) {
                assert!(Instant::now() < deadline, "playback stuck");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        while sink.queued_samples() > 0 {
            assert!(Instant::now() < deadline, "playback never drained");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn recorded(path: &Path) -> Vec<f32> {
        hound::WavReader::open(path)
            .expect("open out.wav")
            .samples::<i16>()
            .map(|s| f32::from(s.expect("sample")) / 32768.0)
            .collect()
    }

    /// F23: a long input file (E2E runs use ten minutes of silence) used to be decoded on the
    /// control thread before the output opened, so speakers started seconds late.
    #[test]
    fn file_backend_opens_output_promptly_with_a_long_input() {
        let dir = temp_dir("long-input");
        let (input, output) = (dir.join("in.wav"), dir.join("out.wav"));
        write_silence(&input, 600);
        let kind = BackendKind::File {
            input,
            output: output.clone(),
        };
        let handles = AudioIo::start_with(kind, None, None).expect("start");
        wait_active(&handles.events, 2, Duration::from_secs(2));
        drop(handles);
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    /// F23: reopening the output (device switch, or the engine closing and reopening the
    /// devices between connections) continues the recording instead of starting it anew.
    #[test]
    fn file_backend_output_continues_across_reopens() {
        let dir = temp_dir("reopen");
        let (input, output) = (dir.join("in.wav"), dir.join("out.wav"));
        write_silence(&input, 1);
        let kind = BackendKind::File {
            input,
            output: output.clone(),
        };

        let mut handles = AudioIo::start_with(kind.clone(), None, None).expect("start");
        wait_active(&handles.events, 2, Duration::from_secs(10));
        play(&mut handles.sink, 0.5, 20);
        handles
            .io
            .set_output_device(Some(format!("file:{}", output.display())))
            .expect("switch");
        wait_active(&handles.events, 1, Duration::from_secs(10));
        play(&mut handles.sink, 0.25, 20);
        drop(handles);

        let mut handles = AudioIo::start_with(kind, None, None).expect("restart");
        wait_active(&handles.events, 2, Duration::from_secs(10));
        play(&mut handles.sink, 0.125, 20);
        drop(handles);

        let samples = recorded(&output);
        for level in [0.5f32, 0.25, 0.125] {
            let count = samples
                .iter()
                .filter(|s| (**s - level).abs() < 0.01)
                .count();
            assert!(
                count >= 20 * FRAME_SAMPLES,
                "only {count} samples at {level} in the recording"
            );
        }
        let first = |level: f32| samples.iter().position(|s| (*s - level).abs() < 0.01);
        assert!(first(0.5) < first(0.25) && first(0.25) < first(0.125));
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    /// AC-1.31 E2E: the stereo file backend keeps left and right apart.
    #[test]
    fn stereo_file_backend_records_both_channels() {
        let dir = temp_dir("stereo");
        let (input, output) = (dir.join("in.wav"), dir.join("out.wav"));
        write_silence(&input, 1);
        let kind = BackendKind::StereoFile {
            input,
            output: output.clone(),
        };
        let mut handles = AudioIo::start_with(kind, None, None).expect("start");
        wait_active(&handles.events, 2, Duration::from_secs(10));
        let (left, right): (Frame, Frame) = ([0.5; FRAME_SAMPLES], [0.25; FRAME_SAMPLES]);
        let deadline = Instant::now() + Duration::from_secs(10);
        for _ in 0..20 {
            while !handles.sink.write_stereo(&left, &right) {
                assert!(Instant::now() < deadline, "playback stuck");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        while handles.sink.queued_samples() > 0 {
            assert!(Instant::now() < deadline, "playback never drained");
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(handles);

        assert_eq!(
            hound::WavReader::open(&output)
                .expect("open")
                .spec()
                .channels,
            2
        );
        let samples = recorded(&output);
        let pairs = samples
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|[l, r]| (l - 0.5).abs() < 0.01 && (r - 0.25).abs() < 0.01)
            .count();
        assert!(
            pairs >= 20 * FRAME_SAMPLES,
            "only {pairs} left/right pairs in the recording"
        );
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn null_backend_paces_silence_and_survives_device_switch() {
        let handles = AudioIo::start_with(
            BackendKind::Null {
                period_frames: crate::io::test_backend::DEFAULT_PERIOD_FRAMES,
            },
            None,
            None,
        )
        .expect("start");
        let mut source = handles.source;
        let mut frame: Frame = [1.0; FRAME_SAMPLES];
        assert!(source.wait_frame(&mut frame, Duration::from_millis(500)));
        assert!(frame.iter().all(|&s| s == 0.0));
        handles
            .io
            .set_input_device(Some("null".to_owned()))
            .expect("switch");
        // Count to a fixed number of frames under a generous deadline instead of counting
        // frames in a fixed window: a loaded CI runner may deliver them late, never early.
        const WANTED: u32 = 50;
        let started = Instant::now();
        let deadline = started + Duration::from_secs(10);
        let mut count = 0;
        while count < WANTED && Instant::now() < deadline {
            if source.wait_frame(&mut frame, Duration::from_millis(100)) {
                count += 1;
            }
        }
        assert_eq!(count, WANTED, "only {count} frames after switch");
        // Nominal 500 ms at 10 ms per frame; the margin allows for catch-up after a stall
        // while still failing if silence is delivered unpaced.
        assert!(
            started.elapsed() >= Duration::from_millis(250),
            "{WANTED} frames in {:?}: not paced",
            started.elapsed()
        );
    }

    /// Opens a real device by the id the device list shows (as saved in the settings); a sound
    /// card that PipeWire or PulseAudio holds reports "busy" here, not "not found":
    /// `MUMCORD_TEST_DEVICE=alsa:sysdefault:CARD=X cargo test -p mumcord-audio -- --ignored
    /// --nocapture opens_listed_device_by_id`.
    #[test]
    #[ignore = "needs audio hardware and MUMCORD_TEST_DEVICE"]
    fn opens_listed_device_by_id() {
        let id = std::env::var("MUMCORD_TEST_DEVICE").expect("MUMCORD_TEST_DEVICE");
        let backend = CpalBackend::new();
        let counters = Arc::new(Counters::default());
        if let Err(e) = backend.open_input(Some(&id), &counters, false) {
            panic!("opening the input failed: {e}");
        }
        if let Err(e) = backend.open_output(Some(&id), &counters, false) {
            panic!("opening the output failed: {e}");
        }
    }

    /// Prints the device periods the default devices run with in normal and low-latency mode
    /// (issue #156). Opens the default microphone and plays silence:
    /// `cargo test -p mumcord-audio --release -- --ignored --nocapture low_latency_periods`.
    #[test]
    #[ignore = "needs audio hardware"]
    fn low_latency_periods_on_the_default_devices() {
        let handles = AudioIo::start_with(BackendKind::Cpal, None, None).expect("start");
        let mut source = handles.source;
        let mut frame: Frame = [0.0; FRAME_SAMPLES];
        let mut measure = |label: &str| {
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(1) {
                source.wait_frame(&mut frame, Duration::from_millis(50));
            }
            let periods = handles.io.device_periods();
            eprintln!("{label}: {periods:?}");
            periods
        };
        let normal = measure("normal");
        let sink = Arc::new(std::sync::Mutex::new(handles.sink));
        let normal_glitches = play_quietly(&sink, &handles.io, 25);
        handles.io.set_low_latency(true).expect("low latency");
        let low = measure("low latency");
        assert!(low.input.is_some() && normal.input.is_some());
        assert!(low.input <= normal.input);
        // The engine's low-latency output queue: one period plus headroom, at least 5 ms.
        let period_ms = low.output.expect("output period").as_secs_f32() * 1000.0;
        let queue_ms = ((period_ms + crate::mixer::PERIOD_HEADROOM_MS as f32).ceil() as u32)
            .max(crate::mixer::LOW_LATENCY_QUEUE_MS);
        let low_glitches = play_quietly(&sink, &handles.io, queue_ms);
        eprintln!(
            "underruns, late wake-ups: normal {normal_glitches:?}, low latency ({queue_ms} ms queue) {low_glitches:?}"
        );
    }

    /// Plays 5 s of an inaudible signal (-120 dBFS) through the mixer thread with an output
    /// queue of `queue_ms`; returns the device underruns and late wake-ups it caused.
    fn play_quietly(
        sink: &Arc<std::sync::Mutex<FrameSink>>,
        io: &AudioIo,
        queue_ms: u32,
    ) -> (u64, u64) {
        use crate::mixer::{Playback, PlaybackConfig, PlaybackSink};
        struct Sink(Arc<std::sync::Mutex<FrameSink>>);
        impl PlaybackSink for Sink {
            fn write_frame(&mut self, frame: &Frame) -> bool {
                self.0.lock().expect("sink").write_frame(frame)
            }
            fn queued_samples(&mut self) -> usize {
                self.0.lock().expect("sink").queued_samples()
            }
        }
        let before = io.stats().playback_underruns;
        let config = PlaybackConfig {
            target_queue_ms: queue_ms,
            ..PlaybackConfig::default()
        };
        let (playback, mut ports) =
            Playback::start(Sink(Arc::clone(sink)), config).expect("playback");
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            while ports.mix_in.push(1e-6).is_ok() {}
            std::thread::sleep(Duration::from_millis(20));
        }
        let late = playback.stats().late_wakeups;
        drop(playback);
        (io.stats().playback_underruns - before, late)
    }

    #[test]
    fn saved_ids_of_other_hosts_are_kept_without_asking_the_sound_server() {
        let migrated = AudioIo::migrate_device(Direction::Input, "wasapi:{0.0.1}.abc");
        assert_eq!(migrated.expect("migrate"), DeviceMigration::Keep);
    }

    #[test]
    fn lists_devices_without_starting() {
        let devices = AudioIo::list_devices_with(
            BackendKind::Null {
                period_frames: crate::io::test_backend::DEFAULT_PERIOD_FRAMES,
            },
            Direction::Input,
        )
        .expect("devices");
        assert_eq!(devices.len(), 1);
    }

    /// Lists this machine's real devices: `cargo test -p mumcord-audio -- --ignored --nocapture list_devices`.
    #[test]
    #[ignore = "needs audio hardware"]
    fn list_devices() {
        let handles = AudioIo::start_with(BackendKind::Cpal, None, None).expect("start");
        for direction in [Direction::Input, Direction::Output] {
            let started = Instant::now();
            let devices = handles.io.devices(direction).expect("devices");
            println!(
                "{direction:?} ({} devices, listed in {:?}):",
                devices.len(),
                started.elapsed()
            );
            for d in devices {
                println!(
                    "  {} {} [{}]",
                    if d.is_default { "*" } else { " " },
                    d.name,
                    d.id
                );
            }
        }
        let mut source = handles.source;
        let mut frame: Frame = [0.0; FRAME_SAMPLES];
        assert!(
            source.wait_frame(&mut frame, Duration::from_secs(2)),
            "no capture frames"
        );
        for event in handles.events.try_iter() {
            println!("event: {event:?}");
        }
        println!("stats: {:?}", handles.io.stats());
    }

    /// A backend whose device list never answers until the test lets go of `release`, like a
    /// sound server that stopped responding.
    struct Stalled {
        release: Receiver<()>,
    }

    impl Backend for Stalled {
        fn devices(&self, _direction: Direction) -> Result<Vec<DeviceInfo>, IoError> {
            // Returns once the test drops its sender.
            let _ = self.release.recv();
            Ok(Vec::new())
        }

        fn polls_devices(&self) -> bool {
            false
        }

        fn open_input(
            &self,
            _id: Option<&str>,
            _counters: &Arc<Counters>,
            _low_latency: bool,
        ) -> Result<Opened<Consumer<f32>>, IoError> {
            Err(IoError::DeviceNotFound)
        }

        fn open_output(
            &self,
            _id: Option<&str>,
            _counters: &Arc<Counters>,
            _low_latency: bool,
        ) -> Result<Opened<Producer<f32>>, IoError> {
            Err(IoError::DeviceNotFound)
        }
    }

    /// Runs `f` on its own thread and fails if it is still running after `bound`, so a hang
    /// fails the test instead of blocking the test run.
    fn within<T: Send + 'static>(bound: Duration, f: impl FnOnce() -> T + Send + 'static) -> T {
        let (done, result) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = done.send(f());
        });
        result
            .recv_timeout(bound)
            .unwrap_or_else(|_| panic!("still blocked after {bound:?}"))
    }

    /// Hanging up used to freeze the window for good: closing audio waited without limit for
    /// a control thread that was stuck in the sound server, and so did asking for devices.
    #[test]
    fn stalled_control_thread_blocks_neither_device_listing_nor_teardown() {
        let (release, stalled) = mpsc::channel();
        let handles = AudioIo::start_backend(
            move || Box::new(Stalled { release: stalled }) as Box<dyn Backend>,
            None,
            None,
        )
        .expect("start");
        let bound = CONTROL_TIMEOUT + Duration::from_secs(5);
        let io = handles.io;
        let (io, listed) = within(bound, move || {
            let listed = io.devices(Direction::Input);
            (io, listed)
        });
        assert!(matches!(listed, Err(IoError::ControlThreadStalled)));
        // The control thread is still stuck in that device query.
        within(bound, move || drop(io));
        drop(release);
    }

    mod fallback {
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        use rtrb::RingBuffer;

        use super::*;

        const CHOSEN: &str = "alsa:sysdefault:CARD=II";
        const DEFAULT: &str = "alsa:default";

        /// A backend whose device list and openable devices the test controls.
        #[derive(Default)]
        struct Fake {
            listed: RefCell<Vec<String>>,
            openable: RefCell<Vec<String>>,
            /// Input open attempts, by device id.
            attempts: RefCell<Vec<String>>,
            /// Streams currently running.
            live: Rc<Cell<usize>>,
            /// The low-latency flag of every open request, both directions.
            low_latency: RefCell<Vec<bool>>,
            /// Whether the device list fails.
            list_fails: Cell<bool>,
            /// Whether the streams report that they failed.
            streams_fail: Rc<Cell<bool>>,
        }

        struct Guard {
            live: Rc<Cell<usize>>,
            failed: Rc<Cell<bool>>,
        }

        impl StreamGuard for Guard {
            fn failed(&self) -> bool {
                self.failed.get()
            }
        }

        impl Drop for Guard {
            fn drop(&mut self) {
                self.live.set(self.live.get() - 1);
            }
        }

        impl Fake {
            fn new(listed: &[&str], openable: &[&str]) -> Self {
                let fake = Self::default();
                fake.set(listed, openable);
                fake
            }

            fn set(&self, listed: &[&str], openable: &[&str]) {
                *self.listed.borrow_mut() = listed.iter().map(|s| (*s).to_owned()).collect();
                *self.openable.borrow_mut() = openable.iter().map(|s| (*s).to_owned()).collect();
            }

            fn attempts(&self, id: &str) -> usize {
                self.attempts.borrow().iter().filter(|a| *a == id).count()
            }

            fn open<R>(
                &self,
                direction: Direction,
                id: Option<&str>,
                ring: R,
            ) -> Result<Opened<R>, IoError> {
                let id = id.unwrap_or(DEFAULT).to_owned();
                if direction == Direction::Input {
                    self.attempts.borrow_mut().push(id.clone());
                }
                if !self.openable.borrow().contains(&id) {
                    return Err(IoError::DeviceNotFound);
                }
                self.live.set(self.live.get() + 1);
                Ok(Opened {
                    guard: Box::new(Guard {
                        live: self.live.clone(),
                        failed: self.streams_fail.clone(),
                    }),
                    ring,
                    rate: SAMPLE_RATE,
                    device: DeviceInfo {
                        is_default: id == DEFAULT,
                        name: id.clone(),
                        id,
                    },
                })
            }
        }

        impl Backend for Fake {
            fn devices(&self, _direction: Direction) -> Result<Vec<DeviceInfo>, IoError> {
                if self.list_fails.get() {
                    return Err(IoError::Backend("listing failed".to_owned()));
                }
                Ok(self
                    .listed
                    .borrow()
                    .iter()
                    .map(|id| DeviceInfo {
                        id: id.clone(),
                        name: id.clone(),
                        is_default: id == DEFAULT,
                    })
                    .collect())
            }

            fn polls_devices(&self) -> bool {
                true
            }

            fn open_input(
                &self,
                id: Option<&str>,
                _counters: &Arc<Counters>,
                low_latency: bool,
            ) -> Result<Opened<Consumer<f32>>, IoError> {
                self.low_latency.borrow_mut().push(low_latency);
                self.open(Direction::Input, id, RingBuffer::new(64).1)
            }

            fn open_output(
                &self,
                id: Option<&str>,
                _counters: &Arc<Counters>,
                low_latency: bool,
            ) -> Result<Opened<Producer<f32>>, IoError> {
                self.low_latency.borrow_mut().push(low_latency);
                self.open(Direction::Output, id, RingBuffer::new(64).0)
            }
        }

        /// A control thread state whose input prefers `CHOSEN` and output follows the default.
        fn control(fake: &Fake) -> (Control<'_>, Receiver<DeviceEvent>) {
            let (events, events_rx) = mpsc::channel();
            let control = Control {
                backend: fake,
                counters: Arc::new(Counters::default()),
                events,
                capture: mpsc::channel().0,
                playback: mpsc::channel().0,
                input: Slot::new(Some(CHOSEN.to_owned())),
                output: Slot::new(None),
                known_devices: None,
                listing_failed: false,
                last_periods: DevicePeriods::default(),
                low_latency: false,
            };
            (control, events_rx)
        }

        fn actives(events: &Receiver<DeviceEvent>) -> Vec<bool> {
            events
                .try_iter()
                .filter_map(|e| match e {
                    DeviceEvent::Active {
                        direction: Direction::Input,
                        fallback,
                        ..
                    } => Some(fallback),
                    _ => None,
                })
                .collect()
        }

        /// Issue #156: switching low-latency mode reopens both streams with the new buffer
        /// request once, and repeating the same mode does nothing.
        #[test]
        fn low_latency_switch_reopens_both_streams() {
            let fake = Fake::new(&[DEFAULT, CHOSEN], &[DEFAULT, CHOSEN]);
            let (mut control, _events) = control(&fake);
            let (commands, rx) = mpsc::channel();
            for command in [
                Command::SetLowLatency(true),
                Command::SetLowLatency(true),
                Command::SetLowLatency(false),
                Command::Shutdown,
            ] {
                commands.send(command).expect("queue");
            }
            control.run(rx);
            assert_eq!(
                *fake.low_latency.borrow(),
                [false, false, true, true, false, false]
            );
            assert_eq!(fake.live.get(), 2, "old streams were stopped");
        }

        #[test]
        fn period_is_learned_from_the_callbacks() {
            let counters = Counters::default();
            assert_eq!(counters.periods(), DevicePeriods::default());
            counters.stream_opened(Direction::Input, SAMPLE_RATE);
            let (mut producer, _consumer) = RingBuffer::new(4096);
            crate::io::ring::capture(&[0.0f32; 256], 2, &mut producer, &counters);
            let periods = counters.periods();
            assert_eq!(
                periods.input,
                Some(Duration::from_secs_f64(128.0 / 48_000.0))
            );
            assert_eq!(periods.output, None);
            counters.stream_opened(Direction::Input, SAMPLE_RATE);
            assert_eq!(
                counters.periods().input,
                None,
                "a new stream starts unknown"
            );
        }

        #[test]
        fn listed_but_unusable_choice_keeps_the_fallback_running() {
            let fake = Fake::new(&[DEFAULT, CHOSEN], &[DEFAULT]);
            let (mut control, events) = control(&fake);
            let t0 = Instant::now();
            control.reopen(Direction::Input, t0);
            assert_eq!(actives(&events), [true]);
            // Two minutes of polls: the fallback is never restarted and the chosen device is
            // retried with a growing delay instead of on every poll.
            for step in 1..=60 {
                control.poll(t0 + POLL_INTERVAL * step);
            }
            assert_eq!(fake.attempts(DEFAULT), 1, "fallback opened once");
            assert!(actives(&events).is_empty(), "no stream restarts");
            let retries = fake.attempts(CHOSEN);
            assert!(
                (2..=8).contains(&retries),
                "backoff, got {retries} attempts"
            );
            assert_eq!(fake.live.get(), 2, "one input and one output stream run");
        }

        #[test]
        fn switches_back_once_the_choice_reappears_and_opens() {
            let fake = Fake::new(&[DEFAULT], &[DEFAULT]);
            let (mut control, events) = control(&fake);
            let t0 = Instant::now();
            control.reopen(Direction::Input, t0);
            for step in 1..=5 {
                control.poll(t0 + POLL_INTERVAL * step);
            }
            assert_eq!(fake.attempts(CHOSEN), 1, "missing device is not retried");
            assert_eq!(actives(&events), [true]);
            fake.set(&[DEFAULT, CHOSEN], &[DEFAULT, CHOSEN]);
            control.poll(t0 + POLL_INTERVAL * 6);
            assert_eq!(actives(&events), [false], "back on the chosen device");
            assert_eq!(fake.attempts(DEFAULT), 1);
            assert_eq!(fake.live.get(), 2, "the fallback input stream was stopped");
            control.poll(t0 + POLL_INTERVAL * 7);
            assert!(actives(&events).is_empty());
        }

        #[test]
        fn a_failed_stream_is_reopened_and_counted() {
            let fake = Fake::new(&[DEFAULT, CHOSEN], &[DEFAULT, CHOSEN]);
            let (mut control, events) = control(&fake);
            let t0 = Instant::now();
            control.reopen(Direction::Input, t0);
            assert_eq!(actives(&events), [false]);
            let before = control.counters.snapshot().stream_restarts;
            fake.streams_fail.set(true);
            control.poll(t0 + POLL_INTERVAL);
            assert_eq!(actives(&events), [false], "reopened on the chosen device");
            assert!(control.counters.snapshot().stream_restarts > before);
        }

        #[test]
        fn a_failing_device_list_keeps_the_streams_and_is_noted_once() {
            let fake = Fake::new(&[DEFAULT, CHOSEN], &[DEFAULT, CHOSEN]);
            let (mut control, events) = control(&fake);
            let t0 = Instant::now();
            control.reopen(Direction::Input, t0);
            control.reopen(Direction::Output, t0);
            let _ = actives(&events);
            fake.list_fails.set(true);
            control.poll(t0 + POLL_INTERVAL);
            assert!(control.listing_failed);
            control.poll(t0 + POLL_INTERVAL * 2);
            assert!(control.listing_failed);
            assert!(actives(&events).is_empty(), "no reopen without a list");
            assert_eq!(fake.live.get(), 2);
            fake.list_fails.set(false);
            control.poll(t0 + POLL_INTERVAL * 3);
            assert!(!control.listing_failed);
        }

        #[test]
        fn a_device_that_left_the_list_is_replaced() {
            let fake = Fake::new(&[DEFAULT, CHOSEN], &[DEFAULT, CHOSEN]);
            let (mut control, events) = control(&fake);
            let t0 = Instant::now();
            control.reopen(Direction::Input, t0);
            assert_eq!(actives(&events), [false]);
            fake.set(&[DEFAULT], &[DEFAULT]);
            control.poll(t0 + POLL_INTERVAL);
            assert_eq!(actives(&events), [true], "fell back to the default");
        }

        #[test]
        fn a_stream_on_the_default_follows_a_moved_default() {
            let fake = Fake::new(&[DEFAULT], &[DEFAULT]);
            let (mut control, _events) = control(&fake);
            let t0 = Instant::now();
            control.reopen(Direction::Output, t0);
            let list = [
                DeviceInfo {
                    id: DEFAULT.to_owned(),
                    name: DEFAULT.to_owned(),
                    is_default: false,
                },
                DeviceInfo {
                    id: "alsa:other".to_owned(),
                    name: "other".to_owned(),
                    is_default: true,
                },
            ];
            assert_eq!(
                control.check(Direction::Output, Some(&list), t0),
                Action::Reopen
            );
            assert_eq!(control.check(Direction::Output, None, t0), Action::Keep);
        }

        #[test]
        fn a_changed_device_period_is_remembered() {
            let fake = Fake::new(&[DEFAULT], &[DEFAULT]);
            let (mut control, _events) = control(&fake);
            control
                .counters
                .stream_opened(Direction::Input, SAMPLE_RATE);
            let (mut producer, _consumer) = RingBuffer::new(4096);
            crate::io::ring::capture(&[0.0f32; 256], 2, &mut producer, &control.counters);
            control.notice_period(Direction::Input);
            let learned = Some(Duration::from_secs_f64(128.0 / 48_000.0));
            assert_eq!(control.last_periods.input, learned);
            // Unchanged periods leave the memory alone; the other direction is not touched.
            control.notice_period(Direction::Input);
            control.notice_period(Direction::Output);
            assert_eq!(control.last_periods.input, learned);
            assert_eq!(control.last_periods.output, None);
            // A restarted stream forgets its period; there is no pair left to log.
            control
                .counters
                .stream_opened(Direction::Input, SAMPLE_RATE);
            control.notice_period(Direction::Input);
            assert_eq!(control.last_periods.input, None);
        }

        #[test]
        fn a_stream_that_follows_the_default_has_no_chosen_device_to_try() {
            let fake = Fake::new(&[DEFAULT, CHOSEN], &[DEFAULT, CHOSEN]);
            let (mut control, events) = control(&fake);
            control.try_chosen(Direction::Output, Instant::now());
            assert!(events.try_iter().next().is_none());
            assert_eq!(fake.live.get(), 0, "nothing was opened");
        }
    }
}
