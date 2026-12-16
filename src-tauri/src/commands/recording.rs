//! Call recordings (spec 26): start, stop, the status for the recording strip, the
//! "Recording saved" message and the repair of interrupted recordings.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use mumcord_engine::Engine;
use mumcord_engine::recording::{
    RecordingEnd as EngineEnd, RecordingMode as RecordingModeEngine, RecordingSaved as EngineSaved,
    RecordingStartError, RecordingStatus as EngineStatus,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime, State, WebviewWindow};
use tauri_specta::Event;

use super::file_dialog;
use super::files::{path_text, reveal_file};
use super::settings::{RecordingFormat, RecordingMode};
use super::types::{ApiError, ApiResult, ErrorCode};

/// Name of the default folder inside the music folder (FR-26.19).
const DEFAULT_FOLDER: &str = "Mumcord recordings";

/// The file the last "Recording saved" or repair notice is about; "Open folder" only ever
/// shows this one, never a path the page names.
static LAST_FILE: Mutex<Option<PathBuf>> = Mutex::new(None);

fn remember_file(path: PathBuf) {
    *LAST_FILE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(path);
}

/// A recording runs (sent on change and once per second); `status` is `null` when none runs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct RecordingChanged {
    pub status: Option<RecordingStatus>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct RecordingStatus {
    /// Milliseconds since the start (fits a number for 285 000 years).
    pub elapsed_ms: f64,
    pub bytes: f64,
    /// "Some audio could not be saved: the drive is too slow." stays until the end.
    pub slow_disk: bool,
    /// "Reconnecting…": the connection is lost, the recording continues.
    pub reconnecting: bool,
    /// "Too many people: only the first 32 are recorded separately." stays until the end.
    pub too_many_people: bool,
}

impl From<EngineStatus> for RecordingStatus {
    fn from(s: EngineStatus) -> Self {
        Self {
            elapsed_ms: s.elapsed_ms as f64,
            bytes: s.bytes as f64,
            slow_disk: s.slow_disk,
            reconnecting: s.reconnecting,
            too_many_people: s.too_many_people,
        }
    }
}

/// Why a recording ended.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum RecordingEnd {
    Stopped,
    /// "The recording stopped because the drive is almost full. It was saved."
    LowSpace,
    /// "The recording stopped: {reason}. The part recorded so far is in the folder."
    WriteError {
        reason: String,
    },
    /// "The server does not allow recording. The recording so far was saved."
    ServerRefused,
}

/// A recording ended and was saved (FR-26.35).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct RecordingSaved {
    pub end: RecordingEnd,
    /// Name of the folder the file (or the per-person folder) is in, for "Saved to {folder}".
    pub folder_name: String,
    pub channel: String,
    pub duration_ms: f64,
    pub bytes: f64,
    pub files: u32,
    /// One file per person: `files` counts people, not WAV parts.
    pub per_person: bool,
    /// Some audio could not be saved because the drive was too slow.
    pub lost_audio: bool,
}

impl From<EngineSaved> for RecordingSaved {
    fn from(s: EngineSaved) -> Self {
        remember_file(s.file.clone());
        Self {
            end: match s.end {
                EngineEnd::Stopped => RecordingEnd::Stopped,
                EngineEnd::LowSpace => RecordingEnd::LowSpace,
                EngineEnd::WriteError(reason) => RecordingEnd::WriteError { reason },
                EngineEnd::ServerRefused => RecordingEnd::ServerRefused,
            },
            folder_name: folder_name(&s.file),
            channel: s.channel,
            duration_ms: s.duration_ms as f64,
            bytes: s.bytes as f64,
            files: s.files,
            per_person: s.mode == RecordingModeEngine::PerPerson,
            lost_audio: s.lost_audio,
        }
    }
}

