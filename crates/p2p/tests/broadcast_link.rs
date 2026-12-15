//! A broadcast link (publisher or subscriber) against a scripted in-process relay: QUIC and
//! TLS-over-TCP, old-format units and new-format media messages, `end` reasons and the
//! checks on everything the relay sends. The relay hands every bound link to the test, which
//! then plays the relay's side step by step, so nothing depends on timing.

use std::sync::Arc;
use std::time::Duration;

use mumble_client_protocol::ClientIdentity;
use mumble_client_protocol::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use mumcord_p2p::broadcast::profile::{Message, MessageReader, MessageWriter};
use mumcord_p2p::broadcast::{BindRole, Content, ControlKind, HEADER_LEN, Header, VideoCodec};
use mumcord_p2p::media::ControlKind as MediaControl;
use mumcord_p2p::{
    BroadcastEnd, BroadcastLink, BroadcastMessage, P2p, P2pConfig, P2pError, RelayAnnouncement,
    RelayRefusal, RelayState, RelayToken, RelayTransport, Unit, quinn,
};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_rustls::server::TlsStream;

const TIMEOUT: Duration = Duration::from_secs(10);
const READY: &str = r#"{"v":1,"t":"ready"}"#;

fn identity() -> ClientIdentity {
    let generated =
        rcgen::generate_simple_self_signed(vec!["mumcord-test".to_owned()]).expect("cert");
    ClientIdentity {
        chain: vec![CertificateDer::clone(generated.cert.der())],
        key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
            generated.signing_key.serialize_der(),
        )),
    }
}

fn p2p() -> P2p {
    P2p::new(
        &identity(),
        P2pConfig {
            connect_timeout: TIMEOUT,
            port_mapping: false,
            allow_loopback: true,
            ..P2pConfig::default()
        },
    )
}

fn token() -> RelayToken {
    RelayToken::parse(&"b".repeat(43)).expect("token")
}

fn video_unit(len: usize, sequence: u32) -> Vec<u8> {
    let header = Header {
        content: Content::Video {
            codec: VideoCodec::Vp9,
            keyframe: sequence == 0,
            temporal_layer: 0,
        },
        key_id: 1,
        sequence,
        payload_len: u32::try_from(len).expect("test"),
    };
    let mut unit = header.encode().expect("test").to_vec();
    unit.extend((0..len).map(|i| i as u8));
    unit
}

fn track(fill: u8) -> Message {
    Message::track(5, vec![fill; 40]).expect("message")
}

fn control_message() -> Message {
    Message::control(MediaControl::Keyframe, vec![1, 2, 3]).expect("message")
}

/// The chunk bytes of `messages`, preceded by the document opening when `opening` is set.
fn wire(messages: &[Message], opening: bool) -> Vec<u8> {
    let mut writer = MessageWriter::new();
    let mut bytes = if opening {
        writer.opening().to_vec()
    } else {
        Vec::new()
    };
    for message in messages {
        bytes.extend_from_slice(writer.encode(message).expect("encode"));
    }
    bytes
}

/// A document whose first message has a broken channel number: fatal for the reader.
fn malformed_document() -> Vec<u8> {
    let mut bytes = MessageWriter::new().opening().to_vec();
    bytes.extend_from_slice(&[0x01, 11, 0]);
    bytes.extend_from_slice(&[0x80; 11]);
    bytes
}

fn read_messages(bytes: &[u8]) -> Vec<Message> {
    let mut reader = MessageReader::new();
    reader.push(bytes);
    let mut found = Vec::new();
    while let Some(message) = reader.next_message().expect("message") {
        found.push(message);
    }
    found
}

struct QuicSession {
    connection: quinn::Connection,
    send: quinn::SendStream,
    _recv: BufReader<quinn::RecvStream>,
    bind: serde_json::Value,
}

impl QuicSession {
    async fn control(&mut self, json: &str) {
        self.send
            .write_all(format!("{json}\n").as_bytes())
            .await
            .expect("control");
    }

    async fn ready(&mut self) {
        self.control(READY).await;
    }

    /// Sends `bytes` the way the relay does: one unidirectional stream per unit.
    async fn push(&self, bytes: &[u8]) {
        let mut stream = self.connection.open_uni().await.expect("open");
        stream.write_all(bytes).await.expect("write");
        stream.finish().expect("finish");
    }

