//! What Mumcord does for a Mumble plugin in phase B (spec 19, FR-19.40 … FR-19.48): actions on
//! the user's behalf, Mumble's settings, plugin data and sound samples. The manager has already
//! checked the plugin's switches and rate limits ([`super::gate`]); this module carries the
//! request out through the same engine commands the UI uses, so server permissions, UI updates
//! and the stored settings behave exactly as if the user had done it.
//!
//! Runs on a thread of the plugin's supervisor, never on an async or audio thread. Async engine
//! commands are waited for at most [`ACTION_WAIT`], below the plugin's own one-second limit.

use std::path::Path;
use std::time::Duration;

use mumcord_mumble_plugins::abi;
use mumcord_mumble_plugins::protocol::{
    ApiError, ApiRequest, ApiResponse, SettingKind, SettingValue, TransmissionMode,
};
use mumcord_store::{Settings, TalkMode};
use tokio::runtime::Handle as Runtime;

use mumcord_audio::dsp::DspControls;

use crate::session::{EngineError, ErrorKind, WeakEngine};
use crate::{Engine, plugin_sounds};

use super::sessions::Sessions;

/// How long an async engine command may take before the plugin hears it failed.
const ACTION_WAIT: Duration = Duration::from_millis(800);
/// Largest sound file a plugin may play (FR-19.42). The sound path has its own, lower limits;
/// a file over them is an invalid sample as well.
const MAX_SAMPLE_BYTES: u64 = 10 * 1024 * 1024;
/// Upstream's maximum `playSample` volume (FR-19.42).
const MAX_SAMPLE_VOLUME: f32 = 1.2;
/// Mumcord's own voice-activation threshold range in dBFS (FR-1.57).
const MIN_THRESHOLD_DBFS: i32 = -60;
/// Upstream's voice-activation thresholds are levels from 0 (-96 dBFS) to 1 (0 dBFS).
const LEVEL_FLOOR_DBFS: f64 = -96.0;
/// Most metres a positional distance may be, as in the settings page.
const MAX_DISTANCE_M: f64 = 1000.0;

/// Carries out the phase B requests of one engine.
pub(crate) struct Actions {
    pub(crate) engine: WeakEngine,
    pub(crate) rt: Runtime,
    pub(crate) controls: std::sync::Arc<DspControls>,
}

fn engine_error(error: &EngineError) -> ApiError {
    match error.kind {
        ErrorKind::NotFound => ApiError::UserNotFound,
        _ => ApiError::Generic,
    }
}

fn done(result: Result<(), ApiError>) -> ApiResponse {
    result.map_or_else(ApiResponse::Error, |()| ApiResponse::Ok)
}

