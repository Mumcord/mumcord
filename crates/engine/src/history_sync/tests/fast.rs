//! The fast link of the history sync (spec 16, phase B) between in-memory clients. The link
//! is simulated: [`Net::fast_ask`] does what the driver does on a stream, and every request
//! and answer goes through the wire format on its way.

use std::collections::HashSet;

use super::super::core::{FastAsk, FastReply};
use super::super::hash::{Content, ref_key};
use super::super::proof;
use super::super::v2::wire::{self as v2, Answer, DenyReason, Dir, Message, MessageRef, Request};
use super::*;

/// The simulated peer-to-peer links.
#[derive(Default)]
pub(super) struct Links {
    /// Pairs (requester, holder) whose link does not come up.
    down: HashSet<(u32, u32)>,
    /// Pairs whose link breaks after the reference list, every time.
    breaking: HashSet<(u32, u32)>,
    /// Pairs whose holder answers `get` with no messages at all.
    withholding: HashSet<(u32, u32)>,
    /// Every request sent over a link as (requester, holder, request).
    log: Vec<(u32, u32, Request)>,
    next_stream: u64,
}

impl Net {
    /// Every client announces `hist2` and `p2p` to every other.
    fn all_fast(&mut self) {
        let sessions: Vec<u32> = self.nodes.keys().copied().collect();
        for node in self.nodes.values_mut() {
            node.env.fast_peers = sessions.iter().copied().collect();
        }
    }

    /// One request of `from` to `to` on a stream of its own, through the wire format.
    fn fast_call(&mut self, from: u32, to: u32, request: &Request) -> Vec<Answer> {
        self.links.next_stream += 1;
        let stream = self.links.next_stream;
        self.fast_call_on(from, to, stream, request)
    }

    fn fast_call_on(&mut self, from: u32, to: u32, stream: u64, request: &Request) -> Vec<Answer> {
        self.links.log.push((from, to, request.clone()));
        let request = v2::decode_request(&v2::encode_request(request)).expect("request decodes");
        let now = self.now;
        let node = self.node(to);
        let reply = node.core.fast_serve(&node.env, from, stream, &request, now);
        node.events.extend(node.core.take_events());
        let documents = match reply {
            FastReply::Challenge(nonce) => vec![v2::encode_answer(&Answer::Chal { nonce }, false)],
            FastReply::Refs { more, floor, refs } => {
                vec![v2::encode_answer(&Answer::Refs { more, floor, refs }, true)]
            }
            FastReply::Messages(messages) => v2::encode_messages(&messages),
            FastReply::Blob(bytes) => vec![v2::encode_answer(
                &Answer::Blob {
                    bytes: bytes.as_ref().clone(),
                },
                true,
            )],
            FastReply::Deny(why) => vec![v2::encode_answer(&Answer::Deny { why }, true)],
            FastReply::Answer(answer) => vec![v2::encode_answer(&answer, true)],
        };
        documents
            .iter()
            .map(|d| {
                assert!(d.len() <= v2::MAX_FRAME, "a frame fits the limit");
                v2::decode_answer(d).expect("answer decodes").answer
            })
            .collect()
    }

    /// The server answers the PermissionQueries of `session`, as [`Net::run`] does per step.
    fn answer_queries(&mut self, session: u32) {
        let now = self.now;
        let node = self.node(session);
        let queried = std::mem::take(&mut *node.env.queried.lock().expect("queried"));
        for channel in queried {
            let enter = !node.env.no_entry.contains(&channel);
            node.core.own_permissions(channel, enter, now);
        }
    }

    /// What the driver does for one holder: `list` (with the proof), then `get`.
    pub(super) fn fast_ask(&mut self, requester: u32, ask: &FastAsk) {
        let now = self.now;
        let pair = (requester, ask.holder);
        if self.links.down.contains(&pair) || !self.nodes.contains_key(&ask.holder) {
            self.node(requester)
                .core
                .fast_unavailable(ask.holder, ask.req, now);
            return;
        }
        self.links.next_stream += 1;
        let stream = self.links.next_stream;
        let list = Request::List {
            channel: ask.channel,
            before: ask.to,
            after: Some(ask.from),
            limit: 500,
            dir: Dir::Back,
        };
        let mut answer = self
            .fast_call_on(requester, ask.holder, stream, &list)
            .remove(0);
        if let Answer::Chal { nonce } = answer {
            self.answer_queries(ask.holder);
            let node = self.node(requester);
            let Some(macs) = node.core.fast_prove(&node.env, ask.holder, ask.req, &nonce) else {
                node.core.fast_failed(ask.holder, ask.req, now);
                return;
            };
            answer = self
                .fast_call_on(requester, ask.holder, stream, &Request::Proof { macs })
                .remove(0);
        }
        let Answer::Refs { more, floor, refs } = answer else {
            self.node(requester)
                .core
                .fast_failed(ask.holder, ask.req, now);
            return;
        };
        let node = self.node(requester);
        let wanted = node
            .core
            .fast_refs(&node.env, ask.holder, ask.req, refs, more, floor, now);
        let Some(wanted) = wanted else {
            return;
        };
        if self.links.breaking.contains(&pair) {
            self.node(requester)
                .core
                .fast_unavailable(ask.holder, ask.req, now);
            return;
        }
        if !wanted.is_empty() {
            let get = Request::Get {
                channel: ask.channel,
                refs: wanted,
            };
            for answer in self.fast_call(requester, ask.holder, &get) {
                let Answer::Msgs { mut messages } = answer else {
                    self.node(requester)
                        .core
                        .fast_failed(ask.holder, ask.req, now);
                    return;
                };
                if self.links.withholding.contains(&pair) {
                    messages.clear();
                }
                let node = self.node(requester);
                node.core
                    .fast_messages(&node.env, ask.holder, ask.req, messages, now);
                node.fetches.extend(node.core.take_image_fetches());
            }
        }
        let node = self.node(requester);
        node.core.fast_done(ask.holder, ask.req, now);
        node.events.extend(node.core.take_events());
    }

