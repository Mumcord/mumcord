//! Voice wiring: audio devices, the send path (capture → DSP → Opus → voice transport), the
//! receive path (voice transport → playback mixer), talk indicators, the mic level meter and
//! the microphone test.
//!
//! Threads:
//! - `mumcord-capture` (one per connection) runs the DSP chain and the encoder. It is not a
//!   device callback (those live in `mumcord_audio::io`), so allocation there is accepted.
//! - The playback thread belongs to [`Playback`]; it gets the echo-cancellation tap.
//! - Incoming packets are pushed by the session task, the single producer for UDP and TCP.
//! - Talk indicators and the level meter are polled by small async tasks.

#[cfg(test)]
mod engine_tests;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mumcord_codec::recording::RecordTap;

use bytes::Bytes;
use mumble_client_protocol::{OutgoingAudio, VoiceTransport};
use mumcord_audio::codec::{
    CodecError, MAX_PACKET_BYTES, MAX_VOICE_PAYLOAD_BYTES, OpusEncoder, PacketDuration,
};
use mumcord_audio::dsp::{DspChain, DspControls, EchoRefConsumer, Gate, MicTest, echo_reference};
use mumcord_audio::io::{
    AudioIo, BackendKind, DeviceEvent, DeviceInfo, Direction, FrameSink, FrameSource, IoError,
    IoStats,
};
use mumcord_audio::mixer::share::ShareGain;
use mumcord_audio::mixer::{
    FrameTime, PacketSender, Playback, PlaybackConfig, PlaybackSink, PlaybackStats,
};
use mumcord_audio::rt::RtGuard;
/// For the app to call once its web view exists; the engine itself has no foreign threads.
#[cfg(target_os = "linux")]
pub use mumcord_audio::rt::guard_foreign_threads;
use mumcord_audio::{FRAME_SAMPLES, Frame, SAMPLE_RATE};
use tokio::runtime::Handle as Runtime;
use tokio::task::JoinHandle as TaskHandle;

use crate::audio_rating::HealthHistory;
use crate::echo_reference::{EchoReferenceShared, EchoReferenceSupervisor, OutputRoute};
#[cfg(feature = "positional")]
use crate::positional::PositionalShared;
use crate::screen_share::sound::ShareSoundHub;
use crate::session::EchoCancellationMode;
use crate::session::batch::TalkBatch;
use crate::session::{
    AudioDeviceList, AudioDeviceView, EngineError, EngineEvent, EngineResult, Events,
};

/// Interval of `MicLevel` events (about 20 per second).
// The encoder caps every packet at the audio crate's budget; it must be the one the protocol
// crate derives from Mumble's voice packet limit, or packets would be dropped (issue #7).
const _: () = assert!(MAX_VOICE_PAYLOAD_BYTES == mumble_client_protocol::MAX_VOICE_PAYLOAD);

/// Room for tap changes queued for the capture thread (start, stop, a restart in between).
const MIC_RECORD_HANDOFF: usize = 4;
/// Source key of the own microphone on the recording timeline; never a server session.
pub(crate) const MIC_RECORD_SESSION: u32 = u32::MAX;

const METER_INTERVAL: Duration = Duration::from_millis(50);
/// Shortest time between two notices that noise suppression fell back. Under lasting load it
/// falls back again every half minute, and the user needs to hear that once, not every time.
const FALLBACK_NOTICE_PAUSE: Duration = Duration::from_secs(600);
/// How often a running call writes its audio processing times to the log; the smoke test's
/// performance budget reads them from there (scripts/smoke/budgets.env).
const PROCESSING_LOG_INTERVAL: Duration = Duration::from_secs(60);
/// Poll interval of talk indicators; well inside the 200 ms of AC-1.7.
const TALK_POLL: Duration = Duration::from_millis(20);
/// Longest mic-test recording (B8: record, then play back).
pub const MIC_TEST_MAX: Duration = Duration::from_secs(5);
/// How long the hang-up player outlives its sound: covers the mixer's and the device's queues.
const TAIL_MARGIN: Duration = Duration::from_millis(250);
/// Initial encoder bitrate until the bitrate controller reports a target.
const START_BITRATE_BPS: u32 = 72_000;
/// Slack on top of one device delivery before a capture frame counts as late: a frame read with
/// more than one delivery plus this still queued means the capture thread fell behind.
const CAPTURE_LATE_SLACK: usize = FRAME_SAMPLES;
/// Longest stretch the capture thread works through a backlog without sleeping. At real-time
/// priority Linux counts such a stretch toward `RLIMIT_RTTIME` and demotes the thread past it
/// (issue #139); a 1 ms nap resets the count and still lets it catch up.
const CAPTURE_BURST: Duration = Duration::from_millis(20);

