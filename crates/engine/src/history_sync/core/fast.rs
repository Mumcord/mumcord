//! The fast link of the history sync (spec 16, phase B): protocol v2 between two Mumcord
//! clients on a peer-to-peer stream, both sides, still as pure logic. The driver
//! ([`super::super::link`]) opens the streams and moves the frames; everything that decides
//! what may be read lives here, next to the v1 rules it shares.
//!
//! **Asking**: the core hands out a [`FastAsk`] per fast holder. The driver reports the
//! holder's reference list ([`Core::fast_refs`], which answers with the references still
//! missing), the messages ([`Core::fast_messages`]) and how it ended. A holder whose link is
//! not there falls back to the v1 flow ([`Core::fast_unavailable`]).
//!
//! **Answering** ([`Core::fast_serve`]): every request is checked on its own with the rules of
//! v1 (`answer_range`: sharing on, the requester receives the channel live, only up to when it
//! started to, at most 7 days, locked channels only from inside), so a request over the fast
//! link never gets more than over plugin data. The holder keeps no answer between `list` and
//! `get`. The one thing it remembers is a password proof: `get` and `blob` come on their own
//! streams, and a locked channel must not be readable there without the proof `list` asked for.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use mumcord_store::{Conversation, UnixMillis};

use super::{
    Core, Env, Grant, HolderState, MAX_GRANT_BYTES, SERVE_TTL_MS, SKEW_MS, Stage, Wanted, hex,
    served, stored_content,
};
use crate::history_sync::hash::ref_key;
use crate::history_sync::proof::{self, Mac, NONCE_TTL_MS, Nonce};
use crate::history_sync::v2::wire::{
    Answer, DenyReason, Dir, Edited, MAX_LIST, Message, MessageRef, Request,
};
use crate::history_sync::wire::{MAX_MESSAGES, WireMessage};

/// Requests per requester over the fast link: refill per second and burst (FR-16.44).
pub(super) const RATE: f64 = 5.0;
pub(super) const BURST: f64 = 20.0;
/// Open history streams per requester (FR-16.44).
const MAX_STREAMS: usize = 4;
/// Requesters served at the same time (FR-16.45).
const MAX_REQUESTERS: usize = super::MAX_SERVES;
/// A fast holder that reports nothing for this long is given up. The driver ends a stream
/// without progress earlier (30 s, FR-16.44); this only covers a driver that went away.
pub(super) const IDLE_MS: i64 = 45_000;
/// How long a password proof covers the `get` and `blob` requests that follow its `list`.
const PROVEN_TTL_MS: i64 = SERVE_TTL_MS;

/// A holder to ask over the fast link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FastAsk {
    pub holder: u32,
    pub req: u32,
    pub channel: u32,
    pub from: UnixMillis,
    pub to: UnixMillis,
    /// Asked for by the user ("load earlier"): the connection may ask the consent question.
    pub user: bool,
}

/// The answer to one request over the fast link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FastReply {
    Refs {
        more: bool,
        floor: Option<UnixMillis>,
        refs: Vec<MessageRef>,
    },
    Messages(Vec<Message>),
    Blob(Arc<Vec<u8>>),
    /// The requester has to prove a password on the same stream first.
    Challenge(Nonce),
    /// A whole answer in one frame (`changes`).
    Answer(Answer),
    Deny(DenyReason),
}

/// A `list` for a locked channel waiting for the password proof on its stream.
struct Challenge {
    requester: u32,
    stream: u64,
    channel: u32,
    before: UnixMillis,
    after: Option<UnixMillis>,
    limit: u32,
    dir: Dir,
    nonce: Nonce,
    created: UnixMillis,
}

/// What the holder side remembers between requests.
#[derive(Default)]
pub(super) struct Serving {
    /// Open streams per requester.
    streams: HashMap<u32, HashSet<u64>>,
    challenges: Vec<Challenge>,
    /// Requesters that proved a password for a locked channel, and when.
    proven: HashMap<(u32, u32), UnixMillis>,
}

