//! Send-side audio processing (spec §6):
//! capture → echo cancellation → noise suppression (selected backend) → automatic gain
//! (with "Music quality": slow loudness leveler instead) → voice-activity detection or push-to-talk gate → half duplex, if on → (Opus encoder).
//!
//! # Wiring
//!
//! - The send thread owns a [`DspChain`] and calls [`DspChain::process`]
//!   for every captured [`Frame`]. Frames for which it returns
//!   [`Gate::Open`] go to the Opus encoder; when the gate closes, the
//!   encoder is flushed so the last packet goes out.
//! - The playback side pushes every frame it writes to the `FrameSink` into
//!   the [`EchoRefProducer`] from [`echo_reference`]; the chain uses those
//!   frames as the echo canceller's far-end reference.
//! - Optionally a capture of the whole output device pushes its frames into a second
//!   [`echo_reference`] pair handed over with [`DspChain::with_system_reference`]. While that one
//!   delivers and [`DspControls::set_system_echo_reference`] is on, it replaces the playback
//!   reference, so sound of other applications is cancelled too (see `system_ref`).
//! - Settings, push-to-talk key state and the level meter live in a shared
//!   [`DspControls`] (atomics only), so UI and hotkey threads never touch
//!   the chain itself.
//!
//! # Real-time behaviour
//!
//! All state is allocated in [`DspChain::new`]; `process` does not lock, log or do I/O. Echo
//! cancellation and automatic gain use `sonora` (WebRTC APM port). Noise suppression runs the
//! backend the user selected (see [`noise_suppression`]); only that one touches the audio. When it
//! reports no speech probability, the `nnnoiseless` model is used as a detector for voice
//! activation, and its audio output is discarded. Disabled stages are skipped rather than
//! reconfigured, because reconfiguring `sonora` reallocates; a backend switch happens in the
//! settings thread and the chain only adopts the finished object. A selected backend that cannot
//! keep up with the microphone is replaced by the `nnnoiseless` model the chain already holds, and
//! tried again later.

mod controls;
mod echo_ref;
mod gate;
mod leveler;
mod noise_suppression;
mod system_ref;
#[cfg(test)]
pub(crate) mod tests;

use std::sync::Arc;
use std::time::{Duration, Instant};

use sonora::config::{AdaptiveDigital, EchoCanceller, GainController2};
use sonora::{AudioProcessing, Config, StreamConfig};

use crate::{FRAME_SAMPLES, Frame, SAMPLE_RATE};

pub use controls::{
    DspControls, Level, THRESHOLD_DEFAULT_DBFS, THRESHOLD_MAX_DBFS, THRESHOLD_MIN_DBFS, TalkMode,
};
pub use echo_ref::{EchoRefConsumer, EchoRefProducer, echo_reference};
pub use noise_suppression::{
    Backend, BackendBuilder, Outcome, SuppressionBackend, SuppressionLevel, build_backend,
};

use gate::{HalfDuplexGate, PttGate, ThresholdGate, VoiceDetector};
use leveler::Leveler;
use system_ref::{Source, SystemReference};

/// A frame of the selected noise suppression that takes longer than this counts as slow: half the
/// frame period, so the rest of the send path (echo cancellation, gain, Opus) still fits.
const SLOW_FRAME: Duration = Duration::from_millis(5);
/// Frames over which slow frames are counted (one second of audio).
const OVERLOAD_WINDOW_FRAMES: u32 = 100;
/// Own playback samples above this count as sound (-80 dBFS), as in the system capture.
const OWN_SIGNAL_FLOOR: f32 = 1e-4;
/// Slow frames within one window that mean the backend cannot keep up with the microphone. A
/// single stall (a page fault, a late wake-up) stays far below it.
const OVERLOAD_SLOW_FRAMES: u32 = 20;
/// Frames the standard backend stands in before the selected one gets another try (30 seconds),
/// so the choice of the user comes back by itself once the load is gone.
const FALLBACK_FRAMES: u32 = 3000;

/// Watches how long the selected noise suppression takes per frame. A backend that needs longer
/// than the microphone delivers makes the capture queue overflow, and the dropped audio reaches
/// the others as static (issue #753); the chain then lets the standard backend stand in.
#[derive(Debug, Default)]
struct Overload {
    window_frames: u32,
    slow_frames: u32,
    /// Frames the standard backend still stands in; zero while the selected one runs.
    fallback_frames: u32,
}

impl Overload {
    /// Whether the standard backend processes this frame. Counts the stand-in period down.
    fn standing_in(&mut self) -> bool {
        if self.fallback_frames == 0 {
            return false;
        }
        self.fallback_frames -= 1;
        true
    }

    /// Records one frame of the selected backend and tells whether the fallback starts now.
    fn record(&mut self, elapsed: Duration) -> bool {
        self.window_frames += 1;
        if elapsed > SLOW_FRAME {
            self.slow_frames += 1;
        }
        let overloaded = self.slow_frames >= OVERLOAD_SLOW_FRAMES;
        if overloaded || self.window_frames >= OVERLOAD_WINDOW_FRAMES {
            *self = Self::default();
        }
        if overloaded {
            self.fallback_frames = FALLBACK_FRAMES;
        }
        overloaded
    }
}

