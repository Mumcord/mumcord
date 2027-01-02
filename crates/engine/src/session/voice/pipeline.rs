//! The voice pipeline and the audio devices under it: opening and closing them, binding the
//! pipeline to the voice server, the bitrate limit and the audio health figures.
//!
//! Lock order: `core` before `store`. Neither lock is held across an `.await`.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use mumble_client_protocol::DisconnectReason;
use mumcord_audio::dsp::DspControls;
use mumcord_audio::io::{BackendKind, IoError};

use crate::audio_rating::AudioRatingView;
use crate::echo_reference::SystemEchoReferenceStatus;
use crate::people;
use crate::session::machine::SelfVoice;
use crate::session::{
    AudioHealthView, Core, EchoCancellationMode, Engine, EngineError, EngineEvent, EngineResult,
    Inner, PumpCmd, lock, store_error,
};
use crate::voice::{Audio, VoicePipeline, VoiceShared};

impl Engine {
    /// Highest bitrate in bit/s the bitrate slider can reach on the voice server (FR-2.64);
    /// `None` while no voice server is connected.
    pub fn bitrate_max(&self) -> Option<u32> {
        Some(self.inner.voice.bitrate_max_bps.load(Ordering::Relaxed)).filter(|&b| b > 0)
    }

    /// Who cancels echo: the engine (the `echo_cancellation` setting applies) or the system,
    /// when the app supplies the audio. A settings screen shows "handled by the system" for the
    /// latter instead of a switch that would do nothing.
    pub fn echo_cancellation_mode(&self) -> EchoCancellationMode {
        self.inner.echo_cancellation_mode()
    }

    /// How the system echo reference is doing (specs/20, FR-20.13), for the settings row. Asks
    /// the sound system whether it can capture its output, so call it off the UI thread.
    pub fn system_echo_reference_status(&self) -> SystemEchoReferenceStatus {
        crate::echo_reference::current_status(
            self.inner.echo_cancellation_mode(),
            &self.inner.controls,
            &self.inner.voice.echo_reference,
        )
    }

    /// Limits the voice bitrate at runtime, in kbit/s; `None` lifts the limit. It is not
    /// stored and applies on top of the user's own cap (the lower one wins), so the server's
    /// maximum and the automatic bitrate keep working below it. For "Reduced voice quality" on
    /// mobile data (FR-5.26): 24 while on mobile data. Takes effect within a second.
    pub fn set_bitrate_limit_kbps(&self, kbps: Option<u32>) {
        self.inner
            .bitrate_limit_kbps
            .store(kbps.unwrap_or(0), Ordering::Relaxed);
    }
}

impl Core {
    /// Glitch counters of the running voice pipeline; `None` while it is not running.
    pub(crate) fn audio_health(&self, voice: &VoiceShared) -> Option<AudioHealthView> {
        let pipeline = self.pipeline.as_ref()?;
        let io = self.audio.as_ref()?.io().stats();
        let base = pipeline.io_base();
        let playback = pipeline.playback_stats();
        let mut view = AudioHealthView {
            device_xruns: io.device_xruns.saturating_sub(base.device_xruns),
            stream_restarts: io.stream_restarts.saturating_sub(base.stream_restarts),
            capture_overruns: io.capture_overruns.saturating_sub(base.capture_overruns),
            playback_underruns: io
                .playback_underruns
                .saturating_sub(base.playback_underruns),
            capture_late_frames: voice.capture_late_frames.load(Ordering::Relaxed),
            playback_late_wakeups: playback.late_wakeups,
            concealed_frames: playback.concealed_frames,
            late_packets: playback.late_packets,
            jitter_delay_ms: playback.jitter_delay_ms,
            capture_time_avg_us: voice.capture_time.avg_us(),
            capture_time_max_us: voice.capture_time.max_us(),
            mix_time_avg_us: playback.mix_time_avg_us,
            mix_time_max_us: playback.mix_time_max_us,
            slow_frames: voice.capture_time.slow_frames() + playback.mix_slow_frames,
            realtime_threads: voice.realtime_threads.load(Ordering::Relaxed),
            received_frames: playback.received_frames,
            rating: AudioRatingView::default(),
        };
        view.rating = pipeline.health().rate(Instant::now(), view.totals());
        Some(view)
    }