impl Serving {
    /// The requester is now in `inside`: proofs and challenges for other channels end.
    pub(super) fn moved(&mut self, session: u32, inside: u32) {
        self.challenges
            .retain(|c| c.requester != session || c.channel == inside);
        self.proven
            .retain(|&(requester, channel), _| requester != session || channel == inside);
    }

    pub(super) fn left(&mut self, session: u32) {
        self.streams.remove(&session);
        self.challenges.retain(|c| c.requester != session);
        self.proven
            .retain(|&(requester, _), _| requester != session);
    }

    pub(super) fn expire(&mut self, now: UnixMillis) {
        self.challenges
            .retain(|c| now.saturating_sub(c.created) <= NONCE_TTL_MS);
        self.proven
            .retain(|_, at| now.saturating_sub(*at) < PROVEN_TTL_MS);
    }
}

impl Core {
    /// Holders to ask over the fast link now.
    pub(crate) fn take_fast_asks(&mut self) -> Vec<FastAsk> {
        std::mem::take(&mut self.fast_asks)
    }

    /// The link to a fast holder is not there (not up in time, not allowed, broken twice):
    /// the holder is asked with v1 like the slow ones (FR-16.10, FR-16.11).
    pub(crate) fn fast_unavailable(&mut self, session: u32, req: u32, now: UnixMillis) {
        if let Some(holder) = self.holder(session, req)
            && matches!(holder.state, HolderState::Fast { .. })
        {
            holder.state = HolderState::Waiting { fast: false };
        }
        self.advance(now);
    }

    /// A fast holder refused or sent something unusable.
    pub(crate) fn fast_failed(&mut self, session: u32, req: u32, now: UnixMillis) {
        if let Some(holder) = self.holder(session, req) {
            holder.drop_out();
        }
        self.advance(now);
    }

    /// The password proof for a fast holder's challenge, if there is one to give. Like on the
    /// slow path, proofs go only to holders inside the channel.
    pub(crate) fn fast_prove(
        &mut self,
        env: &impl Env,
        session: u32,
        req: u32,
        nonce: &Nonce,
    ) -> Option<Vec<Mac>> {
        let channel = self.job.as_ref().map(|j| j.channel)?;
        let holder = self.holder(session, req)?;
        if !matches!(holder.state, HolderState::Fast { .. }) {
            return None;
        }
        self.prove_to(env, session, channel, nonce)
    }

