//! Screen share signals on the fake server that a well-behaved peer rarely sends: requests to
//! someone who shares nothing, stray and malformed messages, lost announcements, a sharer that
//! never answers, a peer not known as a Mumcord user yet, and a sharer that declines the direct
//! connection after accepting the request.

mod fake;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use fake::FakeServer;
use fake::share::{
    inject_signal, is_signal, live, next_signal, record_signals, share_of, sharing_client,
    start_share, wait_shares, wait_watchable,
};
use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;
use mumcord_engine::ErrorKind;
use mumcord_engine::screen_share::WatchBlock;
use mumcord_engine::screen_share::signal::{self, Signal};
use mumcord_engine::store::Consent;

fn ended() -> Signal {
    Signal::Share {
        live: false,
        paused: false,
        sound: false,
        kind: None,
        elapsed_ms: 0,
    }
}

/// A request to someone who shares nothing is answered with "not live"; signals from outside
/// the channel, from oneself, without a sender or that do not parse change nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stray_and_malformed_signals_change_nothing() {
    let server = FakeServer::start().await;
    let alice = sharing_client(&server, "alice").await;
    let mut bob = sharing_client(&server, "bob").await;
    let carol = sharing_client(&server, "carol").await;
    let (a, b, c) = (alice.session, bob.session, carol.session);
    bob.wait_for_mumcord_peer(a, mumcord_engine::p2p::FEATURE)
        .await;
    carol
        .engine
        .join_channel(carol.server_id, 1)
        .expect("moved");

    let mut replies = record_signals(&server, a, b);
    inject_signal(&server, b, a, &signal::watch_request(false));
    assert_eq!(
        next_signal(&mut replies, "alice's answer", |_| true).await,
        ended()
    );

    // Carol is in another channel by the time this arrives (moves are handled in order).
    wait_shares(&mut bob, "nothing listed", <[_]>::is_empty).await;
    let carol_moved = bob.wait_for("carol's move", |e| match e {
        mumcord_engine::EngineEvent::UserUpserted(u) if u.session == c && u.channel_id == 1 => {
            Some(())
        }
        _ => None,
    });
    carol_moved.await;
    inject_signal(&server, c, b, &live());
    inject_signal(&server, b, b, &live());
    let garbage = |sender: Option<u32>, data: &[u8]| proto::PluginDataTransmission {
        sender_session: sender,
        receiver_sessions: vec![b],
        data: Some(data.to_vec()),
        data_id: Some(signal::DATA_ID.to_owned()),
    };
    server.inject(
        b,
        MessageType::PluginDataTransmission,
        &garbage(Some(a), b"{not json"),
    );
    server.inject(
        b,
        MessageType::PluginDataTransmission,
        &garbage(None, &signal::encode(&live())),
    );
    // Messages are handled in order: once Alice's real-looking one shows, the others are done.
    inject_signal(&server, a, b, &live());
    let shares = wait_shares(&mut bob, "alice's share", |s| !s.is_empty()).await;
    assert_eq!(shares.len(), 1);
    assert!(share_of(&shares, a).is_some());
}

/// A viewer list naming people outside the channel is cut down to the channel; a viewer
/// that is accepted, reports and leaves again by signals alone updates the own share's list.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn viewer_signals_update_the_lists() {
    let server = FakeServer::start().await;
    let mut alice = sharing_client(&server, "alice").await;
    let mut bob = sharing_client(&server, "bob").await;
    let (a, b) = (alice.session, bob.session);
    bob.wait_for_mumcord_peer(a, mumcord_engine::p2p::FEATURE)
        .await;
    alice
        .wait_for_mumcord_peer(b, mumcord_engine::p2p::FEATURE)
        .await;

    // Bob hears of a share from Alice with a viewer list that names a stranger.
    inject_signal(&server, a, b, &live());
    inject_signal(
        &server,
        a,
        b,
        &Signal::Viewers {
            list: vec![b, 4242],
        },
    );
    wait_shares(&mut bob, "the viewer list", |s| {
        share_of(s, a).is_some_and(|s| s.viewers == vec![b])
    })
    .await;
    inject_signal(&server, a, b, &ended());
    wait_shares(&mut bob, "the share ended", <[_]>::is_empty).await;

    start_share(&alice).await;
    let mut answers = record_signals(&server, a, b);
    // A request that asks for the relay broadcast, which this server does not have.
    let mut request = signal::watch_request(true);
    if let Signal::Watch { bc, .. } = &mut request {
        *bc = 1;
    }
    inject_signal(&server, b, a, &request);
    assert_eq!(
        // The share's own announcement may still be on its way.
        next_signal(&mut answers, "the answer", |s| {
            !matches!(s, Signal::Share { .. })
        })
        .await,
        Signal::Accept
    );
    wait_shares(&mut alice, "bob as a viewer", |s| {
        share_of(s, a).is_some_and(|s| s.viewers == vec![b])
    })
    .await;
    inject_signal(
        &server,
        b,
        a,
        &Signal::Report {
            fps: 15,
            slow: false,
        },
    );
    inject_signal(&server, b, a, &Signal::Unwatch);
    wait_shares(&mut alice, "bob gone", |s| {
        share_of(s, a).is_some_and(|s| s.viewers.is_empty())
    })
    .await;
}