    /// Requests of `kind` that `from` sent to `to` over the link.
    fn fast_sent(&self, from: u32, to: u32, kind: fn(&Request) -> bool) -> usize {
        self.links
            .log
            .iter()
            .filter(|(f, t, r)| *f == from && *t == to && kind(r))
            .count()
    }

    /// Whether `from` sent any v1 transfer packet (hash list request, fetch) to `to`.
    fn slow_transfer(&self, from: u32, to: u32) -> bool {
        self.log.iter().any(|(f, t, p)| {
            *f == from
                && t == &[to]
                && matches!(p, Packet::HashRequest { .. } | Packet::Fetch { .. })
        })
    }

    /// The reference of a lobby message from session 3 as every client computes it.
    fn reference(sent_at: UnixMillis, body: &str) -> MessageRef {
        reference_in(LOBBY, sent_at, body)
    }

    /// The running statuses of `session` as (holder, fast).
    fn statuses(&self, session: u32) -> Vec<(Option<String>, bool)> {
        self.nodes[&session]
            .events
            .iter()
            .filter_map(|e| match e {
                EngineEvent::HistorySyncStatus {
                    running: true,
                    holder,
                    fast,
                    ..
                } => Some((holder.clone(), *fast)),
                _ => None,
            })
            .collect()
    }
}

fn reference_in(channel: u32, sent_at: UnixMillis, body: &str) -> MessageRef {
    MessageRef {
        k: ref_key(&Content {
            channel: key(channel),
            sender_name: "user3",
            sender_cert_hash: Some(&cert(3)),
            sent_at,
            body,
        }),
        ts: sent_at,
    }
}

fn is_list(r: &Request) -> bool {
    matches!(r, Request::List { .. })
}

fn is_get(r: &Request) -> bool {
    matches!(r, Request::Get { .. })
}

fn list(channel: u32, before: UnixMillis) -> Request {
    Request::List {
        channel,
        before,
        after: None,
        limit: 500,
        dir: Dir::Back,
    }
}

fn get(channel: u32, refs: &[MessageRef]) -> Request {
    Request::Get {
        channel,
        refs: refs.to_vec(),
    }
}

fn refs_of(answers: &[Answer]) -> Vec<MessageRef> {
    match answers {
        [Answer::Refs { refs, .. }] => refs.clone(),
        other => panic!("not a reference list: {other:?}"),
    }
}

fn messages_of(answers: &[Answer]) -> Vec<Message> {
    answers
        .iter()
        .flat_map(|a| match a {
            Answer::Msgs { messages } => messages.clone(),
            other => panic!("not messages: {other:?}"),
        })
        .collect()
}

fn denied(answers: &[Answer]) -> Option<DenyReason> {
    match answers {
        [Answer::Deny { why }] => Some(*why),
        _ => None,
    }
}

/// 1 holds lobby messages and is in the lobby; 2 joins later. Everyone speaks v2.
fn fast_lobby(bodies: &[&str]) -> Net {
    let mut net = Net::new(&[1, 2]);
    net.all_fast();
    net.place(1, &[LOBBY]);
    for (i, body) in bodies.iter().enumerate() {
        let age = i64::try_from(bodies.len() - i).expect("small") * 10_000;
        net.hold(1, LOBBY, 3, START - age, body);
    }
    net
}

