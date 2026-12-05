//! The sync flow between several in-memory clients over a simulated server (AC-1.51,
//! AC-1.51b, AC-1.51c): each client has its own store; packets are passed on as the server
//! would forward plugin data.

mod fast;
mod slow;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};

use mumcord_store::{Conversation, NewChatMessage, NewServer, ServerId, Store, UnixMillis};

use super::core::{Core, Env, ImageFetch, MAX_AGE_MS, RequestError};
use super::hash::{Content, content_hash};
use super::images::{self, ImageRef};
use super::wire::{self, Packet, WireMessage};
use crate::chat::{ChatMessageView, sanitize_message_html};
use crate::session::{EngineEvent, HistorySyncEnd};

const START: UnixMillis = 1_700_000_000_000;
const LOBBY: u32 = 1;
const RAID: u32 = 2;
const ROOT: u32 = 0;
/// A sub-channel of the raid channel.
const SQUAD: u32 = 3;

struct TestEnv {
    _dir: tempfile::TempDir,
    store: Mutex<Store>,
    server: ServerId,
    sharing: bool,
    cert: String,
    max_age_days: Option<u32>,
    /// Channels whose own ACL restricts entering, as the server flags them.
    restricted: HashSet<u32>,
    /// Access tokens sent to the server.
    tokens: Vec<String>,
    /// Channels the server no longer lets this client enter (password changed).
    no_entry: HashSet<u32>,
    /// PermissionQueries sent, answered by [`Net::run`] on the next step.
    queried: Mutex<Vec<u32>>,
    /// Peers that announced `histimg` (all of them unless a test says otherwise).
    old_peers: HashSet<u32>,
    /// "Offer my full-size images".
    offer: bool,
    /// Peers that announced `hist2` and `p2p` (none unless a test says otherwise).
    fast_peers: HashSet<u32>,
    /// Peers that are history bots (none unless a test says otherwise).
    bots: HashSet<u32>,
    /// Peers that did not announce `react` (none unless a test says otherwise).
    no_react: HashSet<u32>,
}

fn parent(channel: u32) -> Option<u32> {
    match channel {
        ROOT => None,
        SQUAD => Some(RAID),
        _ => Some(ROOT),
    }
}

impl Env for TestEnv {
    fn server_id(&self) -> ServerId {
        self.server
    }
    fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().expect("store")
    }
    fn sharing(&self) -> bool {
        self.sharing
    }
    fn own_cert(&self) -> Option<String> {
        Some(self.cert.clone())
    }
    fn history_max_age_days(&self) -> Option<u32> {
        self.max_age_days
    }
    fn channel_key(&self, channel: u32) -> Option<String> {
        match channel {
            ROOT => Some(String::new()),
            LOBBY | RAID | SQUAD => Some(key(channel).into()),
            _ => None,
        }
    }
    fn channel_locked(&self, channel: u32) -> bool {
        std::iter::successors(Some(channel), |&c| parent(c)).any(|c| self.restricted.contains(&c))
    }
    fn own_tokens(&self) -> Vec<String> {
        self.tokens.clone()
    }
    fn query_own_permissions(&self, channel: u32) {
        self.queried.lock().expect("queried").push(channel);
    }
    fn resolves_images(&self, session: u32) -> bool {
        !self.old_peers.contains(&session)
    }
    fn offer_images(&self) -> bool {
        self.offer
    }
    fn fast_capable(&self, session: u32) -> bool {
        self.fast_peers.contains(&session)
    }
    fn history_bot(&self, session: u32) -> bool {
        self.bots.contains(&session)
    }
    fn reacts(&self, session: u32) -> bool {
        !self.no_react.contains(&session)
    }
}

struct Node {
    core: Core,
    env: TestEnv,
    events: Vec<EngineEvent>,
    /// Image fetches the core asked for after receiving messages.
    fetches: Vec<ImageFetch>,
    /// Answers as if every request reached back the full week, like a client that ignores
    /// the requested range.
    ignores_from: bool,
    /// How far this client's clock is ahead of the server's (negative: behind).
    clock: i64,
}

/// Clients by session plus a clock; [`Net::run`] ticks everyone and forwards packets.
struct Net {
    nodes: BTreeMap<u32, Node>,
    now: UnixMillis,
    /// Every forwarded packet as (sender, receivers, packet).
    log: Vec<(u32, Vec<u32>, Packet)>,
    /// The simulated peer-to-peer links ([`fast`]).
    links: fast::Links,
}

fn key(channel: u32) -> &'static str {
    match channel {
        LOBBY => "Lobby",
        SQUAD => "Raid/Squad",
        _ => "Raid",
    }
}

fn cert(session: u32) -> String {
    format!("{session:040x}")
}

impl Net {
    fn new(sessions: &[u32]) -> Self {
        Self::with_clocks(sessions, &[])
    }

    /// Like [`Net::new`], with the clocks of some clients off by (session, ms).
    fn with_clocks(sessions: &[u32], clocks: &[(u32, i64)]) -> Self {
        let mut nodes = BTreeMap::new();
        for &session in sessions {
            let clock = clocks
                .iter()
                .find(|&&(s, _)| s == session)
                .map_or(0, |&(_, ms)| ms);
            let dir = tempfile::tempdir().expect("tempdir");
            let store = Store::open(dir.path()).expect("store");
            store.set_ref_key_fn(super::v2::refkeys::store_ref_key);
            let server = store
                .add_server(&NewServer {
                    label: "Test".into(),
                    address: "localhost".into(),
                    port: 64738,
                    username: format!("user{session}"),
                    save_history: true,
                    identity_id: None,
                })
                .expect("server")
                .id;
            nodes.insert(
                session,
                Node {
                    core: Core::new(session, START + clock),
                    env: TestEnv {
                        _dir: dir,
                        store: Mutex::new(store),
                        server,
                        sharing: true,
                        cert: cert(session),
                        max_age_days: None,
                        restricted: HashSet::new(),
                        tokens: Vec::new(),
                        no_entry: HashSet::new(),
                        queried: Mutex::new(Vec::new()),
                        old_peers: HashSet::new(),
                        offer: true,
                        fast_peers: HashSet::new(),
                        bots: HashSet::new(),
                        no_react: HashSet::new(),
                    },
                    events: Vec::new(),
                    fetches: Vec::new(),
                    ignores_from: false,
                    clock,
                },
            );
        }
        let mut net = Self {
            nodes,
            now: START,
            log: Vec::new(),
            links: fast::Links::default(),
        };
        for &session in sessions {
            net.place(session, &[ROOT]);
        }
        net
    }

    /// Everyone sees `session` in `channels[0]` and following the rest now.
    fn place(&mut self, session: u32, channels: &[u32]) {
        self.place_in(session, channels[0], &channels[1..]);
    }

    /// Everyone sees `session` inside `inside` and following `listening` now.
    fn place_in(&mut self, session: u32, inside: u32, listening: &[u32]) {
        let name = format!("user{session}");
        let cert = cert(session);
        for node in self.nodes.values_mut() {
            node.core.user_seen(
                &node.env,
                session,
                &name,
                Some(&cert),
                inside,
                listening.iter().copied(),
                self.now + node.clock,
            );
            node.events.extend(node.core.take_events());
        }
    }

    /// The server restricts entering `channel` (its own ACL), as every client sees it.
    fn lock(&mut self, channel: u32) {
        for node in self.nodes.values_mut() {
            node.env.restricted.insert(channel);
        }
    }

    /// "Load earlier messages" at `session`.
    fn request(
        &mut self,
        session: u32,
        channel: u32,
        before: Option<UnixMillis>,
    ) -> Result<(), RequestError> {
        let now = self.now;
        let node = self.node(session);
        let result = node
            .core
            .request(&node.env, channel, before, now + node.clock);
        node.events.extend(node.core.take_events());
        result
    }

    /// `session` holds these access tokens.
    fn tokens(&mut self, session: u32, tokens: &[&str]) {
        self.node(session).env.tokens = tokens.iter().map(|t| (*t).to_owned()).collect();
    }

    fn node(&mut self, session: u32) -> &mut Node {
        self.nodes.get_mut(&session).expect("node")
    }

    /// A channel message from `sender` as stored by `holder`.
    fn hold(&mut self, holder: u32, channel: u32, sender: u32, sent_at: UnixMillis, body: &str) {
        let node = self.node(holder);
        node.env
            .store()
            .append_message(
                node.env.server,
                &NewChatMessage {
                    conversation: Conversation::Channel(key(channel).into()),
                    sender_name: format!("user{sender}"),
                    sender_cert_hash: Some(cert(sender)),
                    sent_at,
                    body: body.into(),
                },
            )
            .expect("append");
    }