/// Maps a peak level in dBFS to the 0–1 meter scale (−60 dBFS and below read as 0).
pub fn meter_level(peak_dbfs: f32) -> f32 {
    ((peak_dbfs + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// Playback sink shared between voice sessions and the mic test: [`Playback`] owns its sink by
/// value, so the device sink lives in this slot and is lent out. The lock is only contended
/// while switching between voice and mic test, never by a device callback.
#[derive(Clone)]
struct SharedSink {
    sink: Arc<Mutex<Option<FrameSink>>>,
    /// Master volume as `f32` bits (1.0 = unchanged); read by the playback thread, set by the UI.
    volume: Arc<AtomicU32>,
}

impl SharedSink {
    fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }

    fn with<R>(&self, f: impl FnOnce(&mut Option<FrameSink>) -> R) -> R {
        f(&mut self.sink.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl PlaybackSink for SharedSink {
    fn write_frame(&mut self, frame: &Frame) -> bool {
        let volume = self.volume();
        let scaled = frame.map(|sample| sample * volume);
        let frame = if volume == 1.0 { frame } else { &scaled };
        self.with(|sink| sink.as_mut().is_some_and(|s| s.write_frame(frame)))
    }

    fn write_stereo(&mut self, left: &Frame, right: &Frame) -> bool {
        let volume = self.volume();
        let (scaled_left, scaled_right) = (
            left.map(|sample| sample * volume),
            right.map(|sample| sample * volume),
        );
        let (left, right) = if volume == 1.0 {
            (left, right)
        } else {
            (&scaled_left, &scaled_right)
        };
        self.with(|sink| sink.as_mut().is_some_and(|s| s.write_stereo(left, right)))
    }

    fn queued_samples(&mut self) -> usize {
        self.with(|sink| sink.as_mut().map_or(0, FrameSink::queued_samples))
    }

    fn device_period_samples(&mut self) -> usize {
        self.with(|sink| sink.as_mut().map_or(0, FrameSink::device_period_samples))
    }
}

/// Running audio devices; started on first use and kept for the app's lifetime.
pub(crate) struct Audio {
    io: Arc<AudioIo>,
    /// `None` while lent to a voice pipeline or the mic test.
    source: Option<FrameSource>,
    sink: SharedSink,
    /// Which output device plays, for the capture of the system echo reference.
    route: Arc<OutputRoute>,
    /// Who cancels echo on this backend: the system does where the app supplies the audio.
    echo: EchoCancellationMode,
}

impl Audio {
    pub fn start(
        backend: Result<BackendKind, IoError>,
        input: Option<String>,
        output: Option<String>,
        events: Events,
    ) -> EngineResult<Self> {
        let echo = match backend {
            Ok(BackendKind::External(_)) => EchoCancellationMode::System,
            _ => EchoCancellationMode::Engine,
        };
        let route = Arc::new(OutputRoute::new(output.clone()));
        let handles = backend
            .and_then(|kind| AudioIo::start_with(kind, input, output))
            .map_err(|e| EngineError::internal(format!("audio: {e}")))?;
        let io = Arc::new(handles.io);
        let weak = Arc::downgrade(&io);
        let device_events = handles.events;
        std::thread::Builder::new()
            .name("mumcord-devices".into())
            .spawn({
                let route = route.clone();
                move || forward_device_events(&device_events, &weak, &events, &route)
            })
            .map_err(|e| EngineError::internal(format!("device thread: {e}")))?;
        Ok(Self {
            io,
            source: Some(handles.source),
            sink: SharedSink {
                sink: Arc::new(Mutex::new(Some(handles.sink))),
                volume: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            },
            route,
            echo,
        })
    }

    pub fn devices(&self) -> EngineResult<AudioDeviceList> {
        device_list(&self.io)
    }

    pub fn set_devices(&self, input: Option<String>, output: Option<String>) -> EngineResult<()> {
        let err = |e| EngineError::internal(format!("audio: {e}"));
        self.io.set_input_device(input).map_err(err)?;
        self.route.set_chosen(output.clone());
        self.io.set_output_device(output).map_err(err)
    }

    /// Smallest safe device buffers in low-latency mode (issue #156); reopens the streams.
    pub fn set_low_latency(&self, on: bool) {
        if let Err(e) = self.io.set_low_latency(on) {
            tracing::warn!(error = %e, "switching the device buffers failed");
        }
    }

    /// Master volume of everything played, in percent (100 = unchanged).
    pub fn set_output_volume_percent(&self, percent: u16) {
        self.sink
            .volume
            .store((f32::from(percent) / 100.0).to_bits(), Ordering::Relaxed);
    }

    pub fn io(&self) -> &AudioIo {
        &self.io
    }

    /// Lends source and sink to a mic test.
    pub fn take_devices(&mut self) -> Option<(FrameSource, FrameSink)> {
        let source = self.source.take()?;
        match self.sink.with(Option::take) {
            Some(sink) => Some((source, sink)),
            None => {
                self.source = Some(source);
                None
            }
        }
    }

    pub fn return_devices(&mut self, source: FrameSource, sink: FrameSink) {
        self.source = Some(source);
        self.sink.with(|slot| *slot = Some(sink));
    }

    /// Plays `samples` independent of any voice pipeline (the hang-up sound, QA.19): a
    /// short-lived mixer feeds the shared sink and, together with the devices, lives until the
    /// sound is through, even if this `Audio` is released right after. Call it once the voice
    /// pipeline has stopped, so only one mixer writes to the sink. Never blocks. Returns whether
    /// playback started; a failure is logged.
    pub fn play_tail(&self, rt: &Runtime, samples: &[f32]) -> bool {
        let (playback, ports) = match Playback::start(self.sink.clone(), PlaybackConfig::default())
        {
            Ok(started) => started,
            Err(e) => {
                tracing::warn!(error = %e, "closing sound: starting playback failed");
                return false;
            }
        };
        let mut mix_in = ports.mix_in;
        if samples.iter().any(|&s| mix_in.push(s).is_err()) {
            tracing::debug!("closing sound cut short: mixer input is full");
        }
        let io = self.io.clone();
        let linger =
            Duration::from_secs_f64(samples.len() as f64 / f64::from(SAMPLE_RATE)) + TAIL_MARGIN;
        rt.spawn(async move {
            tokio::time::sleep(linger).await;
            drop((playback, mix_in, io));
        });
        true
    }
}

fn device_list(io: &AudioIo) -> EngineResult<AudioDeviceList> {
    device_list_with(|direction| io.devices(direction))
}

/// The device list while no audio runs, without opening any stream.
pub fn idle_device_list(backend: Result<BackendKind, IoError>) -> EngineResult<AudioDeviceList> {
    let kind = backend.map_err(|e| EngineError::internal(format!("audio devices: {e}")))?;
    device_list_with(|direction| AudioIo::list_devices_with(kind.clone(), direction))
}

fn device_list_with(
    devices: impl Fn(Direction) -> Result<Vec<DeviceInfo>, IoError>,
) -> EngineResult<AudioDeviceList> {
    let list = |direction| {
        devices(direction)
            .map(|devices| devices.into_iter().map(device_view).collect())
            .map_err(|e| EngineError::internal(format!("audio devices: {e}")))
    };
    Ok(AudioDeviceList {
        inputs: list(Direction::Input)?,
        outputs: list(Direction::Output)?,
    })
}

fn device_view(d: DeviceInfo) -> AudioDeviceView {
    AudioDeviceView {
        id: d.id,
        name: d.name,
        is_default: d.is_default,
    }
}

fn forward_device_events(
    rx: &std::sync::mpsc::Receiver<DeviceEvent>,
    io: &Weak<AudioIo>,
    events: &Events,
    route: &OutputRoute,
) {
    // Whether each direction is already known to run on the fallback, so the notice is sent once.
    let (mut input_fallback, mut output_fallback) = (false, false);
    while let Ok(event) = rx.recv() {
        match event {
            DeviceEvent::DevicesChanged => {
                let Some(io) = io.upgrade() else { return };
                match device_list(&io) {
                    Ok(list) => events.emit(EngineEvent::AudioDevicesChanged(list)),
                    Err(e) => tracing::warn!(error = %e, "listing audio devices failed"),
                }
            }
            DeviceEvent::Active {
                direction,
                fallback,
                ..
            } => {
                tracing::info!(?direction, fallback, "audio stream active");
                let input = direction == Direction::Input;
                if !input {
                    route.set_fallback(fallback);
                }
                let known = if input {
                    &mut input_fallback
                } else {
                    &mut output_fallback
                };
                if fallback && !*known {
                    events.emit(EngineEvent::AudioDeviceFallback { input });
                }
                *known = fallback;
            }
            // The reason can name a device; device names stay out of logs.
            DeviceEvent::Unavailable { direction, .. } => {
                tracing::warn!(?direction, "no audio device available");
            }
        }
    }
}

/// Send/receive switches shared with the capture thread and the session task.
#[derive(Debug)]
pub(crate) struct VoiceShared {
    pub muted: AtomicBool,
    pub deaf: AtomicBool,
    pub bitrate_bps: AtomicU32,
    pub loss_percent: AtomicU32,
    /// Highest bitrate the bitrate slider can reach (FR-2.64); 0 while no voice server is known.
    pub bitrate_max_bps: AtomicU32,
    /// Voice packets handed to the transport / received, for the connection info.
    pub packets_sent: AtomicU64,
    pub packets_received: AtomicU64,
    /// Time the capture thread needs per 10 ms frame (DSP chain and Opus encoder).
    pub capture_time: FrameTime,
    /// Frames the capture thread read with more than one device delivery plus
    /// [`CAPTURE_LATE_SLACK`] still queued while sending (a backlog while the gate is closed delays nothing anyone hears).
    pub capture_late_frames: AtomicU64,
    /// Voice threads (capture, playback) running with real-time scheduling.
    pub realtime_threads: AtomicU32,
    /// Listener pose and own position for positional audio.
    #[cfg(feature = "positional")]
    pub positional: Arc<PositionalShared>,
    /// Where watched screen shares' sound goes while the pipeline runs (FR-2.42).
    pub share_sound: ShareSoundHub,
    /// Level of watched screen shares' sound, kept across pipelines (auto-ducking, FR-2.76).
    pub share_gain: Arc<ShareGain>,
    /// Level auto-lowered listened channels drop to, kept across pipelines (FR-17.24).
    pub listen_duck: Arc<ShareGain>,
    /// How the capture of the system echo reference is doing (specs/20).
    pub echo_reference: Arc<EchoReferenceShared>,
    /// The Mumble plugins with "Audio access" (spec 19, phase C), for the voice threads.
    #[cfg(feature = "mumble-plugins")]
    pub plugin_audio: Arc<mumcord_mumble_plugins::audio::AudioHub>,
}

impl VoiceShared {
    /// A new connection starts with the start bitrate and fresh counters.
    pub fn reset_link(&self) {
        self.bitrate_bps.store(START_BITRATE_BPS, Ordering::Relaxed);
        self.loss_percent.store(0, Ordering::Relaxed);
        self.bitrate_max_bps.store(0, Ordering::Relaxed);
        self.packets_sent.store(0, Ordering::Relaxed);
        self.packets_received.store(0, Ordering::Relaxed);
        self.capture_time.reset();
        self.capture_late_frames.store(0, Ordering::Relaxed);
    }
}

impl Default for VoiceShared {
    fn default() -> Self {
        Self {
            muted: AtomicBool::new(false),
            deaf: AtomicBool::new(false),
            bitrate_bps: AtomicU32::new(START_BITRATE_BPS),
            loss_percent: AtomicU32::new(0),
            bitrate_max_bps: AtomicU32::new(0),
            packets_sent: AtomicU64::new(0),
            packets_received: AtomicU64::new(0),
            capture_time: FrameTime::default(),
            capture_late_frames: AtomicU64::new(0),
            realtime_threads: AtomicU32::new(0),
            #[cfg(feature = "positional")]
            positional: Arc::default(),
            share_sound: ShareSoundHub::default(),
            share_gain: Arc::default(),
            listen_duck: Arc::default(),
            echo_reference: Arc::default(),
            #[cfg(feature = "mumble-plugins")]
            plugin_audio: Arc::default(),
        }
    }
}

/// Which consumers want `MicLevel` events.
#[derive(Debug, Default)]
pub(crate) struct Meter {
    pub voice: AtomicBool,
    pub test: AtomicBool,
}

pub(crate) fn spawn_meter(
    rt: &Runtime,
    controls: Arc<DspControls>,
    meter: Arc<Meter>,
    events: Events,
) -> TaskHandle<()> {
    rt.spawn(async move {
        let mut tick = tokio::time::interval(METER_INTERVAL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut fallbacks = controls.suppression_fallbacks();
        let mut noticed: Option<tokio::time::Instant> = None;
        loop {
            tick.tick().await;
            // Reported here because the processing thread must not log.
            let now = controls.suppression_fallbacks();
            if now != fallbacks {
                fallbacks = now;
                tracing::warn!(
                    backend = ?controls.noise_backend(),
                    "noise suppression cannot keep up with the microphone; using the standard model for now"
                );
                if noticed.is_none_or(|at| at.elapsed() >= FALLBACK_NOTICE_PAUSE) {
                    noticed = Some(tokio::time::Instant::now());
                    events.emit(EngineEvent::NoiseSuppressionFallback);
                }
            }
            if meter.voice.load(Ordering::Relaxed) || meter.test.load(Ordering::Relaxed) {
                let level = meter_level(controls.level().peak_dbfs);
                events.emit(EngineEvent::MicLevel(level));
            }
        }
    })
}

/// Passes on from the playback thread whether others are heard; nobody is once playback ended.
struct OthersHeard(Arc<DspControls>);

impl OthersHeard {
    fn set(&self, heard: bool) {
        self.0.set_others_heard(heard);
    }
}

impl Drop for OthersHeard {
    fn drop(&mut self) {
        self.set(false);
    }
}

/// Reports changes of "Paused while others talk" (FR-5.169), and its end when voice ends.
struct PausedNotice {
    events: Events,
    shown: bool,
}

impl PausedNotice {
    fn set(&mut self, paused: bool) {
        if paused != self.shown {
            self.shown = paused;
            self.events.emit(EngineEvent::HalfDuplexPaused(paused));
        }
    }
}

impl Drop for PausedNotice {
    fn drop(&mut self) {
        self.set(false);
    }
}

/// The per-connection audio pipeline.
pub(crate) struct VoicePipeline {
    playback: Playback,
    stop: Arc<AtomicBool>,
    capture: Option<JoinHandle<FrameSource>>,
    /// Keeps the capture of the system echo reference running; `None` if its thread did not
    /// start, which only leaves the playback reference.
    _echo_reference: Option<EchoReferenceSupervisor>,
    talk_task: TaskHandle<()>,
    sounds: Arc<crate::sounds::SoundHub>,
    shared: Arc<VoiceShared>,
    /// Device counters when the pipeline started; the connection info shows what happened since.
    io_base: IoStats,
    health: HealthHistory,
    /// When the processing times were last written to the log ([`Self::processing_log_due`]).
    processing_logged: Instant,
    /// Low-latency mode of the playback side, as last sent to the mixer thread.
    low_latency: bool,
    queue_target_ms: u32,
    /// Hands recording taps to the capture thread.
    mic_record: rtrb::Producer<Option<RecordTap>>,
}

impl VoicePipeline {
    /// Starts capture and playback on the devices of `audio`; returns the packet input of the
    /// mixer for the session task.
    pub fn start(
        rt: &Runtime,
        audio: &mut Audio,
        controls: Arc<DspControls>,
        transport: Arc<VoiceTransport>,
        shared: Arc<VoiceShared>,
        events: Events,
        own_session: u32,
    ) -> EngineResult<(Self, PacketSender)> {
        let source = audio
            .source
            .take()
            .ok_or_else(|| EngineError::internal("microphone is in use by the mic test"))?;
        let io_base = audio.io().stats();
        shared.realtime_threads.store(0, Ordering::Relaxed);
        let (mut echo_producer, echo_consumer) = echo_reference();
        // The second reference: what the whole output device plays (specs/20). Its ring exists
        // for every pipeline; whether a capture feeds it is the supervisor's business.
        let (system_producer, system_consumer) = echo_reference();
        let others_heard = OthersHeard(controls.clone());
        let config = PlaybackConfig {
            voice_heard_tap: Some(Box::new(move |heard| others_heard.set(heard))),
            far_end_tap: Some(Box::new(move |frame: &Frame| {
                // A full reference queue only degrades echo cancellation briefly.
                let _ = echo_producer.push(frame);
            })),
            #[cfg(feature = "positional")]
            listener: Some(shared.positional.listener.clone()),
            #[cfg(not(feature = "positional"))]
            listener: None,
            share_gain: shared.share_gain.clone(),
            listen_duck: shared.listen_duck.clone(),
            on_thread_start: Some({
                let shared = shared.clone();
                Box::new(move || Box::new(realtime("playback", &shared)))
            }),
            #[cfg(feature = "mumble-plugins")]
            mix_hook: Some(Box::new(PluginMix(shared.plugin_audio.mix_tap()))),
            ..PlaybackConfig::default()
        };
        let (mut playback, ports) = match Playback::start(audio.sink.clone(), config) {
            Ok(started) => started,
            Err(e) => {
                audio.source = Some(source);
                return Err(EngineError::internal(format!("playback: {e}")));
            }
        };
        // A fresh command queue has room; a refusal would only mean normal buffering.
        let low_latency = controls.low_latency() && playback.set_low_latency(true);

        let stop = Arc::new(AtomicBool::new(false));
        // Hands the microphone's recording tap to the capture thread without a lock.
        let (mic_record, mic_record_rx) = rtrb::RingBuffer::new(MIC_RECORD_HANDOFF);
        let capture = {
            let stop = stop.clone();
            let controls = controls.clone();
            let shared = shared.clone();
            std::thread::Builder::new()
                .name("mumcord-capture".into())
                .spawn(move || {
                    let references = (echo_consumer, system_consumer);
                    let io = CaptureIo {
                        references,
                        transport: &transport,
                        record: mic_record_rx,
                    };
                    capture_loop(source, controls, io, &shared, &stop)
                })
                .map_err(|e| EngineError::internal(format!("capture thread: {e}")))?
        };
        let echo_reference = EchoReferenceSupervisor::start(
            system_producer,
            controls.clone(),
            audio.route.clone(),
            shared.echo_reference.clone(),
            audio.echo,
            events.clone(),
        )
        .map_err(|e| tracing::error!(error = %e, "echo reference control thread not started"))
        .ok();

        // Notification sounds (B26) go through the mixer's mix-in port while this pipeline lives.
        let sounds = events.sounds().clone();
        let _ = playback.set_mix_in_gain(crate::sounds::SOUND_GAIN);
        let mut mix_in = ports.mix_in;
        sounds.attach(Box::new(move |samples| {
            if mix_in.slots() < samples.len() {
                return false;
            }
            samples.iter().for_each(|&s| {
                let _ = mix_in.push(s);
            });
            true
        }));

        shared.share_sound.attach(ports.shares);
        let pipeline_shared = shared.clone();

        let mut talk_events = ports.talk_events;
        let talk_task = rt.spawn(async move {
            // Rate-limited per person so busy channels do not flood the UI (FR-2.23).
            let mut batch = TalkBatch::default();
            let mut paused = PausedNotice {
                events: events.clone(),
                shown: false,
            };
            let mut tick = tokio::time::interval(TALK_POLL);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                let now = tick.tick().await;
                while let Ok(e) = talk_events.pop() {
                    batch.set(e.session, e.talking, now);
                }
                // The audio host narrows the process-wide real-time budget whenever it starts a
                // device stream; widened again here because this task is not a real-time thread.
                mumcord_audio::rt::keep_overrun_headroom();
                #[cfg(target_os = "linux")]
                crate::crash::report_overrun();
                let demoted = mumcord_audio::rt::take_demotions();
                if demoted > 0 {
                    // Logged here, not in the voice threads: they must not block on logging.
                    tracing::warn!(
                        demoted,
                        "a voice thread ran past its real-time budget; back at normal priority"
                    );
                    // Only the voice threads' start adds to the count, before any demotion.
                    let threads = shared.realtime_threads.load(Ordering::Relaxed);
                    shared
                        .realtime_threads
                        .store(threads.saturating_sub(demoted), Ordering::Relaxed);
                }
                let muted = shared.muted.load(Ordering::Relaxed);
                paused.set(controls.half_duplex_paused() && !muted);
                let talking = (controls.transmitting() || controls.voice_target() != 0) && !muted;
                batch.set(own_session, talking, now);
                for (session, talking) in batch.take_due(now) {
                    events.emit(EngineEvent::TalkStateChanged { session, talking });
                }
            }
        });

        Ok((
            Self {
                playback,
                stop,
                capture: Some(capture),
                _echo_reference: echo_reference,
                talk_task,
                sounds,
                shared: pipeline_shared,
                io_base,
                health: HealthHistory::new(Instant::now()),
                processing_logged: Instant::now(),
                low_latency,
                queue_target_ms: PlaybackConfig::default().target_queue_ms,
                mic_record,
            },
            ports.packets,
        ))
    }

    pub fn playback_stats(&self) -> PlaybackStats {
        self.playback.stats()
    }

    /// Worst mixing time of one frame since the previous call, in µs.
    pub fn take_recent_mix_max_us(&self) -> u64 {
        self.playback.take_recent_mix_max_us()
    }

    /// History of the health counters behind the audio rating.
    pub fn health(&self) -> &HealthHistory {
        &self.health
    }

    pub fn health_mut(&mut self) -> &mut HealthHistory {
        &mut self.health
    }

    /// Whether the processing times are due for the log again: once every
    /// [`PROCESSING_LOG_INTERVAL`], so a long call leaves a trail without flooding the log.
    pub fn processing_log_due(&mut self, now: Instant) -> bool {
        if now.duration_since(self.processing_logged) < PROCESSING_LOG_INTERVAL {
            return false;
        }
        self.processing_logged = now;
        true
    }

    /// Device counters at the start of this pipeline.
    pub fn io_base(&self) -> IoStats {
        self.io_base
    }

    /// Switches the receive side to low-latency mode (issue #156) while it plays; the capture
    /// thread follows the shared controls on its own.
    pub fn set_low_latency(&mut self, on: bool) {
        if on == self.low_latency {
            return;
        }
        if self.playback.set_low_latency(on) {
            self.low_latency = on;
        } else {
            tracing::warn!("playback command queue full; low-latency mode not applied");
        }
    }

    /// Output queue target of the playback thread; only sends a command when it changes.
    pub fn set_queue_target_ms(&mut self, ms: u32) {
        if ms != self.queue_target_ms && self.playback.set_queue_target_ms(ms) {
            self.queue_target_ms = ms;
        }
    }

    /// Local volume (0–200 %) and mute of a person.
    pub fn apply_person(&mut self, session: u32, volume: u16, muted: bool) {
        let ok = self.playback.set_volume(session, f32::from(volume) / 100.0)
            && self.playback.set_muted(session, muted);
        if !ok {
            tracing::warn!(
                session,
                "playback command queue full; person setting not applied"
            );
        }
    }

    /// Marks a person as a bot: its sound does not pause the microphone in half duplex.
    pub fn apply_bot(&mut self, session: u32, bot: bool) {
        if !self.playback.set_bot(session, bot) {
            tracing::warn!(session, "playback command queue full; bot not marked");
        }
    }

    /// Gain for a person's voice that arrives only through channel listening (spec 17).
    /// Returns `false` if the command did not fit; the caller sends it again.
    /// With `lower` the voice also drops while the own channel talks (FR-17.24).
    pub fn apply_listen_gain(&mut self, session: u32, gain: f32, lower: bool) -> bool {
        self.playback.set_listen_gain(session, gain, lower)
    }

    /// Starts (`Some((voices, microphone))`) or stops (`None`) handing audio to a recording.
    /// Returns `false` if a command did not fit.
    pub fn set_record_taps(&mut self, taps: Option<(RecordTap, RecordTap)>) -> bool {
        let (voices, mic) = taps.map_or((None, None), |(v, m)| (Some(v), Some(m)));
        let voices_sent = self.playback.set_record_tap(voices);
        let mic_sent = self.mic_record.push(mic).is_ok();
        voices_sent && mic_sent
    }

    pub fn forget(&mut self, session: u32) {
        let _ = self.playback.forget_speaker(session);
    }

    /// Stops both threads and returns the microphone to `audio`.
    pub fn stop(mut self, audio: &mut Audio) {
        self.talk_task.abort();
        self.stop.store(true, Ordering::Relaxed);
        if let Some(capture) = self.capture.take() {
            match capture.join() {
                Ok(source) => audio.source = Some(source),
                Err(_) => tracing::error!("capture thread panicked; microphone lost until restart"),
            }
        }
        // Dropping `self` stops the playback thread; the sink stays in the shared slot.
    }
}

impl Drop for VoicePipeline {
    fn drop(&mut self) {
        self.talk_task.abort();
        self.stop.store(true, Ordering::Relaxed);
        self.sounds.detach();
        self.shared.share_sound.detach();
    }
}

/// What the capture thread exchanges with others besides the microphone.
struct CaptureIo<'a> {
    references: (EchoRefConsumer, EchoRefConsumer),
    transport: &'a VoiceTransport,
    record: rtrb::Consumer<Option<RecordTap>>,
}

fn capture_loop(
    mut source: FrameSource,
    controls: Arc<DspControls>,
    io: CaptureIo<'_>,
    shared: &VoiceShared,
    stop: &AtomicBool,
) -> FrameSource {
    let CaptureIo {
        references: (echo, system_echo),
        transport,
        record: mut record_handoff,
    } = io;
    let mut record: Option<RecordTap> = None;
    let mut bitrate = shared.bitrate_bps.load(Ordering::Relaxed);
    let mut loss = shared.loss_percent.load(Ordering::Relaxed);
    let mut encoders = match SendEncoders::new(bitrate as i32) {
        Ok(encoders) => encoders,
        Err(e) => {
            tracing::error!(error = %e, "creating the Opus encoder failed; not sending voice");
            return source;
        }
    };
    let mut music = false;
    // Mumble plugins with "Audio access" get the microphone after Mumcord's own processing
    // (spec 19, FR-19.51a); without one the frame passes untouched.
    #[cfg(feature = "mumble-plugins")]
    let mut plugins = shared.plugin_audio.input_tap();
    let mut chain = DspChain::new(controls.clone(), echo).with_system_reference(system_echo);
    let mut input: Frame = [0.0; FRAME_SAMPLES];
    let mut output: Frame = [0.0; FRAME_SAMPLES];
    let silence: Frame = [0.0; FRAME_SAMPLES];
    let mut packet = [0u8; MAX_PACKET_BYTES];
    let mut sending = false;
    // Voice target of the current transmission; a whisper (issue #67) keeps its target until
    // its terminator went out, so no audio meant for the target leaks into the channel.
    let mut burst_target = 0u8;
    let send = |len: usize, packet: &[u8], frames: u8, is_last: bool, target: u8| {
        let audio = OutgoingAudio::new(Bytes::copy_from_slice(&packet[..len]), frames, is_last)
            .to_target(target);
        #[cfg(feature = "positional")]
        let audio = audio.with_position(shared.positional.own_position());
        transport.send_audio(audio);
        shared.packets_sent.fetch_add(1, Ordering::Relaxed);
    };

    let _realtime = realtime("capture", shared);
    // Drop audio captured before this connection started.
    while source.read_frame(&mut input) {}
    let mut burst_start: Option<Instant> = None;
    while !stop.load(Ordering::Relaxed) {
        if !source.wait_frame(&mut input, Duration::from_millis(50)) {
            continue;
        }
        let queued = source.queued_samples();
        let period = source.device_period_samples();
        let started = Instant::now();
        let target = shared.bitrate_bps.load(Ordering::Relaxed);
        let target_loss = shared.loss_percent.load(Ordering::Relaxed);
        // Switches only between packets, so no collected audio is lost.
        if let Err(e) = encoders.switch(controls.low_latency(), target, target_loss, music) {
            tracing::warn!(error = %e, "switching the encoder for low-latency mode failed");
        }
        let encoder = encoders.active();
        if target != bitrate && encoder.set_bitrate(target as i32).is_ok() {
            bitrate = target;
        }
        // Low-latency mode is for music: it always uses the music tuning (issue #156).
        let want_music = controls.music_quality() || controls.low_latency();
        if want_music != music {
            match encoder.set_music(want_music) {
                Ok(()) => music = want_music,
                Err(e) => {
                    // Retrying every frame would flood the log; stay on the current tuning.
                    tracing::warn!(error = %e, "switching the encoder tuning failed");
                    music = want_music;
                }
            }
        }
        if target_loss != loss && encoder.set_packet_loss_percent(target_loss as i32).is_ok() {
            loss = target_loss;
        }

        let gate = chain.process(&input, &mut output);
        // A plugin returns the previous frame; its gate decision travels with it.
        #[cfg(feature = "mumble-plugins")]
        let gate = if plugins.process(&mut output, gate == Gate::Open) {
            Gate::Open
        } else {
            Gate::Closed
        };
        // Holding a whisper target transmits like push-to-talk, in either talk mode.
        let target = controls.voice_target();
        let open = (gate == Gate::Open || target != 0) && !shared.muted.load(Ordering::Relaxed);
        // A replaced tap is only released here: the writer still holds the queue, so no memory
        // is freed on this thread.
        while let Ok(tap) = record_handoff.pop() {
            record = tap;
        }
        // The own voice is recorded as the channel hears it: only while it is sent there, never
        // a whisper or shout (FR-26.9, FR-26.10).
        if open
            && target == 0
            && let Some(tap) = record.as_mut()
        {
            tap.push(MIC_RECORD_SESSION, Instant::now(), &output);
        }
        if capture_frame_late(queued, period, open || sending) {
            shared.capture_late_frames.fetch_add(1, Ordering::Relaxed);
        }
        let frames = encoders.frames_per_packet();
        let encoder = encoders.active();
        // End of transmission (or a switch to another target): pad with silence so the final
        // packet carries the terminator flag, as receivers use it to end the talking indicator
        // promptly.
        if sending && (!open || target != burst_target) {
            sending = false;
            let last = match encoder.push_frame(&silence, &mut packet) {
                Ok(Some(len)) => Some(len),
                _ => encoder.flush(&mut packet).ok().flatten(),
            };
            if let Some(len) = last {
                send(len, &packet, frames, true, burst_target);
            }
        }
        if open {
            if !sending {
                sending = true;
                burst_target = target;
            }
            if let Ok(Some(len)) = encoder.push_frame(&output, &mut packet) {
                send(len, &packet, frames, false, burst_target);
            }
        }
        shared.capture_time.record(started.elapsed());
        // With a full frame still queued, the next wait returns without sleeping.
        if queued < FRAME_SAMPLES {
            burst_start = None;
        } else if burst_start.get_or_insert(started).elapsed() > CAPTURE_BURST {
            std::thread::sleep(Duration::from_millis(1));
            burst_start = None;
        }
    }
    source
}

/// The Mumble plugins' view of every mixed frame (spec 19, FR-19.51a).
#[cfg(feature = "mumble-plugins")]
struct PluginMix(mumcord_mumble_plugins::audio::MixTap);

#[cfg(feature = "mumble-plugins")]
impl mumcord_audio::mixer::MixHook for PluginMix {
    fn begin(&mut self) {
        self.0.begin();
    }

    fn source(&mut self, slot: usize, session: u32, frame: &mut Frame) {
        self.0.source(slot, session, frame);
    }

    fn end(&mut self) {
        self.0.end();
    }

    fn output(&mut self, left: &mut Frame, right: &mut Frame) {
        self.0.output(left, right);
    }
}

// Every voice the mixer can hold fits into a batch of the sources lane.
#[cfg(feature = "mumble-plugins")]
const _: () = assert!(
    mumcord_audio::mixer::MAX_SPEAKERS <= mumcord_mumble_plugins::audio::MAX_SOURCES
        && FRAME_SAMPLES == mumcord_mumble_plugins::audio::FRAME_SAMPLES
);

/// The send encoders of both modes (issue #156): 20 ms VoIP packets normally, 10 ms
/// restricted-low-delay packets in low-latency mode. Both exist from the start because libopus
/// cannot switch an encoder into the low-delay application, and creating one allocates, which
/// the capture thread must not do.
struct SendEncoders {
    normal: OpusEncoder,
    low_delay: OpusEncoder,
    low_latency: bool,
}

impl SendEncoders {
    fn new(bitrate_bps: i32) -> Result<Self, CodecError> {
        Ok(Self {
            normal: OpusEncoder::new(bitrate_bps, PacketDuration::Ms20)?,
            low_delay: OpusEncoder::new_low_delay(bitrate_bps, PacketDuration::Ms10)?,
            low_latency: false,
        })
    }

    fn active(&mut self) -> &mut OpusEncoder {
        if self.low_latency {
            &mut self.low_delay
        } else {
            &mut self.normal
        }
    }

    fn frames_per_packet(&self) -> u8 {
        let encoder = if self.low_latency {
            &self.low_delay
        } else {
            &self.normal
        };
        encoder.packet_duration().frames() as u8
    }

    /// Moves to the encoder of `low_latency` at a packet boundary and hands it the current
    /// bitrate, loss hint and tuning. Does nothing while a packet is half collected.
    fn switch(
        &mut self,
        low_latency: bool,
        bitrate_bps: u32,
        loss_percent: u32,
        music: bool,
    ) -> Result<(), CodecError> {
        if low_latency == self.low_latency || self.active().has_pending() {
            return Ok(());
        }
        self.low_latency = low_latency;
        let encoder = self.active();
        encoder.reset()?;
        encoder.set_bitrate(bitrate_bps as i32)?;
        encoder.set_packet_loss_percent(loss_percent as i32)?;
        encoder.set_music(music)
    }
}

/// Whether a capture frame read with `queued` samples behind it counts as late, for a device that
/// delivers `period` samples per callback (0 while unknown). Right after a delivery a whole period
/// is queued even when the thread is on time; a sound server quantum of 1024 or 2048 samples is
/// more than two 10 ms frames (issue #1070). So the thread is late only when more than one
/// delivery (at least a frame) plus [`CAPTURE_LATE_SLACK`] waits. A backlog only delays audio
/// while it is sent; while the gate is closed nobody hears it.
fn capture_frame_late(queued: usize, period: usize, transmitting: bool) -> bool {
    transmitting && queued > period.max(FRAME_SAMPLES) + CAPTURE_LATE_SLACK
}

/// Real-time scheduling for a voice thread, so a loaded CPU does not delay its frames (issue
/// #123). Refused (no rtkit, a sandbox), the thread runs at normal priority as before.
///
/// Debug builds stay at normal priority: unoptimised DSP code is slow enough to use up the
/// real-time budget and get the thread demoted at once (issue #139).
fn realtime(thread: &'static str, shared: &VoiceShared) -> Option<RtGuard> {
    if cfg!(debug_assertions) {
        tracing::debug!(thread, "debug build: real-time scheduling off");
        return None;
    }
    match mumcord_audio::rt::promote_current_thread() {
        Ok(guard) => {
            shared.realtime_threads.fetch_add(1, Ordering::Relaxed);
            tracing::debug!(thread, "real-time scheduling on");
            Some(guard)
        }
        Err(e) => {
            tracing::info!(thread, "{e}; running at normal priority");
            None
        }
    }
}

/// Converts a received packet for the mixer; `None` if the payload is oversized.
pub(crate) fn playback_packet(
    packet: &mumble_client_protocol::VoicePacket,
) -> Option<mumcord_audio::mixer::VoicePacket> {
    mumcord_audio::mixer::VoicePacket::new(
        packet.session,
        packet.seq,
        &packet.payload,
        packet.is_last,
        packet.via_listener,
        Instant::now(),
    )
    .map(|p| {
        p.with_position(packet.positional)
            .with_whisper(packet.whisper.is_some())
    })
}

/// Starts a mic test on the devices of `audio` (they must not be lent to a pipeline).
pub(crate) fn start_mic_test(
    audio: &mut Audio,
    controls: Arc<DspControls>,
) -> EngineResult<MicTest> {
    let (source, sink) = audio
        .take_devices()
        .ok_or_else(|| EngineError::internal("audio devices busy"))?;
    // `MicTest::start` consumes the handles; on failure they are gone, so recreate is the
    // only recovery. Spawning a thread practically never fails.
    MicTest::start(source, sink, controls, MIC_TEST_MAX)
        .map_err(|e| EngineError::internal(format!("mic test: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Issue #156: the send encoder switches to 10 ms low-delay packets only between packets
    /// and carries the bitrate over.
    #[test]
    fn send_encoders_switch_at_packet_boundaries() {
        let mut encoders = SendEncoders::new(48_000).expect("encoders");
        let frame: Frame = std::array::from_fn(|i| (i as f32 * 0.05).sin() * 0.3);
        let mut packet = [0u8; MAX_PACKET_BYTES];
        assert_eq!(encoders.frames_per_packet(), 2);
        assert!(!encoders.active().is_low_delay());

        // Half a 20 ms packet is collected: the switch waits.
        assert_eq!(
            encoders
                .active()
                .push_frame(&frame, &mut packet)
                .expect("encode"),
            None
        );
        encoders.switch(true, 96_000, 5, false).expect("switch");
        assert_eq!(encoders.frames_per_packet(), 2);
        assert!(
            encoders
                .active()
                .push_frame(&frame, &mut packet)
                .expect("encode")
                .is_some()
        );

        encoders.switch(true, 96_000, 5, false).expect("switch");
        assert_eq!(encoders.frames_per_packet(), 1);
        let encoder = encoders.active();
        assert!(encoder.is_low_delay());
        assert_eq!(encoder.bitrate().expect("bitrate"), 96_000);
        assert!(
            encoder
                .push_frame(&frame, &mut packet)
                .expect("encode")
                .is_some()
        );

        encoders
            .switch(false, 64_000, 0, true)
            .expect("switch back");
        assert_eq!(encoders.frames_per_packet(), 2);
        let encoder = encoders.active();
        assert!(!encoder.is_low_delay());
        assert!(encoder.is_music().expect("tuning"));
        assert_eq!(encoder.bitrate().expect("bitrate"), 64_000);
    }

    #[test]
    fn meter_scale() {
        assert_eq!(meter_level(-100.0), 0.0);
        assert_eq!(meter_level(-60.0), 0.0);
        assert!((meter_level(-30.0) - 0.5).abs() < 1e-6);
        assert_eq!(meter_level(0.0), 1.0);
        assert_eq!(meter_level(3.0), 1.0);
    }

    #[test]
    fn capture_backlog_counts_only_while_sending() {
        let limit = 2 * FRAME_SAMPLES;
        assert!(capture_frame_late(limit + 1, 0, true));
        assert!(
            !capture_frame_late(limit + 1, 0, false),
            "idle silence is not heard"
        );
        assert!(!capture_frame_late(limit, 0, true));
        assert!(!capture_frame_late(limit, FRAME_SAMPLES / 2, true));
    }

    /// Late frames counted while a device delivers `period` samples per callback and the reader
    /// takes every frame as soon as it is complete, or skips `missed` deliveries once.
    fn late_frames_with_deliveries(period: usize, missed: usize) -> usize {
        let mut queued = 0;
        let mut late = 0;
        for delivery in 0..1_000 {
            queued += period;
            // The thread oversleeps once: the next deliveries pile up before it reads again.
            if delivery == 500 && missed > 0 {
                queued += missed * period;
            }
            while queued >= FRAME_SAMPLES {
                queued -= FRAME_SAMPLES;
                late += usize::from(capture_frame_late(queued, period, true));
            }
        }
        late
    }

    #[test]
    fn a_sound_server_quantum_is_not_a_late_frame() {
        for period in [FRAME_SAMPLES, 1024, 2048] {
            assert_eq!(
                late_frames_with_deliveries(period, 0),
                0,
                "{period}-sample deliveries read on time"
            );
        }
        for period in [1024, 2048] {
            assert!(
                late_frames_with_deliveries(period, 1) > 0,
                "a missed {period}-sample delivery is late"
            );
        }
    }

    fn device() -> DeviceInfo {
        DeviceInfo {
            id: "default".into(),
            name: "Default".into(),
            is_default: true,
        }
    }

    fn active(direction: Direction, fallback: bool) -> DeviceEvent {
        DeviceEvent::Active {
            direction,
            device: device(),
            fallback,
        }
    }

    /// The fallback notices emitted so far, in order (`true`: input).
    async fn fallback_notices(
        engine: &crate::Engine,
        events: &mut crate::EventReceiver,
    ) -> Vec<bool> {
        // A marker after the notices, so the wait ends.
        engine.events().emit(EngineEvent::NoiseSuppressionFallback);
        let mut notices = Vec::new();
        crate::test_server::wait_event(events, |e| match e {
            EngineEvent::AudioDeviceFallback { input } => {
                notices.push(input);
                None
            }
            EngineEvent::NoiseSuppressionFallback => Some(()),
            _ => None,
        })
        .await;
        notices
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_fallback_device_is_announced_once_per_direction() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (engine, mut events) = crate::Engine::new(
            dir.path(),
            crate::SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        let route = OutputRoute::new(Some("Headset".into()));
        let (tx, rx) = std::sync::mpsc::channel();
        for event in [
            active(Direction::Input, true),
            active(Direction::Input, true),
            active(Direction::Output, true),
            DeviceEvent::Unavailable {
                direction: Direction::Input,
                reason: "unplugged".into(),
            },
            active(Direction::Input, false),
            active(Direction::Input, true),
        ] {
            tx.send(event).expect("send");
        }
        drop(tx);
        forward_device_events(&rx, &Weak::new(), engine.events(), &route);
        let notices = fallback_notices(&engine, &mut events).await;
        // Again for the input after it had its own device back in between.
        assert_eq!(notices, [true, false, true]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn device_changes_end_the_forwarding_once_the_audio_is_gone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (engine, mut events) = crate::Engine::new(
            dir.path(),
            crate::SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(DeviceEvent::DevicesChanged).expect("send");
        tx.send(active(Direction::Output, true)).expect("send");
        let route = OutputRoute::new(Some("Headset".into()));
        forward_device_events(&rx, &Weak::new(), engine.events(), &route);
        // The event after the device change is never handled.
        assert!(fallback_notices(&engine, &mut events).await.is_empty());
    }
}