#[test]
fn a_fast_holder_is_asked_with_list_and_get_and_nothing_goes_the_slow_way() {
    let mut net = fast_lobby(&["one", "two", "three"]);
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(bodies(&net.synced(2)), ["one", "two", "three"]);
    assert_eq!(net.finished(2, LOBBY), Some(3));
    assert_eq!(net.fast_sent(2, 1, is_list), 1);
    assert_eq!(net.fast_sent(2, 1, is_get), 1);
    assert!(!net.slow_transfer(2, 1), "discovery only on plugin data");
    assert!(
        net.statuses(2).contains(&(Some("user1".into()), true)),
        "the user is told that the fast link is used: {:?}",
        net.statuses(2)
    );
    assert!(
        net.synced(2)
            .iter()
            .all(|m| m.synced_from.as_deref() == Some("user1")),
        "marked with the holder's name"
    );
    // Nothing is asked for twice.
    assert_eq!(net.load_earlier(2), (0, HistorySyncEnd::Exhausted));
    assert_eq!(net.stored(2, LOBBY).len(), 3);
}

#[test]
fn without_a_link_the_same_holder_is_asked_the_slow_way() {
    let mut net = fast_lobby(&["one", "two"]);
    net.links.down.insert((2, 1));
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(bodies(&net.synced(2)), ["one", "two"]);
    assert!(net.slow_transfer(2, 1));
    assert!(net.links.log.is_empty(), "nothing went over a link");
    assert_eq!(
        net.statuses(2).last(),
        Some(&(Some("user1".into()), false)),
        "the user is told about the slow path"
    );
}

#[test]
fn a_holder_from_before_v2_is_asked_with_v1_only() {
    let mut net = fast_lobby(&["one", "two"]);
    // 1 never announced `hist2`.
    net.node(2).env.fast_peers.clear();
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(bodies(&net.synced(2)), ["one", "two"]);
    assert!(net.slow_transfer(2, 1));
    assert!(net.links.log.is_empty());
    assert!(net.statuses(2).iter().all(|(_, fast)| !fast));
}

#[test]
fn a_link_that_breaks_after_the_list_falls_back_and_delivers_each_message_once() {
    let mut net = fast_lobby(&["one", "two", "three"]);
    net.links.breaking.insert((2, 1));
    net.place(2, &[LOBBY]);
    net.run(20_000);
    assert_eq!(bodies(&net.synced(2)), ["one", "two", "three"]);
    assert!(net.slow_transfer(2, 1));
    assert_eq!(net.stored(2, LOBBY).len(), 3);
}

#[test]
fn slow_holders_are_asked_only_for_what_the_fast_one_did_not_deliver() {
    let mut net = Net::new(&[1, 2, 4]);
    net.all_fast();
    // 4 is an older client: it holds the most, but only speaks v1.
    for node in net.nodes.values_mut() {
        node.env.fast_peers.remove(&4);
    }
    net.place(1, &[LOBBY]);
    net.place(4, &[LOBBY]);
    for (i, body) in ["a", "b", "c", "d", "e"].iter().enumerate() {
        let at = START - 60_000 + i64::try_from(i).expect("small") * 1000;
        if i < 3 {
            net.hold(1, LOBBY, 3, at, body);
        }
        net.hold(4, LOBBY, 3, at, body);
    }
    net.place(2, &[LOBBY]);
    net.run(20_000);
    assert_eq!(bodies(&net.synced(2)), ["a", "b", "c", "d", "e"]);
    assert_eq!(net.stored(2, LOBBY).len(), 5, "each exactly once");
    // The fast holder went first although the slow one offered more.
    let from_fast: Vec<_> = net
        .synced(2)
        .iter()
        .filter(|m| m.synced_from.as_deref() == Some("user1"))
        .map(|m| m.body.clone())
        .collect();
    assert_eq!(from_fast, ["a", "b", "c"]);
    assert_eq!(net.fetches(2, 4), 1);
}

#[test]
fn a_fast_holder_leaving_mid_page_hands_the_rest_to_another() {
    let mut net = Net::new(&[1, 2, 4]);
    net.all_fast();
    net.place(1, &[LOBBY]);
    net.place(4, &[LOBBY]);
    for (i, body) in ["a", "b", "c"].iter().enumerate() {
        let at = START - 60_000 + i64::try_from(i).expect("small") * 1000;
        net.hold(1, LOBBY, 3, at, body);
        net.hold(4, LOBBY, 3, at, body);
    }
    // 1 answers the list and is gone before the messages.
    net.links.breaking.insert((2, 1));
    net.place(2, &[LOBBY]);
    net.run(1700);
    for node in net.nodes.values_mut() {
        node.core.user_left(1);
    }
    net.nodes.remove(&1);
    net.run(20_000);
    assert_eq!(bodies(&net.synced(2)), ["a", "b", "c"]);
    assert_eq!(net.stored(2, LOBBY).len(), 3);
}

