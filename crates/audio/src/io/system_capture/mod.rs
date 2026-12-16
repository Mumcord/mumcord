//! Capture of everything the output device plays ("system sound"), as the second far-end
//! reference of the echo canceller (specs/20).
//!
//! [`SystemCapture::open`] taps the output device Mumcord plays to and pushes what it plays as
//! 48 kHz mono 10 ms frames into the [`EchoRefProducer`] of a second
//! [`echo_reference`](crate::dsp::echo_reference) pair. The processing chain decides per
//! microphone frame whether it uses them, so a capture that is missing, slow or broken never
//! changes anything but the quality of the echo cancelling.
//!
//! The captured sound exists only in that ring. It is never written anywhere, and nothing in
//! this module logs device names, application names or audio: only reason codes and counters.
//!
//! # Platforms
//!
//! - Linux: a PipeWire capture stream on the sink ([`linux`]). PipeWire converts to 48 kHz mono.
//! - Windows: WASAPI loopback of the output device, through cpal ([`device_loopback`]). Every
//!   Windows version Mumcord supports has it, and no permission is needed.
//! - macOS 14.2 and newer: a Core Audio tap on the output device, through cpal's loopback
//!   ([`device_loopback`]). It needs the "System Audio Recording Only" permission.
//! - Everything else: not available ([`CaptureUnavailable`]).
//!
//! # Threading
//!
//! The platform callback only cuts samples into frames and pushes them into the lock-free ring:
//! no allocation, locks, I/O or logging. A full ring drops the new frame and counts it. Opening,
//! closing and watching for failures belong to the caller's control thread.
//!
//! # Test hook
//!
//! With the `test-backend` cargo feature, `MUMCORD_ECHO_REFERENCE=file:<wav>` replaces the
//! platform capture on every platform with a 48 kHz WAV file played in real time (see [`file`]).

#[cfg(any(windows, target_os = "macos"))]
mod device_loopback;
#[cfg(any(test, feature = "test-backend"))]
mod file;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(windows, target_os = "macos", test))]
mod reopen;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use mumcord_codec::dsp::EchoRefProducer;
use mumcord_codec::{FRAME_SAMPLES, Frame};

/// Environment variable of the test hook (feature `test-backend`).
pub const ECHO_REFERENCE_ENV: &str = "MUMCORD_ECHO_REFERENCE";

/// Samples below this count as silence when telling whether a frame carries sound (-80 dBFS).
const SIGNAL_FLOOR: f32 = 1e-4;

/// Why this system cannot capture its output at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureUnavailable {
    /// Linux without a running PipeWire daemon (PulseAudio only, plain ALSA, no sound server).
    NoPipeWire,
    /// macOS older than 14.2, which has no audio taps.
    OsTooOld,
    /// The platform has no capture of its output that Mumcord uses.
    UnsupportedPlatform,
}

/// Why a capture did not start or stopped. Carries no device or application names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureError {
    Unavailable(CaptureUnavailable),
    /// The sound server refused the stream or did not answer in time.
    OpenFailed,
    /// The stream ran and then reported an error.
    StreamError,
    /// The connection to the sound server ended.
    ServerLost,
    /// The output device also records (macOS): opening it for capture would record its
    /// microphone instead of what it plays, so it is never opened.
    DeviceRecords,
}

impl CaptureError {
    /// Reason code for logs.
    pub fn code(self) -> &'static str {
        match self {
            Self::Unavailable(CaptureUnavailable::NoPipeWire) => "no_pipewire",
            Self::Unavailable(CaptureUnavailable::OsTooOld) => "os_too_old",
            Self::Unavailable(CaptureUnavailable::UnsupportedPlatform) => "unsupported_platform",
            Self::OpenFailed => "open_failed",
            Self::StreamError => "stream_error",
            Self::ServerLost => "server_lost",
            Self::DeviceRecords => "device_records",
        }
    }
}

/// Whether this system can capture its output. Cheap enough to ask whenever the settings are
/// shown; on Linux it asks the PipeWire daemon, which can come and go.
pub fn availability() -> Result<(), CaptureUnavailable> {
    #[cfg(any(test, feature = "test-backend"))]
    if file::configured().is_some() {
        return Ok(());
    }
    platform_availability()
}

#[cfg(target_os = "linux")]
fn platform_availability() -> Result<(), CaptureUnavailable> {
    if linux::running() {
        Ok(())
    } else {
        Err(CaptureUnavailable::NoPipeWire)
    }
}

#[cfg(windows)]
fn platform_availability() -> Result<(), CaptureUnavailable> {
    Ok(())
}

