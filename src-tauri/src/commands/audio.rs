//! Audio devices and the microphone test (FR-1.4, §6).

use mumcord_engine::echo_reference::{
    SystemEchoReferenceStatus as EngineEchoStatus,
    SystemEchoReferenceUnavailable as EngineEchoUnavailable,
};
use mumcord_engine::{
    AudioDeviceList, AudioDeviceView, Engine, MicTestDevices as EngineMicTestDevices,
    MicTestPhase as EnginePhase,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use super::types::ApiResult;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct AudioDevices {
    pub inputs: Vec<AudioDevice>,
    pub outputs: Vec<AudioDevice>,
}

/// Device list changed (hot-plug).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct AudioDevicesChanged {
    pub devices: AudioDevices,
}

/// The chosen device is gone and the system default plays in its place.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceFallback {
    /// `true` for the microphone, `false` for the speakers.
    pub input: bool,
}

/// The selected noise suppression is too slow for this computer right now and the standard one
/// stands in (issue #753).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
pub struct NoiseSuppressionFallback;

/// The highest bitrate the bitrate slider can reach changed (FR-2.64), e.g. on connecting or
/// when the voice server changes. `null` without a voice server: show "depends on server".
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct BitrateMaxChanged {
    pub kbps: Option<u32>,
}

/// Processed input level, about 20 times per second while the mic test runs or while connected.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct MicLevel {
    /// 0.0 (silence) to 1.0 (full scale).
    pub level: f32,
}

impl From<AudioDeviceView> for AudioDevice {
    fn from(v: AudioDeviceView) -> Self {
        Self {
            id: v.id,
            name: v.name,
            is_default: v.is_default,
        }
    }
}

impl From<AudioDeviceList> for AudioDevices {
    fn from(v: AudioDeviceList) -> Self {
        Self {
            inputs: v.inputs.into_iter().map(AudioDevice::from).collect(),
            outputs: v.outputs.into_iter().map(AudioDevice::from).collect(),
        }
    }
}

#[tauri::command]
pub async fn audio_devices(engine: State<'_, Engine>) -> ApiResult<AudioDevices> {
    Ok(engine.audio_devices().await?.into())
}

/// Highest bitrate in kbit/s the bitrate slider can reach (FR-2.64); `null` without a voice
/// server. Follow `BitrateMaxChanged` afterwards.
#[tauri::command]
pub fn bitrate_max(engine: State<'_, Engine>) -> ApiResult<Option<u32>> {
    Ok(engine.bitrate_max().map(|b| b / 1000))
}

/// How "Also remove other apps' sound" is doing (specs/20, FR-20.13).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "snake_case")]
pub enum SystemEchoReferenceState {
    /// Switched off, or switched on and not started yet (not connected, or just starting).
    Off,
    /// The system sound is being removed from the microphone.
    Active,
    /// Switched on, but the capture does not work; only Mumcord's own sound is removed.
    Fallback,
    /// The system has not allowed the capture (macOS).
    PermissionNeeded,
    /// It cannot work here or with the current settings; see `reason`.
    Unavailable,
}

/// Why "Also remove other apps' sound" cannot be used.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "snake_case")]
pub enum SystemEchoReferenceReason {
    NoPipewire,
    OsTooOld,
    UnsupportedPlatform,
    LowLatency,
    EchoCancellationOff,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct SystemEchoReferenceStatus {
    pub state: SystemEchoReferenceState,
    /// Set exactly when `state` is `unavailable`.
    pub reason: Option<SystemEchoReferenceReason>,
}

impl From<EngineEchoStatus> for SystemEchoReferenceStatus {
    fn from(status: EngineEchoStatus) -> Self {
        let (state, reason) = match status {
            EngineEchoStatus::Off => (SystemEchoReferenceState::Off, None),
            EngineEchoStatus::Active => (SystemEchoReferenceState::Active, None),
            EngineEchoStatus::Fallback => (SystemEchoReferenceState::Fallback, None),
            EngineEchoStatus::PermissionNeeded => {
                (SystemEchoReferenceState::PermissionNeeded, None)
            }
            EngineEchoStatus::Unavailable(reason) => (
                SystemEchoReferenceState::Unavailable,
                Some(match reason {
                    EngineEchoUnavailable::NoPipewire => SystemEchoReferenceReason::NoPipewire,
                    EngineEchoUnavailable::OsTooOld => SystemEchoReferenceReason::OsTooOld,
                    EngineEchoUnavailable::UnsupportedPlatform => {
                        SystemEchoReferenceReason::UnsupportedPlatform
                    }
                    EngineEchoUnavailable::LowLatency => SystemEchoReferenceReason::LowLatency,
                    EngineEchoUnavailable::EchoCancellationOff => {
                        SystemEchoReferenceReason::EchoCancellationOff
                    }
                }),
            ),
        };
        Self { state, reason }
    }
}

/// The capture behind "Also remove other apps' sound" started, stopped working or recovered.
/// Changes of the settings it depends on are not announced: ask again after saving them.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct SystemEchoReferenceChanged {
    pub status: SystemEchoReferenceStatus,
}