#[test]
fn pages_follow_each_other_over_the_fast_link() {
    let mut net = Net::new(&[1, 2]);
    net.all_fast();
    net.place(1, &[LOBBY]);
    net.hold_many(1, 1200, START - 1000, "m");
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(net.finished(2, LOBBY), Some(500));
    // A page ends one millisecond above the oldest message of the one before, so that
    // message is listed again and recognized (FR-16.27).
    assert_eq!(net.load_earlier(2), (499, HistorySyncEnd::More));
    assert_eq!(net.load_earlier(2), (201, HistorySyncEnd::Exhausted));
    let stored = net.stored(2, LOBBY);
    assert_eq!(stored.len(), 1200);
    let unique: HashSet<_> = stored.iter().collect();
    assert_eq!(unique.len(), 1200, "no message twice");
    assert!(!net.slow_transfer(2, 1));
}

#[test]
fn the_same_text_twice_within_seconds_arrives_twice() {
    let mut net = fast_lobby(&[]);
    net.hold(1, LOBBY, 3, START - 9000, "ok");
    net.hold(1, LOBBY, 3, START - 7000, "ok");
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(bodies(&net.synced(2)), ["ok", "ok"]);
    // A reference between the two picks the nearer copy, the older one on a tie (FR-16.26).
    let tie = MessageRef {
        ts: START - 8000,
        ..Net::reference(0, "ok")
    };
    let got = messages_of(&net.fast_call(2, 1, &get(LOBBY, &[tie])));
    assert_eq!(got.iter().map(|m| m.ts).collect::<Vec<_>>(), [START - 9000]);
    // Too far from both: nothing.
    let far = MessageRef {
        ts: START - 20_000,
        ..tie
    };
    assert!(messages_of(&net.fast_call(2, 1, &get(LOBBY, &[far]))).is_empty());
}

#[test]
fn listed_messages_that_never_arrive_do_not_hold_up_paging() {
    let mut net = fast_lobby(&["one", "two"]);
    net.links.withholding.insert((2, 1));
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert!(net.synced(2).is_empty());
    // The page counts as dealt with: "load earlier" ends instead of asking for it forever.
    assert_eq!(net.load_earlier(2), (0, HistorySyncEnd::Exhausted));
    assert_eq!(net.fast_sent(2, 1, is_get), 1);
}

#[test]
fn a_fast_request_gets_no_more_than_the_slow_path_gives() {
    let mut net = Net::new(&[1, 2]);
    net.all_fast();
    net.place(1, &[LOBBY]);
    net.hold(1, LOBBY, 3, START - 10 * DAY, "too old");
    net.hold(1, LOBBY, 3, START - 3 * DAY, "old");
    net.hold(1, LOBBY, 3, START - 5000, "before join");
    // A private chat with the same text is never found, whatever is asked.
    {
        let node = net.node(1);
        node.env
            .store()
            .append_message(
                node.env.server,
                &NewChatMessage {
                    conversation: Conversation::Private(cert(3)),
                    sender_name: "user3".into(),
                    sender_cert_hash: Some(cert(3)),
                    sent_at: START - 4000,
                    body: "private".into(),
                },
            )
            .expect("append");
    }
    let far = START + DAY;
    let everything = [
        Net::reference(START - 10 * DAY, "too old"),
        Net::reference(START - 3 * DAY, "old"),
        Net::reference(START - 5000, "before join"),
        Net::reference(START + 5000, "after join"),
        Net::reference(START - 4000, "private"),
    ];

    // Not receiving the channel: nothing, also for references guessed right.
    assert_eq!(
        denied(&net.fast_call(2, 1, &list(LOBBY, far))),
        Some(DenyReason::NotAllowed)
    );
    assert_eq!(
        denied(&net.fast_call(2, 1, &get(LOBBY, &everything))),
        Some(DenyReason::NotAllowed)
    );

    net.place(2, &[LOBBY]);
    net.run(100);
    net.hold(1, LOBBY, 3, START + 5000, "after join");
    net.now = START + 10_000;

    // Only what was sent before 2 started receiving the channel, and at most 7 days back,
    // however far the request reaches.
    let answers = net.fast_call(2, 1, &list(LOBBY, far));
    let [Answer::Refs { more, floor, refs }] = answers.as_slice() else {
        panic!("not a reference list: {answers:?}");
    };
    assert_eq!(refs.as_slice(), &everything[1..3]);
    assert!(!more, "nothing older that 2 may read");
    assert_eq!(
        *floor,
        Some(net.now - MAX_AGE_MS),
        "the 7-day limit is named"
    );
    let got = messages_of(&net.fast_call(2, 1, &get(LOBBY, &everything)));
    assert_eq!(
        got.iter().map(|m| m.b.as_str()).collect::<Vec<_>>(),
        ["old", "before join"]
    );
    // The sync itself brings exactly these.
    net.run(10_000);
    assert_eq!(bodies(&net.synced(2)), ["old", "before join"]);

    // Sharing switched off: nothing on either request.
    net.node(1).env.sharing = false;
    assert_eq!(
        denied(&net.fast_call(2, 1, &list(LOBBY, far))),
        Some(DenyReason::NotAllowed)
    );
    assert_eq!(
        denied(&net.fast_call(2, 1, &get(LOBBY, &everything))),
        Some(DenyReason::NotAllowed)
    );
}

