//! The system echo reference (specs/20): keeps the capture of the output device's sound running
//! while the voice pipeline runs and the option is wanted, and tells the UI how it is doing.
//!
//! The capture itself lives in `mumcord_audio::io::system_capture`, the rule that picks the
//! canceller's reference per frame in the DSP chain. This module is the control side in
//! between: one thread that opens, reopens and retries the capture and writes the log lines,
//! so neither the capture callback nor the send path ever has to.
//!
//! A capture that is missing or broken changes nothing but the status: the chain goes back to
//! Mumcord's own playback reference by itself. Logs carry reason codes only, never device or
//! application names (FR-20.17).

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mumcord_audio::dsp::{DspControls, EchoRefProducer};
use mumcord_audio::io::system_capture::{self, CaptureError, CaptureUnavailable, SystemCapture};

use crate::session::{EchoCancellationMode, EngineEvent, Events};

/// How often the control thread looks at the capture and the settings. Well below the two
/// seconds a change of the setting may take (FR-20.3).
const POLL: Duration = Duration::from_millis(100);
/// How long a new capture may take until the canceller uses it before it counts as not
/// delivering. Opening the stream and its first frames take a fraction of that.
const START_GRACE: Duration = Duration::from_secs(2);
/// Pause between two attempts while the capture does not work (FR-20.14).
const RETRY: Duration = Duration::from_secs(30);
/// Own playback, in 10 ms frames with sound, that a capture holding back silence must have
/// missed before it counts as not allowed (macOS, section 6.3): three seconds of Mumcord playing
/// sound the tap of the same device never heard.
const PERMISSION_EVIDENCE_FRAMES: u64 = 300;

/// How the system echo reference is doing, for the settings row (FR-20.13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemEchoReferenceStatus {
    /// Not wanted, or wanted and not started yet (no voice pipeline, or the capture is opening).
    Off,
    /// The echo canceller is fed with the system sound.
    Active,
    /// Wanted, but the capture does not deliver; Mumcord's own playback is the reference.
    Fallback,
    /// The system has not allowed the capture (macOS).
    PermissionNeeded,
    /// It cannot work here or with the current settings.
    Unavailable(SystemEchoReferenceUnavailable),
}

/// Why the system echo reference cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemEchoReferenceUnavailable {
    /// Linux without a running PipeWire.
    NoPipewire,
    /// The operating system version has no capture of its output.
    OsTooOld,
    /// The platform has none.
    UnsupportedPlatform,
    /// Low-latency mode bypasses the echo canceller.
    LowLatency,
    /// Echo cancellation is switched off.
    EchoCancellationOff,
}

impl From<CaptureUnavailable> for SystemEchoReferenceUnavailable {
    fn from(reason: CaptureUnavailable) -> Self {
        match reason {
            CaptureUnavailable::NoPipeWire => Self::NoPipewire,
            CaptureUnavailable::OsTooOld => Self::OsTooOld,
            CaptureUnavailable::UnsupportedPlatform => Self::UnsupportedPlatform,
        }
    }
}

/// The System Settings page where macOS grants the capture ("Screen & System Audio Recording",
/// which lists "System Audio Recording Only").
pub const PERMISSION_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";

/// Asks the system for the capture's permission now (macOS); see
/// [`system_capture::request_permission`].
pub fn request_permission() {
    system_capture::request_permission();
}

/// What the control thread last saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum CaptureState {
    /// No voice pipeline runs.
    Stopped,
    /// The option is not wanted right now.
    Idle,
    /// A capture was opened and has not delivered yet.
    Starting,
    Active,
    Fallback,
    /// The capture runs but only hears silence while Mumcord plays: not allowed (macOS).
    PermissionNeeded,
}

/// The control thread's state, readable from anywhere. Kept across voice pipelines.
#[derive(Debug, Default)]
pub(crate) struct EchoReferenceShared {
    state: AtomicU8,
}

impl EchoReferenceShared {
    fn set(&self, state: CaptureState) {
        self.state.store(state as u8, Ordering::Relaxed);
    }

