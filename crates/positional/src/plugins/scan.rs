//! Finding game plugins by reading their files as data (FR-19.80 … FR-19.82). A library is
//! never opened as code here: opening it would already run its initialisers.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use mumcord_mumble_plugins::abi::symbols;
use mumcord_mumble_plugins::inspect::{inspect_library, sha256_hex};
use mumcord_mumble_plugins::install::PluginId;

use super::{FolderKind, PluginDir};

/// The functions that make a Mumble plugin a game plugin, on top of the six mandatory ones.
const POSITIONAL_FUNCTIONS: [&str; 3] = [
    symbols::INIT_POSITIONAL_DATA,
    symbols::FETCH_POSITIONAL_DATA,
    symbols::SHUTDOWN_POSITIONAL_DATA,
];

/// A game plugin file as found on disk. Nothing of it has run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamePluginFile {
    /// The id by the rule of FR-19.12: the file name without `lib` prefix and extension, in
    /// lower case.
    pub id: String,
    pub path: PathBuf,
    pub file_name: String,
    /// The folder it was found in.
    pub folder: PathBuf,
    pub kind: FolderKind,
    pub size: u64,
    /// SHA-256 of the file as 64 lower-case hex digits.
    pub sha256: String,
}

/// What reading a file gave, for files that did not change since.
struct Cached {
    size: u64,
    modified: Option<SystemTime>,
    /// The fingerprint, or `None` if the file is no game plugin.
    sha256: Option<String>,
}

/// Scans the plugin folders. Keeps what it read per path, size and modification time for as
/// long as it lives, so a scan reads only new and changed files again (FR-19.82).
#[derive(Default)]
pub struct Scanner {
    cache: HashMap<PathBuf, Cached>,
}

impl Scanner {
    /// The game plugins in `dirs`, in order of precedence; an id found in several folders is
    /// taken from the first (FR-19.80). Blocking: reads every new or changed file.
    pub fn scan(&mut self, dirs: &[PluginDir]) -> Vec<GamePluginFile> {
        let mut found: Vec<GamePluginFile> = Vec::new();
        let mut seen = HashSet::new();
        for dir in dirs {
            let Ok(entries) = std::fs::read_dir(&dir.path) else {
                continue;
            };
            let mut paths: Vec<PathBuf> = entries.filter_map(|e| Some(e.ok()?.path())).collect();
            paths.sort();
            for path in paths {
                let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                let Ok(id) = PluginId::from_file_name(file_name) else {
                    continue;
                };
                if found.iter().any(|file| file.id == id.as_str()) {
                    continue;
                }
                let Ok(metadata) = std::fs::metadata(&path) else {
                    continue;
                };
                if !metadata.is_file() {
                    continue;
                }
                seen.insert(path.clone());
                let size = metadata.len();
                let modified = metadata.modified().ok();
                let sha256 = match self.cache.get(&path) {
                    Some(cached) if cached.size == size && cached.modified == modified => {
                        cached.sha256.clone()
                    }
                    _ => {
                        let sha256 = read_game_plugin(id.as_str(), &path);
                        self.cache.insert(
                            path.clone(),
                            Cached {
                                size,
                                modified,
                                sha256: sha256.clone(),
                            },
                        );
                        sha256
                    }
                };
                if let Some(sha256) = sha256 {
                    found.push(GamePluginFile {
                        id: id.as_str().to_owned(),
                        file_name: file_name.to_owned(),
                        folder: dir.path.clone(),
                        kind: dir.kind,
                        size,
                        sha256,
                        path,
                    });
                }
            }
        }
        self.cache.retain(|path, _| seen.contains(path));
        found
    }
}

/// The fingerprint of a file that is a positional game plugin; `None` for any other file.
fn read_game_plugin(id: &str, path: &Path) -> Option<String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::debug!(plugin = id, error = ?error.kind(), "plugin file not readable");
            return None;
        }
    };
    let info = match inspect_library(&bytes) {
        Ok(info) => info,
        Err(error) => {
            tracing::debug!(plugin = id, reason = %error, "library skipped");
            return None;
        }
    };
    let positional = POSITIONAL_FUNCTIONS
        .iter()
        .all(|function| info.exports.iter().any(|export| export == function));
    if !positional {
        tracing::debug!(plugin = id, "library skipped: delivers no positions");
        return None;
    }
    Some(info.sha256)
}

/// The SHA-256 fingerprint of a file as it is now, read in full: the check before a plugin
/// is started, which never trusts the scan's cache.
pub fn fingerprint_file(path: &Path) -> std::io::Result<String> {
    Ok(sha256_hex(&std::fs::read(path)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(path: &Path, kind: FolderKind) -> PluginDir {
        PluginDir {
            path: path.to_path_buf(),
            kind,
        }
    }

    fn library(name: &str) -> String {
        format!(
            "{}{name}.{}",
            std::env::consts::DLL_PREFIX,
            std::env::consts::DLL_EXTENSION
        )
    }

    #[test]
    fn files_that_are_no_libraries_of_mumble_plugins_are_skipped_without_running_them() {
        let first = tempfile::tempdir().expect("tempdir");
        std::fs::write(first.path().join("readme.txt"), b"hello").expect("write");
        std::fs::write(first.path().join(library("broken")), b"not a library").expect("write");
        let mut scanner = Scanner::default();
        let found = scanner.scan(&[dir(first.path(), FolderKind::Mumcord)]);
        assert_eq!(found, []);
        // The broken file is remembered as "no game plugin" until it changes.
        assert_eq!(scanner.cache.len(), 1);
    }

    #[test]
    fn the_fingerprint_is_that_of_the_whole_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("file");
        std::fs::write(&path, b"abc").expect("write");
        assert_eq!(
            fingerprint_file(&path).expect("read"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