#[test]
fn a_locked_channel_is_read_over_the_fast_link_only_from_inside_with_the_password() {
    let mut net = Net::new(&[1, 2]);
    net.all_fast();
    net.lock(RAID);
    net.tokens(1, &["pw"]);
    net.place(1, &[RAID]);
    net.hold(1, RAID, 3, START - 5000, "secret");
    let secret = [reference_in(RAID, START - 5000, "secret")];
    let far = START + DAY;

    // Listening is not enough.
    net.place_in(2, ROOT, &[RAID]);
    net.run(100);
    assert_eq!(
        denied(&net.fast_call(2, 1, &list(RAID, far))),
        Some(DenyReason::Locked)
    );
    assert_eq!(
        denied(&net.fast_call(2, 1, &get(RAID, &secret))),
        Some(DenyReason::Locked)
    );

    // Inside: the holder asks for the proof, and `get` without it gets nothing.
    net.place(2, &[RAID]);
    net.run(100);
    assert_eq!(
        denied(&net.fast_call(2, 1, &get(RAID, &secret))),
        Some(DenyReason::Locked)
    );
    let prove = |net: &mut Net, token: &str| -> Vec<Answer> {
        net.links.next_stream += 1;
        let stream = net.links.next_stream;
        let answers = net.fast_call_on(2, 1, stream, &list(RAID, far));
        let [Answer::Chal { nonce }] = answers.as_slice() else {
            panic!("no challenge: {answers:?}");
        };
        net.answer_queries(1);
        let macs = proof::prove(&[token.to_owned()], nonce, RAID, &cert(2), &cert(1));
        net.fast_call_on(2, 1, stream, &Request::Proof { macs })
    };
    // A wrong password: refused, and still nothing from `get`.
    assert_eq!(denied(&prove(&mut net, "guess")), Some(DenyReason::Locked));
    assert_eq!(
        denied(&net.fast_call(2, 1, &get(RAID, &secret))),
        Some(DenyReason::Locked)
    );
    // The right one: the list, then the message.
    assert_eq!(refs_of(&prove(&mut net, "pw")), secret);
    let got = messages_of(&net.fast_call(2, 1, &get(RAID, &secret)));
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].b, "secret");

    // Leaving the channel ends it, proof or not.
    net.place_in(2, ROOT, &[RAID]);
    net.run(100);
    assert_eq!(
        denied(&net.fast_call(2, 1, &get(RAID, &secret))),
        Some(DenyReason::Locked)
    );
    // Back inside, the old proof does not count any more.
    net.place(2, &[RAID]);
    net.run(100);
    assert_eq!(
        denied(&net.fast_call(2, 1, &get(RAID, &secret))),
        Some(DenyReason::Locked)
    );
}

#[test]
fn a_locked_channel_syncs_over_the_fast_link_with_the_right_password() {
    let mut net = Net::new(&[1, 2]);
    net.all_fast();
    net.lock(RAID);
    net.tokens(1, &["pw"]);
    net.tokens(2, &["pw"]);
    net.place(1, &[RAID]);
    net.hold(1, RAID, 3, START - 5000, "secret");
    net.place(2, &[RAID]);
    net.run(10_000);
    assert_eq!(bodies(&net.synced(2)), ["secret"]);
    assert!(!net.slow_transfer(2, 1));
}

#[test]
fn pictures_are_served_over_the_fast_link_only_with_a_grant() {
    let mut net = Net::new(&[1, 2]);
    net.all_fast();
    net.place(1, &[LOBBY]);
    let png = noisy_png(7);
    net.hold(1, LOBBY, 3, START - 5000, &inline(&png));
    let full = crate::full_image::FullRef::of(&png);
    let blob = Request::Blob {
        channel: LOBBY,
        hash: full.hash,
        size: full.size,
    };
    net.place(2, &[LOBBY]);
    net.run(100);
    // Knowing the hash is not enough.
    assert_eq!(
        denied(&net.fast_call(2, 1, &blob)),
        Some(DenyReason::NotAllowed)
    );
    net.run(10_000);
    let synced = net.synced(2);
    assert_eq!(synced.len(), 1);
    assert!(!synced[0].body.contains("base64"), "sent as a reference");
    assert_eq!(net.nodes[&2].fetches.len(), 1);
    // After the message was sent to 2, the picture is.
    let answers = net.fast_call(2, 1, &blob);
    assert_eq!(answers, [Answer::Blob { bytes: png }]);
    // Not for another channel, and not once sharing is off.
    let elsewhere = Request::Blob {
        channel: RAID,
        hash: full.hash,
        size: full.size,
    };
    assert_eq!(
        denied(&net.fast_call(2, 1, &elsewhere)),
        Some(DenyReason::NotAllowed)
    );
    net.node(1).env.sharing = false;
    assert_eq!(
        denied(&net.fast_call(2, 1, &blob)),
        Some(DenyReason::NotAllowed)
    );
}