    fn deliver(&mut self, from: u32, to: &[u32], data: &[u8]) {
        for receiver in to {
            if let Some(node) = self.nodes.get_mut(receiver) {
                let data = match wire::decode(data) {
                    Ok(Packet::AvailabilityRequest {
                        req, channel, to, ..
                    }) if node.ignores_from => wire::encode(&Packet::AvailabilityRequest {
                        req,
                        channel,
                        from: 0,
                        to,
                    }),
                    Ok(Packet::HashRequest {
                        req, channel, to, ..
                    }) if node.ignores_from => wire::encode(&Packet::HashRequest {
                        req,
                        channel,
                        from: 0,
                        to,
                    }),
                    _ => data.to_vec(),
                };
                node.core
                    .on_packet(&node.env, from, &data, self.now + node.clock);
                node.events.extend(node.core.take_events());
                node.fetches.extend(node.core.take_image_fetches());
            }
        }
    }

    /// Runs for `ms` in 100 ms steps.
    fn run(&mut self, ms: i64) {
        let end = self.now + ms;
        while self.now < end {
            self.now += 100;
            let mut sent = Vec::new();
            let mut asks = Vec::new();
            for (&session, node) in &mut self.nodes {
                let now = self.now + node.clock;
                // The server answers PermissionQueries before later plugin data.
                let queried = std::mem::take(&mut *node.env.queried.lock().expect("queried"));
                for channel in queried {
                    let enter = !node.env.no_entry.contains(&channel);
                    node.core.own_permissions(channel, enter, now);
                }
                node.core.tick(&node.env, now);
                node.events.extend(node.core.take_events());
                for (to, data_id, data) in node.core.take_outgoing(now) {
                    sent.push((session, to, data_id, data));
                }
                for ask in node.core.take_fast_asks() {
                    asks.push((session, ask));
                }
            }
            for (requester, ask) in asks {
                self.fast_ask(requester, &ask);
            }
            for (from, to, data_id, data) in sent {
                if data_id != wire::DATA_ID {
                    for receiver in &to {
                        if let Some(node) = self.nodes.get_mut(receiver) {
                            node.core.on_packet2(&node.env, from, &data, self.now);
                        }
                    }
                    continue;
                }
                self.log
                    .push((from, to.clone(), wire::decode(&data).expect("valid packet")));
                self.deliver(from, &to, &data);
            }
        }
    }

    fn synced(&self, session: u32) -> Vec<ChatMessageView> {
        self.nodes[&session]
            .events
            .iter()
            .filter_map(|e| match e {
                EngineEvent::HistorySynced { messages, .. } => Some(messages.clone()),
                _ => None,
            })
            .flatten()
            .collect()
    }

    fn finished(&self, session: u32, channel: u32) -> Option<u32> {
        self.nodes[&session].events.iter().find_map(|e| match e {
            EngineEvent::HistorySyncStatus {
                channel_id,
                running: false,
                added,
                ..
            } if *channel_id == channel => Some(*added),
            _ => None,
        })
    }

    /// How the syncs of `channel` ended at `session`, with the messages each added.
    fn ends(&self, session: u32, channel: u32) -> Vec<(u32, HistorySyncEnd)> {
        self.nodes[&session]
            .events
            .iter()
            .filter_map(|e| match e {
                EngineEvent::HistorySyncStatus {
                    channel_id,
                    added,
                    end: Some(end),
                    ..
                } if *channel_id == channel => Some((*added, end.clone())),
                _ => None,
            })
            .collect()
    }

    /// `holder` stores `count` lobby messages from session 3, one per second, the newest at
    /// `newest`; their bodies are `"{prefix}{index}"`, counted from the oldest.
    fn hold_many(&mut self, holder: u32, count: i64, newest: UnixMillis, prefix: &str) {
        for i in 0..count {
            let sent_at = newest - (count - 1 - i) * 1000;
            self.hold(holder, LOBBY, 3, sent_at, &format!("{prefix}{i}"));
        }
    }

    /// "Load earlier messages" at `session` in the lobby, run to its end.
    fn load_earlier(&mut self, session: u32) -> (u32, HistorySyncEnd) {
        let before = self.ends(session, LOBBY).len();
        self.request(session, LOBBY, None).expect("request");
        self.run(120_000);
        let ends = self.ends(session, LOBBY);
        assert_eq!(ends.len(), before + 1, "one end per click: {ends:?}");
        ends[before].clone()
    }

    fn stored(&mut self, session: u32, channel: u32) -> Vec<(UnixMillis, String)> {
        let node = self.node(session);
        node.env
            .store()
            .messages(
                node.env.server,
                &Conversation::Channel(key(channel).into()),
                5000,
            )
            .expect("messages")
            .into_iter()
            .map(|m| (m.sent_at, m.body))
            .collect()
    }

    /// The lowest `from` that `session` asked for in the lobby.
    fn lowest_from(&self, session: u32) -> Option<UnixMillis> {
        self.log
            .iter()
            .filter(|(f, _, _)| *f == session)
            .filter_map(|(_, _, p)| match p {
                Packet::AvailabilityRequest { channel, from, .. }
                | Packet::HashRequest { channel, from, .. }
                    if *channel == LOBBY =>
                {
                    Some(*from)
                }
                _ => None,
            })
            .min()
    }

    /// `session` leaves the lobby and joins it again after `ms`.
    fn rejoin_lobby(&mut self, session: u32, ms: i64) {
        self.place(session, &[ROOT]);
        self.run(ms);
        self.place(session, &[LOBBY]);
        self.run(10_000);
    }

    fn fetches(&self, from: u32, to: u32) -> usize {
        self.log
            .iter()
            .filter(|(f, t, p)| *f == from && t == &[to] && matches!(p, Packet::Fetch { .. }))
            .count()
    }
}

fn bodies(messages: &[ChatMessageView]) -> Vec<&str> {
    messages.iter().map(|m| m.body.as_str()).collect()
}

#[test]
fn a_late_joiner_gets_missed_channel_messages_but_no_private_ones() {
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    for (i, body) in ["one", "two", "three"].iter().enumerate() {
        net.hold(
            1,
            LOBBY,
            3,
            START - 60_000 + i64::try_from(i).unwrap_or(0) * 1000,
            body,
        );
    }
    let server = net.nodes[&1].env.server;
    net.node(1)
        .env
        .store()
        .append_message(
            server,
            &NewChatMessage {
                conversation: Conversation::Private(cert(3)),
                sender_name: "user3".into(),
                sender_cert_hash: Some(cert(3)),
                sent_at: START - 30_000,
                body: "secret".into(),
            },
        )
        .expect("private");
    // Too old to sync (more than 7 days).
    net.hold(1, LOBBY, 3, START - MAX_AGE_MS - 1000, "ancient");

    net.place(2, &[LOBBY]);
    net.run(10_000);

    let synced = net.synced(2);
    assert_eq!(bodies(&synced), ["one", "two", "three"]);
    assert!(
        synced
            .iter()
            .all(|m| m.synced_from.as_deref() == Some("user1"))
    );
    assert!(synced.iter().all(|m| !m.own));
    assert_eq!(net.finished(2, LOBBY), Some(3));
    let stored = net.stored(2, LOBBY);
    assert_eq!(stored.len(), 3);
    assert!(stored.windows(2).all(|w| w[0].0 <= w[1].0), "time order");
    let node = net.node(2);
    let private = node
        .env
        .store()
        .messages(node.env.server, &Conversation::Private(cert(3)), 10)
        .expect("private");
    assert!(private.is_empty(), "private chats are never shared");
}

#[test]
fn nothing_is_shared_while_sharing_is_off() {
    let mut net = Net::new(&[1, 2]);
    net.node(1).env.sharing = false;
    net.place(1, &[LOBBY]);
    net.hold(1, LOBBY, 3, START - 5000, "hidden");
    net.place(2, &[LOBBY]);
    net.run(5000);
    assert!(net.synced(2).is_empty());
    assert_eq!(net.finished(2, LOBBY), Some(0));
}

#[test]
fn overlapping_holders_deliver_each_missing_message_once() {
    let mut net = Net::new(&[1, 2, 3]);
    net.place(1, &[LOBBY]);
    net.place(3, &[LOBBY]);
    for i in 0..6 {
        let t = START - 60_000 + i * 1000;
        let body = format!("m{i}");
        net.hold(1, LOBBY, 9, t, &body);
        // Holder 3 saw the same messages a few milliseconds later (its own clock).
        net.hold(3, LOBBY, 9, t + 7, &body);
    }
    net.hold(3, LOBBY, 9, START - 30_000, "only at 3");
    // The joiner already has two of them (received 300 ms apart from holder 1).
    net.hold(2, LOBBY, 9, START - 60_000 + 300, "m0");
    net.hold(2, LOBBY, 9, START - 59_000 + 300, "m1");

    net.place(2, &[LOBBY]);
    net.run(15_000);

    let synced = net.synced(2);
    let mut got = bodies(&synced);
    got.sort_unstable();
    assert_eq!(got, ["m2", "m3", "m4", "m5", "only at 3"], "no duplicates");
    assert_eq!(net.stored(2, LOBBY).len(), 7);
    assert!(
        net.fetches(2, 1) == 1 && net.fetches(2, 3) == 1,
        "work is spread"
    );
    let from_1 = synced
        .iter()
        .filter(|m| m.synced_from.as_deref() == Some("user1"))
        .count();
    let from_3 = synced
        .iter()
        .filter(|m| m.synced_from.as_deref() == Some("user3"))
        .count();
    assert!(from_1 >= 1 && from_3 >= 1, "{from_1} / {from_3}");
}