#[cfg(target_os = "macos")]
fn platform_availability() -> Result<(), CaptureUnavailable> {
    if has_taps(device_loopback::os_version()) {
        Ok(())
    } else {
        Err(CaptureUnavailable::OsTooOld)
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
fn platform_availability() -> Result<(), CaptureUnavailable> {
    Err(CaptureUnavailable::UnsupportedPlatform)
}

/// Whether macOS `(major, minor)` has Core Audio taps (14.2 and newer).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn has_taps((major, minor): (i64, i64)) -> bool {
    (major, minor) >= (14, 2)
}

/// Asks the system for the permission the capture needs, so its prompt appears now, as the
/// direct result of the user turning the option on, and not later on connect (FR-20.16). Only
/// macOS asks; elsewhere this does nothing. Returns at once; the prompt is the system's.
pub fn request_permission() {
    #[cfg(target_os = "macos")]
    if platform_availability().is_ok() {
        device_loopback::request_permission();
    }
}

/// Counters of a capture, for diagnostics and tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CaptureStats {
    /// Frames cut from the captured sound.
    pub frames: u64,
    /// Those of them that were not silent.
    pub frames_with_signal: u64,
    /// Frames dropped because the ring was full (the send path was not draining).
    pub frames_dropped: u64,
}

/// What the capture side shares with its owner: atomics only.
#[derive(Debug, Default)]
struct Shared {
    frames: AtomicU64,
    frames_with_signal: AtomicU64,
    failed: AtomicBool,
    server_lost: AtomicBool,
    /// The capture holds frames back until the first one that carries sound (see
    /// [`Framer::hold_until_signal`]) and has not seen one yet.
    holding: AtomicBool,
}

impl Shared {
    // Only a platform capture or the test hook can fail; some targets have neither.
    #[cfg_attr(
        not(any(
            target_os = "linux",
            windows,
            target_os = "macos",
            test,
            feature = "test-backend"
        )),
        allow(dead_code)
    )]
    fn fail(&self, error: CaptureError) {
        self.server_lost
            .store(error == CaptureError::ServerLost, Ordering::Relaxed);
        self.failed.store(true, Ordering::Relaxed);
    }

    fn failure(&self) -> Option<CaptureError> {
        self.failed.load(Ordering::Relaxed).then(|| {
            if self.server_lost.load(Ordering::Relaxed) {
                CaptureError::ServerLost
            } else {
                CaptureError::StreamError
            }
        })
    }
}

/// Cuts captured mono samples into 10 ms frames and hands them to the ring. Runs in the capture
/// callback: no allocation, locks, I/O or logging.
struct Framer {
    producer: EchoRefProducer,
    shared: Arc<Shared>,
    frame: Frame,
    fill: usize,
    /// Frames are counted but not handed over until one carries sound.
    holding: bool,
}

impl Framer {
    fn new(producer: EchoRefProducer, shared: Arc<Shared>) -> Self {
        Self {
            producer,
            shared,
            frame: [0.0; FRAME_SAMPLES],
            fill: 0,
            holding: false,
        }
    }

    /// Holds every frame back until the first one that carries sound. On macOS a tap that is
    /// not allowed runs and delivers pure silence; handed over, that silence would replace
    /// Mumcord's own reference and stop the cancelling of the other people's voices. Held back,
    /// the chain keeps using its own reference, and the owner can tell the permission is missing.
    #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
    fn hold_until_signal(&mut self) {
        self.holding = true;
        self.shared.holding.store(true, Ordering::Relaxed);
    }

    fn push(&mut self, sample: f32) {
        if let Some(slot) = self.frame.get_mut(self.fill) {
            *slot = sample;
        }
        self.fill += 1;
        if self.fill == FRAME_SAMPLES {
            self.fill = 0;
            self.shared.frames.fetch_add(1, Ordering::Relaxed);
            if self.frame.iter().any(|s| s.abs() > SIGNAL_FLOOR) {
                self.shared
                    .frames_with_signal
                    .fetch_add(1, Ordering::Relaxed);
                if self.holding {
                    self.holding = false;
                    self.shared.holding.store(false, Ordering::Relaxed);
                }
            }
            if self.holding {
                return;
            }
            // A full ring drops the frame and counts it; that only weakens cancelling briefly.
            let _ = self.producer.push(&self.frame);
        }
    }

    /// Adds a whole 48 kHz mono frame.
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    fn push_frame(&mut self, frame: &Frame) {
        for &sample in frame {
            self.push(sample);
        }
    }

