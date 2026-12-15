//! Lowering other applications while people talk (spec 28).

use mumcord_engine::Engine;
use mumcord_engine::other_apps::{
    OtherAppsAvailability as EngineAvailability, RunningApp as EngineApp,
};
use serde::Serialize;
use specta::Type;
use tauri::State;

use super::types::ApiResult;

/// Whether other applications can be lowered on this system (FR-28.20).
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum OtherAppsAvailability {
    Available,
    /// macOS, FreeBSD: the system offers no way to change another app's volume.
    NotOnThisSystem,
    /// Linux without a PipeWire or PulseAudio server.
    NoSoundServer,
}

/// An application with sound right now (the exclusions list, spec 28 section 5.2).
#[derive(Serialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct RunningApp {
    /// The name the system shows; what "Add" puts on the list.
    pub name: String,
    /// The program's file name, or empty.
    pub program: String,
    /// Playing right now, not paused.
    pub playing: bool,
}

impl From<EngineAvailability> for OtherAppsAvailability {
    fn from(availability: EngineAvailability) -> Self {
        match availability {
            EngineAvailability::Available => Self::Available,
            EngineAvailability::NotOnThisSystem => Self::NotOnThisSystem,
            EngineAvailability::NoSoundServer => Self::NoSoundServer,
        }
    }
}

impl From<EngineApp> for RunningApp {
    fn from(
        EngineApp {
            name,
            program,
            playing,
        }: EngineApp,
    ) -> Self {
        Self {
            name,
            program,
            playing,
        }
    }
}

#[tauri::command]
pub fn other_apps_availability(engine: State<'_, Engine>) -> ApiResult<OtherAppsAvailability> {
    Ok(engine.other_apps_availability().into())
}

/// The applications that have sound right now, playing ones first.
#[tauri::command]
pub async fn other_apps_running(engine: State<'_, Engine>) -> ApiResult<Vec<RunningApp>> {
    Ok(engine
        .other_apps_running()
        .await
        .into_iter()
        .map(Into::into)
        .collect())
}

/// Who talks in the own voice channel (FR-28.3 – FR-28.6): other people, and the user. Both
/// false without voice or while deafened. Sent by the same logic as the video ducking; the
/// engine adds the release delay and the fades.
#[tauri::command]
pub fn other_apps_set_talking(engine: State<'_, Engine>, others: bool, me: bool) -> ApiResult<()> {
    engine.other_apps_set_talking(others, me);
    Ok(())
}

// The commands themselves talk to the system's sound server (they would lower the apps of the
// machine running the tests), so only the conversions are tested here.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_availability_has_its_own_answer() {
        assert_eq!(
            OtherAppsAvailability::from(EngineAvailability::Available),
            OtherAppsAvailability::Available
        );
        assert_eq!(
            OtherAppsAvailability::from(EngineAvailability::NotOnThisSystem),
            OtherAppsAvailability::NotOnThisSystem
        );
        assert_eq!(
            OtherAppsAvailability::from(EngineAvailability::NoSoundServer),
            OtherAppsAvailability::NoSoundServer
        );
    }

    #[test]
    fn a_running_app_keeps_name_program_and_sound() {
        let app = RunningApp::from(EngineApp {
            name: "Firefox".into(),
            program: "firefox".into(),
            playing: true,
        });
        assert_eq!(
            app,
            RunningApp {
                name: "Firefox".into(),
                program: "firefox".into(),
                playing: true,
            }
        );
    }
}
