//! An in-process community relay with its relay bot, for the screen-share broadcast tests
//! (spec 07, FR-7.40 – FR-7.52), so the relay fan-out runs without mumpeer.
//!
//! [`Relay`] is the relay side of the broadcast protocol (mumpeer `docs/protocol.md`
//! "Screen-share broadcasts"), over QUIC only: it pins nothing and requires a client
//! certificate like mumpeer, takes the `bind` of a broadcast token on the first bidirectional
//! stream and answers `ready` (or an error code). After that every unit (old format) or message
//! (media profile) travels on its own unidirectional stream, and the relay routes them like
//! mumpeer does:
//!
//! - the publisher's media goes to every subscriber, video only up to the temporal layer the
//!   subscriber asked for with `layers`; the stream description (media profile) is kept for
//!   subscribers that join later;
//! - a subscriber's `keyreq` and `want` go to the publisher with the subscriber's slot in front,
//!   its keyframe request goes to the publisher as it is;
//! - the publisher's `key` goes to the subscriber in its slot, without the slot;
//! - a subscriber that leaves becomes a `gone` with its slot for the publisher, and a publisher
//!   that leaves ends the broadcast for its subscribers (`closed`).
//!
//! [`Relay::lose`] drops every link at once, like a relay that crashed. What the relay saw is in
//! [`RelayLog`].
//!
//! [`Bot`] is the relay bot: a registered user with a certificate hash on the
//! [`FakeServer`](super::FakeServer) (a [`super::Puppet`]), so clients accept its announcement.
//! [`Bot::announce`] sends the relay to everyone; the bot answers `bcast-req` with a broadcast
//! and its publisher token and `bcast-admit` with a subscriber token for the viewer, refuses
//! either when [`BotConfig`] says so, and records `bcast-kick`. What it saw is in [`BotLog`].

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;
use mumcord_p2p::broadcast::{
    Bind, BindRole, Content, ControlKind, HEADER_LEN, Header, profile, split_slot,
};
use mumcord_p2p::media::{self, ControlKind as MediaControl};
use mumcord_p2p::quinn;
use mumcord_p2p::{
    BroadcastErrorReason, BroadcastId, BroadcastKind, PEER_DATA_ID, PeerMessage, RelayAnnouncement,
    RelayState, RelayToken, Unit,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{DigitallySignedStruct, DistinguishedName, SignatureScheme};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;

use super::client::WAIT;
use super::{FakeServer, Puppet};

/// The certificate hash the bot has on the Mumble server.
pub const BOT_HASH: &str = "b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0";

/// What the relay saw.
#[derive(Debug, Default, Clone)]
pub struct RelayLog {
    /// Publisher binds that got `ready`.
    pub publishers: usize,
    /// Subscriber binds that got `ready`.
    pub subscribers: usize,
    /// Binds refused with an error code.
    pub refused: usize,
    /// Keyframe requests passed to a publisher.
    pub keyframe_requests: usize,
    /// Key request chunks dropped on purpose ([`Relay::drop_key_requests`]).
    pub dropped_key_requests: usize,
    /// Every `layers` value a subscriber sent.
    pub layers: Vec<u8>,
    /// Video frames held back from a subscriber above its `layers`.
    pub filtered: usize,
    /// Media units or messages delivered to subscribers.
    pub delivered: usize,
    /// Key answers passed from a publisher to a subscriber.
    pub keys: usize,
    /// `gone` messages sent to a publisher.
    pub gone: usize,
}

/// One item for a link's writer: an old-format unit or a media-profile message.
enum Item {
    Unit(Vec<u8>),
    Message(profile::Message),
}

type Tx = mpsc::UnboundedSender<Item>;

/// What a token binds.
struct Ticket {
    id: u64,
    role: BindRole,
}

struct Subscriber {
    tx: Tx,
    /// Highest temporal layer the subscriber wants.
    layer: u8,
    connection: quinn::Connection,
}

/// One broadcast at the relay.
#[derive(Default)]
struct Cast {
    publisher: Option<(Tx, quinn::Connection)>,
    subscribers: BTreeMap<u16, Subscriber>,
    next_slot: u16,
    /// The last stream description (media profile), for subscribers that join later.
    description: Option<Vec<u8>>,
}

#[derive(Default)]
struct State {
    casts: HashMap<u64, Cast>,
    tokens: HashMap<String, Ticket>,
    /// Error code every `bind` is refused with, while set.
    refuse: Option<&'static str>,
    /// Key request chunks still to drop.
    drop_key_requests: usize,
    connections: Vec<quinn::Connection>,
    log: RelayLog,
}

struct Inner {
    udp: u16,
    /// Never accepted from: TLS over TCP only starts when QUIC fails, which it does not here.
    tcp: std::net::TcpListener,
    fingerprint: [u8; 32],
    state: Mutex<State>,
    changed: Notify,
    endpoint: quinn::Endpoint,
    accept: Mutex<Option<JoinHandle<()>>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.endpoint.close(0u32.into(), b"gone");
        if let Some(accept) = lock(&self.accept).take() {
            accept.abort();
        }
    }
}

