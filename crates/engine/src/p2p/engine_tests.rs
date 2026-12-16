//! Direct connections of a real engine against a peer the test plays itself: the peer's own
//! [`P2p`] helper on this machine, its signalling carried as plugin data through the fake server.

use std::sync::Arc;
use std::time::Duration;

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use mumble_client_protocol::{ClientIdentity, cert_hash, proto};
use mumcord_p2p::{DeclineReason, P2p, P2pConfig, PeerMessage, Reveal, Signal};
use mumcord_store::{Consent, P2pMode, ServerId, Settings};

use super::*;
use crate::chat::test_support::{ExpectWhere, connect};
use crate::peer::{RelayToken, test_bot};
use crate::test_server::{Connected, OWN_SESSION, Welcome};

const PEER: u32 = 2;

/// Two clients on one machine reach each other over loopback; the router is never asked.
fn local_config() -> P2pConfig {
    P2pConfig {
        // Only an upper bound: a connection returns as soon as it is up. Generous because the
        // whole lib suite runs in parallel.
        connect_timeout: Duration::from_secs(10),
        port_mapping: false,
        allow_loopback: true,
        ..P2pConfig::default()
    }
}

/// The other person: a client identity and its direct connection helper.
struct Peer {
    p2p: P2p,
    hash: String,
}

fn peer() -> Peer {
    let generated = rcgen::generate_simple_self_signed(vec!["peer".to_owned()]).expect("cert");
    let hash = cert_hash(generated.cert.der());
    let identity = ClientIdentity {
        chain: vec![CertificateDer::clone(generated.cert.der())],
        key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
            generated.signing_key.serialize_der(),
        )),
    };
    Peer {
        p2p: P2p::new(&identity, local_config()),
        hash,
    }
}

/// A peer whose certificate hash is `lower` (or not) than `than`.
fn peer_ordered(than: &str, lower: bool) -> Peer {
    loop {
        let peer = peer();
        if (peer.hash.as_str() < than) == lower {
            return peer;
        }
    }
}

struct Setup {
    c: Connected,
    own_hash: String,
}

impl Setup {
    fn engine(&self) -> Engine {
        self.c.engine.clone()
    }

    fn sid(&self) -> ServerId {
        self.c.server_id
    }

    /// The next direct connection message the engine sent, to the peer.
    fn sent(&self) -> Signal {
        let m: proto::PluginDataTransmission = tokio::task::block_in_place(|| {
            self.c.server.expect_where(
                MessageType::PluginDataTransmission,
                |m: &proto::PluginDataTransmission| m.data_id.as_deref() == Some(DATA_ID),
            )
        });
        assert_eq!(m.receiver_sessions, vec![PEER]);
        Signal::decode(m.data()).expect("signal")
    }

    /// Plugin data from `sender` to the engine.
    fn plugin_data(&self, sender: u32, data_id: &str, data: Vec<u8>) {
        self.c.server.send(
            MessageType::PluginDataTransmission,
            &proto::PluginDataTransmission {
                sender_session: Some(sender),
                receiver_sessions: vec![OWN_SESSION],
                data: Some(data),
                data_id: Some(data_id.to_owned()),
            },
        );
    }

    fn signal(&self, signal: &Signal) {
        self.plugin_data(PEER, DATA_ID, signal.encode().expect("encode"));
    }

    /// Adds `session` with `hash` and, with `hello`, its Mumcord hello; waits until the engine
    /// knows it.
    async fn join(&mut self, session: u32, hash: Option<&str>, hello: bool) {
        self.c.server.send(
            MessageType::UserState,
            &proto::UserState {
                session: Some(session),
                name: Some(format!("Peer{session}")),
                channel_id: Some(1),
                hash: hash.map(str::to_owned),
                ..Default::default()
            },
        );
        let engine = self.engine();
        let sid = self.sid();
        if hello {
            self.plugin_data(
                session,
                crate::mumcord::DATA_ID,
                crate::mumcord::encode(false),
            );
            self.c
                .event(|_| {
                    engine
                        .mumcord_user_has_feature(sid, session, FEATURE)
                        .then_some(())
                })
                .await;
        } else {
            self.c
                .event(|_| {
                    engine
                        .snapshot_of(sid)
                        .filter(|s| s.users.iter().any(|u| u.session == session))
                        .map(|_| ())
                })
                .await;
        }
    }