    /// Adds little-endian mono f32 `bytes`, as PipeWire delivers them.
    fn push_mono_le(&mut self, bytes: &[u8]) {
        for &sample in bytes.as_chunks::<4>().0 {
            self.push(f32::from_le_bytes(sample));
        }
    }

    /// Drops a started frame, so sound from before a gap is not glued to sound after it.
    #[cfg_attr(
        not(any(windows, target_os = "macos", test, feature = "test-backend")),
        allow(dead_code)
    )]
    fn reset(&mut self) {
        self.fill = 0;
    }

    fn into_producer(self) -> EchoRefProducer {
        self.producer
    }
}

/// The hand-over the platform captures run in their callbacks, on its own: for the test that
/// proves it never touches the heap (FR-20.10).
#[doc(hidden)]
pub struct HandOver(Framer);

impl HandOver {
    pub fn new(producer: EchoRefProducer) -> Self {
        Self(Framer::new(producer, Arc::new(Shared::default())))
    }

    /// What a capture callback does with one buffer of little-endian mono f32 samples.
    pub fn push_mono_le(&mut self, bytes: &[u8]) {
        self.0.push_mono_le(bytes);
    }
}

/// A running platform capture; its thread gives the ring end back when it ends.
trait Running: Send {
    /// Stops the capture. `None` when its thread died and took the ring end with it.
    fn close(self: Box<Self>) -> Option<EchoRefProducer>;
}

/// Stand-in for a capture whose thread died with the ring end.
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
struct Lost;

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
impl Running for Lost {
    fn close(self: Box<Self>) -> Option<EchoRefProducer> {
        None
    }
}

/// A running capture of the output device. Closing it gives the ring end back for the next one.
pub struct SystemCapture {
    running: Box<dyn Running>,
    shared: Arc<Shared>,
    /// The ring's drop counter; the producer itself is with the capture thread.
    dropped: Arc<AtomicU64>,
}

impl SystemCapture {
    /// Starts capturing what the output device `output` plays (`None`: the system default,
    /// followed when it changes). `output` is a device id of the device list. On failure the
    /// ring end comes back with the reason.
    pub fn open(
        producer: EchoRefProducer,
        output: Option<&str>,
    ) -> Result<Self, (EchoRefProducer, CaptureError)> {
        Self::start(producer, |framer| open_platform(framer, output))
    }

    /// Starts the capture `open` makes of the framer.
    fn start(
        producer: EchoRefProducer,
        open: impl FnOnce(Box<Framer>) -> Result<Box<dyn Running>, (Box<Framer>, CaptureError)>,
    ) -> Result<Self, (EchoRefProducer, CaptureError)> {
        let shared = Arc::new(Shared::default());
        let dropped = producer.dropped_counter();
        let framer = Box::new(Framer::new(producer, shared.clone()));
        let running = open(framer).map_err(|(framer, error)| (framer.into_producer(), error))?;
        Ok(Self {
            running,
            shared,
            dropped,
        })
    }

    /// Why the capture stopped on its own, if it did. It delivers nothing from then on.
    pub fn failure(&self) -> Option<CaptureError> {
        self.shared.failure()
    }

    /// The capture runs but has delivered nothing but silence, which it holds back (macOS). On
    /// a tap that is not allowed this never changes; on one that is, it changes as soon as
    /// anything plays.
    pub fn holding_silence(&self) -> bool {
        self.shared.holding.load(Ordering::Relaxed)
            && self.shared.frames.load(Ordering::Relaxed) > 0
    }

    pub fn stats(&self) -> CaptureStats {
        CaptureStats {
            frames: self.shared.frames.load(Ordering::Relaxed),
            frames_with_signal: self.shared.frames_with_signal.load(Ordering::Relaxed),
            frames_dropped: self.dropped.load(Ordering::Relaxed),
        }
    }

    /// Stops the capture and returns the ring end. `None` only if the capture thread panicked;
    /// the reference then stays empty and the chain keeps using the playback reference.
    pub fn close(self) -> Option<EchoRefProducer> {
        self.running.close()
    }
}

fn open_platform(
    framer: Box<Framer>,
    output: Option<&str>,
) -> Result<Box<dyn Running>, (Box<Framer>, CaptureError)> {
    #[cfg(any(test, feature = "test-backend"))]
    if let Some(path) = file::configured() {
        return file::open(framer, &path);
    }
    #[cfg(target_os = "linux")]
    {
        linux::open(framer, output)
    }
    #[cfg(any(windows, target_os = "macos"))]
    {
        device_loopback::open(framer, output)
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        let _ = output;
        Err((
            framer,
            CaptureError::Unavailable(CaptureUnavailable::UnsupportedPlatform),
        ))
    }
}

