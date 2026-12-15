//! An in-process fake Mumble server for engine integration tests.
//!
//! Engine-level code needs a connected session, and the protocol crate only creates one by
//! logging in to a real server over TLS. [`FakeServer`] is that server, small enough to run
//! inside a test: it listens on `127.0.0.1` with a self-signed certificate, speaks the Mumble
//! TCP control protocol with the protocol crate's own protobuf types, and serves any number of
//! clients at once. It does what a standard server does for the flows the engine relies on:
//!
//! - login: `Version`, `CodecVersion`, the channel tree, a `UserState` for everyone, `ServerSync`
//!   and `ServerConfig`; the other clients see the newcomer's `UserState`;
//! - `Ping` is answered, `PermissionQuery` gets [`Config::permissions`];
//! - `UserState` changes (own or another user's: channel moves, mute, comment, …) are applied
//!   and sent to everyone, with the sender as `actor`;
//! - `TextMessage` goes to the named sessions and the members of the named channels and trees;
//! - `PluginDataTransmission` goes to its receivers, with the sender's session filled in;
//! - a client that leaves (or is [`FakeServer::kick`]ed) becomes a `UserRemove` for the others.
//!
//! There is no UDP, no `CryptSetup` and no voice relay, so voice stays off; there are no ACLs
//! (every request is allowed) and no registration. Everything happens in the order the
//! messages arrive, under one lock, so tests need no sleeps: wait for the engine's events.
//!
//! A [`Puppet`] is a user the test plays itself (a relay bot, for example): it appears to
//! everyone, receives what is sent to it and speaks through [`FakeServer::send_as`].
//!
//! Engines connect through [`client`]: `let alice = fake::client::Client::connected(&server,
//! "alice").await;` creates an engine in a temporary directory with an identity, connects it
//! and trusts the server's certificate.
#![allow(dead_code)]

pub mod client;
pub mod relay;
pub mod share;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};

use bytes::BytesMut;
use mumble_client_protocol::cert_hash;
use mumble_client_protocol::framing::{self, Frame, MessageType};
use mumble_client_protocol::proto;
use prost::Message;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{DigitallySignedStruct, DistinguishedName, SignatureScheme};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// Permissions of a regular user on a standard server: traverse, enter, speak, whisper, text
/// message, make temporary channel and listen.
pub const USER_PERMISSIONS: u32 = 0x2 | 0x4 | 0x8 | 0x100 | 0x200 | 0x400 | 0x800;

/// One channel of the tree; the root (id 0) always exists and is not listed.
#[derive(Debug, Clone)]
pub struct ChannelSpec {
    pub id: u32,
    pub parent: u32,
    pub name: String,
}

impl ChannelSpec {
    pub fn new(id: u32, parent: u32, name: &str) -> Self {
        Self {
            id,
            parent,
            name: name.to_owned(),
        }
    }
}

/// Decides whether a plugin data message is relayed (`true`) or dropped; it may change it.
pub type PluginDataFilter = dyn Fn(&mut proto::PluginDataTransmission) -> bool + Send + Sync;

/// What the server looks like.
#[derive(Clone)]
pub struct Config {
    /// Name of the root channel.
    pub root_name: String,
    /// Channels below the root.
    pub channels: Vec<ChannelSpec>,
    /// Where new users arrive.
    pub default_channel: u32,
    pub welcome_text: String,
    /// Sent in `ServerSync` and in every `PermissionQuery` answer.
    pub permissions: u32,
    /// `ServerConfig.message_length` and `image_message_length`.
    pub message_length: u32,
    pub image_message_length: u32,
}

impl Default for Config {
    /// A root with two channels, "Lobby" (1) and "Games" (2), and regular user permissions.
    fn default() -> Self {
        Self {
            root_name: "Root".to_owned(),
            channels: vec![
                ChannelSpec::new(1, 0, "Lobby"),
                ChannelSpec::new(2, 0, "Games"),
            ],
            default_channel: 0,
            welcome_text: "Welcome to the fake server".to_owned(),
            permissions: USER_PERMISSIONS,
            message_length: 5000,
            image_message_length: 131_072,
        }
    }
}

/// What goes to one client's writer task.
enum Out {
    Frame(Frame),
    Close,
}

/// A logged-in client.
struct Peer {
    state: proto::UserState,
    tx: mpsc::UnboundedSender<Out>,
}

struct State {
    config: Config,
    users: BTreeMap<u32, Peer>,
    next_session: u32,
    plugin_filter: Option<Arc<PluginDataFilter>>,
}

impl State {
    fn send(&self, session: u32, frame: &Frame) {
        if let Some(peer) = self.users.get(&session) {
            // A closed writer means the client is leaving; its reader cleans up.
            let _ = peer.tx.send(Out::Frame(frame.clone()));
        }
    }