/// Decision of the send gate for one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// Transmit this frame.
    Open,
    /// Do not transmit this frame.
    Closed,
}

/// The send-side processing chain for one microphone stream.
pub struct DspChain {
    controls: Arc<DspControls>,
    echo_ref: EchoRefConsumer,
    /// The reference of the whole output device, when a capture is attached.
    system_ref: Option<SystemReference>,
    aec: AudioProcessing,
    agc: AudioProcessing,
    /// The selected noise suppression backend; only this one changes the audio.
    backend: Box<dyn SuppressionBackend>,
    /// The standard model (`nnnoiseless`). As speech detector for voice activation it runs only
    /// when the selected backend reports no speech probability, and its audio is discarded. It is
    /// also what suppresses the noise while the selected backend cannot keep up.
    detector: Box<dyn SuppressionBackend>,
    overload: Overload,
    leveler: Leveler,
    /// Whether the leveler ran on the previous frame; it restarts from unity gain when it
    /// comes back, as the source may have changed meanwhile.
    leveling: bool,
    vad: VoiceDetector,
    ptt: PttGate,
    threshold: ThresholdGate,
    half_duplex: HalfDuplexGate,
    /// Set by the microphone test of `mumcord-audio`: the wizard always demonstrates noise suppression.
    force_noise_suppression: bool,
    scratch: Frame,
    render: Frame,
    render_out: Frame,
    processed: Frame,
}

impl DspChain {
    pub fn new(controls: Arc<DspControls>, echo_ref: EchoRefConsumer) -> Self {
        let stream = StreamConfig::new(SAMPLE_RATE, 1);
        // Two separate APM instances because nnnoiseless sits between echo
        // cancellation and gain control in the chain.
        let aec = AudioProcessing::builder()
            .config(Config {
                echo_canceller: Some(EchoCanceller::default()),
                ..Config::default()
            })
            .capture_config(stream)
            .render_config(stream)
            .build();
        let agc = AudioProcessing::builder()
            .config(Config {
                gain_controller2: Some(GainController2 {
                    input_volume_controller: false,
                    adaptive_digital: Some(AdaptiveDigital::default()),
                    ..GainController2::default()
                }),
                ..Config::default()
            })
            .capture_config(stream)
            .render_config(stream)
            .build();
        let mut backend = controls.build(controls.noise_backend(), controls.suppression_level());
        // A switch prepared before the chain existed is taken over now rather than on a frame.
        controls.exchange_backend(&mut backend);
        let detector = controls.build(Backend::Nnnoiseless, SuppressionLevel::default());
        Self {
            controls,
            echo_ref,
            system_ref: None,
            aec,
            agc,
            backend,
            detector,
            overload: Overload::default(),
            leveler: Leveler::default(),
            leveling: false,
            vad: VoiceDetector::default(),
            ptt: PttGate::default(),
            threshold: ThresholdGate::default(),
            half_duplex: HalfDuplexGate::default(),
            force_noise_suppression: false,
            scratch: [0.0; FRAME_SAMPLES],
            render: [0.0; FRAME_SAMPLES],
            render_out: [0.0; FRAME_SAMPLES],
            processed: [0.0; FRAME_SAMPLES],
        }
    }

    /// Attaches the consumer of a second [`echo_reference`] pair that carries the sound of the
    /// whole output device. Whether and when it replaces the playback reference is decided per
    /// frame in [`process`](Self::process).
    #[must_use]
    pub fn with_system_reference(mut self, system_ref: EchoRefConsumer) -> Self {
        self.system_ref = Some(SystemReference::new(system_ref));
        self
    }

    /// The shared controls of this chain.
    pub fn controls(&self) -> &Arc<DspControls> {
        &self.controls
    }

    /// The backend that is currently processing this chain's frames.
    pub fn backend(&self) -> Backend {
        self.backend.kind()
    }

    /// Keeps noise suppression on regardless of the controls (the wizard's microphone test).
    pub fn force_noise_suppression(&mut self) {
        self.force_noise_suppression = true;
    }

