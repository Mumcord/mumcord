//! Relay discovery, trust and token exchanges of a real engine with a relay bot the test plays
//! (see [`super::test_bot`]).

use std::time::Duration;

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;
use mumcord_p2p::{
    BroadcastErrorReason, BroadcastId, BroadcastKind, MAX_PEER_BYTES, PeerMessage, RequestId,
    TokenErrorReason,
};

use super::test_bot::{BOT, BOT_HASH, announce, announcement, join, received, send, send_raw};
use super::*;
use crate::chat::test_support::connect;
use crate::screen_share::broadcast::FanoutUnavailable;
use crate::test_server::{Connected, OWN_SESSION, Welcome};

const PEER: u32 = 2;

async fn server() -> Connected {
    connect(
        Welcome::default()
            .channel(1, 0, "Lobby")
            .user(PEER, "Bob", 1, Some("cafe")),
        "Me",
    )
    .await
}

/// A server with the bot's relay pinned and available.
async fn with_relay() -> Connected {
    let mut c = server().await;
    announce(&mut c, announcement(7, 1)).await;
    assert_eq!(
        c.engine.relay_info(c.server_id).status,
        RelayStatus::Available
    );
    c
}

fn token(c: char) -> RelayToken {
    RelayToken::parse(&c.to_string().repeat(43)).expect("token")
}

