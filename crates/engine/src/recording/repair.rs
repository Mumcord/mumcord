//! Remembers the recording that is being written, so a crash or power loss can be repaired on
//! the next start (FR-26.29). The list is a small file in the profile.

use std::path::{Path, PathBuf};

use mumcord_codec::recording::repair_wav;
use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "recordings-open.json";

/// A recording that was not closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct OpenRecording {
    /// The mixed file, or the folder of a per-person recording.
    pub path: PathBuf,
    /// Local start time as shown to the user, e.g. `2026-12-03 14:05`.
    pub started: String,
}

/// A recording that was interrupted and has been repaired.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairedRecording {
    pub started: String,
    pub path: PathBuf,
}

fn list_path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE_NAME)
}

/// Notes the recording as open; written before the first audio frame.
pub(crate) fn remember(data_dir: &Path, open: &OpenRecording) -> std::io::Result<()> {
    let json = serde_json::to_vec(&[open]).map_err(std::io::Error::other)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(list_path(data_dir))?;
    std::io::Write::write_all(&mut file, &json)?;
    file.sync_all()
}

/// The recording was closed cleanly.
pub(crate) fn forget(data_dir: &Path) {
    match std::fs::remove_file(list_path(data_dir)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => tracing::warn!(error = %e, "clearing the open recording list failed"),
    }
}

/// Repairs every recording still listed: WAV header lengths are set to the real data size
/// (also in later parts); Opus stays as it is, players accept it without an end page. The list
/// is cleared afterwards.
pub(crate) fn repair_all(data_dir: &Path) -> Vec<RepairedRecording> {
    let path = list_path(data_dir);
    let Ok(raw) = std::fs::read(&path) else {
        return Vec::new();
    };
    let open: Vec<OpenRecording> = serde_json::from_slice(&raw).unwrap_or_else(|e| {
        tracing::warn!(error = %e, "the open recording list is unreadable");
        Vec::new()
    });
    let mut repaired = Vec::new();
    for recording in open {
        if !recording.path.exists() {
            continue;
        }
        let wavs = if recording.path.is_dir() {
            wavs_in(&recording.path)
        } else if recording.path.extension().is_some_and(|e| e == "wav") {
            wav_parts(&recording.path)
        } else {
            Vec::new()
        };
        for wav in wavs {
            if let Err(e) = repair_wav(&wav) {
                tracing::warn!(error = %e, "repairing an interrupted recording failed");
            }
        }
        repaired.push(RepairedRecording {
            started: recording.started,
            path: recording.path,
        });
    }
    forget(data_dir);
    repaired
}

/// Every WAV file of a per-person recording's folder, parts included.
fn wavs_in(dir: &Path) -> Vec<PathBuf> {
    match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "wav"))
            .collect(),
        Err(e) => {
            tracing::warn!(error = %e, "reading an interrupted recording's folder failed");
            Vec::new()
        }
    }
}

/// The first file and every ` (part N)` that follows it.
fn wav_parts(first: &Path) -> Vec<PathBuf> {
    let mut parts = vec![first.to_path_buf()];
    let stem = first
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    for n in 2.. {
        let part = first.with_file_name(format!("{stem} (part {n}).wav"));
        if !part.exists() {
            break;
        }
        parts.push(part);
    }
    parts
}

#[cfg(test)]
mod tests {
    use std::io::{Seek, SeekFrom, Write};

    use mumcord_codec::recording::WavWriter;

    use super::*;

    #[test]
    fn an_interrupted_wav_recording_is_repaired_once() {
        let data = tempfile::tempdir().expect("data");
        let music = tempfile::tempdir().expect("music");
        let path = music.path().join("2026-12-03 14-05 Lobby.wav");
        let mut writer = WavWriter::create(&path).expect("create");
        for _ in 0..350 {
            writer.write_frame(&[1000; 480]).expect("write");
        }
        writer.finish().expect("finish");
        // A crash leaves the lengths of an earlier header update.
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("open");
        file.seek(SeekFrom::Start(40)).expect("seek");
        file.write_all(&960u32.to_le_bytes()).expect("write");
        drop(file);
        let open = OpenRecording {
            path: path.clone(),
            started: "2026-12-03 14:05".into(),
        };
        remember(data.path(), &open).expect("remember");

        let repaired = repair_all(data.path());
        assert_eq!(
            repaired,
            vec![RepairedRecording {
                started: "2026-12-03 14:05".into(),
                path: path.clone()
            }]
        );
        let reader = hound::WavReader::open(&path).expect("read");
        assert_eq!(reader.len(), 350 * 480);
        assert!(repair_all(data.path()).is_empty(), "repaired only once");
    }

