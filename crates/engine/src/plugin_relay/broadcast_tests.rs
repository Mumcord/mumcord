//! The plugin-data broadcast against a relay the test plays over channel links: publisher and
//! subscriber tasks end to end in both link formats, and the engine's own broadcast with a
//! relay bot played by the test.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;
use mumcord_p2p::broadcast::Header;
use mumcord_p2p::broadcast::profile::{Message, MessageReader, MessageWriter};
use mumcord_p2p::{BroadcastErrorReason, PeerMessage};
use tokio::sync::oneshot;

use super::*;
use crate::chat::test_support::connect;
use crate::peer::test_bot;
use crate::test_server::{Connected, Welcome};

const ID: BroadcastId = BroadcastId(77);
/// Fast enough that pacing never waits in these tests.
const KBPS: u32 = 1_000_000;

/// A certificate key and its hash.
fn cert() -> (CertKey, String) {
    let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("key");
    let cert = rcgen::CertificateParams::new(vec!["user".to_owned()])
        .expect("params")
        .self_signed(&key)
        .expect("cert");
    let der = cert.der().to_vec();
    let hash = mumcord_store::cert_hash(&der);
    (
        CertKey::new(der, &key.serialize_der()).expect("cert key"),
        hash,
    )
}

fn envelope(seq: u64, data: &[u8]) -> Vec<u8> {
    envelope::encode(&Envelope {
        api_major: 1,
        api_minor: 2,
        seq,
        plugin: "dice".into(),
        data: data.to_vec(),
    })
    .expect("envelope")
}

/// The client end of a link to the relay the test plays.
struct FakeLink {
    media: bool,
    out: mpsc::Sender<Vec<u8>>,
    inbound: mpsc::UnboundedReceiver<BroadcastMessage>,
}

impl Link for FakeLink {
    fn is_media(&self) -> bool {
        self.media
    }

    fn sender(&self) -> mpsc::Sender<Vec<u8>> {
        self.out.clone()
    }

    async fn recv(&mut self) -> Result<BroadcastMessage, BroadcastEnd> {
        self.inbound.recv().await.ok_or(BroadcastEnd::Closed)
    }
}

/// The relay's end of a [`FakeLink`]: what the client sent, and the way back to it.
struct RelayEnd {
    media: bool,
    units: mpsc::Receiver<Vec<u8>>,
    reader: MessageReader,
    to_client: mpsc::UnboundedSender<BroadcastMessage>,
}

fn link(media: bool) -> (FakeLink, RelayEnd) {
    let (out, units) = mpsc::channel(64);
    let (to_client, inbound) = mpsc::unbounded_channel();
    let mut reader = MessageReader::new();
    reader.push(MessageWriter::new().opening());
    (
        FakeLink {
            media,
            out,
            inbound,
        },
        RelayEnd {
            media,
            units,
            reader,
            to_client,
        },
    )
}

fn legacy(bytes: Vec<u8>) -> BroadcastMessage {
    BroadcastMessage::Legacy(Unit {
        header: Header::decode(&bytes).expect("header"),
        bytes,
    })
}

impl RelayEnd {
    /// The next message the client sent; `None` once its link is gone.
    async fn next(&mut self) -> Option<BroadcastMessage> {
        if !self.media {
            return self.units.recv().await.map(legacy);
        }
        loop {
            if let Some(message) = self.reader.next_message().expect("profile") {
                return Some(BroadcastMessage::Media(message));
            }
            let bytes = self.units.recv().await?;
            self.reader.push(&bytes);
        }
    }
}

/// A control message's kind and payload, in the legacy kinds; `None` for data.
fn control(message: &BroadcastMessage) -> Option<(ControlKind, Vec<u8>)> {
    match message {
        BroadcastMessage::Legacy(unit) => match unit.header.content {
            Content::Control(kind) => Some((kind, unit.payload().to_vec())),
            _ => None,
        },
        BroadcastMessage::Media(Message::Control { kind, payload }) => {
            crate::screen_share::broadcast::link::legacy_control(*kind)
                .map(|kind| (kind, payload.clone()))
        }
        BroadcastMessage::Media(Message::Track { .. }) => None,
    }
}

