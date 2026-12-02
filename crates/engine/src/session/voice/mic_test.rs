//! The microphone test of the settings: it borrows the audio devices from the voice pipeline
//! and gives them back when it ends.
//!
//! Lock order: `core` before `store`. Neither lock is held across an `.await`.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use mumcord_audio::dsp::{MicTest, MicTestPhase as DspPhase};

use crate::session::types;
use crate::session::{
    Core, Engine, EngineError, EngineEvent, EngineResult, Inner, MicTestDevices, lock, store_error,
};

impl Engine {
    /// Microphone test: record up to 5 s, then play back (FR-1.4). Voice pauses meanwhile.
    /// `devices` lets the test run on devices the caller has not saved yet (wizard rerun, #149).
    pub async fn mic_test_start(&self, devices: Option<MicTestDevices>) -> EngineResult<()> {
        self.inner.ensure_audio().await?;
        if lock(&self.inner.core).mic_test.is_some() {
            return Ok(());
        }
        // Unsaved devices are switched on the open streams for the test and switched back when it
        // ends, so a cancelled wizard leaves the engine on the stored devices.
        let restore = match devices {
            Some(devices) => {
                let saved = lock(&self.inner.store).settings().map_err(store_error)?;
                let restore = (saved.input_device, saved.output_device);
                self.inner
                    .switch_audio_devices(devices.input, devices.output)
                    .await?;
                Some(restore)
            }
            None => None,
        };
        let mut core = lock(&self.inner.core);
        if core.mic_test.is_some() {
            // A concurrent start won the race; its test ends on the stored devices again.
            drop(core);
            self.inner.restore_audio_devices(restore);
            return Ok(());
        }
        self.inner.stop_pipeline(&mut core);
        let started = match core.audio.as_mut() {
            Some(audio) => crate::voice::start_mic_test(audio, self.inner.controls.clone()),
            None => Err(EngineError::internal("audio not running")),
        };
        let test = match started {
            Ok(test) => test,
            Err(error) => {
                drop(core);
                self.inner.restore_audio_devices(restore);
                self.inner.events.emit(EngineEvent::MicTestPhaseChanged(
                    types::MicTestPhase::Failed,
                ));
                return Err(error);
            }
        };
        core.mic_test = Some(test);
        core.mic_test_restore = restore;
        self.inner.events.emit(EngineEvent::MicTestPhaseChanged(
            types::MicTestPhase::Recording,
        ));
        self.inner.meter.test.store(true, Ordering::Relaxed);
        let inner = self.inner.clone();
        self.inner
            .rt
            .spawn(async move { inner.watch_mic_test().await });
        Ok(())
    }

    /// Ends the recording early; playback of what was recorded follows.
    pub fn mic_test_stop_recording(&self) {
        if let Some(test) = &lock(&self.inner.core).mic_test {
            test.stop_recording();
        }
    }

    /// Ends the mic test wherever it is; voice of a connected session resumes.
    pub fn mic_test_stop(&self) {
        let mut core = lock(&self.inner.core);
        self.inner.finish_mic_test(&mut core);
    }
}

impl Inner {
    async fn watch_mic_test(self: Arc<Self>) {
        let mut announced = types::MicTestPhase::Recording;
        loop {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let mut core = lock(&self.core);
            match core.mic_test.as_ref().map(MicTest::phase) {
                None => return,
                Some(DspPhase::Recording) => {}
                Some(DspPhase::Playing) => {
                    self.meter.test.store(false, Ordering::Relaxed);
                    if announced != types::MicTestPhase::Playing {
                        announced = types::MicTestPhase::Playing;
                        self.events
                            .emit(EngineEvent::MicTestPhaseChanged(announced));
                    }
                }
                Some(DspPhase::Done) => {
                    self.finish_mic_test(&mut core);
                    return;
                }
            }
        }
    }

    fn finish_mic_test(self: &Arc<Self>, core: &mut Core) {
        let restore = core.mic_test_restore.take();
        let Some(test) = core.mic_test.take() else {
            self.restore_audio_devices(restore);
            return;
        };
        self.events
            .emit(EngineEvent::MicTestPhaseChanged(types::MicTestPhase::Done));
        self.meter.test.store(false, Ordering::Relaxed);
        match (test.finish(), core.audio.as_mut()) {
            (Some((source, sink)), Some(audio)) => audio.return_devices(source, sink),
            _ => tracing::error!("mic test thread panicked; audio devices lost until restart"),
        }
        self.start_pipeline(core);
        self.release_audio_if_idle(core);
        self.restore_audio_devices(restore);
    }
}