    #[test]
    fn every_file_of_an_interrupted_per_person_recording_is_repaired() {
        let data = tempfile::tempdir().expect("data");
        let music = tempfile::tempdir().expect("music");
        let dir = music.path().join("2026-12-03 14-05 Lobby");
        std::fs::create_dir(&dir).expect("mkdir");
        for name in ["Me.wav", "Alex.wav"] {
            let path = dir.join(name);
            let mut writer = WavWriter::create(&path).expect("create");
            for _ in 0..200 {
                writer.write_frame(&[1000; 480]).expect("write");
            }
            writer.finish().expect("finish");
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .expect("open");
            file.seek(SeekFrom::Start(40)).expect("seek");
            file.write_all(&960u32.to_le_bytes()).expect("write");
        }
        let open = OpenRecording {
            path: dir.clone(),
            started: "2026-12-03 14:05".into(),
        };
        remember(data.path(), &open).expect("remember");
        let repaired = repair_all(data.path());
        assert_eq!(repaired.len(), 1);
        assert_eq!(repaired[0].path, dir);
        for name in ["Me.wav", "Alex.wav"] {
            let reader = hound::WavReader::open(dir.join(name)).expect("read");
            assert_eq!(reader.len(), 200 * 480, "{name}");
        }
    }

    #[test]
    fn a_cleanly_closed_recording_needs_no_repair() {
        let data = tempfile::tempdir().expect("data");
        let open = OpenRecording {
            path: data.path().join("gone.opus"),
            started: "x".into(),
        };
        remember(data.path(), &open).expect("remember");
        forget(data.path());
        assert!(repair_all(data.path()).is_empty());
    }

    #[test]
    fn an_unreadable_list_is_dropped_and_opus_and_gone_files_are_left_alone() {
        let data = tempfile::tempdir().expect("data");
        std::fs::write(list_path(data.path()), b"[{ broken").expect("write");
        assert!(repair_all(data.path()).is_empty());
        assert!(!list_path(data.path()).exists());

        let music = tempfile::tempdir().expect("music");
        let opus = music.path().join("talk.opus");
        std::fs::write(&opus, b"OggS not touched").expect("write");
        let list = [
            OpenRecording {
                path: music.path().join("gone.wav"),
                started: "a".into(),
            },
            OpenRecording {
                path: opus.clone(),
                started: "b".into(),
            },
        ];
        std::fs::write(
            list_path(data.path()),
            serde_json::to_vec(&list).expect("json"),
        )
        .expect("write");
        assert_eq!(
            repair_all(data.path()),
            vec![RepairedRecording {
                started: "b".into(),
                path: opus.clone()
            }]
        );
        assert_eq!(std::fs::read(&opus).expect("read"), b"OggS not touched");
    }

    #[test]
    fn later_parts_of_a_wav_recording_are_repaired_too() {
        let data = tempfile::tempdir().expect("data");
        let music = tempfile::tempdir().expect("music");
        let first = music.path().join("r.wav");
        let second = music.path().join("r (part 2).wav");
        for path in [&first, &second] {
            let mut writer = WavWriter::create(path).expect("create");
            writer.write_frame(&[1000; 480]).expect("write");
            writer.finish().expect("finish");
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .open(path)
                .expect("open");
            file.seek(SeekFrom::Start(40)).expect("seek");
            file.write_all(&0u32.to_le_bytes()).expect("write");
        }
        // Not a WAV file: its repair fails and the others go on.
        std::fs::write(music.path().join("r (part 3).wav"), b"junk").expect("write");
        let open = OpenRecording {
            path: first.clone(),
            started: "c".into(),
        };
        remember(data.path(), &open).expect("remember");
        assert_eq!(repair_all(data.path()).len(), 1);
        for path in [&first, &second] {
            assert_eq!(hound::WavReader::open(path).expect("read").len(), 480);
        }
    }
}
