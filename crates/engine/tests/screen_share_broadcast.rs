//! Screen share fan-out through the relay broadcast (spec 07, FR-7.40 – FR-7.52) on the
//! in-process fake Mumble server with an in-process relay and relay bot (`fake::relay`): the
//! share is sent once via the relay, viewers watch through it and decrypt the frames, a viewer's
//! frame-rate cap and keyframe requests reach the relay, a viewer leaving makes the sharer rekey
//! without breaking the others, and viewer reports reach the sharer. When the bot or the relay
//! refuses, the share falls back to direct copies with the reason for the notice, and when the
//! relay is lost mid-share the viewers continue on direct copies (FR-7.49). Both broadcast
//! formats run: the media profile and the old units.
//!
//! Not on FreeBSD: it always decodes in the engine, so the encoded frames (their keyframe flags
//! and count) these tests check never reach the sink there.
#![cfg(not(target_os = "freebsd"))]

mod fake;

use std::time::Duration;

use fake::FakeServer;
use fake::client::{Client, WAIT};
use fake::relay::{Bot, BotConfig, Relay};
use fake::share::{
    Sink, next_signal, record_signals, share_of, sharing_client, start_share, wait_shares,
    wait_watchable,
};
use mumcord_engine::EngineEvent;
use mumcord_engine::ErrorKind;
use mumcord_engine::mumcord::FEATURE_SCREEN_BROADCAST;
use mumcord_engine::peer::{RelayRefusal, RelayUnavailable, RelayUse};
use mumcord_engine::screen_share::signal::Signal;
use mumcord_engine::screen_share::wire::FrameHeader;
use mumcord_engine::screen_share::{
    BroadcastErrorReason, FanoutInfo, FanoutUnavailable, FanoutView, ViewerPath, WatchBlock,
};
use mumcord_engine::store::P2pMode;

/// A server with the relay and its bot, a sharer and `viewers`, everyone knowing the relay
/// and each other's Mumcord features.
struct Setup {
    server: FakeServer,
    relay: Relay,
    bot: Bot,
    sharer: Client,
    viewers: Vec<Client>,
}

async fn setup(config: BotConfig, viewers: &[&str]) -> Setup {
    let server = FakeServer::start().await;
    let relay = Relay::start().await;
    let bot = Bot::start(&server, &relay, config);
    let mut sharer = client(&server, "alice").await;
    let mut others = Vec::new();
    for name in viewers {
        others.push(client(&server, name).await);
    }
    bot.announce(&server);
    wait_relay(&mut sharer).await;
    for viewer in &mut others {
        wait_relay(viewer).await;
        sharer
            .wait_for_mumcord_peer(viewer.session, FEATURE_SCREEN_BROADCAST)
            .await;
        viewer
            .wait_for_mumcord_peer(sharer.session, mumcord_engine::p2p::FEATURE)
            .await;
    }
    Setup {
        server,
        relay,
        bot,
        sharer,
        viewers: others,
    }
}

/// A sharing client that tries direct connections before the relay, so direct copies need no
/// relay pair (the default "relay first" would ask the bot for a pair token).
async fn client(server: &FakeServer, name: &str) -> Client {
    let client = sharing_client(server, name).await;
    client.settings(|s| s.p2p_mode = P2pMode::DirectRelay).await;
    client
}

/// Waits until `client` knows a relay that offers what `check` wants.
async fn wait_relay(client: &mut Client) {
    if client.engine.relay_info(client.server_id).host.is_some() {
        return;
    }
    client
        .wait_for("the relay announcement", |e| match e {
            EngineEvent::RelayChanged(info) if info.host.is_some() => Some(()),
            _ => None,
        })
        .await;
}

/// Waits for a new relay announcement at `client` after the bot sent one.
async fn wait_announcement(client: &mut Client, mut check: impl FnMut(&Client) -> bool) {
    while !check(client) {
        client
            .wait_for("a new relay announcement", |e| {
                matches!(e, EngineEvent::RelayChanged(_)).then_some(())
            })
            .await;
    }
}