    /// Processes one captured frame into `out` and decides whether it is
    /// transmitted. Also updates the level meter and talk state in
    /// [`DspControls`].
    pub fn process(&mut self, input: &Frame, out: &mut Frame) -> Gate {
        let controls = &*self.controls;
        // A backend switch is only adopted here; the settings thread builds the new backend and
        // frees the old one, so nothing is allocated or freed in the frame path.
        if controls.exchange_backend(&mut self.backend) {
            self.overload = Overload::default();
        }
        // Low-latency mode keeps the signal untouched: these stages change the sound and the
        // echo canceller would need the far end it can no longer track at minimal buffering.
        let bypass = controls.low_latency();
        let aec_on = controls.echo_cancellation() && !bypass;

        // Exactly one reference feeds the canceller; both are always drained so neither goes
        // stale while it is not in use or while echo cancellation is off.
        let source = match &mut self.system_ref {
            Some(system) => system.select(aec_on && controls.system_echo_reference(), controls),
            None => Source::Own,
        };
        if let Some(system) = &mut self.system_ref {
            while system.pop(&mut self.render) {
                if source == Source::System {
                    controls.count_system_reference_frame();
                    feed_reference(&mut self.aec, &self.render, &mut self.render_out, controls);
                }
            }
        }
        while self.echo_ref.pop(&mut self.render) {
            if self.render.iter().any(|s| s.abs() > OWN_SIGNAL_FLOOR) {
                controls.count_own_reference_signal_frame();
            }
            if aec_on && source == Source::Own {
                feed_reference(&mut self.aec, &self.render, &mut self.render_out, controls);
            }
        }

        *out = *input;
        if aec_on {
            self.scratch = *out;
            if self
                .aec
                .process_capture_f32(&[&self.scratch], &mut [out])
                .is_err()
            {
                controls.count_error();
                *out = self.scratch;
            }
        }

        let gain = controls.input_gain();
        if gain != 1.0 {
            for sample in out.iter_mut() {
                *sample = (*sample * gain).clamp(-1.0, 1.0);
            }
        }

        // The selected backend is the only one that changes the audio. `out` already holds the
        // frame the backend gets, so a rejected frame passes through without an extra copy.
        let music = controls.music_quality();
        let mut probability = None;
        if self.force_noise_suppression || (controls.noise_suppression() && !music && !bypass) {
            let outcome = if self.overload.standing_in() {
                self.detector.process(out, &mut self.processed)
            } else if self.backend.kind() == Backend::Nnnoiseless {
                // Already the lightest backend: there is nothing to fall back to.
                self.backend.process(out, &mut self.processed)
            } else {
                let started = Instant::now();
                let outcome = self.backend.process(out, &mut self.processed);
                if self.overload.record(started.elapsed()) {
                    controls.count_fallback();
                }
                outcome
            };
            if outcome.failed {
                controls.count_error();
            } else {
                *out = self.processed;
            }
            probability = outcome.probability;
        }
        // The gate still needs a speech probability when suppression is off or the backend has no
        // model of its own: the detector reads the frame and its audio output is discarded.
        if probability.is_none() {
            probability = self.detector.process(out, &mut self.processed).probability;
        }

        let auto_gain = controls.auto_gain() && !bypass;
        let level_music = auto_gain && music;
        if level_music {
            if !self.leveling {
                self.leveler = Leveler::default();
            }
            self.leveler.process(out);
        }
        self.leveling = level_music;
        if auto_gain && !music {
            self.scratch = *out;
            if self
                .agc
                .process_capture_f32(&[&self.scratch], &mut [out])
                .is_err()
            {
                controls.count_error();
                *out = self.scratch;
            }
        }

        let mut peak = 0.0f32;
        let mut sum_sq = 0.0f32;
        for sample in out.iter_mut() {
            *sample = sample.clamp(-1.0, 1.0);
            peak = peak.max(sample.abs());
            sum_sq += *sample * *sample;
        }
        let rms = (sum_sq / FRAME_SAMPLES as f32).sqrt();

        // Both detectors run every frame so switching modes starts from a warm state. The manual
        // threshold looks at the processed peak, the same value the settings meter draws, so the
        // line the user sets is exactly the level that opens the gate.
        let automatic = self.vad.update(probability.unwrap_or(0.0), rms);
        let manual = self.threshold.update(
            if peak > 0.0 {
                20.0 * peak.log10()
            } else {
                f32::NEG_INFINITY
            },
            controls.threshold_dbfs(),
        );
        let voice = if controls.manual_threshold() {
            manual
        } else {
            automatic
        };
        let mode = controls.mode();
        let open = match mode {
            TalkMode::VoiceActivation => voice,
            TalkMode::PushToTalk => self.ptt.update(controls.ptt_pressed()),
            TalkMode::Continuous => true,
        };
        // Updated every frame like the detectors, so switching it on starts from the current state.
        let others_talk = self.half_duplex.update(controls.others_heard());
        let paused = others_talk
            && controls.half_duplex()
            && mode != TalkMode::PushToTalk
            && controls.voice_target() == 0;
        controls.publish_half_duplex_paused(paused);
        let open = open && !paused;
        controls.publish_frame(peak, rms, voice, open);
        if open { Gate::Open } else { Gate::Closed }
    }
}

impl Drop for DspChain {
    /// Nothing is paused once no microphone is processed.
    fn drop(&mut self) {
        self.controls.publish_half_duplex_paused(false);
    }
}

/// Gives one far-end frame to the echo canceller.
fn feed_reference(
    aec: &mut AudioProcessing,
    render: &Frame,
    render_out: &mut Frame,
    controls: &DspControls,
) {
    if aec
        .process_render_f32(&[render], &mut [render_out])
        .is_err()
    {
        controls.count_error();
    }
}