    /// The latency estimate from the running devices and voice pipeline.
    pub(crate) fn latency(
        &self,
        voice: &VoiceShared,
        controls: &DspControls,
        rtt_ms: Option<f32>,
    ) -> Option<crate::latency::LatencyEstimateView> {
        let audio = self.audio.as_ref()?;
        let mix_time_avg_us = self
            .pipeline
            .as_ref()
            .map_or(0, |p| p.playback_stats().mix_time_avg_us);
        Some(crate::latency::estimate(&crate::latency::LatencyInputs {
            low_latency: controls.low_latency(),
            periods: audio.io().device_periods(),
            rtt_ms,
            capture_time_avg_us: voice.capture_time.avg_us(),
            mix_time_avg_us,
        }))
    }

    /// Keeps the output queue of the playback thread at the target for the current mode and
    /// device period; called about once a second, as the period is only known once the device
    /// stream runs.
    pub(crate) fn sync_queue_target(&mut self, low_latency: bool) {
        let Some(output) = self.audio.as_ref().map(|a| a.io().device_periods().output) else {
            return;
        };
        if let Some(pipeline) = self.pipeline.as_mut() {
            pipeline.set_queue_target_ms(crate::latency::queue_target_ms(low_latency, output));
        }
    }

    /// Adds the current counters to the rating's history; called about once a second.
    pub(crate) fn sample_audio_health(&mut self, voice: &VoiceShared) {
        let Some(totals) = self.audio_health(voice).map(|a| a.totals()) else {
            return;
        };
        let Some(pipeline) = self.pipeline.as_mut() else {
            return;
        };
        let processing_max_us = voice
            .capture_time
            .take_recent_max_us()
            .max(pipeline.take_recent_mix_max_us());
        let now = Instant::now();
        pipeline.health_mut().sample(now, totals, processing_max_us);
        if pipeline.processing_log_due(now) {
            let mix = pipeline.playback_stats();
            tracing::info!(
                capture_frame_count = voice.capture_time.frames(),
                capture_p99_us = voice.capture_time.p99_us(),
                capture_max_us = voice.capture_time.max_us(),
                mix_p99_us = mix.mix_time_p99_us,
                mix_max_us = mix.mix_time_max_us,
                "audio processing times"
            );
        }
    }
}

impl Inner {
    /// The bitrate cap in bits per second: the lower of the user's own cap (FR-2.64) and the
    /// app's runtime limit (FR-5.26); `None` is "Max".
    pub(crate) fn user_cap_bps(&self) -> Option<u32> {
        let limit = Some(self.bitrate_limit_kbps.load(Ordering::Relaxed)).filter(|&k| k > 0);
        let cap = match (self.controls.bitrate_cap_kbps(), limit) {
            (Some(own), Some(limit)) => Some(own.min(limit)),
            (own, limit) => own.or(limit),
        };
        cap.map(|k| k.saturating_mul(1000))
    }

    /// The audio backend this engine runs on: the app's, or the device backend.
    pub(crate) fn audio_backend(&self) -> Result<BackendKind, IoError> {
        match &self.external_audio {
            Some(audio) => Ok(BackendKind::External(audio.clone())),
            None => BackendKind::from_env(),
        }
    }

    pub(crate) fn echo_cancellation_mode(&self) -> EchoCancellationMode {
        if self.external_audio.is_some() {
            EchoCancellationMode::System
        } else {
            EchoCancellationMode::Engine
        }
    }

