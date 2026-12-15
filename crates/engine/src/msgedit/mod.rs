//! Change notices (spec 21, section 4.4): telling other Mumcord clients that an own message
//! was edited or deleted, and carrying out the notices of other people.
//!
//! A notice is plugin data ([`wire`]) addressed only to the sessions that announced the hello
//! feature [`FEATURE`] and that hold the conversation (FR-21.25a); it is never broadcast and
//! never a chat text, so other programs see nothing (FR-21.45). There is no acknowledgement
//! (FR-21.26a).
//!
//! Receiving is the part that needs care (section 4.3): a notice changes a message only when
//! the certificate the server reports for the sending session is the one that wrote the
//! message, or for a message written without a certificate when it comes from the very
//! session that sent it. Everything else is counted and ignored: never applied, never shown,
//! never logged with its content (FR-21.46).

mod index;
pub(crate) mod receive;
mod send;
pub mod wire;

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use mumcord_store::ServerId;
use tokio::task::JoinHandle;

pub(crate) use self::index::Entry;
use self::index::Index;
pub(crate) use self::receive::Who;
pub(crate) use self::send::{Outgoing, Target, receivers};
pub use self::wire::{DATA_ID, FEATURE};
use crate::session::{Engine, SessionCtx, WeakEngine, lock};

/// Notices per second one sender may send in the long run (FR-21.26): one per two seconds.
const RATE_PER_SECOND: f64 = 0.5;
/// Notices one sender may send at once (FR-21.26).
const BURST: f64 = 10.0;
/// How long after a connection is synced the first notices go out. The hellos of the other
/// clients arrive in that time, so the notices reach everyone who can read them. There is no
/// acknowledgement (FR-21.26a): what is handed to the server after that counts as sent.
const READY_AFTER: Duration = Duration::from_secs(3);
/// How often the queue of own notices is looked at.
const TICK: Duration = Duration::from_millis(250);
/// Senders whose rate is tracked at a time.
const MAX_SENDERS: usize = 4096;

/// The rate limit of FR-21.26: one notice per two seconds with a burst of ten.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Bucket {
    tokens: f64,
    at: Instant,
}

impl Bucket {
    pub(crate) fn full(now: Instant) -> Self {
        Self {
            tokens: BURST,
            at: now,
        }
    }

