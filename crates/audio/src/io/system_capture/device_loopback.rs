//! The system capture on Windows and macOS: a loopback of the output device Mumcord plays to
//! (specs/20, section 6.3), opened through cpal as an input stream on that output device.
//!
//! - Windows: cpal opens the device in WASAPI loopback mode, the classic device loopback that
//!   delivers the device's complete mix, Mumcord's own playback included (FR-20.5). Every
//!   Windows version Mumcord supports has it; no prompt, no indicator.
//! - macOS 14.2 and newer: cpal creates a Core Audio tap of all processes on the device and a
//!   private aggregate device around it. macOS asks once for "System Audio Recording Only"; a
//!   tap that is not allowed delivers pure silence, which [`Framer::hold_until_signal`] keeps
//!   out of the canceller.
//!
//! The stream runs at the device's own format, since a loopback cannot ask for another. cpal's
//! callback only mixes down to mono into a lock-free ring (no allocation, locks, I/O or logging);
//! this module's thread converts to 48 kHz with the resampler the microphone uses, cuts 10 ms
//! frames and hands them to the echo reference ring (FR-20.7).
//!
//! Following the device (FR-20.6): without a chosen device the thread looks twice a second
//! whether the system default changed and reopens on the new one; a stream that breaks (the
//! device was unplugged) is reopened too, within the limits of [`Reopen`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{BufferSize, Device, StreamConfig};
use mumcord_codec::dsp::EchoRefProducer;
use mumcord_codec::{FRAME_SAMPLES, Frame};

use super::reopen::{PAUSE, Reopen};
use super::{CaptureError, Framer, Lost, Running, Shared};
use crate::io::Direction;
use crate::io::cpal_backend::{CpalBackend, build_input};
use crate::io::frames::{CaptureEndpoint, FrameSource};
use crate::io::ring::{self, Counters};

/// How long opening the first stream may take.
const START_TIMEOUT: Duration = Duration::from_secs(5);
/// How often the thread moves captured sound on. The ring between the callback and this thread
/// holds 100 ms, and the echo reference ring 200 ms, so 10 ms leaves ample headroom.
const POLL: Duration = Duration::from_millis(10);
/// How often the system default output device is compared with the tapped one.
const DEFAULT_CHECK: Duration = Duration::from_millis(500);
/// How long [`request_permission`] keeps its tap open: long enough for macOS to notice the
/// capture and ask.
#[cfg(target_os = "macos")]
const PERMISSION_TAP: Duration = Duration::from_secs(1);

/// The macOS version as `(major, minor)`.
#[cfg(target_os = "macos")]
pub(super) fn os_version() -> (i64, i64) {
    let version = objc2_foundation::NSProcessInfo::processInfo().operatingSystemVersion();
    (
        i64::try_from(version.majorVersion).unwrap_or(0),
        i64::try_from(version.minorVersion).unwrap_or(0),
    )
}

/// Opens a short tap on the default output device, only so macOS asks for the permission now.
/// What it captures goes into a ring nobody reads and is gone with it.
#[cfg(target_os = "macos")]
pub(super) fn request_permission() {
    let spawned = std::thread::Builder::new()
        .name("mumcord-echo-ref-permission".into())
        .spawn(|| {
            let backend = CpalBackend::new();
            let (updates, _source) = mpsc::channel();
            match open_stream(&backend, None, &updates) {
                Ok(stream) => {
                    std::thread::sleep(PERMISSION_TAP);
                    drop(stream);
                }
                Err(error) => tracing::warn!(
                    reason = error.code(),
                    "system echo reference: asking for the permission failed"
                ),
            }
        });
    if let Err(error) = spawned {
        tracing::warn!("system echo reference: no thread to ask for the permission: {error}");
    }
}

struct LoopbackCapture {
    quit: Sender<()>,
    thread: JoinHandle<Option<EchoRefProducer>>,
}

impl Running for LoopbackCapture {
    fn close(self: Box<Self>) -> Option<EchoRefProducer> {
        // The thread may already have ended after a failure; joining still returns the ring end.
        let _ = self.quit.send(());
        self.thread.join().ok().flatten()
    }
}

pub(super) fn open(
    mut framer: Box<Framer>,
    output: Option<&str>,
) -> Result<Box<dyn Running>, (Box<Framer>, CaptureError)> {
    if cfg!(target_os = "macos") {
        framer.hold_until_signal();
    }
    let target = output.map(str::to_owned);
    let (quit, quit_rx) = mpsc::channel();
    let (ready, ready_rx) = mpsc::sync_channel(1);
    // The framer follows the thread through a channel, so a failed spawn does not lose it.
    let (hand_over, handed) = mpsc::sync_channel::<Box<Framer>>(1);
    let spawned = std::thread::Builder::new()
        .name("mumcord-echo-ref".into())
        .spawn(move || {
            let mut framer = handed.recv().ok()?;
            let shared = framer.shared.clone();
            if let Err(error) = run(&mut framer, target.as_deref(), &quit_rx, &ready) {
                // After `ready` reported success this tells the owner the capture has ended.
                shared.fail(error);
                let _ = ready.send(Err(error));
            }
            Some(framer.into_producer())
        });
    let Ok(thread) = spawned else {
        return Err((framer, CaptureError::OpenFailed));
    };
    if let Err(mpsc::SendError(framer)) = hand_over.send(framer) {
        return Err((framer, CaptureError::OpenFailed));
    }
    let capture = Box::new(LoopbackCapture { quit, thread });
    let started = ready_rx
        .recv_timeout(START_TIMEOUT)
        .unwrap_or(Err(CaptureError::OpenFailed));
    match started {
        Ok(()) => Ok(capture),
        Err(error) => match capture.close() {
            Some(producer) => Err((
                Box::new(Framer::new(producer, Arc::new(Shared::default()))),
                error,
            )),
            // The thread panicked and the ring end is lost; reported as a capture that runs
            // but has failed, like on Linux.
            None => Ok(Box::new(Lost)),
        },
    }
}