#[test]
fn requests_and_streams_over_the_fast_link_are_limited() {
    let mut net = fast_lobby(&["one"]);
    net.place(2, &[LOBBY]);
    net.run(100);
    let far = START + DAY;
    // A burst of 20, then 5 per second.
    let burst: Vec<_> = (0..21)
        .map(|_| denied(&net.fast_call(2, 1, &list(LOBBY, far))))
        .collect();
    assert!(burst[..20].iter().all(Option::is_none));
    assert_eq!(burst[20], Some(DenyReason::Rate));
    net.now += 1000;
    let refill: Vec<_> = (0..6)
        .map(|_| denied(&net.fast_call(2, 1, &list(LOBBY, far))))
        .collect();
    assert_eq!(refill.iter().filter(|d| d.is_none()).count(), 5);

    // At most 4 open streams per requester and 3 requesters at a time.
    let core = &mut net.node(1).core;
    for stream in 0..4 {
        assert_eq!(core.fast_opened(2, stream), Ok(()));
    }
    assert_eq!(core.fast_opened(2, 4), Err(DenyReason::Busy));
    core.fast_closed(2, 0);
    assert_eq!(core.fast_opened(2, 4), Ok(()));
    assert_eq!(core.fast_opened(5, 10), Ok(()));
    assert_eq!(core.fast_opened(6, 11), Ok(()));
    assert_eq!(core.fast_opened(7, 12), Err(DenyReason::Busy));
    core.fast_closed(5, 10);
    assert_eq!(core.fast_opened(7, 12), Ok(()));
}

#[test]
fn requests_this_client_does_not_serve_are_refused_as_unsupported() {
    let mut net = fast_lobby(&["one"]);
    net.place(2, &[LOBBY]);
    net.run(100);
    let now = net.now;
    let node = net.node(1);
    // `search`, `changes` and unknown kinds decode to this (see the wire tests).
    assert_eq!(
        node.core
            .fast_serve(&node.env, 2, 1, &Request::Unsupported, now),
        FastReply::Deny(DenyReason::Unsupported)
    );
}

#[test]
fn the_forward_direction_lists_the_oldest_messages_of_the_range() {
    let mut net = fast_lobby(&["one", "two", "three"]);
    net.place(2, &[LOBBY]);
    net.run(100);
    let forward = Request::List {
        channel: LOBBY,
        before: START + DAY,
        after: Some(START - 25_000),
        limit: 1,
        dir: Dir::Fwd,
    };
    let answers = net.fast_call(2, 1, &forward);
    let [Answer::Refs { more, refs, .. }] = answers.as_slice() else {
        panic!("not a reference list: {answers:?}");
    };
    assert_eq!(refs.as_slice(), [Net::reference(START - 20_000, "two")]);
    assert!(more, "a newer one exists");
    let back = Request::List {
        channel: LOBBY,
        before: START + DAY,
        after: Some(START - 25_000),
        limit: 1,
        dir: Dir::Back,
    };
    let answers = net.fast_call(2, 1, &back);
    let [Answer::Refs { more, refs, .. }] = answers.as_slice() else {
        panic!("not a reference list: {answers:?}");
    };
    assert_eq!(refs.as_slice(), [Net::reference(START - 10_000, "three")]);
    assert!(more, "an older one exists above `after`");
}

#[test]
fn a_fast_holder_with_a_slow_clock_brings_no_duplicates_and_its_times_are_corrected() {
    // The fast link carries no clock: the offset comes from the holder's `avail`, which
    // goes over plugin data like for every holder.
    const SLOW: i64 = -19_500;
    let mut net = Net::with_clocks(&[1, 2], &[(1, SLOW)]);
    net.all_fast();
    net.place(1, &[LOBBY]);
    let t = START - 60_000;
    net.hold(1, LOBBY, 3, t + SLOW, "seen by both");
    net.hold(2, LOBBY, 3, t, "seen by both");
    net.hold(1, LOBBY, 3, t + 20_000 + SLOW, "only at 1");

    net.place(2, &[LOBBY]);
    net.run(10_000);

    assert_eq!(bodies(&net.synced(2)), ["only at 1"]);
    assert!(!net.slow_transfer(2, 1), "delivered over the fast link");
    // The copy already here is recognized in the reference list and not fetched.
    let asked: usize = net
        .links
        .log
        .iter()
        .filter_map(|(from, to, request)| match request {
            Request::Get { refs, .. } if *from == 2 && *to == 1 => Some(refs.len()),
            _ => None,
        })
        .sum();
    assert_eq!(asked, 1);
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
    // Both listed messages count as dealt with: nothing is asked for again.
    assert_eq!(net.load_earlier(2), (0, HistorySyncEnd::Exhausted));
}