fn folder_name(file: &Path) -> String {
    file.parent()
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Why a recording did not start; the UI shows the matching message.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum RecordingStartFailure {
    NotInVoice,
    /// "This server does not allow recording."
    NotAllowed,
    AlreadyRecording,
    /// "Not enough free space in the recordings folder."
    LowSpace,
    /// The folder cannot be created or written; shown under the folder field (FR-26.38).
    Folder {
        reason: String,
    },
}

impl From<RecordingStartError> for RecordingStartFailure {
    fn from(e: RecordingStartError) -> Self {
        match e {
            RecordingStartError::NotInVoice => Self::NotInVoice,
            RecordingStartError::NotAllowed => Self::NotAllowed,
            RecordingStartError::AlreadyRecording => Self::AlreadyRecording,
            RecordingStartError::LowSpace => Self::LowSpace,
            RecordingStartError::Folder(reason) => Self::Folder { reason },
        }
    }
}

/// A recording that was interrupted by a crash and has been repaired (FR-26.29).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct RepairedRecording {
    /// Local start time, e.g. `2026-12-03 14:05`.
    pub started: String,
}

/// The default recordings folder: `Mumcord recordings` in the music folder, else in the home
/// folder; in portable mode `Recordings` next to the portable data folder (FR-26.19).
fn default_folder<R: Runtime>(app: &AppHandle<R>) -> ApiResult<PathBuf> {
    if let Some(dirs) = crate::portable::dirs() {
        let root = dirs.data.parent().unwrap_or(&dirs.data);
        return Ok(root.join("Recordings"));
    }
    let paths = app.path();
    paths
        .audio_dir()
        .or_else(|_| paths.home_dir())
        .map(|dir| dir.join(DEFAULT_FOLDER))
        .map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))
}

fn folder<R: Runtime>(app: &AppHandle<R>, engine: &Engine) -> ApiResult<PathBuf> {
    match engine.settings()?.recording_folder {
        Some(folder) => Ok(PathBuf::from(folder)),
        None => default_folder(app),
    }
}

/// The folder recordings go to: the setting, else the default folder.
#[tauri::command]
pub fn recording_folder(app: AppHandle, engine: State<'_, Engine>) -> ApiResult<String> {
    Ok(path_text(&folder(&app, &engine)?))
}

/// Opens the folder picker and makes the chosen folder the recordings folder; returns it, or
/// `null` when the user cancelled. The only way to change it (see `Settings.recordingFolder`).
#[tauri::command]
pub async fn recording_folder_choose(
    app: AppHandle,
    window: WebviewWindow,
    engine: State<'_, Engine>,
    title: String,
) -> ApiResult<Option<String>> {
    let current = folder(&app, &engine)?;
    let start = if current.exists() {
        current
    } else {
        default_folder(&app)?
    };
    let Some(chosen) = file_dialog::pick_folder(&window, &title, &start).await? else {
        return Ok(None);
    };
    let chosen = path_text(&chosen);
    let mut settings = engine.settings()?;
    settings.recording_folder = Some(chosen.clone());
    engine.update_settings(settings).await?;
    Ok(Some(chosen))
}

/// Goes back to the default folder, offered when the chosen one cannot be used (FR-26.38).
#[tauri::command]
pub async fn recording_folder_reset(
    app: AppHandle,
    engine: State<'_, Engine>,
) -> ApiResult<String> {
    reset_folder(&app, &engine).await
}

async fn reset_folder<R: Runtime>(app: &AppHandle<R>, engine: &Engine) -> ApiResult<String> {
    let mut settings = engine.settings()?;
    settings.recording_folder = None;
    engine.update_settings(settings).await?;
    Ok(path_text(&default_folder(app)?))
}

/// Starts recording the call on the voice server with the given mode and format into the
/// recordings folder. `Err` names why not; the consent notice is the UI's business (FR-26.33).
#[tauri::command]
pub fn recording_start(
    app: AppHandle,
    engine: State<'_, Engine>,
    mode: RecordingMode,
    format: RecordingFormat,
) -> ApiResult<Result<(), RecordingStartFailure>> {
    start(&app, &engine, mode, format)
}