    /// Stores the slider maximum for `bitrate_max` and reports a change.
    pub(crate) fn publish_bitrate_max(&self, max_bps: Option<u32>) {
        let new = max_bps.unwrap_or(0);
        if self.voice.bitrate_max_bps.swap(new, Ordering::Relaxed) != new {
            self.events.emit(EngineEvent::BitrateMaxChanged(max_bps));
        }
    }

    /// The user ends the voice pipeline's connection (disconnect, not quitting): plays the
    /// hang-up sound (QA.19) if voice is on. The pipeline stops first and the sound runs on its
    /// own short-lived player, so tearing down voice and closing the devices cannot cut it off.
    pub(crate) fn hang_up(&self, core: &mut Core) {
        let Some(samples) = self.events.sounds().hang_up() else {
            return;
        };
        self.stop_pipeline(core);
        if let Some(audio) = core.audio.as_ref() {
            audio.play_tail(&self.rt, &samples);
        }
    }

    /// The user quits while in a voice channel (#325): plays the quit sound on its own
    /// short-lived player, like the hang-up sound, and returns how long the quit should wait
    /// for it. No sound (not in voice, toggle off, deafened) or a failed playback means no wait.
    pub(crate) fn quit_sound(&self, core: &mut Core) -> Duration {
        let Some(samples) = self.events.sounds().quit(core.voice_server.is_some()) else {
            return Duration::ZERO;
        };
        self.stop_pipeline(core);
        match core.audio.as_ref() {
            Some(audio) if audio.play_tail(&self.rt, &samples) => {
                crate::sounds::quit_wait(samples.len())
            }
            _ => Duration::ZERO,
        }
    }

    /// Stops the voice pipeline of a connection that ended. A kick or ban plays its sound
    /// (#205) on its own short-lived player, like the hang-up sound, so the teardown cannot
    /// cut it off.
    pub(crate) fn stop_pipeline_after_removal(&self, core: &mut Core, reason: &DisconnectReason) {
        let samples = match reason {
            DisconnectReason::Kicked { actor, ban, .. } => {
                self.events.sounds().removed(*actor, *ban)
            }
            _ => None,
        };
        self.stop_pipeline(core);
        if let Some(samples) = samples
            && let Some(audio) = core.audio.as_ref()
        {
            audio.play_tail(&self.rt, &samples);
        }
    }

    /// Devices are open only while a server is in a slot or the mic test runs.
    pub(crate) fn release_audio_if_idle(&self, core: &mut Core) {
        if core.slots.is_empty() && core.mic_test.is_none() && core.pipeline.is_none() {
            core.audio = None;
        }
    }

    /// Binds the voice pipeline to the voice server, else to the earliest connected server.
    /// Moving it stops the pipeline and starts a new one on the other connection, the same
    /// hand-over as the mic test; the audio threads see only the exchanged queues.
    pub(crate) fn rebind_audio(self: &Arc<Self>, core: &mut Core) {
        let target = core.voice_server.or_else(|| core.earliest_connected());
        if core.audio_server != target {
            self.stop_pipeline(core);
            #[cfg(feature = "positional")]
            if core.audio_server.is_some() {
                self.positional.on_disconnect();
            }
            core.audio_server = target;
            self.events
                .routing
                .audio
                .store(target.unwrap_or(0), Ordering::Relaxed);
            self.voice.reset_link();
            self.events.emit(EngineEvent::BitrateMaxChanged(None));
            let voice = target
                .and_then(|id| core.slots.get(&id))
                .map_or(SelfVoice::read_only(), |slot| slot.self_voice);
            self.voice.muted.store(voice.mute, Ordering::Relaxed);
            self.voice.deaf.store(voice.deaf, Ordering::Relaxed);
            if let Some(id) = target {
                #[cfg(feature = "positional")]
                self.positional.on_synced();
                // The sound hub learns the people of its new server, as on a sync.
                if let Some(snapshot) = self.snapshot(core, id) {
                    self.events
                        .sounds()
                        .observe(&EngineEvent::ServerSynced(Box::new(snapshot)));
                }
            }
        }
        self.start_pipeline(core);
        self.sync_channel_audio(core);
    }

