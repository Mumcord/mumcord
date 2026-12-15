//! Crash reports and the current log in Settings → Advanced & Developer (#568). Nothing here
//! uploads anything; copying and exporting are the user's own steps.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use mumcord_engine::{crash, diag};
use serde::{Deserialize, Serialize};
use specta::Type;

use super::types::{ApiError, ApiResult, ErrorCode};

/// Lines "Copy last lines" puts on the clipboard.
const LOG_TAIL_LINES: usize = 200;

struct Dirs {
    crash: PathBuf,
    logs: PathBuf,
}

static DIRS: OnceLock<Dirs> = OnceLock::new();

/// The crash folder sits next to `logs`, so the paths are known before the engine opens.
pub fn crash_dir(logs: &Path) -> PathBuf {
    logs.with_file_name("crash-reports")
}

/// Starts crash reporting for this run (called before the engine opens).
pub fn install(logs: &Path, version: &str) {
    let dir = crash_dir(logs);
    if let Err(e) = crash::install(&dir, version, &[]) {
        eprintln!("crash reports unavailable: {e}");
    }
    let _ = DIRS.set(Dirs {
        crash: dir,
        logs: logs.to_path_buf(),
    });
}

fn dirs() -> ApiResult<&'static Dirs> {
    DIRS.get()
        .ok_or_else(|| ApiError::new(ErrorCode::Io, "crash reports are not set up"))
}

