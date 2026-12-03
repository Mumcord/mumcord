//! The choice of audio devices: the list for the settings, switching devices for the
//! microphone test and migrating saved choices to another audio backend.
//!
//! Lock order: `core` before `store`. Neither lock is held across an `.await`.

use std::sync::Arc;

use mumcord_audio::io::{AudioIo, DeviceMigration, Direction};

use crate::session::{AudioDeviceList, Engine, EngineError, EngineResult, Inner, lock};

impl Engine {
    /// Lists devices. Without a connection or mic test no stream is opened for it: opening the
    /// microphone just to list it made macOS ask for microphone access on every device-picker
    /// screen.
    pub async fn audio_devices(&self) -> EngineResult<AudioDeviceList> {
        let inner = self.inner.clone();
        self.inner
            .rt
            .spawn_blocking(move || {
                {
                    let core = lock(&inner.core);
                    if let Some(audio) = &core.audio {
                        return audio.devices();
                    }
                }
                crate::voice::idle_device_list(inner.audio_backend())
            })
            .await
            .map_err(|e| EngineError::internal(e.to_string()))?
    }
}

impl Inner {
    /// Device choices saved from the ALSA device list before issue #183 are mapped onto the
    /// sound server's devices. Runs once per process, before the settings reach the UI or open
    /// the devices; a choice that cannot be mapped is reset to the system default, and the
    /// notice tells the user.
    pub(crate) fn migrate_audio_devices(&self) {
        // The app's audio has one logical device; saved ids are not used with it.
        if self.external_audio.is_some() {
            return;
        }
        self.audio_devices_migrated.call_once(|| {
            let store = lock(&self.store);
            let mut settings = match store.settings() {
                Ok(settings) => settings,
                Err(e) => {
                    tracing::warn!(error = %e, "reading settings for the device migration failed");
                    return;
                }
            };
            let mut changed = false;
            for (direction, saved) in [
                (Direction::Input, &mut settings.input_device),
                (Direction::Output, &mut settings.output_device),
            ] {
                let Some(id) = saved.as_deref() else { continue };
                match AudioIo::migrate_device(direction, id) {
                    Ok(DeviceMigration::Keep) => continue,
                    Ok(DeviceMigration::Replace(new)) => *saved = Some(new),
                    Ok(DeviceMigration::Default { notice }) => {
                        *saved = None;
                        settings.audio_device_notice |= notice;
                    }
                    // The id stays; a later start tries again.
                    Err(e) => {
                        tracing::warn!(?direction, error = %e, "migrating the saved audio device failed");
                        continue;
                    }
                }
                tracing::info!(?direction, "saved audio device migrated to the new device list");
                changed = true;
            }
            if changed && let Err(e) = store.save_settings(&settings) {
                tracing::warn!(error = %e, "saving the migrated audio devices failed");
            }
        });
    }

    /// Switches the open device streams without saving anything (a mic test on devices the user
    /// has not committed to yet, #149). Does nothing while no stream is open: the next start
    /// opens the stored devices.
    pub(super) async fn switch_audio_devices(
        self: &Arc<Self>,
        input: Option<String>,
        output: Option<String>,
    ) -> EngineResult<()> {
        let inner = self.clone();
        self.rt
            .spawn_blocking(move || {
                let core = lock(&inner.core);
                match &core.audio {
                    Some(audio) => audio.set_devices(input, output),
                    None => Ok(()),
                }
            })
            .await
            .map_err(|e| EngineError::internal(e.to_string()))??;
        Ok(())
    }

    /// Switches back to `devices` in the background; the caller holds no lock, so a running
    /// stream reopen never stalls it.
    pub(super) fn restore_audio_devices(
        self: &Arc<Self>,
        devices: Option<(Option<String>, Option<String>)>,
    ) {
        let Some((input, output)) = devices else {
            return;
        };
        let inner = self.clone();
        self.rt.spawn_blocking(move || {
            let core = lock(&inner.core);
            if let Some(audio) = &core.audio
                && let Err(e) = audio.set_devices(input, output)
            {
                tracing::warn!(error = %e, "switching the audio devices back failed");
            }
        });
    }
}