    /// Starts the audio devices on first use.
    pub(in crate::session) async fn ensure_audio(self: &Arc<Self>) -> EngineResult<()> {
        let _starting = self.audio_start.lock().await;
        if lock(&self.core).audio.is_some() {
            return Ok(());
        }
        self.migrate_audio_devices();
        let settings = lock(&self.store).settings().map_err(store_error)?;
        let events = self.events.clone();
        let backend = self.audio_backend();
        let audio = self
            .rt
            .spawn_blocking(move || {
                let audio = Audio::start(
                    backend,
                    settings.input_device,
                    settings.output_device,
                    events,
                )?;
                audio.set_output_volume_percent(settings.output_volume_percent);
                Ok::<_, EngineError>(audio)
            })
            .await
            .map_err(|e| EngineError::internal(e.to_string()))??;
        let mut core = lock(&self.core);
        if core.audio.is_none() {
            // Under the core lock, so a settings change cannot slip in between.
            if self.controls.low_latency() {
                audio.set_low_latency(true);
            }
            core.audio = Some(audio);
        }
        self.start_pipeline(&mut core);
        Ok(())
    }

    /// Starts voice for the pipeline's server if devices are free; otherwise it starts once
    /// the devices are up or the mic test is over.
    pub(super) fn start_pipeline(self: &Arc<Self>, core: &mut Core) {
        if core.pipeline.is_some() || core.mic_test.is_some() {
            return;
        }
        let Some(server_id) = core.audio_server else {
            return;
        };
        let Some(slot) = core.slots.get(&server_id) else {
            return;
        };
        let Some(session) = slot.session.as_ref() else {
            return;
        };
        let Some(transport) = session.transport.clone() else {
            return;
        };
        let Some(own) = session.handle.with_state(|s| s.session) else {
            return;
        };
        let Some(audio) = core.audio.as_mut() else {
            // Devices are started off the async thread; this call comes back here.
            let inner = self.clone();
            self.rt.spawn(async move {
                if let Err(e) = inner.ensure_audio().await {
                    tracing::error!(error = %e, "starting audio failed");
                }
            });
            return;
        };
        match VoicePipeline::start(
            &self.rt,
            audio,
            self.controls.clone(),
            transport,
            self.voice.clone(),
            self.events.for_server(server_id),
            own,
        ) {
            Ok((mut pipeline, packets)) => {
                let _ = session.pump.send(PumpCmd::Packets(Some(packets)));
                let store = lock(&self.store);
                let users = session
                    .handle
                    .with_state(|s| s.users.values().cloned().collect::<Vec<_>>());
                let blocks = lock(&self.blocked);
                for user in users {
                    let setting = slot.people.setting(&store, server_id, &user);
                    let blocked = session.handle.with_state(|s| {
                        crate::blocking::user_blocked(&blocks, s, server_id, &user)
                    });
                    if blocked || !people::is_default(setting) {
                        pipeline.apply_person(
                            user.session,
                            setting.volume,
                            crate::blocking::voice_muted(setting.local_mute, blocked),
                        );
                    }
                    if crate::mumcord::is_bot(&self.mumcord, server_id, user.session) {
                        pipeline.apply_bot(user.session, true);
                    }
                }
                drop(blocks);
                drop(store);
                core.pipeline = Some(pipeline);
                self.attach_recording(core);
                self.meter.voice.store(true, Ordering::Relaxed);
            }
            Err(e) => tracing::error!(error = %e, "starting voice failed"),
        }
    }

    pub(crate) fn stop_pipeline(&self, core: &mut Core) {
        if let Some(session) = core.audio_server.and_then(|id| core.session(id).ok()) {
            let _ = session.pump.send(PumpCmd::Packets(None));
        }
        if let (Some(pipeline), Some(audio)) = (core.pipeline.take(), core.audio.as_mut()) {
            pipeline.stop(audio);
        }
        self.meter.voice.store(false, Ordering::Relaxed);
    }
}
