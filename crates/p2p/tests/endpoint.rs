//! An always-reachable endpoint that only answers (a history bot, spec 16 phase C): sockets from
//! a port range, operator-named addresses instead of gathered ones, and answering without
//! dialling. Everything runs on this machine.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use mumble_client_protocol::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use mumble_client_protocol::{ClientIdentity, cert_hash};
use mumcord_p2p::{P2p, P2pConfig, P2pError, PeerConnection, Reveal, SessionId, Signal};

const TIMEOUT: Duration = Duration::from_secs(3);
const LOCALHOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

fn identity() -> (ClientIdentity, String) {
    let generated =
        rcgen::generate_simple_self_signed(vec!["mumcord-test".to_owned()]).expect("cert");
    let hash = cert_hash(generated.cert.der());
    let identity = ClientIdentity {
        chain: vec![CertificateDer::clone(generated.cert.der())],
        key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
            generated.signing_key.serialize_der(),
        )),
    };
    (identity, hash)
}

/// A client as Mumcord runs it in tests: gathers its own addresses and dials.
fn client(identity: &ClientIdentity) -> P2p {
    P2p::new(
        identity,
        P2pConfig {
            connect_timeout: TIMEOUT,
            port_mapping: false,
            allow_loopback: true,
            ..P2pConfig::default()
        },
    )
}

/// An endpoint as an operator sets it up: ports from `ports`, announced on `addresses`, never
/// dialling. The router port mapping is left on to show that fixed addresses skip it.
fn endpoint(identity: &ClientIdentity, ports: RangeInclusive<u16>, addresses: &[IpAddr]) -> P2p {
    P2p::new(
        identity,
        P2pConfig {
            connect_timeout: TIMEOUT,
            port_mapping: true,
            allow_loopback: true,
            port_range: Some(ports),
            fixed_addresses: addresses.to_vec(),
            accept_only: true,
        },
    )
}

/// Two consecutive UDP ports that are free right now, on both IPv4 and IPv6.
///
/// They come from below 32768, outside the range the operating system hands out for random
/// ports (Linux 32768–60999, Windows and macOS 49152–65535). Windows gives out random ports in
/// order, so a pair taken from that range is the very next one the clients of a test get for
/// their own sockets, and the endpoint then finds its range in use.
fn free_ports() -> RangeInclusive<u16> {
    const FIRST: u16 = 20_000;
    const SPAN: u16 = 10_000;
    // Tests run in parallel: each call starts after the previous one. The process id spreads
    // separate runs, so a port left in use by another program is not hit every time.
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let start = (std::process::id() % u32::from(SPAN)) as u16;
    for _ in 0..SPAN / 2 {
        let offset = (start + NEXT.fetch_add(2, Ordering::Relaxed)) % SPAN;
        let first = FIRST + offset;
        let second = first + 1;
        let free = [first, second].iter().all(|&port| {
            UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).is_ok()
                && UdpSocket::bind(("::", port)).is_ok()
        });
        if free {
            return first..=second;
        }
    }
    panic!("no two free consecutive UDP ports");
}

fn carry(signal: &Signal) -> Signal {
    Signal::decode(&signal.encode().expect("encode")).expect("decode")
}

fn candidates(signal: &Signal) -> Vec<SocketAddr> {
    match signal {
        Signal::Offer { candidates, .. } | Signal::Answer { candidates, .. } => candidates.clone(),
        Signal::Decline { .. } => Vec::new(),
    }
}

/// An offer from a client whose only address is `addr`.
fn offer_from(addr: SocketAddr) -> Signal {
    Signal::Offer {
        session: SessionId(42),
        candidates: vec![addr],
        relay: false,
    }
}

#[test]
fn defaults_are_unchanged() {
    let config = P2pConfig::default();
    assert_eq!(config.connect_timeout, Duration::from_secs(10));
    assert!(config.port_mapping);
    assert!(!config.allow_loopback);
    assert_eq!(config.port_range, None);
    assert!(config.fixed_addresses.is_empty());
    assert!(!config.accept_only);
}

