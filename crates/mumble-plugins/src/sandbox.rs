//! The opt-in sandbox of a plugin's helper process (spec 19, section 8.6; #981).
//!
//! Off by default; the user switches it on per plugin. The helper then restricts itself with
//! the operating system's tools before the plugin's library is loaded (FreeBSD: right after,
//! see below), so nothing of the plugin ever runs with more rights than the sandbox leaves:
//!
//! - **Linux:** Landlock limits file access to what the helper needs (system libraries, the
//!   plugin's own folder) and a seccomp filter refuses network sockets, starting programs and
//!   opening files for writing. Landlock also forbids reading the memory
//!   of any process outside the sandbox, so a plugin with "Positional data" gets the seccomp
//!   filter only: it can still read files, but not change them. A kernel without Landlock
//!   gets the same, and the user is told.
//! - **Windows:** a Job Object that allows no second process, and for plugins without
//!   "Positional data" a process token lowered to low integrity, which cannot change the
//!   user's files. Low integrity would also forbid `ReadProcessMemory` on a game, so
//!   positional plugins keep their token. Neither blocks the network.
//! - **macOS:** a sandbox profile that refuses the network, starting programs, changing files
//!   and reading the user's home folder. `task_for_pid` stays allowed.
//!
//! The helper never opens a file for writing itself: the audio exchange file arrives already
//! open from Mumcord (`crate::spawn::FilePass`); on Windows the low-integrity token could not
//! open it anyway. An allowance
//! to write in the exchange folder could not be held to that folder: seccomp cannot see a
//! path, so `..` or a link would reach every other file.
//! - **FreeBSD:** Capsicum capability mode, entered after the library is loaded (loading needs
//!   paths). It forbids reading another process's memory, so a positional plugin is not
//!   restricted there.
//!
//! What a sandbox blocks is described by [`SandboxLimits`]: [`planned`] says what it will
//! block on this computer, the helper reports what it did block when the plugin starts.
//! Blocked calls fail with an error the plugin sees; nothing is ever ended for it.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Mumcord → helper: switch the sandbox on, with or without reading game memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxRequest {
    /// "Positional data" is on: the plugin may read the memory of other programs (games).
    pub game_memory: bool,
}

/// How far a sandbox limits the user's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileLimit {
    /// Neither read nor changed, apart from the plugin's own folder and the system's
    /// libraries.
    Blocked,
    /// Readable, but not changed.
    ChangesBlocked,
    /// Not limited.
    Open,
}

/// Why a sandbox blocks less than it could.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxNote {
    /// The Linux kernel has no Landlock, so files can still be read.
    NoLandlock,
    /// Reading the game's memory ("Positional data") needs the sandbox to leave more open.
    GameMemory,
    /// This system has no sandbox for plugins.
    Unsupported,
}

/// What a sandbox blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxLimits {
    pub files: FileLimit,
    /// Network connections are blocked.
    pub network: bool,
    /// Starting other programs is blocked.
    pub programs: bool,
    #[serde(default)]
    pub note: Option<SandboxNote>,
}

/// What the sandbox for `request` blocks on this computer.
pub fn planned(request: SandboxRequest) -> SandboxLimits {
    imp::planned(request)
}

/// The helper's side: restricts the helper before the plugin's library is loaded. `library`
/// is the plugin's library. An error means the sandbox could not be set up; the plugin must
/// then not be loaded.
pub(crate) fn enter(request: SandboxRequest, library: &Path) -> Result<SandboxLimits, String> {
    imp::enter(request, library)
}

/// The helper's side, right after the library is loaded and before any of its functions is
/// called. Only FreeBSD has something to do here.
pub(crate) fn after_load() -> Result<(), String> {
    imp::after_load()
}