    pub(crate) fn state(&self) -> CaptureState {
        match self.state.load(Ordering::Relaxed) {
            1 => CaptureState::Idle,
            2 => CaptureState::Starting,
            3 => CaptureState::Active,
            4 => CaptureState::Fallback,
            5 => CaptureState::PermissionNeeded,
            _ => CaptureState::Stopped,
        }
    }
}

/// The status for the UI. `availability` is the platform's answer and asked first: a system
/// that cannot capture shows that reason whatever the settings are.
pub(crate) fn status(
    mode: EchoCancellationMode,
    availability: Result<(), CaptureUnavailable>,
    controls: &DspControls,
    wanted: bool,
    capture: CaptureState,
) -> SystemEchoReferenceStatus {
    use SystemEchoReferenceStatus as Status;
    // Where the system cancels the echo it covers all sound of the device already.
    if mode == EchoCancellationMode::System {
        return Status::Off;
    }
    if let Err(reason) = availability {
        return Status::Unavailable(reason.into());
    }
    if !controls.echo_cancellation() {
        return Status::Unavailable(SystemEchoReferenceUnavailable::EchoCancellationOff);
    }
    if controls.low_latency() {
        return Status::Unavailable(SystemEchoReferenceUnavailable::LowLatency);
    }
    if !wanted {
        return Status::Off;
    }
    match capture {
        CaptureState::Active => Status::Active,
        CaptureState::Fallback => Status::Fallback,
        CaptureState::PermissionNeeded => Status::PermissionNeeded,
        CaptureState::Stopped | CaptureState::Idle | CaptureState::Starting => Status::Off,
    }
}

/// The status right now, from the controls the settings were applied to.
pub(crate) fn current_status(
    mode: EchoCancellationMode,
    controls: &DspControls,
    shared: &EchoReferenceShared,
) -> SystemEchoReferenceStatus {
    status(
        mode,
        system_capture::availability(),
        controls,
        controls.system_echo_reference(),
        shared.state(),
    )
}

/// Which output device Mumcord plays to, as far as the capture needs to know it (FR-20.6).
#[derive(Debug, Default)]
pub(crate) struct OutputRoute {
    /// The device the user picked; `None` is the system default.
    chosen: Mutex<Option<String>>,
    /// The picked device is gone and the system default plays instead.
    fallback: AtomicBool,
    /// Counts changes, so the control thread reopens the capture right away.
    generation: AtomicU64,
}

impl OutputRoute {
    pub(crate) fn new(chosen: Option<String>) -> Self {
        Self {
            chosen: Mutex::new(chosen),
            ..Self::default()
        }
    }

