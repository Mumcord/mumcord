//! The restore file (FR-28.14, FR-28.15): every stream Mumcord lowered, with its original
//! volume, written before the stream is lowered. If Mumcord ends without restoring (a crash, a
//! kill), the next start puts those volumes back. It also covers an app that was closed while
//! lowered: Windows and WirePlumber remember its volume and would start it quiet next time.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::Stream;
use super::tracker::same;

/// File name in the data folder.
pub(crate) const FILE_NAME: &str = "other-apps-restore.json";

/// Entries of streams that are gone wait this long for their app to come back.
const MAX_AGE_SECS: u64 = 7 * 24 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Entry {
    id: String,
    app_key: String,
    original: Vec<f64>,
    /// The volume Mumcord set last: only a stream that still has it is restored.
    lowered: Vec<f64>,
    saved_at: u64,
}

/// A stream to put back: set the stream at `index` to `original`, then drop the entry `id`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Recovery {
    pub index: usize,
    pub original: Vec<f64>,
    pub id: String,
}

#[derive(Debug)]
pub(crate) struct Journal {
    path: PathBuf,
    entries: Vec<Entry>,
    dirty: bool,
}

impl Journal {
    /// The journal at `path`; empty when there is none or it cannot be read.
    pub(crate) fn load(path: PathBuf) -> Self {
        let entries = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                tracing::warn!(error = %e, "the other-apps restore file is damaged; ignoring it");
                Vec::new()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => {
                tracing::warn!(error = %e, "reading the other-apps restore file failed");
                Vec::new()
            }
        };
        let mut journal = Self {
            path,
            entries,
            dirty: false,
        };
        if !journal.entries.is_empty() {
            tracing::info!(
                count = journal.entries.len(),
                "other apps were lowered when Mumcord last ended; restoring them"
            );
        }
        journal.prune(now_secs());
        journal
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn upsert(&mut self, stream: &Stream, original: &[f64], lowered: &[f64]) {
        let entry = Entry {
            id: stream.id.clone(),
            app_key: stream.app_key.clone(),
            original: original.to_vec(),
            lowered: lowered.to_vec(),
            saved_at: now_secs(),
        };
        match self.entries.iter_mut().find(|e| e.id == stream.id) {
            Some(existing)
                if existing.original == entry.original && existing.lowered == entry.lowered => {}
            Some(existing) => {
                *existing = entry;
                self.dirty = true;
            }
            None => {
                self.entries.push(entry);
                self.dirty = true;
            }
        }
    }

    pub(crate) fn remove(&mut self, id: &str) {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.dirty |= self.entries.len() != before;
    }

    /// Drops entries older than seven days.
    pub(crate) fn prune(&mut self, now: u64) {
        let before = self.entries.len();
        self.entries
            .retain(|e| now.saturating_sub(e.saved_at) <= MAX_AGE_SECS);
        self.dirty |= self.entries.len() != before;
    }

    /// The streams to restore from entries Mumcord no longer tracks: the same stream, or
    /// another stream of the same app, that still has exactly the lowered volume. An entry whose
    /// own stream has another volume now was changed by the user and is dropped.
    pub(crate) fn recover(
        &mut self,
        streams: &[Stream],
        tracked: impl Fn(&str) -> bool,
    ) -> Vec<Recovery> {
        let mut out: Vec<Recovery> = Vec::new();
        let mut stale = Vec::new();
        for entry in &self.entries {
            if tracked(&entry.id) {
                continue;
            }
            if let Some(index) = streams.iter().position(|s| s.id == entry.id) {
                if same(&streams[index].volume, &entry.lowered) {
                    out.push(Recovery {
                        index,
                        original: entry.original.clone(),
                        id: entry.id.clone(),
                    });
                } else {
                    stale.push(entry.id.clone());
                }
                continue;
            }
            let other = streams.iter().position(|s| {
                !entry.app_key.is_empty()
                    && s.app_key == entry.app_key
                    && !tracked(&s.id)
                    && same(&s.volume, &entry.lowered)
                    && !out.iter().any(|r| streams[r.index].id == s.id)
            });
            if let Some(index) = other {
                out.push(Recovery {
                    index,
                    original: entry.original.clone(),
                    id: entry.id.clone(),
                });
            }
        }
        for id in stale {
            self.remove(&id);
        }
        out
    }