fn control_message(media: bool, kind: ControlKind, payload: Vec<u8>) -> BroadcastMessage {
    if !media {
        return legacy(Unit::control(kind, &payload).expect("unit"));
    }
    let kind = match kind {
        ControlKind::KeyRequest => media::ControlKind::KeyRequest,
        ControlKind::Key => media::ControlKind::Key,
        ControlKind::Gone => media::ControlKind::Gone,
        other => panic!("not used here: {other:?}"),
    };
    BroadcastMessage::Media(Message::Control { kind, payload })
}

fn copy(message: &BroadcastMessage) -> BroadcastMessage {
    match message {
        BroadcastMessage::Legacy(unit) => legacy(unit.bytes.clone()),
        BroadcastMessage::Media(message) => BroadcastMessage::Media(message.clone()),
    }
}

/// What the publisher sent through the relay.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    /// Keys for the receiver in this slot.
    Key(u16),
    Data,
}

/// The relay between one publisher and its receivers (slot = index + 1): key requests go to
/// the publisher with the sender's slot, keys to their slot only, data to every receiver.
struct Relay {
    to_publisher: mpsc::UnboundedSender<BroadcastMessage>,
    seen: mpsc::UnboundedReceiver<Seen>,
    /// The slots of the key requests receivers sent.
    requests: mpsc::UnboundedReceiver<u16>,
    last: Option<Seen>,
    tasks: Vec<JoinHandle<()>>,
}

impl Drop for Relay {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

fn relay(mut publisher: RelayEnd, subscribers: Vec<RelayEnd>) -> Relay {
    let media = publisher.media;
    let to_publisher = publisher.to_client.clone();
    let mut to_subscribers = Vec::new();
    let mut tasks = Vec::new();
    let (requests_tx, requests) = mpsc::unbounded_channel();
    for (index, mut subscriber) in subscribers.into_iter().enumerate() {
        to_subscribers.push(subscriber.to_client.clone());
        let slot = u16::try_from(index + 1).expect("slot");
        let to_publisher = to_publisher.clone();
        let requests = requests_tx.clone();
        tasks.push(tokio::spawn(async move {
            while let Some(message) = subscriber.next().await {
                if let Some((kind, payload)) = control(&message) {
                    if kind == ControlKind::KeyRequest {
                        let _ = requests.send(slot);
                    }
                    let mut with_slot = slot.to_be_bytes().to_vec();
                    with_slot.extend_from_slice(&payload);
                    let _ = to_publisher.send(control_message(media, kind, with_slot));
                }
            }
        }));
    }
    let (seen_tx, seen) = mpsc::unbounded_channel();
    tasks.push(tokio::spawn(async move {
        while let Some(message) = publisher.next().await {
            match control(&message) {
                Some((ControlKind::Key, payload)) => {
                    let (slot, rest) = split_slot(&payload).expect("slot");
                    let _ = seen_tx.send(Seen::Key(slot));
                    let _ = to_subscribers[usize::from(slot) - 1].send(control_message(
                        media,
                        ControlKind::Key,
                        rest.to_vec(),
                    ));
                }
                Some(_) => {}
                None => {
                    let _ = seen_tx.send(Seen::Data);
                    for subscriber in &to_subscribers {
                        let _ = subscriber.send(copy(&message));
                    }
                }
            }
        }
    }));
    Relay {
        to_publisher,
        seen,
        requests,
        last: None,
        tasks,
    }
}

impl Relay {
    async fn request(&mut self) -> u16 {
        self.requests.recv().await.expect("relay running")
    }

