//! Folder and file names of recordings (FR-26.19). Server, channel and person names come from
//! the server or the user and are untrusted: they are made safe on Linux, Windows and macOS so a
//! name can never leave the recordings folder.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Longest name part in characters.
const MAX_NAME_CHARS: usize = 60;

const WINDOWS_RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Turns a server or channel name into one safe path component.
pub(crate) fn safe_name(name: &str) -> String {
    let replaced: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .take(MAX_NAME_CHARS)
        .collect();
    // Windows drops trailing dots and spaces, which could merge two names or form `..`.
    let trimmed = replaced.trim().trim_end_matches('.').trim_end();
    if trimmed.is_empty() || trimmed.chars().all(|c| c == '.') {
        return "_".to_owned();
    }
    let stem = trimmed.split('.').next().unwrap_or(trimmed);
    if WINDOWS_RESERVED
        .iter()
        .any(|r| r.eq_ignore_ascii_case(stem.trim_end()))
    {
        return format!("_{trimmed}");
    }
    trimmed.to_owned()
}

/// `<folder>/<server>/<YYYY-MM-DD HH-MM> <channel>.<ext>`, with ` (2)`, ` (3)` … added if
/// that file exists already. `started` is the local start time, already formatted.
pub(crate) fn mixed_file_path(
    folder: &Path,
    server: &str,
    started: &str,
    channel: &str,
    extension: &str,
) -> PathBuf {
    let dir = folder.join(safe_name(server));
    numbered(&dir, &format!("{started} {}", safe_name(channel)), |name| {
        format!("{name}.{extension}")
    })
}

/// The folder of a per-person recording: `<folder>/<server>/<YYYY-MM-DD HH-MM> <channel>`,
/// with ` (2)`, ` (3)` … added if it exists already.
pub(crate) fn people_dir_path(
    folder: &Path,
    server: &str,
    started: &str,
    channel: &str,
) -> PathBuf {
    let dir = folder.join(safe_name(server));
    numbered(
        &dir,
        &format!("{started} {}", safe_name(channel)),
        str::to_owned,
    )
}

/// `<dir>/<base><ext>`, or with the first free ` (N)` from 2 on.
fn numbered(dir: &Path, base: &str, file: impl Fn(&str) -> String) -> PathBuf {
    let mut path = dir.join(file(base));
    let mut n = 2;
    while path.exists() {
        path = dir.join(file(&format!("{base} ({n})")));
        n += 1;
    }
    path
}

/// Hands out the file names of one per-person recording: `<person>.<ext>`, made safe, and
/// unique even on file systems that ignore case, so two people with the same name get
/// `Alex` and `Alex (2)` (FR-26.19).
#[derive(Debug, Default)]
pub(crate) struct PersonNames {
    /// Lower-cased stems handed out so far.
    used: HashSet<String>,
}

impl PersonNames {
    pub(crate) fn file_path(&mut self, dir: &Path, person: &str, extension: &str) -> PathBuf {
        let mut stem = safe_name(person);
        // `Alex (part 2)` is the name of the second WAV part of `Alex`; a person called like
        // that must not take it.
        if looks_like_part(&stem) {
            stem.push('_');
        }
        let mut candidate = stem.clone();
        let mut n = 2;
        loop {
            let path = dir.join(format!("{candidate}.{extension}"));
            if !self.used.contains(&candidate.to_lowercase()) && !path.exists() {
                self.used.insert(candidate.to_lowercase());
                return path;
            }
            candidate = format!("{stem} ({n})");
            n += 1;
        }
    }
}