/// The fake relay; clones share it, and it stops when the last one is dropped.
#[derive(Clone)]
pub struct Relay(Arc<Inner>);

impl Relay {
    pub async fn start() -> Self {
        let generated =
            rcgen::generate_simple_self_signed(vec!["relay".to_owned()]).expect("relay cert");
        let fingerprint = Sha256::digest(generated.cert.der()).into();
        let mut config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .expect("tls 1.3")
        .with_client_cert_verifier(Arc::new(AnyClientCert))
        .with_single_cert(
            vec![CertificateDer::clone(generated.cert.der())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                generated.signing_key.serialize_der(),
            )),
        )
        .expect("server config");
        config.alpn_protocols = vec![b"mumpeer/1".to_vec()];
        let quic = quinn::ServerConfig::with_crypto(Arc::new(
            quinn::crypto::rustls::QuicServerConfig::try_from(Arc::new(config))
                .expect("quic config"),
        ));
        let endpoint =
            quinn::Endpoint::server(quic, "127.0.0.1:0".parse().expect("addr")).expect("quic");
        let inner = Arc::new(Inner {
            udp: endpoint.local_addr().expect("addr").port(),
            tcp: std::net::TcpListener::bind("127.0.0.1:0").expect("tcp"),
            fingerprint,
            state: Mutex::default(),
            changed: Notify::new(),
            endpoint: endpoint.clone(),
            accept: Mutex::default(),
        });
        let weak = Arc::downgrade(&inner);
        let accept = tokio::spawn(async move {
            while let Some(incoming) = endpoint.accept().await {
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                tokio::spawn(serve(incoming, Relay(inner)));
            }
        });
        *lock(&inner.accept) = Some(accept);
        Self(inner)
    }

    /// The announcement of this relay as the bot sends it.
    pub fn announcement(&self, seq: u32, broadcast: Option<u16>, media: bool) -> RelayAnnouncement {
        RelayAnnouncement {
            host: "127.0.0.1".to_owned(),
            udp: self.0.udp,
            tcp: self.0.tcp.local_addr().expect("addr").port(),
            fingerprint: self.0.fingerprint,
            state: RelayState::Up,
            seq,
            uses: None,
            broadcast,
            plugin_data_kbps: None,
            registered_only: false,
            media,
        }
    }

    /// Refuses every following `bind` with `code` (`None`: binds work again).
    pub fn refuse_binds(&self, code: Option<&'static str>) {
        self.state().refuse = code;
    }

    /// Drops the next `count` key request chunks of subscribers, so they have to ask again.
    pub fn drop_key_requests(&self, count: usize) {
        self.state().drop_key_requests = count;
    }

    /// Ends every subscriber link with `reason` (`deleted`, `revoked`, …) and keeps the
    /// publisher, like a bot that removed the viewers.
    pub fn end_subscribers(&self, reason: &str) {
        let connections: Vec<_> = self
            .state()
            .casts
            .values()
            .flat_map(|cast| cast.subscribers.values().map(|s| s.connection.clone()))
            .collect();
        for connection in connections {
            connection.close(0u32.into(), reason.as_bytes());
        }
    }

    /// Drops every link at once and takes no new ones, like a relay that crashed.
    pub fn lose(&self) {
        let connections = {
            let mut state = self.state();
            state.casts.clear();
            std::mem::take(&mut state.connections)
        };
        self.0.endpoint.set_server_config(None);
        for connection in connections {
            connection.close(0u32.into(), b"lost");
        }
    }

    pub fn log(&self) -> RelayLog {
        self.state().log.clone()
    }

    /// Waits until `check` accepts the log; fails the test after [`WAIT`].
    pub async fn wait(&self, what: &str, mut check: impl FnMut(&RelayLog) -> bool) -> RelayLog {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let changed = self.0.changed.notified();
            let log = self.log();
            if check(&log) {
                return log;
            }
            if tokio::time::timeout_at(deadline, changed).await.is_err() {
                let log = self.log();
                assert!(check(&log), "timed out waiting for {what}: {log:?}");
                return log;
            }
        }
    }

    /// A new broadcast `id` with its publisher token (the bot's side).
    fn create(&self, id: u64, token: &RelayToken) {
        let mut state = self.state();
        state.casts.insert(id, Cast::default());
        state.tokens.insert(
            token.expose().to_owned(),
            Ticket {
                id,
                role: BindRole::Publisher,
            },
        );
    }

    /// A subscriber token for broadcast `id` (the bot's side).
    fn admit(&self, id: u64, token: &RelayToken) {
        self.state().tokens.insert(
            token.expose().to_owned(),
            Ticket {
                id,
                role: BindRole::Subscriber,
            },
        );
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.0.state)
    }

    fn changed(&self) {
        self.0.changed.notify_waiters();
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Where a bound link is.
#[derive(Clone, Copy)]
enum Role {
    Publisher,
    Subscriber(u16),
}

/// Binds the token of `bind` for `connection`; the error code to send otherwise.
fn bind(
    relay: &Relay,
    bind: &[u8],
    tx: &Tx,
    connection: &quinn::Connection,
) -> Result<(u64, Role, bool), &'static str> {
    let bind = Bind::decode(bind).map_err(|_| "bad_request")?;
    let mut state = relay.state();
    if let Some(code) = state.refuse {
        state.log.refused += 1;
        return Err(code);
    }
    let ticket = state
        .tokens
        .get(bind.token.expose())
        .ok_or("unknown_token")?;
    if Some(ticket.role) != bind.role {
        return Err("not_allowed");
    }
    let (id, role) = (ticket.id, ticket.role);
    let State {
        casts,
        connections,
        log,
        ..
    } = &mut *state;
    let cast = casts.get_mut(&id).ok_or("unknown_token")?;
    connections.push(connection.clone());
    let role = match role {
        BindRole::Publisher => {
            cast.publisher = Some((tx.clone(), connection.clone()));
            log.publishers += 1;
            Role::Publisher
        }
        BindRole::Subscriber => {
            let slot = cast.next_slot;
            cast.next_slot += 1;
            if let Some(description) = &cast.description {
                drop(tx.send(Item::Message(profile::Message::Control {
                    kind: MediaControl::Description,
                    payload: description.clone(),
                })));
            }
            cast.subscribers.insert(
                slot,
                Subscriber {
                    tx: tx.clone(),
                    layer: mumcord_p2p::broadcast::MAX_TEMPORAL_LAYER,
                    connection: connection.clone(),
                },
            );
            log.subscribers += 1;
            Role::Subscriber(slot)
        }
    };
    Ok((id, role, bind.media))
}