/// Waits until the relay panel shows a status `wanted` accepts.
async fn status_where(c: &mut Connected, wanted: impl Fn(&RelayStatus) -> bool) -> RelayInfo {
    c.event(|e| match e {
        EngineEvent::RelayChanged(info) if wanted(&info.status) => Some(info),
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_registered_bot_announcement_is_pinned_and_others_are_ignored() {
    let mut c = server().await;
    // A guest (no user id), a stranger, the user themself, unreadable, oversized and other data:
    // none of it shows a relay.
    join(&c, 6, "d00d", None);
    send(&c, 6, &PeerMessage::Relay(announcement(1, 1)));
    send(&c, 77, &PeerMessage::Relay(announcement(1, 1)));
    send(&c, OWN_SESSION, &PeerMessage::Relay(announcement(1, 1)));
    send_raw(&c, BOT, b"not json".to_vec());
    send_raw(&c, BOT, vec![b' '; MAX_PEER_BYTES + 1]);
    c.server.send(
        MessageType::PluginDataTransmission,
        &proto::PluginDataTransmission {
            sender_session: None,
            receiver_sessions: vec![OWN_SESSION],
            data: Some(
                PeerMessage::Relay(announcement(1, 1))
                    .encode()
                    .expect("encode"),
            ),
            data_id: Some(PEER_DATA_ID.to_owned()),
        },
    );
    // Messages only bots receive are ignored too.
    send(
        &c,
        PEER,
        &PeerMessage::BroadcastKick {
            id: BroadcastId(1),
            viewer: 1,
        },
    );
    announce(&mut c, announcement(7, 1)).await;
    let info = c.engine.relay_info(c.server_id);
    assert_eq!(info.status, RelayStatus::Available);
    assert_eq!(info.bots, vec!["Relay5".to_owned()]);
    assert_eq!(info.fingerprint.as_deref(), Some(&"07".repeat(32)[..]));
    assert!(c.engine.relays().availability(c.server_id).is_ok());

    // The pin outlives the connection: after a reconnect the same pair is trusted at once.
    let store = c.engine.store_handle();
    let identity = pin_identity(&lock(&store), c.server_id)
        .expect("identity")
        .expect("identity");
    let pin = lock(&store)
        .relay_pin(c.server_id, identity)
        .expect("pin")
        .expect("pinned");
    assert_eq!(pin.bot_cert_hash, BOT_HASH);
    assert_eq!(pin.relay_fp, "07".repeat(32));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_changed_relay_waits_for_the_user_to_trust_block_or_forget_it() {
    let mut c = with_relay().await;
    let sid = c.server_id;
    // Nothing to trust while the pinned relay is announced.
    assert!(c.engine.relay_trust_new(sid).is_err());

    send(&c, BOT, &PeerMessage::Relay(announcement(8, 2)));
    let info = status_where(&mut c, |s| matches!(s, RelayStatus::Untrusted { .. })).await;
    assert_eq!(
        info.status,
        RelayStatus::Untrusted {
            kept_blocked: false
        }
    );
    assert!(c.engine.relays().availability(sid).is_err());
    c.engine.relay_trust_new(sid).expect("trust");
    status_where(&mut c, |s| *s == RelayStatus::Available).await;
    assert_eq!(
        c.engine.relay_info(sid).fingerprint.as_deref(),
        Some(&"08".repeat(32)[..])
    );

    send(&c, BOT, &PeerMessage::Relay(announcement(9, 3)));
    status_where(&mut c, |s| matches!(s, RelayStatus::Untrusted { .. })).await;
    c.engine.relay_keep_blocked(sid).expect("block");
    status_where(&mut c, |s| {
        *s == RelayStatus::Untrusted { kept_blocked: true }
    })
    .await;

    c.engine.relay_forget(sid).expect("forget");
    status_where(&mut c, |s| *s == RelayStatus::None).await;
    // Unknown servers have nothing to trust, block or forget.
    assert!(c.engine.relay_trust_new(sid + 1000).is_err());
    assert!(c.engine.relay_keep_blocked(sid + 1000).is_err());
    c.engine
        .relay_forget(sid + 1000)
        .expect("nothing to forget");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_token_request_gets_the_bots_token_or_its_refusal() {
    let c = with_relay().await;
    let sid = c.server_id;
    let request = |relay_use| {
        let engine = c.engine.clone();
        tokio::spawn(async move { engine.relay_token_request(sid, PEER, relay_use).await })
    };

    let task = request(RelayUse::Images);
    let PeerMessage::TokenRequest {
        rid,
        peer,
        relay_use,
    } = received(&c)
    else {
        panic!("not a token request");
    };
    assert_eq!((peer, relay_use), (PEER, Some(RelayUse::Images)));
    // Only the bot's token for this pair counts.
    let wrong_pair = PeerMessage::Token {
        rid,
        a: OWN_SESSION,
        b: 9,
        token: token('x'),
        ttl: 30,
    };
    send(&c, BOT, &wrong_pair);
    let from_peer = PeerMessage::Token {
        rid,
        a: OWN_SESSION,
        b: PEER,
        token: token('y'),
        ttl: 30,
    };
    send(&c, PEER, &from_peer);
    let real = PeerMessage::Token {
        rid,
        a: OWN_SESSION,
        b: PEER,
        token: token('a'),
        ttl: 30,
    };
    send(&c, BOT, &real);
    let (ann, got) = task.await.expect("task").expect("token");
    assert_eq!(got, token('a'));
    assert_eq!(ann.fingerprint, [7; 32]);

    // A refusal maps to its reason; the user is a guest, so "denied" means "register".
    for (reason, expected) in [
        (TokenErrorReason::Denied, RelayUnavailable::NotRegistered),
        (
            TokenErrorReason::UseNotAllowed,
            RelayUnavailable::UseNotAllowed(RelayUse::Images),
        ),
    ] {
        let task = request(RelayUse::Images);
        let PeerMessage::TokenRequest { rid, .. } = received(&c) else {
            panic!("not a token request");
        };
        // Only the bot that was asked may refuse.
        send(
            &c,
            PEER,
            &PeerMessage::TokenError {
                rid,
                reason: TokenErrorReason::RelayFull,
            },
        );
        send(&c, BOT, &PeerMessage::TokenError { rid, reason });
        assert_eq!(task.await.expect("task"), Err(expected));
    }

    // A bot that does not answer in time.
    c.engine.relay_set_timings(RelayTimings {
        token_wait: Duration::from_millis(200),
        ..RelayTimings::default()
    });
    let task = request(RelayUse::Images);
    let _ = received(&c);
    assert_eq!(
        task.await.expect("task"),
        Err(RelayUnavailable::BotNoAnswer)
    );
    // Not connected, or no relay there.
    assert_eq!(
        c.engine
            .relay_token_request(sid + 1000, PEER, RelayUse::Images)
            .await,
        Err(RelayUnavailable::NotConnected)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_peer_side_gets_its_token_before_or_while_waiting() {
    let c = with_relay().await;
    let sid = c.server_id;
    let for_us = |t| PeerMessage::Token {
        rid: RequestId(1),
        a: PEER,
        b: OWN_SESSION,
        token: token(t),
        ttl: 30,
    };
    // Arrived before anyone waits: kept until asked for.
    send(&c, BOT, &for_us('b'));
    // A token naming neither side is not for this client.
    send(
        &c,
        BOT,
        &PeerMessage::Token {
            rid: RequestId(2),
            a: 8,
            b: 9,
            token: token('z'),
            ttl: 30,
        },
    );
    while !lock(&c.engine.relays().state)
        .arrived
        .contains_key(&(sid, PEER))
    {
        tokio::task::yield_now().await;
    }
    let (_, got) = c
        .engine
        .relay_token_await(sid, PEER, Duration::ZERO)
        .await
        .expect("token");
    assert_eq!(got, token('b'));

    // Waiting first: the token is handed over when it comes.
    let engine = c.engine.clone();
    let waiting = tokio::spawn(async move {
        engine
            .relay_token_await(sid, PEER, Duration::from_secs(15))
            .await
    });
    // The token is sent only once the waiter is in place.
    while !lock(&c.engine.relays().state)
        .waiting
        .contains_key(&(sid, PEER))
    {
        tokio::task::yield_now().await;
    }
    send(&c, BOT, &for_us('c'));
    assert_eq!(waiting.await.expect("task").expect("token").1, token('c'));
    assert_eq!(
        c.engine
            .relay_token_await(sid, PEER, Duration::from_millis(100))
            .await,
        Err(RelayUnavailable::BotNoAnswer)
    );
    assert_eq!(
        c.engine
            .relay_token_await(sid + 1000, PEER, Duration::from_millis(100))
            .await,
        Err(RelayUnavailable::NoRelay)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_leaving_bot_ends_its_requests_and_the_relay_after_the_grace_time() {
    let mut c = with_relay().await;
    let sid = c.server_id;
    c.engine.relay_set_timings(RelayTimings {
        bot_grace: Duration::from_millis(100),
        ..RelayTimings::default()
    });
    let engine = c.engine.clone();
    let task = tokio::spawn(async move {
        engine
            .relay_token_request(sid, PEER, RelayUse::Images)
            .await
    });
    let _ = received(&c);
    c.server.send(
        MessageType::UserRemove,
        &proto::UserRemove {
            session: BOT,
            ..Default::default()
        },
    );
    assert_eq!(task.await.expect("task"), Err(RelayUnavailable::BotLeft));
    status_where(&mut c, |s| *s != RelayStatus::Available).await;
    assert!(c.engine.relays().availability(sid).is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_disconnect_ends_waiting_requests_and_clears_the_relay() {
    let c = with_relay().await;
    let sid = c.server_id;
    let engine = c.engine.clone();
    let task = tokio::spawn(async move {
        engine
            .relay_token_request(sid, PEER, RelayUse::Images)
            .await
    });
    let _ = received(&c);
    c.engine.disconnect(sid);
    assert_eq!(
        task.await.expect("task"),
        Err(RelayUnavailable::NotConnected)
    );
    assert_eq!(c.engine.relay_info(sid), RelayInfo::default());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn broadcasts_are_requested_admitted_and_kicked_through_the_bot() {
    let c = with_relay().await;
    let sid = c.server_id;
    let request = || {
        let engine = c.engine.clone();
        tokio::spawn(async move {
            engine
                .relay_broadcast_request(sid, RelayUse::ScreenShare, 4, true)
                .await
        })
    };

    let task = request();
    let PeerMessage::BroadcastRequest {
        rid,
        max,
        kind,
        media,
    } = received(&c)
    else {
        panic!("not a broadcast request");
    };
    // Screen shares name no kind; the relay has no media capability.
    assert_eq!((max, kind, media), (4, None, false));
    let reply = PeerMessage::Broadcast {
        rid,
        id: BroadcastId(11),
        token: token('p'),
        ttl: 30,
        media: false,
    };
    // Only the bot that was asked may answer.
    send(&c, PEER, &reply);
    send(&c, BOT, &reply);
    let (ann, id, publisher) = task.await.expect("task").expect("broadcast");
    assert_eq!(
        (ann.fingerprint, id, publisher),
        ([7; 32], BroadcastId(11), token('p'))
    );

    let task = request();
    let PeerMessage::BroadcastRequest { rid, .. } = received(&c) else {
        panic!("not a broadcast request");
    };
    send(
        &c,
        BOT,
        &PeerMessage::BroadcastError {
            rid,
            reason: BroadcastErrorReason::Full,
        },
    );
    assert!(matches!(
        task.await.expect("task"),
        Err(FanoutUnavailable::Refused(BroadcastErrorReason::Full))
    ));

    // An admission is fine unless the bot refuses it.
    let engine = c.engine.clone();
    let admit = tokio::spawn(async move {
        engine
            .relay_broadcast_admit(sid, RelayUse::ScreenShare, BroadcastId(11), PEER)
            .await
    });
    let PeerMessage::BroadcastAdmit { rid, id, viewer } = received(&c) else {
        panic!("not an admission");
    };
    assert_eq!((id, viewer), (BroadcastId(11), PEER));
    send(
        &c,
        BOT,
        &PeerMessage::BroadcastError {
            rid,
            reason: BroadcastErrorReason::NotSameChannel,
        },
    );
    assert_eq!(
        admit.await.expect("task"),
        Err(BroadcastErrorReason::NotSameChannel)
    );

    c.engine
        .relay_broadcast_kick(sid, RelayUse::ScreenShare, BroadcastId(11), PEER);
    assert!(matches!(
        received(&c),
        PeerMessage::BroadcastKick {
            id: BroadcastId(11),
            viewer: PEER
        }
    ));

    // The announcement for viewers, and none on a server that is not connected.
    assert!(c.engine.relays().broadcast_announcement(sid).is_ok());
    // A bot without a list of uses takes neither plugin data nor cameras.
    assert_eq!(
        c.engine.relays().plugin_broadcast_announcement(sid),
        Err(RelayUnavailable::UseNotAllowed(RelayUse::PluginData))
    );
    assert!(
        c.engine
            .relays()
            .broadcast_announcement_for(sid, RelayUse::Camera)
            .is_err()
    );
    assert_eq!(
        c.engine
            .relay_broadcast_admit(sid + 1000, RelayUse::ScreenShare, BroadcastId(1), PEER)
            .await,
        Err(BroadcastErrorReason::RelayDown)
    );
    assert!(matches!(
        c.engine
            .relay_broadcast_request(sid + 1000, RelayUse::ScreenShare, 4, false)
            .await,
        Err(FanoutUnavailable::Relay(RelayUnavailable::NotConnected))
    ));

    // A broadcast token for a share this client does not watch changes nothing.
    for kind in [
        BroadcastKind::ScreenShare,
        BroadcastKind::PluginData,
        BroadcastKind::Camera,
    ] {
        for sender in [BOT, PEER] {
            send(
                &c,
                sender,
                &PeerMessage::BroadcastToken {
                    id: BroadcastId(12),
                    token: token('q'),
                    ttl: 30,
                    sharer: PEER,
                    kind,
                    media: false,
                },
            );
        }
    }
    assert_eq!(c.engine.relay_info(sid).status, RelayStatus::Available);
}
