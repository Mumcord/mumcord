//! A scripted Mumble server inside the test process, for unit tests that need a real connection
//! without the external test environment. It speaks the control channel over TLS on a free
//! localhost port, answers the login with a configurable channel tree and user list, echoes
//! pings, and lets the test send any frame and wait for the frames the client sends.
//!
//! It is deliberately small: no voice over UDP (the client tunnels over TCP), no ACL logic, no
//! permission checks. Tests script the server's answers themselves.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use bytes::BytesMut;
use mumble_client_protocol::framing::{self, Frame, MessageType};
use mumble_client_protocol::proto;
use prost::Message;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};

use crate::session::{Engine, EngineEvent, EventReceiver};
use crate::{PasswordChange, SecretStore, ServerFields};
use mumcord_store::ServerId;

/// How long helpers wait for the client before failing the test.
pub const WAIT: Duration = Duration::from_secs(15);

/// The session number the server gives the client under test.
pub const OWN_SESSION: u32 = 1;

/// A channel the server announces at login.
#[derive(Clone)]
pub struct FakeChannel {
    pub id: u32,
    pub parent: Option<u32>,
    pub name: String,
}

/// Another user the server announces at login.
#[derive(Clone)]
pub struct FakeUser {
    pub session: u32,
    pub name: String,
    pub channel: u32,
    pub hash: Option<String>,
    pub user_id: Option<u32>,
}

/// What the server answers at login.
#[derive(Clone)]
pub struct Welcome {
    /// Server version (`version_v2` encoding); 1.5.0 by default.
    pub version_v2: u64,
    pub channels: Vec<FakeChannel>,
    pub users: Vec<FakeUser>,
    /// Certificate hash and registration of the client under test.
    pub own_hash: Option<String>,
    pub own_user_id: Option<u32>,
    pub welcome_text: Option<String>,
    /// Root channel permissions sent in `ServerSync`.
    pub permissions: Option<u64>,
    /// Frames sent right after `ServerSync`.
    pub after_sync: Vec<Frame>,
}

impl Default for Welcome {
    fn default() -> Self {
        Self {
            version_v2: (1u64 << 48) | (5u64 << 32),
            channels: vec![FakeChannel {
                id: 0,
                parent: None,
                name: "Root".into(),
            }],
            users: Vec::new(),
            own_hash: Some("00ff00ff".into()),
            own_user_id: None,
            welcome_text: Some("Welcome".into()),
            permissions: Some(0xffff_ffff),
            after_sync: Vec::new(),
        }
    }
}

impl Welcome {
    /// Adds a channel under `parent`.
    pub fn channel(mut self, id: u32, parent: u32, name: &str) -> Self {
        self.channels.push(FakeChannel {
            id,
            parent: Some(parent),
            name: name.into(),
        });
        self
    }

    /// Adds another user in `channel` with the certificate hash `hash`.
    pub fn user(mut self, session: u32, name: &str, channel: u32, hash: Option<&str>) -> Self {
        self.users.push(FakeUser {
            session,
            name: name.into(),
            channel,
            hash: hash.map(str::to_owned),
            user_id: None,
        });
        self
    }
}

/// The running server. Dropping it stops accepting; the open connection ends when the client
/// or the test's channels go away.
pub struct FakeServer {
    pub port: u16,
    received: Receiver<Frame>,
    outgoing: Sender<Frame>,
    /// The `Authenticate` the client sent, once it did.
    authenticated: Receiver<proto::Authenticate>,
}

/// A frame of `kind` with the message `m`.
pub fn frame<M: Message>(kind: MessageType, m: &M) -> Frame {
    Frame::from_message(kind, m)
}

impl FakeServer {
    /// Starts a server that answers every login with `welcome`.
    pub fn start(welcome: Welcome) -> Self {
        let config = Arc::new(server_config());
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let (received_tx, received) = channel();
        let (outgoing, outgoing_rx) = channel::<Frame>();
        let (auth_tx, authenticated) = channel();
        std::thread::spawn(move || {
            // One connection at a time: a reconnect is served after the previous one ended.
            for tcp in listener.incoming() {
                let Ok(tcp) = tcp else { break };
                let tls = rustls::ServerConnection::new(config.clone()).expect("tls");
                let stream = rustls::StreamOwned::new(tls, tcp);
                let ended = serve(stream, &welcome, &received_tx, &outgoing_rx, &auth_tx);
                if ended == Ended::TestGone {
                    break;
                }
            }
        });
        Self {
            port,
            received,
            outgoing,
            authenticated,
        }
    }

    /// Sends `m` to the client.
    pub fn send<M: Message>(&self, kind: MessageType, m: &M) {
        self.outgoing.send(frame(kind, m)).expect("server running");
    }

