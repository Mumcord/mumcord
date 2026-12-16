//! Per-user folders for local sockets: the single-instance socket on FreeBSD (FR-13.12) and the
//! remote-control socket (FR-23.3).
//!
//! A socket is only as private as the folder it lives in. `$XDG_RUNTIME_DIR` is a directory only
//! this user can enter. Without it — a terminal start, a minimal environment, macOS — a per-user
//! 0700 folder in the temporary directory is used, but only if it really belongs to this user;
//! another user could have created it first to read or inject messages. If it does not, the
//! socket goes into a 0700 folder in the app's own data directory, which the caller names.

use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

/// The app identifier, which also names the app's data directory.
pub const IDENTIFIER: &str = "app.mumcord.client";

/// Longest socket path that fits into `sun_path` on every Unix Mumcord runs on (104 bytes on
/// FreeBSD and macOS, NUL included).
pub const MAX_SOCKET_PATH: usize = 103;

/// This process's user id.
pub fn uid() -> u32 {
    // SAFETY: getuid has no preconditions and cannot fail.
    unsafe { libc::getuid() }
}

/// Where a socket called `name` lives: in `$XDG_RUNTIME_DIR` (or its subfolder `runtime_sub`),
/// else in one of the fallback folders. `create` makes missing folders (the side that listens);
/// without it only existing private folders count (the side that connects). `app_folder` is the
/// last fallback, a folder in the app's own data directory. Every folder that is passed over is
/// described through `skipped`. `None` when no private folder can be had.
pub fn socket_path(
    runtime_sub: Option<&str>,
    name: &str,
    create: bool,
    app_folder: Option<PathBuf>,
    skipped: impl Fn(String),
) -> Option<PathBuf> {
    socket_path_in(
        std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from),
        &std::env::temp_dir(),
        runtime_sub,
        name,
        create,
        app_folder,
        skipped,
    )
}

/// [`socket_path`] with the environment (`$XDG_RUNTIME_DIR`, the temporary directory) passed in.
fn socket_path_in(
    runtime: Option<PathBuf>,
    temp_dir: &Path,
    runtime_sub: Option<&str>,
    name: &str,
    create: bool,
    app_folder: Option<PathBuf>,
    skipped: impl Fn(String),
) -> Option<PathBuf> {
    let uid = uid();
    if let Some(runtime) = runtime
        && runtime.is_dir()
    {
        let Some(sub) = runtime_sub else {
            return Some(runtime.join(name));
        };
        let dir = runtime.join(sub);
        match usable(&dir, uid, create) {
            Ok(()) => return Some(dir.join(name)),
            Err(e) => skipped(format!("socket folder {dir:?} not used: {e}")),
        }
    }
    let shared = temp_dir.join(format!("mumcord-{uid}"));
    for dir in std::iter::once(shared).chain(app_folder) {
        let socket = dir.join(name);
        if socket.as_os_str().len() > MAX_SOCKET_PATH {
            skipped(format!("socket {socket:?} is too long for a Unix socket"));
            continue;
        }
        match usable(&dir, uid, create) {
            Ok(()) => return Some(socket),
            Err(e) => skipped(format!("socket folder {dir:?} not used: {e}")),
        }
    }
    None
}

fn usable(dir: &Path, uid: u32, create: bool) -> std::io::Result<()> {
    if create {
        private_dir(dir, uid)
    } else {
        check_existing(dir, uid)
    }
}

/// Creates `dir` with mode 0700, or accepts an existing one only if it is safe for the socket.
pub fn private_dir(dir: &Path, uid: u32) -> std::io::Result<()> {
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    check_existing(dir, uid)
}

fn check_existing(dir: &Path, uid: u32) -> std::io::Result<()> {
    // Not `metadata`: a symlink planted by another user must not be followed.
    let meta = std::fs::symlink_metadata(dir)?;
    check_private_dir(meta.file_type().is_dir(), meta.uid(), meta.mode(), uid)
        .map_err(|reason| std::io::Error::new(std::io::ErrorKind::PermissionDenied, reason))
}

