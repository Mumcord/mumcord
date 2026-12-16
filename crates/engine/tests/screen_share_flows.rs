//! Screen sharing between engines on the in-process fake Mumble server: starting and stopping a
//! share, announcing it to the channel, watching it over a loopback direct connection, pausing
//! and the Quality menu, and what ends watching (unwatch, leaving the channel or the server).

mod fake;

use fake::FakeServer;
use fake::share::{
    PREFS, inject_signal, is_signal, live, share_of, sharing_client, start_share, wait_shares,
    wait_watchable,
};
use mumcord_engine::ErrorKind;
use mumcord_engine::peer::RelayUnavailable;
use mumcord_engine::screen_share::signal::Signal;
use mumcord_engine::screen_share::{QualityPrefs, WatchBlock};
use mumcord_engine::store::{Consent, P2pMode, ScreenFps, ScreenResolution};

/// Alice shares, Bob sees it live with nobody watching, watches it and gets frames that start
/// with a keyframe; Alice sees Bob in her viewer list. Stopping ends the share for Bob.
// Encoding and decoding the frames needs libvpx. FreeBSD always decodes in the engine, so the
// encoded frames this test checks never reach the sink there.
#[cfg(all(feature = "vp9", not(target_os = "freebsd")))]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_share_is_announced_watched_and_stopped() {
    use fake::share::Sink;

    let server = FakeServer::start().await;
    let alice = sharing_client(&server, "alice").await;
    let mut bob = sharing_client(&server, "bob").await;
    let sink = Sink::install(&bob);
    bob.wait_for_mumcord_peer(alice.session, mumcord_engine::p2p::FEATURE)
        .await;

    start_share(&alice).await;
    let own = alice.engine.screen_shares(alice.server_id);
    let mine = share_of(&own, alice.session).expect("own share listed");
    assert!(mine.blocked.is_none() && mine.viewers.is_empty() && !mine.paused);

    wait_watchable(&mut bob, alice.session).await;
    bob.engine
        .screen_share_watch(bob.server_id, alice.session)
        .await
        .expect("watching");
    sink.wait("a keyframe from alice", |s| {
        s.encoded()
            .first()
            .is_some_and(|(_, sharer, h)| *sharer == alice.session && h.keyframe)
    })
    .await;
    let (alice_session, bob_session) = (alice.session, bob.session);
    let mut alice = alice;
    wait_shares(&mut alice, "bob in the viewer list", |shares| {
        share_of(shares, alice_session).is_some_and(|s| s.viewers == vec![bob_session])
    })
    .await;
    wait_shares(&mut bob, "the viewer list at bob", |shares| {
        share_of(shares, alice_session).is_some_and(|s| s.viewers == vec![bob_session])
    })
    .await;

    alice
        .engine
        .screen_share_stop(alice.server_id)
        .expect("stopped");
    assert!(alice.engine.screen_shares(alice.server_id).is_empty());
    wait_shares(&mut bob, "the share to end", |shares| {
        share_of(shares, alice_session).is_none()
    })
    .await;
    // Stopping without a share is no error.
    alice
        .engine
        .screen_share_stop(alice.server_id)
        .expect("nothing to stop");
}

/// Pausing and the Quality menu change the running share; without a share they fail.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pause_and_quality_change_the_running_share() {
    let server = FakeServer::start().await;
    let mut alice = sharing_client(&server, "alice").await;
    let mut bob = sharing_client(&server, "bob").await;
    bob.wait_for_mumcord_peer(alice.session, mumcord_engine::p2p::FEATURE)
        .await;
    let id = alice.server_id;

    let err = alice
        .engine
        .screen_share_set_paused(id, true)
        .expect_err("no share yet");
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(alice.engine.screen_share_set_quality(id, PREFS).is_err());
    assert!(alice.engine.screen_share_choice(id).is_none());

    start_share(&alice).await;
    assert_eq!(alice.engine.screen_share_choice(id), Some(PREFS));
    let again = alice
        .engine
        .screen_share_start(id, false, Some(PREFS), None)
        .await
        .expect_err("one share per server");
    assert_eq!(again.kind, ErrorKind::InvalidInput);

    alice
        .engine
        .screen_share_set_paused(id, true)
        .expect("paused");
    let alice_session = alice.session;
    wait_shares(&mut bob, "the share paused", |shares| {
        share_of(shares, alice_session).is_some_and(|s| s.paused)
    })
    .await;
    wait_shares(&mut alice, "the own share paused", |shares| {
        share_of(shares, alice_session).is_some_and(|s| s.paused)
    })
    .await;
    alice
        .engine
        .screen_share_set_paused(id, false)
        .expect("resumed");
    wait_shares(&mut bob, "the share resumed", |shares| {
        share_of(shares, alice_session).is_some_and(|s| !s.paused)
    })
    .await;

    let lower = QualityPrefs {
        resolution: ScreenResolution::P1080,
        fps: ScreenFps::Fps30,
        ..PREFS
    };
    alice
        .engine
        .screen_share_set_quality(id, lower)
        .expect("quality set");
    assert_eq!(alice.engine.screen_share_choice(id), Some(lower));
}

