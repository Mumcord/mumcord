//! The history sync state machine of one connection, both sides (FR-1.60, QA.48, QA.49).
//!
//! **Requesting** (one channel at a time, queued): ask everyone who holds the channel's
//! messages before the cutoff (`areq`; starting only after the user cleared the channel and
//! inside the automatic deletion window, see `sync_floor`; no 7-day start any more, spec 16
//! FR-16.14), collect summaries for
//! [`DISCOVER_MS`], ask the [`MAX_HOLDERS`] largest holders for their hash lists (`hreq`),
//! subtract what is already stored (±1 s, see [`super::hash`]), assign every missing hash to
//! exactly one holder (spread evenly) and fetch it (`get`). Received messages are checked
//! against the requested hashes, sanitized, deduplicated again (by hash, and by sender and
//! text within [`SKEW_MS`] for clients with skewed clocks) and inserted. The message times
//! of a holder whose clock (sent with its summary) is off are first corrected to the own
//! clock, for the comparison and for storing (see [`clock_offset`]). When a holder drops
//! out mid-transfer, the messages it still owed are fetched from another holder that has
//! them (after asking it for a fresh hash list).
//!
//! **Paging** (spec 16, FR-16.16): a holder answers with its newest [`MAX_MESSAGES`] messages
//! of the range. Where the page of a holder that has more ends is remembered per channel
//! (`cursors`), and "load earlier" asks for the range below it, so pages follow each other
//! without gaps whatever is already stored. A page that brought nothing new is followed by the
//! next one right away. Pages asked for by the user are paced to the holders' request budget.
//!
//! **Answering** (only while the "share history" setting is on): channel messages only,
//! never private chats, at most [`MAX_AGE_MS`] back (a client shares its last 7 days, spec
//! 16 FR-16.15), and only up to the moment the requester started receiving that channel live
//! as seen here (join or follow); requests reaching further are clamped.
//!
//! **Locked channels** (the channel or a parent restricts entering, issue #382): following
//! is not enough. Only requesters physically in the channel are answered, checked again for
//! every request and before sending messages; open answers end when the requester leaves.
//! An answerer that holds access tokens also asks for the password proof ([`super::proof`])
//! and answers only while its own Enter permission there is confirmed by a fresh
//! PermissionQuery. The own user asks for a locked channel's history only while inside it.
//!
//! Abuse limits: a per-person request budget, at most [`MAX_SERVES`] open answers, size
//! caps on everything, and data that does not answer an own open request is ignored.
//! Outgoing packets are paced below the server's plugin message rate limit and sent round
//! robin per receiver, so one long answer does not block the others.
//!
//! **Fast link** (spec 16, phase B): a holder that announced `hist2` and can be reached over a
//! peer-to-peer link is asked with protocol v2 on that link instead ([`fast`]): the same idea
//! with a reference list (`list`) and a fetch (`get`). Fast holders are asked one after
//! another before the slow ones, so every later holder is only asked for what is still
//! missing; a holder whose link does not come up in time is asked with v1 like the others.
//! Both paths end in [`Core::deliver`], so checking, sanitizing and deduplication exist once.
//!
//! Pure logic: time comes in as Unix milliseconds and packets go out through
//! [`Core::take_outgoing`], so all of it runs in unit tests without a server.

mod changes;
mod fast;
pub(crate) mod slow;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, MutexGuard};

use mumcord_store::{
    ChangeKind, ChatMessage, Conversation, EditOrigin, NewChatMessage, ServerId, Store, UnixMillis,
};

pub(crate) use self::fast::{FastAsk, FastReply};
use super::hash::{Content, content_hash, ref_key, text_key, variants};
use super::images::{self, ImageRef};
use super::proof::{self, NONCE_TTL_MS, Nonce};
use super::v2::wire::{ChangeRecord, ChangeWhat, MessageRef, RefKey};
use super::wire::{self, HASH_LEN, Hash, MAX_MESSAGES, Packet, WireMessage};
use crate::chat::{ChatMessageView, sanitize_message_html, transient_id};
use crate::maintenance::history_cutoff;
use crate::msgedit::receive::edited_body;
use crate::session::{ConversationRef, EngineEvent, HistorySyncEnd};

/// How far back this client answers (FR-1.60, spec 16 FR-16.15). Requests are not limited by
/// it: a history bot may share more.
pub const MAX_AGE_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// Messages with the same channel, sender and text stamped at most this far apart are the
/// same message: clients stamp messages with their own clocks, which may be off by seconds.
pub const SKEW_MS: i64 = 5000;
/// A holder's clock within this of the own one is left alone: the content hashes already
/// match copies stamped in neighbouring seconds.
const CLOCK_TOLERANCE_MS: i64 = 1000;
/// A holder's clock off by more than this is not used: no message that old is synced, so the
/// clock is broken rather than skewed.
const MAX_CLOCK_OFFSET_MS: i64 = MAX_AGE_MS;
/// How long summaries are collected after asking.
pub const DISCOVER_MS: i64 = 1500;
/// A holder that stops sending its hash list for this long is given up.
const LIST_TIMEOUT_MS: i64 = 15_000;
/// A holder that stops sending messages for this long is given up.
const FETCH_IDLE_MS: i64 = 30_000;
/// An answer whose hash list was not followed by `get` within this time is dropped.
const SERVE_TTL_MS: i64 = 60_000;
/// Most holders asked for one channel.
pub const MAX_HOLDERS: usize = 3;
/// Most answers prepared at the same time.
pub const MAX_SERVES: usize = 3;
/// Messages with a larger stored body (e.g. inline images) are not synced.
pub const MAX_BODY: usize = 8 * 1024;
/// Largest message stream of one answer.
pub const MAX_STREAM: usize = 256 * 1024;
/// Longest sender name kept (characters).
const MAX_NAME: usize = 128;
/// Own messages loaded to compare hashes against.
const MAX_KNOWN: u32 = 5000;
/// Requests per person: refill rate per second and burst.
const PEER_RATE: f64 = 0.2;
const PEER_BURST: f64 = 6.0;
/// A page costs every holder two requests (`areq`, `hreq`) of that budget.
const PAGE_RATE: f64 = PEER_RATE / 2.0;
const PAGE_BURST: f64 = PEER_BURST / 2.0;
/// Outgoing packets per second and burst, below murmur's default plugin message limit
/// (4 per second, burst 15).
const SEND_RATE: f64 = 3.0;
const SEND_BURST: f64 = 10.0;
/// A holder's changes list is asked at most this often per channel (FR-16.49).
const CHANGES_EVERY_MS: i64 = 10 * 60 * 1000;

/// A holder whose changes list is due.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChangesAsk {
    pub holder: u32,
    pub cert: String,
    /// The holder's display name, which a change it passes on second-hand is shown with.
    pub name: String,
    pub channel: u32,
    pub key: String,
}

/// How long a requester may fetch the images of an answer after it was sent or last used;
/// requesters space their fetches to the full-image rate limit, so many images take a while.
const GRANT_TTL_MS: i64 = 60 * 60 * 1000;
/// Most image bytes held for answers at the same time; further images stay inline.
const MAX_GRANT_BYTES: usize = 32 * 1024 * 1024;

/// What the state machine needs from the connection.
pub(crate) trait Env {
    fn server_id(&self) -> ServerId;
    fn store(&self) -> MutexGuard<'_, Store>;
    /// The "share history" setting. Never called while [`Env::store`] is held.
    fn sharing(&self) -> bool;
    fn own_cert(&self) -> Option<String>;
    /// Store key (channel path) of a channel.
    fn channel_key(&self, channel: u32) -> Option<String>;
    /// The "delete history after N days" setting. Never called while [`Env::store`] is held.
    fn history_max_age_days(&self) -> Option<u32>;
    /// Whether the channel or one of its parents restricts entering; unknown channels count as
    /// locked.
    fn channel_locked(&self, channel: u32) -> bool;
    /// The access tokens (channel passwords) this session sent to the server.
    fn own_tokens(&self) -> Vec<String>;
    /// Asks the server for the own permissions in `channel`; the answer comes back through
    /// [`Core::own_permissions`].
    fn query_own_permissions(&self, channel: u32);
    /// Whether `session` announced [`images::FEATURE`] (resolves image references).
    fn resolves_images(&self, session: u32) -> bool;
    /// The "Offer my full-size images" setting (FR-1.74). Never called while [`Env::store`] is
    /// held.
    fn offer_images(&self) -> bool;
    /// Whether `session` may be asked over the fast link: it announced `hist2` and
    /// peer-to-peer connections (spec 16 FR-16.7). Whether a link really comes up is decided
    /// when it is opened, by the connection setting and the consent.
    fn fast_capable(&self, session: u32) -> bool;
    /// Whether `session` is a history bot (its hello lists the `history` module): only a
    /// bot's read-back limit ends "load earlier" with its name (spec 16 section 5.1).
    fn history_bot(&self, session: u32) -> bool;
    /// Whether `session` announced the hello feature `react` (spec 27 FR-27.41): only those
    /// get reaction records (FR-27.55).
    fn reacts(&self, session: u32) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RequestError {
    /// The user neither is in nor follows the channel.
    NotLive,
    /// The channel is locked and the user only follows it.
    Locked,
}

/// A token bucket over Unix milliseconds.
struct Bucket {
    tokens: f64,
    at: UnixMillis,
    rate: f64,
    burst: f64,
}

impl Bucket {
    fn new(rate: f64, burst: f64, now: UnixMillis) -> Self {
        Self {
            tokens: burst,
            at: now,
            rate,
            burst,
        }
    }

