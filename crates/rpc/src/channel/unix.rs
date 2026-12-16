//! The control socket on Linux, FreeBSD and macOS: `mumcord/rpc.sock` in `$XDG_RUNTIME_DIR`, or
//! in the same private fallback folders the FreeBSD single-instance socket uses.

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::net::{UnixListener, UnixStream};
use tokio::runtime::Handle;
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;

use super::{ClientError, Handler, MAX_CONNECTIONS, Refusal, exchange, serve};
use crate::protocol::Response;

/// Subfolder of `$XDG_RUNTIME_DIR` that holds the socket.
const RUNTIME_FOLDER: &str = "mumcord";

const SOCKET_NAME: &str = "rpc.sock";

/// The socket path; `create` makes the private folder (the listening side).
fn socket_path(create: bool, app_folder: Option<&Path>) -> Option<PathBuf> {
    crate::private_dir::socket_path(
        Some(RUNTIME_FOLDER),
        SOCKET_NAME,
        create,
        app_folder.map(Path::to_path_buf),
        |reason| {
            if create {
                tracing::warn!("remote control: {reason}");
            }
        },
    )
}

/// A listening control socket; dropping it does not stop it, [`Listener::stop`] does.
pub struct Listener {
    task: JoinHandle<()>,
    path: PathBuf,
}

impl Listener {
    /// Stops accepting and removes the socket file, so nothing is left to connect to.
    pub fn stop(self) {
        self.task.abort();
        remove(&self.path);
    }
}

fn remove(path: &Path) {
    if let Err(e) = std::fs::remove_file(path)
        && e.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(error = %e, "remote control: removing the socket failed");
    }
}

/// Creates the socket (owner only) and serves it on `runtime`. `app_folder`: see
/// [`crate::private_dir::socket_path`].
pub fn listen(
    runtime: &Handle,
    app_folder: Option<&Path>,
    handler: Arc<dyn Handler>,
) -> io::Result<Listener> {
    let path = socket_path(true, app_folder)
        .ok_or_else(|| io::Error::other("no private folder for the control socket"))?;
    bind(runtime, &path, handler)
}

/// Serves the socket at `path`, a file in a private folder.
pub fn bind(runtime: &Handle, path: &Path, handler: Arc<dyn Handler>) -> io::Result<Listener> {
    // Another Mumcord (a second profile) may already serve it; never take it away.
    if std::os::unix::net::UnixStream::connect(path).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            "another Mumcord serves the control socket",
        ));
    }
    // A socket file nobody answers on is left over from a crash.
    remove(path);
    let listener = std::os::unix::net::UnixListener::bind(path)?;
    // The folder already keeps everyone else out; the socket itself says so too.
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    let listener = {
        let _entered = runtime.enter();
        UnixListener::from_std(listener)?
    };
    let task = runtime.spawn(accept(listener, handler));
    Ok(Listener {
        task,
        path: path.to_owned(),
    })
}

async fn accept(listener: UnixListener, handler: Arc<dyn Handler>) {
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(e) => {
                tracing::debug!(error = %e, "remote control: a connection failed");
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                continue;
            }
        };
        if !same_user(&stream) {
            handler.refused(Refusal::OtherUser);
            continue;
        }
        let Ok(slot) = slots.clone().acquire_owned().await else {
            return;
        };
        let handler = handler.clone();
        tokio::spawn(async move {
            serve(stream, &handler).await;
            drop(slot);
        });
    }
}

/// Whether the process on the other end runs as this user (FR-23.4).
fn same_user(stream: &UnixStream) -> bool {
    stream
        .peer_cred()
        .is_ok_and(|cred| cred.uid() == crate::private_dir::uid())
}

/// Sends one request to the running Mumcord and returns its answer.
pub async fn request(line: &[u8], app_folder: Option<&Path>) -> Result<Response, ClientError> {
    let path = socket_path(false, app_folder).ok_or(ClientError::NotRunning)?;
    request_at(&path, line).await
}

