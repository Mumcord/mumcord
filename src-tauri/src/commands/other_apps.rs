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

#[tauri::command]
#[specta::specta]
pub fn other_apps_availability(engine: State<'_, Engine>) -> ApiResult<OtherAppsAvailability> {
    Ok(match engine.other_apps_availability() {
        EngineAvailability::Available => OtherAppsAvailability::Available,
        EngineAvailability::NotOnThisSystem => OtherAppsAvailability::NotOnThisSystem,
        EngineAvailability::NoSoundServer => OtherAppsAvailability::NoSoundServer,
    })
}

/// The applications that have sound right now, playing ones first.
#[tauri::command]
#[specta::specta]
pub async fn other_apps_running(engine: State<'_, Engine>) -> ApiResult<Vec<RunningApp>> {
    Ok(engine
        .other_apps_running()
        .await
        .into_iter()
        .map(
            |EngineApp {
                 name,
                 program,
                 playing,
             }| RunningApp {
                name,
                program,
                playing,
            },
        )
        .collect())
}

/// Who talks in the own voice channel (FR-28.3 – FR-28.6): other people, and the user. Both
/// false without voice or while deafened. Sent by the same logic as the video ducking; the
/// engine adds the release delay and the fades.
#[tauri::command]
#[specta::specta]
pub fn other_apps_set_talking(engine: State<'_, Engine>, others: bool, me: bool) -> ApiResult<()> {
    engine.other_apps_set_talking(others, me);
    Ok(())
}