#[tokio::test]
async fn sockets_come_from_the_port_range_in_order() {
    let (bot, _) = identity();
    let (_, peer_hash) = identity();
    let ports = free_ports();
    let node = endpoint(&bot, ports.clone(), &[LOCALHOST]);
    let offer = offer_from("192.0.2.1:9".parse().expect("addr"));

    let first = node.answer(&offer, &peer_hash).await.expect("first");
    let second = node.answer(&offer, &peer_hash).await.expect("second");
    let port_of = |signal: &Signal| candidates(signal)[0].port();
    assert_eq!(port_of(first.signal()), *ports.start());
    assert_eq!(port_of(second.signal()), *ports.end());

    // Both ports busy: the attempt fails instead of falling back to a random port.
    let full = node.answer(&offer, &peer_hash).await;
    assert!(
        matches!(&full, Err(P2pError::Io(e)) if e.kind() == std::io::ErrorKind::AddrInUse),
        "{:?}",
        full.err()
    );

    // A finished attempt gives its port back once its endpoint task has stopped.
    drop(first);
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    let again = loop {
        match node.answer(&offer, &peer_hash).await {
            Ok(again) => break again,
            Err(e) if tokio::time::Instant::now() < deadline => {
                assert!(matches!(&e, P2pError::Io(_)), "{e}");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(e) => panic!("port not given back: {e}"),
        }
    };
    assert_eq!(port_of(again.signal()), *ports.start());
}

/// A UDP socket of the given kind on `port`, as another program would hold it.
fn holder(kind: Holder, port: u16) -> socket2::Socket {
    use socket2::{Domain, Socket, Type};
    let (domain, addr): (Domain, SocketAddr) = match kind {
        Holder::Ipv4Any => (Domain::IPV4, (Ipv4Addr::UNSPECIFIED, port).into()),
        Holder::Ipv4Loopback => (Domain::IPV4, (Ipv4Addr::LOCALHOST, port).into()),
        Holder::Ipv6Only => (Domain::IPV6, (Ipv6Addr::UNSPECIFIED, port).into()),
    };
    let socket = Socket::new(domain, Type::DGRAM, None).expect("socket");
    if kind == Holder::Ipv6Only {
        socket.set_only_v6(true).expect("IPv6 only");
    }
    socket.bind(&addr.into()).expect("holder bind");
    socket
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Holder {
    Ipv4Any,
    Ipv4Loopback,
    Ipv6Only,
}

/// A port another program holds is skipped, whatever kind of socket holds it. Windows lets a
/// dual-stack socket share a port with an IPv4 or IPv6-only one unless it binds exclusively;
/// macOS and the other BSDs let it share a port with an IPv4 socket bound to 0.0.0.0.
#[tokio::test]
async fn a_port_held_by_another_socket_is_skipped() {
    let (bot, _) = identity();
    let (_, peer_hash) = identity();
    let offer = offer_from("192.0.2.1:9".parse().expect("addr"));
    for kind in [Holder::Ipv4Any, Holder::Ipv4Loopback, Holder::Ipv6Only] {
        let ports = free_ports();
        let _held = holder(kind, *ports.start());
        let node = endpoint(&bot, ports.clone(), &[LOCALHOST]);

        let first = node.answer(&offer, &peer_hash).await.expect("first");
        assert_eq!(
            candidates(first.signal())[0].port(),
            *ports.end(),
            "{kind:?}"
        );

        let full = node.answer(&offer, &peer_hash).await;
        assert!(
            matches!(&full, Err(P2pError::Io(e)) if e.kind() == std::io::ErrorKind::AddrInUse),
            "{kind:?}: {:?}",
            full.err()
        );
    }
}

#[tokio::test]
async fn an_empty_port_range_is_refused() {
    let (bot, _) = identity();
    let (_, peer_hash) = identity();
    #[expect(clippy::reversed_empty_ranges, reason = "the case under test")]
    let node = endpoint(&bot, 5000..=4999, &[LOCALHOST]);
    let result = node.offer(&peer_hash).await;
    assert!(
        matches!(&result, Err(P2pError::Io(e)) if e.kind() == std::io::ErrorKind::InvalidInput),
        "{:?}",
        result.err()
    );
}

#[tokio::test]
async fn fixed_addresses_are_announced_instead_of_gathered_ones() {
    let (bot, _) = identity();
    let (_, peer_hash) = identity();
    let ports = free_ports();
    let public: IpAddr = "203.0.113.7".parse().expect("ip");
    let node = endpoint(&bot, ports.clone(), &[public, LOCALHOST, public]);

    let offer = node
        .offer_with(&peer_hash, Reveal::DIRECT)
        .await
        .expect("offer");
    let port = *ports.start();
    assert_eq!(
        candidates(offer.signal()),
        [
            SocketAddr::new(public, port),
            SocketAddr::new(LOCALHOST, port)
        ],
        "exactly the operator's addresses, once each, with the bound port"
    );

    // Hidden addresses stay hidden: the fixed list is a direct-connection candidate list.
    let hidden = node
        .offer_with(
            &peer_hash,
            Reveal {
                direct: false,
                relay: true,
            },
        )
        .await
        .expect("hidden offer");
    assert!(candidates(hidden.signal()).is_empty());
}

#[tokio::test]
async fn without_fixed_addresses_a_random_port_is_gathered_as_before() {
    let (alice, _) = identity();
    let (_, bob_hash) = identity();
    let offer = client(&alice).offer(&bob_hash).await.expect("offer");
    let list = candidates(offer.signal());
    assert_eq!(list.first().map(SocketAddr::ip), Some(LOCALHOST));
    assert_ne!(list[0].port(), 0);
}

/// A UDP socket that only records whether anything arrived.
struct Trap(UdpSocket);

impl Trap {
    fn new() -> Self {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("trap");
        socket.set_nonblocking(true).expect("nonblocking");
        Self(socket)
    }

    fn addr(&self) -> SocketAddr {
        self.0.local_addr().expect("trap addr")
    }

    fn hit(&self) -> bool {
        self.0.recv(&mut [0u8; 2048]).is_ok()
    }
}

#[tokio::test]
async fn an_accept_only_answer_never_dials_the_offer() {
    let (bot, _) = identity();
    let (_, peer_hash) = identity();
    let trap = Trap::new();
    let node = endpoint(&bot, free_ports(), &[LOCALHOST]);

    let answer = node
        .answer(&offer_from(trap.addr()), &peer_hash)
        .await
        .expect("answer");
    let result = answer.connect().await;
    assert!(
        matches!(result, Err(P2pError::NoDirectPath)),
        "{:?}",
        result.err()
    );
    assert!(!trap.hit(), "no packet went to the offer's address");
}

#[tokio::test]
async fn a_normal_answer_still_dials_the_offer() {
    let (bob, _) = identity();
    let (_, peer_hash) = identity();
    let trap = Trap::new();
    let answer = client(&bob)
        .answer(&offer_from(trap.addr()), &peer_hash)
        .await
        .expect("answer");
    let result = answer.connect().await;
    assert!(matches!(result, Err(P2pError::NoDirectPath)));
    assert!(trap.hit(), "the default answer dials the offer's address");
}

async fn ping(client: &PeerConnection, endpoint: &PeerConnection) {
    let (mut send, mut recv) = client.connection().open_bi().await.expect("open");
    send.write_all(b"ping").await.expect("write");
    send.finish().expect("finish");
    let (mut back, mut incoming) = endpoint.connection().accept_bi().await.expect("accept");
    assert_eq!(incoming.read_to_end(64).await.expect("read"), b"ping");
    back.write_all(b"pong").await.expect("write back");
    back.finish().expect("finish back");
    assert_eq!(recv.read_to_end(64).await.expect("read back"), b"pong");
}

/// What the bot does for each requester: answer the offer, send the answer, accept the dial.
/// Returns both ends, which stay open while the caller holds them, like an open history link.
async fn serve(
    node: &P2p,
    client: &P2p,
    client_hash: &str,
    bot_hash: &str,
) -> (PeerConnection, PeerConnection) {
    let offer = client.offer(bot_hash).await.expect("offer");
    let answer = node
        .answer(&carry(offer.signal()), client_hash)
        .await
        .expect("answer");
    let reply = carry(answer.signal());
    let (a, b) = tokio::join!(offer.complete(&reply), answer.connect());
    let (a, b) = (a.expect("client side"), b.expect("endpoint side"));
    assert_eq!(a.peer_hash(), bot_hash);
    assert_eq!(b.peer_hash(), client_hash);
    ping(&a, &b).await;
    (a, b)
}

#[tokio::test]
async fn an_answer_only_endpoint_on_a_fixed_port_serves_clients() {
    let (bot, bot_hash) = identity();
    let (alice, alice_hash) = identity();
    let (carol, carol_hash) = identity();
    let ports = free_ports();
    let node = endpoint(&bot, ports.clone(), &[LOCALHOST]);

    let (first, _first_end) = serve(&node, &client(&alice), &alice_hash, &bot_hash).await;
    let (second, _second_end) = serve(&node, &client(&carol), &carol_hash, &bot_hash).await;
    let reached = first.remote_address();
    assert_eq!(
        (reached.ip().to_canonical(), reached.port()),
        (LOCALHOST, *ports.start()),
        "the client reached the fixed address and port"
    );
    assert_eq!(
        second.remote_address().port(),
        *ports.end(),
        "a second requester gets the next port"
    );
}