    async fn pull(&self) -> Vec<u8> {
        let mut stream = self.connection.accept_uni().await.expect("accept");
        stream.read_to_end(1 << 20).await.expect("read")
    }

    async fn close_reason(&self) -> Vec<u8> {
        match self.connection.closed().await {
            quinn::ConnectionError::ApplicationClosed(close) => close.reason.to_vec(),
            other => panic!("not closed by the application: {other}"),
        }
    }
}

struct TcpSession {
    stream: TlsStream<TcpStream>,
    bind: serde_json::Value,
}

impl TcpSession {
    async fn frame(&mut self, kind: u8, payload: &[u8]) {
        let len = u16::try_from(payload.len()).expect("small frame");
        let mut frame = vec![kind];
        frame.extend_from_slice(&len.to_be_bytes());
        frame.extend_from_slice(payload);
        self.stream.write_all(&frame).await.expect("frame");
    }

    async fn control(&mut self, json: &str) {
        self.frame(0x00, json.as_bytes()).await;
    }

    async fn ready(&mut self) {
        self.control(READY).await;
    }

    async fn inner(&mut self, bytes: &[u8]) {
        self.frame(0x01, bytes).await;
    }

    async fn read_frame(&mut self) -> Option<(u8, Vec<u8>)> {
        let mut head = [0u8; 3];
        self.stream.read_exact(&mut head).await.ok()?;
        let mut payload = vec![0; usize::from(u16::from_be_bytes([head[1], head[2]]))];
        self.stream.read_exact(&mut payload).await.ok()?;
        Some((head[0], payload))
    }

    /// The bytes of the next `len` bytes of inner frames.
    async fn pull(&mut self, len: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        while bytes.len() < len {
            let (kind, payload) = self.read_frame().await.expect("frame");
            assert_eq!(kind, 0x01);
            bytes.extend_from_slice(&payload);
        }
        bytes
    }
}

struct Relay {
    announcement: RelayAnnouncement,
    blocked: RelayAnnouncement,
    quic: mpsc::Receiver<QuicSession>,
    tcp: mpsc::Receiver<TcpSession>,
    // UDP port that swallows everything; keeps the QUIC attempt hanging so TCP wins.
    _blackhole: std::net::UdpSocket,
    _tasks: tokio::task::JoinSet<()>,
}

impl Relay {
    async fn start() -> Self {
        let generated =
            rcgen::generate_simple_self_signed(vec!["relay".to_owned()]).expect("relay cert");
        let fingerprint: [u8; 32] = Sha256::digest(generated.cert.der()).into();
        let mut config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .expect("tls 1.3")
        .with_client_cert_verifier(Arc::new(any_client_cert::Verifier))
        .with_single_cert(
            vec![CertificateDer::clone(generated.cert.der())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                generated.signing_key.serialize_der(),
            )),
        )
        .expect("server config");
        config.alpn_protocols = vec![b"mumpeer/1".to_vec()];
        let config = Arc::new(config);

        let quic_config = quinn::ServerConfig::with_crypto(Arc::new(
            quinn::crypto::rustls::QuicServerConfig::try_from(config.clone()).expect("quic"),
        ));
        let endpoint =
            quinn::Endpoint::server(quic_config, "127.0.0.1:0".parse().expect("addr")).expect("ep");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("tcp");
        let blackhole = std::net::UdpSocket::bind("127.0.0.1:0").expect("blackhole");
        let announcement = RelayAnnouncement {
            host: "127.0.0.1".to_owned(),
            udp: endpoint.local_addr().expect("addr").port(),
            tcp: listener.local_addr().expect("addr").port(),
            fingerprint,
            state: RelayState::Up,
            seq: 1,
            uses: None,
            broadcast: None,
            plugin_data_kbps: None,
            registered_only: false,
            media: true,
        };
        let blocked = RelayAnnouncement {
            udp: blackhole.local_addr().expect("addr").port(),
            ..announcement.clone()
        };
        let (quic_tx, quic) = mpsc::channel(4);
        let (tcp_tx, tcp) = mpsc::channel(4);
        let mut tasks = tokio::task::JoinSet::new();
        tasks.spawn(async move {
            while let Some(incoming) = endpoint.accept().await {
                let Ok(connection) = incoming.await else {
                    continue;
                };
                let Ok((send, recv)) = connection.accept_bi().await else {
                    continue;
                };
                let mut recv = BufReader::new(recv);
                let mut line = Vec::new();
                recv.read_until(b'\n', &mut line).await.expect("bind");
                let bind = serde_json::from_slice(&line).expect("bind json");
                drop(
                    quic_tx
                        .send(QuicSession {
                            connection,
                            send,
                            _recv: recv,
                            bind,
                        })
                        .await,
                );
            }
        });
        let acceptor = tokio_rustls::TlsAcceptor::from(config);
        tasks.spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let Ok(stream) = acceptor.accept(stream).await else {
                    continue;
                };
                let mut session = TcpSession {
                    stream,
                    bind: serde_json::Value::Null,
                };
                let (kind, bind) = session.read_frame().await.expect("bind frame");
                assert_eq!(kind, 0x00);
                session.bind = serde_json::from_slice(&bind).expect("bind json");
                drop(tcp_tx.send(session).await);
            }
        });
        Self {
            announcement,
            blocked,
            quic,
            tcp,
            _blackhole: blackhole,
            _tasks: tasks,
        }
    }
}

