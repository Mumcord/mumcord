//! The control pipe on Windows: a named pipe whose name holds the user's SID and login session,
//! created with an access list that lets only this user open it, and closed to remote clients.
//! Each side checks that the process on the other end is this user in this login session.

use std::ffi::c_void;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::sync::Arc;

use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer, PipeMode, ServerOptions};
use tokio::runtime::Handle;
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_PIPE_BUSY, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    EqualSid, GetTokenInformation, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER, TokenUser,
};
use windows_sys::Win32::System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

use super::{ClientError, Handler, MAX_CONNECTIONS, Refusal, exchange, serve};
use crate::protocol::Response;

/// A serving control pipe; [`Listener::stop`] closes it.
pub struct Listener {
    task: JoinHandle<()>,
}

impl Listener {
    pub fn stop(self) {
        // Dropping the pipe instances closes the pipe; there is no file to remove.
        self.task.abort();
    }
}

/// Creates the pipe (this user only, no remote clients) and serves it on `runtime`.
/// `_app_folder` is for the Unix socket only; the pipe needs no folder.
pub fn listen(
    runtime: &Handle,
    _app_folder: Option<&Path>,
    handler: Arc<dyn Handler>,
) -> io::Result<Listener> {
    let me = User::current()?;
    let name = pipe_name(&me)?;
    let descriptor = Descriptor::owner_only(&me)?;
    let first = {
        let _entered = runtime.enter();
        // `first_pipe_instance`: if someone else already holds the name, fail instead of
        // joining their pipe.
        create(&name, &descriptor, true)?
    };
    let task = runtime.spawn(accept(name, descriptor, first, handler));
    Ok(Listener { task })
}

fn create(name: &str, descriptor: &Descriptor, first: bool) -> io::Result<NamedPipeServer> {
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    // SAFETY: `attributes` points to a valid SECURITY_ATTRIBUTES whose descriptor lives in
    // `descriptor` for the duration of the call.
    unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .pipe_mode(PipeMode::Byte)
            .create_with_security_attributes_raw(name, (&raw mut attributes).cast::<c_void>())
    }
}

async fn accept(
    name: String,
    descriptor: Descriptor,
    first: NamedPipeServer,
    handler: Arc<dyn Handler>,
) {
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut server = first;
    loop {
        if let Err(e) = server.connect().await {
            tracing::debug!(error = %e, "remote control: a pipe connection failed");
        }
        // The next instance before serving this one, so the name never disappears.
        let connected = std::mem::replace(
            &mut server,
            match create(&name, &descriptor, false) {
                Ok(next) => next,
                Err(e) => {
                    tracing::warn!(error = %e, "remote control: the pipe stopped serving");
                    return;
                }
            },
        );
        if !peer_is_me(&connected, GetNamedPipeClientProcessId) {
            handler.refused(Refusal::OtherUser);
            continue;
        }
        let Ok(slot) = slots.clone().acquire_owned().await else {
            return;
        };
        let handler = handler.clone();
        tokio::spawn(async move {
            serve(connected, &handler).await;
            drop(slot);
        });
    }
}

/// Sends one request to the running Mumcord and returns its answer.
pub async fn request(line: &[u8], _app_folder: Option<&Path>) -> Result<Response, ClientError> {
    let me = User::current().map_err(|_| ClientError::NotRunning)?;
    let name = pipe_name(&me).map_err(|_| ClientError::NotRunning)?;
    let client = loop {
        match ClientOptions::new().open(&name) {
            Ok(client) => break client,
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            Err(_) => return Err(ClientError::NotRunning),
        }
    };
    // Only this user's Mumcord may answer; anything else counts as nobody.
    if !peer_is_me(&client, GetNamedPipeServerProcessId) {
        return Err(ClientError::NotRunning);
    }
    exchange(client, line).await
}

/// `\\.\pipe\mumcord-rpc-<SID>-<session>`: one pipe per user and login session.
fn pipe_name(me: &User) -> io::Result<String> {
    // SAFETY: GetCurrentProcessId has no preconditions.
    let session = session_of(unsafe { GetCurrentProcessId() })?;
    Ok(format!(
        r"\\.\pipe\mumcord-rpc-{}-{session}",
        me.sid_string()?
    ))
}