#[test]
fn only_messages_before_join_or_follow_are_synced() {
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY, RAID]);
    net.hold(1, LOBBY, 3, START - 5000, "lobby before");
    net.run(1000);
    let joined = net.now;
    net.place(2, &[LOBBY]);
    // Arrives live at both after the join; must not be synced again.
    net.hold(1, LOBBY, 3, joined + 200, "lobby after");
    net.hold(2, LOBBY, 3, joined + 201, "lobby after");
    net.hold(1, RAID, 3, joined + 300, "raid before follow");
    net.run(5000);
    let followed = net.now;
    net.place(2, &[LOBBY, RAID]);
    net.hold(1, RAID, 3, followed + 100, "raid after follow");
    net.run(5000);

    let synced = net.synced(2);
    assert_eq!(bodies(&synced), ["lobby before", "raid before follow"]);
    assert_eq!(net.stored(2, LOBBY).len(), 2);
}

#[test]
fn holders_clamp_requests_reaching_past_the_requesters_cutoff() {
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    net.run(1000);
    net.place(2, &[LOBBY]);
    let seen_joining = net.now;
    net.hold(1, LOBBY, 3, seen_joining - 500, "before");
    net.hold(1, LOBBY, 3, seen_joining + 500, "after");
    net.now += 2000;
    // A hand-made request that asks for everything up to now.
    let request = wire::encode(&Packet::HashRequest {
        req: 77,
        channel: LOBBY,
        from: 0,
        to: net.now,
    });
    net.deliver(2, &[1], &request);
    let later = net.now + 1000;
    let outgoing = net.node(1).core.take_outgoing(later);
    let hashes: Vec<_> = outgoing
        .iter()
        .filter_map(|(_, _, d)| match wire::decode(d) {
            Ok(Packet::Hashes { hashes, .. }) => Some(hashes),
            _ => None,
        })
        .flatten()
        .collect();
    let before = content_hash(&Content {
        channel: "Lobby",
        sender_name: "user3",
        sender_cert_hash: Some(&cert(3)),
        sent_at: seen_joining - 500,
        body: "before",
    });
    assert_eq!(hashes, [before]);
}

#[test]
fn unsolicited_and_tampered_data_is_ignored() {
    let mut net = Net::new(&[1, 2]);
    net.place(2, &[LOBBY]);
    // Data nobody asked for.
    let stream = wire::encode_messages(&[WireMessage {
        ts: START - 1000,
        n: "evil".into(),
        h: None,
        b: "spam".into(),
        k: None,
        edited: None,
        second_hand: false,
    }]);
    for packet in wire::chunk_stream(1, &stream)
        .into_iter()
        .chain(wire::chunk_hashes(1, &[[1; 8]]))
        .chain([Packet::Availability {
            req: 1,
            channel: LOBBY,
            count: 5,
            oldest: 0,
            newest: 1,
            now: None,
        }])
    {
        net.deliver(1, &[2], &wire::encode(&packet));
    }
    net.run(1000);
    assert!(net.synced(2).is_empty());
    assert!(net.stored(2, LOBBY).is_empty());

    // A holder that sends something other than what its hash promised.
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    net.hold(1, LOBBY, 3, START - 5000, "genuine");
    net.place(2, &[LOBBY]);
    let fetch_req = loop {
        net.run(100);
        let fetch = net.log.iter().find_map(|(_, _, p)| match p {
            Packet::Fetch { req, .. } => Some(*req),
            _ => None,
        });
        if let Some(req) = fetch {
            break req;
        }
        assert!(net.now < START + 10_000, "no fetch sent");
    };
    // The genuine answer never leaves the holder.
    net.node(1).core = Core::new(1, net.now);
    let forged = wire::encode_messages(&[WireMessage {
        ts: START - 5000,
        n: "user3".into(),
        h: Some(cert(3)),
        b: "forged".into(),
        k: None,
        edited: None,
        second_hand: false,
    }]);
    for packet in wire::chunk_stream(fetch_req, &forged) {
        net.deliver(1, &[2], &wire::encode(&packet));
    }
    assert!(net.synced(2).is_empty());
}

#[test]
fn requests_and_sending_are_rate_limited() {
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    net.place(2, &[LOBBY]);
    net.hold(1, LOBBY, 3, START - 5000, "x");
    let request = wire::encode(&Packet::AvailabilityRequest {
        req: 5,
        channel: LOBBY,
        from: 0,
        to: START,
    });
    for _ in 0..50 {
        net.deliver(2, &[1], &request);
    }
    let later = net.now + 60_000;
    let answers = net.node(1).core.take_outgoing(later).len();
    assert_eq!(answers, 6, "per-person request budget");

    let mut core = Core::new(1, START);
    let env = &net.nodes[&1].env;
    core.user_seen(env, 1, "me", None, LOBBY, [], START);
    core.user_seen(env, 2, "other", None, LOBBY, [], START);
    for _ in 0..20 {
        core.on_packet(env, 2, &request, START);
    }
    let first = core.take_outgoing(START).len();
    assert!(first <= 10, "burst {first}");
}

#[test]
fn load_earlier_needs_a_live_channel_and_reaches_before_the_given_time() {
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    net.place(2, &[LOBBY]);
    net.run(5000);
    net.hold(1, LOBBY, 3, START - 10_000, "older");
    net.hold(1, LOBBY, 3, START - 2_000, "newer");
    assert_eq!(net.request(2, RAID, None), Err(RequestError::NotLive));
    net.request(2, LOBBY, Some(START - 5_000)).expect("request");
    net.run(5000);
    let got: HashMap<_, _> = net
        .synced(2)
        .into_iter()
        .map(|m| (m.body, m.synced_from))
        .collect();
    assert_eq!(got.len(), 1);
    assert!(got.contains_key("older"));
}

#[test]
fn copies_stamped_seconds_apart_by_skewed_clocks_are_not_duplicated() {
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    let t = START - 60_000;
    // Holder 1's clock runs 3 s ahead of the joiner's.
    net.hold(1, LOBBY, 9, t + 3_000, "<b>seen</b> by both");
    net.hold(1, LOBBY, 9, t + 20_000, "only at 1");
    net.hold(2, LOBBY, 9, t, "seen by both");
    // Same text, but too far apart to be the same message.
    net.hold(1, LOBBY, 9, t + 40_000, "again");
    net.hold(2, LOBBY, 9, t + 30_000, "again");

    net.place(2, &[LOBBY]);
    net.run(10_000);

    let synced = net.synced(2);
    let mut got = bodies(&synced);
    got.sort_unstable();
    assert_eq!(got, ["again", "only at 1"]);
}

#[test]
fn skewed_holders_deliver_each_message_once_but_keep_repeats() {
    let mut net = Net::new(&[1, 2, 3]);
    net.place(1, &[LOBBY]);
    net.place(3, &[LOBBY]);
    let t = START - 60_000;
    for (i, body) in ["a", "b", "ok", "ok"].iter().enumerate() {
        let at = t + i64::try_from(i).unwrap_or(0) * 2_000;
        net.hold(1, LOBBY, 9, at, body);
        // Holder 3's clock runs 4 s behind holder 1's.
        net.hold(3, LOBBY, 9, at - 4_000, body);
    }

    net.place(2, &[LOBBY]);
    net.run(15_000);

    let synced = net.synced(2);
    let mut got = bodies(&synced);
    got.sort_unstable();
    assert_eq!(
        got,
        ["a", "b", "ok", "ok"],
        "one copy each, the repeat kept"
    );
    assert_eq!(net.stored(2, LOBBY).len(), 4);
}

#[test]
fn a_holder_with_a_slow_clock_brings_no_duplicates_and_its_times_are_corrected() {
    // Holder 1's clock runs 19.5 s slow: every message it holds is stamped 19.5 s earlier
    // than the joiner's copy of it, far beyond `SKEW_MS`.
    const SLOW: i64 = -19_500;
    let mut net = Net::with_clocks(&[1, 2], &[(1, SLOW)]);
    net.place(1, &[LOBBY]);
    let t = START - 60_000;
    net.hold(1, LOBBY, 9, t + SLOW, "seen by both");
    net.hold(2, LOBBY, 9, t, "seen by both");
    net.hold(1, LOBBY, 9, t + 20_000 + SLOW, "only at 1");

    net.place(2, &[LOBBY]);
    net.run(10_000);

    assert_eq!(bodies(&net.synced(2)), ["only at 1"]);
    let stored = net.stored(2, LOBBY);
    let mut got: Vec<&str> = stored.iter().map(|(_, body)| body.as_str()).collect();
    got.sort_unstable();
    assert_eq!(got, ["only at 1", "seen by both"]);
    let (at, _) = stored
        .iter()
        .find(|(_, body)| body == "only at 1")
        .expect("synced message");
    // Stored by the joiner's clock (give or take the summary's way through the server).
    assert!((at - (t + 20_000)).abs() <= 1_000, "stored at {at}");
}