    async fn link_changed(&mut self) -> Option<P2pLink> {
        self.c
            .event(|e| match e {
                EngineEvent::P2pLinkChanged { session, link } if session == PEER => Some(link),
                _ => None,
            })
            .await
    }
}

/// An engine with `settings` on a server where nobody else is yet.
async fn setup(settings: impl FnOnce(&mut Settings)) -> Setup {
    let c = connect(Welcome::default().channel(1, 0, "Lobby"), "Me").await;
    *lock(&c.engine.direct().config) = local_config();
    let mut stored = c.engine.settings().expect("settings");
    settings(&mut stored);
    c.engine.update_settings(stored).await.expect("settings");
    let own_hash = c
        .engine
        .stored_identity()
        .await
        .expect("identity")
        .expect("identity")
        .cert_hash();
    Setup { c, own_hash }
}

/// An engine with the default settings (relay first, no relay: direct) and `peer` on the server.
async fn with_peer(peer: &Peer) -> Setup {
    let mut s = setup(|_| {}).await;
    s.join(PEER, Some(&peer.hash), true).await;
    s
}

fn mode(mode: P2pMode, consent: Consent) -> impl FnOnce(&mut Settings) {
    move |s| {
        s.p2p_mode = mode;
        s.allow_direct_connections = consent;
    }
}

/// Lets the engine connect to the peer (`p2p_connection`), the peer answering.
async fn engine_connects(s: &mut Setup, peer: &Peer) -> (Arc<PeerConnection>, PeerConnection) {
    let engine = s.engine();
    let sid = s.sid();
    let task =
        tokio::spawn(async move { engine.p2p_connection(sid, PEER, RelayUse::Images).await });
    let offer = s.sent();
    assert!(matches!(offer, Signal::Offer { .. }));
    let answer = peer.p2p.answer(&offer, &s.own_hash).await.expect("answer");
    s.signal(answer.signal());
    let theirs = answer.connect().await.expect("peer side");
    let ours = task.await.expect("task").expect("engine side");
    (ours, theirs)
}