/// Serves one relay link: the bind, then the units or messages of one side of a broadcast.
async fn serve(incoming: quinn::Incoming, relay: Relay) {
    let Ok(connection) = incoming.await else {
        return;
    };
    let Ok((mut control, recv)) = connection.accept_bi().await else {
        return;
    };
    let mut recv = BufReader::new(recv);
    let mut line = Vec::new();
    if recv.read_until(b'\n', &mut line).await.is_err() {
        return;
    }
    let (tx, rx) = mpsc::unbounded_channel();
    let bound = bind(&relay, line.trim_ascii_end(), &tx, &connection);
    relay.changed();
    let (id, role, media) = match bound {
        Ok(bound) => bound,
        Err(code) => {
            let error = format!("{{\"v\":1,\"t\":\"error\",\"code\":\"{code}\"}}\n");
            drop(control.write_all(error.as_bytes()).await);
            drop(control.finish());
            // Give the client time to read the error before the connection closes.
            drop(tokio::time::timeout(Duration::from_secs(2), connection.closed()).await);
            return;
        }
    };
    if control
        .write_all(b"{\"v\":1,\"t\":\"ready\"}\n")
        .await
        .is_err()
    {
        return;
    }
    let writer = tokio::spawn(write_items(connection.clone(), rx, media));
    let mut reader = profile::MessageReader::new();
    while let Ok(mut stream) = connection.accept_uni().await {
        let Ok(bytes) = stream.read_to_end(8 * 1024 * 1024).await else {
            break;
        };
        if media {
            reader.push(&bytes);
            while let Ok(Some(message)) = reader.next_message() {
                route_message(&relay, id, role, message);
            }
        } else if bytes.len() >= HEADER_LEN
            && let Ok(header) = Header::decode(&bytes)
        {
            route_unit(&relay, id, role, header, bytes);
        }
        relay.changed();
    }
    writer.abort();
    left(&relay, id, role, media);
    relay.changed();
    // The control stream stays open until here; dropping it ends the link.
    drop(control);
}