/// Watching someone who does not share, or someone in another channel, fails cleanly.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn watching_needs_a_share_in_the_own_channel() {
    let server = FakeServer::start().await;
    let alice = sharing_client(&server, "alice").await;
    let mut bob = sharing_client(&server, "bob").await;
    bob.wait_for_mumcord_peer(alice.session, mumcord_engine::p2p::FEATURE)
        .await;

    let err = bob
        .engine
        .screen_share_watch(bob.server_id, alice.session)
        .await
        .expect_err("alice shares nothing");
    assert_eq!(err.kind, ErrorKind::NotFound);
    let err = bob
        .engine
        .screen_share_watch(bob.server_id, 999)
        .await
        .expect_err("nobody");
    assert_eq!(err.kind, ErrorKind::InvalidInput);
    assert_eq!(
        bob.engine
            .screen_share_request_keyframe(bob.server_id, alice.session)
            .expect_err("not watching")
            .kind,
        ErrorKind::NotFound
    );
    // Unwatching what is not watched is quiet.
    bob.engine
        .screen_share_unwatch(bob.server_id, alice.session)
        .expect("nothing to unwatch");
}

/// Bob watches Alice with VP9 decoded in Rust and his own frame-rate cap; Alice's stats list
/// him as a direct viewer, her encoder, thumbnail and start preview are there, and a share
/// without an encoder switch has nothing to undo.
// Encoding and decoding the frames needs libvpx.
#[cfg(feature = "vp9")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_watched_share_decodes_here_and_reports_its_viewers() {
    use fake::share::Sink;
    use mumcord_engine::screen_share::ViewerPath;
    use mumcord_engine::screen_share::wire::Codec;
    use mumcord_engine::store::ScreenCodec;

    let server = FakeServer::start().await;
    let alice = sharing_client(&server, "alice").await;
    let mut bob = sharing_client(&server, "bob").await;
    let sink = Sink::install(&bob);
    bob.wait_for_mumcord_peer(alice.session, mumcord_engine::p2p::FEATURE)
        .await;
    let id = alice.server_id;
    assert!(alice.engine.screen_share_media_stats(id).is_none());
    assert!(alice.engine.screen_share_thumbnail(id).is_none());

    start_share(&alice).await;
    wait_watchable(&mut bob, alice.session).await;
    bob.engine
        .screen_share_watch(bob.server_id, alice.session)
        .await
        .expect("watching");
    // Watching twice is the same watch.
    bob.engine
        .screen_share_watch(bob.server_id, alice.session)
        .await
        .expect("still watching");
    bob.engine
        .screen_share_set_decode_codecs(bob.server_id, alice.session, &[Codec::Vp9])
        .expect("decode here");
    bob.engine
        .screen_share_set_viewer_fps(bob.server_id, alice.session, Some(10))
        .expect("frame-rate cap");
    bob.engine
        .screen_share_request_keyframe(bob.server_id, alice.session)
        .expect("keyframe asked");
    bob.engine
        .person_set_share_volume(bob.server_id, alice.session, 50)
        .expect("share volume");
    sink.wait("a decoded picture", |s| {
        s.decoded().iter().any(|(sharer, codec, w, h)| {
            *sharer == alice.session && *codec == Codec::Vp9 && *w > 0 && *h > 0
        })
    })
    .await;

    let bob_session = bob.session;
    // Bob's pictures came over the stream, so Alice's media hub serves him.
    let stats = alice.engine.screen_share_media_stats(id).expect("stats");
    let viewer = stats
        .viewers
        .iter()
        .find(|v| v.session == bob_session)
        .expect("bob");
    assert_eq!(viewer.path, ViewerPath::Direct);
    assert!(alice.engine.screen_share_encoder(id).is_some());
    assert!(alice.engine.screen_share_thumbnail(id).is_some());
    let preview = alice
        .engine
        .screen_share_preview(id, PREFS, ScreenCodec::Vp9);
    assert!(preview.width > 0 && preview.fps > 0);
    assert_eq!(
        alice.engine.screen_broadcast_max(id),
        None,
        "no relay, no broadcast"
    );
    assert_eq!(
        alice
            .engine
            .screen_share_undo_encoder_switch(id)
            .expect_err("nothing to undo")
            .kind,
        ErrorKind::InvalidInput
    );

    bob.engine
        .screen_share_unwatch(bob.server_id, alice.session)
        .expect("unwatched");
    let mut alice = alice;
    let alice_session = alice.session;
    wait_shares(&mut alice, "bob gone from the viewers", |shares| {
        share_of(shares, alice_session).is_some_and(|s| s.viewers.is_empty())
    })
    .await;
    assert!(
        bob.engine
            .screen_share_set_viewer_fps(bob.server_id, alice_session, None)
            .is_err()
    );
}