/// Whether a stem ends like a WAV part, ` (part <digits>)`.
fn looks_like_part(stem: &str) -> bool {
    stem.strip_suffix(')')
        .and_then(|s| s.rsplit_once(" (part "))
        .is_some_and(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsafe_names_become_single_safe_components() {
        assert_eq!(safe_name("../a"), ".._a");
        assert_eq!(safe_name(".."), "_");
        assert_eq!(safe_name("a/b"), "a_b");
        assert_eq!(safe_name("a\\b:c*?"), "a_b_c__");
        assert_eq!(safe_name("CON"), "_CON");
        assert_eq!(safe_name("con.txt"), "_con.txt");
        assert_eq!(safe_name("Console"), "Console");
        assert_eq!(safe_name("trailing. "), "trailing");
        assert_eq!(safe_name(""), "_");
        assert_eq!(safe_name("Gaming 🎮 night"), "Gaming 🎮 night");
        assert_eq!(safe_name(&"x".repeat(200)).chars().count(), 60);
        assert_eq!(safe_name(&"🎮".repeat(200)).chars().count(), 60);
    }

    #[test]
    fn every_name_stays_inside_the_folder() {
        let dir = tempfile::tempdir().expect("dir");
        for name in ["../a", "..", "a/b", "/etc/passwd", "C:\\x", "CON", "\u{0}"] {
            let path = mixed_file_path(dir.path(), name, "2026-12-03 14-05", name, "opus");
            assert_eq!(
                path.parent().and_then(Path::parent),
                Some(dir.path()),
                "{name}"
            );
        }
    }

    #[test]
    fn existing_files_get_a_number() {
        let dir = tempfile::tempdir().expect("dir");
        let first = mixed_file_path(dir.path(), "Home", "2026-12-03 14-05", "Lobby", "opus");
        assert_eq!(
            first,
            dir.path().join("Home").join("2026-12-03 14-05 Lobby.opus")
        );
        std::fs::create_dir_all(first.parent().expect("dir")).expect("mkdir");
        std::fs::write(&first, b"").expect("write");
        let second = mixed_file_path(dir.path(), "Home", "2026-12-03 14-05", "Lobby", "opus");
        assert_eq!(
            second,
            dir.path()
                .join("Home")
                .join("2026-12-03 14-05 Lobby (2).opus")
        );
    }

    #[test]
    fn per_person_recordings_get_their_own_numbered_folder() {
        let dir = tempfile::tempdir().expect("dir");
        let first = people_dir_path(dir.path(), "Home", "2026-12-03 14-05", "Lobby");
        assert_eq!(
            first,
            dir.path().join("Home").join("2026-12-03 14-05 Lobby")
        );
        std::fs::create_dir_all(&first).expect("mkdir");
        let second = people_dir_path(dir.path(), "Home", "2026-12-03 14-05", "../Lobby");
        assert_eq!(
            second,
            dir.path().join("Home").join("2026-12-03 14-05 .._Lobby")
        );
        let third = people_dir_path(dir.path(), "Home", "2026-12-03 14-05", "Lobby");
        assert_eq!(
            third,
            dir.path().join("Home").join("2026-12-03 14-05 Lobby (2)")
        );
    }

    /// AC-26.7 for person names: unsafe, reserved, long and duplicate names (also differing
    /// only in case) become distinct safe files inside the recording's folder.
    #[test]
    fn person_names_are_safe_and_unique() {
        let dir = tempfile::tempdir().expect("dir");
        let mut names = PersonNames::default();
        let mut path = |name: &str| {
            let path = names.file_path(dir.path(), name, "opus");
            assert_eq!(path.parent(), Some(dir.path()), "{name}");
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        assert_eq!(path("Alex"), "Alex.opus");
        assert_eq!(path("Alex"), "Alex (2).opus");
        assert_eq!(path("alex"), "alex (3).opus");
        assert_eq!(path("Alex (2)"), "Alex (2) (2).opus");
        assert_eq!(path("../etc/passwd"), ".._etc_passwd.opus");
        assert_eq!(path("CON"), "_CON.opus");
        assert_eq!(path("Gamer 🎮"), "Gamer 🎮.opus");
        assert_eq!(path(""), "_.opus");
        assert_eq!(path("Alex (part 2)"), "Alex (part 2)_.opus");
        let long = path(&"x".repeat(200));
        assert_eq!(long.chars().count(), 60 + ".opus".len());
    }

    #[test]
    fn person_files_never_take_an_existing_file() {
        let dir = tempfile::tempdir().expect("dir");
        std::fs::write(dir.path().join("Alex.wav"), b"").expect("write");
        let mut names = PersonNames::default();
        assert_eq!(
            names.file_path(dir.path(), "Alex", "wav"),
            dir.path().join("Alex (2).wav")
        );
    }
}
