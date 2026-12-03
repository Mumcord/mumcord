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

#[cfg(any(test, feature = "test-backend"))]
mod file;
#[cfg(target_os = "linux")]
mod linux;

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
}

impl CaptureError {
    /// Reason code for logs.
    pub fn code(self) -> &'static str {
        match self {
            Self::Unavailable(CaptureUnavailable::NoPipeWire) => "no_pipewire",
            Self::Unavailable(CaptureUnavailable::UnsupportedPlatform) => "unsupported_platform",
            Self::OpenFailed => "open_failed",
            Self::StreamError => "stream_error",
            Self::ServerLost => "server_lost",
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

#[cfg(not(target_os = "linux"))]
fn platform_availability() -> Result<(), CaptureUnavailable> {
    Err(CaptureUnavailable::UnsupportedPlatform)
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
}

impl Shared {
    // Only a platform capture or the test hook can fail; some targets have neither.
    #[cfg_attr(
        not(any(target_os = "linux", test, feature = "test-backend")),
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
}

impl Framer {
    fn new(producer: EchoRefProducer, shared: Arc<Shared>) -> Self {
        Self {
            producer,
            shared,
            frame: [0.0; FRAME_SAMPLES],
            fill: 0,
        }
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
            }
            // A full ring drops the frame and counts it; that only weakens cancelling briefly.
            let _ = self.producer.push(&self.frame);
        }
    }

    /// Adds little-endian mono f32 `bytes`, as PipeWire delivers them.
    fn push_mono_le(&mut self, bytes: &[u8]) {
        for &sample in bytes.as_chunks::<4>().0 {
            self.push(f32::from_le_bytes(sample));
        }
    }

    /// Drops a started frame, so sound from before a gap is not glued to sound after it.
    #[cfg_attr(not(any(test, feature = "test-backend")), allow(dead_code))]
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
        let shared = Arc::new(Shared::default());
        let dropped = producer.dropped_counter();
        let framer = Box::new(Framer::new(producer, shared.clone()));
        let running = open_platform(framer, output)
            .map_err(|(framer, error)| (framer.into_producer(), error))?;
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
    #[cfg(not(target_os = "linux"))]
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
            CaptureError::Unavailable(CaptureUnavailable::UnsupportedPlatform),
            CaptureError::OpenFailed,
            CaptureError::StreamError,
            CaptureError::ServerLost,
        ] {
            assert!(
                error
                    .code()
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_')
            );
        }
    }
}