/// Writes every item on its own unidirectional stream, in order; a media link starts its
/// document with the first one.
async fn write_items(
    connection: quinn::Connection,
    mut items: mpsc::UnboundedReceiver<Item>,
    media: bool,
) {
    let mut writer = profile::MessageWriter::new();
    let mut first = true;
    while let Some(item) = items.recv().await {
        let mut bytes = Vec::new();
        match item {
            Item::Unit(unit) => bytes = unit,
            Item::Message(message) => {
                if media && first {
                    bytes.extend_from_slice(writer.opening());
                }
                let Ok(encoded) = writer.encode(&message) else {
                    continue;
                };
                bytes.extend_from_slice(encoded);
            }
        }
        first = false;
        let sent = async {
            let mut stream = connection.open_uni().await?;
            stream.write_all(&bytes).await?;
            stream.finish()?;
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        };
        if sent.await.is_err() {
            return;
        }
    }
}

/// The side of broadcast `id` at `role` is gone: a subscriber becomes a `gone` for the
/// publisher, a publisher ends the broadcast.
fn left(relay: &Relay, id: u64, role: Role, media: bool) {
    let mut state = relay.state();
    let Some(cast) = state.casts.get_mut(&id) else {
        return;
    };
    match role {
        Role::Subscriber(slot) => {
            if cast.subscribers.remove(&slot).is_some()
                && let Some((publisher, _)) = &cast.publisher
            {
                let payload = slot.to_be_bytes().to_vec();
                let item = if media {
                    Item::Message(profile::Message::Control {
                        kind: MediaControl::Gone,
                        payload,
                    })
                } else {
                    Item::Unit(Unit::control(ControlKind::Gone, &payload).expect("gone"))
                };
                drop(publisher.send(item));
                state.log.gone += 1;
            }
        }
        Role::Publisher => {
            if let Some(cast) = state.casts.remove(&id) {
                for subscriber in cast.subscribers.values() {
                    subscriber.connection.close(0u32.into(), b"closed");
                }
            }
        }
    }
}

/// Routes one old-format unit that `role` sent.
fn route_unit(relay: &Relay, id: u64, role: Role, header: Header, unit: Vec<u8>) {
    let mut state = relay.state();
    let State {
        casts,
        log,
        drop_key_requests,
        ..
    } = &mut *state;
    let Some(cast) = casts.get_mut(&id) else {
        return;
    };
    let payload = &unit[HEADER_LEN..];
    match (role, header.content) {
        (Role::Publisher, Content::Video { temporal_layer, .. }) => {
            for subscriber in cast.subscribers.values() {
                if temporal_layer > subscriber.layer {
                    log.filtered += 1;
                } else if subscriber.tx.send(Item::Unit(unit.clone())).is_ok() {
                    log.delivered += 1;
                }
            }
        }
        (Role::Publisher, Content::Audio | Content::Data) => {
            for subscriber in cast.subscribers.values() {
                drop(subscriber.tx.send(Item::Unit(unit.clone())));
            }
        }
        (Role::Publisher, Content::Control(ControlKind::Key)) => {
            if let Some((slot, rest)) = split_slot(payload)
                && let Some(subscriber) = cast.subscribers.get(&slot)
                && let Ok(key) = Unit::control(ControlKind::Key, rest)
            {
                drop(subscriber.tx.send(Item::Unit(key)));
                log.keys += 1;
            }
        }
        (Role::Subscriber(slot), Content::Control(kind)) => {
            let route = Route {
                log,
                drop_key_requests,
            };
            to_publisher(cast, route, slot, kind, payload, |kind, payload| {
                Unit::control(kind, &payload).ok().map(Item::Unit)
            });
        }
        _ => {}
    }
}

