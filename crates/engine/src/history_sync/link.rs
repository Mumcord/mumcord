//! Moves history sync v2 over the peer-to-peer link (spec 16, phase B): opens and accepts the
//! streams of kind [`STREAM_HISTORY`], frames the Bovnar documents and hands them to the pure
//! logic in [`super::core`]. Which link is used (direct, relay or none) is decided by
//! [`Engine::p2p_open_stream`] from the connection setting, its per-server override and the
//! consent, exactly as for images and files (FR-16.6); nothing here knows the mode.
//!
//! One request and its answer per stream (FR-16.21): `list` (with the password proof on the
//! same stream for a locked channel), then `get` on a second stream, and `blob` per picture.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use mumcord_p2p::quinn::{RecvStream, SendStream};
use mumcord_store::ServerId;

use super::core::{Core, Env, FastAsk, FastReply};
use super::images::ImageRef;
use super::v2::wire::{
    self, Answer, DenyReason, Dir, MAX_ANSWER, MAX_BLOB, MAX_LIST, MessageRef, Request,
};
use super::{CtxEnv, with_core};
use crate::chat::now_millis;
use crate::p2p::{ConsentPrompt, STREAM_HISTORY};
use crate::session::{Engine, WeakEngine};

/// How long a request waits for a link that is not open yet before it runs on the slow path
/// (FR-16.10).
const LINK_WAIT: Duration = Duration::from_secs(5);
/// A stream without progress for this long is closed (FR-16.44).
const IDLE: Duration = Duration::from_secs(30);
/// QUIC stream priority of history data: below voice, screen and camera streams, which use the
/// default 0 (FR-16.47).
const PRIORITY: i32 = -1;

/// Why an exchange with a holder ended early.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    /// The holder refused or sent something unusable: asking again would not help.
    Refused,
    /// The stream broke or stalled (FR-16.11).
    Broken,
}

type Stream = (SendStream, RecvStream);

/// Runs `f` on the history core of `server_id` with the full environment, then emits the
/// core's events and starts the image fetches it asked for.
fn core<R>(
    engine: &Engine,
    server_id: ServerId,
    f: impl FnOnce(&mut Core, &CtxEnv<'_>) -> R,
) -> Option<R> {
    let ctx = engine.session_ctx_for(server_id).ok()?;
    let mut result = None;
    let mut fetches = Vec::new();
    with_core(engine.history_sync_state(), &ctx, |core| {
        result = Some(f(core, &CtxEnv(&ctx, Some(engine.mumcord_state()))));
        fetches = core.take_image_fetches();
    });
    engine.history_images().fetch(server_id, fetches);
    result
}

/// Opens a history stream to `session`: at once on an open connection, else after connecting,
/// for at most `wait`. A connection attempt that takes longer goes on in the background, so
/// later requests find the link open (FR-16.10).
async fn open(
    engine: &Engine,
    server_id: ServerId,
    session: u32,
    prompt: ConsentPrompt,
    wait: Duration,
) -> Option<Stream> {
    let attempt = {
        let engine = engine.clone();
        async move {
            engine
                .p2p_open_stream(server_id, session, STREAM_HISTORY, prompt)
                .await
        }
    };
    match within(engine.runtime(), wait, attempt).await {
        Some(Ok((send, recv))) => {
            if let Err(e) = send.set_priority(PRIORITY) {
                tracing::debug!(error = %e, "history sync: stream priority not set");
            }
            Some((send, recv))
        }
        Some(Err(e)) => {
            tracing::debug!(error = %e, "history sync: no fast link");
            None
        }
        None => {
            tracing::debug!("history sync: fast link not up in time; using the slow path");
            None
        }
    }
}

/// The result of `attempt` if it is there within `wait`. The attempt runs as its own task and
/// is not cancelled when the wait is over: a connection that needs longer still comes up for
/// the requests after this one (FR-16.10).
async fn within<T: Send + 'static>(
    runtime: &tokio::runtime::Handle,
    wait: Duration,
    attempt: impl Future<Output = T> + Send + 'static,
) -> Option<T> {
    match tokio::time::timeout(wait, runtime.spawn(attempt)).await {
        Ok(Ok(result)) => Some(result),
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "history sync: opening the fast link failed");
            None
        }
        Err(_) => None,
    }
}