impl Actions {
    pub(crate) fn act(
        &self,
        sessions: &Sessions,
        plugin_id: &str,
        request: ApiRequest,
    ) -> ApiResponse {
        let Some(engine) = self.engine.upgrade() else {
            return ApiResponse::Error(ApiError::Generic);
        };
        let server = |connection: i32| {
            sessions
                .server_of(connection)
                .ok_or(ApiError::ConnectionNotFound)
        };
        use ApiRequest as R;
        match request {
            R::RequestLocalUserTransmissionMode { mode } => {
                done(self.set_talk_mode(&engine, sessions, mode))
            }
            R::RequestUserMove {
                connection,
                user,
                channel,
                password: _,
            } => done(server(connection).and_then(|server_id| {
                let channel = u32::try_from(channel).map_err(|_| ApiError::ChannelNotFound)?;
                self.wait(engine.person_move(server_id, user, channel))
                    .map(|_| ())
            })),
            R::RequestMicrophoneActivationOverwrite { activate } => {
                // Upstream's overwrite transmits whatever the mode says; Mumcord's nearest
                // control is a held push-to-talk key, which the UI shows as such.
                self.controls.set_ptt_pressed(activate);
                ApiResponse::Ok
            }
            R::RequestLocalMute {
                connection,
                user,
                muted,
            } => done(server(connection).and_then(|server_id| {
                if sessions.local_user(connection) == Some(user) {
                    return Err(ApiError::InvalidMuteTarget);
                }
                engine
                    .person_set_local_mute(server_id, user, muted)
                    .map_err(|e| engine_error(&e))
            })),
            R::RequestLocalUserMute { muted } => {
                done(engine.set_self_mute(muted).map_err(|e| engine_error(&e)))
            }
            R::RequestLocalUserDeaf { deafened } => {
                done(engine.set_self_deaf(deafened).map_err(|e| engine_error(&e)))
            }
            R::RequestSetLocalUserComment {
                connection,
                comment,
            } => done(
                server(connection)
                    .and_then(|server_id| self.wait(engine.set_own_comment(server_id, comment))),
            ),
            R::GetMumbleSetting { key, kind } => match engine.settings() {
                Ok(settings) => {
                    get_setting(&settings, key, kind).unwrap_or_else(ApiResponse::Error)
                }
                Err(_) => ApiResponse::Error(ApiError::Internal),
            },
            R::SetMumbleSetting { key, value } => {
                done(self.set_setting(&engine, sessions, key, value))
            }
            R::SendData {
                connection,
                users,
                data,
                data_id,
            } => done(sessions.send_data(connection, &users, &data_id, data)),
            R::PlaySample { path, volume } => {
                done(play_sample(&engine, plugin_id, Path::new(&path), volume))
            }
            _ => ApiResponse::Error(ApiError::Internal),
        }
    }

    /// Waits for an async engine command, at most [`ACTION_WAIT`].
    fn wait<T>(
        &self,
        command: impl Future<Output = Result<T, EngineError>>,
    ) -> Result<T, ApiError> {
        self.rt
            .block_on(async { tokio::time::timeout(ACTION_WAIT, command).await })
            .map_err(|_| ApiError::Generic)?
            .map_err(|e| engine_error(&e))
    }

    fn set_setting(
        &self,
        engine: &Engine,
        sessions: &Sessions,
        key: i32,
        value: SettingValue,
    ) -> Result<(), ApiError> {
        let mut settings = engine.settings().map_err(|_| ApiError::Internal)?;
        change_setting(&mut settings, key, value)?;
        self.save(engine, sessions, settings)
    }

    fn set_talk_mode(
        &self,
        engine: &Engine,
        sessions: &Sessions,
        mode: TransmissionMode,
    ) -> Result<(), ApiError> {
        let mut settings = engine.settings().map_err(|_| ApiError::Internal)?;
        settings.talk_mode = match mode {
            TransmissionMode::Continuous => TalkMode::Continuous,
            TransmissionMode::VoiceActivation => TalkMode::VoiceActivation,
            TransmissionMode::PushToTalk => TalkMode::PushToTalk,
        };
        self.save(engine, sessions, settings)
    }

    /// Stores and applies changed settings like the settings page does, and tells the app so
    /// the page shows them.
    fn save(
        &self,
        engine: &Engine,
        sessions: &Sessions,
        settings: Settings,
    ) -> Result<(), ApiError> {
        self.wait(engine.update_settings(settings))?;
        sessions.settings_changed();
        Ok(())
    }
}

/// Upstream's level (0 … 1) of a threshold in dBFS.
fn level_of(dbfs: i32) -> f64 {
    (1.0 - f64::from(dbfs) / LEVEL_FLOOR_DBFS).clamp(0.0, 1.0)
}