pub async fn request_at(path: &Path, line: &[u8]) -> Result<Response, ClientError> {
    let stream = UnixStream::connect(path)
        .await
        .map_err(|_| ClientError::NotRunning)?;
    // Only this user's Mumcord may answer; anything else counts as nobody.
    if !same_user(&stream) {
        return Err(ClientError::NotRunning);
    }
    exchange(stream, line).await
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::MetadataExt;
    use std::sync::Mutex;
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;
    use crate::protocol::{self, Call, Command, Failure};

    #[derive(Default)]
    struct Recorder {
        commands: Mutex<Vec<Result<Call, Failure>>>,
        refusals: Mutex<Vec<Refusal>>,
    }

    impl Handler for Recorder {
        fn command(&self, command: Result<Call, Failure>) -> Option<Response> {
            let response = match &command {
                Ok(_) => Response::OK,
                Err(failure) => Response::failed(*failure),
            };
            self.commands.lock().expect("lock").push(command);
            Some(response)
        }
        fn refused(&self, why: Refusal) {
            self.refusals.lock().expect("lock").push(why);
        }
    }

    fn start(dir: &Path) -> (Arc<Recorder>, Listener, PathBuf) {
        let recorder = Arc::new(Recorder::default());
        let path = dir.join(SOCKET_NAME);
        let listener =
            bind(&Handle::current(), &path, recorder.clone()).expect("the socket is served");
        (recorder, listener, path)
    }

    #[tokio::test]
    async fn a_command_round_trips_and_the_socket_is_owner_only() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (recorder, listener, path) = start(dir.path());
        let mode = std::fs::metadata(&path).expect("socket").mode();
        assert_eq!(mode & 0o077, 0, "mode {mode:o}");

        let answer = request_at(&path, &protocol::encode_request(&Call::new(Command::Mute))).await;
        assert_eq!(answer, Ok(Response::OK));
        assert_eq!(
            *recorder.commands.lock().expect("lock"),
            [Ok(Call::new(Command::Mute))]
        );

        listener.stop();
        assert!(!path.exists(), "stopping removes the socket");
        assert_eq!(
            request_at(&path, &protocol::encode_request(&Call::new(Command::Mute))).await,
            Err(ClientError::NotRunning)
        );
    }

    #[tokio::test]
    async fn nothing_listening_means_not_running() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join(SOCKET_NAME);
        assert_eq!(
            request_at(&path, b"{}\n").await,
            Err(ClientError::NotRunning)
        );
    }

    #[tokio::test]
    async fn a_running_socket_is_never_taken_over() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (_recorder, listener, path) = start(dir.path());
        let second = bind(&Handle::current(), &path, Arc::new(Recorder::default()));
        assert!(second.is_err(), "a second Mumcord must not take the socket");
        listener.stop();
    }

    /// Garbage, a request that never completes and many connections at once leave the
    /// listener working (FR-23.10, AC-23.17).
    #[tokio::test]
    async fn malformed_and_stalled_connections_do_not_block_commands() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (recorder, listener, path) = start(dir.path());

        let mut garbage = UnixStream::connect(&path).await.expect("connect");
        let noise: Vec<u8> = (0..10 * 1024).map(|i| (i * 7 % 251) as u8).collect();
        let _ = garbage.write_all(&noise).await;
        let mut stalled = Vec::new();
        for _ in 0..20 {
            let mut stream = UnixStream::connect(&path).await.expect("connect");
            let _ = stream.write_all(b"{\"v\":1,").await;
            stalled.push(stream);
        }

        let answer = tokio::time::timeout(
            Duration::from_secs(5),
            request_at(&path, &protocol::encode_request(&Call::new(Command::Deaf))),
        )
        .await
        .expect("answered in time");
        assert_eq!(answer, Ok(Response::OK));
        assert_eq!(
            *recorder.commands.lock().expect("lock"),
            [Ok(Call::new(Command::Deaf))],
            "nothing but the real command ran"
        );
        let mut rest = Vec::new();
        let _ = garbage.read_to_end(&mut rest).await;
        assert!(rest.is_empty(), "garbage gets no answer");
        assert!(
            recorder
                .refusals
                .lock()
                .expect("lock")
                .iter()
                .all(|r| *r == Refusal::Malformed)
        );
        listener.stop();
    }

    #[tokio::test]
    async fn an_unknown_command_is_answered_as_such() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (_recorder, listener, path) = start(dir.path());
        let answer = request_at(&path, b"{\"v\":1,\"cmd\":\"nonsense\"}\n").await;
        assert_eq!(answer, Ok(Response::failed(Failure::UnknownCommand)));
        listener.stop();
    }

    #[test]
    fn the_client_side_looks_for_the_named_socket_without_creating_folders() {
        let path = socket_path(false, None);
        assert!(
            path.is_none_or(|p| p.file_name() == Some(SOCKET_NAME.as_ref())),
            "the socket is always called {SOCKET_NAME}"
        );
    }

    #[test]
    fn removing_a_socket_that_is_gone_is_quiet_and_other_errors_leave_files_alone() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("sock");
        std::fs::write(&file, b"").expect("file");
        remove(&file);
        assert!(!file.exists());
        remove(&file);
        remove(dir.path());
        assert!(dir.path().is_dir(), "a folder is never removed as a socket");
    }
}
