//! Starting the helper process with nothing but its private channel (FR-19.55a).
//!
//! The channel is a socket pair (Unix) or a pair of anonymous pipes (Windows) that Mumcord
//! creates; nothing listens anywhere and no other program can reach it. The helper inherits
//! exactly that channel: no other open file or socket of Mumcord, no standard input or output
//! (so a plugin printing text cannot disturb the messages), and an environment reduced to an
//! allow-list (see [`helper_env`]).
//!
//! This module is the low level below [`crate::supervisor`]; the engine uses the supervisor.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

/// Command-line switch of the helper that names its end of the channel.
pub const CHANNEL_ARG: &str = "--channel";

/// File name of the helper program.
pub const HELPER_NAME: &str = if cfg!(windows) {
    "mumcord-mumble-plugin-host.exe"
} else {
    "mumcord-mumble-plugin-host"
};

/// Environment variable that overrides where the helper program is looked for.
pub const HELPER_PATH_ENV: &str = "MUMCORD_MUMBLE_PLUGIN_HOST";

/// Where the helper program is: the path in [`HELPER_PATH_ENV`], else next to Mumcord's own
/// executable (a build directory, the Windows installation and portable folder, `Contents/MacOS`
/// of the macOS app), else in `../lib/mumcord/` (the Linux packages and the AppImage, whose
/// executable is in `usr/bin`; the FreeBSD package). `None` if it is in none of them.
pub fn helper_path() -> Option<PathBuf> {
    find_helper(
        std::env::var_os(HELPER_PATH_ENV),
        std::env::current_exe().ok().as_deref(),
    )
}

/// [`helper_path`] for a given override and executable. A set override is the only place looked
/// at: a wrong one must show as "helper missing", not silently start a different program.
fn find_helper(override_path: Option<OsString>, exe: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = override_path.filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(path)).filter(|p| p.is_file());
    }
    let dir = exe?.parent()?;
    [
        dir.join(HELPER_NAME),
        dir.join("../lib/mumcord").join(HELPER_NAME),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// Variables of Mumcord's environment the helper may see: what a program needs to find its
/// libraries, the user's folders, the language and the desktop session. Everything else is
/// withheld, because Mumcord's environment can hold secrets (tokens, passwords for test and
/// release tooling) that no plugin has any business reading.
const ENV_ALLOW_LIST: &[&str] = if cfg!(windows) {
    &[
        "SystemRoot",
        "SystemDrive",
        "windir",
        "PATH",
        "PATHEXT",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "HOMEDRIVE",
        "HOMEPATH",
        "APPDATA",
        "LOCALAPPDATA",
        "ProgramData",
        "USERNAME",
        "COMPUTERNAME",
    ]
} else {
    &[
        "PATH",
        "HOME",
        "USER",
        "LOGNAME",
        "SHELL",
        "TMPDIR",
        "LANG",
        "LANGUAGE",
        "LC_ALL",
        "LC_CTYPE",
        "LC_MESSAGES",
        "TZ",
        "XDG_RUNTIME_DIR",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "DBUS_SESSION_BUS_ADDRESS",
    ]
};

/// The helper's whole environment: the allow-listed variables of Mumcord's own environment
/// plus `extra` (the tests steer the test plugin with it).
pub fn helper_env(extra: &[(OsString, OsString)]) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = ENV_ALLOW_LIST
        .iter()
        .filter_map(|name| Some((OsString::from(name), std::env::var_os(name)?)))
        .collect();
    env.extend(extra.iter().cloned());
    env
}

pub use imp::{Channel, ChannelCloser, FilePass, HelperChild, Stream};

impl Channel {
    /// The helper's side: opens the channel named by the value of [`CHANNEL_ARG`].
    pub fn from_arg(arg: &str) -> io::Result<Self> {
        imp::open(arg).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "the channel argument is not valid",
            )
        })
    }
}

/// Starts `helper` with `env` as its whole environment and returns it with Mumcord's end of
/// the channel.
pub fn spawn_helper(
    helper: &Path,
    env: &[(OsString, OsString)],
) -> io::Result<(HelperChild, Channel)> {
    imp::spawn(helper, env)
}

#[cfg(unix)]
mod imp {
    use std::ffi::OsString;
    use std::fs::File;
    use std::io;
    use std::net::Shutdown;
    use std::os::fd::{AsRawFd, FromRawFd, RawFd};
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::path::Path;
    use std::process::{Child, Command, Stdio};

    /// One direction of the channel.
    pub type Stream = UnixStream;