    fn take(&mut self, now: UnixMillis) -> bool {
        let elapsed = now.saturating_sub(self.at).max(0) as f64 / 1000.0;
        self.tokens = (self.tokens + elapsed * self.rate).min(self.burst);
        self.at = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// Outgoing packets of both protocols (`mumcord.history` and `mumcord.history2`), one queue
/// per receiver list, served round robin under one pace.
#[derive(Default)]
struct Outbox {
    queues: VecDeque<(Vec<u32>, VecDeque<Outgoing>)>,
}

/// One packet and its plugin data id.
type Outgoing = (&'static str, Vec<u8>);

impl Outbox {
    fn push(&mut self, to: Vec<u32>, packet: &Packet) {
        self.push_data(to, wire::DATA_ID, wire::encode(packet));
    }

    fn push_data(&mut self, to: Vec<u32>, data_id: &'static str, data: Vec<u8>) {
        match self.queues.iter_mut().find(|(t, _)| *t == to) {
            Some((_, queue)) => queue.push_back((data_id, data)),
            None => self
                .queues
                .push_back((to, VecDeque::from([(data_id, data)]))),
        }
    }

    fn pop(&mut self) -> Option<(Vec<u32>, &'static str, Vec<u8>)> {
        let (to, mut queue) = self.queues.pop_front()?;
        let (data_id, data) = queue.pop_front()?;
        if !queue.is_empty() {
            self.queues.push_back((to.clone(), queue));
        }
        Some((to, data_id, data))
    }

    fn forget(&mut self, session: u32) {
        self.queues.retain(|(to, _)| to != &[session]);
    }
}

struct Peer {
    name: String,
    cert: Option<String>,
    /// The channel this person is physically in.
    inside: u32,
    /// Channels this person receives live (in it or following it) and since when.
    live: HashMap<u32, UnixMillis>,
    budget: Bucket,
    /// Requests over the fast link (FR-16.44).
    fast_budget: Bucket,
}

struct Pending {
    channel: u32,
    to: UnixMillis,
    /// Asked for with "load earlier" (not by joining or following).
    user: bool,
    /// The user was already told that it is running.
    announced: bool,
}

struct Job {
    channel: u32,
    key: String,
    from: UnixMillis,
    to: UnixMillis,
    user: bool,
    /// The days the automatic history deletion keeps, if `from` is where it starts.
    own_limit: Option<u32>,
    /// The holder asked first, named to the user while it runs.
    holder: Option<String>,
    /// That holder is asked over the fast link.
    fast: bool,
    added: u32,
    /// Everyone who answered the availability request, also with nothing to offer: their
    /// changes lists are due when the round ends (FR-16.49).
    answered: Vec<u32>,
    stage: Stage,
}

/// How far down the page a holder listed is here now.
enum Covered {
    /// All of it, and the holder has nothing older in the range.
    All,
    /// Down to this send time; older messages are still missing or were not listed.
    Down(UnixMillis),
    /// Not even its newest message.
    Nothing,
}

impl Job {
    /// The history bot whose read-back limit lies inside the range, so that it and not the
    /// own deletion window ends the list there; with several, the one reaching furthest back.
    fn bot_limit(&self) -> Option<String> {
        let Stage::Transfer { holders, .. } = &self.stage else {
            return None;
        };
        holders
            .iter()
            .filter(|h| !matches!(h.state, HolderState::Dropped { .. }))
            .filter_map(|h| h.fast.as_ref()?.bot_limit.as_ref())
            .filter(|(limit, _)| *limit > self.from)
            .min_by_key(|(limit, _)| *limit)
            .map(|(_, name)| name.clone())
    }

    /// How the job ended and, if its page is complete, where the next page ends.
    fn outcome(&self) -> (HistorySyncEnd, Option<UnixMillis>) {
        let exhausted = self.bot_limit().map_or_else(
            || exhausted(self.own_limit),
            |holder| HistorySyncEnd::HolderLimit { holder },
        );
        let Stage::Transfer {
            holders,
            known,
            orphans,
            ..
        } = &self.stage
        else {
            // Nobody offered anything in the range.
            return (exhausted, None);
        };
        let unfinished = if self.added == 0 {
            HistorySyncEnd::Failed
        } else {
            HistorySyncEnd::More
        };
        let mut answered = false;
        let mut owed = !orphans.is_empty();
        let mut next: Option<UnixMillis> = None;
        for holder in holders {
            if let HolderState::Dropped { orphans } = &holder.state {
                owed |= !orphans.is_empty();
                continue;
            }
            answered = true;
            match holder.covered(known) {
                Covered::All => {}
                Covered::Down(at) => next = next.max(Some(at)),
                Covered::Nothing => return (unfinished, None),
            }
        }
        if !answered || owed {
            return (unfinished, None);
        }
        match next {
            None => (exhausted, Some(self.from)),
            // Messages sharing the page's oldest millisecond are listed again; a page always
            // ends below the one before.
            Some(at) => (
                HistorySyncEnd::More,
                Some(at.saturating_add(1).min(self.to - 1)),
            ),
        }
    }
}

enum Stage {
    Discover {
        req: u32,
        until: UnixMillis,
        /// Session, message count and clock offset (see [`clock_offset`]) of each holder.
        offers: Vec<(u32, u32, i64)>,
    },
    Transfer {
        holders: Vec<Holder>,
        planned: bool,
        /// The messages already stored or received.
        known: Known,
        /// Hashes owed by holders that dropped out, waiting for another holder.
        orphans: HashSet<Hash>,
    },
}

/// What is already here, for deduplication.
#[derive(Default)]
struct Known {
    /// Hashes (all ±1 s variants) with the send time of their message.
    hashes: HashMap<Hash, UnixMillis>,
    /// Send times by [`text_key`], to match copies stamped up to [`SKEW_MS`] apart.
    texts: HashMap<Hash, Vec<UnixMillis>>,
    /// Send times by reference key, to match the reference list of a fast holder
    /// (spec 16 FR-16.25).
    refs: HashMap<RefKey, Vec<UnixMillis>>,
}

impl Known {
    fn add(&mut self, content: &Content<'_>) {
        for hash in variants(content) {
            self.hashes.insert(hash, content.sent_at);
        }
        self.add_text(text_key(content), content.sent_at);
        self.add_ref(ref_key(content), content.sent_at);
    }

    fn add_ref(&mut self, key: RefKey, sent_at: UnixMillis) {
        self.refs.entry(key).or_default().push(sent_at);
    }

    /// Whether the message `reference` points at is here (FR-16.25).
    fn has_ref(&self, reference: &MessageRef) -> bool {
        self.refs.get(&reference.k).is_some_and(|times| {
            times
                .iter()
                .any(|t| t.abs_diff(reference.ts) <= SKEW_MS.unsigned_abs())
        })
    }

    fn add_text(&mut self, key: Hash, sent_at: UnixMillis) {
        self.texts.entry(key).or_default().push(sent_at);
    }

    fn contains(&self, hash: &Hash, content: &Content<'_>) -> bool {
        self.hashes.contains_key(hash)
            || self.texts.get(&text_key(content)).is_some_and(|times| {
                times
                    .iter()
                    .any(|t| t.abs_diff(content.sent_at) <= SKEW_MS.unsigned_abs())
            })
    }
}

struct Holder {
    session: u32,
    req: u32,
    /// How far its clock is ahead of the own one (see [`clock_offset`]).
    offset: i64,
    deadline: UnixMillis,
    state: HolderState,
    /// Its latest complete hash list, to find a replacement for a holder that dropped out.
    list: Vec<Hash>,
    /// How many messages it offered for the whole range.
    count: u32,
    /// Its reference list, when it was asked over the fast link.
    fast: Option<FastList>,
}

/// The answer of a fast holder to `list`: its references (oldest first) and whether it has
/// older messages in the range.
struct FastList {
    refs: Vec<MessageRef>,
    more: bool,
    /// The read-back limit (own clock) and name of a history bot that reported one with
    /// `floor` (FR-16.27, FR-16.40).
    bot_limit: Option<(UnixMillis, String)>,
}

impl Holder {
    fn covered(&self, known: &Known) -> Covered {
        let mut floor = None;
        if let Some(fast) = &self.fast {
            for reference in fast.refs.iter().rev() {
                if !known.has_ref(reference) {
                    return floor.map_or(Covered::Nothing, Covered::Down);
                }
                floor = Some(reference.ts);
            }
            return match (fast.more, floor) {
                (false, _) => Covered::All,
                (true, Some(at)) => Covered::Down(at),
                (true, None) => Covered::Nothing,
            };
        }
        // Oldest first: walk down from the newest until a message is missing.
        for hash in self.list.iter().rev() {
            match known.hashes.get(hash) {
                Some(&at) => floor = Some(at),
                None => return floor.map_or(Covered::Nothing, Covered::Down),
            }
        }
        if usize::try_from(self.count).is_ok_and(|count| count <= MAX_MESSAGES) {
            Covered::All
        } else {
            floor.map_or(Covered::Nothing, Covered::Down)
        }
    }

    /// Gives up on this holder; what it still owed goes to another one.
    fn drop_out(&mut self) {
        let orphans = match std::mem::replace(
            &mut self.state,
            HolderState::Dropped {
                orphans: HashSet::new(),
            },
        ) {
            HolderState::Fetching { wanted, .. } => wanted,
            _ => HashSet::new(),
        };
        self.state = HolderState::Dropped { orphans };
    }
}

enum HolderState {
    /// Not asked yet: fast holders are asked one after another, the slow ones after them
    /// (spec 16 FR-16.17).
    Waiting {
        fast: bool,
    },
    /// Asked over the fast link; `wanted` are the references asked for with `get`.
    Fast {
        wanted: HashSet<MessageRef>,
    },
    Listing {
        hashes: Vec<Hash>,
        next: u16,
    },
    Listed {
        hashes: Vec<Hash>,
    },
    Fetching {
        wanted: HashSet<Hash>,
        stream: Vec<u8>,
        next: u16,
    },
    /// Delivered everything asked for (or had nothing to give).
    Done,
    /// Left, timed out, denied or sent garbage; `orphans` are the hashes it still owed.
    Dropped {
        orphans: HashSet<Hash>,
    },
}

/// What was asked from a holder and has not arrived yet: hashes on the slow path,
/// references on the fast link.
enum Wanted {
    Hashes(HashSet<Hash>),
    Refs(HashSet<MessageRef>),
}

impl Wanted {
    fn len(&self) -> usize {
        match self {
            Self::Hashes(wanted) => wanted.len(),
            Self::Refs(wanted) => wanted.len(),
        }
    }

    /// Takes a received message off the list; false when it was not asked for.
    fn remove(&mut self, hash: &Hash, reference: &MessageRef) -> bool {
        match self {
            Self::Hashes(wanted) => wanted.remove(hash),
            Self::Refs(wanted) => wanted.remove(reference),
        }
    }
}

/// An answer waiting for the requester's `get`.
struct Serve {
    requester: u32,
    req: u32,
    channel: u32,
    /// A locked channel: the requester must stay inside it.
    locked: bool,
    /// Answered after the password proof: the own Enter permission must still hold.
    proven: bool,
    created: UnixMillis,
    messages: Vec<Served>,
}

/// A stored message prepared for one requester.
struct Served {
    message: ChatMessage,
    hash: Hash,
    /// For requesters that resolve image references: the body with its images as references,
    /// and those images.
    referenced: Option<(String, Vec<SharedImage>)>,
}

/// An image of a served message, shared with the grants made for it.
type SharedImage = (ImageRef, Arc<Vec<u8>>);

/// An image a requester may fetch by hash because it was sent a message containing it
/// (FR-1.60g); the access rules of that answer are checked again on every fetch.
struct Grant {
    channel: u32,
    locked: bool,
    proven: bool,
    used: UnixMillis,
    bytes: Arc<Vec<u8>>,
}

/// Referenced images of synced messages to fetch from the holder that sent them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ImageFetch {
    pub holder: u32,
    pub channel: u32,
    pub key: String,
    pub refs: Vec<ImageRef>,
}

/// A `hreq` for a locked channel waiting for the requester's password proof.
struct Challenge {
    requester: u32,
    req: u32,
    channel: u32,
    from: UnixMillis,
    to: UnixMillis,
    nonce: Nonce,
    created: UnixMillis,
}

pub(crate) struct Core {
    own: u32,
    peers: HashMap<u32, Peer>,
    next_req: u32,
    pending: VecDeque<Pending>,
    job: Option<Job>,
    serves: Vec<Serve>,
    challenges: Vec<Challenge>,
    /// The own Enter permission per channel as last answered by the server, and when.
    permissions: HashMap<u32, (UnixMillis, bool)>,
    outbox: Outbox,
    pacing: Bucket,
    events: Vec<EngineEvent>,
    /// Images requesters may fetch, by requester and image hash.
    grants: HashMap<(u32, [u8; 32]), Grant>,
    image_fetches: Vec<ImageFetch>,
    /// Where the next "load earlier" page of a channel ends, while it is received live.
    cursors: HashMap<u32, UnixMillis>,
    /// Channels whose last sync found nothing older, with the history bot whose read-back
    /// limit ended it, if one did; a new person may hold more.
    exhausted: HashMap<u32, Option<String>>,
    /// Paces pages to the request budget the holders grant.
    pages: Bucket,
    /// How far back this client answers.
    max_age: i64,
    /// Holders to ask over the fast link, for the driver.
    fast_asks: Vec<FastAsk>,
    /// What this client serves over the fast link.
    fast: fast::Serving,
    /// Holders whose changes list is due after a sync round.
    changes_due: Vec<ChangesAsk>,
    /// Edited copies a holder sent of messages held here, for the one function that applies
    /// changes (FR-16.28, spec 21 FR-21.19).
    held_edits: Vec<(ChangesAsk, ChangeRecord)>,
    /// When the changes of a holder (certificate) and channel were last asked.
    changes_asked: HashMap<(String, u32), UnixMillis>,
    /// Requests and answers on the slow carrier of v2.
    slow: slow::Slow,
}

impl Core {
    pub(crate) fn new(own: u32, now: UnixMillis) -> Self {
        Self {
            own,
            peers: HashMap::new(),
            next_req: 1,
            pending: VecDeque::new(),
            job: None,
            serves: Vec::new(),
            challenges: Vec::new(),
            permissions: HashMap::new(),
            outbox: Outbox::default(),
            pacing: Bucket::new(SEND_RATE, SEND_BURST, now),
            events: Vec::new(),
            grants: HashMap::new(),
            image_fetches: Vec::new(),
            cursors: HashMap::new(),
            exhausted: HashMap::new(),
            pages: Bucket::new(PAGE_RATE, PAGE_BURST, now),
            max_age: MAX_AGE_MS,
            fast_asks: Vec::new(),
            fast: fast::Serving::default(),
            changes_due: Vec::new(),
            held_edits: Vec::new(),
            changes_asked: HashMap::new(),
            slow: slow::Slow::default(),
        }
    }

    /// Answers like a history bot without a read-back limit, which Mumcord itself never is.
    #[cfg(test)]
    pub(crate) fn share_everything(&mut self) {
        self.max_age = i64::MAX;
    }

    /// Answers like a history bot whose read-back limit is `max_age` milliseconds.
    #[cfg(test)]
    pub(crate) fn share_back(&mut self, max_age: i64) {
        self.max_age = max_age;
    }

    /// A person's current state: `inside` is the channel they are in, `listening` the ones
    /// they follow. For the own user, every channel that starts arriving live queues a sync up
    /// to that moment (QA.49); a locked one only once the user is inside it (issue #382).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn user_seen(
        &mut self,
        env: &impl Env,
        session: u32,
        name: &str,
        cert: Option<&str>,
        inside: u32,
        listening: impl IntoIterator<Item = u32>,
        now: UnixMillis,
    ) {
        let appeared = session != self.own && !self.peers.contains_key(&session);
        let peer = self.peers.entry(session).or_insert_with(|| Peer {
            name: String::new(),
            cert: None,
            inside,
            live: HashMap::new(),
            budget: Bucket::new(PEER_RATE, PEER_BURST, now),
            fast_budget: Bucket::new(fast::RATE, fast::BURST, now),
        });
        name.clone_into(&mut peer.name);
        peer.cert = cert.map(str::to_owned);
        let entered = peer.inside != inside;
        peer.inside = inside;
        let channels: HashSet<u32> = std::iter::once(inside).chain(listening).collect();
        peer.live.retain(|c, _| channels.contains(c));
        let mut added: Vec<u32> = channels
            .into_iter()
            .filter(|c| !peer.live.contains_key(c))
            .collect();
        added.sort_unstable();
        for &channel in &added {
            peer.live.insert(channel, now);
        }
        // Answers for a locked channel end as soon as the requester is no longer inside it.
        self.serves
            .retain(|s| s.requester != session || !s.locked || s.channel == inside);
        self.challenges
            .retain(|c| c.requester != session || c.channel == inside);
        self.fast.moved(session, inside);
        if appeared {
            // Someone new may hold older messages: "load earlier" is offered again and starts
            // from the top, because the newcomer's messages may lie anywhere.
            let mut channels: Vec<u32> = self.exhausted.drain().map(|(c, _)| c).collect();
            channels.sort_unstable();
            for channel in channels {
                self.cursors.remove(&channel);
                self.events.push(EngineEvent::HistorySyncStatus {
                    channel_id: channel,
                    running: false,
                    added: 0,
                    holder: None,
                    fast: false,
                    end: Some(HistorySyncEnd::More),
                });
            }
        }
        if session == self.own {
            let live = &self.peers[&session].live;
            self.cursors.retain(|channel, _| live.contains_key(channel));
            self.exhausted
                .retain(|channel, _| live.contains_key(channel));
            // Entering a locked channel that was only followed so far reaches back to the
            // follow, like any other live channel.
            let since = self.peers[&session].live.get(&inside).copied();
            if entered
                && !added.contains(&inside)
                && env.channel_locked(inside)
                && let Some(since) = since
            {
                self.queue(inside, since, false);
            }
            for channel in added {
                if channel == inside || !env.channel_locked(channel) {
                    self.queue(channel, now, false);
                }
            }
        }
    }

    /// The server's answer to a PermissionQuery for the own user in `channel`.
    pub(crate) fn own_permissions(&mut self, channel: u32, enter: bool, now: UnixMillis) {
        self.permissions.insert(channel, (now, enter));
    }

    pub(crate) fn user_left(&mut self, session: u32) {
        self.peers.remove(&session);
        self.serves.retain(|s| s.requester != session);
        self.challenges.retain(|c| c.requester != session);
        self.fast.left(session);
        self.slow.left(session);
        self.grants
            .retain(|(requester, _), _| *requester != session);
        self.outbox.forget(session);
        if let Some(Job {
            stage: Stage::Transfer { holders, .. },
            ..
        }) = self.job.as_mut()
        {
            for holder in holders.iter_mut().filter(|h| h.session == session) {
                holder.drop_out();
            }
        }
    }

    /// "Load earlier messages": the next page of the channel, ending at `before` or, without
    /// it, where the page before ended (first at the channel's cutoff).
    pub(crate) fn request(
        &mut self,
        env: &impl Env,
        channel: u32,
        before: Option<UnixMillis>,
        _now: UnixMillis,
    ) -> Result<(), RequestError> {
        self.may_read(env, channel)?;
        let since = self
            .peers
            .get(&self.own)
            .and_then(|own| own.live.get(&channel).copied())
            .ok_or(RequestError::NotLive)?;
        let to = before.or_else(|| self.cursors.get(&channel).copied());
        self.queue(channel, to.map_or(since, |to| to.min(since)), true);
        Ok(())
    }

    fn queue(&mut self, channel: u32, to: UnixMillis, user: bool) {
        let busy = self.job.as_ref().is_some_and(|j| j.channel == channel)
            || self.pending.iter().any(|p| p.channel == channel);
        if !busy {
            self.pending.push_back(Pending {
                channel,
                to,
                user,
                announced: false,
            });
        }
    }

    fn status(&mut self, channel: u32, added: u32, holder: Option<String>, fast: bool) {
        self.events.push(EngineEvent::HistorySyncStatus {
            channel_id: channel,
            running: true,
            added,
            holder,
            fast,
            end: None,
        });
    }

    fn ended(&mut self, channel: u32, added: u32, end: HistorySyncEnd) {
        match &end {
            HistorySyncEnd::Exhausted => {
                self.exhausted.insert(channel, None);
            }
            HistorySyncEnd::HolderLimit { holder } => {
                self.exhausted.insert(channel, Some(holder.clone()));
            }
            _ => {}
        }
        self.events.push(EngineEvent::HistorySyncStatus {
            channel_id: channel,
            running: false,
            added,
            holder: None,
            fast: false,
            end: Some(end),
        });
    }

    fn take_req(&mut self) -> u32 {
        let req = self.next_req;
        self.next_req = self.next_req.wrapping_add(1).max(1);
        req
    }

    /// Referenced images of received messages that still have to be fetched.
    pub(crate) fn take_image_fetches(&mut self) -> Vec<ImageFetch> {
        std::mem::take(&mut self.image_fetches)
    }

    /// The bytes of an image `requester` asks for by hash, if it was sent a message containing
    /// it and may still read that message (FR-1.60g). Everything else gets `None`, so a hash
    /// alone gives no access and the reasons look the same to the requester.
    pub(crate) fn image_for(
        &mut self,
        env: &impl Env,
        requester: u32,
        hash: &[u8; 32],
        now: UnixMillis,
    ) -> Option<Arc<Vec<u8>>> {
        let grant = self.grants.get(&(requester, *hash))?;
        if now.saturating_sub(grant.used) >= GRANT_TTL_MS {
            return None;
        }
        let inside = !(grant.locked || env.channel_locked(grant.channel))
            || self
                .peers
                .get(&requester)
                .is_some_and(|p| p.inside == grant.channel);
        let entering = !grant.proven
            || self
                .permissions
                .get(&grant.channel)
                .is_some_and(|&(_, enter)| enter);
        if !inside || !entering || !env.sharing() || !env.offer_images() {
            return None;
        }
        let grant = self.grants.get_mut(&(requester, *hash))?;
        grant.used = now;
        Some(grant.bytes.clone())
    }

    /// Image bytes held for open answers and grants (counted once per holder of a copy).
    fn held_image_bytes(&self) -> usize {
        let granted: usize = self.grants.values().map(|g| g.bytes.len()).sum();
        let prepared: usize = self
            .serves
            .iter()
            .flat_map(|s| &s.messages)
            .flat_map(|m| m.referenced.iter().flat_map(|(_, images)| images))
            .map(|(_, bytes)| bytes.len())
            .sum();
        granted + prepared
    }

    pub(crate) fn take_events(&mut self) -> Vec<EngineEvent> {
        std::mem::take(&mut self.events)
    }

    /// Packets that may be sent now, as `(receivers, data)`.
    pub(crate) fn take_outgoing(
        &mut self,
        now: UnixMillis,
    ) -> Vec<(Vec<u32>, &'static str, Vec<u8>)> {
        let mut out = Vec::new();
        while !self.outbox.queues.is_empty() && self.pacing.take(now) {
            out.extend(self.outbox.pop());
        }
        out
    }

    /// Edited copies of held messages that arrived since the last call; the caller applies
    /// them outside the sync state.
    pub(crate) fn take_held_edits(&mut self) -> Vec<(ChangesAsk, ChangeRecord)> {
        std::mem::take(&mut self.held_edits)
    }

    /// Asks the author of messages whose change a holder passed on second-hand for its own
    /// changes list, so its client confirms or settles them (spec 21 FR-21.29).
    pub(crate) fn ask_changes(&mut self, ask: ChangesAsk) {
        if !self.changes_due.contains(&ask) {
            self.changes_due.push(ask);
        }
    }

    /// Holders to ask for their changes list now: each holder and channel at most once per
    /// 10 minutes (FR-16.49).
    pub(crate) fn take_changes_asks(&mut self, now: UnixMillis) -> Vec<ChangesAsk> {
        let mut asks = Vec::new();
        for ask in std::mem::take(&mut self.changes_due) {
            let key = (ask.cert.clone(), ask.channel);
            if self
                .changes_asked
                .get(&key)
                .is_some_and(|at| now.saturating_sub(*at) < CHANGES_EVERY_MS)
            {
                continue;
            }
            self.changes_asked.insert(key, now);
            asks.push(ask);
        }
        asks
    }

    /// Timeouts and the next queued channel.
    pub(crate) fn tick(&mut self, env: &impl Env, now: UnixMillis) {
        self.serves
            .retain(|s| now.saturating_sub(s.created) < SERVE_TTL_MS);
        self.fast.expire(now);
        self.slow.expire(now);
        self.grants
            .retain(|_, g| now.saturating_sub(g.used) < GRANT_TTL_MS);
        let (expired, open): (Vec<_>, Vec<_>) = std::mem::take(&mut self.challenges)
            .into_iter()
            .partition(|c| now.saturating_sub(c.created) > NONCE_TTL_MS);
        self.challenges = open;
        for challenge in expired {
            self.outbox.push(
                vec![challenge.requester],
                &Packet::Deny { req: challenge.req },
            );
        }
        if self.job.is_none() {
            self.start_next(env, now);
        }
        let discover_due = match self.job.as_mut().map(|j| &mut j.stage) {
            None => return,
            Some(Stage::Discover { until, .. }) => Some(now >= *until),
            Some(Stage::Transfer { holders, .. }) => {
                for holder in holders.iter_mut().filter(|h| now >= h.deadline) {
                    // Listed holders wait for the others; nothing more is expected from them.
                    if matches!(
                        holder.state,
                        HolderState::Listing { .. }
                            | HolderState::Fetching { .. }
                            | HolderState::Fast { .. }
                    ) {
                        holder.drop_out();
                    }
                }
                None
            }
        };
        match discover_due {
            Some(true) => self.ask_holders(env, now),
            Some(false) => {}
            None => self.advance(now),
        }
    }

    fn start_next(&mut self, env: &impl Env, now: UnixMillis) {
        while let Some(mut pending) = self.pending.pop_front() {
            let Some(key) = env.channel_key(pending.channel) else {
                continue;
            };
            let (from, own_limit) = sync_floor(env, &key, now);
            if from >= pending.to {
                // Nothing to ask for (e.g. cleared since, or a bot's limit reached before):
                // "load earlier" still gets its answer.
                let end = match self.exhausted.get(&pending.channel) {
                    Some(Some(holder)) => HistorySyncEnd::HolderLimit {
                        holder: holder.clone(),
                    },
                    _ => exhausted(own_limit),
                };
                self.ended(pending.channel, 0, end);
                continue;
            }
            if !pending.announced {
                pending.announced = true;
                self.status(pending.channel, 0, None, false);
            }
            // Holders stay silent once a person's request budget is used up, which would look
            // like "nothing older": pages the user clicks through wait for it instead. Joining
            // and following are never held back.
            if !self.pages.take(now) && pending.user {
                self.pending.push_front(pending);
                return;
            }
            let req = self.take_req();
            let others: Vec<u32> = self
                .peers
                .keys()
                .copied()
                .filter(|&s| s != self.own)
                .collect();
            self.job = Some(Job {
                channel: pending.channel,
                key,
                from,
                to: pending.to,
                user: pending.user,
                own_limit,
                holder: None,
                fast: false,
                added: 0,
                answered: Vec::new(),
                stage: Stage::Discover {
                    req,
                    until: now + DISCOVER_MS,
                    offers: Vec::new(),
                },
            });
            if others.is_empty() {
                self.finish();
                continue;
            }
            tracing::debug!(
                receivers = others.len(),
                "history sync: asking for summaries"
            );
            self.outbox.push(
                others,
                &Packet::AvailabilityRequest {
                    req,
                    channel: pending.channel,
                    from,
                    to: pending.to,
                },
            );
            return;
        }
    }

    fn finish(&mut self) {
        let Some(job) = self.job.take() else {
            return;
        };
        let (end, next) = job.outcome();
        tracing::info!(added = job.added, ?end, "history sync: page done");
        // The holders of this round are asked what changed since (FR-16.49), also when the
        // round found nothing missing.
        let mut asked = job.answered.clone();
        if let Stage::Transfer { holders, .. } = &job.stage {
            asked.extend(holders.iter().map(|h| h.session));
        }
        asked.sort_unstable();
        asked.dedup();
        for holder in asked {
            if let Some(peer) = self.peers.get(&holder)
                && let Some(cert) = peer.cert.clone()
            {
                self.changes_due.push(ChangesAsk {
                    holder,
                    cert,
                    name: peer.name.clone(),
                    channel: job.channel,
                    key: job.key.clone(),
                });
            }
        }
        if let Some(next) = next {
            self.cursors.insert(job.channel, next);
            if job.user && job.added == 0 && end == HistorySyncEnd::More {
                // Everything on this page was here already: the user asked for earlier
                // messages, so go on with the page below.
                self.pending.push_front(Pending {
                    channel: job.channel,
                    to: next,
                    user: true,
                    announced: true,
                });
                return;
            }
        }
        self.ended(job.channel, job.added, end);
    }

    /// After the discovery window: ask the largest holders for their hash lists.
    fn ask_holders(&mut self, env: &impl Env, now: UnixMillis) {
        let Some(Job {
            channel,
            key,
            from,
            to,
            stage: Stage::Discover { offers, .. },
            ..
        }) = self.job.as_mut()
        else {
            return;
        };
        let mut offers = std::mem::take(offers);
        let (channel, key, from, to) = (*channel, key.clone(), *from, *to);
        offers.sort_by_key(|&(session, count, _)| (std::cmp::Reverse(count), session));
        offers.truncate(MAX_HOLDERS);
        if offers.is_empty() {
            self.finish();
            return;
        }
        // Corrected times of a skewed holder may fall outside the requested range.
        let spread = offers
            .iter()
            .map(|&(_, _, offset)| offset.abs())
            .max()
            .unwrap_or(0);
        // Fast holders first: what they deliver is not asked from the slow ones (FR-16.17).
        let mut offers: Vec<(u32, u32, i64, bool)> = offers
            .into_iter()
            .map(|(session, count, offset)| (session, count, offset, env.fast_capable(session)))
            .collect();
        offers.sort_by_key(|&(_, _, _, fast)| !fast);
        let known = known_messages(env, &key, from, to, spread);
        let first = offers.first().map(|&(session, _, _, fast)| (session, fast));
        let name = first
            .and_then(|(session, _)| self.peers.get(&session))
            .map(|p| p.name.clone());
        let fast = first.is_some_and(|(_, fast)| fast);
        let holders = offers
            .into_iter()
            .map(|(session, count, offset, fast)| Holder {
                session,
                req: 0,
                offset,
                deadline: now,
                state: HolderState::Waiting { fast },
                list: Vec::new(),
                count,
                fast: None,
            })
            .collect();
        self.status(channel, 0, name.clone(), fast);
        if let Some(job) = self.job.as_mut() {
            job.holder = name;
            job.fast = fast;
            job.stage = Stage::Transfer {
                holders,
                planned: false,
                known,
                orphans: HashSet::new(),
            };
        }
        self.advance(now);
    }

    /// Asks the next waiting holder: one fast holder at a time, then all slow ones at once.
    fn ask_waiting(&mut self, now: UnixMillis) {
        let needed = match self.job.as_ref().map(|j| &j.stage) {
            Some(Stage::Transfer { holders, .. }) => {
                let waiting = |fast| {
                    holders
                        .iter()
                        .filter(
                            |h| matches!(h.state, HolderState::Waiting { fast: f } if f == fast),
                        )
                        .count()
                };
                if holders
                    .iter()
                    .any(|h| matches!(h.state, HolderState::Fast { .. }))
                {
                    0
                } else {
                    waiting(true).min(1).max(waiting(false))
                }
            }
            _ => 0,
        };
        let mut reqs = (0..needed)
            .map(|_| self.take_req())
            .collect::<Vec<_>>()
            .into_iter();
        let Some(Job {
            channel,
            from,
            to,
            user,
            holder: named,
            fast: named_fast,
            added,
            stage: Stage::Transfer { holders, .. },
            ..
        }) = self.job.as_mut()
        else {
            return;
        };
        if needed == 0 {
            return;
        }
        if let Some(holder) = holders
            .iter_mut()
            .find(|h| matches!(h.state, HolderState::Waiting { fast: true }))
        {
            holder.req = reqs.next().unwrap_or_default();
            holder.deadline = now + fast::IDLE_MS;
            holder.state = HolderState::Fast {
                wanted: HashSet::new(),
            };
            self.fast_asks.push(FastAsk {
                holder: holder.session,
                req: holder.req,
                channel: *channel,
                from: *from,
                to: *to,
                user: *user,
            });
            return;
        }
        let mut first = None;
        for holder in holders
            .iter_mut()
            .filter(|h| matches!(h.state, HolderState::Waiting { fast: false }))
        {
            holder.req = reqs.next().unwrap_or_default();
            holder.deadline = now + LIST_TIMEOUT_MS;
            holder.fast = None;
            holder.state = HolderState::Listing {
                hashes: Vec::new(),
                next: 0,
            };
            first.get_or_insert(holder.session);
            self.outbox.push(
                vec![holder.session],
                &Packet::HashRequest {
                    req: holder.req,
                    channel: *channel,
                    from: *from,
                    to: *to,
                },
            );
        }
        // The user was told about a fast holder: the rest of the page comes the slow way.
        if let Some(session) = first
            && *named_fast
        {
            *named_fast = false;
            *named = self.peers.get(&session).map(|p| p.name.clone());
            let (channel, added, named) = (*channel, *added, named.clone());
            self.status(channel, added, named, false);
        }
    }

    /// Plans the fetch once every hash list is in, hands what dropped-out holders owed to
    /// another holder, and ends the job when all are done.
    fn advance(&mut self, now: UnixMillis) {
        self.ask_waiting(now);
        let mut fetches = Vec::new();
        let mut relist = None;
        let done = match self.job.as_mut().map(|j| &mut j.stage) {
            Some(Stage::Transfer {
                holders,
                planned,
                known,
                orphans,
            }) => {
                if !*planned
                    && holders.iter().all(|h| {
                        !matches!(
                            h.state,
                            HolderState::Listing { .. }
                                | HolderState::Waiting { .. }
                                | HolderState::Fast { .. }
                        )
                    })
                {
                    *planned = true;
                    fetches = plan_fetch(holders, &known.hashes, now);
                }
                if *planned {
                    fetches.extend(reassign(holders, orphans, now));
                    relist = replacement(holders, orphans);
                }
                *planned
                    && relist.is_none()
                    && holders
                        .iter()
                        .all(|h| matches!(h.state, HolderState::Done | HolderState::Dropped { .. }))
            }
            _ => false,
        };
        for (holder, packet) in fetches {
            self.outbox.push(vec![holder], &packet);
        }
        if let Some(at) = relist {
            self.relist(at, now);
        }
        if done {
            self.finish();
        }
    }

    /// Asks the holder at `at` for a fresh hash list, to fetch the orphans it has.
    fn relist(&mut self, at: usize, now: UnixMillis) {
        let req = self.take_req();
        let Some(Job {
            channel,
            from,
            to,
            stage: Stage::Transfer { holders, .. },
            ..
        }) = self.job.as_mut()
        else {
            return;
        };
        let holder = &mut holders[at];
        tracing::debug!("history sync: asking another holder for what a dropped one owed");
        holder.req = req;
        holder.deadline = now + LIST_TIMEOUT_MS;
        holder.state = HolderState::Listing {
            hashes: Vec::new(),
            next: 0,
        };
        let packet = Packet::HashRequest {
            req,
            channel: *channel,
            from: *from,
            to: *to,
        };
        let session = holder.session;
        self.outbox.push(vec![session], &packet);
    }

    /// A packet from another person.
    pub(crate) fn on_packet(&mut self, env: &impl Env, sender: u32, data: &[u8], now: UnixMillis) {
        if sender == self.own || !self.peers.contains_key(&sender) {
            return;
        }
        let packet = match wire::decode(data) {
            Ok(packet) => packet,
            Err(e) => {
                tracing::debug!(error = %e, "ignoring a history sync packet");
                return;
            }
        };
        match packet {
            Packet::AvailabilityRequest {
                req,
                channel,
                from,
                to,
            } => self.answer_summary(env, sender, req, channel, from, to, now),
            Packet::HashRequest {
                req,
                channel,
                from,
                to,
            } => self.answer_hashes(env, sender, req, channel, from, to, now),
            Packet::Fetch { req, wanted } => self.answer_fetch(env, sender, req, &wanted, now),
            Packet::Proof { req, macs } => self.answer_proof(env, sender, req, &macs, now),
            Packet::Challenge {
                req,
                channel,
                nonce,
            } => self.prove(env, sender, req, channel, &nonce, now),
            Packet::Availability {
                req,
                channel,
                count,
                now: holder_now,
                ..
            } => {
                if let Some(Job {
                    channel: c,
                    stage: Stage::Discover { req: r, offers, .. },
                    answered,
                    ..
                }) = self.job.as_mut()
                    && *r == req
                    && *c == channel
                {
                    if !answered.contains(&sender) {
                        answered.push(sender);
                    }
                    if count > 0 && !offers.iter().any(|&(s, _, _)| s == sender) {
                        offers.push((sender, count, clock_offset(holder_now, now)));
                    }
                }
            }
            Packet::Hashes {
                req,
                index,
                last,
                hashes,
            } => {
                if let Some(holder) = self.holder(sender, req) {
                    receive_hashes(holder, index, last, hashes, now);
                }
                self.advance(now);
            }
            Packet::Part {
                req,
                index,
                last,
                data,
            } => {
                let complete = self
                    .holder(sender, req)
                    .and_then(|holder| receive_part(holder, index, last, data, now));
                if let Some((wanted, stream)) = complete {
                    match wire::decode_messages(&stream) {
                        Ok(messages) => {
                            self.deliver(env, sender, Wanted::Hashes(wanted), messages);
                        }
                        Err(e) => {
                            tracing::debug!(error = %e, "history sync: unreadable message stream");
                        }
                    }
                }
                self.advance(now);
            }
            Packet::Deny { req } => {
                if let Some(holder) = self.holder(sender, req) {
                    holder.drop_out();
                }
                self.advance(now);
            }
        }
    }

    /// A holder asks for the password proof of the own `hreq`. Proofs go only to holders inside
    /// the channel, so nobody outside it can collect them to guess the password offline.
    fn prove(
        &mut self,
        env: &impl Env,
        sender: u32,
        req: u32,
        channel: u32,
        nonce: &Nonce,
        now: UnixMillis,
    ) {
        let holder_cert = self
            .peers
            .get(&sender)
            .filter(|p| p.inside == channel)
            .and_then(|p| p.cert.clone());
        let tokens = env.own_tokens();
        let own_cert = env.own_cert();
        let job_channel = self.job.as_ref().map(|j| j.channel);
        let Some(holder) = self.holder(sender, req) else {
            return;
        };
        if !matches!(holder.state, HolderState::Listing { .. }) {
            return;
        }
        let macs = match (holder_cert, own_cert) {
            (Some(holder_cert), Some(own_cert))
                if job_channel == Some(channel) && !tokens.is_empty() =>
            {
                proof::prove(&tokens, nonce, channel, &own_cert, &holder_cert)
            }
            _ => {
                // No proof to give: do not wait for this holder.
                holder.drop_out();
                self.advance(now);
                return;
            }
        };
        self.outbox.push(vec![sender], &Packet::Proof { req, macs });
    }

    /// The open transfer of `req` with `sender`, if any.
    fn holder(&mut self, sender: u32, req: u32) -> Option<&mut Holder> {
        match self.job.as_mut() {
            Some(Job {
                stage: Stage::Transfer { holders, .. },
                ..
            }) => holders
                .iter_mut()
                .find(|h| h.session == sender && h.req == req),
            _ => None,
        }
    }

    /// Checks, sanitizes, deduplicates and stores the messages of one holder, of either
    /// protocol. Returns what was asked for and did not arrive.
    fn deliver(
        &mut self,
        env: &impl Env,
        sender: u32,
        mut wanted: Wanted,
        messages: Vec<WireMessage>,
    ) -> Wanted {
        let holder_name = self
            .peers
            .get(&sender)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let holder_cert = self.peers.get(&sender).and_then(|p| p.cert.clone());
        let own_cert = env.own_cert();
        let mut held_edits = Vec::new();
        let Some(job) = self.job.as_mut() else {
            return wanted;
        };
        // The user may have cleared the channel while this sync was running.
        let from = cleared_floor(env, &job.key).map_or(job.from, |f| f.max(job.from));
        let Stage::Transfer { known, holders, .. } = &mut job.stage else {
            return wanted;
        };
        // The same for both protocols: the offset comes from the holder's `avail`.
        let offset = holders
            .iter()
            .find(|h| h.session == sender)
            .map_or(0, |h| h.offset);
        // Deleted messages never come back through sync, on either protocol (FR-16.51).
        let tombstones = env
            .store()
            .tombstones_between(env.server_id(), &job.key, job.from, job.to)
            .unwrap_or_else(|e| {
                tracing::warn!(error = %e, "history sync: reading deletion markers failed");
                Vec::new()
            });
        // With whether the holder had the message from someone else (FR-16.52).
        let mut accepted: Vec<(Hash, NewChatMessage, Option<EditOrigin>, bool)> = Vec::new();
        let mut fetch: Vec<ImageRef> = Vec::new();
        // Text keys of this batch join `known` only afterwards: one holder's repeated
        // message ("ok", "ok") is two messages, while another source's copy is a duplicate.
        let mut texts = Vec::new();
        // What the holder saw live, by text key and its own clock. A copy it had from someone
        // else next to one of these is its own message synced back to it (as a sync that
        // missed a duplicate could do), not a repeat.
        let live: Vec<(Hash, UnixMillis)> = if messages.iter().any(|m| m.second_hand) {
            messages
                .iter()
                .filter(|m| !m.second_hand)
                .map(|m| {
                    let body = sanitize_message_html(&m.b);
                    let content = Content {
                        channel: &job.key,
                        sender_name: &m.n,
                        sender_cert_hash: m.h.as_deref(),
                        sent_at: m.ts,
                        body: &body,
                    };
                    (text_key(&content), m.ts)
                })
                .collect()
        } else {
            Vec::new()
        };
        for m in messages.into_iter().take(wanted.len()) {
            let content = Content {
                channel: &job.key,
                sender_name: &m.n,
                sender_cert_hash: m.h.as_deref(),
                sent_at: m.ts,
                body: &m.b,
            };
            let refs = images::references(&m.b);
            // A body with image references carries the hash of the holder's inline body.
            let carried = m.k.as_deref().and_then(parse_hash);
            let hash = match (refs.is_empty(), carried, &wanted) {
                (true, _, _) | (false, None, Wanted::Refs(_)) => content_hash(&content),
                (false, Some(hash), _) => hash,
                (false, None, Wanted::Hashes(_)) => continue,
            };
            let reference = MessageRef {
                k: ref_key(&content),
                ts: m.ts,
            };
            // Only what was asked for, each at most once; and nothing already here.
            if !wanted.remove(&hash, &reference) {
                continue;
            }
            known.add_ref(reference.k, reference.ts);
            // Also guards against holders that ignore the requested range. What is refused
            // still counts as dealt with, so paging moves past it.
            if m.ts < from
                || m.ts >= job.to
                || m.b.len() > MAX_BODY
                || m.h.as_deref().is_some_and(|h| !is_cert_hash(h))
            {
                known.hashes.insert(hash, m.ts.clamp(job.from, job.to - 1));
                continue;
            }
            if tombstones
                .iter()
                .any(|(k, at)| *k == reference.k && (at - (m.ts - offset)).abs() <= SKEW_MS)
            {
                // Dealt with too: paging moves past a deleted message.
                known.hashes.insert(hash, m.ts.clamp(job.from, job.to - 1));
                continue;
            }
            // The holder's hashes use its clock; what is here uses the own one.
            let sent_at = m.ts - offset;
            // A holder whose clock runs ahead must not bring back what was cleared.
            if sent_at < from {
                known.hashes.insert(hash, m.ts.clamp(job.from, job.to - 1));
                continue;
            }
            let content = Content { sent_at, ..content };
            // An edited copy names the original it was edited from (FR-16.28): a deleted
            // original stays deleted, and one held here is changed instead of stored twice.
            let original = m.edited.map_or(reference.k, |e| e.k);
            if m.edited.is_some()
                && tombstones
                    .iter()
                    .any(|(k, at)| *k == original && (at - sent_at).abs() <= SKEW_MS)
            {
                known.hashes.insert(hash, m.ts.clamp(job.from, job.to - 1));
                continue;
            }
            match held_original(env, &job.key, &original, &reference.k, sent_at) {
                Held::Nothing => {}
                Held::Same => {
                    known.hashes.entry(hash).or_insert(m.ts);
                    continue;
                }
                Held::Other => {
                    known.hashes.entry(hash).or_insert(m.ts);
                    if let (Some(edited), Some(by)) = (m.edited, m.h.clone()) {
                        held_edits.push((
                            ChangesAsk {
                                holder: sender,
                                cert: holder_cert.clone().unwrap_or_default(),
                                name: holder_name.clone(),
                                channel: job.channel,
                                key: job.key.clone(),
                            },
                            ChangeRecord {
                                q: 0,
                                what: ChangeWhat::Edit {
                                    body: Some(m.b.clone()),
                                },
                                m: MessageRef {
                                    k: edited.k,
                                    ts: sent_at,
                                },
                                at: edited.at - offset,
                                by,
                                rev: edited.rev,
                                qk: Vec::new(),
                            },
                        ));
                    }
                    continue;
                }
            }
            // Compared as it would be stored: a holder may keep the HTML as it arrived (Mumbot
            // does), and an image-only message has no text that would make both forms agree.
            let clean = sanitize_message_html(&m.b);
            let content = Content {
                body: &clean,
                ..content
            };
            if m.second_hand {
                let key = text_key(&content);
                if live
                    .iter()
                    .any(|(k, at)| *k == key && (at - m.ts).abs() <= SKEW_MS)
                {
                    known.hashes.entry(hash).or_insert(m.ts);
                    continue;
                }
            }
            let own_hash = if refs.is_empty() {
                content_hash(&content)
            } else {
                hash
            };
            if known.contains(&own_hash, &content) {
                known.hashes.entry(hash).or_insert(m.ts);
                // The copy here may still lack its images: a failed fetch is retried now.
                fetch.extend(refs);
                continue;
            }
            if refs.is_empty() {
                for variant in variants(&content) {
                    known.hashes.insert(variant, m.ts);
                }
            }
            // The holder's list uses its own clock: paging must find the message there too.
            known.hashes.insert(hash, m.ts);
            if offset != 0 {
                // Another holder's reference to it carries a correct clock.
                known.add_ref(reference.k, sent_at);
            }
            fetch.extend(refs);
            texts.push((text_key(&content), sent_at));
            let Some(name) = crate::web::meta::clean(&m.n, MAX_NAME) else {
                continue;
            };
            let mut body = clean;
            // What this client knows of the message's edits: the copy's own, or one in the own
            // change log, which a copy of the original arrives in (FR-21.30).
            let mut edit = m.edited.map(|e| EditOrigin {
                original: e.k,
                edited_at: e.at - offset,
                rev: e.rev,
            });
            if edit.is_none()
                && let Ok(Some(logged)) =
                    env.store()
                        .logged_edit(env.server_id(), &job.key, &reference.k, sent_at)
                && let ChangeKind::Edit { body: new } = &logged.kind
                && let Ok(edited) = edited_body(new, &body, sent_at)
            {
                body = edited;
                edit = Some(EditOrigin {
                    original: reference.k,
                    edited_at: logged.at,
                    rev: logged.rev,
                });
            }
            accepted.push((
                hash,
                NewChatMessage {
                    conversation: Conversation::Channel(job.key.clone()),
                    sender_name: name,
                    sender_cert_hash: m.h,
                    sent_at,
                    body,
                },
                edit,
                m.second_hand,
            ));
        }
        self.held_edits.extend(held_edits);
        for (key, sent_at) in texts {
            known.add_text(key, sent_at);
        }
        let mut seen = HashSet::new();
        fetch.retain(|image| seen.insert(image.full.hash));
        if !fetch.is_empty() {
            self.image_fetches.push(ImageFetch {
                holder: sender,
                channel: job.channel,
                key: job.key.clone(),
                refs: fetch,
            });
        }
        if accepted.is_empty() {
            return wanted;
        }
        accepted.sort_by_key(|(hash, m, _, _)| (m.sent_at, *hash));
        let messages: Vec<ChatMessageView> = {
            let store = env.store();
            accepted
                .into_iter()
                .map(|(_, new, edit, second_hand)| {
                    let id = store
                        .insert_synced_message(env.server_id(), &new, &holder_name, second_hand)
                        .and_then(|id| {
                            if let (Some(id), Some(e)) = (id, edit) {
                                store.set_synced_edit(id, &e.original, e.edited_at, e.rev)?;
                            }
                            Ok(id)
                        })
                        .unwrap_or_else(|e| {
                            tracing::warn!(error = %e, "storing a synced message failed");
                            None
                        })
                        .map_or_else(transient_id, |id| id.to_string());
                    ChatMessageView {
                        id,
                        conversation: ConversationRef::Channel {
                            channel_id: job.channel,
                        },
                        own: own_cert.is_some() && new.sender_cert_hash == own_cert,
                        sender_name: new.sender_name,
                        sender_cert_hash: new.sender_cert_hash,
                        sender_session: None,
                        sent_at: new.sent_at,
                        body: new.body,
                        dismissed_previews: Vec::new(),
                        synced_from: Some(holder_name.clone()),
                        passed_on: second_hand,
                        file: None,
                        edited_at: edit.map(|e| e.edited_at),
                        deleted_at: None,
                        quote_keys: Vec::new(),
                        pending: None,
                        reported: None,
                        reactions: Vec::new(),
                    }
                })
                .collect()
        };
        job.added = job
            .added
            .saturating_add(u32::try_from(messages.len()).unwrap_or(u32::MAX));
        let (channel, added, holder, fast) = (job.channel, job.added, job.holder.clone(), job.fast);
        self.events.push(EngineEvent::HistorySynced {
            channel_id: channel,
            messages,
        });
        self.status(channel, added, holder, fast);
        wanted
    }

    /// The store key and clamped range for answering `sender`, or `None` if not allowed.
    pub(super) fn answer_range(
        &self,
        env: &impl Env,
        sender: u32,
        channel: u32,
        from: UnixMillis,
        to: UnixMillis,
        now: UnixMillis,
    ) -> Option<(String, UnixMillis, UnixMillis)> {
        if !env.sharing() {
            return None;
        }
        // Only people who receive the channel live, and only up to when they started to.
        let peer = self.peers.get(&sender)?;
        let since = *peer.live.get(&channel)?;
        // Following a locked channel is not enough: only people inside it may read it.
        if peer.inside != channel && env.channel_locked(channel) {
            return None;
        }
        let to = to.min(since).min(now);
        let from = from.max(now.saturating_sub(self.max_age));
        if from >= to {
            return None;
        }
        Some((env.channel_key(channel)?, from, to))
    }

    fn spend(&mut self, sender: u32, now: UnixMillis) -> bool {
        let allowed = self
            .peers
            .get_mut(&sender)
            .is_some_and(|p| p.budget.take(now));
        if !allowed {
            tracing::debug!("history sync: request budget of a person exhausted");
        }
        allowed
    }

    #[allow(clippy::too_many_arguments)]
    fn answer_summary(
        &mut self,
        env: &impl Env,
        sender: u32,
        req: u32,
        channel: u32,
        from: UnixMillis,
        to: UnixMillis,
        now: UnixMillis,
    ) {
        if !self.spend(sender, now) {
            return;
        }
        // Asked everyone at once: stay silent rather than deny.
        let Some((key, from, to)) = self.answer_range(env, sender, channel, from, to, now) else {
            return;
        };
        let summary =
            match env
                .store()
                .range_summary(env.server_id(), &Conversation::Channel(key), from, to)
            {
                Ok(summary) => summary,
                Err(e) => {
                    tracing::warn!(error = %e, "history sync: reading the summary failed");
                    return;
                }
            };
        let (Some(oldest), Some(newest)) = (summary.oldest, summary.newest) else {
            return;
        };
        self.outbox.push(
            vec![sender],
            &Packet::Availability {
                req,
                channel,
                count: u32::try_from(summary.count).unwrap_or(u32::MAX),
                oldest,
                newest,
                now: Some(now),
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn answer_hashes(
        &mut self,
        env: &impl Env,
        sender: u32,
        req: u32,
        channel: u32,
        from: UnixMillis,
        to: UnixMillis,
        now: UnixMillis,
    ) {
        if !self.spend(sender, now) {
            return;
        }
        self.serves.retain(|s| s.requester != sender);
        self.challenges.retain(|c| c.requester != sender);
        let range = self.answer_range(env, sender, channel, from, to, now);
        let Some((key, clamped_from, clamped_to)) =
            range.filter(|_| self.serves.len() + self.challenges.len() < MAX_SERVES)
        else {
            self.outbox.push(vec![sender], &Packet::Deny { req });
            return;
        };
        if !env.channel_locked(channel) || env.own_tokens().is_empty() {
            // Tokenless answerers cannot tell a password channel from one locked by groups:
            // being inside is all they check.
            self.serve_hashes(
                env,
                sender,
                req,
                channel,
                &key,
                clamped_from,
                clamped_to,
                false,
                now,
            );
            return;
        }
        // Holding tokens: the requester proves a password first, and the server confirms
        // that the own tokens still let this client in.
        let peer_cert = self.peers.get(&sender).and_then(|p| p.cert.clone());
        let (Some(_), Some(_), Some(nonce)) = (peer_cert, env.own_cert(), proof::nonce()) else {
            self.outbox.push(vec![sender], &Packet::Deny { req });
            return;
        };
        env.query_own_permissions(channel);
        self.challenges.push(Challenge {
            requester: sender,
            req,
            channel,
            from,
            to,
            nonce,
            created: now,
        });
        self.outbox.push(
            vec![sender],
            &Packet::Challenge {
                req,
                channel,
                nonce,
            },
        );
    }

    /// The requester's password proof for an open challenge. The nonce is used up by the first
    /// proof that names it, valid or not.
    fn answer_proof(
        &mut self,
        env: &impl Env,
        sender: u32,
        req: u32,
        macs: &[proof::Mac],
        now: UnixMillis,
    ) {
        if !self.spend(sender, now) {
            return;
        }
        let Some(at) = self
            .challenges
            .iter()
            .position(|c| c.requester == sender && c.req == req)
        else {
            return;
        };
        let challenge = self.challenges.swap_remove(at);
        let fresh = now.saturating_sub(challenge.created) <= NONCE_TTL_MS;
        let range = self.answer_range(
            env,
            sender,
            challenge.channel,
            challenge.from,
            challenge.to,
            now,
        );
        let proven = fresh
            && self.may_enter_since(challenge.channel, challenge.created)
            && match (
                self.peers.get(&sender).and_then(|p| p.cert.as_deref()),
                env.own_cert(),
            ) {
                (Some(requester), Some(own)) => proof::verify(
                    &env.own_tokens(),
                    macs,
                    &challenge.nonce,
                    challenge.channel,
                    requester,
                    &own,
                ),
                _ => false,
            };
        match range.filter(|_| proven && self.serves.len() < MAX_SERVES) {
            Some((key, from, to)) => {
                self.serve_hashes(
                    env,
                    sender,
                    req,
                    challenge.channel,
                    &key,
                    from,
                    to,
                    true,
                    now,
                );
            }
            None => {
                tracing::debug!("history sync: password proof not accepted");
                self.outbox.push(vec![sender], &Packet::Deny { req });
            }
        }
    }

    /// Whether the server confirmed the own Enter permission in `channel` at or after `since`.
    fn may_enter_since(&self, channel: u32, since: UnixMillis) -> bool {
        self.permissions
            .get(&channel)
            .is_some_and(|&(at, enter)| enter && at >= since)
    }

    /// Answers a hash request for a channel the requester may read: sends the hash list and
    /// keeps the messages for the requester's `get`.
    #[allow(clippy::too_many_arguments)]
    fn serve_hashes(
        &mut self,
        env: &impl Env,
        sender: u32,
        req: u32,
        channel: u32,
        key: &str,
        from: UnixMillis,
        to: UnixMillis,
        proven: bool,
        now: UnixMillis,
    ) {
        let rows = env.store().messages_between(
            env.server_id(),
            &Conversation::Channel(key.to_owned()),
            from,
            to,
            u32::try_from(MAX_MESSAGES).unwrap_or(u32::MAX),
        );
        // Answered with image references only while the own images may be offered (FR-1.60e).
        let referencing = env.resolves_images(sender) && env.offer_images();
        let mut budget = MAX_GRANT_BYTES.saturating_sub(self.held_image_bytes());
        let messages: Vec<Served> = match rows {
            Ok(rows) => rows
                .into_iter()
                .filter_map(|m| served(key, m, referencing, &mut budget))
                .collect(),
            Err(e) => {
                tracing::warn!(error = %e, "history sync: reading messages failed");
                self.outbox.push(vec![sender], &Packet::Deny { req });
                return;
            }
        };
        let hashes: Vec<Hash> = messages.iter().map(|m| m.hash).collect();
        tracing::debug!(count = hashes.len(), "history sync: sending a hash list");
        for packet in wire::chunk_hashes(req, &hashes) {
            self.outbox.push(vec![sender], &packet);
        }
        self.serves.push(Serve {
            requester: sender,
            req,
            channel,
            locked: env.channel_locked(channel),
            proven,
            created: now,
            messages,
        });
    }

    fn answer_fetch(
        &mut self,
        env: &impl Env,
        sender: u32,
        req: u32,
        wanted: &[u8],
        now: UnixMillis,
    ) {
        if !self.spend(sender, now) {
            return;
        }
        let Some(at) = self
            .serves
            .iter()
            .position(|s| s.requester == sender && s.req == req)
        else {
            return;
        };
        let serve = self.serves.swap_remove(at);
        // Checked again: the requester may have left a locked channel, or the own password
        // may have stopped working since the hash list went out.
        let still_inside = !(serve.locked || env.channel_locked(serve.channel))
            || self
                .peers
                .get(&sender)
                .is_some_and(|p| p.inside == serve.channel);
        let still_entering = !serve.proven
            || self
                .permissions
                .get(&serve.channel)
                .is_some_and(|&(_, enter)| enter);
        if !env.sharing() || !still_inside || !still_entering {
            self.outbox.push(vec![sender], &Packet::Deny { req });
            return;
        }
        let mut size = 0;
        let mut messages = Vec::new();
        for k in wire::selected(wanted, serve.messages.len()) {
            let served = &serve.messages[k];
            let m = &served.message;
            let (body, hash) = match &served.referenced {
                Some((body, _)) => (body.clone(), Some(hex(&served.hash))),
                None => (m.body.clone(), None),
            };
            let message = WireMessage {
                ts: m.sent_at,
                n: m.sender_name.clone(),
                h: m.sender_cert_hash.clone(),
                b: body,
                k: hash,
                edited: None,
                second_hand: false,
            };
            size += wire::encode_messages(std::slice::from_ref(&message)).len();
            if size > MAX_STREAM {
                break;
            }
            for (image, bytes) in served.referenced.iter().flat_map(|(_, images)| images) {
                self.grants.insert(
                    (sender, image.full.hash),
                    Grant {
                        channel: serve.channel,
                        locked: serve.locked,
                        proven: serve.proven,
                        used: now,
                        bytes: bytes.clone(),
                    },
                );
            }
            messages.push(message);
        }
        tracing::debug!(count = messages.len(), "history sync: sending messages");
        for packet in wire::chunk_stream(req, &wire::encode_messages(&messages)) {
            self.outbox.push(vec![sender], &packet);
        }
    }
}

/// A stored message as it goes to the requester, or `None` when its body is too large. With
/// `referencing`, inline images become references while `budget` (bytes) lasts, and the size
/// limit applies to the body as sent: the images travel through the full-image path with its
/// own limits (FR-1.60e).
fn served(
    key: &str,
    message: ChatMessage,
    referencing: bool,
    budget: &mut usize,
) -> Option<Served> {
    let hash = content_hash(&stored_content(key, &message));
    let mut referenced = None;
    if referencing && message.body.contains("data:image/") {
        let (body, found) = images::to_references(&message.body, |_, bytes| {
            let fits = bytes.len() <= *budget;
            if fits {
                *budget -= bytes.len();
            }
            fits
        });
        if !found.is_empty() {
            let images = found
                .into_iter()
                .map(|(image, bytes)| (image, Arc::new(bytes)))
                .collect::<Vec<_>>();
            referenced = Some((body, images));
        }
    }
    let size = referenced
        .as_ref()
        .map_or(message.body.len(), |(body, _)| body.len());
    if size > MAX_BODY {
        let held: usize = referenced
            .iter()
            .flat_map(|(_, images)| images)
            .map(|(_, bytes)| bytes.len())
            .sum();
        *budget += held;
        return None;
    }
    Some(Served {
        message,
        hash,
        referenced,
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn parse_hash(text: &str) -> Option<Hash> {
    if text.len() != HASH_LEN * 2 {
        return None;
    }
    let mut hash = [0; HASH_LEN];
    for (i, b) in hash.iter_mut().enumerate() {
        *b = u8::from_str_radix(text.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(hash)
}

fn stored_content<'a>(key: &'a str, m: &'a ChatMessage) -> Content<'a> {
    Content {
        channel: key,
        sender_name: &m.sender_name,
        sender_cert_hash: m.sender_cert_hash.as_deref(),
        sent_at: m.sent_at,
        body: &m.body,
    }
}

/// The oldest send time a sync of the channel `key` takes (issue #119, spec 16 FR-16.14):
/// nothing the automatic history deletion would delete right away and nothing from before the
/// user last cleared the channel, otherwise as far back as holders answer. Also gives the
/// days the automatic deletion keeps when that is what sets it.
fn sync_floor(env: &impl Env, key: &str, now: UnixMillis) -> (UnixMillis, Option<u32>) {
    let kept = env
        .history_max_age_days()
        .map(|days| (history_cutoff(now, days), days));
    let cleared = cleared_floor(env, key);
    match (kept, cleared) {
        (Some((kept, _)), Some(cleared)) if cleared > kept => (cleared, None),
        (Some((kept, days)), _) => (kept, Some(days)),
        (None, cleared) => (cleared.unwrap_or(0), None),
    }
}

/// The end of a sync that found nothing older in its range.
fn exhausted(own_limit: Option<u32>) -> HistorySyncEnd {
    own_limit.map_or(HistorySyncEnd::Exhausted, |days| HistorySyncEnd::OwnLimit {
        days,
    })
}

/// The first send time after the user last cleared the channel `key`, if they did. Holders
/// stamp messages with their own clocks, so a copy of a deleted message may carry a time up to
/// [`SKEW_MS`] after the clear; those few seconds are skipped too.
fn cleared_floor(env: &impl Env, key: &str) -> Option<UnixMillis> {
    match env.store().history_cleared_at(env.server_id(), key) {
        Ok(at) => at.map(|at| at.saturating_add(SKEW_MS + 1)),
        Err(e) => {
            tracing::warn!(error = %e, "history sync: reading when history was cleared failed");
            None
        }
    }
}

/// What is held here of a message a holder sent, found by the reference key of its original
/// text.
enum Held {
    Nothing,
    /// The same version: nothing to do.
    Same,
    /// Another version of it: an edited one here or there, or its deletion placeholder.
    Other,
}

/// Looks up what is held of a message a holder sent: by the reference key `original` of its
/// original text near `sent_at`; `current` is the key of the text the holder sent, which
/// differs from `original` for an edited copy. A copy of an unchanged original is left to the
/// usual text checks, which also tell repeated messages apart; this only catches what those
/// miss: a message that was edited or deleted here, or edited in the copy (spec 21 FR-21.30).
fn held_original(
    env: &impl Env,
    key: &str,
    original: &RefKey,
    current: &RefKey,
    sent_at: UnixMillis,
) -> Held {
    let rows = env.store().messages_by_original_ref(
        env.server_id(),
        &Conversation::Channel(key.to_owned()),
        original,
        sent_at.saturating_sub(SKEW_MS),
        sent_at.saturating_add(SKEW_MS + 1),
    );
    let rows = match rows {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!(error = %e, "history sync: looking up an original failed");
            return Held::Nothing;
        }
    };
    let copy_edited = original != current;
    if rows.is_empty() || (!copy_edited && rows.iter().all(|r| r.orig_ref_key.is_none())) {
        Held::Nothing
    } else if rows.iter().any(|r| r.ref_key.as_ref() == Some(current)) {
        Held::Same
    } else {
        Held::Other
    }
}

/// The stored messages around `[from, to)`, widened by `spread` for skewed holder clocks.
fn known_messages(
    env: &impl Env,
    key: &str,
    from: UnixMillis,
    to: UnixMillis,
    spread: i64,
) -> Known {
    let margin = SKEW_MS + 1000 + spread;
    let rows = env.store().messages_between(
        env.server_id(),
        &Conversation::Channel(key.to_owned()),
        from - margin,
        to.saturating_add(margin),
        MAX_KNOWN,
    );
    let mut known = Known::default();
    match rows {
        Ok(rows) => {
            for m in &rows {
                let content = stored_content(key, m);
                if m.body.contains(images::ATTRIBUTE) && !images::references(&m.body).is_empty() {
                    // Its images are still missing, so its hash differs from the holder's
                    // (inline) one: only the text key matches, and fetching it again retries
                    // the images (FR-1.60f).
                    known.add_text(text_key(&content), m.sent_at);
                } else {
                    known.add(&content);
                }
            }
        }
        Err(e) => {
            tracing::warn!(error = %e, "history sync: reading stored messages failed");
        }
    }
    known
}

/// How far a holder's clock is ahead of the own one (negative: behind), from the clock
/// `holder_now` it sent with its summary, received at `now`. Includes the summary's way through
/// the server, far below [`SKEW_MS`]. 0 for holders that send no clock, for clocks within
/// [`CLOCK_TOLERANCE_MS`] and for clocks off by more than [`MAX_CLOCK_OFFSET_MS`].
fn clock_offset(holder_now: Option<UnixMillis>, now: UnixMillis) -> i64 {
    let Some(holder_now) = holder_now else {
        return 0;
    };
    let offset = holder_now.saturating_sub(now);
    if (CLOCK_TOLERANCE_MS + 1..=MAX_CLOCK_OFFSET_MS).contains(&offset.saturating_abs()) {
        offset
    } else {
        0
    }
}

fn is_cert_hash(value: &str) -> bool {
    !value.is_empty() && value.len() <= 128 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn receive_hashes(holder: &mut Holder, index: u16, last: bool, chunk: Vec<Hash>, now: UnixMillis) {
    let HolderState::Listing { hashes, next } = &mut holder.state else {
        return;
    };
    if index != *next || hashes.len() + chunk.len() > MAX_MESSAGES {
        holder.drop_out();
        return;
    }
    hashes.extend(chunk);
    *next = next.saturating_add(1);
    holder.deadline = now + LIST_TIMEOUT_MS;
    if last {
        holder.state = HolderState::Listed {
            hashes: std::mem::take(hashes),
        };
    }
}

/// Adds a chunk; returns the wanted hashes and the whole stream once complete.
fn receive_part(
    holder: &mut Holder,
    index: u16,
    last: bool,
    data: Vec<u8>,
    now: UnixMillis,
) -> Option<(HashSet<Hash>, Vec<u8>)> {
    let HolderState::Fetching {
        wanted,
        stream,
        next,
    } = &mut holder.state
    else {
        return None;
    };
    if index != *next || stream.len() + data.len() > MAX_STREAM {
        holder.drop_out();
        return None;
    }
    stream.extend(data);
    *next = next.saturating_add(1);
    holder.deadline = now + FETCH_IDLE_MS;
    if !last {
        return None;
    }
    let complete = (std::mem::take(wanted), std::mem::take(stream));
    holder.state = HolderState::Done;
    Some(complete)
}

/// Assigns every missing hash (newest first, at most [`MAX_MESSAGES`]) to the holder with
/// the fewest assignments among those that have it; returns the `get` packets to send.
fn plan_fetch(
    holders: &mut [Holder],
    known: &HashMap<Hash, UnixMillis>,
    now: UnixMillis,
) -> Vec<(u32, Packet)> {
    let mut lists: Vec<Vec<Hash>> = holders
        .iter()
        .map(|h| match &h.state {
            HolderState::Listed { hashes } => hashes.clone(),
            _ => Vec::new(),
        })
        .collect();
    let mut where_: HashMap<Hash, Vec<(usize, usize)>> = HashMap::new();
    let mut order: Vec<Hash> = Vec::new();
    let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
    // Interleave the lists from their newest end so the cap keeps the newest messages.
    for back in 0..longest {
        for (h, list) in lists.iter().enumerate() {
            let Some(k) = list.len().checked_sub(back + 1) else {
                continue;
            };
            let hash = list[k];
            let places = where_.entry(hash).or_default();
            if places.is_empty() {
                order.push(hash);
            }
            places.push((h, k));
        }
    }
    let mut assigned: Vec<Vec<usize>> = vec![Vec::new(); holders.len()];
    let mut wanted: Vec<HashSet<Hash>> = vec![HashSet::new(); holders.len()];
    for hash in order
        .into_iter()
        .filter(|h| !known.contains_key(h))
        .take(MAX_MESSAGES)
    {
        if let Some(&(h, k)) = where_[&hash].iter().min_by_key(|(h, _)| assigned[*h].len()) {
            assigned[h].push(k);
            wanted[h].insert(hash);
        }
    }
    let mut packets = Vec::new();
    for (h, holder) in holders.iter_mut().enumerate() {
        // A holder that refused or timed out stays dropped, so the page counts as failed
        // when nobody answered.
        if matches!(holder.state, HolderState::Dropped { .. }) {
            continue;
        }
        holder.list = std::mem::take(&mut lists[h]);
        if assigned[h].is_empty() {
            holder.state = HolderState::Done;
            continue;
        }
        packets.push((
            holder.session,
            Packet::Fetch {
                req: holder.req,
                wanted: wire::bitmap(holder.list.len(), assigned[h].iter().copied()),
            },
        ));
        holder.state = HolderState::Fetching {
            wanted: std::mem::take(&mut wanted[h]),
            stream: Vec::new(),
            next: 0,
        };
        holder.deadline = now + FETCH_IDLE_MS;
    }
    packets
}

/// Collects what dropped-out holders owed into `orphans`, and fetches the orphans that a
/// re-listed holder has from it.
fn reassign(
    holders: &mut [Holder],
    orphans: &mut HashSet<Hash>,
    now: UnixMillis,
) -> Vec<(u32, Packet)> {
    let mut packets = Vec::new();
    for holder in holders.iter_mut() {
        match &mut holder.state {
            HolderState::Dropped { orphans: owed } => orphans.extend(owed.drain()),
            HolderState::Listed { hashes } => {
                holder.list = std::mem::take(hashes);
                let picks: Vec<usize> = (0..holder.list.len())
                    .filter(|&k| orphans.remove(&holder.list[k]))
                    .collect();
                if picks.is_empty() {
                    holder.state = HolderState::Done;
                    continue;
                }
                packets.push((
                    holder.session,
                    Packet::Fetch {
                        req: holder.req,
                        wanted: wire::bitmap(holder.list.len(), picks.iter().copied()),
                    },
                ));
                holder.state = HolderState::Fetching {
                    wanted: picks.iter().map(|&k| holder.list[k]).collect(),
                    stream: Vec::new(),
                    next: 0,
                };
                holder.deadline = now + FETCH_IDLE_MS;
            }
            _ => {}
        }
    }
    packets
}

/// The finished holder that has most of the orphans, to ask for a fresh hash list (its
/// earlier answer is used up). `None` while another holder is being re-listed or no
/// finished holder has any of them; orphans nobody can serve are given up with the job.
fn replacement(holders: &[Holder], orphans: &HashSet<Hash>) -> Option<usize> {
    if orphans.is_empty()
        || holders
            .iter()
            .any(|h| matches!(h.state, HolderState::Listing { .. }))
    {
        return None;
    }
    holders
        .iter()
        .enumerate()
        .filter(|(_, h)| matches!(h.state, HolderState::Done))
        .map(|(at, h)| (h.list.iter().filter(|x| orphans.contains(*x)).count(), at))
        .filter(|&(count, _)| count > 0)
        .max()
        .map(|(_, at)| at)
}
