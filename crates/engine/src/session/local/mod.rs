//! Local data that needs no connection: identities, saved servers and settings (FR-1.2, 1.3,
//! 1.7, 1.8, §7 settings, issue #148). Secure-storage calls block, so they run on the blocking
//! pool.

mod identities;
mod servers;
#[cfg(test)]
mod servers_tests;
#[cfg(test)]
mod settings_tests;

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use mumcord_audio::dsp::{
    Backend as DspBackend, DspControls, SuppressionLevel as DspSuppressionLevel,
    TalkMode as DspTalkMode,
};
use mumcord_store::{NoiseBackend, SecretStore, Settings, TalkMode, UnixMillis, VoiceActivation};

use super::EchoCancellationMode;
use super::channel_audio::effective_settings;
use super::{Engine, EngineError, EngineResult, lock, store_error};

pub(crate) use identities::bootstrap_identities;

/// Applies the DSP switches and talk mode of `settings`. With [`EchoCancellationMode::System`]
/// the engine's echo canceller stays off whatever the setting says: two cancellers in a row
/// distort the voice.
pub(crate) fn apply_dsp(controls: &DspControls, settings: &Settings, echo: EchoCancellationMode) {
    controls
        .set_echo_cancellation(echo == EchoCancellationMode::Engine && settings.echo_cancellation);
    // Only a wish: the chain uses the system reference while echo cancellation runs and a
    // capture delivers, and the playback reference otherwise.
    controls.set_system_echo_reference(
        echo == EchoCancellationMode::Engine && settings.system_echo_reference,
    );
    controls.set_noise_suppression(settings.noise_suppression);
    // The backend is built here, on the settings thread, never in the audio path. Every choice is
    // a plain level without its own options, so `sonora-ns` (Light) runs at one fixed strength:
    // Moderate, about 12 dB, which removes steady noise without thinning the voice.
    controls.set_noise_backend(
        match settings.noise_suppression_backend {
            NoiseBackend::Light => DspBackend::Sonora,
            NoiseBackend::Standard => DspBackend::Nnnoiseless,
            NoiseBackend::Advanced => DspBackend::Rnnoise,
        },
        DspSuppressionLevel::Moderate,
    );
    controls.set_auto_gain(settings.auto_gain);
    controls.set_input_gain_percent(settings.input_gain_percent);
    controls.set_music_quality(settings.music_quality);
    controls.set_low_latency(settings.low_latency);
    controls.set_half_duplex(settings.half_duplex);
    controls.set_bitrate_cap_kbps(settings.bitrate_kbps);
    controls.set_manual_threshold(settings.voice_activation == VoiceActivation::Manual);
    controls.set_threshold_dbfs(settings.voice_threshold_dbfs as f32);
    controls.set_mode(match settings.talk_mode {
        TalkMode::VoiceActivation => DspTalkMode::VoiceActivation,
        TalkMode::PushToTalk => DspTalkMode::PushToTalk,
        TalkMode::Continuous => DspTalkMode::Continuous,
    });
}