    /// Both directions of the channel.
    pub struct Channel {
        pub reader: Stream,
        pub writer: Stream,
        pub files: FilePass,
    }

    /// Hands files Mumcord opened to the helper as open descriptors, so the helper never opens
    /// them by path: a sandboxed helper cannot do that without being able to reach other files
    /// too (#981).
    pub struct FilePass(UnixStream);

    impl FilePass {
        /// Mumcord's side: opens `path` for reading and writing and hands it over. Never waits.
        /// The descriptor travels on its own socket, so there is nothing to put in the call.
        pub fn send(&self, path: &Path) -> io::Result<Option<u64>> {
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(path)?;
            let fd = file.as_raw_fd();
            let mut byte = 0u8;
            let mut data = libc::iovec {
                iov_base: (&raw mut byte).cast(),
                iov_len: 1,
            };
            let mut control = Control::default();
            // SAFETY: the message points at one byte and at a control buffer large enough for
            // one descriptor, as CMSG_SPACE computes it; the header is filled in through the
            // C library's own macros before the call.
            let sent = unsafe {
                let mut message: libc::msghdr = std::mem::zeroed();
                message.msg_iov = &raw mut data;
                message.msg_iovlen = 1;
                message.msg_control = control.0.as_mut_ptr().cast();
                message.msg_controllen = Control::space() as _;
                let header = libc::CMSG_FIRSTHDR(&raw const message);
                (*header).cmsg_level = libc::SOL_SOCKET;
                (*header).cmsg_type = libc::SCM_RIGHTS;
                (*header).cmsg_len = libc::CMSG_LEN(size_of::<RawFd>() as u32) as _;
                libc::CMSG_DATA(header).cast::<RawFd>().write_unaligned(fd);
                libc::sendmsg(self.0.as_raw_fd(), &raw const message, libc::MSG_DONTWAIT)
            };
            if sent == 1 {
                Ok(None)
            } else {
                Err(io::Error::last_os_error())
            }
        }

        /// The helper's side: the file Mumcord handed over for `path`, which has to be waiting
        /// already. `path` itself is not opened.
        pub fn receive(&self, _path: &Path, _file: Option<u64>) -> io::Result<File> {
            let mut byte = 0u8;
            let mut data = libc::iovec {
                iov_base: (&raw mut byte).cast(),
                iov_len: 1,
            };
            let mut control = Control::default();
            // SAFETY: as in `send`; the descriptor is only read from a header the kernel
            // filled in as SCM_RIGHTS of the expected length.
            let fd = unsafe {
                let mut message: libc::msghdr = std::mem::zeroed();
                message.msg_iov = &raw mut data;
                message.msg_iovlen = 1;
                message.msg_control = control.0.as_mut_ptr().cast();
                message.msg_controllen = Control::space() as _;
                if libc::recvmsg(self.0.as_raw_fd(), &raw mut message, RECEIVE_FLAGS) != 1 {
                    return Err(io::Error::last_os_error());
                }
                let header = libc::CMSG_FIRSTHDR(&raw const message);
                if header.is_null()
                    || (*header).cmsg_level != libc::SOL_SOCKET
                    || (*header).cmsg_type != libc::SCM_RIGHTS
                    || (*header).cmsg_len as usize
                        != libc::CMSG_LEN(size_of::<RawFd>() as u32) as usize
                {
                    return Err(io::Error::from(io::ErrorKind::InvalidData));
                }
                libc::CMSG_DATA(header).cast::<RawFd>().read_unaligned()
            };
            // macOS has no MSG_CMSG_CLOEXEC; the helper starts no programs in the meantime.
            #[cfg(target_os = "macos")]
            // SAFETY: plain fcntl on the descriptor just received.
            unsafe {
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            }
            // SAFETY: the kernel just installed `fd` in this process for this message.
            Ok(unsafe { File::from_raw_fd(fd) })
        }
    }

    #[cfg(target_os = "macos")]
    const RECEIVE_FLAGS: libc::c_int = libc::MSG_DONTWAIT;
    #[cfg(not(target_os = "macos"))]
    const RECEIVE_FLAGS: libc::c_int = libc::MSG_DONTWAIT | libc::MSG_CMSG_CLOEXEC;

    /// Room for the control message of one descriptor, aligned for `cmsghdr`.
    #[derive(Default)]
    struct Control([u64; 4]);

    impl Control {
        fn space() -> usize {
            // SAFETY: CMSG_SPACE only computes a size.
            let space = unsafe { libc::CMSG_SPACE(size_of::<RawFd>() as u32) } as usize;
            debug_assert!(space <= size_of::<Self>());
            space
        }
    }

