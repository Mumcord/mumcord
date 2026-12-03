//! The official Mumble game plugins on this computer (FR-1.42b, spec 19 section 16).
//!
//! Nothing here runs a plugin. The folders of [`plugin_dirs`] are scanned by reading files as
//! data only ([`Scanner`]): name, size and SHA-256 fingerprint, and the exported functions
//! from the export table, which tell a positional game plugin apart from other libraries.
//! The engine starts every approved and enabled plugin in a helper process of its own and
//! hands it the [`running_programs`]; a plugin that crashes or hangs ends only its helper.
//!
//! [`access`] tells whether a plugin file lies in a protected Mumble installation, where an
//! approval may follow an update of the file (FR-19.87).

pub mod access;
mod processes;
mod scan;

use std::path::PathBuf;

pub use access::{FolderAccess, SystemAccess, is_protected};
pub use scan::{GamePluginFile, Scanner, fingerprint_file};

/// What kind of folder a game plugin was found in, for the settings (FR-19.83).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderKind {
    /// Mumcord's own `<data>/plugins` folder.
    Mumcord,
    /// The user's own Mumble plugin folder.
    UserMumble,
    /// The plugin folder of an installed Mumble.
    MumbleInstallation,
}

/// A folder searched for game plugins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginDir {
    pub path: PathBuf,
    pub kind: FolderKind,
}

/// The folders searched for plugins, in order of precedence: Mumcord's own folder first, then
/// the user's and the system's Mumble plugin folders where they exist. A plugin identifier
/// found in several folders is taken from the first (FR-19.80).
pub fn plugin_dirs(mumcord_dir: PathBuf) -> Vec<PluginDir> {
    let mut dirs = vec![PluginDir {
        path: mumcord_dir,
        kind: FolderKind::Mumcord,
    }];
    dirs.extend(mumble_dirs());
    dirs
}

fn user(path: PathBuf) -> PluginDir {
    PluginDir {
        path,
        kind: FolderKind::UserMumble,
    }
}

fn installation(path: PathBuf) -> PluginDir {
    PluginDir {
        path,
        kind: FolderKind::MumbleInstallation,
    }
}

#[cfg(target_os = "linux")]
fn mumble_dirs() -> Vec<PluginDir> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    let mut dirs: Vec<PluginDir> = data
        .map(|d| user(d.join("Mumble/Mumble/Plugins")))
        .into_iter()
        .collect();
    dirs.extend(
        [
            "/usr/lib/mumble/plugins",
            "/usr/lib64/mumble/plugins",
            "/usr/lib/x86_64-linux-gnu/mumble/plugins",
            "/usr/lib/aarch64-linux-gnu/mumble/plugins",
            "/usr/local/lib/mumble/plugins",
        ]
        .map(|path| installation(PathBuf::from(path))),
    );
    dirs
}

#[cfg(target_os = "macos")]
fn mumble_dirs() -> Vec<PluginDir> {
    let mut dirs: Vec<PluginDir> = std::env::var_os("HOME")
        .map(|h| user(PathBuf::from(h).join("Library/Application Support/Mumble/Mumble/Plugins")))
        .into_iter()
        .collect();
    dirs.push(installation(PathBuf::from(
        "/Applications/Mumble.app/Contents/Plugins",
    )));
    dirs
}

#[cfg(windows)]
fn mumble_dirs() -> Vec<PluginDir> {
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let mut dirs = Vec::new();
    for base in [env("APPDATA"), env("LOCALAPPDATA")].into_iter().flatten() {
        dirs.push(user(base.join(r"Mumble\Mumble\Plugins")));
    }
    if let Some(programs) = env("ProgramFiles") {
        dirs.push(installation(programs.join(r"Mumble\client\plugins")));
        dirs.push(installation(programs.join(r"Mumble\plugins")));
    }
    dirs
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn mumble_dirs() -> Vec<PluginDir> {
    // No Mumble folders are known on this system; the helpers are used everywhere else.
    let _ = (user, installation);
    Vec::new()
}

/// The running programs (executable name, process id), as handed to
/// `mumble_initPositionalData` by the helper of every plugin that delivers positions.
pub fn running_programs() -> Vec<(String, u64)> {
    processes::running()
        .into_iter()
        .map(|(name, pid)| (name.to_string_lossy().into_owned(), pid))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mumble_dirs_come_after_mumcords_own() {
        let dirs = plugin_dirs(PathBuf::from("/data/plugins"));
        assert_eq!(
            dirs[0],
            PluginDir {
                path: PathBuf::from("/data/plugins"),
                kind: FolderKind::Mumcord
            }
        );
        assert!(dirs[1..].iter().all(|dir| dir.kind != FolderKind::Mumcord));
    }
}