/// Routes one media-profile message that `role` sent.
fn route_message(relay: &Relay, id: u64, role: Role, message: profile::Message) {
    let mut state = relay.state();
    let State {
        casts,
        log,
        drop_key_requests,
        ..
    } = &mut *state;
    let Some(cast) = casts.get_mut(&id) else {
        return;
    };
    match (role, message) {
        (Role::Publisher, profile::Message::Track { channel, payload }) => {
            let layer = match media::channel_use(channel) {
                Some(media::ChannelUse::VideoLayer(layer)) => Some(layer),
                _ => None,
            };
            for subscriber in cast.subscribers.values() {
                if layer.is_some_and(|l| l > subscriber.layer) {
                    log.filtered += 1;
                    continue;
                }
                let track = profile::Message::Track {
                    channel,
                    payload: payload.clone(),
                };
                if subscriber.tx.send(Item::Message(track)).is_ok() && layer.is_some() {
                    log.delivered += 1;
                }
            }
        }
        (Role::Publisher, profile::Message::Control { kind, payload }) => match kind {
            MediaControl::Description => {
                for subscriber in cast.subscribers.values() {
                    drop(subscriber.tx.send(Item::Message(profile::Message::Control {
                        kind,
                        payload: payload.clone(),
                    })));
                }
                cast.description = Some(payload);
            }
            MediaControl::Key => {
                if let Some((slot, rest)) = split_slot(&payload)
                    && let Some(subscriber) = cast.subscribers.get(&slot)
                {
                    drop(subscriber.tx.send(Item::Message(profile::Message::Control {
                        kind,
                        payload: rest.to_vec(),
                    })));
                    log.keys += 1;
                }
            }
            _ => {}
        },
        (Role::Subscriber(slot), profile::Message::Control { kind, payload }) => {
            let Some(kind) = legacy_kind(kind) else {
                return;
            };
            let route = Route {
                log,
                drop_key_requests,
            };
            to_publisher(cast, route, slot, kind, &payload, |kind, payload| {
                let kind = media_kind(kind);
                Some(Item::Message(profile::Message::Control { kind, payload }))
            });
        }
        (Role::Subscriber(_), profile::Message::Track { .. }) => {}
    }
}

/// The parts of the state a subscriber's control message touches besides its broadcast.
struct Route<'a> {
    log: &'a mut RelayLog,
    drop_key_requests: &'a mut usize,
}

/// Handles a control message from the subscriber in `slot`, in either format: `make` builds
/// the item for the publisher.
fn to_publisher(
    cast: &mut Cast,
    route: Route<'_>,
    slot: u16,
    kind: ControlKind,
    payload: &[u8],
    make: impl Fn(ControlKind, Vec<u8>) -> Option<Item>,
) {
    let Route {
        log,
        drop_key_requests,
    } = route;
    let forward = match kind {
        ControlKind::KeyRequest if *drop_key_requests > 0 => {
            *drop_key_requests -= 1;
            log.dropped_key_requests += 1;
            None
        }
        ControlKind::KeyRequest | ControlKind::Want => {
            let mut with_slot = slot.to_be_bytes().to_vec();
            with_slot.extend_from_slice(payload);
            make(kind, with_slot)
        }
        ControlKind::KeyframeRequest => {
            log.keyframe_requests += 1;
            make(kind, Vec::new())
        }
        ControlKind::Layers => {
            if let (Some(&layer), Some(subscriber)) =
                (payload.first(), cast.subscribers.get_mut(&slot))
            {
                subscriber.layer = layer;
                log.layers.push(layer);
            }
            None
        }
        ControlKind::Key | ControlKind::Gone => None,
    };
    if let (Some(item), Some((publisher, _))) = (forward, &cast.publisher) {
        drop(publisher.send(item));
    }
}