/// The id of the lobby message of `session` with `body`.
fn id_of(net: &mut Net, session: u32, body: &str) -> i64 {
    let node = net.node(session);
    node.env
        .store()
        .messages(
            node.env.server,
            &Conversation::Channel(key(LOBBY).into()),
            5000,
        )
        .expect("messages")
        .into_iter()
        .find(|m| m.body == body)
        .expect("held")
        .id
}

/// Lets 1 edit the only lobby message "first words" of user 3 to "second words", as an edit
/// verified from its author leaves it.
fn edited_on_1() -> Net {
    let mut net = fast_lobby(&["first words"]);
    let id = id_of(&mut net, 1, "first words");
    assert!(
        net.node(1)
            .env
            .store()
            .apply_message_edit(id, "second words", START - 5_000, 1, &[])
            .expect("edit")
    );
    net
}

fn stored_bodies(net: &mut Net, session: u32) -> Vec<String> {
    net.stored(session, LOBBY)
        .into_iter()
        .map(|(_, body)| body)
        .collect()
}

#[test]
fn an_edited_copy_arrives_in_its_edited_form_and_names_its_original() {
    let mut net = edited_on_1();
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(stored_bodies(&mut net, 2), ["second words"]);
    let id = id_of(&mut net, 2, "second words");
    let node = net.node(2);
    let stored = node
        .env
        .store()
        .message_for_change(node.env.server, id)
        .expect("read")
        .expect("row");
    assert_eq!(
        stored.original_ref_key(),
        Some(Net::reference(START - 10_000, "first words").k)
    );
    assert_eq!(stored.change.edited_at, Some(START - 5_000));
    assert_eq!(stored.change.edit_rev, 1);
    assert!(stored.synced);
    assert!(net.node(2).core.take_held_edits().is_empty());
}

#[test]
fn an_edited_copy_of_a_message_received_first_hand_never_replaces_its_text() {
    let mut net = edited_on_1();
    net.hold(2, LOBBY, 3, START - 10_000, "first words");
    net.place(2, &[LOBBY]);
    net.run(10_000);
    // Not stored a second time, and the text received first-hand stays.
    assert_eq!(stored_bodies(&mut net, 2), ["first words"]);
    // The copy goes to the one function for changes, as a change user 1 passed on.
    let edits = net.node(2).core.take_held_edits();
    assert_eq!(edits.len(), 1);
    let (ask, record) = &edits[0];
    assert_eq!((ask.holder, ask.cert.as_str()), (1, cert(1).as_str()));
    assert_eq!(record.by, cert(3));
    assert_eq!(record.m, Net::reference(START - 10_000, "first words"));
    assert_eq!(record.rev, 1);
    assert!(matches!(
        &record.what,
        v2::ChangeWhat::Edit { body: Some(body) } if body == "second words"
    ));
}

#[test]
fn a_message_deleted_here_never_comes_back_through_sync() {
    let mut net = fast_lobby(&["take back"]);
    net.hold(2, LOBBY, 3, START - 10_000, "take back");
    let id = id_of(&mut net, 2, "take back");
    // Deleted before deletion markers existed: the placeholder alone keeps it out.
    assert!(
        net.node(2)
            .env
            .store()
            .apply_message_deletion(id, START - 1_000, &[])
            .expect("delete")
    );
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(stored_bodies(&mut net, 2), [""]);
}

#[test]
fn a_copy_of_an_original_whose_edit_is_logged_arrives_edited() {
    let mut net = fast_lobby(&["first words"]);
    let original = Net::reference(START - 10_000, "first words");
    let node = net.node(2);
    node.env
        .store()
        .log_change(
            node.env.server,
            &mumcord_store::LoggedChange {
                seq: 0,
                channel_key: key(LOBBY).into(),
                kind: mumcord_store::ChangeKind::Edit {
                    body: "second words".into(),
                },
                ref_key: original.k,
                sent_at: original.ts,
                at: START - 5_000,
                by_cert: cert(3),
                rev: 1,
                quote_keys: Vec::new(),
            },
        )
        .expect("log")
        .expect("logged");
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(stored_bodies(&mut net, 2), ["second words"]);
    let id = id_of(&mut net, 2, "second words");
    let node = net.node(2);
    let stored = node
        .env
        .store()
        .message_for_change(node.env.server, id)
        .expect("read")
        .expect("row");
    assert_eq!(stored.original_ref_key(), Some(original.k));
}