#[test]
fn holders_with_different_clocks_deliver_each_message_once() {
    // Holder 1's clock runs 30 s fast, holder 3's is right; the joiner missed everything.
    let mut net = Net::with_clocks(&[1, 2, 3], &[(1, 30_000)]);
    net.place(1, &[LOBBY]);
    net.place(3, &[LOBBY]);
    let t = START - 120_000;
    for (i, body) in ["a", "b", "ok", "ok"].iter().enumerate() {
        let at = t + i64::try_from(i).unwrap_or(0) * 10_000;
        net.hold(1, LOBBY, 9, at + 30_000, body);
        net.hold(3, LOBBY, 9, at, body);
    }

    net.place(2, &[LOBBY]);
    net.run(15_000);

    let mut got: Vec<(UnixMillis, String)> = net.stored(2, LOBBY);
    got.sort_unstable();
    let bodies: Vec<&str> = got.iter().map(|(_, body)| body.as_str()).collect();
    assert_eq!(
        bodies,
        ["a", "b", "ok", "ok"],
        "one copy each, the repeat kept"
    );
    for (i, (at, _)) in got.iter().enumerate() {
        let expected = t + i64::try_from(i).unwrap_or(0) * 10_000;
        assert!((at - expected).abs() <= 1_000, "{at} instead of {expected}");
    }
}

#[test]
fn a_holder_leaving_mid_transfer_hands_its_share_to_another() {
    let mut net = Net::new(&[1, 2, 3]);
    net.place(1, &[LOBBY]);
    net.place(3, &[LOBBY]);
    for i in 0..6 {
        let t = START - 60_000 + i * 1000;
        let body = format!("m{i}");
        net.hold(1, LOBBY, 9, t, &body);
        net.hold(3, LOBBY, 9, t, &body);
    }
    net.place(2, &[LOBBY]);
    let mut waited = 0;
    while net.fetches(2, 3) == 0 {
        assert!(waited < 10_000, "holder 3 was never asked");
        net.run(100);
        waited += 100;
    }
    // Holder 3 disconnects before sending anything.
    net.nodes.remove(&3);
    for node in net.nodes.values_mut() {
        node.core.user_left(3);
    }
    net.run(15_000);

    let synced = net.synced(2);
    let mut got = bodies(&synced);
    got.sort_unstable();
    assert_eq!(got, ["m0", "m1", "m2", "m3", "m4", "m5"]);
    assert!(
        synced
            .iter()
            .all(|m| m.synced_from.as_deref() == Some("user1"))
    );
    assert_eq!(net.fetches(2, 1), 2, "the share of 3 came from 1");
    assert_eq!(net.finished(2, LOBBY), Some(6));
}

#[test]
fn a_silent_holder_times_out_and_its_share_is_fetched_elsewhere() {
    let mut net = Net::new(&[1, 2, 3]);
    net.place(1, &[LOBBY]);
    net.place(3, &[LOBBY]);
    for i in 0..4 {
        let t = START - 60_000 + i * 1000;
        let body = format!("m{i}");
        net.hold(1, LOBBY, 9, t, &body);
        net.hold(3, LOBBY, 9, t, &body);
    }
    net.place(2, &[LOBBY]);
    let mut waited = 0;
    while net.fetches(2, 3) == 0 {
        assert!(waited < 10_000, "holder 3 was never asked");
        net.run(100);
        waited += 100;
    }
    // Holder 3 stays connected but stops answering.
    let silent = net.nodes.remove(&3).expect("node 3");
    net.run(40_000);
    net.nodes.insert(3, silent);

    let mut got: Vec<String> = net.synced(2).into_iter().map(|m| m.body).collect();
    got.sort_unstable();
    assert_eq!(got, ["m0", "m1", "m2", "m3"]);
    assert_eq!(net.finished(2, LOBBY), Some(4));
}

#[test]
fn the_code_language_marker_survives_the_sync_round_trip() {
    // Issue #112: the language of a ``` block travels as a data attribute on the <pre>.
    let body = "<pre data-mumcord-lang=\"sql\"><code>SELECT 1;\n</code></pre>";
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    net.hold(1, LOBBY, 3, START - 60_000, body);
    net.place(2, &[LOBBY]);
    net.run(10_000);

    assert_eq!(bodies(&net.synced(2)), [body]);
    // What the UI reads after a restart: the copy in the local database.
    let stored: Vec<String> = net.stored(2, LOBBY).into_iter().map(|(_, b)| b).collect();
    assert_eq!(stored, [body]);
}

/// Node 2 synced three lobby messages from node 1 and then cleared its history with `clear`.
/// Returns when it cleared.
fn synced_then_cleared(
    net: &mut Net,
    clear: impl FnOnce(&Store, ServerId, UnixMillis),
) -> UnixMillis {
    net.place(1, &[LOBBY]);
    for (i, body) in ["one", "two", "three"].iter().enumerate() {
        net.hold(
            1,
            LOBBY,
            3,
            START - 60_000 + i64::try_from(i).unwrap_or(0) * 1000,
            body,
        );
    }
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(net.stored(2, LOBBY).len(), 3);
    let cleared = net.now;
    let node = net.node(2);
    clear(&node.env.store(), node.env.server, cleared);
    assert!(net.stored(2, LOBBY).is_empty());
    cleared
}

#[test]
fn cleared_history_does_not_come_back_through_the_sync() {
    let clears: [fn(&Store, ServerId, UnixMillis); 3] = [
        |store, server, at| {
            store
                .clear_conversation_history(server, &Conversation::Channel("Lobby".into()), at)
                .expect("clear channel");
        },
        |store, server, at| {
            store
                .clear_server_history(server, at)
                .expect("clear server")
        },
        |store, _, at| store.clear_all_history(at).expect("clear all"),
    ];
    for clear in clears {
        let mut net = Net::new(&[1, 2]);
        let cleared = synced_then_cleared(&mut net, clear);
        net.log.clear();
        // Sent while node 2 was away: new to it, so it is synced.
        net.place(2, &[ROOT]);
        net.hold(1, LOBBY, 3, cleared + 10_000, "after the clear");
        net.run(20_000);
        net.place(2, &[LOBBY]);
        net.run(10_000);

        let stored: Vec<_> = net.stored(2, LOBBY).into_iter().map(|(_, b)| b).collect();
        assert_eq!(stored, ["after the clear"]);
        let asked = net.lowest_from(2).expect("asked again");
        assert!(asked > cleared, "the request starts after the clear");
    }
}

#[test]
fn holders_that_ignore_the_range_cannot_bring_cleared_messages_back() {
    let mut net = Net::new(&[1, 2]);
    net.node(1).ignores_from = true;
    let lobby = Conversation::Channel("Lobby".into());
    let cleared = synced_then_cleared(&mut net, |store, server, at| {
        store
            .clear_conversation_history(server, &lobby, at)
            .expect("clear");
    });
    // A copy stamped by a holder whose clock runs a little ahead.
    net.hold(1, LOBBY, 3, cleared + 2000, "skewed copy");
    net.rejoin_lobby(2, 20_000);
    assert!(net.stored(2, LOBBY).is_empty());
}

#[test]
fn clearing_during_a_sync_drops_what_is_still_arriving() {
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    net.hold(1, LOBBY, 3, START - 5000, "old");
    net.place(2, &[LOBBY]);
    while net.fetches(2, 1) == 0 {
        net.run(100);
        assert!(net.now < START + 10_000, "no fetch sent");
    }
    let now = net.now;
    let node = net.node(2);
    node.env
        .store()
        .clear_conversation_history(node.env.server, &Conversation::Channel("Lobby".into()), now)
        .expect("clear");
    net.run(10_000);
    assert!(net.stored(2, LOBBY).is_empty());
    assert!(net.synced(2).is_empty());
}

#[test]
fn messages_the_automatic_deletion_would_remove_are_not_synced() {
    const DAY: i64 = 24 * 60 * 60 * 1000;
    let mut net = Net::new(&[1, 2]);
    net.node(2).env.max_age_days = Some(1);
    net.place(1, &[LOBBY]);
    net.hold(1, LOBBY, 3, START - 2 * DAY, "two days old");
    net.hold(1, LOBBY, 3, START - DAY / 2, "half a day old");
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(bodies(&net.synced(2)), ["half a day old"]);
    let asked = net.lowest_from(2).expect("asked");
    assert!(
        asked >= START - DAY,
        "the request stays inside the retention window"
    );
}