fn limits(files: FileLimit, network: bool, programs: bool) -> SandboxLimits {
    SandboxLimits {
        files,
        network,
        programs,
        note: None,
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    use landlock::{
        ABI, Access, AccessFs, Ruleset, RulesetAttr, RulesetCreatedAttr, RulesetStatus,
        path_beneath_rules,
    };
    use seccompiler::{
        BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
        SeccompRule,
    };

    use super::{FileLimit, SandboxLimits, SandboxNote, SandboxRequest, limits};

    const LANDLOCK_ABI: ABI = ABI::V5;

    /// Whether the running kernel has Landlock.
    fn landlock_available() -> bool {
        // SAFETY: asks for the Landlock ABI version (flag 1); no ruleset is created.
        let version = unsafe {
            libc::syscall(
                libc::SYS_landlock_create_ruleset,
                std::ptr::null::<libc::c_void>(),
                0usize,
                1u32,
            )
        };
        version >= 1
    }

    fn outcome(request: SandboxRequest, landlock: bool) -> SandboxLimits {
        let mut limits = limits(FileLimit::ChangesBlocked, true, true);
        if request.game_memory {
            limits.note = Some(SandboxNote::GameMemory);
        } else if landlock {
            limits.files = FileLimit::Blocked;
        } else {
            limits.note = Some(SandboxNote::NoLandlock);
        }
        limits
    }

    pub(super) fn planned(request: SandboxRequest) -> SandboxLimits {
        outcome(request, landlock_available())
    }

    pub(super) fn enter(request: SandboxRequest, library: &Path) -> Result<SandboxLimits, String> {
        // Landlock would also forbid reading a game's memory: a domain may only look into
        // processes inside it (see the module documentation).
        let landlock = !request.game_memory && restrict_files(library)?;
        filter_system_calls(request)?;
        Ok(outcome(request, landlock))
    }

    pub(super) fn after_load() -> Result<(), String> {
        Ok(())
    }

    /// Folders a dynamically loaded library and its dependencies are read from on the usual
    /// distributions, Flatpak, Nix and Guix.
    const SYSTEM_READ: &[&str] = &[
        "/usr", "/lib", "/lib64", "/lib32", "/etc", "/opt", "/app", "/nix", "/gnu",
    ];

    /// Landlock: the helper can read the system's libraries and its own and the plugin's
    /// folders; nothing else. `Ok(false)` if the kernel has no Landlock.
    fn restrict_files(library: &Path) -> Result<bool, String> {
        let error = |e: landlock::RulesetError| format!("Landlock: {e}");
        let read = AccessFs::from_read(LANDLOCK_ABI);
        let all = AccessFs::from_all(LANDLOCK_ABI);
        let mut readable: Vec<PathBuf> = SYSTEM_READ.iter().map(PathBuf::from).collect();
        readable.extend(library.parent().map(Path::to_path_buf));
        // The helper's own installation (an AppImage or a build folder): `<prefix>/lib/mumcord`.
        if let Ok(exe) = std::env::current_exe() {
            readable.extend(exe.parent().and_then(Path::parent).map(Path::to_path_buf));
        }
        readable.extend(
            ["/proc/self", "/sys/devices/system/cpu", "/dev/urandom"]
                .iter()
                .map(PathBuf::from),
        );
        let writable = [PathBuf::from("/dev/null"), PathBuf::from("/dev/zero")];
        let status = Ruleset::default()
            .handle_access(all)
            .map_err(error)?
            .create()
            .map_err(error)?
            .add_rules(path_beneath_rules(
                readable.iter().filter(|p| p.exists()),
                read,
            ))
            .map_err(error)?
            .add_rules(path_beneath_rules(
                writable.iter().filter(|p| p.exists()),
                all,
            ))
            .map_err(error)?
            .restrict_self()
            .map_err(error)?;
        Ok(status.ruleset != RulesetStatus::NotEnforced)
    }

    fn condition(arg: u8, op: SeccompCmpOp, value: u64) -> Result<SeccompCondition, String> {
        SeccompCondition::new(arg, SeccompCmpArgLen::Dword, op, value).map_err(|e| e.to_string())
    }

    fn rule(conditions: Vec<SeccompCondition>) -> Result<SeccompRule, String> {
        SeccompRule::new(conditions).map_err(|e| e.to_string())
    }

    /// Open flags that change a file.
    const WRITE_FLAGS: [libc::c_int; 4] =
        [libc::O_WRONLY, libc::O_RDWR, libc::O_CREAT, libc::O_TRUNC];

    /// seccomp: refuses network sockets, starting programs, changing files and, without
    /// `game_memory`, reading other processes. Every other system call stays allowed, so the
    /// C library and the plugin keep working.
    fn filter_system_calls(request: SandboxRequest) -> Result<(), String> {
        let mut rules: BTreeMap<i64, Vec<SeccompRule>> = BTreeMap::new();
        let always = [
            libc::SYS_socket,
            libc::SYS_execve,
            libc::SYS_execveat,
            libc::SYS_ptrace,
            libc::SYS_process_vm_writev,
            libc::SYS_openat2,
            // io_uring opens files without a system call seccomp could look at.
            libc::SYS_io_uring_setup,
            libc::SYS_unlinkat,
            libc::SYS_renameat,
            libc::SYS_renameat2,
            libc::SYS_mkdirat,
            libc::SYS_linkat,
            libc::SYS_symlinkat,
            libc::SYS_mknodat,
            libc::SYS_truncate,
            libc::SYS_fchmodat,
        ];
        for call in always {
            rules.insert(call, Vec::new());
        }
        #[cfg(target_arch = "x86_64")]
        for call in [
            libc::SYS_creat,
            libc::SYS_unlink,
            libc::SYS_rename,
            libc::SYS_mkdir,
            libc::SYS_rmdir,
            libc::SYS_link,
            libc::SYS_symlink,
            libc::SYS_mknod,
            libc::SYS_chmod,
        ] {
            rules.insert(call, Vec::new());
        }
        if !request.game_memory {
            rules.insert(libc::SYS_process_vm_readv, Vec::new());
        }
        // openat with a flag that changes a file, whatever folder it is relative to: seccomp
        // cannot see the path, so no folder could be let through without `..` and links
        // reaching every other file. The exchange file arrives open instead.
        let mut openat = Vec::new();
        for flag in WRITE_FLAGS {
            let flag = u64::from(flag.cast_unsigned());
            openat.push(rule(vec![condition(
                2,
                SeccompCmpOp::MaskedEq(flag),
                flag,
            )?])?);
        }
        rules.insert(libc::SYS_openat, openat);
        #[cfg(target_arch = "x86_64")]
        {
            let mut open = Vec::new();
            for flag in WRITE_FLAGS {
                let flag = u64::from(flag.cast_unsigned());
                open.push(rule(vec![condition(
                    1,
                    SeccompCmpOp::MaskedEq(flag),
                    flag,
                )?])?);
            }
            rules.insert(libc::SYS_open, open);
        }
        let arch = std::env::consts::ARCH
            .try_into()
            .map_err(|_| format!("no system call filter for {}", std::env::consts::ARCH))?;
        let filter = SeccompFilter::new(
            rules,
            SeccompAction::Allow,
            SeccompAction::Errno(libc::EPERM.cast_unsigned()),
            arch,
        )
        .map_err(|e| e.to_string())?;
        let program: BpfProgram = filter
            .try_into()
            .map_err(|e: seccompiler::BackendError| e.to_string())?;
        // Every thread, should the C library have started one already.
        seccompiler::apply_filter_all_threads(&program).map_err(|e| format!("seccomp: {e}"))
    }
}

#[cfg(target_os = "freebsd")]
mod imp {
    use std::io;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::{FileLimit, SandboxLimits, SandboxNote, SandboxRequest, limits};

    /// Capability mode is entered after the library is loaded.
    static PENDING: AtomicBool = AtomicBool::new(false);

    unsafe extern "C" {
        fn cap_enter() -> libc::c_int;
    }

    pub(super) fn planned(request: SandboxRequest) -> SandboxLimits {
        if request.game_memory {
            SandboxLimits {
                note: Some(SandboxNote::GameMemory),
                ..limits(FileLimit::Open, false, false)
            }
        } else {
            limits(FileLimit::Blocked, true, true)
        }
    }

    pub(super) fn enter(request: SandboxRequest, _library: &Path) -> Result<SandboxLimits, String> {
        if !request.game_memory {
            PENDING.store(true, Ordering::Relaxed);
        }
        Ok(planned(request))
    }

    pub(super) fn after_load() -> Result<(), String> {
        if !PENDING.swap(false, Ordering::Relaxed) {
            return Ok(());
        }
        // SAFETY: no arguments; only restricts this process.
        if unsafe { cap_enter() } != 0 {
            return Err(format!("Capsicum: {}", io::Error::last_os_error()));
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{CStr, CString, c_char, c_int};
    use std::path::Path;

    use super::{FileLimit, SandboxLimits, SandboxRequest, limits};

    unsafe extern "C" {
        fn sandbox_init(profile: *const c_char, flags: u64, errorbuf: *mut *mut c_char) -> c_int;
        fn sandbox_free_error(errorbuf: *mut c_char);
    }

    pub(super) fn planned(_request: SandboxRequest) -> SandboxLimits {
        limits(FileLimit::Blocked, true, true)
    }

    /// A path as a string literal of the sandbox profile language.
    fn literal(path: &Path) -> String {
        let text = path.to_string_lossy();
        format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
    }

    /// The profile: everything the helper does not need to restrict stays as it is (the last
    /// matching rule wins), so `task_for_pid` for positional plugins keeps working.
    fn profile(library: &Path) -> String {
        let library_dir = library.parent().unwrap_or(library);
        let home = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .filter(|home| home.is_absolute());
        let mut profile = String::from(
            "(version 1)\n(allow default)\n\
             (deny network-outbound (remote ip \"*:*\"))\n\
             (deny network-inbound (local ip \"*:*\"))\n\
             (deny network-bind (local ip \"*:*\"))\n\
             (deny process-exec*)\n(deny process-fork)\n(deny file-write*)\n",
        );
        if let Some(home) = home {
            profile.push_str(&format!("(deny file-read* (subpath {}))\n", literal(&home)));
        }
        // No folder is writable: the audio exchange file arrives already open.
        profile.push_str(&format!(
            "(allow file-read* (subpath {lib}))\n\
             (allow file-write* (literal \"/dev/null\"))\n",
            lib = literal(library_dir),
        ));
        profile
    }

    pub(super) fn enter(request: SandboxRequest, library: &Path) -> Result<SandboxLimits, String> {
        let profile = CString::new(profile(library))
            .map_err(|_| "a path holds a NUL character".to_owned())?;
        let mut error: *mut c_char = std::ptr::null_mut();
        // SAFETY: a NUL-terminated profile; flags 0 means the text is the profile itself.
        // The error text is freed with the function made for it.
        let code = unsafe { sandbox_init(profile.as_ptr(), 0, &raw mut error) };
        if code != 0 {
            let detail = if error.is_null() {
                "sandbox_init failed".to_owned()
            } else {
                // SAFETY: sandbox_init set a NUL-terminated message.
                let text = unsafe { CStr::from_ptr(error) }
                    .to_string_lossy()
                    .into_owned();
                // SAFETY: the message came from sandbox_init and is freed once.
                unsafe { sandbox_free_error(error) };
                text
            };
            return Err(format!("macOS sandbox: {detail}"));
        }
        Ok(planned(request))
    }

    pub(super) fn after_load() -> Result<(), String> {
        Ok(())
    }
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::path::Path;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        CreateWellKnownSid, SECURITY_MAX_SID_SIZE, SID_AND_ATTRIBUTES, SetTokenInformation,
        TOKEN_ADJUST_DEFAULT, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel,
        WinLowLabelSid,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    use super::{FileLimit, SandboxLimits, SandboxNote, SandboxRequest, limits};

    /// `SE_GROUP_INTEGRITY` of `winnt.h`, without pulling in all of `SystemServices`.
    const SE_GROUP_INTEGRITY: u32 = 0x20;

    pub(super) fn planned(request: SandboxRequest) -> SandboxLimits {
        if request.game_memory {
            SandboxLimits {
                note: Some(SandboxNote::GameMemory),
                ..limits(FileLimit::Open, false, true)
            }
        } else {
            limits(FileLimit::ChangesBlocked, false, true)
        }
    }

    fn last_error(what: &str) -> String {
        format!("{what}: {}", io::Error::last_os_error())
    }

    /// Puts the helper into a Job Object that allows no second process. The handle stays open
    /// for the helper's lifetime on purpose: the limit lives as long as the job.
    fn forbid_programs() -> Result<(), String> {
        // SAFETY: plain Win32 calls with checked results; the structure is zeroed and only
        // the limit flags and the process count are set.
        unsafe {
            let job: HANDLE = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(last_error("CreateJobObject"));
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
            info.BasicLimitInformation.ActiveProcessLimit = 1;
            let set = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
                    .unwrap_or(u32::MAX),
            );
            if set == 0 {
                let error = last_error("SetInformationJobObject");
                CloseHandle(job);
                return Err(error);
            }
            if AssignProcessToJobObject(job, GetCurrentProcess()) == 0 {
                let error = last_error("AssignProcessToJobObject");
                CloseHandle(job);
                return Err(error);
            }
        }
        Ok(())
    }

    /// Lowers the helper's own token to low integrity: it can no longer change anything of
    /// medium integrity, which is every file and registry key of the user.
    fn lower_integrity() -> Result<(), String> {
        // SAFETY: plain Win32 calls with checked results; the SID buffer is large enough for
        // any well-known SID and outlives the call that reads it.
        unsafe {
            let mut token: HANDLE = std::ptr::null_mut();
            if OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_ADJUST_DEFAULT | TOKEN_QUERY,
                &raw mut token,
            ) == 0
            {
                return Err(last_error("OpenProcessToken"));
            }
            let mut sid = [0u8; SECURITY_MAX_SID_SIZE as usize];
            let mut size = SECURITY_MAX_SID_SIZE;
            if CreateWellKnownSid(
                WinLowLabelSid,
                std::ptr::null_mut(),
                sid.as_mut_ptr().cast(),
                &raw mut size,
            ) == 0
            {
                let error = last_error("CreateWellKnownSid");
                CloseHandle(token);
                return Err(error);
            }
            let label = TOKEN_MANDATORY_LABEL {
                Label: SID_AND_ATTRIBUTES {
                    Sid: sid.as_mut_ptr().cast(),
                    Attributes: SE_GROUP_INTEGRITY,
                },
            };
            let set = SetTokenInformation(
                token,
                TokenIntegrityLevel,
                (&raw const label).cast(),
                u32::try_from(size_of::<TOKEN_MANDATORY_LABEL>()).unwrap_or(u32::MAX) + size,
            );
            let error = (set == 0).then(|| last_error("SetTokenInformation"));
            CloseHandle(token);
            error.map_or(Ok(()), Err)
        }
    }

    pub(super) fn enter(request: SandboxRequest, _library: &Path) -> Result<SandboxLimits, String> {
        forbid_programs()?;
        // Low integrity also forbids ReadProcessMemory on a game of medium integrity.
        if !request.game_memory {
            lower_integrity()?;
        }
        Ok(planned(request))
    }

    pub(super) fn after_load() -> Result<(), String> {
        Ok(())
    }
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "macos",
    windows
)))]
mod imp {
    use std::io;
    use std::path::Path;