#[test]
fn a_message_the_holder_had_from_someone_else_arrives_as_passed_on() {
    let mut net = fast_lobby(&["seen live"]);
    // 1 itself has this one only from Casey's history.
    hold_passed_on(&mut net, START - 5_000, "passed along");
    net.place(2, &[LOBBY]);
    net.run(10_000);
    let synced = net.synced(2);
    let shown: Vec<_> = synced
        .iter()
        .map(|m| (m.body.as_str(), m.synced_from.as_deref(), m.passed_on))
        .collect();
    assert_eq!(
        shown,
        [
            ("seen live", Some("user1"), false),
            ("passed along", Some("user1"), true),
        ]
    );
    // Stored, so it keeps its label after a restart (FR-16.52).
    let ids: Vec<i64> = synced
        .iter()
        .map(|m| m.id.parse().expect("stored"))
        .collect();
    let origins = net
        .node(2)
        .env
        .store()
        .synced_origins(&ids)
        .expect("origins");
    assert!(!origins[&ids[0]].second_hand);
    assert!(origins[&ids[1]].second_hand);
}

/// 1 holds a message from user 3 that it had from Casey's history.
fn hold_passed_on(net: &mut Net, sent_at: UnixMillis, body: &str) {
    let node = net.node(1);
    node.env
        .store()
        .insert_synced_message(
            node.env.server,
            &NewChatMessage {
                conversation: Conversation::Channel(key(LOBBY).into()),
                sender_name: "user3".into(),
                sender_cert_hash: Some(cert(3)),
                sent_at,
                body: body.into(),
            },
            "Casey",
            false,
        )
        .expect("insert")
        .expect("stored");
}

/// A sync that missed a duplicate left 1 with a message it saw live and the same message from
/// someone else's history, two seconds apart: only the live copy is passed on.
#[test]
fn a_passed_on_copy_next_to_the_holders_live_one_arrives_once() {
    let mut net = fast_lobby(&["seen live"]);
    hold_passed_on(&mut net, START - 12_070, "seen live");
    net.place(2, &[LOBBY]);
    net.run(10_000);
    let synced = net.synced(2);
    let shown: Vec<_> = synced
        .iter()
        .map(|m| (m.body.as_str(), m.sent_at, m.passed_on))
        .collect();
    assert_eq!(shown, [("seen live", START - 10_000, false)]);
}

/// Without a live copy, two passed-on copies may be a message sent twice: both stay.
#[test]
fn passed_on_copies_without_a_live_one_are_kept() {
    let mut net = fast_lobby(&[]);
    hold_passed_on(&mut net, START - 12_000, "twice");
    hold_passed_on(&mut net, START - 10_000, "twice");
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(bodies(&net.synced(2)), ["twice", "twice"]);
}

/// 1 answers like a history bot that shares 14 days and holds messages 3, 10 and 20 days old.
fn bot_with_limit() -> Net {
    let mut net = Net::new(&[1, 2]);
    net.all_fast();
    net.node(2).env.bots.insert(1);
    net.node(1).core.share_back(14 * DAY);
    net.place(1, &[LOBBY]);
    for days in [20, 10, 3] {
        net.hold(1, LOBBY, 3, START - days * DAY, &format!("{days} days"));
    }
    net
}

#[test]
fn paging_that_reaches_a_bots_limit_names_the_bot() {
    let mut net = bot_with_limit();
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(stored_bodies(&mut net, 2), ["10 days", "3 days"]);
    assert_eq!(
        net.ends(2, LOBBY),
        [(
            2,
            HistorySyncEnd::HolderLimit {
                holder: "user1".into()
            }
        )]
    );
}

#[test]
fn load_earlier_after_a_bots_limit_names_the_bot_again() {
    let mut net = bot_with_limit();
    net.place(2, &[LOBBY]);
    net.run(10_000);
    // The sync on joining reached the limit; the user still clicks "load earlier".
    assert_eq!(
        net.load_earlier(2),
        (
            0,
            HistorySyncEnd::HolderLimit {
                holder: "user1".into()
            }
        )
    );
}

#[test]
fn the_own_deletion_window_wins_over_a_bots_limit_further_back() {
    let mut net = bot_with_limit();
    net.node(2).env.max_age_days = Some(5);
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(stored_bodies(&mut net, 2), ["3 days"]);
    assert_eq!(
        net.ends(2, LOBBY),
        [(1, HistorySyncEnd::OwnLimit { days: 5 })]
    );
}

#[test]
fn a_persons_seven_days_are_no_bot_limit() {
    let mut net = bot_with_limit();
    // The same holder, but a person's client: its 7-day floor promises nothing more.
    net.node(2).env.bots.clear();
    net.node(1).core.share_back(7 * DAY);
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(stored_bodies(&mut net, 2), ["3 days"]);
    assert_eq!(net.ends(2, LOBBY), [(1, HistorySyncEnd::Exhausted)]);
}