#[test]
fn holders_answer_only_from_the_requested_start() {
    // How clients answer `from` since FR-1.60: a raised start is honored by every version, so
    // a cleared channel needs no new request field.
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    net.run(1000);
    net.place(2, &[LOBBY]);
    net.hold(1, LOBBY, 3, START - 5000, "before the start");
    net.hold(1, LOBBY, 3, START - 1000, "after the start");
    let request = br#"{"v":1,"t":"hreq","r":77,"c":1,"from":1699999997000,"to":1700000001000}"#;
    net.deliver(2, &[1], request);
    let later = net.now + 1000;
    let hashes: Vec<_> = net
        .node(1)
        .core
        .take_outgoing(later)
        .iter()
        .filter_map(|(_, _, d)| match wire::decode(d) {
            Ok(Packet::Hashes { hashes, .. }) => Some(hashes),
            _ => None,
        })
        .flatten()
        .collect();
    let after = content_hash(&Content {
        channel: "Lobby",
        sender_name: "user3",
        sender_cert_hash: Some(&cert(3)),
        sent_at: START - 1000,
        body: "after the start",
    });
    assert_eq!(hashes, [after]);
}

// Paging without the 7-day start (spec 16, phase A).

const DAY: i64 = 24 * 60 * 60 * 1000;

#[test]
fn the_requester_names_no_seven_day_start_but_a_client_still_shares_only_seven_days() {
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    net.hold(1, LOBBY, 3, START - 10 * DAY, "ten days old");
    net.hold(1, LOBBY, 3, START - 3 * DAY, "three days old");
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(net.lowest_from(2), Some(0), "asked without a start");
    assert_eq!(bodies(&net.synced(2)), ["three days old"]);
    // Asking for more explicitly changes nothing: the holder clamps every request.
    assert_eq!(net.load_earlier(2), (0, HistorySyncEnd::Exhausted));
    assert_eq!(net.stored(2, LOBBY).len(), 1);
}

#[test]
fn a_holder_without_a_limit_is_paged_beyond_seven_days() {
    let mut net = Net::new(&[1, 2]);
    net.node(1).core.share_everything();
    net.place(1, &[LOBBY]);
    net.hold(1, LOBBY, 3, START - 400 * DAY, "over a year old");
    net.hold(1, LOBBY, 3, START - 10 * DAY, "ten days old");
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(
        bodies(&net.synced(2)),
        ["over a year old", "ten days old"],
        "in order"
    );
    assert_eq!(net.ends(2, LOBBY), [(2, HistorySyncEnd::Exhausted)]);
}

#[test]
fn load_earlier_pages_through_more_than_one_page_to_the_end() {
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    net.hold_many(1, 1200, START - 60_000, "m");
    net.place(2, &[LOBBY]);
    net.run(120_000);
    assert_eq!(net.ends(2, LOBBY), [(500, HistorySyncEnd::More)]);
    let newest: Vec<String> = (700..1200).map(|i| format!("m{i}")).collect();
    assert_eq!(bodies(&net.synced(2)), newest, "the newest page first");

    // A page starts at the oldest millisecond of the one before, so that message is listed
    // again and one fewer is new.
    assert_eq!(net.load_earlier(2), (499, HistorySyncEnd::More));
    assert_eq!(net.load_earlier(2), (201, HistorySyncEnd::Exhausted));
    let stored = net.stored(2, LOBBY);
    let all: Vec<String> = (0..1200).map(|i| format!("m{i}")).collect();
    assert_eq!(
        stored.iter().map(|(_, b)| b.clone()).collect::<Vec<_>>(),
        all,
        "everything, in order, each once"
    );
    // The end is final until someone new connects.
    assert_eq!(net.load_earlier(2), (0, HistorySyncEnd::Exhausted));
    assert_eq!(net.stored(2, LOBBY).len(), 1200);
}

#[test]
fn a_page_that_is_already_here_is_skipped_and_the_gap_below_is_filled() {
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    net.hold_many(1, 1100, START - 60_000, "m");
    // The requester kept the oldest messages from an earlier visit.
    for i in 0..50 {
        net.hold(
            2,
            LOBBY,
            3,
            START - 60_000 - (1099 - i) * 1000,
            &format!("m{i}"),
        );
    }
    net.place(2, &[LOBBY]);
    net.run(120_000);
    assert_eq!(net.ends(2, LOBBY), [(500, HistorySyncEnd::More)]);
    // The next page lies between the first one and what was kept, not below the oldest
    // message shown.
    assert_eq!(net.load_earlier(2), (499, HistorySyncEnd::More));
    // The last page holds the 50 kept messages and the 51 still missing.
    assert_eq!(net.load_earlier(2), (51, HistorySyncEnd::Exhausted));
    let stored = net.stored(2, LOBBY);
    let all: Vec<String> = (0..1100).map(|i| format!("m{i}")).collect();
    assert_eq!(
        stored.iter().map(|(_, b)| b.clone()).collect::<Vec<_>>(),
        all
    );
}

#[test]
fn a_page_of_known_messages_only_goes_on_to_the_next_one_by_itself() {
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    net.hold_many(1, 1100, START - 60_000, "m");
    // The requester already has the two newest pages.
    for i in 100..1100 {
        net.hold(
            2,
            LOBBY,
            3,
            START - 60_000 - (1099 - i) * 1000,
            &format!("m{i}"),
        );
    }
    net.place(2, &[LOBBY]);
    net.run(60_000);
    assert_eq!(net.ends(2, LOBBY), [(0, HistorySyncEnd::More)]);
    // One click walks past the second known page and brings the 100 missing messages.
    assert_eq!(net.load_earlier(2), (100, HistorySyncEnd::Exhausted));
    assert_eq!(net.stored(2, LOBBY).len(), 1100);
}

#[test]
fn a_sparse_holder_reaching_further_back_leaves_no_gap() {
    let mut net = Net::new(&[1, 2, 4]);
    net.place(1, &[LOBBY]);
    net.place(4, &[LOBBY]);
    net.hold_many(1, 700, START - 60_000, "dense");
    // Older than everything the dense holder has, and fewer than a page.
    net.hold_many(4, 10, START - DAY, "sparse");
    net.place(2, &[LOBBY]);
    net.run(120_000);
    let mut pages = 0;
    while net.ends(2, LOBBY).last().map(|(_, end)| end.clone()) == Some(HistorySyncEnd::More) {
        net.load_earlier(2);
        pages += 1;
        assert!(pages < 5, "paging ends");
    }
    assert_eq!(
        net.ends(2, LOBBY).last().map(|(_, end)| end.clone()),
        Some(HistorySyncEnd::Exhausted)
    );
    let stored = net.stored(2, LOBBY);
    assert_eq!(stored.len(), 710, "nothing skipped, nothing twice");
    assert!(stored.windows(2).all(|w| w[0].0 <= w[1].0), "time order");
}

#[test]
fn the_own_deletion_window_ends_load_earlier_with_its_own_state() {
    let mut net = Net::new(&[1, 2]);
    net.node(2).env.max_age_days = Some(3);
    net.place(1, &[LOBBY]);
    net.hold(1, LOBBY, 3, START - 5 * DAY, "five days old");
    net.hold(1, LOBBY, 3, START - DAY, "one day old");
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(bodies(&net.synced(2)), ["one day old"]);
    assert_eq!(
        net.load_earlier(2),
        (0, HistorySyncEnd::OwnLimit { days: 3 })
    );
    assert!(net.lowest_from(2).expect("asked") >= START - 3 * DAY);
    assert_eq!(net.stored(2, LOBBY).len(), 1);
}

#[test]
fn clearing_ends_load_earlier_as_nothing_older_not_as_the_own_limit() {
    let mut net = Net::new(&[1, 2]);
    net.node(2).env.max_age_days = Some(3);
    net.place(1, &[LOBBY]);
    net.hold(1, LOBBY, 3, START - DAY, "one day old");
    net.place(2, &[LOBBY]);
    net.run(10_000);
    let server = net.nodes[&2].env.server;
    let now = net.now;
    net.node(2)
        .env
        .store()
        .clear_conversation_history(server, &Conversation::Channel("Lobby".into()), now)
        .expect("clear");
    assert_eq!(net.load_earlier(2), (0, HistorySyncEnd::Exhausted));
    assert!(net.stored(2, LOBBY).is_empty());
}

#[test]
fn load_earlier_is_offered_again_when_someone_new_connects() {
    let mut net = Net::new(&[1, 2, 4]);
    // Session 4 connects later.
    net.node(2).core.user_left(4);
    net.place(1, &[LOBBY]);
    net.hold(1, LOBBY, 3, START - DAY, "from the first holder");
    net.hold(4, LOBBY, 3, START - 2 * DAY, "from the newcomer");
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(net.load_earlier(2), (0, HistorySyncEnd::Exhausted));
    net.place(4, &[ROOT]);
    assert_eq!(
        net.ends(2, LOBBY).last(),
        Some(&(0, HistorySyncEnd::More)),
        "the button comes back"
    );
    assert_eq!(net.load_earlier(2), (1, HistorySyncEnd::Exhausted));
    assert_eq!(net.stored(2, LOBBY).len(), 2);
}