    /// The way to the client for a thread of its own, e.g. one that keeps talking.
    pub fn outgoing(&self) -> Sender<Frame> {
        self.outgoing.clone()
    }

    /// The client's `Authenticate` message.
    pub fn authenticate(&self) -> proto::Authenticate {
        self.authenticated.recv_timeout(WAIT).expect("authenticate")
    }

    /// Waits for the next frame of `kind` from the client, skipping all others.
    pub fn expect<M: Message + Default>(&self, kind: MessageType) -> M {
        self.try_expect(kind, WAIT)
            .unwrap_or_else(|| panic!("no {kind:?} from the client"))
    }

    /// Like [`Self::expect`], but `None` when nothing of `kind` came within `wait`.
    pub fn try_expect<M: Message + Default>(&self, kind: MessageType, wait: Duration) -> Option<M> {
        let deadline = Instant::now() + wait;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.received.recv_timeout(left) {
                Ok(f) if f.kind == kind as u16 => {
                    return Some(M::decode(f.payload).expect("decode client frame"));
                }
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    /// Every frame the client sent so far that is not a ping.
    pub fn drain(&self) -> Vec<Frame> {
        self.received
            .try_iter()
            .filter(|f| f.kind != MessageType::Ping as u16)
            .collect()
    }
}

#[derive(PartialEq, Eq)]
enum Ended {
    Client,
    TestGone,
}

fn serve(
    mut stream: rustls::StreamOwned<rustls::ServerConnection, std::net::TcpStream>,
    welcome: &Welcome,
    received: &Sender<Frame>,
    outgoing: &Receiver<Frame>,
    authenticated: &Sender<proto::Authenticate>,
) -> Ended {
    // A short read timeout lets one thread alternate between reading and writing.
    stream
        .sock
        .set_read_timeout(Some(Duration::from_millis(5)))
        .expect("read timeout");
    let mut buf = BytesMut::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => return Ended::Client,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return Ended::Client,
        }
        while let Ok(Some(f)) = framing::decode(&mut buf) {
            let mut answer = Vec::new();
            if f.kind == MessageType::Ping as u16 {
                answer.push(f.clone());
            } else if f.kind == MessageType::Authenticate as u16 {
                let auth = proto::Authenticate::decode(f.payload.clone()).expect("authenticate");
                answer = login(welcome, auth.username.as_deref().unwrap_or("me"));
                // The test may not care about the login.
                let _ = authenticated.send(auth);
            }
            if received.send(f).is_err() {
                return Ended::TestGone;
            }
            if write(&mut stream, &answer).is_err() {
                return Ended::Client;
            }
        }
        let mut pending = Vec::new();
        loop {
            match outgoing.try_recv() {
                Ok(f) => pending.push(f),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return Ended::TestGone,
            }
        }
        if write(&mut stream, &pending).is_err() {
            return Ended::Client;
        }
    }
}

fn write(
    stream: &mut rustls::StreamOwned<rustls::ServerConnection, std::net::TcpStream>,
    frames: &[Frame],
) -> std::io::Result<()> {
    if frames.is_empty() {
        return Ok(());
    }
    let mut out = BytesMut::new();
    for f in frames {
        f.encode(&mut out);
    }
    stream.write_all(&out)?;
    stream.flush()
}

/// The server's answer to `Authenticate`: version, channel tree, users, sync and config.
fn login(welcome: &Welcome, username: &str) -> Vec<Frame> {
    let mut frames = vec![frame(
        MessageType::Version,
        &proto::Version {
            version_v2: Some(welcome.version_v2),
            release: Some("fake".into()),
            ..Default::default()
        },
    )];
    for c in &welcome.channels {
        frames.push(frame(
            MessageType::ChannelState,
            &proto::ChannelState {
                channel_id: Some(c.id),
                parent: c.parent,
                name: Some(c.name.clone()),
                ..Default::default()
            },
        ));
    }
    let own = FakeUser {
        session: OWN_SESSION,
        name: username.into(),
        channel: 0,
        hash: welcome.own_hash.clone(),
        user_id: welcome.own_user_id,
    };
    for u in welcome.users.iter().chain(std::iter::once(&own)) {
        frames.push(frame(
            MessageType::UserState,
            &proto::UserState {
                session: Some(u.session),
                name: Some(u.name.clone()),
                channel_id: Some(u.channel),
                hash: u.hash.clone(),
                user_id: u.user_id,
                ..Default::default()
            },
        ));
    }
    frames.push(frame(
        MessageType::ServerSync,
        &proto::ServerSync {
            session: Some(OWN_SESSION),
            max_bandwidth: Some(558_000),
            welcome_text: welcome.welcome_text.clone(),
            permissions: welcome.permissions,
        },
    ));
    frames.push(frame(
        MessageType::ServerConfig,
        &proto::ServerConfig {
            allow_html: Some(true),
            message_length: Some(5000),
            image_message_length: Some(131_072),
            max_users: Some(100),
            ..Default::default()
        },
    ));
    frames.extend(welcome.after_sync.iter().cloned());
    frames
}