/// Waits until the own share's fan-out is one that `check` accepts.
async fn wait_fanout(
    client: &mut Client,
    mut check: impl FnMut(&FanoutInfo) -> bool,
) -> FanoutInfo {
    let server_id = client.server_id;
    let current = |c: &Client| c.engine.screen_share_fanout(server_id);
    if let Some(info) = current(client).filter(|f| check(f)) {
        return info;
    }
    loop {
        client
            .wait_for("a change of the shares", |e| {
                matches!(e, EngineEvent::ScreenSharesChanged(_)).then_some(())
            })
            .await;
        if let Some(info) = current(client).filter(|f| check(f)) {
            return info;
        }
    }
}

/// Checks `check` until it gives a value; for state that changes without an event.
async fn poll<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn watch(viewer: &mut Client, sharer: u32) {
    wait_watchable(viewer, sharer).await;
    viewer
        .engine
        .screen_share_watch(viewer.server_id, sharer)
        .await
        .expect("watching");
}

fn video(sink: &Sink) -> Vec<FrameHeader> {
    sink.encoded()
        .into_iter()
        .map(|(_, _, h)| h)
        .filter(|h| {
            matches!(
                h.kind,
                mumcord_engine::screen_share::wire::FrameKind::Video(_)
            )
        })
        .collect()
}

fn keyframes(sink: &Sink) -> usize {
    video(sink).iter().filter(|h| h.keyframe).count()
}

/// Waits until `count` more frames arrived at `sink` than now.
async fn more_frames(sink: &Sink, what: &str, count: usize) {
    let now = video(sink).len();
    sink.wait(what, |s| video(s).len() >= now + count).await;
}