/// A viewer that leaves the channel or the server drops out of the viewer list; the sharer
/// moving away ends the share for those left behind, and a newcomer to the sharer's new
/// channel gets the share announced.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn moving_and_leaving_end_watching_and_sharing() {
    let server = FakeServer::start().await;
    let mut alice = sharing_client(&server, "alice").await;
    let mut bob = sharing_client(&server, "bob").await;
    let mut carol = sharing_client(&server, "carol").await;
    let (a, b, c) = (alice.session, bob.session, carol.session);
    bob.wait_for_mumcord_peer(a, mumcord_engine::p2p::FEATURE)
        .await;
    carol
        .wait_for_mumcord_peer(a, mumcord_engine::p2p::FEATURE)
        .await;

    start_share(&alice).await;
    for viewer in [&mut bob, &mut carol] {
        wait_watchable(viewer, a).await;
        viewer
            .engine
            .screen_share_watch(viewer.server_id, a)
            .await
            .expect("watching");
    }
    wait_shares(&mut alice, "two viewers", |shares| {
        share_of(shares, a).is_some_and(|s| s.viewers == vec![b, c])
    })
    .await;

    // Bob goes to another channel: he no longer sees the share, Alice loses him as a viewer.
    bob.engine.join_channel(bob.server_id, 1).expect("moved");
    wait_shares(&mut bob, "no shares in the new channel", <[_]>::is_empty).await;
    wait_shares(&mut alice, "bob left the viewers", |shares| {
        share_of(shares, a).is_some_and(|s| s.viewers == vec![c])
    })
    .await;

    // Carol leaves the server.
    carol.engine.disconnect(carol.server_id);
    wait_shares(&mut alice, "carol left the viewers", |shares| {
        share_of(shares, a).is_some_and(|s| s.viewers.is_empty())
    })
    .await;

    // Alice follows Bob: her share ends with the move, and Bob sees nothing.
    alice
        .engine
        .join_channel(alice.server_id, 1)
        .expect("moved");
    wait_shares(&mut alice, "the share ended by the move", <[_]>::is_empty).await;
    assert!(alice.engine.screen_share_choice(alice.server_id).is_none());

    // A new share in the channel reaches Bob, who is already there.
    start_share(&alice).await;
    wait_watchable(&mut bob, a).await;
}

/// Watching is blocked by the user's own settings: P2P off, no consent to direct connections,
/// or only the relay that this server does not have. Starting a share is blocked the same way.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_own_p2p_settings_block_watching_and_sharing() {
    let server = FakeServer::start().await;
    let alice = sharing_client(&server, "alice").await;
    let mut bob = sharing_client(&server, "bob").await;
    let a = alice.session;
    bob.wait_for_mumcord_peer(a, mumcord_engine::p2p::FEATURE)
        .await;
    start_share(&alice).await;
    wait_watchable(&mut bob, a).await;

    let cases = [
        (P2pMode::Off, Consent::Yes, WatchBlock::P2pOff, "p2pOff"),
        (
            P2pMode::DirectOnly,
            Consent::No,
            WatchBlock::ConsentOff,
            "consentOff",
        ),
        (
            P2pMode::RelayOnly,
            Consent::Yes,
            WatchBlock::Relay(RelayUnavailable::NoRelay),
            "relayUnavailable",
        ),
    ];
    for (mode, consent, block, code) in cases {
        bob.settings(|s| {
            s.p2p_mode = mode;
            s.allow_direct_connections = consent;
        })
        .await;
        let shares = bob.engine.screen_shares(bob.server_id);
        assert_eq!(share_of(&shares, a).expect("listed").blocked, Some(block));
        let err = bob
            .engine
            .screen_share_watch(bob.server_id, a)
            .await
            .expect_err("blocked");
        assert_eq!(
            (err.kind, err.message.as_str()),
            (ErrorKind::DirectUnavailable, code)
        );
        assert_eq!(bob.engine.screen_share_block(bob.server_id), Some(block));
        let err = bob
            .engine
            .screen_share_start(bob.server_id, false, Some(PREFS), None)
            .await
            .expect_err("start blocked");
        assert_eq!(err.kind, ErrorKind::DirectUnavailable);
    }
}