/// Reads one of upstream's settings keys (FR-19.48). Only the keys Mumcord has a setting of the
/// same meaning for are answered: the voice-activation speech threshold and the two positional
/// distances. Voice hold, the silence threshold, bloom and minimum volume have no counterpart.
pub(crate) fn get_setting(
    settings: &Settings,
    key: i32,
    kind: SettingKind,
) -> Result<ApiResponse, ApiError> {
    let value = match key {
        abi::SK_AUDIO_INPUT_VAD_SPEECH_THRESHOLD => level_of(settings.voice_threshold_dbfs),
        abi::SK_AUDIO_OUTPUT_PA_MINIMUM_DISTANCE => f64::from(settings.positional.min_distance),
        abi::SK_AUDIO_OUTPUT_PA_MAXIMUM_DISTANCE => f64::from(settings.positional.max_distance),
        _ => return Err(ApiError::UnknownSettingsKey),
    };
    match kind {
        SettingKind::Double => Ok(ApiResponse::Double(value)),
        _ => Err(ApiError::WrongSettingsType),
    }
}

/// Changes one of upstream's settings keys, range-checked like user input (FR-19.48).
pub(crate) fn change_setting(
    settings: &mut Settings,
    key: i32,
    value: SettingValue,
) -> Result<(), ApiError> {
    if !matches!(
        key,
        abi::SK_AUDIO_INPUT_VAD_SPEECH_THRESHOLD
            | abi::SK_AUDIO_OUTPUT_PA_MINIMUM_DISTANCE
            | abi::SK_AUDIO_OUTPUT_PA_MAXIMUM_DISTANCE
    ) {
        return Err(ApiError::UnknownSettingsKey);
    }
    let SettingValue::Double(value) = value else {
        return Err(ApiError::WrongSettingsType);
    };
    if !value.is_finite() {
        return Err(ApiError::Generic);
    }
    let positional = &mut settings.positional;
    match key {
        abi::SK_AUDIO_INPUT_VAD_SPEECH_THRESHOLD => {
            if !(0.0..=1.0).contains(&value) {
                return Err(ApiError::Generic);
            }
            #[allow(clippy::cast_possible_truncation, reason = "range checked above")]
            let dbfs = (LEVEL_FLOOR_DBFS * (1.0 - value)).round() as i32;
            if dbfs < MIN_THRESHOLD_DBFS {
                return Err(ApiError::Generic);
            }
            settings.voice_threshold_dbfs = dbfs;
        }
        abi::SK_AUDIO_OUTPUT_PA_MINIMUM_DISTANCE => {
            let max = f64::from(positional.max_distance);
            if !(0.0..=max - 1.0).contains(&value) {
                return Err(ApiError::Generic);
            }
            #[allow(clippy::cast_possible_truncation, reason = "range checked above")]
            let value = value as f32;
            positional.min_distance = value;
        }
        _ => {
            let min = f64::from(positional.min_distance);
            if !(min + 1.0..=MAX_DISTANCE_M).contains(&value) {
                return Err(ApiError::Generic);
            }
            #[allow(clippy::cast_possible_truncation, reason = "range checked above")]
            let value = value as f32;
            positional.max_distance = value;
        }
    }
    Ok(())
}

/// Plays a sound file through the notification sound path, never into the microphone
/// (FR-19.42). The file is read and checked here so the plugin learns at once whether it is
/// playable.
fn play_sample(engine: &Engine, plugin_id: &str, path: &Path, volume: f32) -> Result<(), ApiError> {
    if !volume.is_finite() || !(0.0..=MAX_SAMPLE_VOLUME).contains(&volume) {
        return Err(ApiError::Generic);
    }
    let meta = std::fs::metadata(path).map_err(|_| ApiError::InvalidSample)?;
    if !meta.is_file() || meta.len() > MAX_SAMPLE_BYTES {
        return Err(ApiError::InvalidSample);
    }
    plugin_sounds::decode_file(path).map_err(|_| ApiError::InvalidSample)?;
    engine.events().sounds().plugin_sounds().play(
        &format!("mumble-plugin:{plugin_id}"),
        path.to_path_buf(),
        volume,
    );
    Ok(())
}