#[cfg(test)]
mod tests {
    use mumcord_codec::dsp::{DspChain, DspControls, echo_reference};

    use super::*;

    /// A chain that uses whatever the system ring delivers.
    fn chain(system: mumcord_codec::dsp::EchoRefConsumer) -> DspChain {
        let controls = Arc::new(DspControls::default());
        controls.set_system_echo_reference(true);
        let (_own, own_consumer) = echo_reference();
        DspChain::new(controls, own_consumer).with_system_reference(system)
    }

    fn process(chain: &mut DspChain) {
        let input = [0.0; FRAME_SAMPLES];
        let mut output = [0.0; FRAME_SAMPLES];
        chain.process(&input, &mut output);
    }

    #[test]
    fn samples_become_whole_frames_and_are_counted() {
        let (producer, consumer) = echo_reference();
        let shared = Arc::new(Shared::default());
        let mut framer = Framer::new(producer, shared.clone());
        let mut chain = chain(consumer);

        // One and a half frames of sound: only the complete frame is handed over.
        let bytes: Vec<u8> = std::iter::repeat_n(0.25f32.to_le_bytes(), FRAME_SAMPLES * 3 / 2)
            .flatten()
            .collect();
        framer.push_mono_le(&bytes);
        assert_eq!(shared.frames.load(Ordering::Relaxed), 1);
        assert_eq!(shared.frames_with_signal.load(Ordering::Relaxed), 1);

        // The rest completes with silence: a frame, and it still carries the earlier sound.
        for _ in 0..FRAME_SAMPLES / 2 {
            framer.push(0.0);
        }
        assert_eq!(shared.frames.load(Ordering::Relaxed), 2);
        assert_eq!(shared.frames_with_signal.load(Ordering::Relaxed), 2);

        // Pure silence is a frame without signal.
        for _ in 0..FRAME_SAMPLES {
            framer.push(0.0);
        }
        assert_eq!(shared.frames.load(Ordering::Relaxed), 3);
        assert_eq!(shared.frames_with_signal.load(Ordering::Relaxed), 2);

        process(&mut chain);
        assert_eq!(chain.controls().system_reference_frames(), 3);
        assert!(chain.controls().system_reference_active());
    }

    /// FR-20.9: a ring nobody drains drops the new frame and counts it; the producer never
    /// waits.
    #[test]
    fn a_full_ring_drops_and_counts() {
        let (producer, _consumer) = echo_reference();
        let dropped = producer.dropped_counter();
        let mut framer = Framer::new(producer, Arc::new(Shared::default()));
        for _ in 0..FRAME_SAMPLES * 25 {
            framer.push(0.5);
        }
        assert_eq!(dropped.load(Ordering::Relaxed), 5);
    }

    #[test]
    fn a_reset_drops_the_started_frame() {
        let (producer, _consumer) = echo_reference();
        let shared = Arc::new(Shared::default());
        let mut framer = Framer::new(producer, shared.clone());
        for _ in 0..FRAME_SAMPLES - 1 {
            framer.push(0.5);
        }
        framer.reset();
        framer.push(0.5);
        assert_eq!(shared.frames.load(Ordering::Relaxed), 0);
    }

    /// A capture that may deliver silence for lack of permission hands nothing over until
    /// something plays, so the chain keeps its own reference meanwhile.
    #[test]
    fn held_silence_is_not_handed_over() {
        let (producer, consumer) = echo_reference();
        let shared = Arc::new(Shared::default());
        let mut framer = Framer::new(producer, shared.clone());
        framer.hold_until_signal();
        let mut chain = chain(consumer);

        framer.push_frame(&[0.0; FRAME_SAMPLES]);
        framer.push_frame(&[0.0; FRAME_SAMPLES]);
        assert_eq!(shared.frames.load(Ordering::Relaxed), 2);
        assert!(shared.holding.load(Ordering::Relaxed));
        process(&mut chain);
        assert_eq!(chain.controls().system_reference_frames(), 0);

        // The first sound ends the hold; silence after it is handed over as usual.
        framer.push_frame(&[0.25; FRAME_SAMPLES]);
        framer.push_frame(&[0.0; FRAME_SAMPLES]);
        assert!(!shared.holding.load(Ordering::Relaxed));
        process(&mut chain);
        assert_eq!(chain.controls().system_reference_frames(), 2);
    }

    #[test]
    fn taps_need_macos_14_2() {
        assert!(!has_taps((13, 6)));
        assert!(!has_taps((14, 1)));
        assert!(has_taps((14, 2)));
        assert!(has_taps((15, 0)));
        assert!(has_taps((26, 1)));
    }