async fn read_frame(recv: &mut RecvStream) -> Result<Vec<u8>, Failure> {
    let mut header = [0u8; 4];
    match tokio::time::timeout(IDLE, recv.read_exact(&mut header)).await {
        Ok(Ok(())) => {}
        _ => return Err(Failure::Broken),
    }
    // Checked before anything is read or decoded (FR-16.21a).
    let len = wire::frame_len(header).map_err(|_| Failure::Refused)?;
    let mut document = vec![0u8; len];
    match tokio::time::timeout(IDLE, recv.read_exact(&mut document)).await {
        Ok(Ok(())) => Ok(document),
        _ => Err(Failure::Broken),
    }
}

async fn write_frame(send: &mut SendStream, document: &[u8]) -> Result<(), Failure> {
    match tokio::time::timeout(IDLE, send.write_all(&wire::frame(document))).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(Failure::Broken),
    }
}

/// Asks one holder over the fast link and reports the outcome to the core.
pub(super) async fn ask(engine: Engine, server_id: ServerId, ask: FastAsk) {
    let prompt = if ask.user {
        ConsentPrompt::Allowed
    } else {
        ConsentPrompt::Never
    };
    let mut stream = open(&engine, server_id, ask.holder, prompt, LINK_WAIT).await;
    let mut outcome = Err(Failure::Broken);
    // What arrived is kept; the rest is asked again once on a new stream (FR-16.11).
    for _ in 0..2 {
        let Some(open_stream) = stream.take() else {
            break;
        };
        outcome = exchange(&engine, server_id, &ask, open_stream).await;
        if outcome != Err(Failure::Broken) || !engine.p2p_link_open(server_id, ask.holder) {
            break;
        }
        stream = open(
            &engine,
            server_id,
            ask.holder,
            ConsentPrompt::Never,
            LINK_WAIT,
        )
        .await;
    }
    let now = now_millis();
    core(&engine, server_id, |core, _| match outcome {
        Ok(()) => core.fast_done(ask.holder, ask.req, now),
        Err(Failure::Refused) => core.fast_failed(ask.holder, ask.req, now),
        // Not up in time or broken twice: this holder is asked on the slow path.
        Err(Failure::Broken) => core.fast_unavailable(ask.holder, ask.req, now),
    });
}

/// `list`, then `get` for what is missing.
async fn exchange(
    engine: &Engine,
    server_id: ServerId,
    ask: &FastAsk,
    (mut send, mut recv): Stream,
) -> Result<(), Failure> {
    let list = Request::List {
        channel: ask.channel,
        before: ask.to,
        after: Some(ask.from),
        limit: u32::try_from(MAX_LIST).unwrap_or(u32::MAX),
        dir: Dir::Back,
    };
    write_frame(&mut send, &wire::encode_request(&list)).await?;
    let wanted = loop {
        let document = read_frame(&mut recv).await?;
        let frame = wire::decode_answer(&document).map_err(|_| Failure::Refused)?;
        match frame.answer {
            Answer::Chal { nonce } => {
                let macs = core(engine, server_id, |core, env| {
                    core.fast_prove(env, ask.holder, ask.req, &nonce)
                })
                .flatten()
                .ok_or(Failure::Refused)?;
                write_frame(&mut send, &wire::encode_request(&Request::Proof { macs })).await?;
            }
            Answer::Refs { more, floor, refs } => {
                let now = now_millis();
                break core(engine, server_id, |core, env| {
                    core.fast_refs(env, ask.holder, ask.req, refs, more, floor, now)
                })
                .flatten()
                .ok_or(Failure::Refused)?;
            }
            _ => return Err(Failure::Refused),
        }
    };
    // The answer is in: the holder closes its side, this one is done too.
    let _ = send.finish();
    if wanted.is_empty() {
        return Ok(());
    }
    fetch(engine, server_id, ask, wanted).await
}