/// Opens a link over QUIC; returns it together with the relay's side, already `ready`.
async fn quic_link(role: BindRole, media: bool) -> (Relay, BroadcastLink, QuicSession) {
    let mut relay = Relay::start().await;
    let client = p2p();
    let announcement = relay.announcement.clone();
    let token = token();
    let open = client.broadcast(&announcement, &token, role, media);
    let serve = async {
        let mut session = relay.quic.recv().await.expect("session");
        session.ready().await;
        session
    };
    let (link, session) = tokio::join!(open, serve);
    (relay, link.expect("link"), session)
}

/// Opens a link over TCP; `script` plays the relay until the link is open.
async fn tcp_link(
    role: BindRole,
    media: bool,
    script: impl AsyncFnOnce(&mut TcpSession),
) -> (Relay, Result<BroadcastLink, P2pError>, TcpSession) {
    let mut relay = Relay::start().await;
    let client = p2p();
    let blocked = relay.blocked.clone();
    let token = token();
    let open = client.broadcast(&blocked, &token, role, media);
    let serve = async {
        let mut session = relay.tcp.recv().await.expect("session");
        script(&mut session).await;
        session
    };
    let (link, session) = tokio::join!(open, serve);
    (relay, link, session)
}

#[tokio::test]
async fn quic_old_format_units_travel_both_ways_and_the_close_reason_ends_the_link() {
    let (_relay, mut link, session) = quic_link(BindRole::Subscriber, false).await;
    assert_eq!(session.bind["role"], "sub");
    assert!(session.bind.get("media").is_none());
    assert_eq!(link.transport(), RelayTransport::Udp);
    assert!(!link.is_media());
    assert!(format!("{link:?}").contains("BroadcastLink"));

    let (first, second) = (video_unit(300, 0), video_unit(20, 1));
    session.push(&first).await;
    session.push(&second).await;
    let unit = link.recv_legacy().await.expect("first");
    assert_eq!(unit.bytes, first);
    assert_eq!(unit.payload(), &first[HEADER_LEN..]);
    assert_eq!(unit.header.sequence, 0);
    assert_eq!(link.recv_legacy().await.expect("second").bytes, second);

    let request = Unit::control(ControlKind::KeyframeRequest, &[]).expect("unit");
    link.sender().send(request.clone()).await.expect("send");
    assert_eq!(session.pull().await, request);

    session.connection.close(0u32.into(), b"deleted");
    assert_eq!(
        link.recv_legacy().await.expect_err("link ended"),
        BroadcastEnd::Deleted
    );
    // The reason stays the answer once the link is over.
    assert_eq!(
        link.recv_legacy().await.expect_err("link ended"),
        BroadcastEnd::Deleted
    );
}

