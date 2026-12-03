//! Whether a game plugin file lies in a protected Mumble installation (FR-19.87): the current
//! user can change neither the file nor its folder, and Mumcord does not run with
//! administrator or root rights. Only an administrator (in practice a package manager or
//! Mumble's installer) can replace such a file, so an approval may follow its updates.
//!
//! The operating system's own access check decides; [`FolderAccess`] lets tests replace it
//! (AC-19.58).

use std::path::Path;

/// The access checks the protected-folder rule needs.
pub trait FolderAccess: Send + Sync {
    /// The current user may change this file, or create files in this folder. When the
    /// answer is unclear, `true`: a file is only ever trusted for being out of reach.
    fn writable(&self, path: &Path) -> bool;
    /// Mumcord runs with administrator or root rights.
    fn elevated(&self) -> bool;
}

/// Whether `file` may follow an update without asking again (FR-19.87).
pub fn is_protected(access: &dyn FolderAccess, file: &Path) -> bool {
    let Some(folder) = file.parent() else {
        return false;
    };
    !access.elevated() && !access.writable(file) && !access.writable(folder)
}

/// The checks of the running system.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemAccess;

#[cfg(unix)]
impl FolderAccess for SystemAccess {
    fn writable(&self, path: &Path) -> bool {
        use std::os::unix::ffi::OsStrExt;
        let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
            return true;
        };
        // SAFETY: a NUL-terminated path that outlives the call.
        if unsafe { libc::access(path.as_ptr(), libc::W_OK) } == 0 {
            return true;
        }
        // Only a refusal counts (a read-only file system is one too); a file that is gone is
        // not thereby out of reach.
        !matches!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::EACCES | libc::EPERM | libc::EROFS)
        )
    }

    fn elevated(&self) -> bool {
        // SAFETY: no arguments, cannot fail.
        unsafe { libc::geteuid() == 0 }
    }
}

#[cfg(windows)]
impl FolderAccess for SystemAccess {
    fn writable(&self, path: &Path) -> bool {
        use std::os::windows::fs::OpenOptionsExt;
        /// `FILE_FLAG_BACKUP_SEMANTICS`: needed to open a folder at all.
        const BACKUP_SEMANTICS: u32 = 0x0200_0000;
        // Asking for write access changes nothing in the file or folder. Only a refusal
        // counts: a file that another program holds open is not thereby out of reach.
        match std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(BACKUP_SEMANTICS)
            .open(path)
        {
            Ok(_) => true,
            Err(error) => error.kind() != std::io::ErrorKind::PermissionDenied,
        }
    }

    fn elevated(&self) -> bool {
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
        use windows_sys::Win32::Security::{
            GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
        };
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: the pseudo handle of this process and a writable handle slot.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            // Unknown: counting it as elevated keeps every file asking again.
            return true;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut written = 0u32;
        // SAFETY: an open token and a buffer of the size passed.
        let ok = unsafe {
            GetTokenInformation(
                token,
                TokenElevation,
                (&raw mut elevation).cast(),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut written,
            )
        };
        // SAFETY: the token was opened above and is closed once.
        unsafe { CloseHandle(token) };
        ok == 0 || elevation.TokenIsElevated != 0
    }
}

#[cfg(not(any(unix, windows)))]
impl FolderAccess for SystemAccess {
    fn writable(&self, _path: &Path) -> bool {
        true
    }

    fn elevated(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test double: the paths the user may write, and whether Mumcord runs elevated.
    struct Fake {
        writable: Vec<&'static str>,
        elevated: bool,
    }

    impl FolderAccess for Fake {
        fn writable(&self, path: &Path) -> bool {
            self.writable.iter().any(|p| Path::new(p) == path)
        }

        fn elevated(&self) -> bool {
            self.elevated
        }
    }

    /// AC-19.58: only "not writable by the user" together with "not running as
    /// administrator" makes a file protected.
    #[test]
    fn only_files_out_of_the_users_reach_are_protected() {
        let file = Path::new("/usr/lib/mumble/plugins/libgtav.so");
        let fake = |writable, elevated| Fake { writable, elevated };
        assert!(is_protected(&fake(vec![], false), file));
        assert!(!is_protected(&fake(vec![], true), file));
        assert!(!is_protected(
            &fake(vec!["/usr/lib/mumble/plugins/libgtav.so"], false),
            file
        ));
        assert!(!is_protected(
            &fake(vec!["/usr/lib/mumble/plugins"], false),
            file
        ));
        assert!(!is_protected(&fake(vec![], false), Path::new("")));
    }

    #[cfg(unix)]
    #[test]
    fn the_system_check_sees_the_users_own_files_as_writable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("libgtav.so");
        std::fs::write(&file, b"x").expect("write");
        assert!(!is_protected(&SystemAccess, &file));
        assert!(SystemAccess.writable(dir.path()));
    }
}
