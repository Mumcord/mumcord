//! Reactions on chat messages (spec 27 sections 4.5 … 4.9): the own reactions, the live
//! notices `mumcord.react` between Mumcord clients, and the reactions shown under messages.
//!
//! A notice is plugin data ([`wire`]) addressed only to sessions that announced the hello
//! feature [`FEATURE`] and receive the conversation (FR-27.40); it is never broadcast and never
//! a chat text, so the original Mumble client and older Mumcord versions see nothing
//! (FR-27.58). A notice never names the reactor: that is always the session that sent it, as
//! the server reports its certificate (FR-27.32), so nobody can react in someone else's name.
//! Reactions never notify (FR-27.59): nothing here touches unread counts, sounds or the
//! activity log.

pub(crate) mod emoji;
mod history;
mod receive;
mod send;
mod view;
pub mod wire;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use mumcord_store::{ReactionTarget, ServerId};
use tokio::task::JoinHandle;

pub(crate) use self::history::{Holder, ReactionRecord};
pub(crate) use self::send::PARTNER_WAIT_MS;
pub(crate) use self::view::with_reactions;
pub use self::view::{ReactionView, ReactorView};
use crate::session::{Engine, SessionCtx, WeakEngine, lock};

/// Plugin data id of a reaction notice.
pub const DATA_ID: &str = "mumcord.react";
/// Hello feature of clients that send and take reactions (FR-27.41).
pub const FEATURE: &str = "react";

/// Notices per second one sender may send in the long run (FR-27.46).
const RATE_PER_SECOND: f64 = 2.0;
/// Notices one sender may send at once (FR-27.46).
const BURST: f64 = 20.0;
/// How long the own client waits after the last click on one reaction before it sends the
/// final state (FR-27.29).
const SETTLE: Duration = Duration::from_secs(1);
/// How often the own queue is looked at.
const TICK: Duration = Duration::from_millis(250);
/// Senders whose rate is tracked at a time.
const MAX_SENDERS: usize = 4096;

/// The rate limit of FR-27.46: two notices per second with a burst of twenty.
#[derive(Debug, Clone, Copy)]
struct Bucket {
    tokens: f64,
    at: Instant,
}

impl Bucket {
    fn full(now: Instant) -> Self {
        Self {
            tokens: BURST,
            at: now,
        }
    }

    fn take(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.at).as_secs_f64();
        self.tokens = (self.tokens + elapsed * RATE_PER_SECOND).min(BURST);
        self.at = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// Who a rate limit counts for: a certificate on all its sessions, or a guest's session.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum SenderKey {
    Cert(String),
    Session(u32),
}

/// One own reaction whose final state is not decided yet (FR-27.29).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Settling {
    target: ReactionTarget,
    emoji: String,
    /// The state the others last learned, before the first of these clicks.
    before: bool,
    added: bool,
    at: mumcord_store::UnixMillis,
    due: Instant,
}

/// An own notice waiting for the own rate limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Outgoing {
    pub target: ReactionTarget,
    pub emoji: String,
    pub added: bool,
    pub at: mumcord_store::UnixMillis,
}

/// Reactions on one connection.
struct Connection {
    assembler: wire::Assembler,
    senders: HashMap<SenderKey, Bucket>,
    budget: Bucket,
    settling: Vec<Settling>,
    queue: VecDeque<Outgoing>,
    next_document: u32,
    /// Reactions guests made in this connection, by session: a guest can only remove those
    /// (FR-27.35).
    guest_reactions: HashSet<(u32, [u8; 16], String)>,
    driver: Option<JoinHandle<()>>,
}

impl Connection {
    fn new(now: Instant) -> Self {
        Self {
            assembler: wire::SLICES.assembler(),
            senders: HashMap::new(),
            budget: Bucket::full(now),
            settling: Vec::new(),
            queue: VecDeque::new(),
            next_document: 0,
            guest_reactions: HashSet::new(),
            driver: None,
        }
    }

    fn admits(&mut self, sender: SenderKey, now: Instant) -> bool {
        if self.senders.len() >= MAX_SENDERS && !self.senders.contains_key(&sender) {
            self.senders
                .retain(|_, bucket| now.saturating_duration_since(bucket.at).as_secs() < 20);
        }
        self.senders
            .entry(sender)
            .or_insert_with(|| Bucket::full(now))
            .take(now)
    }