fn now_ms() -> UnixMillis {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

impl Engine {
    async fn blocking<T: Send + 'static>(
        &self,
        f: impl FnOnce(&SecretStore) -> mumcord_store::Result<T> + Send + 'static,
    ) -> EngineResult<T> {
        let secrets: Arc<SecretStore> = self.inner.secrets.clone();
        self.inner
            .rt
            .spawn_blocking(move || f(&secrets))
            .await
            .map_err(|e| EngineError::internal(e.to_string()))?
            .map_err(store_error)
    }

    pub fn settings(&self) -> EngineResult<Settings> {
        self.inner.migrate_audio_devices();
        lock(&self.inner.store).settings().map_err(store_error)
    }

    /// Do Not Disturb is in effect or not (FR-3.111): notification sounds stay silent while it
    /// is. The app shell combines the switch with the followed system state.
    pub fn set_do_not_disturb(&self, on: bool) {
        self.inner.events.sounds().set_do_not_disturb(on);
        // Read aloud is silenced completely, joins and leaves included (FR-22.39).
        self.inner.events.read_aloud().set_do_not_disturb(on);
    }

    /// Read aloud (spec 22): queues one line the UI built for a new message, or says why it
    /// is not read.
    pub fn read_aloud_say(
        &self,
        item: crate::read_aloud::ReadAloudItem,
    ) -> Result<(), crate::read_aloud::NotRead> {
        self.inner.events.read_aloud().say(item)
    }

    /// Whether a screen reader runs, for the hint in the read-aloud card (FR-22.45).
    pub async fn read_aloud_screen_reader(&self) -> bool {
        mumcord_speech::screen_reader_running().await == Some(true)
    }

    /// "Skip" in the chat (FR-22.36).
    pub fn read_aloud_skip(&self) {
        self.inner.events.read_aloud().skip();
    }

    /// "Stop all" in the chat and the hotkey (FR-22.36).
    pub fn read_aloud_stop_all(&self) {
        self.inner.events.read_aloud().stop_all();
    }

    /// "Test" in the read-aloud card (FR-22.29).
    pub fn read_aloud_test(&self, line: &str) {
        self.inner.events.read_aloud().test(line);
    }

    /// Checks again whether the system can speak and which voices it has (FR-22.48).
    pub async fn read_aloud_check(
        &self,
    ) -> (
        crate::read_aloud::ReadAloudStatus,
        Vec<mumcord_speech::Voice>,
    ) {
        self.inner.events.read_aloud().check().await
    }

    pub fn read_aloud_status(&self) -> crate::read_aloud::ReadAloudStatus {
        self.inner.events.read_aloud().status()
    }

    /// Stores the settings and applies DSP switches, talk mode and devices immediately.
    /// Log level and the push-to-talk key are applied by the app shell.
    pub async fn update_settings(&self, mut settings: Settings) -> EngineResult<Settings> {
        self.inner.migrate_audio_devices();
        let previous = {
            let store = lock(&self.inner.store);
            let previous = store.settings().map_err(store_error)?;
            // The engine keeps the install report state (issue #908); an older copy of the
            // record must not bring back an event that was already sent.
            settings
                .telemetry_install_pending
                .clone_from(&previous.telemetry_install_pending);
            settings
                .last_run_version
                .clone_from(&previous.last_run_version);
            // The engine keeps the own sounds with their files (#1113).
            settings.sounds.custom.clone_from(&previous.sounds.custom);
            store.save_settings(&settings).map_err(store_error)?;
            previous
        };
        if settings.telemetry_install && !previous.telemetry_install {
            self.inner.telemetry_install_switched_on();
        }
        self.inner
            .events
            .read_aloud()
            .apply_settings(&self.inner.rt, &settings.read_aloud);
        {
            // A channel audio profile in effect keeps overriding its values (issue #171).
            let mut core = lock(&self.inner.core);
            let profile = core.channel_audio.map(|a| a.profile);
            let before = effective_settings(&previous, profile.as_ref());
            let after = effective_settings(&settings, profile.as_ref());
            apply_dsp(
                &self.inner.controls,
                &after,
                self.inner.echo_cancellation_mode(),
            );
            if before.low_latency != after.low_latency {
                core.set_low_latency(after.low_latency);
            }
        }
        if previous.preview_cache_days != settings.preview_cache_days
            || previous.history_max_age_days != settings.history_max_age_days
        {
            self.run_maintenance_in_background();
        }
        if previous.camera_show != settings.camera_show
            || previous.camera_data_saver != settings.camera_data_saver
        {
            self.camera_settings_changed(&settings);
        }
        if previous.now_playing != settings.now_playing {
            self.now_playing_set_enabled(settings.now_playing);
        }
        self.other_apps().settings_changed(&settings);
        if previous.now_gaming != settings.now_gaming {
            self.now_gaming_set_enabled(settings.now_gaming);
        }
        if previous.allow_direct_connections != settings.allow_direct_connections {
            self.direct()
                .consent_changed(settings.allow_direct_connections);
        }
        if previous.files_receive != settings.files_receive
            || previous.files_max_size != settings.files_max_size
            || previous.p2p_mode != settings.p2p_mode
        {
            self.files_settings_changed();
        }
        // Consent alone can take the last camera path away (`direct_only` with direct
        // connections turned off, FR-8.4). A mode change was the only refresh before, so the
        // button stayed enabled after the switch.
        if previous.p2p_mode != settings.p2p_mode
            || previous.allow_direct_connections != settings.allow_direct_connections
        {
            self.camera_availability_refresh_all();
        }
        #[cfg(feature = "positional")]
        if previous.positional != settings.positional {
            self.positional_configure(&settings.positional);
        }
        #[cfg(feature = "mumble-plugins")]
        if previous.mumble_plugins_allowed != settings.mumble_plugins_allowed
            && let Some(plugins) = self.inner.mumble_plugins.get()
        {
            // Off returns once every helper process is gone (FR-19.5).
            plugins.set_allowed(settings.mumble_plugins_allowed).await;
        }
        if settings.talk_mode != TalkMode::PushToTalk {
            self.inner.controls.set_ptt_pressed(false);
        }
        if previous.output_volume_percent != settings.output_volume_percent
            && let Some(audio) = &lock(&self.inner.core).audio
        {
            audio.set_output_volume_percent(settings.output_volume_percent);
        }
        if previous.input_device != settings.input_device
            || previous.output_device != settings.output_device
        {
            let inner = self.inner.clone();
            let (input, output) = (
                settings.input_device.clone(),
                settings.output_device.clone(),
            );
            self.inner
                .rt
                .spawn_blocking(move || {
                    let core = lock(&inner.core);
                    match &core.audio {
                        Some(audio) => audio.set_devices(input, output),
                        None => Ok(()),
                    }
                })
                .await
                .map_err(|e| EngineError::internal(e.to_string()))??;
        }
        Ok(settings)
    }
}