    /// Unblocks a thread that reads from the channel.
    pub struct ChannelCloser(UnixStream);

    impl ChannelCloser {
        pub fn close(&self) {
            // Fails only if the socket is already shut down, which is the wanted state.
            let _ = self.0.shutdown(Shutdown::Both);
        }
    }

    impl Channel {
        fn new(stream: UnixStream, files: UnixStream) -> io::Result<Self> {
            Ok(Self {
                writer: stream.try_clone()?,
                reader: stream,
                files: FilePass(files),
            })
        }

        pub fn closer(&self) -> io::Result<ChannelCloser> {
            self.reader.try_clone().map(ChannelCloser)
        }
    }

    pub(super) fn open(arg: &str) -> Option<Channel> {
        let (channel, files) = arg.split_once(',')?;
        let channel: RawFd = channel.parse().ok().filter(|fd| *fd > 2)?;
        let files: RawFd = files.parse().ok().filter(|fd| *fd > 2 && *fd != channel)?;
        // Programs the plugin starts must not inherit the channel: Mumcord notices a dead
        // helper by the channel closing.
        // SAFETY: plain fcntl on descriptors this process owns.
        unsafe {
            libc::fcntl(channel, libc::F_SETFD, libc::FD_CLOEXEC);
            libc::fcntl(files, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        // SAFETY: Mumcord started this process with exactly these descriptors open for it,
        // and nothing else in the helper owns them. A wrong number only yields a stream whose
        // reads fail.
        let (channel, files) = unsafe {
            (
                UnixStream::from_raw_fd(channel),
                UnixStream::from_raw_fd(files),
            )
        };
        Channel::new(channel, files).ok()
    }

    /// Marks every open descriptor in `first..=last` close-on-exec. Runs between fork and
    /// exec, so it only uses system calls.
    fn close_on_exec(first: RawFd, last: RawFd) {
        if first > last {
            return;
        }
        #[cfg(target_os = "linux")]
        {
            // SAFETY: a system call with plain integer arguments. Linux 5.11 and later do
            // the whole range at once; older kernels fail and take the loop below.
            let done = unsafe {
                libc::syscall(
                    libc::SYS_close_range,
                    first as libc::c_uint,
                    last as libc::c_uint,
                    libc::CLOSE_RANGE_CLOEXEC,
                )
            };
            if done == 0 {
                return;
            }
        }
        for fd in first..=last {
            // SAFETY: fcntl on an arbitrary number is harmless; it fails for closed ones.
            unsafe {
                let flags = libc::fcntl(fd, libc::F_GETFD);
                if flags >= 0 {
                    libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
                }
            }
        }
    }

    /// The highest descriptor number this process can have open.
    fn highest_fd() -> RawFd {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: `limit` is a valid place for the result.
        let ok = unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) } == 0;
        if ok && limit.rlim_cur != libc::RLIM_INFINITY {
            RawFd::try_from(limit.rlim_cur.saturating_sub(1)).unwrap_or(RawFd::MAX)
        } else {
            RawFd::MAX
        }
    }