#[tokio::test]
async fn quic_media_messages_travel_both_ways() {
    let (_relay, mut link, session) = quic_link(BindRole::Publisher, true).await;
    assert_eq!(session.bind["role"], "pub");
    assert_eq!(session.bind["media"], 2);
    assert!(link.is_media());

    // The first stream also opens the document; later ones carry chunks only.
    let (a, b) = (control_message(), track(7));
    session.push(&wire(std::slice::from_ref(&a), true)).await;
    session.push(&wire(std::slice::from_ref(&b), false)).await;
    assert_eq!(link.recv().await.expect("a"), BroadcastMessage::Media(a));
    assert_eq!(
        link.recv().await.expect("b"),
        BroadcastMessage::Media(b.clone())
    );

    let mut writer = MessageWriter::new();
    let chunks = writer.encode(&b).expect("encode").to_vec();
    link.sender().send(chunks.clone()).await.expect("send");
    link.sender().send(chunks.clone()).await.expect("send");
    let first = session.pull().await;
    assert_eq!(first, [writer.opening(), &chunks].concat());
    assert_eq!(read_messages(&first), vec![b.clone()]);
    assert_eq!(session.pull().await, chunks);

    // Receiving old-format units on a media link is a mistake of the caller.
    session.push(&wire(std::slice::from_ref(&b), false)).await;
    assert_eq!(
        link.recv_legacy().await.expect_err("link ended"),
        BroadcastEnd::Closed
    );
}