#[cfg(test)]
pub(in crate::session) mod tests {
    use super::*;
    use crate::session::{PasswordChange, ServerFields};

    pub(super) fn fields(label: &str, address: &str, username: &str) -> ServerFields {
        ServerFields {
            label: label.into(),
            address: address.into(),
            port: 64738,
            username: username.into(),
            password: PasswordChange::Keep,
        }
    }

    /// The phone system cancels the echo (FR-5.25): the engine's canceller stays off, noise
    /// suppression and automatic gain follow the settings as on desktop.
    #[test]
    fn system_echo_cancellation_keeps_the_engine_canceller_off() {
        let controls = DspControls::default();
        let settings = Settings::default();
        assert!(settings.echo_cancellation);
        apply_dsp(&controls, &settings, EchoCancellationMode::Engine);
        assert!(controls.echo_cancellation());
        apply_dsp(&controls, &settings, EchoCancellationMode::System);
        assert!(!controls.echo_cancellation());
        assert!(controls.noise_suppression() && controls.auto_gain());
        let quiet = Settings {
            noise_suppression: false,
            auto_gain: false,
            ..settings
        };
        apply_dsp(&controls, &quiet, EchoCancellationMode::System);
        assert!(!controls.noise_suppression() && !controls.auto_gain());
    }

    /// FR-20.1 and FR-20.2: the system echo reference is off by default, follows its setting, and
    /// is never asked for where the system cancels the echo itself.
    #[test]
    fn system_echo_reference_follows_its_setting() {
        let controls = DspControls::default();
        let settings = Settings::default();
        apply_dsp(&controls, &settings, EchoCancellationMode::Engine);
        assert!(!controls.system_echo_reference());
        let wanted = Settings {
            system_echo_reference: true,
            ..settings
        };
        apply_dsp(&controls, &wanted, EchoCancellationMode::Engine);
        assert!(controls.system_echo_reference());
        apply_dsp(&controls, &wanted, EchoCancellationMode::System);
        assert!(!controls.system_echo_reference());
    }

    /// The Settings choices (FR-3.65) select their libraries; Light runs at its fixed strength.
    #[test]
    fn each_noise_choice_selects_its_backend() {
        let controls = DspControls::default();
        apply_dsp(
            &controls,
            &Settings::default(),
            EchoCancellationMode::Engine,
        );
        assert_eq!(controls.noise_backend(), DspBackend::Nnnoiseless);

        for (choice, backend) in [
            (NoiseBackend::Light, DspBackend::Sonora),
            (NoiseBackend::Advanced, DspBackend::Rnnoise),
            (NoiseBackend::Standard, DspBackend::Nnnoiseless),
        ] {
            let settings = Settings {
                noise_suppression_backend: choice,
                ..Settings::default()
            };
            apply_dsp(&controls, &settings, EchoCancellationMode::Engine);
            assert_eq!(controls.noise_backend(), backend);
        }
        assert_eq!(controls.suppression_level(), DspSuppressionLevel::Moderate);
    }

    pub(in crate::session) async fn engine() -> (tempfile::TempDir, Engine) {
        let dir = tempfile::tempdir().expect("tempdir");
        let (engine, _rx) = Engine::new(
            dir.path(),
            crate::SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        (dir, engine)
    }
}