/// The whole relay flow in one broadcast format (see the module documentation).
async fn fans_out_through_the_relay(media: bool) {
    let Setup {
        server,
        relay,
        bot,
        sharer: mut alice,
        viewers,
    } = setup(
        BotConfig {
            media,
            ..BotConfig::default()
        },
        &["bob", "carol"],
    )
    .await;
    let [mut bob, mut carol]: [Client; 2] = viewers.try_into().ok().expect("two viewers");
    let (id, sharer) = (alice.server_id, alice.session);
    // The start dialog shows the relay's limit before the share (FR-7.36).
    assert_eq!(alice.engine.screen_broadcast_max(id), Some(4));

    start_share(&alice).await;
    let info = wait_fanout(&mut alice, |f| f.view != FanoutView::Starting).await;
    assert_eq!(info.view, FanoutView::Relay { limit: 4 });
    assert!(info.relay_viewers.is_empty());
    assert_eq!(bot.log().requests, vec![(sharer, 4, media)]);
    assert_eq!(alice.engine.screen_broadcast_max(id), Some(4));

    let (bob_sink, carol_sink) = (Sink::install(&bob), Sink::install(&carol));
    watch(&mut bob, sharer).await;
    watch(&mut carol, sharer).await;
    relay
        .wait("frames through the relay", |l| l.delivered >= 6)
        .await;
    for (viewer, sink) in [(&bob, &bob_sink), (&carol, &carol_sink)] {
        // A viewer that joins between keyframes gets one on request, so it can start decoding.
        sink.wait("decrypted frames with a keyframe from the relay", |s| {
            let got = video(s);
            got.len() >= 3 && got.iter().any(|h| h.keyframe)
        })
        .await;
        assert_eq!(
            viewer
                .engine
                .screen_share_watch_via_relay(viewer.server_id, sharer),
            Some(true),
            "{} watches through the relay",
            viewer.name
        );
    }
    let admitted = bot.log().admits;
    assert!(admitted.contains(&bob.session) && admitted.contains(&carol.session));
    let log = relay.log();
    assert_eq!((log.publishers, log.subscribers), (1, 2));
    assert!(log.keys >= 2 && log.delivered > 0, "{log:?}");

    // Both are the sharer's viewers, on the broadcast path (FR-7.52).
    let viewers = [bob.session, carol.session];
    wait_shares(&mut alice, "both viewers", |shares| {
        share_of(shares, sharer).is_some_and(|s| viewers.iter().all(|v| s.viewers.contains(v)))
    })
    .await;
    let stats = alice.engine.screen_share_media_stats(id).expect("stats");
    for viewer in viewers {
        assert!(
            stats
                .viewers
                .iter()
                .any(|v| v.session == viewer && v.path == ViewerPath::Broadcast),
            "{viewer} on the broadcast: {:?}",
            stats.viewers
        );
    }

    // Carol reports what arrives; the sharer lists it (FR-7.52).
    let mut signals = record_signals(&server, carol.session, sharer);
    next_signal(
        &mut signals,
        "carol's report",
        |s| matches!(s, Signal::Report { fps, .. } if *fps > 0),
    )
    .await;
    let carol_session = carol.session;
    let report = poll("carol's report at the sharer", || {
        alice.engine.screen_share_fanout(id).and_then(|f| {
            f.relay_viewers
                .into_iter()
                .find(|v| v.session == carol_session && v.fps > 0)
        })
    })
    .await;
    assert!(!report.slow, "{report:?}");

    // Carol caps the frame rate; the relay learns the layer to stop at (FR-7.45, FR-7.51).
    carol
        .engine
        .screen_share_set_viewer_fps(carol.server_id, sharer, Some(5))
        .expect("frame-rate cap");
    relay.wait("carol's layers", |l| !l.layers.is_empty()).await;
    more_frames(&carol_sink, "frames at the capped rate", 3).await;

    // Bob asks for a keyframe; it goes through the relay to the sharer (issue #956).
    let (requests, before) = (relay.log().keyframe_requests, keyframes(&bob_sink));
    bob.engine
        .screen_share_request_keyframe(bob.server_id, sharer)
        .expect("keyframe request");
    relay
        .wait("bob's keyframe request", |l| l.keyframe_requests > requests)
        .await;
    bob_sink
        .wait("the requested keyframe", |s| keyframes(s) > before)
        .await;

    // Bob leaves: the bot hears of it, the sharer rekeys and carol keeps decrypting (FR-7.44).
    let keys = relay.log().keys;
    bob.engine
        .screen_share_unwatch(bob.server_id, sharer)
        .expect("unwatch");
    let bob_session = bob.session;
    bot.wait("bob kicked", |l| l.kicks.contains(&bob_session))
        .await;
    relay.wait("bob gone", |l| l.gone == 1).await;
    relay.wait("the new key for carol", |l| l.keys > keys).await;
    more_frames(&carol_sink, "frames after the rekey", 20).await;
    wait_shares(&mut alice, "bob out of the viewer list", |shares| {
        share_of(shares, sharer).is_some_and(|s| s.viewers == vec![carol_session])
    })
    .await;

    // Stopping ends the broadcast for carol too.
    alice.engine.screen_share_stop(id).expect("stop");
    wait_shares(&mut carol, "the share to end", |shares| {
        share_of(shares, sharer).is_none()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_share_fans_out_through_the_relay_in_the_media_profile() {
    fans_out_through_the_relay(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_share_fans_out_through_the_relay_in_the_old_format() {
    fans_out_through_the_relay(false).await;
}

/// The relay is lost mid-share: the sharer goes to direct copies with the reason, and the
/// viewer continues on a direct copy (FR-7.49).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn viewers_continue_directly_when_the_relay_is_lost() {
    let Setup {
        relay,
        sharer: mut alice,
        mut viewers,
        server: _server,
        bot: _bot,
    } = setup(BotConfig::default(), &["bob"]).await;
    let mut bob = viewers.remove(0);
    let (id, sharer) = (alice.server_id, alice.session);
    start_share(&alice).await;
    wait_fanout(&mut alice, |f| matches!(f.view, FanoutView::Relay { .. })).await;
    // The first key request gets lost on the way; bob asks again.
    relay.drop_key_requests(1);
    let sink = Sink::install(&bob);
    watch(&mut bob, sharer).await;
    sink.wait("frames from the relay", |s| video(s).len() >= 3)
        .await;
    assert_eq!(relay.log().dropped_key_requests, 1);
    assert_eq!(
        bob.engine
            .screen_share_watch_via_relay(bob.server_id, sharer),
        Some(true)
    );

    relay.lose();
    let info = wait_fanout(&mut alice, |f| matches!(f.view, FanoutView::Direct { .. })).await;
    assert_eq!(
        info.view,
        FanoutView::Direct {
            reason: FanoutUnavailable::Lost
        }
    );
    assert_eq!(alice.engine.screen_broadcast_max(id), None);
    let bob_server = bob.server_id;
    poll("bob on a direct copy", || {
        (bob.engine.screen_share_watch_via_relay(bob_server, sharer) == Some(false)).then_some(())
    })
    .await;
    more_frames(&sink, "direct frames after the relay was lost", 5).await;
}

/// The bot refuses the broadcast, offers none, or the relay refuses the publisher: the share
/// sends direct copies and keeps the reason for the notice (FR-7.47).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_share_falls_back_to_direct_copies() {
    let Setup {
        server,
        relay,
        bot,
        sharer: mut alice,
        mut viewers,
    } = setup(
        BotConfig {
            refuse_broadcast: Some(BroadcastErrorReason::RelayFull),
            ..BotConfig::default()
        },
        &["bob"],
    )
    .await;
    let mut bob = viewers.remove(0);
    let (id, sharer) = (alice.server_id, alice.session);

    start_share(&alice).await;
    let info = wait_fanout(&mut alice, |f| f.view != FanoutView::Starting).await;
    assert_eq!(
        info.view,
        FanoutView::Direct {
            reason: FanoutUnavailable::Refused(BroadcastErrorReason::RelayFull)
        }
    );
    assert_eq!(alice.engine.screen_broadcast_max(id), None);
    let sink = Sink::install(&bob);
    watch(&mut bob, sharer).await;
    sink.wait("direct frames", |s| video(s).len() >= 3).await;
    assert_eq!(
        bob.engine
            .screen_share_watch_via_relay(bob.server_id, sharer),
        Some(false)
    );
    alice.engine.screen_share_stop(id).expect("stop");

    // The relay refuses the publisher's bind.
    bot.config(|c| c.refuse_broadcast = None);
    relay.refuse_binds(Some("relay_full"));
    start_share(&alice).await;
    let info = wait_fanout(&mut alice, |f| f.view != FanoutView::Starting).await;
    assert_eq!(
        info.view,
        FanoutView::Direct {
            reason: FanoutUnavailable::Relay(RelayUnavailable::Refused(RelayRefusal::RelayFull))
        }
    );
    alice.engine.screen_share_stop(id).expect("stop");
    relay.refuse_binds(Some("use_not_allowed"));
    start_share(&alice).await;
    let info = wait_fanout(&mut alice, |f| f.view != FanoutView::Starting).await;
    assert_eq!(
        info.view,
        FanoutView::Direct {
            reason: FanoutUnavailable::Relay(RelayUnavailable::UseNotAllowed(
                RelayUse::ScreenShare
            ))
        }
    );
    alice.engine.screen_share_stop(id).expect("stop");
    relay.refuse_binds(None);

    // The bot announces a relay without broadcasts.
    bot.config(|c| c.broadcast = None);
    bot.announce(&server);
    wait_announcement(&mut alice, |c| c.engine.screen_broadcast_max(id).is_none()).await;
    start_share(&alice).await;
    let info = wait_fanout(&mut alice, |f| f.view != FanoutView::Starting).await;
    assert_eq!(
        info.view,
        FanoutView::Direct {
            reason: FanoutUnavailable::NotOffered
        }
    );
}

/// The bot refuses to admit a viewer: the viewer gets a direct copy while there is room
/// (FR-7.48).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_viewer_the_bot_refuses_gets_a_direct_copy() {
    let Setup {
        bot,
        sharer: mut alice,
        mut viewers,
        server: _server,
        relay: _relay,
    } = setup(
        BotConfig {
            refuse_admit: Some(BroadcastErrorReason::Denied),
            ..BotConfig::default()
        },
        &["bob", "carol"],
    )
    .await;
    let mut carol = viewers.pop().expect("carol");
    let mut bob = viewers.pop().expect("bob");
    let sharer = alice.session;
    start_share(&alice).await;
    wait_fanout(&mut alice, |f| matches!(f.view, FanoutView::Relay { .. })).await;
    let sink = Sink::install(&bob);
    watch(&mut bob, sharer).await;
    sink.wait("direct frames", |s| video(s).len() >= 3).await;
    assert_eq!(bot.log().admits, vec![bob.session]);
    assert_eq!(
        bob.engine
            .screen_share_watch_via_relay(bob.server_id, sharer),
        Some(false)
    );
    let info = alice
        .engine
        .screen_share_fanout(alice.server_id)
        .expect("fan-out");
    assert!(info.relay_viewers.is_empty(), "{info:?}");

    // A full broadcast makes the share full for the viewer.
    bot.config(|c| c.refuse_admit = Some(BroadcastErrorReason::Full));
    wait_watchable(&mut carol, sharer).await;
    let err = carol
        .engine
        .screen_share_watch(carol.server_id, sharer)
        .await
        .expect_err("the broadcast is full");
    assert_eq!(err.kind, ErrorKind::ShareFull);
}

/// The relay removes a viewer and the sharer does not move it to a direct copy: the watch ends
/// after the wait for the switch (FR-7.49), and the sharer drops it from the broadcast.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_watch_ends_when_its_broadcast_link_ends() {
    let Setup {
        relay,
        bot,
        sharer: mut alice,
        mut viewers,
        server: _server,
    } = setup(BotConfig::default(), &["bob"]).await;
    let mut bob = viewers.remove(0);
    let sharer = alice.session;
    start_share(&alice).await;
    wait_fanout(&mut alice, |f| matches!(f.view, FanoutView::Relay { .. })).await;
    let sink = Sink::install(&bob);
    watch(&mut bob, sharer).await;
    sink.wait("frames from the relay", |s| video(s).len() >= 3)
        .await;

    relay.end_subscribers("deleted");
    relay.wait("bob gone", |l| l.gone == 1).await;
    // Still watching while the sharer could move bob to a direct copy.
    assert_eq!(
        bob.engine
            .screen_share_watch_via_relay(bob.server_id, sharer),
        Some(true)
    );
    let bob_session = bob.session;
    while bob
        .engine
        .screen_share_watch_via_relay(bob.server_id, sharer)
        == Some(true)
    {
        bob.wait_for("the watch to end", |e| {
            matches!(e, EngineEvent::ScreenSharesChanged(_)).then_some(())
        })
        .await;
    }
    assert_eq!(
        bob.engine
            .screen_share_watch_via_relay(bob.server_id, sharer),
        None
    );
    bot.wait("bob kicked", |l| l.kicks.contains(&bob_session))
        .await;
    wait_shares(&mut alice, "no viewers left", |shares| {
        share_of(shares, sharer).is_some_and(|s| s.viewers.is_empty())
    })
    .await;
}

/// The relay refuses a viewer's bind: a full broadcast says so, another refusal blocks the
/// share with the relay's reason.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_relay_refuses_a_viewer() {
    let Setup {
        relay,
        sharer: mut alice,
        mut viewers,
        server: _server,
        bot: _bot,
    } = setup(BotConfig::default(), &["bob"]).await;
    let mut bob = viewers.remove(0);
    let sharer = alice.session;
    start_share(&alice).await;
    wait_fanout(&mut alice, |f| matches!(f.view, FanoutView::Relay { .. })).await;
    relay
        .wait("the publisher bound", |l| l.publishers == 1)
        .await;

    relay.refuse_binds(Some("broadcast_full"));
    wait_watchable(&mut bob, sharer).await;
    let err = bob
        .engine
        .screen_share_watch(bob.server_id, sharer)
        .await
        .expect_err("the broadcast is full");
    assert_eq!(err.kind, ErrorKind::ShareFull);

    relay.refuse_binds(Some("not_allowed"));
    bob.engine
        .screen_share_watch(bob.server_id, sharer)
        .await
        .expect_err("the relay refuses");
    let shares = bob.engine.screen_shares(bob.server_id);
    assert_eq!(
        share_of(&shares, sharer).and_then(|s| s.blocked),
        Some(WatchBlock::Relay(RelayUnavailable::Refused(
            RelayRefusal::NotAllowed
        )))
    );
    assert_eq!(relay.log().refused, 2);
}