/// `get` on a stream of its own, on the connection `list` just used.
async fn fetch(
    engine: &Engine,
    server_id: ServerId,
    ask: &FastAsk,
    wanted: Vec<MessageRef>,
) -> Result<(), Failure> {
    let (mut send, mut recv) = open(
        engine,
        server_id,
        ask.holder,
        ConsentPrompt::Never,
        LINK_WAIT,
    )
    .await
    .ok_or(Failure::Broken)?;
    let get = Request::Get {
        channel: ask.channel,
        refs: wanted,
    };
    write_frame(&mut send, &wire::encode_request(&get)).await?;
    let _ = send.finish();
    let mut received = 0usize;
    loop {
        let document = read_frame(&mut recv).await?;
        received = received.saturating_add(document.len());
        if received > MAX_ANSWER {
            return Err(Failure::Refused);
        }
        let frame = wire::decode_answer(&document).map_err(|_| Failure::Refused)?;
        let Answer::Msgs { messages } = frame.answer else {
            return Err(Failure::Refused);
        };
        let worker = engine.clone();
        let (holder, req) = (ask.holder, ask.req);
        // Sanitizing and storing a page takes a moment: not on the async workers.
        tokio::task::spawn_blocking(move || {
            let now = now_millis();
            let edits = core(&worker, server_id, |core, env| {
                core.fast_messages(env, holder, req, messages, now);
                core.take_held_edits()
            });
            // Edited copies of messages held here go through the one function for changes,
            // outside the sync state (FR-16.28, spec 21 FR-21.19).
            let mut reported = false;
            for (ask, record) in edits.unwrap_or_default() {
                reported |= worker.history_apply_change(server_id, &ask, &record)
                    == super::changes::Applied::Reported;
            }
            if reported {
                worker.history_ask_authors(server_id, None);
            }
        })
        .await
        .map_err(|_| Failure::Refused)?;
        if frame.last {
            return Ok(());
        }
    }
}

/// Fetches one picture of a synced message from `holder` over the fast link (FR-16.29).
/// `None` when the holder does not speak v2, the link is not there or the holder refuses;
/// the caller then uses the full-image path as before.
pub(super) async fn blob(
    engine: &Engine,
    server_id: ServerId,
    holder: u32,
    channel: u32,
    image: &ImageRef,
    prompt: ConsentPrompt,
) -> Option<Vec<u8>> {
    let fast = core(engine, server_id, |_, env| env.fast_capable(holder))?;
    if !fast || usize::try_from(image.full.size).map_or(true, |size| size > MAX_BLOB) {
        return None;
    }
    let (mut send, mut recv) = open(engine, server_id, holder, prompt, LINK_WAIT).await?;
    let request = Request::Blob {
        channel,
        hash: image.full.hash,
        size: image.full.size,
    };
    write_frame(&mut send, &wire::encode_request(&request))
        .await
        .ok()?;
    let _ = send.finish();
    let document = read_frame(&mut recv).await.ok()?;
    match wire::decode_answer(&document).ok()?.answer {
        Answer::Blob { bytes } => Some(bytes),
        _ => None,
    }
}

/// How long one v2 request of the user may take on the fast link (spec 16 section 5.2).
pub(super) const FAST_TIMEOUT: Duration = Duration::from_secs(20);

/// Sends one v2 request (`search`, `changes`, or `list`/`get` for a search context) to
/// `holder` over the fast link and collects the answer frames up to the one marked `last`.
/// `None` when the link is not there within 5 s: the caller uses the slow carrier
/// (FR-16.10). A `chal` is answered with the password proof on the same stream.
pub(super) async fn request(
    engine: &Engine,
    server_id: ServerId,
    holder: u32,
    channel: u32,
    request: &Request,
    prompt: ConsentPrompt,
) -> Option<Result<Vec<Answer>, ()>> {
    let fast = core(engine, server_id, |_, env| env.fast_capable(holder))?;
    if !fast {
        return None;
    }
    let (mut send, mut recv) = open(engine, server_id, holder, prompt, LINK_WAIT).await?;
    let exchange = async {
        write_frame(&mut send, &wire::encode_request(request)).await?;
        let mut answers = Vec::new();
        let mut received = 0usize;
        loop {
            let document = read_frame(&mut recv).await?;
            received = received.saturating_add(document.len());
            if received > MAX_ANSWER {
                return Err(Failure::Refused);
            }
            let frame = wire::decode_answer(&document).map_err(|_| Failure::Refused)?;
            if let Answer::Chal { nonce } = frame.answer {
                let macs = core(engine, server_id, |core, env| {
                    core.prove_to(env, holder, channel, &nonce)
                })
                .flatten()
                .ok_or(Failure::Refused)?;
                write_frame(&mut send, &wire::encode_request(&Request::Proof { macs })).await?;
                continue;
            }
            answers.push(frame.answer);
            if frame.last {
                return Ok(answers);
            }
        }
    };
    let outcome = tokio::time::timeout(FAST_TIMEOUT, exchange).await;
    let _ = send.finish();
    Some(match outcome {
        Ok(Ok(answers)) => Ok(answers),
        Ok(Err(failure)) => {
            tracing::debug!(?failure, "history sync v2: request on the fast link failed");
            Err(())
        }
        Err(_) => {
            tracing::debug!("history sync v2: no answer on the fast link in time");
            Err(())
        }
    })
}

