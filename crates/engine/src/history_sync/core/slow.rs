//! The slow carrier of history sync v2 (spec 16 FR-16.22, FR-16.23): the Bovnar documents of
//! v2 as plugin data with the id [`DATA_ID`], cut into slices, paced with the v1 packets.
//! Only `search`, `changes` and the context of a search hit travel here, with the small limits
//! of FR-16.46; pages stay on v1.
//!
//! **Answering**: a Mumcord client never searches for others (QA-16.24) and so never has a
//! search context to give; it answers `search` with `unsupported` and `list`, `get` and `blob`
//! with `use-v1`. A request draws from the same per-person budget as v1.
//!
//! **Asking**: [`Core::slow_ask`] sends one request and hands back a receiver for its answer;
//! a `chal` is answered with the password proof under the same request id.

use std::collections::HashMap;

use mumcord_store::UnixMillis;
use tokio::sync::oneshot;

use super::{Core, Env, RequestError};
use crate::history_sync::proof::{self, Mac, Nonce};
use crate::history_sync::v2::slices::{Assembled, Assembler, Slicing};
use crate::history_sync::v2::wire::{self, Answer, DenyReason, Request};
use crate::history_sync::wire::WireError;

/// Plugin data id of the slow carrier; a new id because v2 is a breaking change (FR-16.4).
pub const DATA_ID: &str = "mumcord.history2";
/// Largest answer on the slow carrier (FR-16.46).
pub const MAX_SLOW_ANSWER: usize = 64 * 1024;
/// The envelope of the slow carrier: version 2, so v1 receivers never mistake it.
pub const SLICES: Slicing = Slicing {
    version: 2,
    max_document: MAX_SLOW_ANSWER,
};
/// Hits of one `search` answer on the slow carrier (FR-16.46).
pub const SLOW_HITS: usize = 20;
/// References of one `list` and messages of one `get` on the slow carrier (FR-16.46).
pub const SLOW_LIST: usize = 50;
pub const SLOW_GET: usize = 20;
/// Records of one `changes` answer on the slow carrier (FR-16.46).
pub const SLOW_CHANGES: usize = 100;
/// How long an answer may take on the slow carrier (spec 16 section 5.2).
pub const SLOW_TIMEOUT_MS: i64 = 60_000;

/// How a request on the slow carrier ended without an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SlowFailure {
    /// No answer in time.
    Timeout,
    /// The holder left, or sent something unusable.
    Gone,
}

pub(crate) type SlowResult = Result<Answer, SlowFailure>;

/// A request of this client waiting for its answer.
struct Asked {
    channel: u32,
    deadline: UnixMillis,
    done: oneshot::Sender<SlowResult>,
}

/// What the slow carrier remembers.
pub(super) struct Slow {
    assembler: Assembler,
    next: u32,
    asked: HashMap<(u32, u32), Asked>,
}

impl Default for Slow {
    fn default() -> Self {
        Self {
            assembler: SLICES.assembler(),
            next: 1,
            asked: HashMap::new(),
        }
    }
}

impl Slow {
    pub(super) fn left(&mut self, session: u32) {
        self.assembler.forget(session);
        let gone: Vec<_> = self
            .asked
            .keys()
            .filter(|(holder, _)| *holder == session)
            .copied()
            .collect();
        for key in gone {
            if let Some(asked) = self.asked.remove(&key) {
                let _ = asked.done.send(Err(SlowFailure::Gone));
            }
        }
    }

    pub(super) fn expire(&mut self, now: UnixMillis) {
        let late: Vec<_> = self
            .asked
            .iter()
            .filter(|(_, a)| now >= a.deadline || a.done.is_closed())
            .map(|(key, _)| *key)
            .collect();
        for key in late {
            if let Some(asked) = self.asked.remove(&key) {
                let _ = asked.done.send(Err(SlowFailure::Timeout));
            }
        }
    }
}

impl Core {
    /// Whether the own user may read `channel` from others: it receives the channel live, and
    /// a locked one only from inside (issue #382).
    pub(crate) fn may_read(&self, env: &impl Env, channel: u32) -> Result<(), RequestError> {
        let own = self.peers.get(&self.own).ok_or(RequestError::NotLive)?;
        if !own.live.contains_key(&channel) {
            return Err(RequestError::NotLive);
        }
        if own.inside != channel && env.channel_locked(channel) {
            return Err(RequestError::Locked);
        }
        Ok(())
    }

    /// The other people on the server: session and name.
    pub(crate) fn others(&self) -> Vec<(u32, String)> {
        let mut others: Vec<_> = self
            .peers
            .iter()
            .filter(|(session, _)| **session != self.own)
            .map(|(session, peer)| (*session, peer.name.clone()))
            .collect();
        others.sort_unstable();
        others
    }

    /// Sends `request` to `holder` on the slow carrier. `None` when the holder is not known.
    pub(crate) fn slow_ask(
        &mut self,
        holder: u32,
        channel: u32,
        request: &Request,
        now: UnixMillis,
    ) -> Option<oneshot::Receiver<SlowResult>> {
        if holder == self.own || !self.peers.contains_key(&holder) {
            return None;
        }
        let id = self.slow.next;
        self.slow.next = self.slow.next.wrapping_add(1).max(1);
        self.send_slow(holder, id, &wire::encode_request(request));
        let (done, answer) = oneshot::channel();
        self.slow.asked.insert(
            (holder, id),
            Asked {
                channel,
                deadline: now + SLOW_TIMEOUT_MS,
                done,
            },
        );
        Some(answer)
    }