    #[test]
    fn failures_keep_their_reason() {
        let shared = Shared::default();
        assert_eq!(shared.failure(), None);
        shared.fail(CaptureError::StreamError);
        assert_eq!(shared.failure(), Some(CaptureError::StreamError));
        shared.fail(CaptureError::ServerLost);
        assert_eq!(shared.failure(), Some(CaptureError::ServerLost));
    }

    /// FR-20.17: reason codes are fixed words, never text from the system.
    #[test]
    fn reason_codes_are_plain_words() {
        for error in [
            CaptureError::Unavailable(CaptureUnavailable::NoPipeWire),
            CaptureError::Unavailable(CaptureUnavailable::OsTooOld),
            CaptureError::Unavailable(CaptureUnavailable::UnsupportedPlatform),
            CaptureError::OpenFailed,
            CaptureError::StreamError,
            CaptureError::ServerLost,
            CaptureError::DeviceRecords,
        ] {
            assert!(
                error
                    .code()
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_')
            );
        }
    }

    fn silent_wav(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("mumcord-capture-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("reference.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: mumcord_codec::SAMPLE_RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).expect("create wav");
        for _ in 0..mumcord_codec::SAMPLE_RATE {
            writer.write_sample(0i16).expect("sample");
        }
        writer.finalize().expect("finalize");
        path
    }

    #[test]
    fn a_started_capture_reports_no_failure_and_gives_the_ring_end_back() {
        let path = silent_wav("start");
        let (producer, _consumer) = echo_reference();
        let capture = SystemCapture::start(producer, |framer| {
            file::open_following(framer, &path, || None)
        })
        .map_err(|(_, e)| e)
        .expect("capture starts");
        assert_eq!(capture.failure(), None);
        assert!(
            !capture.holding_silence(),
            "nothing held back before the first frame"
        );
        assert_eq!(capture.stats().frames_dropped, 0);
        assert!(capture.close().is_some());
        let _ = std::fs::remove_dir_all(path.parent().expect("dir"));
    }

    #[test]
    fn a_failed_start_returns_the_ring_end_with_the_reason() {
        let (producer, _consumer) = echo_reference();
        let missing = std::path::Path::new("/nonexistent/reference.wav");
        let Err((producer, error)) = SystemCapture::start(producer, |framer| {
            file::open_following(framer, missing, || None)
        }) else {
            panic!("a missing file does not open");
        };
        assert_eq!(error, CaptureError::OpenFailed);
        // The ring end is usable for the next try.
        assert_eq!(producer.dropped_counter().load(Ordering::Relaxed), 0);
    }

    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    #[test]
    fn a_capture_that_lost_its_ring_end_closes_empty() {
        assert!(Box::new(Lost).close().is_none());
    }

    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    #[test]
    fn availability_is_a_plain_yes_or_the_missing_daemon() {
        assert!(matches!(
            availability(),
            Ok(()) | Err(CaptureUnavailable::NoPipeWire)
        ));
    }

    /// The platform capture either runs, or fails with a reason and hands the ring end back;
    /// a ring end is never lost, whether or not this machine has the sound server.
    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    #[test]
    fn the_platform_capture_gives_the_ring_end_back() {
        let (producer, _consumer) = echo_reference();
        match SystemCapture::open(producer, Some("alsa:default")) {
            Ok(capture) => {
                let _ = capture.holding_silence();
                assert!(capture.close().is_some());
            }
            Err((producer, error)) => {
                assert!(matches!(
                    error,
                    CaptureError::Unavailable(CaptureUnavailable::NoPipeWire)
                        | CaptureError::OpenFailed
                ));
                assert_eq!(producer.dropped_counter().load(Ordering::Relaxed), 0);
            }
        }
    }

    /// Other systems (FreeBSD) have no system sound capture: it says so and the ring end comes
    /// back for the next try.
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    #[test]
    fn other_platforms_have_no_capture_and_get_the_ring_end_back() {
        assert!(matches!(
            availability(),
            Err(CaptureUnavailable::UnsupportedPlatform)
        ));
        let (producer, _consumer) = echo_reference();
        let Err((producer, error)) = SystemCapture::open(producer, None) else {
            panic!("no capture on this platform");
        };
        assert!(matches!(
            error,
            CaptureError::Unavailable(CaptureUnavailable::UnsupportedPlatform)
        ));
        assert_eq!(producer.dropped_counter().load(Ordering::Relaxed), 0);
    }
}