/// Frees the stream's slot at the holder however the stream ends, also when its task is
/// dropped with the connection.
struct Slot {
    engine: WeakEngine,
    server_id: ServerId,
    requester: u32,
    stream: u64,
}

impl Drop for Slot {
    fn drop(&mut self) {
        if let Some(engine) = self.engine.upgrade() {
            core(&engine, self.server_id, |core, _| {
                core.fast_closed(self.requester, self.stream);
            });
        }
    }
}

/// Answers the request on a history stream another client opened.
pub(crate) async fn serve(
    engine: &Engine,
    (server_id, requester): (ServerId, u32),
    mut send: SendStream,
    mut recv: RecvStream,
) {
    static NEXT_STREAM: AtomicU64 = AtomicU64::new(1);
    let stream = NEXT_STREAM.fetch_add(1, Ordering::Relaxed);
    if let Err(e) = send.set_priority(PRIORITY) {
        tracing::debug!(error = %e, "history sync: stream priority not set");
    }
    let opened = core(engine, server_id, |core, _| {
        core.fast_opened(requester, stream)
    });
    let _slot = match opened {
        Some(Ok(())) => Slot {
            engine: engine.downgrade(),
            server_id,
            requester,
            stream,
        },
        Some(Err(why)) => {
            let _ = write_frame(&mut send, &wire::encode_answer(&Answer::Deny { why }, true)).await;
            let _ = send.finish();
            return;
        }
        None => return,
    };
    // One request; a `list` for a locked channel is followed by the proof on the same stream.
    while let Ok(document) = read_frame(&mut recv).await {
        let reply = match wire::decode_request(&document) {
            Ok(request) => {
                let worker = engine.clone();
                // Reads the database and prepares pictures: not on the async workers.
                tokio::task::spawn_blocking(move || {
                    let now = now_millis();
                    core(&worker, server_id, |core, env| {
                        core.fast_serve(env, requester, stream, &request, now)
                    })
                })
                .await
                .ok()
                .flatten()
            }
            Err(e) => {
                tracing::debug!(error = %e, "history sync: unreadable request on the fast link");
                Some(FastReply::Deny(match e {
                    super::wire::WireError::TooLarge => DenyReason::TooLarge,
                    _ => DenyReason::Unsupported,
                }))
            }
        };
        let Some(reply) = reply else {
            break;
        };
        let (documents, more) = match reply {
            FastReply::Challenge(nonce) => (
                vec![wire::encode_answer(&Answer::Chal { nonce }, false)],
                true,
            ),
            FastReply::Refs { more, floor, refs } => (
                vec![wire::encode_answer(
                    &Answer::Refs { more, floor, refs },
                    true,
                )],
                false,
            ),
            FastReply::Messages(messages) => (wire::encode_messages(&messages), false),
            FastReply::Blob(bytes) => (
                vec![wire::encode_answer(
                    &Answer::Blob {
                        bytes: bytes.as_ref().clone(),
                    },
                    true,
                )],
                false,
            ),
            FastReply::Answer(answer) => (vec![wire::encode_answer(&answer, true)], false),
            FastReply::Deny(why) => (
                vec![wire::encode_answer(&Answer::Deny { why }, true)],
                false,
            ),
        };
        for document in documents {
            if write_frame(&mut send, &document).await.is_err() {
                return;
            }
        }
        if !more {
            break;
        }
    }
    let _ = send.finish();
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_link_that_is_up_in_time_is_used_at_once() {
        let runtime = tokio::runtime::Handle::current();
        let started = tokio::time::Instant::now();
        let attempt = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            7
        };
        assert_eq!(within(&runtime, LINK_WAIT, attempt).await, Some(7));
        assert_eq!(started.elapsed(), Duration::from_secs(1));
    }

    #[tokio::test(start_paused = true)]
    async fn a_request_waits_five_seconds_for_the_link_and_the_attempt_goes_on() {
        let runtime = tokio::runtime::Handle::current();
        let started = tokio::time::Instant::now();
        let connected = Arc::new(AtomicBool::new(false));
        let attempt = {
            let connected = connected.clone();
            async move {
                tokio::time::sleep(Duration::from_secs(8)).await;
                connected.store(true, Ordering::Relaxed);
            }
        };
        assert_eq!(within(&runtime, LINK_WAIT, attempt).await, None);
        assert_eq!(
            started.elapsed(),
            Duration::from_secs(5),
            "then the slow path"
        );
        assert!(!connected.load(Ordering::Relaxed));
        // The connection attempt was not cancelled: later requests find the link.
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert!(connected.load(Ordering::Relaxed));
    }
}