fn start<R: Runtime>(
    app: &AppHandle<R>,
    engine: &Engine,
    mode: RecordingMode,
    format: RecordingFormat,
) -> ApiResult<Result<(), RecordingStartFailure>> {
    let folder = folder(app, engine)?;
    Ok(engine
        .start_recording(&folder, format.into(), mode.into())
        .map_err(RecordingStartFailure::from))
}

/// Stops the running recording and saves it; `RecordingSaved` follows.
#[tauri::command]
pub async fn recording_stop(engine: State<'_, Engine>) -> ApiResult<()> {
    let engine = engine.inner().clone();
    // Closing the file can wait for the disk.
    tauri::async_runtime::spawn_blocking(move || engine.stop_recording())
        .await
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))
}

/// The running recording, or `null`.
#[tauri::command]
pub fn recording_status(engine: State<'_, Engine>) -> Option<RecordingStatus> {
    engine.recording_status().map(Into::into)
}

/// Repairs recordings interrupted by a crash or power loss and returns them, once per start
/// (FR-26.29).
#[tauri::command]
pub async fn recording_repair(engine: State<'_, Engine>) -> ApiResult<Vec<RepairedRecording>> {
    let engine = engine.inner().clone();
    let repaired =
        tauri::async_runtime::spawn_blocking(move || engine.repair_interrupted_recordings())
            .await
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
    if let Some(last) = repaired.last() {
        remember_file(last.path.clone());
    }
    Ok(repaired
        .into_iter()
        .map(|r| RepairedRecording { started: r.started })
        .collect())
}

/// Shows the last saved or repaired recording in the file manager (FR-26.35).
#[tauri::command]
pub fn recording_open_folder() -> ApiResult<()> {
    let last = LAST_FILE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    reveal_file(&reveal_target(last)?)
}