    pub(super) fn spawn(
        helper: &Path,
        env: &[(OsString, OsString)],
    ) -> io::Result<(HelperChild, Channel)> {
        let (ours, theirs) = UnixStream::pair()?;
        let (files_ours, files_theirs) = UnixStream::pair()?;
        let theirs_fd = theirs.as_raw_fd();
        let files_fd = files_theirs.as_raw_fd();
        if theirs_fd <= 2 || files_fd <= 2 {
            return Err(io::Error::other(
                "the channel landed on a standard descriptor",
            ));
        }
        let highest = highest_fd();
        let mut command = Command::new(helper);
        command
            .arg(super::CHANNEL_ARG)
            .arg(format!("{theirs_fd},{files_fd}"))
            .env_clear()
            .envs(env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // SAFETY: the closure runs in the forked child and only makes system calls
        // (fcntl, close_range); it touches no memory shared with other threads.
        unsafe {
            command.pre_exec(move || {
                // Everything Mumcord has open stays behind, whoever opened it and however.
                // Marking instead of closing keeps the descriptor through which the standard
                // library reports a failed exec.
                close_on_exec(3, highest);
                // The channel is made inheritable here, in the child only: done in Mumcord
                // itself, any other program Mumcord starts at that moment would inherit it.
                for fd in [theirs_fd, files_fd] {
                    if libc::fcntl(fd, libc::F_SETFD, 0) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        let child = command.spawn()?;
        // Mumcord must not hold the helper's end, or a dead helper would not close the channel.
        drop((theirs, files_theirs));
        Ok((HelperChild(child), Channel::new(ours, files_ours)?))
    }

    /// The running helper process.
    pub struct HelperChild(Child);

    impl HelperChild {
        pub fn id(&self) -> u32 {
            self.0.id()
        }

        /// Ends the process at once and collects it. Fine to call on an ended process.
        pub fn kill(&mut self) -> io::Result<()> {
            self.0.kill()?;
            self.0.wait().map(|_| ())
        }

        /// `Some(how it ended)` once the process has ended.
        pub fn try_wait(&mut self) -> io::Result<Option<String>> {
            Ok(self.0.try_wait()?.map(|status| match status.signal() {
                Some(signal) => format!("ended by signal {signal}"),
                None => format!("exited with code {}", status.code().unwrap_or(-1)),
            }))
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::{OsStr, OsString};
    use std::fs::File;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
    use std::path::Path;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{
        DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation,
        WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
        DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
        GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
        PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
        STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
    };

    /// One direction of the channel.
    pub type Stream = File;

    /// Both directions of the channel.
    pub struct Channel {
        pub reader: Stream,
        pub writer: Stream,
        pub files: FilePass,
    }

    /// Hands files Mumcord opened to the helper as handles duplicated into the helper process,
    /// so the helper never opens them by path: the sandboxed helper runs with a low-integrity
    /// token, which cannot open a file of the user's for writing (#1095).
    pub struct FilePass {
        /// Mumcord's side: the helper process. `None` in the helper.
        helper: Option<OwnedHandle>,
    }

    impl FilePass {
        /// Mumcord's side: opens `path` for reading and writing and duplicates it into the
        /// helper. Returns the handle value the helper finds it under, for the call.
        pub fn send(&self, path: &Path) -> io::Result<Option<u64>> {
            let helper = self
                .helper
                .as_ref()
                .ok_or_else(|| io::Error::from(io::ErrorKind::Unsupported))?;
            // Opened for reading and writing only, so the helper gets no more than that.
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(path)?;
            let mut duplicate: HANDLE = null_mut();
            // SAFETY: both process handles and the file handle are open, and `duplicate` is a
            // valid place for the handle value in the helper.
            let ok = unsafe {
                DuplicateHandle(
                    GetCurrentProcess(),
                    file.as_raw_handle(),
                    helper.as_raw_handle(),
                    &raw mut duplicate,
                    0,
                    0,
                    DUPLICATE_SAME_ACCESS,
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Some(duplicate as u64))
        }

        /// The helper's side: the file Mumcord duplicated into this process as `file`.
        /// `path` itself is not opened.
        pub fn receive(&self, _path: &Path, file: Option<u64>) -> io::Result<File> {
            let handle = file.filter(|handle| *handle != 0).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "no file was handed over")
            })?;
            // SAFETY: Mumcord duplicated this handle into this process for this one call, and
            // nothing else in the helper owns it.
            Ok(unsafe { File::from_raw_handle(handle as RawHandle) })
        }
    }

    /// Unblocks a thread that reads from the channel. On Windows ending the helper does that:
    /// it closes the last write end of the pipe.
    pub struct ChannelCloser;

    impl ChannelCloser {
        pub fn close(&self) {}
    }

    impl Channel {
        pub fn closer(&self) -> io::Result<ChannelCloser> {
            Ok(ChannelCloser)
        }
    }

    pub(super) fn open(arg: &str) -> Option<Channel> {
        let (read, write) = arg.split_once(',')?;
        let read: usize = read.parse().ok().filter(|h| *h != 0)?;
        let write: usize = write.parse().ok().filter(|h| *h != 0)?;
        // SAFETY: Mumcord started this process with exactly these two pipe handles inherited
        // for it, and nothing else in the helper owns them.
        unsafe {
            Some(Channel {
                reader: File::from_raw_handle(read as RawHandle),
                writer: File::from_raw_handle(write as RawHandle),
                files: FilePass { helper: None },
            })
        }
    }

    /// An anonymous pipe as (read end, write end); neither end is inheritable.
    fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
        let mut read: HANDLE = null_mut();
        let mut write: HANDLE = null_mut();
        // SAFETY: both pointers are valid places for a handle.
        if unsafe { CreatePipe(&raw mut read, &raw mut write, null(), 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: CreatePipe succeeded, so both are open handles nobody else owns.
        unsafe {
            Ok((
                OwnedHandle::from_raw_handle(read),
                OwnedHandle::from_raw_handle(write),
            ))
        }
    }

    fn make_inheritable(handle: &OwnedHandle) -> io::Result<()> {
        // SAFETY: the handle is open.
        let ok = unsafe {
            SetHandleInformation(
                handle.as_raw_handle(),
                HANDLE_FLAG_INHERIT,
                HANDLE_FLAG_INHERIT,
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(Some(0)).collect()
    }

    /// The environment block CreateProcessW expects: `NAME=value\0` entries sorted by name,
    /// closed by another `\0`.
    fn environment_block(env: &[(OsString, OsString)]) -> Vec<u16> {
        let mut entries: Vec<&(OsString, OsString)> = env.iter().collect();
        entries.sort_by_key(|(name, _)| name.to_string_lossy().to_uppercase());
        let mut block = Vec::new();
        for (name, value) in entries {
            block.extend(name.encode_wide());
            block.push(u16::from(b'='));
            block.extend(value.encode_wide());
            block.push(0);
        }
        if block.is_empty() {
            block.push(0);
        }
        block.push(0);
        block
    }

    /// The attribute list that limits what the new process inherits to `handles`. Without it
    /// CreateProcessW hands over every inheritable handle Mumcord happens to hold.
    struct HandleList {
        // Kept in machine words so the list is aligned for the pointers it holds.
        buffer: Vec<usize>,
    }

    impl HandleList {
        /// `handles` must stay where it is for as long as the list is used.
        fn new(handles: &[HANDLE]) -> io::Result<Self> {
            let mut size = 0usize;
            // SAFETY: the documented way to ask for the needed size; it fails by design.
            unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &raw mut size) };
            let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
            let list = buffer.as_mut_ptr().cast();
            // SAFETY: the buffer is at least `size` bytes large.
            if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &raw mut size) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let list = Self { buffer };
            // SAFETY: the list is initialised; `handles` outlives it (see above).
            let ok = unsafe {
                UpdateProcThreadAttribute(
                    list.as_ptr(),
                    0,
                    PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                    handles.as_ptr().cast(),
                    size_of_val(handles),
                    null_mut(),
                    null(),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(list)
        }

        fn as_ptr(&self) -> *mut core::ffi::c_void {
            self.buffer.as_ptr().cast_mut().cast()
        }
    }

    impl Drop for HandleList {
        fn drop(&mut self) {
            // SAFETY: the list was initialised in `new`.
            unsafe { DeleteProcThreadAttributeList(self.as_ptr()) };
        }
    }

    pub(super) fn spawn(
        helper: &Path,
        env: &[(OsString, OsString)],
    ) -> io::Result<(HelperChild, Channel)> {
        let (helper_read, our_write) = pipe()?;
        let (our_read, helper_write) = pipe()?;
        // Until CreateProcessW returns, another thread of Mumcord that starts a program
        // without a handle list could pass these two on as well. That program would only keep
        // the channel open longer; the watchdog covers a helper that then seems alive.
        make_inheritable(&helper_read)?;
        make_inheritable(&helper_write)?;
        let handles: [HANDLE; 2] = [helper_read.as_raw_handle(), helper_write.as_raw_handle()];
        let list = HandleList::new(&handles)?;

        let application = wide(helper.as_os_str());
        // A Windows path cannot contain a quotation mark, so plain quoting is enough.
        let mut command_line = wide(&OsString::from(format!(
            "\"{}\" {} {},{}",
            helper.display(),
            super::CHANNEL_ARG,
            handles[0] as usize,
            handles[1] as usize
        )));
        let environment = environment_block(env);

        // SAFETY: the all-zero pattern is valid for these plain C structs.
        let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        // No standard input or output at all: a plugin that prints writes nowhere.
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.lpAttributeList = list.as_ptr();
        // SAFETY: as above.
        let mut info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: every pointer is valid for the call and the strings are NUL-terminated.
        let created = unsafe {
            CreateProcessW(
                application.as_ptr(),
                command_line.as_mut_ptr(),
                null(),
                null(),
                1,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
                environment.as_ptr().cast(),
                null(),
                (&raw const startup).cast(),
                &raw mut info,
            )
        };
        if created == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: CreateProcessW succeeded, so both are open handles nobody else owns.
        let (process, _thread) = unsafe {
            (
                OwnedHandle::from_raw_handle(info.hProcess),
                OwnedHandle::from_raw_handle(info.hThread),
            )
        };
        // Mumcord must not hold the helper's ends, or a dead helper would not close the channel.
        drop((helper_read, helper_write));
        let files = FilePass {
            helper: Some(process.try_clone()?),
        };
        Ok((
            HelperChild {
                process,
                id: info.dwProcessId,
            },
            Channel {
                reader: File::from(our_read),
                writer: File::from(our_write),
                files,
            },
        ))
    }

    /// The running helper process.
    pub struct HelperChild {
        process: OwnedHandle,
        id: u32,
    }

    impl HelperChild {
        pub fn id(&self) -> u32 {
            self.id
        }

        /// Ends the process at once and waits until it is gone. Fine to call on an ended
        /// process.
        pub fn kill(&mut self) -> io::Result<()> {
            if self.try_wait()?.is_some() {
                return Ok(());
            }
            // SAFETY: the process handle is open.
            unsafe {
                if TerminateProcess(self.process.as_raw_handle(), 1) == 0 {
                    return Err(io::Error::last_os_error());
                }
                WaitForSingleObject(self.process.as_raw_handle(), INFINITE);
            }
            Ok(())
        }

        /// `Some(how it ended)` once the process has ended.
        pub fn try_wait(&mut self) -> io::Result<Option<String>> {
            // SAFETY: the process handle is open and `code` is a valid place for the result.
            unsafe {
                match WaitForSingleObject(self.process.as_raw_handle(), 0) {
                    WAIT_TIMEOUT => Ok(None),
                    WAIT_OBJECT_0 => {
                        let mut code = 0u32;
                        if GetExitCodeProcess(self.process.as_raw_handle(), &raw mut code) == 0 {
                            return Err(io::Error::last_os_error());
                        }
                        Ok(Some(format!("exited with code {code:#x}")))
                    }
                    _ => Err(io::Error::last_os_error()),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A package layout: `<root>/bin/mumcord`, optionally with a helper next to it and one in
    /// `<root>/lib/mumcord/`.
    fn layout(beside: bool, in_lib: bool) -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().expect("temp dir");
        let bin = root.path().join("bin");
        fs::create_dir_all(&bin).expect("bin dir");
        let exe = bin.join("mumcord");
        fs::write(&exe, b"").expect("executable");
        if beside {
            fs::write(bin.join(HELPER_NAME), b"").expect("helper");
        }
        if in_lib {
            let lib = root.path().join("lib/mumcord");
            fs::create_dir_all(&lib).expect("lib dir");
            fs::write(lib.join(HELPER_NAME), b"").expect("helper");
        }
        (root, exe)
    }

    #[test]
    fn the_helper_next_to_the_executable_comes_first() {
        let (_root, exe) = layout(true, true);
        let found = find_helper(None, Some(&exe)).expect("found");
        assert_eq!(found, exe.parent().expect("parent").join(HELPER_NAME));
    }

    #[test]
    fn the_package_library_folder_is_the_fallback() {
        let (root, exe) = layout(false, true);
        let found = find_helper(None, Some(&exe)).expect("found");
        assert_eq!(
            fs::canonicalize(found).expect("found path"),
            fs::canonicalize(root.path().join("lib/mumcord").join(HELPER_NAME))
                .expect("packaged path")
        );
    }

    #[test]
    fn no_helper_anywhere_is_none() {
        let (_root, exe) = layout(false, false);
        assert_eq!(find_helper(None, Some(&exe)), None);
        assert_eq!(find_helper(None, None), None);
    }

    #[test]
    fn the_override_wins_over_the_packaged_helper() {
        let (root, exe) = layout(true, true);
        let other = root.path().join("other-helper");
        fs::write(&other, b"").expect("other helper");
        let found = find_helper(Some(other.clone().into_os_string()), Some(&exe));
        assert_eq!(found, Some(other));
    }

    #[test]
    fn a_wrong_override_does_not_fall_back_to_the_packaged_helper() {
        let (root, exe) = layout(true, true);
        let missing = root.path().join("missing").into_os_string();
        assert_eq!(find_helper(Some(missing), Some(&exe)), None);
    }

    #[test]
    fn an_empty_override_counts_as_not_set() {
        let (_root, exe) = layout(true, false);
        assert!(find_helper(Some(OsString::new()), Some(&exe)).is_some());
    }

    #[test]
    fn a_channel_argument_that_is_not_one_is_refused() {
        let error = Channel::from_arg("not-a-channel").err().expect("refused");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
}