/// Answers other than "Accept": a full share, one that needs a newer Mumcord, and a sharer
/// that ended their share before answering. Bob's requests are answered by the test.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_watch_request_can_be_refused() {
    let server = FakeServer::start().await;
    let alice = sharing_client(&server, "alice").await;
    let mut bob = sharing_client(&server, "bob").await;
    let (a, b) = (alice.session, bob.session);
    bob.wait_for_mumcord_peer(a, mumcord_engine::p2p::FEATURE)
        .await;
    // Alice's engine shares nothing: her answers never reach Bob, the test answers for her.
    server.set_plugin_data_filter(move |data| !is_signal(data, a, b, |_| true));

    for (answer, kind) in [
        (Signal::Full, ErrorKind::ShareFull),
        (Signal::NeedsUpdate, ErrorKind::NeedsUpdate),
        (
            Signal::Share {
                live: false,
                paused: false,
                sound: false,
                kind: None,
                elapsed_ms: 0,
            },
            ErrorKind::NotFound,
        ),
    ] {
        inject_signal(&server, a, b, &live());
        wait_watchable(&mut bob, a).await;
        let watch = bob.engine.screen_share_watch(bob.server_id, a);
        let answer_it = async {
            // The request has to be on its way before the answer means anything.
            tokio::task::yield_now().await;
            inject_signal(&server, a, b, &answer);
        };
        let (watched, ()) = tokio::join!(watch, answer_it);
        assert_eq!(watched.expect_err("refused").kind, kind, "{answer:?}");
    }
}

/// The sound switch of a share without a sound source keeps it silent, "Which app's sound?"
/// is only answered when asked, and a viewer has sound stats only for a share it watches.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sound_controls_follow_the_share() {
    let server = FakeServer::start().await;
    let mut alice = sharing_client(&server, "alice").await;
    let mut bob = sharing_client(&server, "bob").await;
    let (a, id) = (alice.session, alice.server_id);
    bob.wait_for_mumcord_peer(a, mumcord_engine::p2p::FEATURE)
        .await;
    assert!(
        alice.engine.screen_share_set_sound(id, true).is_err(),
        "no share"
    );

    start_share(&alice).await;
    alice
        .engine
        .screen_share_set_sound(id, true)
        .expect("sound on");
    let shares = wait_shares(&mut alice, "the switch on", |s| {
        share_of(s, a).is_some_and(|s| !s.sound_status.off)
    })
    .await;
    // The test pattern brings no sound, so switching it on cannot make the share audible.
    assert!(!share_of(&shares, a).expect("own").sound);
    alice
        .engine
        .screen_share_set_sound(id, false)
        .expect("sound off");
    wait_shares(&mut alice, "the switch off", |s| {
        share_of(s, a).is_some_and(|s| s.sound_status.off && !s.sound)
    })
    .await;
    assert_eq!(
        alice
            .engine
            .screen_share_choose_sound(id, None)
            .expect_err("nothing asked")
            .kind,
        ErrorKind::InvalidInput
    );

    assert!(
        bob.engine
            .screen_share_sound_stats(bob.server_id, a)
            .is_none()
    );
    wait_watchable(&mut bob, a).await;
    bob.engine
        .screen_share_watch(bob.server_id, a)
        .await
        .expect("watching");
    let stats = bob
        .engine
        .screen_share_sound_stats(bob.server_id, a)
        .expect("watching has stats");
    assert_eq!(stats.packets, 0, "a silent share sends no sound");
    bob.engine.screen_share_set_sound_level(0.5);
}