/// What "Show in folder" opens for the last recording: the file, or its folder once the file
/// was moved or deleted.
fn reveal_target(last: Option<PathBuf>) -> ApiResult<PathBuf> {
    let file = last.ok_or_else(|| ApiError::new(ErrorCode::NotFound, "no recording"))?;
    if file.exists() {
        Ok(file)
    } else {
        Ok(file
            .parent()
            .map_or_else(|| file.clone(), Path::to_path_buf))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn show_in_folder_opens_the_file_or_else_its_folder() {
        assert_eq!(
            reveal_target(None).expect_err("nothing recorded").code,
            ErrorCode::NotFound
        );
        let dir = tempfile::tempdir().expect("dir");
        let file = dir.path().join("call.ogg");
        std::fs::write(&file, b"ogg").expect("write");
        assert_eq!(reveal_target(Some(file.clone())).expect("file"), file);
        std::fs::remove_file(&file).expect("delete");
        assert_eq!(reveal_target(Some(file)).expect("folder"), dir.path());
    }

    #[test]
    fn the_saved_message_names_only_the_folder() {
        let saved = RecordingSaved::from(EngineSaved {
            end: EngineEnd::WriteError("disk full".into()),
            file: PathBuf::from(
                "/home/a/Music/Mumcord recordings/Home/2026-12-03 14-05 Lobby.opus",
            ),
            mode: RecordingModeEngine::Mixed,
            files: 1,
            channel: "Lobby".into(),
            duration_ms: 20_000,
            bytes: 160_000,
            lost_audio: true,
        });
        assert_eq!(saved.folder_name, "Home");
        assert_eq!(
            saved.end,
            RecordingEnd::WriteError {
                reason: "disk full".into()
            }
        );
        assert!(saved.lost_audio);
    }

    #[test]
    fn a_per_person_recording_names_its_server_folder() {
        let saved = RecordingSaved::from(EngineSaved {
            end: EngineEnd::Stopped,
            file: PathBuf::from("/home/a/Music/Mumcord recordings/Home/2026-12-03 14-05 Lobby"),
            mode: RecordingModeEngine::PerPerson,
            files: 3,
            channel: "Lobby".into(),
            duration_ms: 20_000,
            bytes: 480_000,
            lost_audio: false,
        });
        assert_eq!(saved.folder_name, "Home");
        assert_eq!(saved.files, 3);
        assert!(saved.per_person);
    }

    #[test]
    fn every_end_and_start_failure_has_its_kind() {
        for (end, expected) in [
            (EngineEnd::LowSpace, RecordingEnd::LowSpace),
            (EngineEnd::ServerRefused, RecordingEnd::ServerRefused),
        ] {
            let saved = RecordingSaved::from(EngineSaved {
                end,
                file: PathBuf::from("Home/a.opus"),
                mode: RecordingModeEngine::Mixed,
                files: 1,
                channel: "Lobby".into(),
                duration_ms: 1_500,
                bytes: 2_048,
                lost_audio: false,
            });
            assert_eq!(saved.end, expected);
            assert_eq!((saved.duration_ms, saved.bytes), (1_500.0, 2_048.0));
        }
        for (error, expected) in [
            (
                RecordingStartError::NotInVoice,
                RecordingStartFailure::NotInVoice,
            ),
            (
                RecordingStartError::NotAllowed,
                RecordingStartFailure::NotAllowed,
            ),
            (
                RecordingStartError::AlreadyRecording,
                RecordingStartFailure::AlreadyRecording,
            ),
            (
                RecordingStartError::LowSpace,
                RecordingStartFailure::LowSpace,
            ),
            (
                RecordingStartError::Folder("read-only".into()),
                RecordingStartFailure::Folder {
                    reason: "read-only".into(),
                },
            ),
        ] {
            assert_eq!(RecordingStartFailure::from(error), expected);
        }
        let status = RecordingStatus::from(EngineStatus {
            elapsed_ms: 61_000,
            bytes: 1 << 40,
            slow_disk: true,
            reconnecting: false,
            too_many_people: true,
        });
        assert_eq!(status.elapsed_ms, 61_000.0);
        assert_eq!(status.bytes, (1u64 << 40) as f64);
        assert!(status.slow_disk && status.too_many_people && !status.reconnecting);
    }

    #[test]
    fn the_chosen_folder_wins_until_it_is_reset() {
        let t = crate::test_support::TestApp::new();
        let app = t.app.handle();
        let default = folder(app, &t.engine()).expect("default folder");
        if crate::portable::dirs().is_none() {
            assert!(default.ends_with(DEFAULT_FOLDER), "{default:?}");
        }

        let chosen = tempfile::tempdir().expect("folder");
        let mut settings = t.engine().settings().expect("settings");
        settings.recording_folder = Some(path_text(chosen.path()));
        t.block_on(t.engine().update_settings(settings))
            .expect("store");
        assert_eq!(folder(app, &t.engine()).expect("folder"), chosen.path());

        let reset = t.block_on(reset_folder(app, &t.engine())).expect("reset");
        assert_eq!(reset, path_text(&default));
        assert_eq!(
            t.engine().settings().expect("settings").recording_folder,
            None
        );
    }

    #[test]
    fn nothing_records_outside_a_voice_channel() {
        let t = crate::test_support::TestApp::new();
        let chosen = tempfile::tempdir().expect("folder");
        let mut settings = t.engine().settings().expect("settings");
        settings.recording_folder = Some(path_text(chosen.path()));
        t.block_on(t.engine().update_settings(settings))
            .expect("store");
        let started = start(
            t.app.handle(),
            &t.engine(),
            RecordingMode::Mixed,
            RecordingFormat::Opus,
        )
        .expect("folder known");
        assert_eq!(started, Err(RecordingStartFailure::NotInVoice));
        assert_eq!(recording_status(t.engine()), None);
        t.block_on(recording_stop(t.engine()))
            .expect("stopping nothing is fine");
        assert!(
            t.block_on(recording_repair(t.engine()))
                .expect("repair")
                .is_empty(),
            "a fresh profile has nothing to repair"
        );
    }
}