fn legacy_kind(kind: MediaControl) -> Option<ControlKind> {
    Some(match kind {
        MediaControl::KeyRequest => ControlKind::KeyRequest,
        MediaControl::Key => ControlKind::Key,
        MediaControl::Keyframe => ControlKind::KeyframeRequest,
        MediaControl::Layers => ControlKind::Layers,
        MediaControl::Want => ControlKind::Want,
        MediaControl::Gone => ControlKind::Gone,
        MediaControl::Description => return None,
    })
}

fn media_kind(kind: ControlKind) -> MediaControl {
    match kind {
        ControlKind::KeyRequest => MediaControl::KeyRequest,
        ControlKind::Key => MediaControl::Key,
        ControlKind::KeyframeRequest => MediaControl::Keyframe,
        ControlKind::Layers => MediaControl::Layers,
        ControlKind::Want => MediaControl::Want,
        ControlKind::Gone => MediaControl::Gone,
    }
}

// --- The relay bot ---

/// How the bot behaves; change it with [`Bot::config`] at any time.
#[derive(Debug, Clone)]
pub struct BotConfig {
    /// Most viewers per broadcast as announced; `None` offers no broadcasts.
    pub broadcast: Option<u16>,
    /// Announce the media profile.
    pub media: bool,
    /// Answer every `bcast-req` with this refusal.
    pub refuse_broadcast: Option<BroadcastErrorReason>,
    /// Answer every `bcast-admit` with this refusal.
    pub refuse_admit: Option<BroadcastErrorReason>,
}

impl Default for BotConfig {
    fn default() -> Self {
        Self {
            broadcast: Some(4),
            media: true,
            refuse_broadcast: None,
            refuse_admit: None,
        }
    }
}

/// What the bot saw.
#[derive(Debug, Default, Clone)]
pub struct BotLog {
    /// `bcast-req`: sharer, `max` and `media`.
    pub requests: Vec<(u32, u16, bool)>,
    /// `bcast-admit`: viewers.
    pub admits: Vec<u32>,
    /// `bcast-kick`: viewers.
    pub kicks: Vec<u32>,
}

struct BotShared {
    config: Mutex<BotConfig>,
    log: Mutex<BotLog>,
    changed: Notify,
    seq: Mutex<u32>,
}

/// The relay bot of a [`Relay`] on a [`FakeServer`]; it leaves nothing behind when dropped.
pub struct Bot {
    pub session: u32,
    shared: Arc<BotShared>,
    relay: Relay,
    announce: mpsc::UnboundedSender<Vec<u32>>,
    task: JoinHandle<()>,
}

impl Drop for Bot {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Bot {
    /// Logs the bot in as the registered user `relaybot` and starts answering.
    pub fn start(server: &FakeServer, relay: &Relay, config: BotConfig) -> Self {
        let puppet = server.add_puppet("relaybot", Some(77), Some(BOT_HASH));
        let shared = Arc::new(BotShared {
            config: Mutex::new(config),
            log: Mutex::default(),
            changed: Notify::new(),
            seq: Mutex::new(0),
        });
        let (announce, commands) = mpsc::unbounded_channel();
        let session = puppet.session;
        let task = tokio::spawn(run_bot(puppet, relay.clone(), shared.clone(), commands));
        Self {
            session,
            shared,
            relay: relay.clone(),
            announce,
            task,
        }
    }

    /// Sends the relay announcement (with a new `seq`) to everyone else on `server`.
    pub fn announce(&self, server: &FakeServer) {
        let to = server
            .users()
            .into_iter()
            .map(|(session, _)| session)
            .filter(|s| *s != self.session)
            .collect();
        drop(self.announce.send(to));
    }

    /// Changes how the bot behaves from now on.
    pub fn config(&self, change: impl FnOnce(&mut BotConfig)) {
        change(&mut lock(&self.shared.config));
    }