#[test]
fn a_page_every_holder_refuses_ends_as_failed() {
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    net.hold(1, LOBBY, 3, START - DAY, "kept back");
    net.place(2, &[LOBBY]);
    // The holder offers its messages, then stops sharing before the list is asked for.
    // (The sync of the root channel both were placed in comes first.)
    net.run(2500);
    net.node(1).env.sharing = false;
    net.run(20_000);
    assert_eq!(net.ends(2, LOBBY), [(0, HistorySyncEnd::Failed)]);
    net.node(1).env.sharing = true;
    assert_eq!(net.load_earlier(2), (1, HistorySyncEnd::Exhausted));
}

#[test]
fn a_running_page_names_its_largest_holder_and_counts_what_arrived() {
    let mut net = Net::new(&[1, 2, 4]);
    net.place(1, &[LOBBY]);
    net.place(4, &[LOBBY]);
    net.hold_many(1, 3, START - 60_000, "a");
    net.hold_many(4, 2, START - 90_000, "b");
    net.place(2, &[LOBBY]);
    net.run(20_000);
    let running: Vec<(u32, Option<String>)> = net.nodes[&2]
        .events
        .iter()
        .filter_map(|e| match e {
            EngineEvent::HistorySyncStatus {
                running: true,
                added,
                holder,
                ..
            } => Some((*added, holder.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(running.first(), Some(&(0, None)), "looking for holders");
    assert!(running.contains(&(0, Some("user1".into()))));
    assert_eq!(running.last(), Some(&(5, Some("user1".into()))));
}

#[test]
fn pages_clicked_quickly_wait_for_the_holders_request_budget() {
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    // Short pages: the transfer itself does not slow the clicks down.
    net.hold_many(1, 3000, START - 60_000, "m");
    for i in 500..3000 {
        net.hold(
            2,
            LOBBY,
            3,
            START - 60_000 - (2999 - i) * 1000,
            &format!("m{i}"),
        );
    }
    net.place(2, &[LOBBY]);
    net.run(10_000);
    // Five known pages lie above the missing messages: more requests than a holder's burst
    // allows. A holder out of budget stays silent, which would end the paging early.
    assert_eq!(net.load_earlier(2), (495, HistorySyncEnd::More));
    assert_eq!(net.load_earlier(2), (5, HistorySyncEnd::Exhausted));
    assert_eq!(net.stored(2, LOBBY).len(), 3000);
}

// Locked channels (issue #382).

/// Packets `from` sent to `to`.
fn sent(net: &Net, from: u32, to: u32) -> Vec<Packet> {
    net.log
        .iter()
        .filter(|(f, t, _)| *f == from && t == &[to])
        .map(|(_, _, p)| p.clone())
        .collect()
}

fn hash_lists(net: &Net, from: u32, to: u32) -> usize {
    sent(net, from, to)
        .iter()
        .filter(|p| matches!(p, Packet::Hashes { .. }))
        .count()
}

/// A raid channel only members may enter; user 1 is inside and holds a message.
fn locked_raid(sessions: &[u32]) -> Net {
    let mut net = Net::new(sessions);
    net.lock(RAID);
    net.place_in(1, RAID, &[]);
    net.hold(1, RAID, 3, START - 5000, "secret");
    net.run(1000);
    net
}

#[test]
fn listeners_of_a_locked_channel_get_no_history() {
    let mut net = locked_raid(&[1, 2]);
    net.place_in(2, ROOT, &[RAID]); // in ROOT, listening to RAID
    net.run(5000);
    assert!(net.synced(2).is_empty());
    assert_eq!(net.fetches(1, 2), 0);

    // Even when asked directly, the holder neither summarizes nor lists anything.
    let request = |req| {
        wire::encode(&Packet::HashRequest {
            req,
            channel: RAID,
            from: 0,
            to: START + 10_000,
        })
    };
    net.deliver(2, &[1], &request(90));
    net.deliver(
        2,
        &[1],
        &wire::encode(&Packet::AvailabilityRequest {
            req: 91,
            channel: RAID,
            from: 0,
            to: START + 10_000,
        }),
    );
    net.run(2000);
    assert_eq!(hash_lists(&net, 1, 2), 0);
    assert!(
        !sent(&net, 1, 2)
            .iter()
            .any(|p| matches!(p, Packet::Availability { .. }))
    );
}

#[test]
fn a_member_entering_a_locked_channel_gets_its_earlier_history() {
    let mut net = locked_raid(&[1, 2]);
    net.place_in(2, ROOT, &[RAID]);
    net.run(3000);
    net.hold(1, RAID, 3, net.now - 500, "while following");
    net.place_in(2, RAID, &[]);
    net.run(5000);
    // History from before following; what arrived live while following is not synced.
    assert_eq!(bodies(&net.synced(2)), ["secret"]);
}

#[test]
fn a_requester_leaving_the_locked_channel_before_the_fetch_gets_nothing() {
    let mut net = locked_raid(&[1, 2]);
    net.place_in(2, RAID, &[]);
    while hash_lists(&net, 1, 2) == 0 {
        assert!(net.now < START + 20_000, "no hash list");
        net.run(100);
    }
    // Steps out (still listening) before its `get` reaches the holder.
    net.place_in(2, ROOT, &[RAID]);
    net.run(5000);
    assert!(net.synced(2).is_empty());
    assert!(
        !sent(&net, 1, 2)
            .iter()
            .any(|p| matches!(p, Packet::Part { .. }))
    );
}

#[test]
fn a_sub_channel_of_a_locked_channel_is_locked_too() {
    let mut net = Net::new(&[1, 2]);
    net.lock(RAID);
    net.place_in(1, SQUAD, &[]);
    net.hold(1, SQUAD, 3, START - 5000, "squad secret");
    net.run(1000);
    net.place_in(2, ROOT, &[SQUAD]);
    net.run(5000);
    assert!(net.synced(2).is_empty());
    assert_eq!(net.fetches(2, 1), 0);
    net.place_in(2, SQUAD, &[]);
    net.run(5000);
    assert_eq!(bodies(&net.synced(2)), ["squad secret"]);
}

#[test]
fn following_a_locked_channel_asks_for_nothing() {
    let mut net = locked_raid(&[1, 2]);
    net.place_in(2, ROOT, &[RAID]);
    net.run(5000);
    let asked_raid = net
        .log
        .iter()
        .any(|(f, _, p)| *f == 2 && matches!(p, Packet::AvailabilityRequest { channel: RAID, .. }));
    assert!(!asked_raid);
    assert_eq!(net.request(2, RAID, None), Err(RequestError::Locked));
    // An open channel followed the same way still works.
    assert_eq!(net.request(2, ROOT, None), Ok(()));
}

#[test]
fn members_holding_the_password_prove_it_and_get_the_history() {
    let mut net = locked_raid(&[1, 2]);
    net.tokens(1, &["pw"]);
    net.tokens(2, &["other", "pw"]);
    net.place_in(2, RAID, &[]);
    net.run(5000);
    assert_eq!(bodies(&net.synced(2)), ["secret"]);
    assert!(
        sent(&net, 1, 2)
            .iter()
            .any(|p| matches!(p, Packet::Challenge { channel: RAID, .. }))
    );
    let proof = sent(&net, 2, 1)
        .into_iter()
        .find(|p| matches!(p, Packet::Proof { .. }))
        .expect("proof");
    let Packet::Proof { macs, .. } = &proof else {
        unreachable!();
    };
    assert_eq!(macs.len(), 2, "one proof per token");

    // Replaying the proof gets nothing: the nonce is used up.
    let lists = hash_lists(&net, 1, 2);
    net.deliver(2, &[1], &wire::encode(&proof));
    net.run(2000);
    assert_eq!(hash_lists(&net, 1, 2), lists);
}

#[test]
fn a_wrong_password_gets_nothing() {
    let mut net = locked_raid(&[1, 2]);
    net.tokens(1, &["pw"]);
    net.tokens(2, &["guess"]);
    net.place_in(2, RAID, &[]);
    net.run(5000);
    assert!(net.synced(2).is_empty());
    assert_eq!(hash_lists(&net, 1, 2), 0);
    assert!(
        sent(&net, 1, 2)
            .iter()
            .any(|p| matches!(p, Packet::Deny { .. }))
    );
}

#[test]
fn a_member_without_any_password_gets_nothing_from_a_password_holder() {
    let mut net = locked_raid(&[1, 2]);
    net.tokens(1, &["pw"]);
    net.place_in(2, RAID, &[]);
    net.run(5000);
    assert!(net.synced(2).is_empty());
    assert_eq!(net.finished(2, RAID), Some(0), "gives up at once");
}

#[test]
fn a_holder_whose_password_stopped_working_does_not_answer() {
    let mut net = locked_raid(&[1, 2]);
    net.tokens(1, &["pw"]);
    net.tokens(2, &["pw"]);
    // The password was changed on the server: the own Enter is gone for the holder.
    net.node(1).env.no_entry.insert(RAID);
    net.place_in(2, RAID, &[]);
    net.run(5000);
    assert!(net.synced(2).is_empty());
    assert_eq!(hash_lists(&net, 1, 2), 0);
}

#[test]
fn a_holder_without_tokens_answers_members_on_presence() {
    let mut net = locked_raid(&[1, 2]);
    net.tokens(2, &["pw"]);
    net.place_in(2, RAID, &[]);
    net.run(5000);
    assert_eq!(bodies(&net.synced(2)), ["secret"]);
    assert!(
        !sent(&net, 1, 2)
            .iter()
            .any(|p| matches!(p, Packet::Challenge { .. }))
    );
}

/// A scripted requester `session` inside the raid channel asks holder 1 for hashes and gets
/// its challenge.
fn challenged(net: &mut Net, session: u32, req: u32) -> super::proof::Nonce {
    net.place_in(session, RAID, &[]);
    net.deliver(
        session,
        &[1],
        &wire::encode(&Packet::HashRequest {
            req,
            channel: RAID,
            from: 0,
            to: net.now,
        }),
    );
    net.run(500);
    sent(net, 1, session)
        .into_iter()
        .rev()
        .find_map(|p| match p {
            Packet::Challenge { req: r, nonce, .. } if r == req => Some(nonce),
            _ => None,
        })
        .expect("challenge")
}

fn proof_packet(session: u32, req: u32, nonce: &super::proof::Nonce) -> Vec<u8> {
    let macs = super::proof::prove(&["pw".to_owned()], nonce, RAID, &cert(session), &cert(1));
    wire::encode(&Packet::Proof { req, macs })
}

#[test]
fn a_valid_proof_after_the_nonce_expired_gets_nothing() {
    let mut net = locked_raid(&[1]);
    net.tokens(1, &["pw"]);
    let nonce = challenged(&mut net, 9, 1);
    net.run(11_000);
    net.deliver(9, &[1], &proof_packet(9, 1, &nonce));
    net.run(1000);
    assert_eq!(hash_lists(&net, 1, 9), 0);

    // The same in time is answered.
    let nonce = challenged(&mut net, 9, 2);
    net.deliver(9, &[1], &proof_packet(9, 2, &nonce));
    net.run(1000);
    assert_eq!(hash_lists(&net, 1, 9), 1);
}

#[test]
fn a_proof_made_for_another_requester_gets_nothing() {
    let mut net = locked_raid(&[1]);
    net.tokens(1, &["pw"]);
    let nonce_9 = challenged(&mut net, 9, 1);
    let nonce_8 = challenged(&mut net, 8, 1);
    // 8 sends 9's proof, for its own request and as if it were 9's.
    let stolen = proof_packet(9, 1, &nonce_9);
    net.deliver(8, &[1], &stolen);
    net.run(1000);
    assert_eq!(hash_lists(&net, 1, 8), 0);
    // 9's own challenge was not touched by that and still works; 8's is used up.
    net.deliver(9, &[1], &stolen);
    net.deliver(8, &[1], &proof_packet(8, 1, &nonce_8));
    net.run(1000);
    assert_eq!(hash_lists(&net, 1, 9), 1);
    assert_eq!(hash_lists(&net, 1, 8), 0);
}

#[test]
fn proofs_go_only_to_holders_inside_the_channel() {
    let mut net = Net::new(&[2]);
    net.lock(RAID);
    net.tokens(2, &["pw"]);
    // 9 only listens to the raid channel and pretends to hold it.
    net.place_in(9, ROOT, &[RAID]);
    net.place_in(2, RAID, &[]);
    // After the root channel's discovery, the raid channel's.
    net.run(2000);
    let req = net
        .log
        .iter()
        .find_map(|(f, _, p)| match p {
            Packet::AvailabilityRequest {
                req, channel: RAID, ..
            } if *f == 2 => Some(*req),
            _ => None,
        })
        .expect("asked");
    let offer = wire::encode(&Packet::Availability {
        req,
        channel: RAID,
        count: 5,
        oldest: START - 9000,
        newest: START - 1000,
        now: None,
    });
    net.deliver(9, &[2], &offer);
    net.run(2000);
    let hreq = sent(&net, 2, 9)
        .into_iter()
        .find_map(|p| match p {
            Packet::HashRequest { req, .. } => Some(req),
            _ => None,
        })
        .expect("hash request");
    net.deliver(
        9,
        &[2],
        &wire::encode(&Packet::Challenge {
            req: hreq,
            channel: RAID,
            nonce: [7; 16],
        }),
    );
    net.run(1000);
    assert!(
        !sent(&net, 2, 9)
            .iter()
            .any(|p| matches!(p, Packet::Proof { .. }))
    );
}

#[test]
fn locks_are_inherited_from_parents_and_unknown_channels_count_as_locked() {
    use mumble_client_protocol::{Channel, ServerState};
    let mut s = ServerState::default();
    for (id, parent) in [(ROOT, None), (RAID, Some(ROOT)), (SQUAD, Some(RAID))] {
        s.channels.insert(
            id,
            Channel {
                id,
                parent,
                ..Channel::default()
            },
        );
    }
    assert!(!super::channel_locked(&s, SQUAD));
    s.channels.get_mut(&RAID).expect("raid").is_enter_restricted = true;
    assert!(super::channel_locked(&s, SQUAD));
    assert!(!super::channel_locked(&s, ROOT));
    assert!(super::channel_locked(&s, 42));
    s.channels.get_mut(&ROOT).expect("root").is_enter_restricted = true;
    assert!(
        super::channel_locked(&s, LOBBY),
        "unknown, and the root is locked"
    );
    // A cyclic tree from a broken server ends as locked instead of looping.
    s.channels.get_mut(&ROOT).expect("root").is_enter_restricted = false;
    s.channels.get_mut(&RAID).expect("raid").is_enter_restricted = false;
    s.channels.get_mut(&ROOT).expect("root").parent = Some(SQUAD);
    assert!(super::channel_locked(&s, SQUAD));
}

/// A noisy PNG of a few KiB (fits the body limit inline too, so old peers get it as well).
fn noisy_png(seed: u32) -> Vec<u8> {
    let image = image::RgbImage::from_fn(36, 36, |x, y| {
        let v = (x * 7919 + y * 104_729 + seed * 31).wrapping_mul(2_654_435_761);
        image::Rgb([(v >> 8) as u8, (v >> 16) as u8, (v >> 24) as u8])
    });
    let mut bytes = Vec::new();
    image
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .expect("png");
    bytes
}

fn inline(png: &[u8]) -> String {
    format!(
        "<img src=\"data:image/png;base64,{}\">",
        crate::people::base64(png)
    )
}

/// Bytes of all `part` packets `from` sent to `to`.
fn part_bytes(net: &Net, from: u32, to: u32) -> usize {
    sent(net, from, to)
        .iter()
        .map(|p| match p {
            Packet::Part { data, .. } => data.len(),
            _ => 0,
        })
        .sum()
}

/// Two image messages (one image-only, one with text and the same image) held by 1; 2 joins.
fn image_lobby(old_peer: bool) -> (Net, Vec<u8>, [String; 2]) {
    let mut net = Net::new(&[1, 2]);
    if old_peer {
        net.node(1).env.old_peers.insert(2);
    }
    net.place(1, &[LOBBY]);
    let png = noisy_png(1);
    let bodies = [inline(&png), format!("<p>look</p>{}", inline(&png))];
    net.hold(1, LOBBY, 3, START - 60_000, &bodies[0]);
    net.hold(1, LOBBY, 3, START - 50_000, &bodies[1]);
    net.place(2, &[LOBBY]);
    net.run(10_000);
    (net, png, bodies)
}

fn restore_all(net: &mut Net, session: u32, png: &[u8]) {
    let node = net.node(session);
    let store = node.env.store();
    let rows = store
        .messages(
            node.env.server,
            &Conversation::Channel(key(LOBBY).into()),
            100,
        )
        .expect("messages");
    for m in rows {
        let body = images::restore(&m.body, |_| Some(png.to_vec())).into_owned();
        store.set_message_body(m.id, &body).expect("restore");
    }
}

#[test]
fn image_references_replace_inline_images_for_peers_that_resolve_them() {
    let (mut net, png, originals) = image_lobby(false);
    let synced = net.synced(2);
    assert_eq!(synced.len(), 2);
    let image = images::references(&synced[0].body)[0];
    assert!(image.full.matches(&png));
    assert!(
        synced.iter().all(|m| !m.body.contains("base64")),
        "no image bytes in the stream"
    );
    assert!(part_bytes(&net, 1, 2) < png.len(), "parts carry no image");
    // One fetch for the image both messages share, from the holder that sent them.
    assert_eq!(
        net.nodes[&2].fetches,
        [ImageFetch {
            holder: 1,
            channel: LOBBY,
            key: key(LOBBY).into(),
            refs: vec![image],
        }]
    );
    // The holder serves the image to the requester only.
    let now = net.now;
    let holder = net.node(1);
    assert_eq!(
        holder
            .core
            .image_for(&holder.env, 2, &image.full.hash, now)
            .as_deref(),
        Some(&png)
    );
    assert_eq!(
        holder.core.image_for(&holder.env, 3, &image.full.hash, now),
        None
    );
    // Restored, the stored messages equal the holder's.
    restore_all(&mut net, 2, &png);
    let stored: Vec<String> = net.stored(2, LOBBY).into_iter().map(|(_, b)| b).collect();
    assert_eq!(stored, originals);
}

#[test]
fn old_peers_get_the_full_bodies_and_no_references() {
    let (mut net, png, originals) = image_lobby(true);
    assert_eq!(
        bodies(&net.synced(2)),
        originals.each_ref().map(String::as_str)
    );
    assert!(net.nodes[&2].fetches.is_empty());
    let parts = sent(&net, 1, 2)
        .into_iter()
        .filter_map(|p| match p {
            Packet::Part { data, .. } => Some(String::from_utf8_lossy(&data).into_owned()),
            _ => None,
        })
        .collect::<String>();
    assert!(!parts.contains(images::ATTRIBUTE) && !parts.contains("\"k\""));
    assert!(
        part_bytes(&net, 1, 2) > png.len(),
        "the image travels inline"
    );
    let now = net.now;
    let holder = net.node(1);
    let hash = ImageRef::parse(
        &images::to_references(&originals[0], |_, _| true).1[0]
            .0
            .to_string(),
    )
    .expect("ref")
    .full
    .hash;
    assert_eq!(
        holder.core.image_for(&holder.env, 2, &hash, now),
        None,
        "nothing granted"
    );
}

#[test]
fn images_stay_inline_while_offering_is_off() {
    let mut net = Net::new(&[1, 2]);
    net.node(1).env.offer = false;
    net.place(1, &[LOBBY]);
    let body = inline(&noisy_png(2));
    net.hold(1, LOBBY, 3, START - 60_000, &body);
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(bodies(&net.synced(2)), [body.as_str()]);
    assert!(net.nodes[&2].fetches.is_empty());
}

#[test]
fn a_message_waiting_for_its_image_is_not_stored_twice_and_retries_the_image() {
    let (mut net, png, originals) = image_lobby(false);
    net.node(2).fetches.clear();
    net.node(2).events.clear();
    net.rejoin_lobby(2, 2000);
    assert!(net.synced(2).is_empty(), "no duplicates");
    assert_eq!(net.stored(2, LOBBY).len(), 2);
    assert_eq!(
        net.nodes[&2].fetches.len(),
        1,
        "the missing image is fetched again"
    );

    // Once the image is here, a further sync fetches neither messages nor images.
    restore_all(&mut net, 2, &png);
    net.node(2).fetches.clear();
    let before = net.fetches(2, 1);
    net.rejoin_lobby(2, 2000);
    assert_eq!(net.fetches(2, 1), before);
    assert!(net.nodes[&2].fetches.is_empty());
    let stored: Vec<String> = net.stored(2, LOBBY).into_iter().map(|(_, b)| b).collect();
    assert_eq!(stored, originals);
}

#[test]
fn an_inline_copy_matches_a_copy_still_waiting_for_its_image() {
    let mut net = Net::new(&[1, 2, 4]);
    let body = inline(&noisy_png(5));
    for holder in [1, 4] {
        net.place(holder, &[LOBBY]);
        net.hold(holder, LOBBY, 3, START - 60_000, &body);
    }
    // First only 1 answers, with a reference that is never resolved.
    net.node(4).env.sharing = false;
    net.place(2, &[LOBBY]);
    net.run(10_000);
    let stored = net.stored(2, LOBBY);
    assert_eq!(stored.len(), 1);
    assert!(stored[0].1.contains(images::ATTRIBUTE));
    // Then only 4 answers, inline (it does not offer images): still the same message.
    net.node(1).env.sharing = false;
    net.node(4).env.sharing = true;
    net.node(4).env.offer = false;
    net.node(2).events.clear();
    net.rejoin_lobby(2, 2000);
    assert!(net.synced(2).is_empty());
    assert_eq!(net.stored(2, LOBBY).len(), 1);
}

/// Mumbot keeps a message's HTML as it arrived (`<img ... />` from Mumcord), while this client
/// and its peers store it sanitized (`<img ...>`). An image-only message has no text to compare,
/// so both copies must be compared sanitized.
fn image_message_held_raw_and_sanitized(requester_has_it: bool) -> Net {
    let mut net = Net::new(&[1, 2, 4]);
    let png = noisy_png(6);
    let sanitized = inline(&png);
    let raw = format!(
        "<img src=\"data:image/png;base64,{}\" />",
        crate::people::base64(&png)
    );
    assert_eq!(sanitize_message_html(&raw), sanitized);
    net.place(1, &[LOBBY]);
    net.hold(1, LOBBY, 3, START - 60_000, &sanitized);
    // Like Mumbot: offers no image references, so the body travels as held.
    net.place(4, &[LOBBY]);
    net.node(4).env.offer = false;
    net.hold(4, LOBBY, 3, START - 59_850, &raw);
    if requester_has_it {
        net.node(1).env.sharing = false;
        net.hold(2, LOBBY, 3, START - 59_900, &sanitized);
    }
    net.place(2, &[LOBBY]);
    net.run(10_000);
    net
}

#[test]
fn an_image_message_held_raw_matches_the_stored_sanitized_copy() {
    let mut net = image_message_held_raw_and_sanitized(true);
    assert!(net.synced(2).is_empty(), "no duplicate");
    assert_eq!(net.stored(2, LOBBY).len(), 1);
}

#[test]
fn an_image_message_held_raw_and_sanitized_by_two_holders_arrives_once() {
    let mut net = image_message_held_raw_and_sanitized(false);
    assert_eq!(net.stored(2, LOBBY).len(), 1);
}

#[test]
fn referenced_images_follow_the_locked_channel_rules() {
    let mut net = Net::new(&[1, 2, 3]);
    net.lock(RAID);
    net.place_in(1, RAID, &[]);
    let png = noisy_png(3);
    net.hold(1, RAID, 4, START - 5000, &inline(&png));
    // An image that only appears in a private chat.
    let secret = noisy_png(4);
    let server = net.nodes[&1].env.server;
    net.node(1)
        .env
        .store()
        .append_message(
            server,
            &NewChatMessage {
                conversation: Conversation::Private(cert(3)),
                sender_name: "user3".into(),
                sender_cert_hash: Some(cert(3)),
                sent_at: START - 3000,
                body: inline(&secret),
            },
        )
        .expect("private");
    net.run(1000);
    net.place_in(2, RAID, &[]);
    net.place_in(3, ROOT, &[RAID]);
    net.run(10_000);
    assert_eq!(net.synced(2).len(), 1);
    assert!(net.synced(3).is_empty());
    let hash = crate::full_image::wire::FullRef::of(&png).hash;
    let private = crate::full_image::wire::FullRef::of(&secret).hash;
    let now = net.now;
    let holder = net.node(1);
    assert!(holder.core.image_for(&holder.env, 2, &hash, now).is_some());
    for (who, hash) in [(3, hash), (2, private), (3, private)] {
        assert_eq!(holder.core.image_for(&holder.env, who, &hash, now), None);
    }
    // Leaving the locked channel ends the access.
    net.place_in(2, ROOT, &[RAID]);
    let holder = net.node(1);
    assert_eq!(holder.core.image_for(&holder.env, 2, &hash, now), None);
}

#[test]
fn image_grants_end_when_sharing_or_offering_stops() {
    let (mut net, png, _) = image_lobby(false);
    let hash = crate::full_image::wire::FullRef::of(&png).hash;
    let now = net.now;
    let holder = net.node(1);
    holder.env.offer = false;
    assert_eq!(holder.core.image_for(&holder.env, 2, &hash, now), None);
    holder.env.offer = true;
    holder.env.sharing = false;
    assert_eq!(holder.core.image_for(&holder.env, 2, &hash, now), None);
    holder.env.sharing = true;
    assert!(holder.core.image_for(&holder.env, 2, &hash, now).is_some());
    let later = now + 61 * 60 * 1000;
    assert_eq!(
        holder.core.image_for(&holder.env, 2, &hash, later),
        None,
        "grants expire"
    );
}