/// The peer offers, the engine answers; returns both sides.
async fn peer_connects(s: &mut Setup, peer: &Peer) -> PeerConnection {
    let offer = peer.p2p.offer(&s.own_hash).await.expect("offer");
    s.signal(offer.signal());
    let answer = s.sent();
    assert!(matches!(answer, Signal::Answer { .. }), "{answer:?}");
    offer.complete(&answer).await.expect("peer side")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_offer_answered_by_the_peer_opens_a_direct_link_that_carries_streams() {
    let peer = peer();
    let mut s = with_peer(&peer).await;
    let (ours, theirs) = engine_connects(&mut s, &peer).await;
    let direct = P2pLink {
        path: ConnectionPath::Direct,
        ip_hidden: false,
    };
    assert_eq!(s.link_changed().await, Some(direct));
    let engine = s.engine();
    assert!(engine.p2p_connected(s.sid(), PEER));
    assert!(engine.p2p_link_open(s.sid(), PEER));
    assert_eq!(engine.p2p_link(s.sid(), PEER), Some(direct));
    assert_eq!(ours.peer_hash(), peer.hash);

    // A second caller takes the open connection: no new offer.
    let again = engine
        .p2p_connection(s.sid(), PEER, RelayUse::Camera)
        .await
        .expect("open");
    assert!(Arc::ptr_eq(&ours, &again));

    // A stream starts with its kind byte; the peer routes it by that.
    let (mut send, _recv) = engine
        .p2p_open_stream(s.sid(), PEER, STREAM_FULL_IMAGE, ConsentPrompt::Allowed)
        .await
        .expect("stream");
    send.write_all(b"x").await.expect("write");
    let (_, mut recv) = theirs.connection().accept_bi().await.expect("accept");
    let mut first = [0u8; 2];
    recv.read_exact(&mut first).await.expect("read");
    assert_eq!(first, [STREAM_FULL_IMAGE, b'x']);
    assert!(matches!(
        engine
            .p2p_open_stream(s.sid(), PEER, 0, ConsentPrompt::Allowed)
            .await,
        Err(DirectError::Stream(_))
    ));

    // A one-way stream of a kind the engine does not take is stopped.
    let mut uni = theirs.connection().open_uni().await.expect("uni");
    uni.write_all(&[99]).await.expect("kind");
    assert_eq!(
        uni.stopped().await.expect("stopped"),
        Some(0u32.into()),
        "refused"
    );

    // Streams the peer opens are routed by their kind: an image the engine does not have is
    // answered as unavailable, an unknown kind gets nothing.
    let (mut send, mut recv) = theirs.connection().open_bi().await.expect("bi");
    send.write_all(&[STREAM_FULL_IMAGE]).await.expect("kind");
    send.write_all(&[0xab; 32]).await.expect("hash");
    let mut status = [0u8; 1];
    recv.read_exact(&mut status).await.expect("status");
    assert_eq!(status, [1], "unavailable");
    let (mut send, mut recv) = theirs.connection().open_bi().await.expect("bi");
    send.write_all(&[99, 1, 2]).await.expect("kind");
    assert!(recv.read_to_end(16).await.map_or(true, |d| d.is_empty()));
    // A one-way plugin data stream may use a direct link; a file stream may not.
    let mut uni = theirs.connection().open_uni().await.expect("uni");
    uni.write_all(&[STREAM_FILE]).await.expect("kind");
    assert!(uni.stopped().await.expect("stopped").is_some());
    let mut uni = theirs.connection().open_uni().await.expect("uni");
    uni.write_all(&[STREAM_PLUGIN_DATA]).await.expect("kind");
    uni.finish().expect("finish");

    // The peer hangs up: the engine forgets the link and tells the UI.
    theirs.close();
    assert_eq!(s.link_changed().await, None);
    assert!(!engine.p2p_connected(s.sid(), PEER));
    assert_eq!(engine.p2p_link(s.sid(), PEER), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_engine_answers_an_offer_and_ignores_stray_messages() {
    let peer = peer();
    let mut s = with_peer(&peer).await;
    let offer = peer.p2p.offer(&s.own_hash).await.expect("offer");
    let bytes = offer.signal().encode().expect("encode");
    // Not signalling, from nobody, from a stranger, from the user themself, unreadable, or a
    // reply to no offer of the engine: all ignored, nothing is answered.
    s.plugin_data(PEER, "other.data", bytes.clone());
    s.c.server.send(
        MessageType::PluginDataTransmission,
        &proto::PluginDataTransmission {
            sender_session: None,
            receiver_sessions: vec![OWN_SESSION],
            data: Some(bytes.clone()),
            data_id: Some(DATA_ID.to_owned()),
        },
    );
    s.plugin_data(9, DATA_ID, bytes.clone());
    s.plugin_data(OWN_SESSION, DATA_ID, bytes.clone());
    s.plugin_data(PEER, DATA_ID, b"not json".to_vec());
    s.signal(&Signal::Decline {
        session: offer.signal().session(),
        reason: DeclineReason::Declined,
    });
    s.signal(offer.signal());
    let answer = s.sent();
    assert_eq!(answer.session(), offer.signal().session());
    let theirs = offer.complete(&answer).await.expect("peer side");
    assert!(s.link_changed().await.is_some());
    assert!(s.engine().p2p_connected(s.sid(), PEER));

    // A one-way stream of an unknown kind is refused on this link too.
    let mut uni = theirs.connection().open_uni().await.expect("uni");
    uni.write_all(&[42]).await.expect("kind");
    assert!(uni.stopped().await.expect("stopped").is_some());

    // The peer leaves the server: the link ends without a "changed" for a gone person.
    s.c.server.send(
        MessageType::UserRemove,
        &proto::UserRemove {
            session: PEER,
            ..Default::default()
        },
    );
    theirs.connection().closed().await;
    assert!(!s.engine().p2p_connected(s.sid(), PEER));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_disconnect_ends_every_link_of_the_server() {
    let peer = peer();
    let mut s = with_peer(&peer).await;
    let theirs = peer_connects(&mut s, &peer).await;
    assert!(s.link_changed().await.is_some());
    s.engine().disconnect(s.sid());
    theirs.connection().closed().await;
    assert!(!s.engine().p2p_connected(s.sid(), PEER));
    assert!(matches!(
        s.engine()
            .p2p_connection(s.sid(), PEER, RelayUse::Images)
            .await,
        Err(DirectError::NotConnected)
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_declined_or_empty_answer_gives_the_reason() {
    let peer = peer();
    let s = with_peer(&peer).await;
    let attempt = |s: &Setup| {
        let engine = s.engine();
        let sid = s.sid();
        tokio::spawn(async move { engine.p2p_connection(sid, PEER, RelayUse::Images).await })
    };

    // A reply to another attempt is ignored; the decline of this one ends it.
    let task = attempt(&s);
    let offer = s.sent();
    let other = peer.p2p.offer(&s.own_hash).await.expect("other");
    s.signal(&Signal::Decline {
        session: other.signal().session(),
        reason: DeclineReason::Declined,
    });
    s.signal(&Signal::Decline {
        session: offer.session(),
        reason: DeclineReason::Unavailable,
    });
    assert!(matches!(
        task.await.expect("task"),
        Err(DirectError::P2p(P2pError::Declined(
            DeclineReason::Unavailable
        )))
    ));

    // An answer without addresses and without the relay leaves no path.
    let task = attempt(&s);
    let offer = s.sent();
    let hidden = Reveal {
        direct: false,
        relay: false,
    };
    let answer = peer
        .p2p
        .answer_with(&offer, &s.own_hash, hidden)
        .await
        .expect("answer");
    s.signal(answer.signal());
    assert!(matches!(
        task.await.expect("task"),
        Err(DirectError::P2p(P2pError::NoDirectPath))
    ));

    assert!(!s.engine().p2p_connected(s.sid(), PEER));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn when_both_offer_at_once_the_lower_certificate_hash_keeps_its_offer() {
    // The engine's hash is lower: its offer stands and the peer's is not answered.
    let mut s = setup(|_| {}).await;
    let peer = peer_ordered(&s.own_hash, false);
    s.join(PEER, Some(&peer.hash), true).await;
    let engine = s.engine();
    let sid = s.sid();
    let task =
        tokio::spawn(async move { engine.p2p_connection(sid, PEER, RelayUse::Images).await });
    let ours = s.sent();
    let theirs = peer.p2p.offer(&s.own_hash).await.expect("offer");
    s.signal(theirs.signal());
    let answer = peer.p2p.answer(&ours, &s.own_hash).await.expect("answer");
    s.signal(answer.signal());
    let _peer_side = answer.connect().await.expect("peer side");
    task.await.expect("task").expect("engine side");

    // The engine's hash is higher: it gives up its offer, answers the peer's and its caller
    // gets that connection.
    let mut s = setup(|_| {}).await;
    let peer = peer_ordered(&s.own_hash, true);
    s.join(PEER, Some(&peer.hash), true).await;
    let engine = s.engine();
    let sid = s.sid();
    let task =
        tokio::spawn(async move { engine.p2p_connection(sid, PEER, RelayUse::Images).await });
    let ours = s.sent();
    assert!(matches!(ours, Signal::Offer { .. }));
    let theirs = peer.p2p.offer(&s.own_hash).await.expect("offer");
    s.signal(theirs.signal());
    let answer = s.sent();
    assert_eq!(answer.session(), theirs.signal().session());
    let _peer_side = theirs.complete(&answer).await.expect("peer side");
    let conn = task.await.expect("task").expect("engine side");
    assert_eq!(conn.path(), ConnectionPath::Direct);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_consent_question_is_asked_and_its_answer_decides() {
    let peer = peer();
    let mut s = setup(mode(P2pMode::DirectRelay, Consent::Unset)).await;
    s.join(PEER, Some(&peer.hash), true).await;

    // The engine wants a link: it asks, and a "yes" lets the offer go out.
    let engine = s.engine();
    let sid = s.sid();
    let task =
        tokio::spawn(async move { engine.p2p_connection(sid, PEER, RelayUse::Images).await });
    s.c.event(|e| matches!(e, EngineEvent::DirectConsentRequired).then_some(()))
        .await;
    s.engine().p2p_consent_decide(true).await.expect("decide");
    let offer = s.sent();
    let answer = peer.p2p.answer(&offer, &s.own_hash).await.expect("answer");
    s.signal(answer.signal());
    let theirs = answer.connect().await.expect("peer side");
    task.await.expect("task").expect("engine side");
    assert!(s.link_changed().await.is_some());

    // "No" ends the direct link, and later offers are declined as the user's choice.
    s.engine().p2p_consent_decide(false).await.expect("decide");
    theirs.connection().closed().await;
    assert!(!s.engine().p2p_connected(s.sid(), PEER));
    let offer = peer.p2p.offer(&s.own_hash).await.expect("offer");
    s.signal(offer.signal());
    assert!(matches!(
        s.sent(),
        Signal::Decline {
            reason: DeclineReason::Declined,
            ..
        }
    ));
    assert!(matches!(
        s.engine()
            .p2p_connection(s.sid(), PEER, RelayUse::Images)
            .await,
        Err(DirectError::NotAllowed)
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_offer_while_the_question_is_open_asks_and_is_declined_as_unavailable() {
    let peer = peer();
    let mut s = setup(mode(P2pMode::DirectRelay, Consent::Unset)).await;
    s.join(PEER, Some(&peer.hash), true).await;
    let offer = peer.p2p.offer(&s.own_hash).await.expect("offer");
    s.signal(offer.signal());
    s.c.event(|e| matches!(e, EngineEvent::DirectConsentRequired).then_some(()))
        .await;
    assert!(matches!(
        s.sent(),
        Signal::Decline {
            reason: DeclineReason::Unavailable,
            ..
        }
    ));
    // An offer through the relay only cannot be taken without a relay either.
    let relayed = Reveal {
        direct: false,
        relay: true,
    };
    let offer = peer
        .p2p
        .offer_with(&s.own_hash, relayed)
        .await
        .expect("offer");
    s.signal(offer.signal());
    assert!(matches!(
        s.sent(),
        Signal::Decline {
            reason: DeclineReason::Unavailable,
            ..
        }
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_peer_to_peer_off_nothing_is_offered_or_answered() {
    let peer = peer();
    let mut s = setup(mode(P2pMode::Off, Consent::Yes)).await;
    s.join(PEER, Some(&peer.hash), true).await;
    let engine = s.engine();
    let sid = s.sid();
    assert!(matches!(
        engine.p2p_connection(sid, PEER, RelayUse::Images).await,
        Err(DirectError::Off)
    ));
    assert!(matches!(
        engine
            .p2p_relay_connection(sid, PEER, RelayUse::Files)
            .await,
        Err(DirectError::Off)
    ));
    assert!(matches!(
        engine.p2p_unavailable(sid, RelayUse::Images),
        Some(DirectError::Off)
    ));
    assert!(!engine.relay_mode_allows_broadcast(sid));
    let offer = peer.p2p.offer(&s.own_hash).await.expect("offer");
    s.signal(offer.signal());
    assert!(matches!(
        s.sent(),
        Signal::Decline {
            reason: DeclineReason::Declined,
            ..
        }
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_mumcord_users_with_a_certificate_can_be_reached() {
    let peer = peer();
    let mut s = setup(|_| {}).await;
    // Without a certificate, and without a Mumcord hello.
    s.join(PEER, None, false).await;
    s.join(3, Some(&peer.hash), false).await;
    let engine = s.engine();
    let sid = s.sid();
    for session in [PEER, 3, 77] {
        assert!(matches!(
            engine.p2p_connection(sid, session, RelayUse::Images).await,
            Err(DirectError::Unsupported)
        ));
    }
    assert!(matches!(
        engine
            .p2p_connection(sid + 1000, PEER, RelayUse::Images)
            .await,
        Err(DirectError::NotConnected)
    ));
    // Files go through the relay only, and this server has none.
    s.join(4, Some(&peer.hash), true).await;
    assert!(matches!(
        engine.p2p_relay_connection(sid, 4, RelayUse::Files).await,
        Err(DirectError::Relay(_))
    ));
    // The default mode uses a relay where there is one, so broadcasts may use it.
    assert!(engine.relay_mode_allows_broadcast(sid));
    assert!(!engine.relay_mode_allows_broadcast(sid + 1000));
    let (_, identity) = engine.p2p_with_identity().await.expect("identity");
    assert_eq!(identity.cert_hash(), s.own_hash);
}

/// `with_peer` on a server whose relay bot announced a relay on this machine where nothing
/// listens.
async fn with_peer_and_relay(peer: &Peer, settings: impl FnOnce(&mut Settings)) -> Setup {
    let mut s = setup(settings).await;
    s.join(PEER, Some(&peer.hash), true).await;
    test_bot::announce(&mut s.c, test_bot::announcement(7, 1)).await;
    s
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn relay_first_hides_the_addresses_and_reports_an_unreachable_relay() {
    let peer = peer();
    let s = with_peer_and_relay(&peer, |_| {}).await;
    let engine = s.engine();
    let sid = s.sid();
    let task =
        tokio::spawn(async move { engine.p2p_connection(sid, PEER, RelayUse::Images).await });
    let offer = s.sent();
    let Signal::Offer {
        candidates, relay, ..
    } = &offer
    else {
        panic!("not an offer");
    };
    assert!(candidates.is_empty(), "no addresses through the relay");
    assert!(relay);
    let relayed = Reveal {
        direct: false,
        relay: true,
    };
    let answer = peer
        .p2p
        .answer_with(&offer, &s.own_hash, relayed)
        .await
        .expect("answer");
    s.signal(answer.signal());
    // The offering side asks the bot for the pair token and then dials the relay.
    let PeerMessage::TokenRequest { rid, peer: to, .. } = test_bot::received(&s.c) else {
        panic!("not a token request");
    };
    assert_eq!(to, PEER);
    test_bot::send(
        &s.c,
        test_bot::BOT,
        &PeerMessage::Token {
            rid,
            a: OWN_SESSION,
            b: PEER,
            token: RelayToken::parse(&"t".repeat(43)).expect("token"),
            ttl: 30,
        },
    );
    assert!(matches!(
        task.await.expect("task"),
        Err(DirectError::Relay(RelayUnavailable::Unreachable))
    ));
    assert!(!s.engine().p2p_connected(sid, PEER));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_from_a_peer_without_the_relay_says_so() {
    let peer = peer();
    let s = with_peer_and_relay(&peer, mode(P2pMode::DirectRelay, Consent::Yes)).await;
    *lock(&s.engine().direct().config) = P2pConfig {
        connect_timeout: Duration::from_millis(500),
        ..local_config()
    };
    let engine = s.engine();
    let sid = s.sid();
    let task =
        tokio::spawn(async move { engine.p2p_connection(sid, PEER, RelayUse::Images).await });
    let offer = s.sent();
    // An older peer: no relay and, here, no address that answers.
    let hidden = Reveal {
        direct: false,
        relay: false,
    };
    let answer = peer
        .p2p
        .answer_with(&offer, &s.own_hash, hidden)
        .await
        .expect("answer");
    s.signal(answer.signal());
    assert!(matches!(
        task.await.expect("task"),
        Err(DirectError::Relay(RelayUnavailable::PeerCannotRelay))
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_offer_through_the_relay_is_answered_without_addresses() {
    let peer = peer();
    let s = with_peer_and_relay(&peer, |_| {}).await;
    let relayed = Reveal {
        direct: false,
        relay: true,
    };
    let offer = peer
        .p2p
        .offer_with(&s.own_hash, relayed)
        .await
        .expect("offer");
    s.signal(offer.signal());
    let Signal::Answer {
        candidates, relay, ..
    } = s.sent()
    else {
        panic!("not an answer");
    };
    assert!(candidates.is_empty());
    assert!(relay);
}