    pub fn log(&self) -> BotLog {
        lock(&self.shared.log).clone()
    }

    pub fn relay(&self) -> &Relay {
        &self.relay
    }

    /// Waits until `check` accepts the log; fails the test after [`WAIT`].
    pub async fn wait(&self, what: &str, mut check: impl FnMut(&BotLog) -> bool) -> BotLog {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let changed = self.shared.changed.notified();
            let log = self.log();
            if check(&log) {
                return log;
            }
            if tokio::time::timeout_at(deadline, changed).await.is_err() {
                let log = self.log();
                assert!(check(&log), "timed out waiting for {what}: {log:?}");
                return log;
            }
        }
    }
}

fn send_peer(puppet: &Puppet, to: u32, message: &PeerMessage) {
    let data = message.encode().expect("peer message");
    puppet.send(
        MessageType::PluginDataTransmission,
        &proto::PluginDataTransmission {
            sender_session: Some(puppet.session),
            receiver_sessions: vec![to],
            data: Some(data),
            data_id: Some(PEER_DATA_ID.to_owned()),
        },
    );
}

/// A token unique within the test run (the relay only compares them).
fn new_token() -> RelayToken {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    RelayToken::parse(&format!("{n:0>43}")).expect("token")
}

async fn run_bot(
    mut puppet: Puppet,
    relay: Relay,
    shared: Arc<BotShared>,
    mut announce: mpsc::UnboundedReceiver<Vec<u32>>,
) {
    let mut next_id = 1u64;
    loop {
        tokio::select! {
            Some(to) = announce.recv() => {
                let ann = {
                    let config = lock(&shared.config);
                    let mut seq = lock(&shared.seq);
                    *seq += 1;
                    relay.announcement(*seq, config.broadcast, config.media)
                };
                for session in to {
                    send_peer(&puppet, session, &PeerMessage::Relay(ann.clone()));
                }
            }
            data = puppet.next::<proto::PluginDataTransmission>(MessageType::PluginDataTransmission) => {
                if data.data_id.as_deref() != Some(PEER_DATA_ID) {
                    continue;
                }
                let (Some(from), Some(bytes)) = (data.sender_session, data.data) else {
                    continue;
                };
                let Ok(message) = PeerMessage::decode(&bytes) else {
                    continue;
                };
                let config = lock(&shared.config).clone();
                match message {
                    PeerMessage::BroadcastRequest { rid, max, media, .. } => {
                        lock(&shared.log).requests.push((from, max, media));
                        let answer = match config.refuse_broadcast {
                            Some(reason) => PeerMessage::BroadcastError { rid, reason },
                            None => {
                                let token = new_token();
                                relay.create(next_id, &token);
                                next_id += 1;
                                PeerMessage::Broadcast {
                                    rid,
                                    id: BroadcastId(next_id - 1),
                                    token,
                                    ttl: 30,
                                    media,
                                }
                            }
                        };
                        send_peer(&puppet, from, &answer);
                    }
                    PeerMessage::BroadcastAdmit { rid, id, viewer } => {
                        lock(&shared.log).admits.push(viewer);
                        if let Some(reason) = config.refuse_admit {
                            send_peer(&puppet, from, &PeerMessage::BroadcastError { rid, reason });
                        } else {
                            let token = new_token();
                            relay.admit(id.0, &token);
                            send_peer(
                                &puppet,
                                viewer,
                                &PeerMessage::BroadcastToken {
                                    id,
                                    token,
                                    ttl: 30,
                                    sharer: from,
                                    kind: BroadcastKind::ScreenShare,
                                    media: config.media,
                                },
                            );
                        }
                    }
                    PeerMessage::BroadcastKick { viewer, .. } => {
                        lock(&shared.log).kicks.push(viewer);
                    }
                    _ => {}
                }
                shared.changed.notify_waiters();
            }
        }
    }
}

/// Requires a client certificate and accepts any, like mumpeer (the bot's tokens decide).
#[derive(Debug)]
struct AnyClientCert;

impl ClientCertVerifier for AnyClientCert {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.2 is not used".to_owned()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &rustls::crypto::aws_lc_rs::default_provider().signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::aws_lc_rs::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}
