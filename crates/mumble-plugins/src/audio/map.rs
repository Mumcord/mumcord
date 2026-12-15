//! The file both processes map for the audio exchange (FR-19.51a).
//!
//! Mumcord creates the file in a folder only the user can read, sized for [`Layout`], and
//! names it to the helper in a message; the helper maps the same file. Nothing is inherited
//! and no name is reachable by other users. The file is deleted when Mumcord lets go of its
//! mapping (on Linux and macOS right after the helper mapped it; Windows keeps a mapped file
//! until both sides closed it).

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::Layout;

/// A mapping of exactly one [`Layout`].
pub(crate) struct Mapping {
    ptr: *mut Layout,
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

// SAFETY: the mapping is plain memory owned by this value; every field of `Layout` is an
// atomic, so shared access from several threads is sound.
unsafe impl Send for Mapping {}
// SAFETY: see `Send`.
unsafe impl Sync for Mapping {}

const LEN: usize = size_of::<Layout>();

impl Mapping {
    /// Creates a new, zeroed exchange file in `dir` and maps it.
    pub(crate) fn create(dir: &Path) -> io::Result<(Self, PathBuf)> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let name = format!(
            "mumcord-plugin-audio-{}-{}-{nanos:08x}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = dir.join(name);
        let mut options = OpenOptions::new();
        // `create_new` refuses an existing file or link at the path.
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(&path)?;
        let mapped = file.set_len(LEN as u64).and_then(|()| Self::map(&file));
        match mapped {
            Ok(mapping) => Ok((mapping, path)),
            Err(error) => {
                let _ = std::fs::remove_file(&path);
                Err(error)
            }
        }
    }

    /// Maps an exchange file Mumcord created; refuses a file of another size.
    pub(crate) fn open(file: &File) -> io::Result<Self> {
        if file.metadata()?.len() != LEN as u64 {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        Self::map(file)
    }

    pub(crate) fn layout(&self) -> &Layout {
        // SAFETY: `ptr` maps a whole `Layout` for the lifetime of `self`, page aligned; all
        // bit patterns are valid for its atomic fields.
        unsafe { &*self.ptr }
    }

    #[cfg(unix)]
    fn map(file: &File) -> io::Result<Self> {
        use std::os::fd::AsRawFd;
        // SAFETY: maps `LEN` bytes of an open file of at least that size, shared between the
        // processes; the result is checked.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                LEN,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { ptr: ptr.cast() })
    }

    #[cfg(windows)]
    fn map(file: &File) -> io::Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_ALL_ACCESS, MapViewOfFile, PAGE_READWRITE,
        };
        // SAFETY: an unnamed mapping of the whole open file; results are checked and the
        // handle is closed on every path that does not keep it.
        unsafe {
            let handle = CreateFileMappingW(
                file.as_raw_handle(),
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                0,
                std::ptr::null(),
            );
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let view = MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, LEN);
            if view.Value.is_null() {
                let error = io::Error::last_os_error();
                CloseHandle(handle);
                return Err(error);
            }
            Ok(Self {
                ptr: view.Value.cast(),
                handle,
            })
        }
    }
}

impl Drop for Mapping {
    #[cfg(unix)]
    fn drop(&mut self) {
        // SAFETY: unmaps exactly what `map` mapped; nothing borrows it past `self`.
        unsafe { libc::munmap(self.ptr.cast(), LEN) };
    }

    #[cfg(windows)]
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{MEMORY_MAPPED_VIEW_ADDRESS, UnmapViewOfFile};
        // SAFETY: unmaps the view and closes the handle `map` created.
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.ptr.cast(),
            });
            CloseHandle(self.handle);
        }
    }
}

/// The folder exchange files are created in: the user's private runtime folder where the
/// system has one (a memory file system on Linux), otherwise the user's temporary folder.
pub(crate) fn exchange_dir() -> PathBuf {
    #[cfg(target_os = "linux")]
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
        && dir.is_absolute()
        && dir.is_dir()
    {
        return dir;
    }
    std::env::temp_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_created_file_is_found_again_and_other_sizes_are_refused() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (_mapping, path) = Mapping::create(dir.path()).expect("created");
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .expect("the exchange file exists");
        assert_eq!(file.metadata().expect("metadata").len(), LEN as u64);
        assert!(Mapping::open(&file).is_ok());

        let short = dir.path().join("short");
        std::fs::write(&short, b"too short").expect("written");
        let error = Mapping::open(&File::open(&short).expect("opened"))
            .err()
            .expect("refused");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn exchange_files_go_to_an_existing_folder() {
        assert!(exchange_dir().is_dir());
    }
}