    fn broadcast(&self, frame: &Frame) {
        for session in self.users.keys() {
            self.send(*session, frame);
        }
    }

    /// The channel and all channels below it.
    fn tree(&self, root: u32) -> Vec<u32> {
        let mut out = vec![root];
        let mut i = 0;
        while let Some(&parent) = out.get(i) {
            out.extend(
                self.config
                    .channels
                    .iter()
                    .filter(|c| c.parent == parent && c.id != parent)
                    .map(|c| c.id),
            );
            i += 1;
        }
        out
    }

    fn remove(&mut self, session: u32, reason: Option<String>) {
        if self.users.remove(&session).is_some() {
            let gone = proto::UserRemove {
                session,
                reason,
                ..Default::default()
            };
            self.broadcast(&Frame::from_message(MessageType::UserRemove, &gone));
        }
    }
}

/// The running server; it stops when dropped.
pub struct FakeServer {
    addr: SocketAddr,
    state: Arc<Mutex<State>>,
    accept: JoinHandle<()>,
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.accept.abort();
        for peer in lock(&self.state).users.values() {
            let _ = peer.tx.send(Out::Close);
        }
    }
}

impl FakeServer {
    /// Starts a server with [`Config::default`].
    pub async fn start() -> Self {
        Self::start_with(Config::default()).await
    }

    pub async fn start_with(config: Config) -> Self {
        let acceptor = tokio_rustls::TlsAcceptor::from(tls_config());
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("address");
        let state = Arc::new(Mutex::new(State {
            config,
            users: BTreeMap::new(),
            next_session: 1,
            plugin_filter: None,
        }));
        let accept = {
            let state = state.clone();
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    tokio::spawn(serve(stream, acceptor.clone(), state.clone()));
                }
            })
        };
        Self {
            addr,
            state,
            accept,
        }
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    /// Sessions and names of everyone logged in, by session.
    pub fn users(&self) -> Vec<(u32, String)> {
        lock(&self.state)
            .users
            .iter()
            .map(|(session, peer)| (*session, peer.state.name.clone().unwrap_or_default()))
            .collect()
    }

    /// The session of the logged-in user `name`.
    pub fn session_of(&self, name: &str) -> Option<u32> {
        self.users()
            .into_iter()
            .find(|(_, n)| n == name)
            .map(|(session, _)| session)
    }

    /// The certificate hash (`UserState.hash`) of `session`, as the other clients see it.
    pub fn cert_hash(&self, session: u32) -> Option<String> {
        lock(&self.state)
            .users
            .get(&session)
            .and_then(|peer| peer.state.hash.clone())
    }

    /// Sends `message` to the client `session` as if the server (or someone) sent it.
    pub fn inject<M: Message>(&self, session: u32, kind: MessageType, message: &M) {
        lock(&self.state).send(session, &Frame::from_message(kind, message));
    }

    /// Plugin data from now on goes through `filter` first.
    pub fn set_plugin_data_filter(
        &self,
        filter: impl Fn(&mut proto::PluginDataTransmission) -> bool + Send + Sync + 'static,
    ) {
        lock(&self.state).plugin_filter = Some(Arc::new(filter));
    }

    /// Throws `session` out: the others see a `UserRemove`, the client loses its connection.
    pub fn kick(&self, session: u32, reason: &str) {
        let mut state = lock(&self.state);
        if let Some(peer) = state.users.get(&session) {
            let removed = proto::UserRemove {
                session,
                reason: Some(reason.to_owned()),
                ..Default::default()
            };
            let _ = peer.tx.send(Out::Frame(Frame::from_message(
                MessageType::UserRemove,
                &removed,
            )));
            let _ = peer.tx.send(Out::Close);
        }
        state.remove(session, Some(reason.to_owned()));
    }
}

/// A user the test plays itself, such as a relay bot: logged in for everyone without a
/// connection of its own. What the server sends to it waits in [`Puppet::next`]; it speaks
/// through [`FakeServer::send_as`].
pub struct Puppet {
    pub session: u32,
    rx: mpsc::UnboundedReceiver<Out>,
    state: Arc<Mutex<State>>,
}

impl Puppet {
    /// The next message of type `kind` the server sent to the puppet, skipping all others.
    pub async fn next<M: Message + Default>(&mut self, kind: MessageType) -> M {
        loop {
            match self.rx.recv().await {
                Some(Out::Frame(frame)) if frame.message_type() == Some(kind) => {
                    return M::decode(frame.payload.clone()).expect("decodable message");
                }
                Some(_) => {}
                None => panic!("the puppet was removed"),
            }
        }
    }