fn io_error(what: &str, e: &std::io::Error) -> ApiError {
    ApiError::new(ErrorCode::Io, format!("{what}: {e}"))
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum CrashKind {
    Panic,
    Signal,
    Unexpected,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct CrashReport {
    pub id: String,
    /// Seconds since 1970.
    pub created: f64,
    pub version: String,
    pub kind: CrashKind,
    /// The signal name for [`CrashKind::Signal`], e.g. `SIGSEGV`.
    pub signal: Option<String>,
    pub cause: String,
    /// Sent with the Upload button.
    pub uploaded: bool,
}

impl From<crash::CrashSummary> for CrashReport {
    fn from(s: crash::CrashSummary) -> Self {
        let (kind, signal) = match s.kind {
            crash::CrashKind::Panic => (CrashKind::Panic, None),
            crash::CrashKind::Signal(name) => (CrashKind::Signal, Some(name)),
            crash::CrashKind::Unexpected => (CrashKind::Unexpected, None),
            // Shown like the signal it is; the cause line says that the app kept running.
            crash::CrashKind::Overrun => (CrashKind::Signal, Some("SIGXCPU".to_owned())),
            // The list has no chip of its own for a freeze yet; the cause line says what it is.
            crash::CrashKind::Freeze => (CrashKind::Unexpected, None),
            // Only the phone apps record these; listed like a panic of the app.
            crash::CrashKind::Foreign => (CrashKind::Panic, None),
        };
        Self {
            id: s.id,
            created: s.created_unix as f64,
            version: s.version,
            kind,
            signal,
            cause: s.cause,
            uploaded: s.uploaded,
        }
    }
}

/// The saved crash reports, newest first.
#[tauri::command]
pub fn crash_list() -> ApiResult<Vec<CrashReport>> {
    Ok(crash::list(&dirs()?.crash)
        .into_iter()
        .map(Into::into)
        .collect())
}

/// Reports from crashes the user has not been told about yet (the notice at start-up).
#[tauri::command]
pub fn crash_take_unseen() -> ApiResult<Vec<CrashReport>> {
    Ok(crash::take_unseen(&dirs()?.crash)
        .into_iter()
        .map(Into::into)
        .collect())
}

/// The full text of one report, for the details view and "Copy".
#[tauri::command]
pub fn crash_read(id: String) -> ApiResult<String> {
    crash::read(&dirs()?.crash, &id).map_err(|e| io_error("reading the crash report failed", &e))
}

#[tauri::command]
pub fn crash_delete(id: String) -> ApiResult<()> {
    crash::delete(&dirs()?.crash, &id).map_err(|e| io_error("deleting the crash report failed", &e))
}

#[tauri::command]
pub fn crash_delete_all() -> ApiResult<()> {
    crash::delete_all(&dirs()?.crash).map_err(|e| io_error("deleting crash reports failed", &e))
}

/// Saves the given reports (all when `ids` is empty) as a zip file at `path`.
#[tauri::command]
pub fn crash_export(ids: Vec<String>, path: String) -> ApiResult<()> {
    crash::export(&dirs()?.crash, &ids, Path::new(&path))
        .map_err(|e| io_error("exporting crash reports failed", &e))
}

/// Sends one report to crash.mumcord.app after the user confirmed it in the upload dialog
/// (#573); `comment` is added as a last section when not empty. Never called by anything else.
#[tauri::command]
pub async fn crash_upload(id: String, comment: String) -> ApiResult<()> {
    let dir = dirs()?.crash.clone();
    crash::upload(&dir, &id, &comment).await.map_err(|e| {
        ApiError::new(
            ErrorCode::ServerUnreachable,
            format!("uploading the crash report failed: {e}"),
        )
    })
}

/// The exact text the upload would send, for the preview in the confirmation.
#[tauri::command]
pub fn crash_upload_preview(id: String, comment: String) -> ApiResult<String> {
    crash::upload_body(&dirs()?.crash, &id, &comment)
        .map_err(|e| io_error("reading the crash report failed", &e))
}

#[tauri::command]
pub fn crash_open_folder() -> ApiResult<()> {
    super::files::open_file(&dirs()?.crash)
}

#[tauri::command]
pub fn log_open_folder() -> ApiResult<()> {
    super::files::open_file(&dirs()?.logs)
}

/// The current log for "Copy": the last lines, or all of today's file. Lines are redacted the
/// same way as in the log file.
#[tauri::command]
pub fn log_text(whole: bool) -> ApiResult<String> {
    if !whole {
        let lines = diag::recent_log_lines();
        let start = lines.len().saturating_sub(LOG_TAIL_LINES);
        return Ok(lines[start..].join("\n"));
    }
    let newest = std::fs::read_dir(&dirs()?.logs)
        .map_err(|e| io_error("reading the log folder failed", &e))?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".log"))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
    match newest {
        Some(entry) => std::fs::read_to_string(entry.path())
            .map_err(|e| io_error("reading the log failed", &e)),
        None => Ok(String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crash_folder_sits_next_to_the_logs() {
        assert_eq!(
            crash_dir(Path::new("/data/app/logs")),
            Path::new("/data/app/crash-reports")
        );
    }

    fn summary(kind: crash::CrashKind) -> crash::CrashSummary {
        crash::CrashSummary {
            id: "crash-1.txt".into(),
            created_unix: 100,
            version: "1.0".into(),
            kind,
            cause: "boom".into(),
            uploaded: true,
        }
    }

    #[test]
    fn every_crash_kind_has_a_chip_and_signal() {
        use crash::CrashKind as K;
        for (kind, chip, signal) in [
            (K::Panic, CrashKind::Panic, None),
            (
                K::Signal("SIGSEGV".into()),
                CrashKind::Signal,
                Some("SIGSEGV"),
            ),
            (K::Unexpected, CrashKind::Unexpected, None),
            (K::Overrun, CrashKind::Signal, Some("SIGXCPU")),
            (K::Freeze, CrashKind::Unexpected, None),
            (K::Foreign, CrashKind::Panic, None),
        ] {
            let report = CrashReport::from(summary(kind));
            assert_eq!(report.kind, chip);
            assert_eq!(report.signal.as_deref(), signal);
            assert_eq!(report.created, 100.0);
            assert!(report.uploaded);
        }
    }

    fn write_report(dir: &Path, id: &str, time: u64, kind: &str) {
        let text = format!("time: {time}\nversion: 1.0\nkind: {kind}\ncause: boom\n\nstack\n");
        std::fs::write(dir.join(id), text).expect("test setup");
    }

    /// The folders are set once per process, so all command checks share this one test.
    #[test]
    fn the_commands_list_read_export_and_delete_reports() {
        let root = tempfile::tempdir().expect("test setup");
        let logs = root.path().join("logs");
        let crashes = crash_dir(&logs);
        std::fs::create_dir_all(&logs).expect("test setup");
        std::fs::create_dir_all(&crashes).expect("test setup");
        assert!(
            DIRS.set(Dirs {
                crash: crashes.clone(),
                logs: logs.clone(),
            })
            .is_ok(),
            "only this test sets the folders"
        );
        write_report(&crashes, "crash-1.txt", 100, "panic");
        write_report(&crashes, "crash-2.txt", 200, "signal SIGSEGV");
        write_report(&crashes, "crash-3.txt", 300, "unexpected exit");

        let ids: Vec<String> = crash_list()
            .expect("list")
            .into_iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(ids, ["crash-3.txt", "crash-2.txt", "crash-1.txt"]);
        // An unexpected exit is listed but never announced; each report is announced once.
        let unseen: Vec<String> = crash_take_unseen()
            .expect("unseen")
            .into_iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(unseen, ["crash-2.txt", "crash-1.txt"]);
        assert!(crash_take_unseen().expect("unseen").is_empty());

        assert!(
            crash_read("crash-1.txt".into())
                .expect("read")
                .contains("stack")
        );
        let missing = crash_read("../secret.txt".into());
        assert_eq!(missing.err().map(|e| e.code), Some(ErrorCode::Io));
        let body = crash_upload_preview("crash-2.txt".into(), "it froze".into()).expect("body");
        assert!(body.contains("it froze"));
        // A report that is not there fails before anything is sent.
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("test setup");
        let upload = rt.block_on(crash_upload("crash-9.txt".into(), String::new()));
        assert_eq!(
            upload.err().map(|e| e.code),
            Some(ErrorCode::ServerUnreachable)
        );

        let export = root.path().join("export.zip");
        crash_export(vec!["crash-1.txt".into()], export.display().to_string()).expect("export");
        assert!(export.is_file());

        crash_delete("crash-1.txt".into()).expect("delete");
        assert_eq!(crash_list().expect("list").len(), 2);
        crash_delete_all().expect("delete all");
        assert!(crash_list().expect("list").is_empty());

        assert_eq!(log_text(true), Ok(String::new()));
        std::fs::write(logs.join("mumcord.log"), "line one\nline two").expect("test setup");
        std::fs::write(logs.join("notes.txt"), "not a log").expect("test setup");
        assert_eq!(log_text(true), Ok("line one\nline two".to_owned()));
        assert!(log_text(false).is_ok());
    }
}
