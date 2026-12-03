//! The local control channel (FR-23.3, FR-23.4, FR-23.10): a Unix socket in a folder only this
//! user can enter, or on Windows a named pipe only this user can open. Never a network port.
//! Each side also asks the operating system who is on the other end and refuses anyone but
//! this user — a second lock on the same door.

use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::protocol::{self, Command, Failure, MAX_REQUEST, Response};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::{Listener, listen, request};
#[cfg(all(unix, test))]
pub(in crate::remote_control) use unix::{bind, request_at};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{Listener, listen, request};

/// Connections served at the same time; more wait until one is done (FR-23.10).
const MAX_CONNECTIONS: usize = 8;

/// A request has to arrive completely within this time (FR-23.10).
const REQUEST_TIMEOUT: Duration = Duration::from_secs(1);

/// What the channel hands to the remote-control rules.
pub trait Handler: Send + Sync + 'static {
    /// A request from this user: the command, or why it is not one this version knows.
    /// `None` closes the connection without an answer.
    fn command(&self, command: Result<Command, Failure>) -> Option<Response>;
    /// A connection that was dropped without an answer.
    fn refused(&self, why: Refusal);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The other end is not this user, or could not be checked.
    OtherUser,
    /// Too long, too slow, or not a request at all.
    Malformed,
}

/// Why a command did not reach a running Mumcord.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientError {
    /// Nobody listens: Mumcord does not run, or remote control is off.
    NotRunning,
    /// Connected, but no complete answer came back.
    NoAnswer,
}

/// Reads one request from this user's connection, lets `handler` decide and writes the answer.
async fn serve<S: AsyncRead + AsyncWrite + Unpin>(mut stream: S, handler: &Arc<dyn Handler>) {
    let line = match tokio::time::timeout(REQUEST_TIMEOUT, read_line(&mut stream)).await {
        Ok(Some(line)) => line,
        Ok(None) | Err(_) => {
            handler.refused(Refusal::Malformed);
            return;
        }
    };
    let Some(command) = protocol::decode_request(&line) else {
        handler.refused(Refusal::Malformed);
        return;
    };
    let Some(response) = handler.command(command) else {
        return;
    };
    let answer = protocol::encode_response(response);
    match tokio::time::timeout(REQUEST_TIMEOUT, stream.write_all(&answer)).await {
        Ok(Ok(())) => {
            let _ = stream.flush().await;
        }
        Ok(Err(e)) => tracing::debug!(error = %e, "remote control: the answer was not delivered"),
        Err(_) => tracing::debug!("remote control: the answer was not taken in time"),
    }
}

/// One newline-terminated line of at most [`MAX_REQUEST`] bytes, without the newline; `None`
/// when the other end closes first or sends more.
async fn read_line<S: AsyncRead + Unpin>(stream: &mut S) -> Option<Vec<u8>> {
    let mut line = Vec::with_capacity(128);
    let mut chunk = [0_u8; 512];
    loop {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        let part = &chunk[..n];
        if let Some(end) = part.iter().position(|&b| b == b'\n') {
            line.extend_from_slice(&part[..end]);
            return (line.len() < MAX_REQUEST).then_some(line);
        }
        line.extend_from_slice(part);
        if line.len() >= MAX_REQUEST {
            return None;
        }
    }
}

/// Sends one request line on a connected stream and reads the answer.
async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    request: &[u8],
) -> Result<Response, ClientError> {
    stream
        .write_all(request)
        .await
        .map_err(|_| ClientError::NoAnswer)?;
    let _ = stream.flush().await;
    let line = read_line(&mut stream).await.ok_or(ClientError::NoAnswer)?;
    serde_json::from_slice(&line).map_err(|_| ClientError::NoAnswer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_line_is_read_up_to_the_newline() {
        let mut input = &b"{\"v\":1,\"cmd\":\"mute\"}\nrest"[..];
        assert_eq!(
            read_line(&mut input).await.as_deref(),
            Some(&b"{\"v\":1,\"cmd\":\"mute\"}"[..])
        );
    }

    #[tokio::test]
    async fn an_unfinished_or_oversized_line_is_refused() {
        let mut unfinished = &b"{\"v\":1,"[..];
        assert_eq!(read_line(&mut unfinished).await, None);
        let huge = vec![b'x'; MAX_REQUEST + 10];
        let mut huge = &huge[..];
        assert_eq!(read_line(&mut huge).await, None);
        let mut long = vec![b'x'; MAX_REQUEST];
        long.push(b'\n');
        let mut long = &long[..];
        assert_eq!(
            read_line(&mut long).await,
            None,
            "4 KiB including the newline"
        );
    }
}