fn server_config() -> rustls::ServerConfig {
    let generated =
        rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).expect("server cert");
    rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("protocol versions")
    .with_no_client_auth()
    .with_single_cert(
        vec![generated.cert.der().clone()],
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
            generated.signing_key.serialize_der(),
        )),
    )
    .expect("server config")
}

/// An engine in a temporary directory with an identity and the fake server saved, connected
/// and synced. Must run on a multi-threaded runtime.
pub struct Connected {
    pub dir: tempfile::TempDir,
    pub engine: Engine,
    pub events: EventReceiver,
    pub server_id: ServerId,
    pub server: FakeServer,
}

impl Connected {
    /// Waits for the first event `pick` accepts, failing the test after [`WAIT`].
    pub async fn event<T>(&mut self, pick: impl FnMut(EngineEvent) -> Option<T>) -> T {
        wait_event(&mut self.events, pick).await
    }
}

/// Waits for the first event `pick` accepts, failing the test after [`WAIT`].
pub async fn wait_event<T>(
    events: &mut EventReceiver,
    mut pick: impl FnMut(EngineEvent) -> Option<T>,
) -> T {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let event = tokio::time::timeout_at(deadline, events.recv())
            .await
            .expect("timed out waiting for an event")
            .expect("event stream open");
        if let Some(found) = pick(event) {
            return found;
        }
    }
}

/// Starts a fake server with `welcome` and connects a fresh engine to it as `username`.
pub async fn connected(welcome: Welcome, username: &str) -> Connected {
    let server = FakeServer::start(welcome);
    let dir = tempfile::tempdir().expect("tempdir");
    let (engine, mut events) = Engine::new(
        dir.path(),
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    engine
        .identity_create("Tester".into(), None)
        .await
        .expect("identity");
    let view = engine
        .server_add(ServerFields {
            label: "Fake".into(),
            address: "127.0.0.1".into(),
            port: server.port,
            username: username.into(),
            password: PasswordChange::Keep,
        })
        .await
        .expect("server");
    let server_id = view.id;
    engine.connect(server_id, None).expect("connect");
    wait_event(&mut events, |event| match event {
        EngineEvent::CertTrustRequired {
            server_id,
            fingerprint,
            ..
        } => {
            engine
                .cert_trust_decide(server_id, &fingerprint, true)
                .expect("trust");
            None
        }
        EngineEvent::ServerSynced(_) => Some(()),
        _ => None,
    })
    .await;
    Connected {
        dir,
        engine,
        events,
        server_id,
        server,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_engine_logs_in_and_sees_the_tree() {
        let mut c = connected(
            Welcome::default()
                .channel(1, 0, "Lobby")
                .user(2, "Alex", 1, Some("aa11")),
            "Me",
        )
        .await;
        assert_eq!(c.server.authenticate().username.as_deref(), Some("Me"));
        let snapshot = c.engine.snapshot_of(c.server_id).expect("snapshot");
        assert!(snapshot.channels.iter().any(|ch| ch.name == "Lobby"));
        assert!(snapshot.users.iter().any(|u| u.name == "Alex"));
        // A server-side text message reaches the engine as an event.
        c.server.send(
            MessageType::TextMessage,
            &proto::TextMessage {
                actor: Some(2),
                channel_id: vec![0],
                message: "hello".into(),
                ..Default::default()
            },
        );
        c.event(|e| match e {
            EngineEvent::MessageReceived(m) if m.body.contains("hello") => Some(()),
            _ => None,
        })
        .await;

        // What the engine sends arrives at the server.
        let own = c
            .engine
            .send_channel_message(c.server_id, 1, "hi there")
            .await
            .expect("send");
        assert!(own.own);
        let sent: proto::TextMessage = c.server.expect(MessageType::TextMessage);
        assert_eq!(sent.channel_id, vec![1]);
        assert!(sent.message.contains("hi there"));
        assert!(
            c.server
                .try_expect::<proto::TextMessage>(MessageType::TextMessage, Duration::ZERO)
                .is_none()
        );
        assert!(c.dir.path().exists());
        assert!(
            c.server
                .drain()
                .iter()
                .all(|f| f.kind != MessageType::Ping as u16)
        );
    }
}