    /// The password proof for `holder`'s challenge in `channel`: only for a holder inside the
    /// channel and only with the passwords this session gave the server, as on the paging path.
    pub(crate) fn prove_to(
        &self,
        env: &impl Env,
        holder: u32,
        channel: u32,
        nonce: &Nonce,
    ) -> Option<Vec<Mac>> {
        let holder_cert = self
            .peers
            .get(&holder)
            .filter(|p| p.inside == channel)
            .and_then(|p| p.cert.clone())?;
        let own_cert = env.own_cert()?;
        let tokens = env.own_tokens();
        if tokens.is_empty() {
            return None;
        }
        Some(proof::prove(
            &tokens,
            nonce,
            channel,
            &own_cert,
            &holder_cert,
        ))
    }

    /// One packet of the slow carrier from `sender`.
    pub(crate) fn on_packet2(&mut self, env: &impl Env, sender: u32, data: &[u8], now: UnixMillis) {
        if sender == self.own || !self.peers.contains_key(&sender) {
            return;
        }
        let slice = match SLICES.decode_packet(data) {
            Ok(slice) => slice,
            Err(e) => {
                tracing::debug!(error = %e, "ignoring a history sync v2 packet");
                return;
            }
        };
        let id = slice.id;
        let document = match self.slow.assembler.push(sender, slice) {
            Assembled::Waiting => return,
            Assembled::Refused => {
                tracing::debug!("history sync v2: a document did not fit together");
                return;
            }
            Assembled::Document(document) => document,
        };
        if self.slow.asked.contains_key(&(sender, id)) {
            self.slow_answer(env, sender, id, &document);
        } else {
            self.slow_serve(env, sender, id, &document, now);
        }
    }

    /// An answer to one of the own requests.
    fn slow_answer(&mut self, env: &impl Env, holder: u32, id: u32, document: &[u8]) {
        let answer = match wire::decode_answer(document) {
            Ok(frame) => Ok(frame.answer),
            Err(e) => {
                tracing::debug!(error = %e, "history sync v2: unusable answer");
                Err(SlowFailure::Gone)
            }
        };
        if let Ok(Answer::Chal { nonce }) = &answer {
            let channel = self.slow.asked.get(&(holder, id)).map(|a| a.channel);
            if let Some(macs) = channel.and_then(|c| self.prove_to(env, holder, c, nonce)) {
                self.send_slow(holder, id, &wire::encode_request(&Request::Proof { macs }));
                return;
            }
        }
        if let Some(asked) = self.slow.asked.remove(&(holder, id)) {
            // A challenge without a proof to give ends the request like a refusal.
            let answer = match answer {
                Ok(Answer::Chal { .. }) => Ok(Answer::Deny {
                    why: DenyReason::Locked,
                }),
                other => other,
            };
            let _ = asked.done.send(answer);
        }
    }

    /// A request of another client.
    fn slow_serve(
        &mut self,
        env: &impl Env,
        requester: u32,
        id: u32,
        document: &[u8],
        now: UnixMillis,
    ) {
        let Some(peer) = self.peers.get_mut(&requester) else {
            return;
        };
        let answer = if !peer.budget.take(now) {
            tracing::debug!("history sync v2: request budget of a person exhausted");
            Answer::Deny {
                why: DenyReason::Rate,
            }
        } else {
            match wire::decode_request(document) {
                Ok(request) => self.slow_reply(env, requester, id, &request, now),
                Err(e) => {
                    tracing::debug!(error = %e, "history sync v2: unreadable request");
                    Answer::Deny {
                        why: match e {
                            WireError::TooLarge => DenyReason::TooLarge,
                            _ => DenyReason::Unsupported,
                        },
                    }
                }
            }
        };
        self.send_slow(requester, id, &wire::encode_answer(&answer, true));
    }

    fn slow_reply(
        &mut self,
        env: &impl Env,
        requester: u32,
        _id: u32,
        request: &Request,
        now: UnixMillis,
    ) -> Answer {
        let why = match request {
            Request::Changes {
                channel,
                since,
                limit,
            } => {
                let limit = (*limit).min(SLOW_CHANGES as u32);
                return self.serve_changes(
                    env,
                    requester,
                    *channel,
                    *since,
                    limit,
                    MAX_SLOW_ANSWER,
                    now,
                );
            }
            // Search queries go to history bots only (QA-16.24).
            Request::Search { .. } | Request::Unsupported | Request::Proof { .. } => {
                DenyReason::Unsupported
            }
            // Pages travel on v1 here; a client has no search context to give (FR-16.23).
            Request::List { .. } | Request::Get { .. } | Request::Blob { .. } => DenyReason::UseV1,
        };
        Answer::Deny { why }
    }

    fn send_slow(&mut self, to: u32, id: u32, document: &[u8]) {
        if document.len() > MAX_SLOW_ANSWER {
            tracing::warn!("history sync v2: a document is too large for the slow carrier");
            return;
        }
        for packet in SLICES.packets(id, document) {
            self.outbox.push_data(vec![to], DATA_ID, packet);
        }
    }
}