/// A socket folder is safe when it is a real directory (not a symlink), owned by this user and
/// closed to group and others. Anything else may be in another user's hands.
fn check_private_dir(is_dir: bool, owner: u32, mode: u32, uid: u32) -> Result<(), String> {
    if !is_dir {
        return Err("not a directory (or a symlink)".to_owned());
    }
    if owner != uid {
        return Err(format!("owned by uid {owner}, not by this user"));
    }
    if mode & 0o077 != 0 {
        return Err(format!("mode {:o} lets other users in", mode & 0o777));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn a_new_folder_is_created_private() {
        let base = tempfile::tempdir().expect("temp dir");
        let dir = base.path().join("mumcord");
        private_dir(&dir, uid()).expect("created");
        let mode = std::fs::metadata(&dir).expect("metadata").mode();
        assert_eq!(mode & 0o077, 0, "mode {mode:o}");
    }

    #[test]
    fn an_own_0700_folder_is_accepted() {
        let base = tempfile::tempdir().expect("temp dir");
        let dir = base.path().join("mumcord");
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .expect("create");
        private_dir(&dir, uid()).expect("accepted");
    }

    #[test]
    fn a_missing_folder_is_not_created_for_a_client() {
        let base = tempfile::tempdir().expect("temp dir");
        let dir = base.path().join("mumcord");
        assert!(usable(&dir, uid(), false).is_err());
        assert!(!dir.exists());
    }

    #[test]
    fn a_symlinked_folder_is_rejected() {
        let base = tempfile::tempdir().expect("temp dir");
        let target = base.path().join("target");
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&target)
            .expect("create");
        let link = base.path().join("mumcord");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        assert!(private_dir(&link, uid()).is_err());
        assert!(usable(&link, uid(), false).is_err());
    }

    #[test]
    fn an_open_folder_is_rejected() {
        let base = tempfile::tempdir().expect("temp dir");
        let dir = base.path().join("mumcord");
        std::fs::create_dir(&dir).expect("create");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).expect("chmod");
        assert!(private_dir(&dir, uid()).is_err());
        assert!(usable(&dir, uid(), false).is_err());
    }

    #[test]
    fn only_a_private_directory_of_this_user_passes() {
        assert!(check_private_dir(true, 1001, 0o40700, 1001).is_ok());
        assert!(
            check_private_dir(true, 1002, 0o40700, 1001).is_err(),
            "other owner"
        );
        assert!(
            check_private_dir(true, 1001, 0o40750, 1001).is_err(),
            "group bits"
        );
        assert!(
            check_private_dir(true, 1001, 0o40701, 1001).is_err(),
            "other bits"
        );
        assert!(
            check_private_dir(false, 1001, 0o120700, 1001).is_err(),
            "symlink"
        );
    }

    fn collect() -> (std::cell::RefCell<Vec<String>>,) {
        (std::cell::RefCell::new(Vec::new()),)
    }

    #[test]
    fn the_runtime_dir_is_used_as_is_without_a_subfolder() {
        let runtime = tempfile::tempdir().expect("temp dir");
        let temp = tempfile::tempdir().expect("temp dir");
        let got = socket_path_in(
            Some(runtime.path().to_owned()),
            temp.path(),
            None,
            "a.sock",
            true,
            None,
            |_| {},
        );
        assert_eq!(got, Some(runtime.path().join("a.sock")));
    }

    #[test]
    fn a_runtime_subfolder_is_created_for_the_listener_only() {
        let runtime = tempfile::tempdir().expect("temp dir");
        let temp = tempfile::tempdir().expect("temp dir");
        let call = |create| {
            socket_path_in(
                Some(runtime.path().to_owned()),
                temp.path(),
                Some("mumcord"),
                "a.sock",
                create,
                None,
                |_| {},
            )
        };
        let listener = call(true).expect("created");
        assert_eq!(listener, runtime.path().join("mumcord/a.sock"));
        assert!(runtime.path().join("mumcord").is_dir());
        assert_eq!(call(false), Some(listener), "the client finds it");
    }

    #[test]
    fn an_unusable_runtime_subfolder_falls_back_and_says_why() {
        let runtime = tempfile::tempdir().expect("temp dir");
        let temp = tempfile::tempdir().expect("temp dir");
        std::fs::write(runtime.path().join("mumcord"), b"in the way").expect("file");
        let (skipped,) = collect();
        let got = socket_path_in(
            Some(runtime.path().to_owned()),
            temp.path(),
            Some("mumcord"),
            "a.sock",
            true,
            None,
            |reason| skipped.borrow_mut().push(reason),
        );
        assert_eq!(
            got,
            Some(
                temp.path()
                    .join(format!("mumcord-{}", uid()))
                    .join("a.sock")
            )
        );
        let skipped = skipped.borrow();
        assert_eq!(skipped.len(), 1);
        assert!(skipped[0].contains("not used"), "{skipped:?}");
    }

    #[test]
    fn a_missing_runtime_dir_goes_to_the_temp_folder() {
        let temp = tempfile::tempdir().expect("temp dir");
        let gone = temp.path().join("no-such-runtime");
        let got = socket_path_in(
            Some(gone),
            temp.path(),
            Some("m"),
            "a.sock",
            true,
            None,
            |_| {},
        );
        assert_eq!(
            got,
            Some(
                temp.path()
                    .join(format!("mumcord-{}", uid()))
                    .join("a.sock")
            )
        );
    }

    #[test]
    fn a_foreign_temp_folder_gives_way_to_the_app_folder() {
        let temp = tempfile::tempdir().expect("temp dir");
        let app = tempfile::tempdir().expect("temp dir");
        // Open permissions stand in for a folder another user created first.
        let shared = temp.path().join(format!("mumcord-{}", uid()));
        std::fs::create_dir(&shared).expect("create");
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o777)).expect("chmod");
        let (skipped,) = collect();
        let got = socket_path_in(
            None,
            temp.path(),
            None,
            "a.sock",
            true,
            Some(app.path().join("run")),
            |reason| skipped.borrow_mut().push(reason),
        );
        assert_eq!(got, Some(app.path().join("run/a.sock")));
        assert_eq!(skipped.borrow().len(), 1);
    }

    #[test]
    fn too_long_socket_paths_are_skipped_and_nothing_is_left_when_all_fail() {
        let base = tempfile::tempdir().expect("temp dir");
        let long = base.path().join("x".repeat(MAX_SOCKET_PATH));
        let (skipped,) = collect();
        let got = socket_path_in(
            None,
            &long,
            None,
            "a.sock",
            true,
            Some(long.clone()),
            |reason| skipped.borrow_mut().push(reason),
        );
        assert_eq!(got, None);
        let skipped = skipped.borrow();
        assert_eq!(skipped.len(), 2);
        assert!(
            skipped.iter().all(|r| r.contains("too long")),
            "{skipped:?}"
        );
    }
}
