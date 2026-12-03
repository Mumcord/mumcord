//! Folder and file names of recordings (FR-26.19). Server and channel names come from the
//! server or the user and are untrusted: they are made safe on Linux, Windows and macOS so a
//! name can never leave the recordings folder.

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
    let base = format!("{started} {}", safe_name(channel));
    let mut path = dir.join(format!("{base}.{extension}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base} ({n}).{extension}"));
        n += 1;
    }
    path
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
}