    pub(crate) fn set_chosen(&self, chosen: Option<String>) {
        let mut current = self.chosen.lock().unwrap_or_else(PoisonError::into_inner);
        if *current != chosen {
            *current = chosen;
            self.generation.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub(crate) fn set_fallback(&self, fallback: bool) {
        if self.fallback.swap(fallback, Ordering::Relaxed) != fallback {
            self.generation.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    /// The device to tap; `None` follows the system default.
    fn target(&self) -> Option<String> {
        if self.fallback.load(Ordering::Relaxed) {
            return None;
        }
        self.chosen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// A running capture, as far as the control thread uses it.
trait Capture {
    fn failure(&self) -> Option<CaptureError>;
    /// Runs, but has heard nothing but silence and holds it back (see
    /// [`SystemCapture::holding_silence`]).
    fn holding_silence(&self) -> bool;
    fn close(self: Box<Self>) -> Option<EchoRefProducer>;
}

impl Capture for SystemCapture {
    fn failure(&self) -> Option<CaptureError> {
        SystemCapture::failure(self)
    }

    fn holding_silence(&self) -> bool {
        SystemCapture::holding_silence(self)
    }

    fn close(self: Box<Self>) -> Option<EchoRefProducer> {
        SystemCapture::close(*self)
    }
}

type OpenResult = Result<Box<dyn Capture>, (EchoRefProducer, CaptureError)>;
type Opener = Box<dyn FnMut(EchoRefProducer, Option<&str>) -> OpenResult + Send>;

/// The control logic, one [`step`](Self::step) per poll. Time comes in from outside, so tests
/// run it without waiting.
struct Worker {
    controls: Arc<DspControls>,
    route: Arc<OutputRoute>,
    open: Opener,
    /// The ring end, while no capture has it.
    producer: Option<EchoRefProducer>,
    capture: Option<Box<dyn Capture>>,
    /// The route the running capture was opened for.
    generation: u64,
    opened_at: Instant,
    /// Whether the canceller used the running capture at least once.
    delivered: bool,
    /// When to try again while it does not work.
    retry_at: Option<Instant>,
    /// The failure that was logged and has not recovered; one log line per failure (FR-20.14).
    failed: bool,
    /// The own playback's sound frames when the running capture was opened.
    own_signal_at_open: u64,
    /// The system did not allow the capture; logged once and shown until it delivers.
    permission_missing: bool,
}

impl Worker {
    fn new(
        producer: EchoRefProducer,
        controls: Arc<DspControls>,
        route: Arc<OutputRoute>,
        open: Opener,
        now: Instant,
    ) -> Self {
        Self {
            controls,
            route,
            open,
            producer: Some(producer),
            capture: None,
            generation: 0,
            opened_at: now,
            delivered: false,
            retry_at: None,
            failed: false,
            own_signal_at_open: 0,
            permission_missing: false,
        }
    }

    /// Whether the chain would use a system reference now (FR-20.2); the capture only runs then.
    fn wanted(&self) -> bool {
        self.controls.system_echo_reference()
            && self.controls.echo_cancellation()
            && !self.controls.low_latency()
    }

    fn close(&mut self) {
        if let Some(capture) = self.capture.take() {
            self.producer = capture.close();
            if self.producer.is_none() {
                tracing::error!(
                    reason = "capture_thread_lost",
                    "system echo reference is off until the next connection"
                );
            }
        }
    }

    fn fail(&mut self, reason: &'static str, now: Instant) {
        if !self.failed {
            tracing::warn!(
                reason,
                "system echo reference not working; only Mumcord's own sound is removed"
            );
            self.failed = true;
        }
        if self.retry_at.is_none() {
            self.retry_at = Some(now + RETRY);
        }
    }

    fn step(&mut self, now: Instant) -> CaptureState {
        if !self.wanted() {
            self.close();
            self.retry_at = None;
            self.failed = false;
            self.permission_missing = false;
            return CaptureState::Idle;
        }
        // A new output device is a reason to try at once, whatever happened before.
        let generation = self.route.generation();
        if generation != self.generation {
            self.generation = generation;
            self.close();
            self.retry_at = None;
        }
        if let Some(error) = self.capture.as_ref().and_then(|c| c.failure()) {
            self.close();
            self.retry_at = None;
            self.fail(error.code(), now);
        }
        if self.retry_at.is_some_and(|at| now >= at) {
            self.close();
            self.retry_at = None;
        }
        if self.capture.is_none()
            && self.retry_at.is_none()
            && let Some(producer) = self.producer.take()
        {
            match (self.open)(producer, self.route.target().as_deref()) {
                Ok(capture) => {
                    self.capture = Some(capture);
                    self.opened_at = now;
                    self.delivered = false;
                    self.own_signal_at_open = self.controls.own_reference_signal_frames();
                }
                Err((producer, error)) => {
                    self.producer = Some(producer);
                    self.fail(error.code(), now);
                }
            }
        }
        if self.capture.is_none() {
            return CaptureState::Fallback;
        }
        if self.controls.system_reference_active() {
            if self.failed || self.permission_missing {
                tracing::info!("system echo reference working again");
                self.failed = false;
                self.permission_missing = false;
            }
            self.delivered = true;
            self.retry_at = None;
            return CaptureState::Active;
        }
        if self.capture.as_ref().is_some_and(|c| c.holding_silence()) {
            return self.check_permission(now);
        }
        if !self.delivered && !self.failed && now.duration_since(self.opened_at) < START_GRACE {
            return CaptureState::Starting;
        }
        // Open but silent: the chain already uses the own reference. Kept open, since frames
        // may simply resume, and reopened at the next retry.
        self.fail("no_frames", now);
        CaptureState::Fallback
    }
}

impl Worker {
    /// A capture that runs but has heard only silence: nothing plays, or the system does not
    /// let it hear anything. Mumcord's own sound tells the two apart. The chain keeps its own
    /// reference meanwhile, so behaviour is as without the option (FR-20.16). The capture stays
    /// open and is reopened at the retry pace, in case the permission is granted later.
    fn check_permission(&mut self, now: Instant) -> CaptureState {
        let played = self
            .controls
            .own_reference_signal_frames()
            .saturating_sub(self.own_signal_at_open);
        if !self.permission_missing && played < PERMISSION_EVIDENCE_FRAMES {
            return CaptureState::Starting;
        }
        if !self.permission_missing {
            tracing::warn!(
                reason = "permission_needed",
                "system echo reference not allowed; only Mumcord's own sound is removed"
            );
            self.permission_missing = true;
        }
        if self.retry_at.is_none() {
            self.retry_at = Some(now + RETRY);
        }
        CaptureState::PermissionNeeded
    }
}

/// The control thread of one voice pipeline. Dropping it stops the capture.
pub(crate) struct EchoReferenceSupervisor {
    /// Dropped to stop the thread without waiting for its next poll.
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl EchoReferenceSupervisor {
    /// Starts watching. `producer` is the ring end whose consumer the send chain got.
    pub(crate) fn start(
        producer: EchoRefProducer,
        controls: Arc<DspControls>,
        route: Arc<OutputRoute>,
        shared: Arc<EchoReferenceShared>,
        mode: EchoCancellationMode,
        events: Events,
    ) -> std::io::Result<Self> {
        let (stop, stopped) = mpsc::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("mumcord-echo-ref-ctl".into())
            .spawn(move || {
                let open: Opener = Box::new(|producer, output| {
                    SystemCapture::open(producer, output)
                        .map(|capture| Box::new(capture) as Box<dyn Capture>)
                });
                let mut worker =
                    Worker::new(producer, controls.clone(), route, open, Instant::now());
                let publish = |state: CaptureState| {
                    if shared.state() != state {
                        shared.set(state);
                        events.emit(EngineEvent::SystemEchoReferenceChanged(current_status(
                            mode, &controls, &shared,
                        )));
                    }
                };
                loop {
                    publish(worker.step(Instant::now()));
                    if stopped.recv_timeout(POLL) != Err(RecvTimeoutError::Timeout) {
                        break;
                    }
                }
                worker.close();
                publish(CaptureState::Stopped);
            })?;
        Ok(Self {
            stop: Some(stop),
            thread: Some(thread),
        })
    }
}

impl Drop for EchoReferenceSupervisor {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("echo reference control thread panicked");
        }
    }
}

#[cfg(test)]
mod tests {
    use mumcord_audio::dsp::{DspChain, EchoRefConsumer, echo_reference};
    use mumcord_audio::{FRAME_SAMPLES, Frame};

    use super::*;

    /// What the fake sound system does and saw.
    #[derive(Default)]
    struct Fake {
        /// The next open fails with this.
        refuse: Mutex<Option<CaptureError>>,
        /// The running capture reports this.
        failure: Mutex<Option<CaptureError>>,
        /// The targets of all opens.
        opens: Mutex<Vec<Option<String>>>,
        /// The ring end, while a capture is open.
        producer: Mutex<Option<EchoRefProducer>>,
        /// The running capture hears only silence and holds it back.
        holding: AtomicBool,
    }

    impl Fake {
        fn opens(&self) -> Vec<Option<String>> {
            self.opens
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        /// The capture delivers one frame.
        fn deliver(&self) {
            let frame: Frame = [0.1; FRAME_SAMPLES];
            if let Some(producer) = self
                .producer
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_mut()
            {
                producer.push(&frame);
            }
        }
    }

    struct FakeCapture(Arc<Fake>);

    impl Capture for FakeCapture {
        fn failure(&self) -> Option<CaptureError> {
            *self
                .0
                .failure
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        }

        fn holding_silence(&self) -> bool {
            self.0.holding.load(Ordering::Relaxed)
        }

        fn close(self: Box<Self>) -> Option<EchoRefProducer> {
            *self
                .0
                .failure
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;
            self.0
                .producer
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
        }
    }

    struct Rig {
        fake: Arc<Fake>,
        controls: Arc<DspControls>,
        route: Arc<OutputRoute>,
        worker: Worker,
        chain: DspChain,
        /// Mumcord's own playback reference.
        own: EchoRefProducer,
        /// Whether Mumcord plays sound while the chain runs.
        playing: bool,
        now: Instant,
    }

    impl Rig {
        fn new() -> Self {
            let fake = Arc::new(Fake::default());
            let controls = Arc::new(DspControls::default());
            controls.set_system_echo_reference(true);
            let route = Arc::new(OutputRoute::new(None));
            let (producer, consumer): (EchoRefProducer, EchoRefConsumer) = echo_reference();
            let (own, own_consumer) = echo_reference();
            let chain =
                DspChain::new(controls.clone(), own_consumer).with_system_reference(consumer);
            let open: Opener = Box::new({
                let fake = fake.clone();
                move |producer, output| {
                    fake.opens
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(output.map(str::to_owned));
                    if let Some(error) = *fake.refuse.lock().unwrap_or_else(PoisonError::into_inner)
                    {
                        return Err((producer, error));
                    }
                    *fake.producer.lock().unwrap_or_else(PoisonError::into_inner) = Some(producer);
                    Ok(Box::new(FakeCapture(fake.clone())))
                }
            });
            let now = Instant::now();
            let worker = Worker::new(producer, controls.clone(), route.clone(), open, now);
            Self {
                fake,
                controls,
                route,
                worker,
                chain,
                own,
                playing: false,
                now,
            }
        }

        /// One poll after `ms`; the send chain runs a frame per 10 ms in between, with or
        /// without the capture delivering.
        fn step_after(&mut self, ms: u64, delivering: bool) -> CaptureState {
            let (input, mut output) = ([0.0; FRAME_SAMPLES], [0.0; FRAME_SAMPLES]);
            for _ in 0..ms / 10 {
                if delivering {
                    self.fake.deliver();
                }
                if self.playing {
                    self.own.push(&[0.1; FRAME_SAMPLES]);
                }
                self.chain.process(&input, &mut output);
            }
            self.now += Duration::from_millis(ms);
            self.worker.step(self.now)
        }
    }

    /// A capture that hears only silence while Mumcord itself plays is not allowed (macOS):
    /// the status says so, the capture is retried at the slow pace, and the first sound it
    /// hears makes it active.
    #[test]
    fn silence_while_mumcord_plays_means_no_permission() {
        let mut rig = Rig::new();
        assert_eq!(rig.step_after(100, false), CaptureState::Starting);
        rig.fake.holding.store(true, Ordering::Relaxed);

        // Nothing plays anywhere: nothing to tell, however long it takes.
        assert_eq!(rig.step_after(5_000, false), CaptureState::Starting);

        rig.playing = true;
        assert_eq!(rig.step_after(2_000, false), CaptureState::Starting);
        assert_eq!(rig.step_after(1_000, false), CaptureState::PermissionNeeded);
        assert_eq!(rig.fake.opens().len(), 1);

        // Retried at the slow pace; the reopened capture is still not allowed.
        assert_eq!(
            rig.step_after(RETRY.as_millis() as u64, false),
            CaptureState::PermissionNeeded
        );
        assert_eq!(rig.fake.opens().len(), 2);

        rig.fake.holding.store(false, Ordering::Relaxed);
        assert_eq!(rig.step_after(100, true), CaptureState::Active);
    }

    #[test]
    fn a_missing_permission_is_shown_as_such() {
        let controls = DspControls::default();
        controls.set_echo_cancellation(true);
        assert_eq!(
            status(
                EchoCancellationMode::Engine,
                Ok(()),
                &controls,
                true,
                CaptureState::PermissionNeeded
            ),
            SystemEchoReferenceStatus::PermissionNeeded
        );
        assert_eq!(
            status(
                EchoCancellationMode::Engine,
                Err(CaptureUnavailable::OsTooOld),
                &controls,
                true,
                CaptureState::Idle
            ),
            SystemEchoReferenceStatus::Unavailable(SystemEchoReferenceUnavailable::OsTooOld)
        );
    }

    /// FR-20.2 and FR-20.4: without the wish no capture is opened; with it, one is, and it is
    /// closed again when the wish goes.
    #[test]
    fn the_capture_runs_only_while_wanted() {
        let mut rig = Rig::new();
        rig.controls.set_system_echo_reference(false);
        assert_eq!(rig.step_after(100, false), CaptureState::Idle);
        assert!(rig.fake.opens().is_empty());

        rig.controls.set_system_echo_reference(true);
        assert_eq!(rig.step_after(100, false), CaptureState::Starting);
        assert_eq!(rig.step_after(100, true), CaptureState::Active);
        assert_eq!(rig.fake.opens(), [None]);

        for off in [
            (|c: &DspControls| c.set_echo_cancellation(false)) as fn(&DspControls),
            |c| c.set_low_latency(true),
            |c| c.set_system_echo_reference(false),
        ] {
            off(&rig.controls);
            assert_eq!(rig.step_after(100, false), CaptureState::Idle);
            assert!(
                rig.fake
                    .producer
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .is_none(),
                "closed"
            );
            rig.controls.set_echo_cancellation(true);
            rig.controls.set_low_latency(false);
            rig.controls.set_system_echo_reference(true);
            rig.step_after(100, false);
            assert_eq!(rig.step_after(100, true), CaptureState::Active);
        }
    }

    /// FR-20.14: a capture that cannot be opened is retried every 30 seconds, and at once when
    /// the output device changes.
    #[test]
    fn a_refused_capture_is_retried() {
        let mut rig = Rig::new();
        *rig.fake
            .refuse
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(CaptureError::OpenFailed);
        assert_eq!(rig.step_after(100, false), CaptureState::Fallback);
        for _ in 0..29 {
            assert_eq!(rig.step_after(1000, false), CaptureState::Fallback);
        }
        assert_eq!(rig.fake.opens().len(), 1, "no attempt within 30 s");
        rig.step_after(1000, false);
        assert_eq!(rig.fake.opens().len(), 2, "one after 30 s");

        rig.route.set_chosen(Some("pipewire:other".into()));
        assert_eq!(rig.step_after(100, false), CaptureState::Fallback);
        assert_eq!(rig.fake.opens().len(), 3, "at once on a device change");
        assert_eq!(rig.fake.opens()[2].as_deref(), Some("pipewire:other"));

        *rig.fake
            .refuse
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        rig.step_after(30_000, false);
        assert_eq!(rig.step_after(100, true), CaptureState::Active);
    }

    /// FR-20.14: a capture that breaks is closed and reopened; the status is `fallback` in
    /// between and `active` once frames flow again.
    #[test]
    fn a_broken_capture_is_reopened() {
        let mut rig = Rig::new();
        rig.step_after(100, false);
        assert_eq!(rig.step_after(100, true), CaptureState::Active);

        *rig.fake
            .failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(CaptureError::StreamError);
        assert_eq!(rig.step_after(300, false), CaptureState::Fallback);
        assert_eq!(rig.controls.system_reference_fallbacks(), 1);
        assert_eq!(rig.step_after(29_000, false), CaptureState::Fallback);
        assert_eq!(rig.fake.opens().len(), 1, "no attempt within 30 s");
        assert_eq!(rig.step_after(1000, false), CaptureState::Fallback);
        assert_eq!(rig.fake.opens().len(), 2, "reopened after 30 s");
        // Back after a stall: the chain waits for a second of steady frames.
        assert_eq!(rig.step_after(500, true), CaptureState::Fallback);
        assert_eq!(rig.step_after(1000, true), CaptureState::Active);
    }

    /// A capture that opens but never delivers counts as not working after the grace time, and
    /// is reopened with the retries.
    #[test]
    fn a_silent_capture_is_a_fallback_after_the_grace_time() {
        let mut rig = Rig::new();
        assert_eq!(rig.step_after(100, false), CaptureState::Starting);
        assert_eq!(rig.step_after(1800, false), CaptureState::Starting);
        assert_eq!(rig.step_after(200, false), CaptureState::Fallback);
        rig.step_after(30_000, false);
        assert_eq!(rig.fake.opens().len(), 2);
        // The reopened one is not "starting" again: it has not worked yet.
        assert_eq!(rig.step_after(100, false), CaptureState::Fallback);
        assert_eq!(rig.step_after(100, true), CaptureState::Active);
    }

    /// FR-20.6: the capture follows the device Mumcord plays to.
    #[test]
    fn the_capture_follows_the_output_device() {
        let mut rig = Rig::new();
        rig.step_after(100, false);
        rig.route.set_chosen(Some("pipewire:headset".into()));
        rig.step_after(100, false);
        // The picked device is unplugged: Mumcord plays on the default, so does the capture.
        rig.route.set_fallback(true);
        rig.step_after(100, false);
        rig.route.set_fallback(false);
        rig.step_after(100, false);
        // Nothing changed: no reopen.
        rig.route.set_fallback(false);
        rig.route.set_chosen(Some("pipewire:headset".into()));
        rig.step_after(100, false);
        assert_eq!(
            rig.fake.opens(),
            [
                None,
                Some("pipewire:headset".to_owned()),
                None,
                Some("pipewire:headset".to_owned())
            ]
        );
    }

    /// FR-20.13: what the settings row is told.
    #[test]
    fn the_status_names_the_first_thing_in_the_way() {
        use SystemEchoReferenceStatus as Status;
        use SystemEchoReferenceUnavailable as Reason;
        let controls = DspControls::default();
        let engine = EchoCancellationMode::Engine;
        let status_of = |controls: &DspControls, available, wanted, capture| {
            status(engine, available, controls, wanted, capture)
        };
        assert_eq!(
            status_of(&controls, Ok(()), false, CaptureState::Stopped),
            Status::Off
        );
        for (capture, expected) in [
            (CaptureState::Stopped, Status::Off),
            (CaptureState::Idle, Status::Off),
            (CaptureState::Starting, Status::Off),
            (CaptureState::Active, Status::Active),
            (CaptureState::Fallback, Status::Fallback),
        ] {
            assert_eq!(status_of(&controls, Ok(()), true, capture), expected);
        }
        // The platform comes first, then the switches the option depends on.
        controls.set_low_latency(true);
        assert_eq!(
            status_of(&controls, Ok(()), true, CaptureState::Idle),
            Status::Unavailable(Reason::LowLatency)
        );
        controls.set_echo_cancellation(false);
        assert_eq!(
            status_of(&controls, Ok(()), false, CaptureState::Idle),
            Status::Unavailable(Reason::EchoCancellationOff)
        );
        assert_eq!(
            status_of(
                &controls,
                Err(CaptureUnavailable::NoPipeWire),
                true,
                CaptureState::Fallback
            ),
            Status::Unavailable(Reason::NoPipewire)
        );
        assert_eq!(
            status_of(
                &controls,
                Err(CaptureUnavailable::UnsupportedPlatform),
                false,
                CaptureState::Stopped
            ),
            Status::Unavailable(Reason::UnsupportedPlatform)
        );
        // Where the system cancels echo there is nothing to report.
        assert_eq!(
            status(
                EchoCancellationMode::System,
                Err(CaptureUnavailable::UnsupportedPlatform),
                &controls,
                true,
                CaptureState::Stopped
            ),
            Status::Off
        );
    }
}