    /// Notes a click on an own reaction: it is sent once no click followed for [`SETTLE`].
    fn settle(&mut self, outgoing: Outgoing, before: bool, now: Instant) {
        let due = now + SETTLE;
        if let Some(waiting) = self
            .settling
            .iter_mut()
            .find(|s| s.target == outgoing.target && s.emoji == outgoing.emoji)
        {
            waiting.added = outgoing.added;
            waiting.at = outgoing.at;
            waiting.due = due;
            return;
        }
        self.settling.push(Settling {
            target: outgoing.target,
            emoji: outgoing.emoji,
            before,
            added: outgoing.added,
            at: outgoing.at,
            due,
        });
    }

    /// Moves the settled reactions whose state changed into the queue; one that ends where it
    /// started sends nothing (FR-27.29).
    fn settled(&mut self, now: Instant) {
        let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.settling)
            .into_iter()
            .partition(|s| s.due <= now);
        self.settling = waiting;
        for s in due.into_iter().filter(|s| s.added != s.before) {
            self.enqueue(Outgoing {
                target: s.target,
                emoji: s.emoji,
                added: s.added,
                at: s.at,
            });
        }
    }

    fn enqueue(&mut self, outgoing: Outgoing) {
        self.queue
            .retain(|q| !(q.target == outgoing.target && q.emoji == outgoing.emoji));
        self.queue.push_back(outgoing);
    }

    fn next_due(&mut self, now: Instant) -> Option<(Outgoing, u32)> {
        if self.queue.is_empty() || !self.budget.take(now) {
            return None;
        }
        self.next_document = self.next_document.wrapping_add(1);
        self.queue.pop_front().map(|o| (o, self.next_document))
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(driver) = self.driver.take() {
            driver.abort();
        }
    }
}

/// Reactions of every connected server, and what was refused.
#[derive(Default)]
pub(crate) struct Reactions {
    engine: OnceLock<WeakEngine>,
    servers: Mutex<HashMap<ServerId, Connection>>,
    /// Notices that were not carried out, per server; only the count is kept (FR-27.38).
    refused: Mutex<HashMap<ServerId, u64>>,
}

impl Reactions {
    pub(crate) fn bind(&self, engine: &Engine) {
        let _ = self.engine.set(engine.downgrade());
    }

    fn engine(&self) -> Option<Engine> {
        self.engine.get().and_then(WeakEngine::upgrade)
    }

    fn with<T>(&self, server_id: ServerId, f: impl FnOnce(&mut Connection) -> T) -> Option<T> {
        lock(&self.servers).get_mut(&server_id).map(f)
    }

    /// Counts a notice that was not carried out, with the kind of reason only (FR-27.63).
    fn refuse(&self, server_id: ServerId, why: receive::Why) {
        tracing::debug!(reason = ?why, "a reaction notice was ignored");
        *lock(&self.refused).entry(server_id).or_insert(0) += 1;
    }

    pub(crate) fn on_synced(&self, ctx: &SessionCtx, rt: &tokio::runtime::Handle) {
        let Some(engine) = self.engine() else {
            return;
        };
        let mut connection = Connection::new(Instant::now());
        connection.driver = Some(rt.spawn(send::drive(engine.downgrade(), ctx.clone())));
        lock(&self.servers).insert(ctx.server_id, connection);
    }

    /// The connection ended. Own reactions not handed to the server yet are dropped: they
    /// count as sent only when handed over while connected (FR-27.42); private ones still
    /// wait for the partner in the store.
    pub(crate) fn on_disconnect(&self, server_id: ServerId) {
        lock(&self.servers).remove(&server_id);
    }

    /// A session said hello: own private reactions that waited for that partner go out
    /// (FR-27.52).
    pub(crate) fn on_peer_known(&self, ctx: &SessionCtx, session: u32) {
        if let Some(engine) = self.engine() {
            engine.resend_partner_reactions(ctx, session);
        }
    }

    pub(crate) fn on_user_removed(&self, server_id: ServerId, session: u32) {
        self.with(server_id, |c| {
            c.assembler.forget(session);
            c.senders.remove(&SenderKey::Session(session));
            c.guest_reactions.retain(|(s, ..)| *s != session);
        });
    }

    /// A connection without a sender task, for tests without a server.
    #[cfg(test)]
    pub(crate) fn open_for_test(&self, server_id: ServerId) {
        lock(&self.servers).insert(server_id, Connection::new(Instant::now()));
    }
}

impl Engine {
    /// How many reaction notices of other people were not carried out on `server_id` since
    /// the app started: malformed, over a limit, too many, for a deleted message (FR-27.38).
    /// For diagnostics and tests; refused notices are never shown.
    pub fn reaction_refusals(&self, server_id: ServerId) -> u64 {
        lock(&self.reactions().refused)
            .get(&server_id)
            .copied()
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod engine_tests;
#[cfg(test)]
mod tests;