#[cfg(test)]
#[path = "actions_tests.rs"]
mod actions_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_settings_with_the_same_meaning_are_answered() {
        let mut settings = Settings {
            voice_threshold_dbfs: -48,
            ..Settings::default()
        };
        settings.positional.min_distance = 2.0;
        settings.positional.max_distance = 30.0;
        let double = |key| get_setting(&settings, key, SettingKind::Double);
        assert_eq!(
            double(abi::SK_AUDIO_INPUT_VAD_SPEECH_THRESHOLD),
            Ok(ApiResponse::Double(0.5))
        );
        assert_eq!(
            double(abi::SK_AUDIO_OUTPUT_PA_MINIMUM_DISTANCE),
            Ok(ApiResponse::Double(2.0))
        );
        assert_eq!(
            double(abi::SK_AUDIO_OUTPUT_PA_MAXIMUM_DISTANCE),
            Ok(ApiResponse::Double(30.0))
        );
        for key in [
            abi::SK_AUDIO_INPUT_VOICE_HOLD,
            abi::SK_AUDIO_INPUT_VAD_SILENCE_THRESHOLD,
            abi::SK_AUDIO_OUTPUT_PA_BLOOM,
            abi::SK_AUDIO_OUTPUT_PA_MINIMUM_VOLUME,
            abi::SK_INVALID,
            99,
        ] {
            assert_eq!(double(key), Err(ApiError::UnknownSettingsKey), "{key}");
        }
        assert_eq!(
            get_setting(
                &settings,
                abi::SK_AUDIO_OUTPUT_PA_MINIMUM_DISTANCE,
                SettingKind::Int
            ),
            Err(ApiError::WrongSettingsType)
        );
    }

    #[test]
    fn changed_settings_are_range_checked_like_user_input() {
        let mut settings = Settings::default();
        settings.positional.min_distance = 2.0;
        settings.positional.max_distance = 30.0;
        let mut set = |key, value| change_setting(&mut settings, key, value);
        assert_eq!(
            set(
                abi::SK_AUDIO_INPUT_VAD_SPEECH_THRESHOLD,
                SettingValue::Double(0.75)
            ),
            Ok(())
        );
        assert_eq!(
            set(
                abi::SK_AUDIO_INPUT_VAD_SPEECH_THRESHOLD,
                SettingValue::Double(0.1)
            ),
            Err(ApiError::Generic),
            "below -60 dBFS"
        );
        assert_eq!(
            set(
                abi::SK_AUDIO_OUTPUT_PA_MAXIMUM_DISTANCE,
                SettingValue::Double(5000.0)
            ),
            Err(ApiError::Generic)
        );
        assert_eq!(
            set(
                abi::SK_AUDIO_OUTPUT_PA_MINIMUM_DISTANCE,
                SettingValue::Double(29.5)
            ),
            Err(ApiError::Generic),
            "minimum must stay 1 m below the maximum"
        );
        assert_eq!(
            set(
                abi::SK_AUDIO_OUTPUT_PA_MAXIMUM_DISTANCE,
                SettingValue::Double(f64::NAN)
            ),
            Err(ApiError::Generic)
        );
        assert_eq!(
            set(
                abi::SK_AUDIO_OUTPUT_PA_MAXIMUM_DISTANCE,
                SettingValue::Int(40)
            ),
            Err(ApiError::WrongSettingsType)
        );
        assert_eq!(
            set(abi::SK_AUDIO_OUTPUT_PA_BLOOM, SettingValue::Double(0.5)),
            Err(ApiError::UnknownSettingsKey)
        );
        assert_eq!(
            set(
                abi::SK_AUDIO_OUTPUT_PA_MAXIMUM_DISTANCE,
                SettingValue::Double(50.0)
            ),
            Ok(())
        );
        assert_eq!(settings.voice_threshold_dbfs, -24);
        assert!((settings.positional.max_distance - 50.0).abs() < f32::EPSILON);
    }
}
