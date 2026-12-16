//! Local call recordings (spec 26): one mixed file, or one file per person.
//!
//! The audio threads hand finished 10 ms frames to lock-free queues (`mumcord_codec`'s record
//! taps); the writer thread here places them on one timeline, mixes, encodes and writes. The
//! engine side (start, stop, the recording flag, following the voice connection) lives in
//! `session::recording`.

pub(crate) mod naming;
pub(crate) mod people;
pub(crate) mod repair;
pub(crate) mod timeline;
pub(crate) mod writer;

use std::path::{Path, PathBuf};

pub use mumcord_store::{RecordingFormat, RecordingMode};
pub use repair::RepairedRecording;

pub(crate) use crate::session::lock;

/// A recording running on the voice server, as the UI shows it (sent on change and once per
/// second).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingStatus {
    /// Time since the start in milliseconds.
    pub elapsed_ms: u64,
    /// Bytes written so far.
    pub bytes: u64,
    /// Some audio was dropped because the drive is too slow (FR-26.27); stays set until the end.
    pub slow_disk: bool,
    /// The connection is lost and Mumcord reconnects; the recording continues (FR-26.22).
    pub reconnecting: bool,
    /// More people than get their own file were in a per-person recording (FR-26.16); stays
    /// set until the end.
    pub too_many_people: bool,
}

/// Why a recording ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordingEnd {
    /// The user stopped it, left voice, moved voice to another server or quit.
    Stopped,
    /// The drive is almost full (FR-26.26).
    LowSpace,
    /// Writing failed (FR-26.28); the system's reason, without file names.
    WriteError(String),
    /// The server refused or reset the recording flag (FR-26.5).
    ServerRefused,
}

/// A recording that ended and was saved (FR-26.35).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingSaved {
    pub end: RecordingEnd,
    /// The mixed file (WAV recordings can continue in ` (part N)` files), or the folder of a
    /// per-person recording.
    pub file: PathBuf,
    pub mode: RecordingMode,
    /// Files written: WAV parts, or one per person.
    pub files: u32,
    pub channel: String,
    pub duration_ms: u64,
    pub bytes: u64,
    /// Some audio could not be saved because the drive was too slow.
    pub lost_audio: bool,
}

/// Why a recording could not start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordingStartError {
    /// Not in voice on a connected server.
    NotInVoice,
    /// The server does not allow recording (FR-26.4).
    NotAllowed,
    AlreadyRecording,
    /// Less than 500 MB free in the folder's drive (FR-26.26).
    LowSpace,
    /// The folder cannot be created or written (FR-26.38); the system's reason.
    Folder(String),
}

impl std::fmt::Display for RecordingStartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotInVoice => f.write_str("not in voice"),
            Self::NotAllowed => f.write_str("the server does not allow recording"),
            Self::AlreadyRecording => f.write_str("a recording is running"),
            Self::LowSpace => f.write_str("not enough free space"),
            Self::Folder(reason) => write!(f, "recordings folder: {reason}"),
        }
    }
}

impl std::error::Error for RecordingStartError {}

/// Whether a server allows recording: only an explicit "no" forbids it (FR-26.4).
pub(crate) fn allowed(recording_allowed: Option<bool>) -> bool {
    recording_allowed != Some(false)
}

/// Creates the folder and its missing parents with private permissions (FR-26.30).
pub(crate) fn create_private_dirs(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

/// Checks that a recording can start in `folder` (FR-26.26, FR-26.38): it can be created and
/// has at least 500 MB free.
pub(crate) fn check_folder(folder: &Path) -> Result<(), RecordingStartError> {
    create_private_dirs(folder).map_err(|e| RecordingStartError::Folder(e.to_string()))?;
    let free =
        writer::free_space(folder).map_err(|e| RecordingStartError::Folder(e.to_string()))?;
    if free < writer::START_BELOW_BYTES {
        return Err(RecordingStartError::LowSpace);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_explicit_no_forbids_recording() {
        assert!(allowed(None));
        assert!(allowed(Some(true)));
        assert!(!allowed(Some(false)));
    }

    #[test]
    fn the_folder_check_needs_500_mb_and_a_writable_folder() {
        let dir = tempfile::tempdir().expect("dir");
        let folder = dir.path().join("Mumcord recordings");
        assert_eq!(check_folder(&folder), Ok(()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&folder)
                .expect("meta")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        let file = dir.path().join("file");
        std::fs::write(&file, b"").expect("write");
        assert!(matches!(
            check_folder(&file.join("sub")),
            Err(RecordingStartError::Folder(_))
        ));
    }

    #[test]
    fn start_errors_read_as_plain_reasons() {
        let reasons: Vec<String> = [
            RecordingStartError::NotInVoice,
            RecordingStartError::NotAllowed,
            RecordingStartError::AlreadyRecording,
            RecordingStartError::LowSpace,
            RecordingStartError::Folder("read-only".into()),
        ]
        .iter()
        .map(ToString::to_string)
        .collect();
        assert_eq!(
            reasons,
            [
                "not in voice",
                "the server does not allow recording",
                "a recording is running",
                "not enough free space",
                "recordings folder: read-only",
            ]
        );
    }
}