    /// Writes the file if anything changed, or removes it when empty. Only the user can read
    /// it.
    pub(crate) fn save(&mut self) {
        if !self.dirty {
            return;
        }
        let result = if self.entries.is_empty() {
            match std::fs::remove_file(&self.path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        } else {
            self.write()
        };
        match result {
            Ok(()) => self.dirty = false,
            Err(e) => tracing::warn!(error = %e, "writing the other-apps restore file failed"),
        }
    }

    fn write(&self) -> std::io::Result<()> {
        let json = serde_json::to_vec(&self.entries).map_err(std::io::Error::other)?;
        let tmp = self.path.with_extension("json.tmp");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        {
            use std::io::Write as _;
            let mut file = options.open(&tmp)?;
            file.write_all(&json)?;
            file.sync_all()?;
        }
        std::fs::rename(&tmp, &self.path)
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(id: &str, key: &str, volume: f64) -> Stream {
        Stream {
            id: id.into(),
            app_key: key.into(),
            name: key.into(),
            program: key.into(),
            playing: true,
            volume: vec![volume],
        }
    }

    #[test]
    fn written_before_lowering_and_removed_after_restoring() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join(FILE_NAME);
        let mut journal = Journal::load(path.clone());
        let s = stream("1:42", "spotify", 1.0);
        journal.upsert(&s, &[1.0], &[0.3]);
        journal.save();
        assert!(path.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).expect("meta").permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let reloaded = Journal::load(path.clone());
        assert!(!reloaded.is_empty());
        journal.remove("1:42");
        journal.save();
        assert!(!path.exists());
    }

    #[test]
    fn a_crash_is_recovered_only_for_streams_that_still_have_the_lowered_volume() {
        let dir = tempfile::tempdir().expect("dir");
        let mut journal = Journal::load(dir.path().join(FILE_NAME));
        journal.upsert(&stream("1:42", "spotify", 1.0), &[1.0], &[0.3]);
        journal.upsert(&stream("2:43", "firefox", 0.8), &[0.8], &[0.24]);
        let streams = vec![
            stream("1:42", "spotify", 0.3),
            stream("2:43", "firefox", 0.5),
        ];
        let out = journal.recover(&streams, |_| false);
        assert_eq!(
            out,
            vec![Recovery {
                index: 0,
                original: vec![1.0],
                id: "1:42".into()
            }]
        );
        // The user's own change to Firefox is kept, and its entry is gone.
        assert_eq!(journal.entries.len(), 1);
    }

    #[test]
    fn an_app_that_comes_back_quiet_is_restored_through_its_app_key() {
        let dir = tempfile::tempdir().expect("dir");
        let mut journal = Journal::load(dir.path().join(FILE_NAME));
        journal.upsert(&stream("1:42", "spotify", 1.0), &[1.0], &[0.3]);
        let restarted = vec![stream("7:99", "spotify", 0.3)];
        assert!(
            journal.recover(&restarted, |id| id == "7:99").is_empty(),
            "tracked"
        );
        let out = journal.recover(&restarted, |_| false);
        assert_eq!(out[0].index, 0);
        assert_eq!(out[0].original, vec![1.0]);
        let other_volume = vec![stream("8:99", "spotify", 0.9)];
        assert!(journal.recover(&other_volume, |_| false).is_empty());
        assert!(!journal.is_empty(), "kept until the app comes back");
    }

    #[test]
    fn entries_older_than_seven_days_are_dropped() {
        let dir = tempfile::tempdir().expect("dir");
        let mut journal = Journal::load(dir.path().join(FILE_NAME));
        journal.upsert(&stream("1:42", "spotify", 1.0), &[1.0], &[0.3]);
        let saved = journal.entries[0].saved_at;
        journal.prune(saved + MAX_AGE_SECS);
        assert!(!journal.is_empty());
        journal.prune(saved + MAX_AGE_SECS + 1);
        assert!(journal.is_empty());
    }

    #[test]
    fn a_damaged_or_unreadable_restore_file_counts_as_empty() {
        let dir = tempfile::tempdir().expect("dir");
        let damaged = dir.path().join(FILE_NAME);
        std::fs::write(&damaged, b"{not json").expect("write");
        assert!(Journal::load(damaged).is_empty());
        // A directory where the file should be cannot be read as one.
        assert!(Journal::load(dir.path().to_path_buf()).is_empty());
    }

    #[test]
    fn an_unchanged_entry_is_not_written_again_and_a_changed_one_replaces_the_old() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join(FILE_NAME);
        let mut journal = Journal::load(path.clone());
        let s = stream("1:42", "spotify", 1.0);
        journal.upsert(&s, &[1.0], &[0.3]);
        journal.save();
        std::fs::remove_file(&path).expect("remove");
        journal.upsert(&s, &[1.0], &[0.3]);
        journal.save();
        assert!(!path.exists(), "nothing changed, nothing written");
        journal.upsert(&s, &[1.0], &[0.5]);
        journal.save();
        let reloaded = Journal::load(path);
        assert_eq!(reloaded.entries.len(), 1);
        assert_eq!(reloaded.entries[0].lowered, vec![0.5]);
    }

    #[test]
    fn a_failed_save_is_tried_again_on_the_next_save() {
        let dir = tempfile::tempdir().expect("dir");
        // A non-empty directory in the file's place: neither writing nor removing works.
        let path = dir.path().join(FILE_NAME);
        std::fs::create_dir(&path).expect("dir");
        std::fs::write(path.join("x"), b"x").expect("write");
        let mut journal = Journal::load(dir.path().join("missing.json"));
        journal.path = path.clone();
        journal.upsert(&stream("1:42", "spotify", 1.0), &[1.0], &[0.3]);
        journal.save();
        assert!(journal.dirty, "still to be written");
        journal.remove("1:42");
        journal.save();
        assert!(journal.dirty, "removing failed as well");
        std::fs::remove_dir_all(&path).expect("clean");
        journal.save();
        assert!(!journal.dirty);
        assert!(!path.exists());
    }
}