    /// The next thing the publisher sent; the chunks of one key message count once.
    async fn seen(&mut self) -> Seen {
        loop {
            let seen = self.seen.recv().await.expect("relay running");
            if matches!(seen, Seen::Key(_)) && self.last.as_ref() == Some(&seen) {
                continue;
            }
            self.last = Some(match seen {
                Seen::Key(slot) => Seen::Key(slot),
                Seen::Data => Seen::Data,
            });
            return seen;
        }
    }
}

/// An end handler that reports how the link ended.
fn ended() -> (OnEnd, oneshot::Receiver<BroadcastEnd>) {
    let (tx, rx) = oneshot::channel();
    (
        Box::new(move |end| {
            let _ = tx.send(end);
        }),
        rx,
    )
}

/// The next plugin message the engine delivered: sender session and data.
async fn next_data(c: &mut Connected) -> (u32, Vec<u8>) {
    c.event(|e| match e {
        EngineEvent::PluginRelayData {
            session,
            plugin,
            api,
            data,
        } => {
            assert_eq!((plugin.as_str(), api), ("dice", (1, 2)));
            Some((session, data.0))
        }
        _ => None,
    })
    .await
}

async fn next_state(c: &mut Connected) -> PluginBroadcastState {
    c.event(|e| match e {
        EngineEvent::PluginRelayBroadcast(state) => Some(state),
        _ => None,
    })
    .await
}

async fn next_joined(c: &mut Connected) -> Vec<u32> {
    c.event(|e| match e {
        EngineEvent::PluginRelayJoined { joined } => Some(joined),
        _ => None,
    })
    .await
}

fn start_publisher(link: FakeLink, early: Early, on_end: OnEnd) -> (Publisher, String) {
    let (me, hash) = cert();
    let publisher = Publisher::start(
        &tokio::runtime::Handle::current(),
        ID,
        me,
        link,
        KBPS,
        early,
        on_end,
    )
    .expect("publisher");
    (publisher, hash)
}

/// A receiver of `sharer`'s broadcast in `c`'s engine; returns it with its certificate hash.
fn start_subscriber(
    c: &Connected,
    sharer: u32,
    sharer_hash: &str,
    exchange: Exchange,
    link: FakeLink,
) -> (Subscriber, String) {
    let (me, hash) = cert();
    let subscriber = Subscriber::start(
        &c.engine,
        (c.server_id, sharer),
        ID,
        me,
        (sharer_hash.to_owned(), exchange),
        link,
        Box::new(|_| {}),
    );
    (subscriber, hash)
}

async fn delivers_each_message_once_and_whole(media: bool) {
    let mut c = connect(Welcome::default(), "Me").await;
    let (pub_link, pub_end) = link(media);
    let (sub_link, sub_end) = link(media);
    let mut early = Early::default();
    assert!(early.push(4, envelope(1, b"roll")));
    let (publisher, pub_hash) = start_publisher(pub_link, early, Box::new(|_| {}));
    let (_subscriber, sub_hash) = start_subscriber(&c, 10, &pub_hash, Exchange::Hybrid, sub_link);
    publisher.admit(&sub_hash);
    let mut relay = relay(pub_end, vec![sub_end]);
    // Sent before the receiver had its keys: it comes again right after them.
    assert_eq!(next_data(&mut c).await, (10, b"roll".to_vec()));
    assert_eq!(relay.seen().await, Seen::Key(1));
    assert_eq!(relay.seen().await, Seen::Data);
    // A full-size message travels in pieces and arrives whole; a repeat of its sequence is
    // dropped.
    let big = vec![7u8; envelope::MAX_DATA];
    publisher.send(envelope(2, &big), big.len(), false, false);
    publisher.send(envelope(2, b"again"), 5, false, false);
    publisher.send(envelope(3, b"three"), 5, false, false);
    assert_eq!(next_data(&mut c).await, (10, big));
    assert_eq!(next_data(&mut c).await, (10, b"three".to_vec()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_legacy_link_delivers_each_message_once_and_whole() {
    delivers_each_message_once_and_whole(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_media_link_delivers_each_message_once_and_whole() {
    delivers_each_message_once_and_whole(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removed_receiver_gets_no_new_keys_and_a_gone_one_none_either() {
    let mut c = connect(Welcome::default(), "Me").await;
    let (pub_link, pub_end) = link(false);
    let (a_link, a_end) = link(false);
    let (b_link, b_end) = link(false);
    let (publisher, pub_hash) = start_publisher(pub_link, Early::default(), Box::new(|_| {}));
    let (_a, a_hash) = start_subscriber(&c, 10, &pub_hash, Exchange::Hybrid, a_link);
    let (_b, b_hash) = start_subscriber(&c, 11, &pub_hash, Exchange::Classic, b_link);
    publisher.admit(&a_hash);
    publisher.admit(&b_hash);
    let mut relay = relay(pub_end, vec![a_end, b_end]);
    let mut keys = vec![relay.seen().await, relay.seen().await];
    keys.sort_by_key(|s| format!("{s:?}"));
    assert_eq!(keys, vec![Seen::Key(1), Seen::Key(2)]);
    publisher.send(envelope(1, b"1"), 1, false, false);
    assert_eq!(relay.seen().await, Seen::Data);
    let mut first = vec![next_data(&mut c).await, next_data(&mut c).await];
    first.sort();
    assert_eq!(first, vec![(10, b"1".to_vec()), (11, b"1".to_vec())]);

    // B leaves: only A gets the new key, and only A can read what follows.
    publisher.remove(&b_hash);
    assert_eq!(relay.seen().await, Seen::Key(1));
    publisher.send(envelope(2, b"2"), 1, false, false);
    assert_eq!(relay.seen().await, Seen::Data);
    assert_eq!(next_data(&mut c).await, (10, b"2".to_vec()));

    // The relay reports A gone: the keys switch again with nobody left to get them.
    let gone = 1u16.to_be_bytes().to_vec();
    relay
        .to_publisher
        .send(control_message(false, ControlKind::Gone, gone))
        .expect("publisher");
    publisher.send(envelope(3, b"3"), 1, false, false);
    assert_eq!(relay.seen().await, Seen::Data);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_closed_link_ends_the_publisher_and_a_lost_one_too() {
    let (pub_link, pub_end) = link(true);
    let (on_end, end) = ended();
    let (_publisher, _) = start_publisher(pub_link, Early::default(), on_end);
    drop(pub_end);
    assert_eq!(end.await.expect("ended"), BroadcastEnd::Closed);

    // The relay still talks but takes no units any more.
    let (pub_link, pub_end) = link(false);
    let (on_end, end) = ended();
    let (publisher, _) = start_publisher(pub_link, Early::default(), on_end);
    let RelayEnd {
        units, to_client, ..
    } = pub_end;
    drop(units);
    publisher.send(envelope(1, b"1"), 1, false, false);
    assert_eq!(end.await.expect("ended"), BroadcastEnd::Lost);
    drop(to_client);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_closed_link_ends_the_subscriber() {
    let c = connect(Welcome::default(), "Me").await;
    let (sub_link, mut sub_end) = link(false);
    let (on_end, end) = ended();
    let (me, _) = cert();
    let _subscriber = Subscriber::start(
        &c.engine,
        (c.server_id, 10),
        ID,
        me,
        ("00".into(), Exchange::Classic),
        sub_link,
        on_end,
    );
    let request = sub_end.next().await.expect("key request");
    assert_eq!(
        control(&request).map(|(k, _)| k),
        Some(ControlKind::KeyRequest)
    );
    drop(sub_end);
    assert_eq!(end.await.expect("ended"), BroadcastEnd::Closed);
}

/// A connected engine with users 2 and 6 in the own channel, 3 in another one and 4 without a
/// certificate, and a relay bot whose relay carries plugin data.
async fn with_bot() -> Connected {
    with_bot_relay().await.0
}

/// [`with_bot`]; the relay's UDP port is the returned socket, where nothing answers: what
/// arrives there shows the engine dials the relay.
async fn with_bot_relay() -> (Connected, tokio::net::UdpSocket) {
    let mut c = connect(
        Welcome::default()
            .channel(1, 0, "Lobby")
            .user(2, "Alex", 0, Some("aa11"))
            .user(3, "Bea", 1, Some("bb22"))
            .user(4, "Cy", 0, None)
            .user(6, "Dee", 0, Some("cc33")),
        "Me",
    )
    .await;
    let udp = std::net::UdpSocket::bind("127.0.0.1:0").expect("udp");
    udp.set_nonblocking(true).expect("nonblocking");
    let mut ann = test_bot::announcement(7, 1);
    ann.udp = udp.local_addr().expect("udp addr").port();
    ann.uses = Some(vec![RelayUse::PluginData]);
    ann.broadcast = Some(4);
    test_bot::announce(&mut c, ann).await;
    (c, tokio::net::UdpSocket::from_std(udp).expect("udp"))
}

/// Waits until the engine sends something to the relay.
async fn dialed(udp: &tokio::net::UdpSocket) {
    let mut buf = vec![0u8; 2048];
    let (len, _) = tokio::time::timeout(crate::test_server::WAIT, udp.recv_from(&mut buf))
        .await
        .expect("dialed in time")
        .expect("datagram");
    assert!(len > 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broadcast_that_cannot_start_falls_back_until_the_retry() {
    let mut c = connect(Welcome::default().user(2, "Alex", 0, Some("aa11")), "Me").await;
    let sid = c.server_id;
    let engine = c.engine.clone();
    let relay = engine.direct().plugin_relay();
    // Switched off, or a message without a valid plugin id: nothing starts.
    c.engine.plugin_relay_set_enabled(false);
    c.engine
        .plugin_relay_broadcast(sid, "dice", (1, 0), b"1".to_vec(), &[2], false);
    c.engine.plugin_relay_set_enabled(true);
    c.engine
        .plugin_relay_broadcast(sid, "", (1, 0), b"1".to_vec(), &[2], false);
    c.engine
        .plugin_relay_broadcast(sid + 1000, "dice", (1, 0), b"1".to_vec(), &[2], false);
    assert!(lock(&relay.broadcasts).own.is_empty());
    // No relay here: it is down for a while and the next sends do not try again.
    c.engine
        .plugin_relay_broadcast(sid, "dice", (1, 0), b"1".to_vec(), &[2], false);
    assert_eq!(
        next_state(&mut c).await,
        PluginBroadcastState::Down {
            retry_in: RETRY_AFTER
        }
    );
    c.engine
        .plugin_relay_broadcast(sid, "dice", (1, 0), b"2".to_vec(), &[2], false);
    assert!(matches!(
        lock(&relay.broadcasts).own.get(&sid),
        Some(Own::Off { .. })
    ));
    c.engine.plugin_relay_reset(sid);
    assert_eq!(next_state(&mut c).await, PluginBroadcastState::Ended);
    assert_eq!(next_joined(&mut c).await, Vec::<u32>::new());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn messages_wait_while_the_bot_starts_the_broadcast() {
    let mut c = with_bot().await;
    let sid = c.server_id;
    c.engine
        .plugin_relay_broadcast(sid, "dice", (1, 0), b"1".to_vec(), &[2], false);
    let PeerMessage::BroadcastRequest {
        rid,
        max,
        kind,
        media,
    } = test_bot::received(&c)
    else {
        panic!("not a broadcast request");
    };
    assert_eq!((max, kind, media), (4, Some(RelayUse::PluginData), false));
    // Sent while it starts: new receivers are remembered, messages wait in a bounded queue,
    // and the ones that reached others through Mumble do not wait.
    c.engine
        .plugin_relay_broadcast(sid, "dice", (1, 0), b"2".to_vec(), &[2, 6], true);
    for n in 0..EARLY_MESSAGES {
        c.engine
            .plugin_relay_broadcast(sid, "dice", (1, 0), vec![n as u8], &[6], false);
    }
    {
        let state = lock(&c.engine.direct().plugin_relay().broadcasts);
        let Some(Own::Starting { wanted, early }) = state.own.get(&sid) else {
            panic!("not starting");
        };
        assert_eq!(wanted, &vec![2, 6]);
        assert_eq!(early.envelopes.len(), EARLY_MESSAGES);
        assert!(early.full);
    }
    test_bot::send(
        &c,
        test_bot::BOT,
        &PeerMessage::BroadcastError {
            rid,
            reason: BroadcastErrorReason::Denied,
        },
    );
    assert_eq!(
        next_state(&mut c).await,
        PluginBroadcastState::Down {
            retry_in: RETRY_AFTER
        }
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_live_broadcast_admits_receivers_and_lets_them_go() {
    let mut c = with_bot().await;
    let sid = c.server_id;
    let engine = c.engine.clone();
    let relay = engine.direct().plugin_relay();
    let mut early = Early::default();
    assert!(early.push(1, envelope(1, b"1")));
    lock(&relay.broadcasts).own.insert(
        sid,
        Own::Starting {
            wanted: vec![2, 3, 4],
            early,
        },
    );
    let (pub_link, mut pub_end) = link(false);
    let (me, _) = cert();
    c.engine
        .plugin_broadcast_opened(sid, Some((ID, me, pub_link)));
    // Only the wanted ones still in the channel with a certificate are admitted.
    assert_eq!(next_state(&mut c).await, PluginBroadcastState::Live);
    assert_eq!(next_joined(&mut c).await, vec![2]);
    assert!(matches!(
        test_bot::received(&c),
        PeerMessage::BroadcastAdmit {
            id: ID,
            viewer: 2,
            ..
        }
    ));

    // A send to the known receiver goes out as one unit; a new receiver is admitted with it.
    c.engine
        .plugin_relay_broadcast(sid, "dice", (1, 0), b"x".to_vec(), &[2], true);
    assert!(control(&pub_end.next().await.expect("unit")).is_none());
    c.engine
        .plugin_relay_broadcast(sid, "dice", (1, 0), b"y".to_vec(), &[2, 4, 6], false);
    assert_eq!(next_joined(&mut c).await, vec![2, 6]);
    let PeerMessage::BroadcastAdmit { rid, viewer: 6, .. } = test_bot::received(&c) else {
        panic!("not the admission of 6");
    };
    // The bot refuses 6: it leaves the broadcast again.
    test_bot::send(
        &c,
        test_bot::BOT,
        &PeerMessage::BroadcastError {
            rid,
            reason: BroadcastErrorReason::Full,
        },
    );
    assert_eq!(next_joined(&mut c).await, vec![2]);

    // 2 moves to another channel: kicked from the broadcast.
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(2),
            channel_id: Some(1),
            ..Default::default()
        },
    );
    assert_eq!(next_joined(&mut c).await, Vec::<u32>::new());
    assert!(matches!(
        test_bot::received(&c),
        PeerMessage::BroadcastKick { id: ID, viewer: 2 }
    ));

    // The relay closes the broadcast: down for a while.
    drop(pub_end);
    assert_eq!(
        next_state(&mut c).await,
        PluginBroadcastState::Down {
            retry_in: RETRY_AFTER
        }
    );
    assert_eq!(next_joined(&mut c).await, Vec::<u32>::new());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broadcast_that_could_not_open_is_down() {
    let mut c = connect(Welcome::default(), "Me").await;
    let sid = c.server_id;
    let engine = c.engine.clone();
    let relay = engine.direct().plugin_relay();
    // Nothing was starting (switched off meanwhile): nothing to report.
    c.engine
        .plugin_broadcast_opened(sid, None::<(BroadcastId, CertKey, FakeLink)>);
    assert!(lock(&relay.broadcasts).own.is_empty());
    lock(&relay.broadcasts).own.insert(
        sid,
        Own::Starting {
            wanted: Vec::new(),
            early: Early::default(),
        },
    );
    c.engine
        .plugin_broadcast_opened(sid, None::<(BroadcastId, CertKey, FakeLink)>);
    assert_eq!(
        next_state(&mut c).await,
        PluginBroadcastState::Down {
            retry_in: RETRY_AFTER
        }
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_joined_broadcast_asks_for_keys_while_the_sender_is_in_the_channel() {
    let c = with_bot().await;
    let sid = c.server_id;
    let engine = c.engine.clone();
    let relay = engine.direct().plugin_relay();
    let receiving = |key: Key| lock(&relay.broadcasts).receiving.contains_key(&key);
    // Joining a relay that does not answer gives nothing.
    let token = RelayToken::parse(&"t".repeat(43)).expect("token");
    assert!(c.engine.join_plugin_broadcast(sid, &token).await.is_none());
    assert!(
        c.engine
            .join_plugin_broadcast(sid + 1000, &token)
            .await
            .is_none()
    );

    // The sender is in another channel, or relay plugin data was switched off meanwhile.
    let (other, _) = link(false);
    let (me, _) = cert();
    c.engine
        .plugin_broadcast_joined((sid, 3), ID, "bb22".into(), me, other);
    assert!(!receiving((sid, 3)));
    c.engine.plugin_relay_set_enabled(false);
    let (off, _) = link(false);
    let (me, _) = cert();
    c.engine
        .plugin_broadcast_joined((sid, 2), ID, "aa11".into(), me, off);
    assert!(!receiving((sid, 2)));
    c.engine.plugin_relay_set_enabled(true);

    let (sub_link, mut sub_end) = link(false);
    let (me, _) = cert();
    c.engine
        .plugin_broadcast_joined((sid, 2), ID, "aa11".into(), me, sub_link);
    assert!(receiving((sid, 2)));
    let request = sub_end.next().await.expect("key request");
    assert_eq!(
        control(&request).map(|(k, _)| k),
        Some(ControlKind::KeyRequest)
    );
    // 2 leaves the server: its broadcast goes.
    c.engine.plugin_relay_left(sid, 2);
    assert!(!receiving((sid, 2)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn received_envelopes_are_delivered_once_and_only_while_switched_on() {
    let mut c = connect(Welcome::default(), "Me").await;
    let key = (c.server_id, 10);
    c.engine.plugin_broadcast_received(key, b"not an envelope");
    c.engine.plugin_relay_set_enabled(false);
    c.engine
        .plugin_broadcast_received(key, &envelope(1, b"off"));
    c.engine.plugin_relay_set_enabled(true);
    c.engine.plugin_broadcast_received(key, &envelope(1, b"on"));
    c.engine
        .plugin_broadcast_received(key, &envelope(1, b"repeat"));
    c.engine
        .plugin_broadcast_received(key, &envelope(2, b"next"));
    assert_eq!(next_data(&mut c).await, (10, b"on".to_vec()));
    assert_eq!(next_data(&mut c).await, (10, b"next".to_vec()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_publisher_ignores_what_is_not_for_it_and_answers_only_admitted_receivers() {
    let mut c = connect(Welcome::default(), "Me").await;
    let (pub_link, pub_end) = link(true);
    let (a_link, a_end) = link(true);
    let (b_link, b_end) = link(true);
    let (publisher, pub_hash) = start_publisher(pub_link, Early::default(), Box::new(|_| {}));
    let to_publisher = pub_end.to_client.clone();
    let control = |kind, payload: &[u8]| {
        BroadcastMessage::Media(Message::Control {
            kind,
            payload: payload.to_vec(),
        })
    };
    for junk in [
        control(media::ControlKind::Description, b"{}"),
        control(media::ControlKind::Keyframe, &[0, 1]),
        control(media::ControlKind::KeyRequest, &[0]),
        control(media::ControlKind::KeyRequest, &[0, 1, 0xff, 0xff, 0xff]),
        control(media::ControlKind::Gone, &[0, 9]),
        BroadcastMessage::Media(Message::Track {
            channel: media::CHANNEL_PLUGIN_DATA,
            payload: vec![0; 8],
        }),
    ] {
        to_publisher.send(junk).expect("publisher");
    }
    let (_a, a_hash) = start_subscriber(&c, 10, &pub_hash, Exchange::Hybrid, a_link);
    let (_b, _) = start_subscriber(&c, 11, &pub_hash, Exchange::Hybrid, b_link);
    publisher.admit(&a_hash);
    let mut relay = relay(pub_end, vec![a_end, b_end]);
    // Only A was admitted: the request of B is refused and gets no keys.
    assert_eq!(relay.seen().await, Seen::Key(1));
    publisher.send(envelope(1, b"1"), 1, false, false);
    assert_eq!(relay.seen().await, Seen::Data);
    assert_eq!(next_data(&mut c).await, (10, b"1".to_vec()));
}

/// An engine without a server, for tests on paused time.
fn idle_engine() -> (tempfile::TempDir, Engine) {
    let dir = tempfile::tempdir().expect("dir");
    let (engine, _) = Engine::new(
        dir.path(),
        crate::SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    (dir, engine)
}

#[tokio::test(start_paused = true)]
async fn a_receiver_refuses_keys_of_someone_else_and_asks_again() {
    let (_dir, engine) = idle_engine();
    let (pub_link, pub_end) = link(false);
    let (sub_link, sub_end) = link(false);
    let (publisher, _) = start_publisher(pub_link, Early::default(), Box::new(|_| {}));
    let (me, sub_hash) = cert();
    publisher.admit(&sub_hash);
    // It expects the keys of another certificate than the publisher's.
    let _subscriber = Subscriber::start(
        &engine,
        (1, 10),
        ID,
        me,
        ("00ff".into(), Exchange::Classic),
        sub_link,
        Box::new(|_| {}),
    );
    // A control message that is no key, and a key chunk that is no key message: ignored.
    for junk in [
        control_message(false, ControlKind::Gone, vec![0, 1]),
        control_message(false, ControlKind::Key, vec![0xff; 4]),
    ] {
        sub_end.to_client.send(junk).expect("subscriber");
    }
    let mut relay = relay(pub_end, vec![sub_end]);
    assert_eq!(relay.request().await, 1);
    assert_eq!(relay.seen().await, Seen::Key(1));
    assert_eq!(relay.request().await, 1, "asked again");
}

#[tokio::test]
async fn a_receiver_whose_link_is_gone_at_once_ends_as_lost() {
    let (_dir, engine) = idle_engine();
    let (sub_link, sub_end) = link(false);
    drop(sub_end.units);
    let (on_end, end) = ended();
    let (me, _) = cert();
    let _subscriber = Subscriber::start(
        &engine,
        (1, 10),
        ID,
        me,
        ("00".into(), Exchange::Classic),
        sub_link,
        on_end,
    );
    assert_eq!(end.await.expect("ended"), BroadcastEnd::Lost);
}

#[test]
fn pieces_beyond_the_largest_envelope_drop_the_message() {
    let mut pieces = Pieces::default();
    let mut first = vec![0, 2];
    first.extend(std::iter::repeat_n(1u8, MAX_ENVELOPE));
    assert_eq!(pieces.push(&first), None);
    assert_eq!(pieces.push(&[1, 2, 9]), None);
    assert_eq!(pieces.push(&[0, 1, 7]), Some(vec![7]));
    let debug = format!("{:?}", Broadcasts::default());
    assert!(debug.contains("own: 0"), "{debug}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_started_broadcast_dials_the_relay_and_is_down_when_it_does_not_answer() {
    let (mut c, udp) = with_bot_relay().await;
    let sid = c.server_id;
    c.engine
        .plugin_relay_broadcast(sid, "dice", (1, 0), b"1".to_vec(), &[2], false);
    let PeerMessage::BroadcastRequest { rid, .. } = test_bot::received(&c) else {
        panic!("not a broadcast request");
    };
    test_bot::send(
        &c,
        test_bot::BOT,
        &PeerMessage::Broadcast {
            rid,
            id: ID,
            token: RelayToken::parse(&"p".repeat(43)).expect("token"),
            ttl: 30,
            media: false,
        },
    );
    dialed(&udp).await;
    assert_eq!(
        next_state(&mut c).await,
        PluginBroadcastState::Down {
            retry_in: RETRY_AFTER
        }
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_token_for_a_sender_in_the_channel_makes_the_engine_join() {
    let (c, udp) = with_bot_relay().await;
    test_bot::send(
        &c,
        test_bot::BOT,
        &PeerMessage::BroadcastToken {
            id: ID,
            token: RelayToken::parse(&"s".repeat(43)).expect("token"),
            ttl: 30,
            sharer: 2,
            kind: mumcord_p2p::BroadcastKind::PluginData,
            media: false,
        },
    );
    dialed(&udp).await;
}