/// How "Also remove other apps' sound" is doing right now. Follow `SystemEchoReferenceChanged`
/// afterwards, and ask again after changing echo cancellation, low-latency mode or the option
/// itself.
#[tauri::command]
pub async fn system_echo_reference_status(
    engine: State<'_, Engine>,
) -> ApiResult<SystemEchoReferenceStatus> {
    Ok(engine.system_echo_reference_status().into())
}

/// Asks macOS for the "System Audio Recording Only" permission that "Also remove other apps'
/// sound" needs, so the system prompt appears now, right after the user turned the option on and
/// confirmed Mumcord's explanation, and never later on connect (FR-20.16). Does nothing on other
/// systems.
#[tauri::command]
pub fn system_echo_reference_request_permission() -> ApiResult<()> {
    mumcord_engine::echo_reference::request_permission();
    Ok(())
}

/// Opens the macOS System Settings page where the permission for "Also remove other apps'
/// sound" is granted ("macOS has not allowed this yet."). Does nothing on other systems.
#[tauri::command]
pub fn system_echo_reference_open_permission_settings() -> ApiResult<()> {
    #[cfg(target_os = "macos")]
    crate::browser::open_url(mumcord_engine::echo_reference::PERMISSION_SETTINGS_URL).map_err(
        |e| super::types::ApiError::new(super::types::ErrorCode::Internal, e.to_string()),
    )?;
    Ok(())
}

/// Devices a microphone test runs on instead of the stored ones (wizard rerun, #149).
/// They are not saved.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MicTestDevices {
    pub input_device: Option<String>,
    pub output_device: Option<String>,
}

impl From<MicTestDevices> for EngineMicTestDevices {
    fn from(devices: MicTestDevices) -> Self {
        Self {
            input: devices.input_device,
            output: devices.output_device,
        }
    }
}

/// Records up to 5 s of processed own voice with level metering, then plays it back.
/// Voice of a connected session pauses meanwhile. `devices` tests devices that are not saved
/// yet, e.g. a microphone picked in the wizard rerun (#149).
#[tauri::command]
pub async fn mic_test_start(
    engine: State<'_, Engine>,
    devices: Option<MicTestDevices>,
) -> ApiResult<()> {
    Ok(engine.mic_test_start(devices.map(Into::into)).await?)
}

/// Plays a short sound on the output device ("Test sound" in the output popover).
#[tauri::command]
pub fn audio_test_sound(engine: State<'_, Engine>) -> ApiResult<()> {
    engine.audio_test_sound();
    Ok(())
}

/// Plays the connect sound of `theme` ("Preview" next to the sound theme, #325), also before the
/// theme is saved. Only audible while voice audio runs.
#[tauri::command]
pub fn audio_preview_sound_theme(
    engine: State<'_, Engine>,
    theme: super::settings::SoundTheme,
) -> ApiResult<()> {
    engine.preview_sound_theme(theme.into());
    Ok(())
}

/// Plays the sound of one event in the saved theme (the ▶ preview of Settings → Notifications,
/// #1114, #1115). A new preview stops the previous one; only audible while voice audio runs.
#[tauri::command]
pub fn audio_preview_event_sound(
    engine: State<'_, Engine>,
    event: super::events::NotifyEvent,
) -> ApiResult<()> {
    engine.preview_event_sound(event.into());
    Ok(())
}

/// Ends the test wherever it is (recording or playback).
#[tauri::command]
pub fn mic_test_stop(engine: State<'_, Engine>) -> ApiResult<()> {
    engine.mic_test_stop();
    Ok(())
}

/// Phase of the mic test: `recording`, then `playing` the recording back, then `done`;
/// `failed` when the test could not start.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum MicTestPhase {
    Recording,
    Playing,
    Done,
    Failed,
}