#[tokio::test]
async fn quic_refusal_is_reported() {
    let mut relay = Relay::start().await;
    let announcement = relay.announcement.clone();
    let client = p2p();
    let token = token();
    let open = client.broadcast(&announcement, &token, BindRole::Subscriber, false);
    let serve = async {
        let mut session = relay.quic.recv().await.expect("session");
        session
            .control(r#"{"v":1,"t":"error","code":"unknown_token"}"#)
            .await;
        session
    };
    let (result, _session) = tokio::join!(open, serve);
    assert!(matches!(
        result,
        Err(P2pError::RelayRefused(RelayRefusal::UnknownToken))
    ));
}

#[tokio::test]
async fn quic_unit_with_a_broken_header_closes_the_link() {
    let (_relay, mut link, session) = quic_link(BindRole::Subscriber, false).await;
    session.push(&[0xff; HEADER_LEN]).await;
    assert_eq!(session.close_reason().await, b"bad_request");
    assert_eq!(
        link.recv_legacy().await.expect_err("link ended"),
        BroadcastEnd::Lost
    );
}

#[tokio::test]
async fn quic_unit_longer_than_its_header_says_closes_the_link() {
    let (_relay, mut link, session) = quic_link(BindRole::Subscriber, false).await;
    let mut unit = video_unit(4, 0);
    unit.push(0);
    session.push(&unit).await;
    assert_eq!(session.close_reason().await, b"bad_request");
    assert_eq!(
        link.recv_legacy().await.expect_err("link ended"),
        BroadcastEnd::Lost
    );
}

#[tokio::test]
async fn quic_media_message_outside_the_document_closes_the_link() {
    let (_relay, mut link, session) = quic_link(BindRole::Subscriber, true).await;
    session.push(&malformed_document()).await;
    assert_eq!(session.close_reason().await, b"bad_request");
    assert_eq!(
        link.recv().await.expect_err("link ended"),
        BroadcastEnd::Lost
    );
}

#[tokio::test]
async fn quic_media_stream_over_the_size_limit_closes_the_link() {
    let (_relay, mut link, session) = quic_link(BindRole::Subscriber, true).await;
    session.push(&vec![0u8; 4 * 1024 * 1024 + 8192]).await;
    assert_eq!(session.close_reason().await, b"bad_request");
    assert_eq!(
        link.recv().await.expect_err("link ended"),
        BroadcastEnd::Lost
    );
}

#[tokio::test]
async fn tcp_old_format_units_are_put_back_together_and_the_end_reason_is_kept() {
    let early = video_unit(100, 0);
    let (_relay, link, mut session) = tcp_link(BindRole::Subscriber, false, async |session| {
        assert_eq!(session.bind["role"], "sub");
        // An early unit, cut in the middle of its header, is kept all the same.
        session.inner(&early[..5]).await;
        session.inner(&early[5..]).await;
        session.control(r#"{"v":1,"t":"waiting"}"#).await;
        session.ready().await;
    })
    .await;
    let mut link = link.expect("link");
    assert_eq!(link.transport(), RelayTransport::Tcp);

    let second = video_unit(1000, 1);
    let third = video_unit(5, 2);
    session.inner(&[&second[..], &third[..]].concat()).await;
    session.frame(0x07, b"unknown").await;
    session.control(r#"{"t":"stats"}"#).await;
    session.control("not json").await;
    session.control(r#"{"t":"end","reason":"revoked"}"#).await;
    drop(session.stream.shutdown().await);

    assert_eq!(link.recv_legacy().await.expect("early").bytes, early);
    assert_eq!(link.recv_legacy().await.expect("second").bytes, second);
    assert_eq!(link.recv_legacy().await.expect("third").bytes, third);
    assert_eq!(
        link.recv_legacy().await.expect_err("link ended"),
        BroadcastEnd::Revoked
    );
}

#[tokio::test]
async fn tcp_units_to_the_relay_are_cut_into_frames() {
    let (_relay, link, mut session) =
        tcp_link(BindRole::Publisher, false, async |s| s.ready().await).await;
    let link = link.expect("link");
    let unit = video_unit(4000, 0);
    link.sender().send(unit.clone()).await.expect("send");
    assert_eq!(session.pull(unit.len()).await, unit);
    drop(link);
    assert!(session.read_frame().await.is_none());
}

#[tokio::test]
async fn tcp_media_messages_travel_both_ways() {
    let early = control_message();
    let later = track(9);
    let (_relay, link, mut session) = tcp_link(BindRole::Subscriber, true, async |session| {
        assert_eq!(session.bind["media"], 2);
        let bytes = wire(std::slice::from_ref(&early), true);
        session.inner(&bytes[..3]).await;
        session.inner(&bytes[3..]).await;
        session.ready().await;
    })
    .await;
    let mut link = link.expect("link");
    assert!(link.is_media());
    assert_eq!(
        link.recv().await.expect("early"),
        BroadcastMessage::Media(control_message())
    );

    session
        .inner(&wire(std::slice::from_ref(&later), false))
        .await;
    assert_eq!(
        link.recv().await.expect("later"),
        BroadcastMessage::Media(later.clone())
    );

    let mut writer = MessageWriter::new();
    let chunks = writer.encode(&later).expect("encode").to_vec();
    link.sender().send(chunks.clone()).await.expect("send");
    let sent = session.pull(writer.opening().len() + chunks.len()).await;
    assert_eq!(sent, [writer.opening(), &chunks].concat());

    session.control(r#"{"t":"end","reason":"idle"}"#).await;
    drop(session.stream.shutdown().await);
    assert_eq!(
        link.recv().await.expect_err("link ended"),
        BroadcastEnd::Idle
    );
}

#[tokio::test]
async fn tcp_media_garbage_after_ready_ends_the_link() {
    let (_relay, link, mut session) =
        tcp_link(BindRole::Subscriber, true, async |s| s.ready().await).await;
    let mut link = link.expect("link");
    session.inner(&malformed_document()).await;
    assert_eq!(
        link.recv().await.expect_err("link ended"),
        BroadcastEnd::Lost
    );
}

#[tokio::test]
async fn tcp_unit_with_a_broken_header_ends_the_link() {
    let (_relay, link, mut session) =
        tcp_link(BindRole::Subscriber, false, async |s| s.ready().await).await;
    let mut link = link.expect("link");
    session.inner(&[0xff; HEADER_LEN]).await;
    assert_eq!(
        link.recv_legacy().await.expect_err("link ended"),
        BroadcastEnd::Lost
    );
}

#[tokio::test]
async fn tcp_garbage_before_ready_refuses_the_link() {
    for media in [false, true] {
        let (_relay, link, _session) = tcp_link(BindRole::Subscriber, media, async |session| {
            session.inner(&[0xff; 64]).await;
        })
        .await;
        assert!(link.is_err(), "media {media}");
    }
}

#[tokio::test]
async fn tcp_refusal_is_reported() {
    let (_relay, link, _session) = tcp_link(BindRole::Subscriber, false, async |session| {
        session
            .control(r#"{"v":1,"t":"error","code":"not_allowed"}"#)
            .await;
    })
    .await;
    assert!(matches!(
        link,
        Err(P2pError::RelayRefused(RelayRefusal::NotAllowed))
    ));
}

/// The relay accepts any client certificate; it only checks the hash at `bind`.
mod any_client_cert {
    use rustls::pki_types::{CertificateDer, UnixTime};
    use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
    use rustls::{DigitallySignedStruct, DistinguishedName, SignatureScheme};

    #[derive(Debug)]
    pub struct Verifier;

    impl ClientCertVerifier for Verifier {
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
}