    /// Sends `message` as the puppet, like [`FakeServer::send_as`]; usable from a task that
    /// owns the puppet.
    pub fn send<M: Message>(&self, kind: MessageType, message: &M) {
        handle(
            &mut lock(&self.state),
            self.session,
            &Frame::from_message(kind, message),
        );
    }
}

impl FakeServer {
    /// Logs in a puppet called `name`; `user_id` makes it a registered user and `hash` is the
    /// certificate hash the others see. Everyone logged in sees it arrive.
    pub fn add_puppet(&self, name: &str, user_id: Option<u32>, hash: Option<&str>) -> Puppet {
        let mut state = lock(&self.state);
        let session = state.next_session;
        state.next_session += 1;
        let me = proto::UserState {
            session: Some(session),
            name: Some(name.to_owned()),
            user_id,
            channel_id: Some(state.config.default_channel),
            hash: hash.map(str::to_owned),
            ..Default::default()
        };
        state.broadcast(&Frame::from_message(MessageType::UserState, &me));
        let (tx, rx) = mpsc::unbounded_channel();
        state.users.insert(session, Peer { state: me, tx });
        Puppet {
            session,
            rx,
            state: self.state.clone(),
        }
    }

    /// Handles `message` as if the logged-in user `session` (a puppet or a client) sent it.
    pub fn send_as<M: Message>(&self, session: u32, kind: MessageType, message: &M) {
        handle(
            &mut lock(&self.state),
            session,
            &Frame::from_message(kind, message),
        );
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

/// One client connection: TLS, then frames until either side closes.
async fn serve(stream: TcpStream, acceptor: tokio_rustls::TlsAcceptor, state: Arc<Mutex<State>>) {
    let Ok(tls) = acceptor.accept(stream).await else {
        // A client that rejects the certificate (before the trust decision) ends here.
        return;
    };
    let cert = tls
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|chain| chain.first())
        .map(|der| cert_hash(der));
    let (mut reader, mut writer) = tokio::io::split(tls);
    let (tx, mut rx) = mpsc::unbounded_channel::<Out>();
    let writer_task = tokio::spawn(async move {
        let mut buf = BytesMut::new();
        while let Some(Out::Frame(frame)) = rx.recv().await {
            buf.clear();
            frame.encode(&mut buf);
            if writer.write_all(&buf).await.is_err() {
                break;
            }
        }
        let _ = writer.shutdown().await;
    });
    let version = proto::Version {
        version_v1: Some(0x0001_0500),
        version_v2: Some(0x0001_0005_0000_0000),
        release: Some("fake".to_owned()),
        os: Some("test".to_owned()),
        os_version: None,
    };
    let _ = tx.send(Out::Frame(Frame::from_message(
        MessageType::Version,
        &version,
    )));

    let mut session = None;
    let mut buf = BytesMut::with_capacity(64 * 1024);
    'read: loop {
        match reader.read_buf(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        loop {
            match framing::decode(&mut buf) {
                Ok(Some(frame)) => {
                    let mut state = lock(&state);
                    match session {
                        None => session = login(&mut state, &frame, &tx, cert.clone()),
                        Some(own) => handle(&mut state, own, &frame),
                    }
                }
                Ok(None) => break,
                Err(_) => break 'read,
            }
        }
        if tx.is_closed() {
            break;
        }
    }
    if let Some(own) = session {
        lock(&state).remove(own, None);
    }
    let _ = tx.send(Out::Close);
    let _ = writer_task.await;
}

/// Handles a message before `Authenticate`; returns the new session once logged in.
fn login(
    state: &mut State,
    frame: &Frame,
    tx: &mpsc::UnboundedSender<Out>,
    cert: Option<String>,
) -> Option<u32> {
    if frame.message_type() != Some(MessageType::Authenticate) {
        return None;
    }
    let auth = proto::Authenticate::decode(frame.payload.clone()).ok()?;
    let session = state.next_session;
    state.next_session += 1;
    let config = &state.config;
    let codecs = proto::CodecVersion {
        alpha: -2_147_483_637,
        beta: 0,
        prefer_alpha: true,
        opus: Some(true),
    };
    let _ = tx.send(Out::Frame(Frame::from_message(
        MessageType::CodecVersion,
        &codecs,
    )));
    let root = ChannelSpec::new(0, 0, &config.root_name);
    for channel in std::iter::once(&root).chain(&config.channels) {
        let message = proto::ChannelState {
            channel_id: Some(channel.id),
            parent: (channel.id != 0).then_some(channel.parent),
            name: Some(channel.name.clone()),
            ..Default::default()
        };
        let _ = tx.send(Out::Frame(Frame::from_message(
            MessageType::ChannelState,
            &message,
        )));
    }
    let me = proto::UserState {
        session: Some(session),
        name: auth.username.clone(),
        channel_id: Some(config.default_channel),
        hash: cert,
        ..Default::default()
    };
    let newcomer = Frame::from_message(MessageType::UserState, &me);
    for peer in state.users.values() {
        let _ = tx.send(Out::Frame(Frame::from_message(
            MessageType::UserState,
            &peer.state,
        )));
    }
    let _ = tx.send(Out::Frame(newcomer.clone()));
    let sync = proto::ServerSync {
        session: Some(session),
        max_bandwidth: Some(558_000),
        welcome_text: Some(config.welcome_text.clone()),
        permissions: Some(u64::from(config.permissions)),
    };
    let _ = tx.send(Out::Frame(Frame::from_message(
        MessageType::ServerSync,
        &sync,
    )));
    let server_config = proto::ServerConfig {
        max_bandwidth: Some(558_000),
        welcome_text: Some(config.welcome_text.clone()),
        allow_html: Some(true),
        message_length: Some(config.message_length),
        image_message_length: Some(config.image_message_length),
        max_users: Some(100),
        recording_allowed: Some(true),
    };
    let _ = tx.send(Out::Frame(Frame::from_message(
        MessageType::ServerConfig,
        &server_config,
    )));
    state.broadcast(&newcomer);
    state.users.insert(
        session,
        Peer {
            state: me,
            tx: tx.clone(),
        },
    );
    Some(session)
}

/// Handles a message from the logged-in client `own`. Malformed messages are ignored.
fn handle(state: &mut State, own: u32, frame: &Frame) {
    let payload = frame.payload.clone();
    match frame.message_type() {
        Some(MessageType::Ping) => state.send(own, frame),
        Some(MessageType::PermissionQuery) => {
            let Ok(query) = proto::PermissionQuery::decode(payload) else {
                return;
            };
            let answer = proto::PermissionQuery {
                channel_id: query.channel_id,
                permissions: Some(state.config.permissions),
                flush: None,
            };
            state.send(
                own,
                &Frame::from_message(MessageType::PermissionQuery, &answer),
            );
        }
        Some(MessageType::UserState) => {
            let Ok(mut change) = proto::UserState::decode(payload) else {
                return;
            };
            let target = change.session.unwrap_or(own);
            change.session = Some(target);
            change.actor = Some(own);
            let Some(peer) = state.users.get_mut(&target) else {
                return;
            };
            peer.state.merge(change.encode_to_vec().as_slice()).ok();
            // Only the latest state counts for newcomers, not the change requests.
            peer.state.actor = None;
            peer.state.temporary_access_tokens.clear();
            peer.state.listening_channel_remove.clear();
            state.broadcast(&Frame::from_message(MessageType::UserState, &change));
        }
        Some(MessageType::TextMessage) => {
            let Ok(mut message) = proto::TextMessage::decode(payload) else {
                return;
            };
            message.actor = Some(own);
            let mut channels: Vec<u32> = message.channel_id.clone();
            for tree in &message.tree_id {
                channels.extend(state.tree(*tree));
            }
            let mut to: Vec<u32> = message.session.clone();
            to.extend(state.users.iter().filter_map(|(session, peer)| {
                channels
                    .contains(&peer.state.channel_id.unwrap_or(0))
                    .then_some(*session)
            }));
            to.sort_unstable();
            to.dedup();
            let frame = Frame::from_message(MessageType::TextMessage, &message);
            for session in to.into_iter().filter(|s| *s != own) {
                state.send(session, &frame);
            }
        }
        Some(MessageType::PluginDataTransmission) => {
            let Ok(mut data) = proto::PluginDataTransmission::decode(payload) else {
                return;
            };
            data.sender_session = Some(own);
            if let Some(filter) = &state.plugin_filter
                && !filter(&mut data)
            {
                return;
            }
            let frame = Frame::from_message(MessageType::PluginDataTransmission, &data);
            for session in &data.receiver_sessions {
                if *session != own {
                    state.send(*session, &frame);
                }
            }
        }
        // Voice, statistics, blobs, ACLs and the rest are not served.
        _ => {}
    }
}

/// A fresh self-signed certificate; clients must present one, any is accepted.
fn tls_config() -> Arc<rustls::ServerConfig> {
    let generated =
        rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).expect("server cert");
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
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
    Arc::new(config)
}

/// Accepts any client certificate, as Mumble servers do: the certificate is the user's
/// identity, not something a CA vouches for. The handshake still proves key possession.
#[derive(Debug)]
struct AnyClientCert;

impl ClientCertVerifier for AnyClientCert {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn client_auth_mandatory(&self) -> bool {
        false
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