/// The first announcement to a newcomer gets lost; the second one, a few seconds later,
/// still shows them the share.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lost_announcement_is_sent_again() {
    let server = FakeServer::start().await;
    let alice = sharing_client(&server, "alice").await;
    let a = alice.session;
    start_share(&alice).await;
    let dropped = Arc::new(AtomicUsize::new(0));
    {
        let dropped = dropped.clone();
        server.set_plugin_data_filter(move |data| {
            let share = is_signal(
                data,
                a,
                data.receiver_sessions.first().copied().unwrap_or(0),
                |s| matches!(s, Signal::Share { live: true, .. }),
            );
            // Only the first announcement is lost.
            !(share && dropped.fetch_add(1, Ordering::SeqCst) == 0)
        });
    }
    let mut bob = sharing_client(&server, "bob").await;
    wait_watchable(&mut bob, a).await;
    assert!(dropped.load(Ordering::SeqCst) >= 2, "announced twice");
}

/// A sharer whose answers never arrive is asked again a few times, then the watch gives up.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sharer_that_never_answers_is_given_up() {
    let server = FakeServer::start().await;
    let alice = sharing_client(&server, "alice").await;
    let mut bob = sharing_client(&server, "bob").await;
    let (a, b) = (alice.session, bob.session);
    bob.wait_for_mumcord_peer(a, mumcord_engine::p2p::FEATURE)
        .await;
    start_share(&alice).await;
    wait_watchable(&mut bob, a).await;
    let requests = Arc::new(AtomicUsize::new(0));
    {
        let requests = requests.clone();
        server.set_plugin_data_filter(move |data| {
            if is_signal(data, b, a, |s| matches!(s, Signal::Watch { .. })) {
                requests.fetch_add(1, Ordering::SeqCst);
                return false;
            }
            true
        });
    }
    let err = bob
        .engine
        .screen_share_watch(bob.server_id, a)
        .await
        .expect_err("no answer");
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert_eq!(
        requests.load(Ordering::SeqCst),
        4,
        "the request and three resends"
    );
}

/// Carol's hello to Bob is held back: her share shows as not watchable for him and watching
/// fails, until the hello arrives.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_share_of_someone_not_known_as_mumcord_waits_for_their_hello() {
    let server = FakeServer::start().await;
    let mut bob = sharing_client(&server, "bob").await;
    let b = bob.session;
    let hold = Arc::new(AtomicBool::new(true));
    let held = Arc::new(Mutex::new(Vec::<proto::PluginDataTransmission>::new()));
    {
        let (hold, held) = (hold.clone(), held.clone());
        server.set_plugin_data_filter(move |data| {
            let hello = data.data_id.as_deref() == Some(mumcord_engine::mumcord::DATA_ID)
                && data.sender_session != Some(b)
                && data.receiver_sessions.contains(&b);
            if hello && hold.load(Ordering::SeqCst) {
                held.lock().expect("held").push(data.clone());
                return false;
            }
            true
        });
    }
    let carol = sharing_client(&server, "carol").await;
    let c = carol.session;
    start_share(&carol).await;
    let shares = wait_shares(&mut bob, "carol's share", |s| share_of(s, c).is_some()).await;
    assert_eq!(
        share_of(&shares, c).expect("listed").blocked,
        Some(WatchBlock::PeerUnsupported)
    );
    let err = bob
        .engine
        .screen_share_watch(bob.server_id, c)
        .await
        .expect_err("not known as Mumcord");
    assert_eq!(err.message, "peerUnsupported");

    hold.store(false, Ordering::SeqCst);
    let hellos: Vec<_> = held.lock().expect("held").drain(..).collect();
    assert!(!hellos.is_empty(), "carol's hello was held");
    for hello in hellos {
        server.inject(b, MessageType::PluginDataTransmission, &hello);
    }
    wait_watchable(&mut bob, c).await;
}

/// Alice accepts Bob's request but no longer takes direct connections: watching fails with
/// the reason, the share shows it, and Alice is told Bob is not watching.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_declined_direct_connection_ends_the_watch() {
    let server = FakeServer::start().await;
    let mut alice = sharing_client(&server, "alice").await;
    let mut bob = sharing_client(&server, "bob").await;
    let (a, b) = (alice.session, bob.session);
    bob.wait_for_mumcord_peer(a, mumcord_engine::p2p::FEATURE)
        .await;
    start_share(&alice).await;
    alice
        .settings(|s| s.allow_direct_connections = Consent::No)
        .await;
    wait_watchable(&mut bob, a).await;
    let mut from_bob = record_signals(&server, b, a);
    let err = bob
        .engine
        .screen_share_watch(bob.server_id, a)
        .await
        .expect_err("declined");
    assert_eq!(err.kind, ErrorKind::DirectUnavailable);
    next_signal(&mut from_bob, "bob's unwatch", |s| *s == Signal::Unwatch).await;
    let shares = bob.engine.screen_shares(bob.server_id);
    assert!(share_of(&shares, a).expect("listed").blocked.is_some());
    wait_shares(&mut alice, "no viewers", |s| {
        share_of(s, a).is_some_and(|s| s.viewers.is_empty())
    })
    .await;
}