    /// Whether one more notice is within the limit at `now`; it then counts.
    pub(crate) fn take(&mut self, now: Instant) -> bool {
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

/// Message changes on one connection.
struct Connection {
    index: Index,
    assembler: wire::Assembler,
    /// The receiving side of the rate limit, per sender.
    senders: HashMap<SenderKey, Bucket>,
    /// The sending side of the rate limit: what exceeds it waits in `queue`.
    budget: Bucket,
    queue: VecDeque<Outgoing>,
    /// Tells the own documents apart for the receivers.
    next_document: u32,
    /// When the first notices go out, see [`READY_AFTER`].
    ready_at: Instant,
    /// Whether the changes that waited for the connection were sent (FR-21.34).
    flushed: bool,
    driver: Option<JoinHandle<()>>,
}

impl Connection {
    fn new(now: Instant) -> Self {
        Self {
            index: Index::default(),
            assembler: wire::SLICES.assembler(),
            senders: HashMap::new(),
            budget: Bucket::full(now),
            queue: VecDeque::new(),
            next_document: 0,
            ready_at: now + READY_AFTER,
            flushed: false,
            driver: None,
        }
    }

    /// Whether a notice of `sender` is within the receiving rate limit at `now`.
    fn admits(&mut self, sender: SenderKey, now: Instant) -> bool {
        if self.senders.len() >= MAX_SENDERS && !self.senders.contains_key(&sender) {
            // Buckets that are full again say nothing a fresh one would not say.
            self.senders
                .retain(|_, bucket| now.saturating_duration_since(bucket.at).as_secs() < 20);
        }
        self.senders
            .entry(sender)
            .or_insert_with(|| Bucket::full(now))
            .take(now)
    }
}

impl Connection {
    /// The next own notice to send at `now`, with the number of its document: the oldest one
    /// waiting, if the own rate limit allows one more (FR-21.26). What it does not allow keeps
    /// waiting, so nothing is lost.
    fn next_due(&mut self, now: Instant) -> Option<(Outgoing, u32)> {
        if self.queue.is_empty() || !self.budget.take(now) {
            return None;
        }
        self.next_document = self.next_document.wrapping_add(1);
        self.queue.pop_front().map(|o| (o, self.next_document))
    }

    /// Queues an own notice. A message waits at most once: the notice of a stored message
    /// tells its state when it goes out, and a newer change of an unstored message replaces
    /// the one still waiting.
    fn enqueue(&mut self, outgoing: Outgoing) {
        if let Outgoing::Unstored { target, notice } = &outgoing {
            self.queue.retain(|queued| {
                !matches!(queued, Outgoing::Unstored { target: t, notice: n }
                    if t == target && n.message == notice.message)
            });
        }
        if !self.queue.contains(&outgoing) {
            self.queue.push_back(outgoing);
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(driver) = self.driver.take() {
            driver.abort();
        }
    }
}

/// Message changes of every connected server, and what was refused.
#[derive(Default)]
pub(crate) struct Changes {
    engine: OnceLock<WeakEngine>,
    servers: Mutex<HashMap<ServerId, Connection>>,
    /// Notices that were not carried out, per server; kept after the connection ended.
    refused: Mutex<HashMap<ServerId, u64>>,
}

impl Changes {
    pub(crate) fn bind(&self, engine: &Engine) {
        let _ = self.engine.set(engine.downgrade());
    }

    fn engine(&self) -> Option<Engine> {
        self.engine.get().and_then(WeakEngine::upgrade)
    }

    fn with<T>(&self, server_id: ServerId, f: impl FnOnce(&mut Connection) -> T) -> Option<T> {
        lock(&self.servers).get_mut(&server_id).map(f)
    }

    /// Counts a notice that was not carried out. Only that and the kind of reason is ever
    /// kept: no text, name, certificate or reference (FR-21.46).
    fn refuse(&self, server_id: ServerId, why: receive::Why) {
        tracing::debug!(reason = ?why, "a message change notice was ignored");
        *lock(&self.refused).entry(server_id).or_insert(0) += 1;
    }

    /// The connection to the server of `ctx` is synced: a fresh index, and the changes that
    /// waited for the connection go out once the other clients said hello.
    pub(crate) fn on_synced(&self, ctx: &SessionCtx, rt: &tokio::runtime::Handle) {
        let Some(engine) = self.engine() else {
            return;
        };
        // What the last connection could not send any more waits for this one.
        self.on_disconnect(ctx.server_id);
        let mut connection = Connection::new(Instant::now());
        connection.driver = Some(rt.spawn(send::drive(engine.downgrade(), ctx.clone())));
        lock(&self.servers).insert(ctx.server_id, connection);
    }

    /// The connection to `server_id` ended: its index is gone, and own changes that were not
    /// handed to the server yet are kept as pending changes (FR-21.33).
    pub(crate) fn on_disconnect(&self, server_id: ServerId) {
        let Some(mut connection) = lock(&self.servers).remove(&server_id) else {
            return;
        };
        let unsent = std::mem::take(&mut connection.queue);
        drop(connection);
        if let Some(engine) = self.engine() {
            engine.keep_unsent_changes(server_id, unsent, None);
        }
    }

    /// A session said hello: the own private changes that waited for that partner go out
    /// (FR-21.32), and an author whose changes another holder passed on is asked to confirm
    /// them (spec 21 FR-21.29).
    pub(crate) fn on_peer_known(&self, ctx: &SessionCtx, session: u32) {
        let Some(engine) = self.engine() else {
            return;
        };
        engine.resend_partner_changes(ctx, session);
        engine.history_ask_authors(ctx.server_id, Some(session));
    }

    pub(crate) fn on_user_removed(&self, server_id: ServerId, session: u32) {
        self.with(server_id, |c| {
            c.index.forget_session(session);
            c.assembler.forget(session);
            c.senders.remove(&SenderKey::Session(session));
        });
    }

    /// Remembers a message of the current connection that only this connection can vouch
    /// for: one written without a certificate, or one that was not stored.
    pub(crate) fn record(&self, server_id: ServerId, entry: Entry) {
        if entry.stored_id().is_some() && entry.message.message.sender_cert_hash.is_some() {
            return;
        }
        self.with(server_id, |c| c.index.record(entry));
    }

    /// A connection without a sender task, ready to send, for tests without a server.
    #[cfg(test)]
    pub(crate) fn open_for_test(&self, server_id: ServerId) {
        let mut connection = Connection::new(Instant::now());
        connection.flushed = true;
        lock(&self.servers).insert(server_id, connection);
    }

    /// The own notices that wait to be sent, for tests.
    #[cfg(test)]
    pub(crate) fn queued(&self, server_id: ServerId) -> Vec<Outgoing> {
        self.with(server_id, |c| c.queue.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Whether own notices are sent on the connection to `server_id` by now.
    pub(crate) fn is_ready(&self, server_id: ServerId) -> bool {
        self.with(server_id, |c| c.flushed).unwrap_or(false)
    }
}

impl Engine {
    /// How many change notices of other people were not carried out on `server_id` since
    /// the app started: forged, too late, too many, malformed (FR-21.18). For diagnostics
    /// and tests; refused notices are never shown.
    pub fn message_change_refusals(&self, server_id: ServerId) -> u64 {
        lock(&self.message_changes().refused)
            .get(&server_id)
            .copied()
            .unwrap_or(0)
    }
}

#[cfg(test)]
pub(crate) mod engine_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod limit_tests {
    use super::*;

    #[test]
    fn a_sender_gets_a_burst_of_ten_and_then_one_notice_per_two_seconds() {
        let start = Instant::now();
        let mut bucket = Bucket::full(start);
        let taken = (0..50).filter(|_| bucket.take(start)).count();
        assert_eq!(taken, 10);
        // 50 notices within 5 seconds: the burst and what 5 seconds refill.
        let mut bucket = Bucket::full(start);
        let taken = (0..50u64)
            .filter(|n| bucket.take(start + Duration::from_millis(n * 101)))
            .count();
        assert_eq!(taken, 12);
        assert!(!bucket.take(start + Duration::from_millis(5_000)));
        assert!(bucket.take(start + Duration::from_millis(7_000)));
        // A long pause fills the burst again, and not more.
        let later = start + Duration::from_secs(3_600);
        let taken = (0..50).filter(|_| bucket.take(later)).count();
        assert_eq!(taken, 10);
    }

    #[test]
    fn every_sender_has_its_own_limit() {
        let now = Instant::now();
        let mut connection = Connection::new(now);
        let flooder = || SenderKey::Cert("aa".into());
        let admitted = (0..30)
            .filter(|_| connection.admits(flooder(), now))
            .count();
        assert_eq!(admitted, 10);
        assert!(connection.admits(SenderKey::Cert("bb".into()), now));
        assert!(connection.admits(SenderKey::Session(4), now));
        assert!(!connection.admits(flooder(), now + Duration::from_secs(1)));
        assert!(connection.admits(flooder(), now + Duration::from_secs(3)));
    }
}