    /// The reference list of a fast holder. Returns the references to fetch from it: those not
    /// here yet. `None` when the list answers no open request.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fast_refs(
        &mut self,
        env: &impl Env,
        session: u32,
        req: u32,
        mut refs: Vec<MessageRef>,
        more: bool,
        floor: Option<UnixMillis>,
        now: UnixMillis,
    ) -> Option<Vec<MessageRef>> {
        let job = self.job.as_mut()?;
        let (from, to) = (job.from, job.to);
        let Stage::Transfer { holders, known, .. } = &mut job.stage else {
            return None;
        };
        let holder = holders
            .iter_mut()
            .find(|h| h.session == session && h.req == req)?;
        if !matches!(holder.state, HolderState::Fast { .. }) {
            return None;
        }
        if refs.len() > MAX_MESSAGES {
            holder.drop_out();
            return None;
        }
        // A holder that ignores the range is not followed out of it.
        refs.retain(|r| r.ts >= from && r.ts < to);
        refs.sort_by_key(|r| r.ts);
        // References carry the holder's clock, what is here the own one (see `clock_offset`).
        let offset = holder.offset;
        let mut wanted = Vec::new();
        for reference in &refs {
            if known.has_ref(reference) {
                continue;
            }
            let own = MessageRef {
                ts: reference.ts - offset,
                ..*reference
            };
            if offset != 0 && known.has_ref(&own) {
                // Under the holder's time too, so paging counts it as here.
                known.add_ref(reference.k, reference.ts);
                continue;
            }
            wanted.push(*reference);
        }
        holder.deadline = now + IDLE_MS;
        let bot_limit = floor
            .filter(|_| env.history_bot(session))
            .zip(self.peers.get(&session))
            .map(|(floor, peer)| (floor - offset, peer.name.clone()));
        holder.fast = Some(super::FastList {
            refs,
            more,
            bot_limit,
        });
        holder.state = HolderState::Fast {
            wanted: wanted.iter().copied().collect(),
        };
        Some(wanted)
    }

    /// Messages a fast holder sent for the references asked from it.
    pub(crate) fn fast_messages(
        &mut self,
        env: &impl Env,
        session: u32,
        req: u32,
        messages: Vec<Message>,
        now: UnixMillis,
    ) {
        let Some(holder) = self.holder(session, req) else {
            return;
        };
        let HolderState::Fast { wanted } = &mut holder.state else {
            return;
        };
        holder.deadline = now + IDLE_MS;
        let wanted = std::mem::take(wanted);
        let messages = messages
            .into_iter()
            .map(|m| WireMessage {
                ts: m.ts,
                n: m.n,
                h: m.h,
                b: m.b,
                k: m.k,
                edited: m.edited,
                second_hand: m.second_hand,
            })
            .collect();
        let left = self.deliver(env, session, Wanted::Refs(wanted), messages);
        if let (Wanted::Refs(left), Some(holder)) = (left, self.holder(session, req))
            && let HolderState::Fast { wanted } = &mut holder.state
        {
            *wanted = left;
        }
    }

    /// A fast holder finished its answer.
    pub(crate) fn fast_done(&mut self, session: u32, req: u32, now: UnixMillis) {
        if let Some(job) = self.job.as_mut()
            && let Stage::Transfer { holders, known, .. } = &mut job.stage
            && let Some(holder) = holders
                .iter_mut()
                .find(|h| h.session == session && h.req == req)
            && let HolderState::Fast { wanted } = &mut holder.state
        {
            // What the holder listed and then did not send (it may no longer share it) counts
            // as dealt with, so paging moves past it instead of asking for it forever.
            for reference in wanted.drain() {
                known.add_ref(reference.k, reference.ts);
            }
            holder.state = HolderState::Done;
        }
        self.advance(now);
    }

    /// A requester opened a history stream. Refused while it has too many open or too many
    /// requesters are being served (FR-16.44, FR-16.45).
    pub(crate) fn fast_opened(&mut self, requester: u32, stream: u64) -> Result<(), DenyReason> {
        let streams = &mut self.fast.streams;
        if !streams.contains_key(&requester) && streams.len() >= MAX_REQUESTERS {
            return Err(DenyReason::Busy);
        }
        let open = streams.entry(requester).or_default();
        if open.len() >= MAX_STREAMS {
            return Err(DenyReason::Busy);
        }
        open.insert(stream);
        Ok(())
    }

    /// The stream ended, however it did.
    pub(crate) fn fast_closed(&mut self, requester: u32, stream: u64) {
        if let Some(open) = self.fast.streams.get_mut(&requester) {
            open.remove(&stream);
            if open.is_empty() {
                self.fast.streams.remove(&requester);
            }
        }
        self.fast
            .challenges
            .retain(|c| c.requester != requester || c.stream != stream);
    }

    /// Answers one request of `requester` on its stream `stream`.
    pub(crate) fn fast_serve(
        &mut self,
        env: &impl Env,
        requester: u32,
        stream: u64,
        request: &Request,
        now: UnixMillis,
    ) -> FastReply {
        if requester == self.own {
            return FastReply::Deny(DenyReason::NotAllowed);
        }
        let Some(peer) = self.peers.get_mut(&requester) else {
            return FastReply::Deny(DenyReason::NotAllowed);
        };
        if !peer.fast_budget.take(now) {
            tracing::debug!("history sync: fast request budget of a person exhausted");
            return FastReply::Deny(DenyReason::Rate);
        }
        match request {
            Request::List {
                channel,
                before,
                after,
                limit,
                dir,
            } => self.fast_list(
                env, requester, stream, *channel, *before, *after, *limit, *dir, now,
            ),
            Request::Proof { macs } => self.fast_proof(env, requester, stream, macs, now),
            Request::Get { channel, refs } => self.fast_get(env, requester, *channel, refs, now),
            Request::Blob {
                channel,
                hash,
                size,
            } => self.fast_blob(env, requester, *channel, hash, *size, now),
            // Search queries are personal data and go to history bots only; a client never
            // searches its history for others (QA-16.24).
            Request::Changes {
                channel,
                since,
                limit,
            } => match self.serve_changes(
                env,
                requester,
                *channel,
                *since,
                *limit,
                crate::history_sync::v2::wire::MAX_FRAME,
                now,
            ) {
                Answer::Deny { why } => FastReply::Deny(why),
                answer => FastReply::Answer(answer),
            },
            Request::Search { .. } | Request::Unsupported => {
                FastReply::Deny(DenyReason::Unsupported)
            }
        }
    }

    /// Why `requester` gets nothing from `channel`: a locked channel it only listens to is
    /// named as such, everything else looks the same from outside.
    pub(super) fn fast_refusal(&self, env: &impl Env, requester: u32, channel: u32) -> DenyReason {
        let listening_only = self
            .peers
            .get(&requester)
            .is_some_and(|p| p.live.contains_key(&channel) && p.inside != channel);
        if listening_only && env.sharing() && env.channel_locked(channel) {
            DenyReason::Locked
        } else {
            DenyReason::NotAllowed
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fast_list(
        &mut self,
        env: &impl Env,
        requester: u32,
        stream: u64,
        channel: u32,
        before: UnixMillis,
        after: Option<UnixMillis>,
        limit: u32,
        dir: Dir,
        now: UnixMillis,
    ) -> FastReply {
        if self
            .answer_range(env, requester, channel, after.unwrap_or(0), before, now)
            .is_none()
        {
            return FastReply::Deny(self.fast_refusal(env, requester, channel));
        }
        if !env.channel_locked(channel) || env.own_tokens().is_empty() {
            // Tokenless answerers cannot tell a password channel from one locked by groups:
            // being inside is all they check, as on the slow path.
            return self.fast_list_refs(env, requester, channel, before, after, limit, dir, now);
        }
        let peer_cert = self.peers.get(&requester).and_then(|p| p.cert.clone());
        let (Some(_), Some(_), Some(nonce)) = (peer_cert, env.own_cert(), proof::nonce()) else {
            return FastReply::Deny(DenyReason::Locked);
        };
        env.query_own_permissions(channel);
        self.fast
            .challenges
            .retain(|c| c.requester != requester || c.stream != stream);
        self.fast.challenges.push(Challenge {
            requester,
            stream,
            channel,
            before,
            after,
            limit,
            dir,
            nonce,
            created: now,
        });
        FastReply::Challenge(nonce)
    }

    /// The requester's password proof for the challenge on its stream. The nonce is used up
    /// by the first proof, valid or not.
    fn fast_proof(
        &mut self,
        env: &impl Env,
        requester: u32,
        stream: u64,
        macs: &[Mac],
        now: UnixMillis,
    ) -> FastReply {
        let Some(at) = self
            .fast
            .challenges
            .iter()
            .position(|c| c.requester == requester && c.stream == stream)
        else {
            return FastReply::Deny(DenyReason::NotAllowed);
        };
        let challenge = self.fast.challenges.swap_remove(at);
        let fresh = now.saturating_sub(challenge.created) <= NONCE_TTL_MS;
        let proven = fresh
            && self.may_enter_since(challenge.channel, challenge.created)
            && match (
                self.peers.get(&requester).and_then(|p| p.cert.as_deref()),
                env.own_cert(),
            ) {
                (Some(requester_cert), Some(own)) => proof::verify(
                    &env.own_tokens(),
                    macs,
                    &challenge.nonce,
                    challenge.channel,
                    requester_cert,
                    &own,
                ),
                _ => false,
            };
        if !proven {
            tracing::debug!("history sync: password proof not accepted");
            return FastReply::Deny(DenyReason::Locked);
        }
        self.fast.proven.insert((requester, challenge.channel), now);
        self.fast_list_refs(
            env,
            requester,
            challenge.channel,
            challenge.before,
            challenge.after,
            challenge.limit,
            challenge.dir,
            now,
        )
    }

    /// Whether `requester` may be sent content of `channel` without a new `list`: an open
    /// channel always, a locked one this client holds passwords for only while the proof of
    /// the `list` before is fresh and the own Enter permission still holds.
    pub(super) fn fast_proven(
        &self,
        env: &impl Env,
        requester: u32,
        channel: u32,
        now: UnixMillis,
    ) -> bool {
        if !env.channel_locked(channel) || env.own_tokens().is_empty() {
            return true;
        }
        let fresh = self
            .fast
            .proven
            .get(&(requester, channel))
            .is_some_and(|at| now.saturating_sub(*at) < PROVEN_TTL_MS);
        fresh
            && self
                .permissions
                .get(&channel)
                .is_some_and(|&(_, enter)| enter)
    }

    #[allow(clippy::too_many_arguments)]
    fn fast_list_refs(
        &mut self,
        env: &impl Env,
        requester: u32,
        channel: u32,
        before: UnixMillis,
        after: Option<UnixMillis>,
        limit: u32,
        dir: Dir,
        now: UnixMillis,
    ) -> FastReply {
        // Checked again: the proof may have taken a moment.
        let Some((key, from, to)) =
            self.answer_range(env, requester, channel, after.unwrap_or(0), before, now)
        else {
            return FastReply::Deny(self.fast_refusal(env, requester, channel));
        };
        let limit = limit.clamp(1, u32::try_from(MAX_LIST).unwrap_or(u32::MAX));
        let conversation = Conversation::Channel(key.clone());
        let referencing = env.resolves_images(requester) && env.offer_images();
        let held = self.held_image_bytes();
        let listed = {
            let store = env.store();
            let rows = match dir {
                Dir::Back => {
                    store.messages_between(env.server_id(), &conversation, from, to, limit)
                }
                Dir::Fwd => store.messages_from(env.server_id(), &conversation, from, to, limit),
            };
            rows.and_then(|rows| {
                // Whether the range holds more on the far side of what is listed.
                let rest = match (dir, rows.first(), rows.last()) {
                    (Dir::Back, Some(oldest), _) => (from, oldest.sent_at),
                    (Dir::Fwd, _, Some(newest)) => (newest.sent_at.saturating_add(1), to),
                    _ => (from, from),
                };
                let more = store
                    .range_summary(env.server_id(), &conversation, rest.0, rest.1)?
                    .count
                    > 0;
                Ok((rows, more))
            })
        };
        let (rows, more) = match listed {
            Ok(listed) => listed,
            Err(e) => {
                tracing::warn!(error = %e, "history sync: reading messages failed");
                return FastReply::Deny(DenyReason::Busy);
            }
        };
        // Only what `get` would send: a message too large to share is not listed either.
        let mut budget = MAX_GRANT_BYTES.saturating_sub(held);
        let refs: Vec<MessageRef> = rows
            .into_iter()
            .filter_map(|m| {
                let reference = MessageRef {
                    k: ref_key(&stored_content(&key, &m)),
                    ts: m.sent_at,
                };
                served(&key, m, referencing, &mut budget).map(|_| reference)
            })
            .collect();
        tracing::debug!(count = refs.len(), "history sync: sending a reference list");
        FastReply::Refs {
            more,
            floor: (self.max_age != i64::MAX).then(|| now.saturating_sub(self.max_age)),
            refs,
        }
    }

    fn fast_get(
        &mut self,
        env: &impl Env,
        requester: u32,
        channel: u32,
        refs: &[MessageRef],
        now: UnixMillis,
    ) -> FastReply {
        if refs.len() > MAX_LIST {
            return FastReply::Deny(DenyReason::TooLarge);
        }
        // Nothing is kept from the `list` before: every rule is applied to this request.
        let Some((key, from, to)) = self.answer_range(env, requester, channel, 0, i64::MAX, now)
        else {
            return FastReply::Deny(self.fast_refusal(env, requester, channel));
        };
        if !self.fast_proven(env, requester, channel, now) {
            return FastReply::Deny(DenyReason::Locked);
        }
        let locked = env.channel_locked(channel);
        let proven = locked && !env.own_tokens().is_empty();
        let referencing = env.resolves_images(requester) && env.offer_images();
        let mut budget = MAX_GRANT_BYTES.saturating_sub(self.held_image_bytes());
        let conversation = Conversation::Channel(key.clone());
        let mut used = HashSet::new();
        let mut found = Vec::new();
        let second_hand = {
            let store = env.store();
            // Rows stored before the reference key existed get theirs now.
            let oldest = refs.iter().map(|r| r.ts).min().unwrap_or(from);
            let newest = refs.iter().map(|r| r.ts).max().unwrap_or(from);
            if let Err(e) = store.fill_ref_keys_between(
                env.server_id(),
                &conversation,
                oldest.saturating_sub(SKEW_MS).max(from),
                newest.saturating_add(SKEW_MS + 1).min(to),
            ) {
                tracing::warn!(error = %e, "history sync: filling reference keys failed");
            }
            for reference in refs {
                let lo = reference.ts.saturating_sub(SKEW_MS).max(from);
                let hi = reference.ts.saturating_add(SKEW_MS + 1).min(to);
                if lo >= hi {
                    continue;
                }
                let rows =
                    store.messages_by_ref(env.server_id(), &conversation, &reference.k, lo, hi);
                let rows = match rows {
                    Ok(rows) => rows,
                    Err(e) => {
                        tracing::warn!(error = %e, "history sync: reading messages failed");
                        return FastReply::Deny(DenyReason::Busy);
                    }
                };
                // Several copies match (the same text twice within seconds): the nearest in
                // time, the older one on a tie (FR-16.26), each sent once.
                let nearest = rows
                    .into_iter()
                    .filter(|m| !used.contains(&m.id))
                    .min_by_key(|m| (m.sent_at.abs_diff(reference.ts), m.sent_at));
                if let Some(message) = nearest {
                    used.insert(message.id);
                    found.push(message);
                }
            }
            let ids: Vec<i64> = found.iter().map(|m| m.id).collect();
            let edits = store.edit_origins(&ids).unwrap_or_else(|e| {
                tracing::warn!(error = %e, "history sync: reading message edits failed");
                HashMap::new()
            });
            let origins = store.synced_origins(&ids).unwrap_or_else(|e| {
                tracing::warn!(error = %e, "history sync: reading message origins failed");
                HashMap::new()
            });
            (origins, edits)
        };
        let (second_hand, edits) = second_hand;
        let mut messages = Vec::new();
        for message in found {
            let id = message.id;
            let Some(served) = served(&key, message, referencing, &mut budget) else {
                continue;
            };
            let (body, hash) = match &served.referenced {
                Some((body, _)) => (body.clone(), Some(hex(&served.hash))),
                None => (served.message.body.clone(), None),
            };
            for (image, bytes) in served.referenced.iter().flat_map(|(_, images)| images) {
                self.grants.insert(
                    (requester, image.full.hash),
                    Grant {
                        channel,
                        locked,
                        proven,
                        used: now,
                        bytes: bytes.clone(),
                    },
                );
            }
            messages.push(Message {
                ts: served.message.sent_at,
                n: served.message.sender_name,
                h: served.message.sender_cert_hash,
                b: body,
                k: hash,
                second_hand: second_hand.contains_key(&id),
                // An edited copy names its original, so a requester that holds the original
                // does not store it twice (FR-16.28, spec 21 FR-21.19).
                edited: edits.get(&id).map(|e| Edited {
                    at: e.edited_at,
                    k: e.original,
                    rev: e.rev,
                }),
            });
        }
        tracing::debug!(count = messages.len(), "history sync: sending messages");
        FastReply::Messages(messages)
    }

    /// One picture of a message sent to `requester` before, by the unchanged grant rule
    /// (FR-16.29).
    fn fast_blob(
        &mut self,
        env: &impl Env,
        requester: u32,
        channel: u32,
        hash: &[u8; 32],
        size: u32,
        now: UnixMillis,
    ) -> FastReply {
        let granted = self
            .grants
            .get(&(requester, *hash))
            .is_some_and(|g| g.channel == channel);
        let bytes = if granted {
            self.image_for(env, requester, hash, now)
        } else {
            None
        };
        match bytes {
            Some(bytes) if u32::try_from(bytes.len()) == Ok(size) => FastReply::Blob(bytes),
            _ => FastReply::Deny(DenyReason::NotAllowed),
        }
    }
}