/// An open loopback stream. Dropping it stops the capture.
struct Loopback {
    _stream: cpal::Stream,
    /// Set by cpal's error callback; the stream delivers nothing from then on.
    failed: Arc<AtomicBool>,
    /// The tapped device, to tell whether the system default moved away from it.
    device_id: String,
}

/// The capture thread: opens the stream, reports `ready` and moves sound on until told to quit
/// or the device cannot be opened again.
fn run(
    framer: &mut Framer,
    target: Option<&str>,
    quit: &Receiver<()>,
    ready: &SyncSender<Result<(), CaptureError>>,
) -> Result<(), CaptureError> {
    let backend = CpalBackend::new();
    let (updates, endpoints) = mpsc::channel();
    let mut source = FrameSource::new(endpoints, Arc::new(Counters::default()));
    let mut stream = Some(open_stream(&backend, target, &updates)?);
    // The receiver is gone when the start timed out; the owner then closes this capture.
    let _ = ready.send(Ok(()));

    let mut frame: Frame = [0.0; FRAME_SAMPLES];
    let mut reopen = Reopen::default();
    let mut retry_at = Instant::now();
    let mut next_check = Instant::now() + DEFAULT_CHECK;
    loop {
        while source.read_frame(&mut frame) {
            framer.push_frame(&frame);
        }
        match quit.recv_timeout(POLL) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Err(RecvTimeoutError::Timeout) => {}
        }
        let now = Instant::now();
        let moved = target.is_none() && now >= next_check && {
            next_check = now + DEFAULT_CHECK;
            stream
                .as_ref()
                .is_some_and(|open| default_id(&backend).is_some_and(|id| id != open.device_id))
        };
        if moved
            || stream
                .as_ref()
                .is_some_and(|open| open.failed.load(Ordering::Relaxed))
        {
            stream = None;
            framer.reset();
            retry_at = now;
        }
        if stream.is_none() && now >= retry_at {
            if !reopen.allow(now) {
                return Err(CaptureError::StreamError);
            }
            match open_stream(&backend, target, &updates) {
                Ok(open) => stream = Some(open),
                Err(CaptureError::DeviceRecords) => return Err(CaptureError::DeviceRecords),
                Err(_) => retry_at = now + PAUSE,
            }
        }
    }
}

/// The id of the system default output device right now.
fn default_id(backend: &CpalBackend) -> Option<String> {
    let device = backend.default_device(Direction::Output)?;
    device.id().ok().map(|id| id.to_string())
}

/// The device to tap: the chosen one, or the one that is the system default right now. The
/// default is looked up by its id so the stream stays on that device (some hosts hand out a
/// default that follows on its own, which a loopback cannot).
fn resolve(backend: &CpalBackend, target: Option<&str>) -> Result<(Device, String), CaptureError> {
    let id = match target {
        Some(id) => id.to_owned(),
        None => default_id(backend).ok_or(CaptureError::OpenFailed)?,
    };
    let device = backend
        .device(Direction::Output, Some(&id))
        .map_err(|_| CaptureError::OpenFailed)?;
    Ok((device, id))
}

fn open_stream(
    backend: &CpalBackend,
    target: Option<&str>,
    updates: &Sender<CaptureEndpoint>,
) -> Result<Loopback, CaptureError> {
    let (device, device_id) = resolve(backend, target)?;
    // cpal records a macOS device that has inputs of its own (a headset as one device) from
    // those inputs instead of tapping it. That would make the user's own voice the reference.
    if cfg!(target_os = "macos") && device.supports_input() {
        return Err(CaptureError::DeviceRecords);
    }
    // A loopback runs at the format the device plays, never at one of its own.
    let supported = device
        .default_output_config()
        .map_err(|_| CaptureError::OpenFailed)?;
    let config = StreamConfig {
        channels: supported.channels(),
        sample_rate: supported.sample_rate(),
        buffer_size: BufferSize::Default,
    };
    let (producer, consumer) = ring::ring(config.sample_rate);
    let failed = Arc::new(AtomicBool::new(false));
    let stream = build_input(
        &device,
        &supported,
        config,
        producer,
        Arc::new(Counters::default()),
        failed.clone(),
    )
    .map_err(|_| CaptureError::OpenFailed)?;
    stream.play().map_err(|_| CaptureError::OpenFailed)?;
    let endpoint =
        CaptureEndpoint::new(consumer, config.sample_rate).map_err(|_| CaptureError::OpenFailed)?;
    updates
        .send(endpoint)
        .map_err(|_| CaptureError::OpenFailed)?;
    Ok(Loopback {
        _stream: stream,
        failed,
        device_id,
    })
}