    use super::{FileLimit, SandboxLimits, SandboxNote, SandboxRequest, limits};

    pub(super) fn planned(_request: SandboxRequest) -> SandboxLimits {
        SandboxLimits {
            note: Some(SandboxNote::Unsupported),
            ..limits(FileLimit::Open, false, false)
        }
    }

    pub(super) fn enter(
        _request: SandboxRequest,
        _library: &Path,
    ) -> Result<SandboxLimits, String> {
        Err("this system has no sandbox for plugins".to_owned())
    }

    pub(super) fn after_load() -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_positional_plugin_is_never_promised_more_than_without_positional_data() {
        let strict = planned(SandboxRequest { game_memory: false });
        let positional = planned(SandboxRequest { game_memory: true });
        let rank = |files| match files {
            FileLimit::Blocked => 2,
            FileLimit::ChangesBlocked => 1,
            FileLimit::Open => 0,
        };
        assert!(rank(positional.files) <= rank(strict.files));
        assert!(!positional.network || strict.network);
        assert!(!positional.programs || strict.programs);
    }

    #[test]
    fn limits_travel_as_json() {
        let limits = SandboxLimits {
            files: FileLimit::ChangesBlocked,
            network: true,
            programs: true,
            note: Some(SandboxNote::NoLandlock),
        };
        let json = serde_json::to_string(&limits).expect("serialize");
        assert_eq!(
            json,
            r#"{"files":"changes_blocked","network":true,"programs":true,"note":"no_landlock"}"#
        );
        assert_eq!(
            serde_json::from_str::<SandboxLimits>(&json).ok(),
            Some(limits)
        );
    }
}