type PeerPid = unsafe extern "system" fn(HANDLE, *mut u32) -> windows_sys::core::BOOL;

/// Whether the process on the other end of `pipe` runs as this user in this login session
/// (FR-23.4). Anything that cannot be checked counts as someone else.
fn peer_is_me(pipe: &impl AsRawHandle, peer_pid: PeerPid) -> bool {
    let mut pid = 0_u32;
    // SAFETY: the handle is an open pipe end owned by `pipe`; `pid` is a valid out pointer.
    if unsafe { peer_pid(pipe.as_raw_handle(), &mut pid) } == 0 {
        return false;
    }
    let (Ok(me), Ok(them)) = (User::current(), User::of_process(pid)) else {
        return false;
    };
    // SAFETY: GetCurrentProcessId has no preconditions.
    let own_pid = unsafe { GetCurrentProcessId() };
    let same_session = matches!(
        (session_of(own_pid), session_of(pid)),
        (Ok(a), Ok(b)) if a == b
    );
    // SAFETY: both SIDs point into live TOKEN_USER buffers.
    same_session && unsafe { EqualSid(me.sid(), them.sid()) } != 0
}

fn session_of(pid: u32) -> io::Result<u32> {
    let mut session = 0_u32;
    // SAFETY: `session` is a valid out pointer.
    if unsafe { ProcessIdToSessionId(pid, &mut session) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(session)
}

/// A closed handle on drop.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by this module and is closed exactly once.
        unsafe { CloseHandle(self.0) };
    }
}

/// The user of a process: its token's TOKEN_USER, kept in a pointer-aligned buffer.
struct User(Vec<u64>);

impl User {
    fn current() -> io::Result<Self> {
        // SAFETY: the pseudo handle of the own process needs no closing.
        Self::of_token_owner(unsafe { GetCurrentProcess() })
    }

    fn of_process(pid: u32) -> io::Result<Self> {
        // SAFETY: plain call; a null result is checked below.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        let process = Owned(process);
        Self::of_token_owner(process.0)
    }

    fn of_token_owner(process: HANDLE) -> io::Result<Self> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: `process` is a valid process handle and `token` a valid out pointer.
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = Owned(token);
        let mut len = 0_u32;
        // SAFETY: a size query with an empty buffer; it fails and reports the needed length.
        unsafe { GetTokenInformation(token.0, TokenUser, std::ptr::null_mut(), 0, &mut len) };
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buffer = vec![0_u64; (len as usize).div_ceil(8)];
        // SAFETY: `buffer` holds at least `len` bytes, aligned for TOKEN_USER.
        let ok = unsafe {
            GetTokenInformation(
                token.0,
                TokenUser,
                buffer.as_mut_ptr().cast::<c_void>(),
                len,
                &mut len,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(buffer))
    }

    fn sid(&self) -> PSID {
        // SAFETY: the buffer was filled with a TOKEN_USER by GetTokenInformation.
        unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }

    fn sid_string(&self) -> io::Result<String> {
        let mut text: windows_sys::core::PWSTR = std::ptr::null_mut();
        // SAFETY: the SID is valid; `text` receives a LocalAlloc'ed string freed below.
        if unsafe { ConvertSidToStringSidW(self.sid(), &mut text) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `text` is a NUL-terminated wide string.
        let result = unsafe {
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
        };
        // SAFETY: allocated by ConvertSidToStringSidW with LocalAlloc.
        unsafe { LocalFree(text.cast()) };
        Ok(result)
    }
}

/// A security descriptor whose access list lets only one user in.
struct Descriptor(PSECURITY_DESCRIPTOR);

// SAFETY: the descriptor is immutable after creation and only read by the pipe creation calls.
unsafe impl Send for Descriptor {}

impl Descriptor {
    fn owner_only(user: &User) -> io::Result<Self> {
        // Protected DACL with one entry: full access for this user; everyone else, including
        // other users of this computer, gets nothing.
        let sddl: Vec<u16> = format!("D:P(A;;GA;;;{})", user.sid_string()?)
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: `sddl` is NUL-terminated; `descriptor` receives a LocalAlloc'ed descriptor.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(descriptor))
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
        unsafe { LocalFree(self.0) };
    }
}