impl From<EnginePhase> for MicTestPhase {
    fn from(v: EnginePhase) -> Self {
        match v {
            EnginePhase::Recording => Self::Recording,
            EnginePhase::Playing => Self::Playing,
            EnginePhase::Done => Self::Done,
            EnginePhase::Failed => Self::Failed,
        }
    }
}

/// The mic test changed phase.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct MicTestPhaseChanged {
    pub phase: MicTestPhase,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestApp;

    fn device(id: &str, is_default: bool) -> AudioDeviceView {
        AudioDeviceView {
            id: id.into(),
            name: format!("{id} name"),
            is_default,
        }
    }

    #[test]
    fn device_lists_keep_inputs_and_outputs_apart() {
        let devices = AudioDevices::from(AudioDeviceList {
            inputs: vec![device("mic", true)],
            outputs: vec![device("speakers", false), device("headset", true)],
        });
        assert_eq!(
            devices.inputs,
            [AudioDevice {
                id: "mic".into(),
                name: "mic name".into(),
                is_default: true,
            }]
        );
        let outputs: Vec<(&str, bool)> = devices
            .outputs
            .iter()
            .map(|d| (d.id.as_str(), d.is_default))
            .collect();
        assert_eq!(outputs, [("speakers", false), ("headset", true)]);
    }

    #[test]
    fn echo_reference_states_carry_their_reason() {
        use SystemEchoReferenceReason as R;
        use SystemEchoReferenceState as S;
        for (engine, state) in [
            (EngineEchoStatus::Off, S::Off),
            (EngineEchoStatus::Active, S::Active),
            (EngineEchoStatus::Fallback, S::Fallback),
            (EngineEchoStatus::PermissionNeeded, S::PermissionNeeded),
        ] {
            assert_eq!(
                SystemEchoReferenceStatus::from(engine),
                SystemEchoReferenceStatus {
                    state,
                    reason: None
                }
            );
        }
        for (engine, reason) in [
            (EngineEchoUnavailable::NoPipewire, R::NoPipewire),
            (EngineEchoUnavailable::OsTooOld, R::OsTooOld),
            (
                EngineEchoUnavailable::UnsupportedPlatform,
                R::UnsupportedPlatform,
            ),
            (EngineEchoUnavailable::LowLatency, R::LowLatency),
            (
                EngineEchoUnavailable::EchoCancellationOff,
                R::EchoCancellationOff,
            ),
        ] {
            assert_eq!(
                SystemEchoReferenceStatus::from(EngineEchoStatus::Unavailable(engine)),
                SystemEchoReferenceStatus {
                    state: S::Unavailable,
                    reason: Some(reason)
                }
            );
        }
    }

    #[test]
    fn mic_test_choices_and_phases_map_one_to_one() {
        let devices = EngineMicTestDevices::from(MicTestDevices {
            input_device: Some("mic".into()),
            output_device: None,
        });
        assert_eq!(devices.input.as_deref(), Some("mic"));
        assert_eq!(devices.output, None);
        for (engine, phase) in [
            (EnginePhase::Recording, MicTestPhase::Recording),
            (EnginePhase::Playing, MicTestPhase::Playing),
            (EnginePhase::Done, MicTestPhase::Done),
            (EnginePhase::Failed, MicTestPhase::Failed),
        ] {
            assert_eq!(MicTestPhase::from(engine), phase);
        }
    }

    #[test]
    fn without_a_connection_there_is_no_bitrate_limit_and_no_echo_reference() {
        let t = TestApp::new();
        assert_eq!(bitrate_max(t.engine()), Ok(None));
        let status = t
            .block_on(system_echo_reference_status(t.engine()))
            .expect("status");
        assert_ne!(status.state, SystemEchoReferenceState::Active);
        // Stopping a test that never ran is harmless.
        assert_eq!(mic_test_stop(t.engine()), Ok(()));
        assert_eq!(system_echo_reference_open_permission_settings(), Ok(()));
    }

    #[test]
    fn mic_test_devices_pass_to_the_engine_unchanged() {
        let devices: EngineMicTestDevices = MicTestDevices {
            input_device: Some("usb-mic".into()),
            output_device: None,
        }
        .into();
        assert_eq!(devices.input.as_deref(), Some("usb-mic"));
        assert_eq!(devices.output, None);
    }
}
