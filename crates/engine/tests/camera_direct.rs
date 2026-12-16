//! The own camera on a server without a relay (spec 08, FR-8.8 – FR-8.13, FR-8.47, FR-8.92 –
//! FR-8.96): Alice opens the preview with the test camera and turns it on; with no relay there
//! is no broadcast and the camera runs on the direct path alone. Bob's camera room gets her
//! tile, joins it with `cam-join`, Alice admits him locally and opens a direct camera stream
//! that plays on his tile. Pause, hiding the tile and turning off follow.

mod camera_support;
mod fake;

use camera_support::{camera, client, meet, on_air, playing, tile};
use fake::FakeServer;
use mumcord_engine::EngineEvent;
use mumcord_engine::camera::{CameraPath, CameraState, CameraViewer, TileState};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_a_relay_the_camera_reaches_a_viewer_directly() {
    let server = FakeServer::start().await;
    let mut alice = client(&server, "alice").await;
    let mut bob = client(&server, "bob").await;
    meet(&mut alice, &mut bob).await;
    assert_eq!(alice.engine.camera_unavailable(alice.server_id), None);

    alice
        .engine
        .camera_preview_start(alice.server_id)
        .expect("preview opens");
    // Opening it again is fine; a second camera on another server is not.
    alice
        .engine
        .camera_preview_start(alice.server_id)
        .expect("still the preview");
    let view = alice.engine.camera_view().expect("preview");
    assert_eq!(view.state, CameraState::Preview);
    assert!(view.broadcast.is_none());

    alice
        .engine
        .camera_turn_on(alice.server_id)
        .await
        .expect("on air without a relay");
    let view = alice.engine.camera_view().expect("on air");
    assert_eq!(view.state, CameraState::OnAir);
    assert_eq!(view.broadcast, None, "no relay, no broadcast");

    // Bob opens the room; Alice's tile joins and plays over the direct stream.
    bob.engine.camera_room_set_open(bob.server_id, true);
    tile(&mut bob, alice.session, TileState::Playing).await;
    let viewers = camera(&mut alice, "Bob among the viewers", |v| {
        !v.viewers.is_empty()
    })
    .await
    .viewers;
    assert_eq!(
        viewers,
        [CameraViewer {
            session: bob.session,
            path: CameraPath::Direct
        }]
    );

    // A pause reaches the tile.
    alice.engine.camera_set_paused(alice.server_id, true);
    assert!(alice.engine.camera_view().expect("on air").paused);
    let alice_session = alice.session;
    bob.wait_for("the paused tile", |e| match e {
        EngineEvent::CameraRoomChanged(room)
            if room
                .tiles
                .iter()
                .any(|t| t.sharer == alice_session && t.paused) =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    alice.engine.camera_set_paused(alice.server_id, false);

    // Off: the tile goes away.
    alice.engine.camera_turn_off(alice.server_id);
    assert_eq!(alice.engine.camera_view(), None);
    bob.wait_for("the tile gone", |e| match e {
        EngineEvent::CameraRoomChanged(room)
            if room.tiles.iter().all(|t| t.sharer != alice_session) =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
}

/// Steering a tile: the sender encodes and the viewer decodes VP9, which needs libvpx.
#[cfg(feature = "vp9")]
mod steering {
    use std::sync::{Arc, Mutex};

    use mumcord_engine::ServerId;
    use mumcord_engine::camera::{TileQuality, TileState};
    use mumcord_engine::screen_share::wire::{Codec, Frame};
    use mumcord_engine::screen_share::{I420Frame, ScreenFrameSink, ViewerPath};

    use crate::camera_support::{client, meet, on_air, tile};
    use crate::fake::{self, FakeServer};

    /// What a frame sink saw, by sharer: the height of every frame, encoded or decoded, and the
    /// codec of each decoded one. FreeBSD always decodes in the engine, so its sink gets only
    /// decoded pictures.
    #[derive(Default)]
    struct Seen {
        heights: Mutex<Vec<(u32, u32)>>,
        decoded: Mutex<Vec<(u32, Codec)>>,
    }

    impl ScreenFrameSink for Seen {
        fn on_encoded(&self, _server: ServerId, sharer: u32, frame: &Frame) {
            self.heights
                .lock()
                .expect("lock")
                .push((sharer, u32::from(frame.header.height)));
        }

        fn on_decoded(&self, _server: ServerId, sharer: u32, codec: Codec, frame: &I420Frame) {
            self.heights
                .lock()
                .expect("lock")
                .push((sharer, frame.height()));
            self.decoded.lock().expect("lock").push((sharer, codec));
        }
    }

    /// Waits (polling the sink, which has no events) until `check` holds.
    async fn until(what: &str, mut check: impl FnMut() -> bool) {
        let deadline = tokio::time::Instant::now() + fake::client::WAIT;
        while !check() {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for {what}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_viewer_steers_size_quality_and_decoding_of_a_tile() {
        let server = FakeServer::start().await;
        let seen = Arc::new(Seen::default());
        let mut alice = client(&server, "alice").await;
        let mut bob = client(&server, "bob").await;
        // The sink applies to cameras bound afterwards, so it is set before Bob watches.
        bob.engine.camera_set_frame_sink(seen.clone());
        meet(&mut alice, &mut bob).await;
        on_air(&alice).await;
        bob.engine.camera_room_set_open(bob.server_id, true);
        tile(&mut bob, alice.session, TileState::Playing).await;
        let sharer = alice.session;
        assert_eq!(
            bob.engine.camera_tile_path(bob.server_id, sharer),
            Some(ViewerPath::Direct)
        );
        assert_eq!(bob.engine.camera_tile_path(bob.server_id, 999), None);

        // Frames reach the sink; no tile height yet: the usual 360p.
        until("camera frames", || {
            seen.heights
                .lock()
                .expect("lock")
                .iter()
                .any(|&(s, h)| s == sharer && h == 360)
        })
        .await;

        // A small tile: the sender follows its `want` (sent on the next tick) with a smaller size.
        bob.engine
            .camera_tile_set_height(bob.server_id, sharer, 180);
        until("frames at the tile height", || {
            seen.heights
                .lock()
                .expect("lock")
                .iter()
                .any(|&(s, h)| s == sharer && h == 180)
        })
        .await;

        // Best asks for 720p whatever the tile size; Data saver caps the frame rate.
        bob.engine
            .camera_tile_set_quality(bob.server_id, sharer, TileQuality::Best);
        until("frames at 720p", || {
            seen.heights
                .lock()
                .expect("lock")
                .iter()
                .any(|&(s, h)| s == sharer && h == 720)
        })
        .await;
        bob.engine
            .camera_tile_set_quality(bob.server_id, sharer, TileQuality::DataSaver);
        let room = bob.engine.camera_room(bob.server_id);
        let shown = room
            .tiles
            .iter()
            .find(|t| t.sharer == sharer)
            .expect("tile");
        assert_eq!(shown.quality, TileQuality::DataSaver);
        assert!(shown.data_saver);

        // Decoding in the engine: the sink gets pictures instead of encoded frames.
        bob.engine
            .camera_set_decode_codecs(&[Codec::Vp9, Codec::Av1]);
        bob.engine.camera_request_keyframe(bob.server_id, sharer);
        until("decoded camera pictures", || {
            seen.decoded
                .lock()
                .expect("lock")
                .iter()
                .any(|&(s, _)| s == sharer)
        })
        .await;
        alice.engine.camera_turn_off(alice.server_id);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hiding_the_tile_leaves_the_camera_and_closing_the_room_resets_it() {
    let server = FakeServer::start().await;
    let (mut alice, mut bob) = playing(&server).await;
    let sharer = alice.session;

    // Hide video: `cam-leave` removes Bob from the viewers.
    bob.engine
        .camera_tile_set_hidden(bob.server_id, sharer, true);
    tile(&mut bob, sharer, TileState::Hidden).await;
    camera(&mut alice, "Bob gone from the viewers", |v| {
        v.viewers.is_empty()
    })
    .await;
    assert_eq!(bob.engine.camera_tile_path(bob.server_id, sharer), None);

    // Closing the room resets the choice: the tile is no longer hidden.
    bob.engine.camera_room_set_open(bob.server_id, false);
    let room = bob.engine.camera_room(bob.server_id);
    assert!(!room.open);
    assert!(room.tiles.iter().all(|t| !t.hidden));
    alice.engine.camera_turn_off(alice.server_id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tiles_the_app_does_not_want_download_nothing_until_asked() {
    let server = FakeServer::start().await;
    let mut alice = client(&server, "alice").await;
    let mut bob = client(&server, "bob").await;
    bob.engine.camera_set_tiles_wanted_by_default(false);
    meet(&mut alice, &mut bob).await;
    on_air(&alice).await;
    let sharer = alice.session;
    bob.engine.camera_room_set_open(bob.server_id, true);
    // An unwanted tile counts as not shown, without the user's "Video hidden".
    tile(&mut bob, sharer, TileState::Hidden).await;
    let room = bob.engine.camera_room(bob.server_id);
    assert!(room.tiles.iter().all(|t| !t.hidden));
    assert!(
        alice
            .engine
            .camera_view()
            .expect("on air")
            .viewers
            .is_empty()
    );

    bob.engine
        .camera_tile_set_wanted(bob.server_id, sharer, true);
    tile(&mut bob, sharer, TileState::Playing).await;
    camera(&mut alice, "Bob among the viewers", |v| {
        !v.viewers.is_empty()
    })
    .await;

    // Hidden videos (the strip is hidden) let go of every camera.
    bob.engine
        .camera_room_set_videos_hidden(bob.server_id, true);
    camera(&mut alice, "Bob gone from the viewers", |v| {
        v.viewers.is_empty()
    })
    .await;
    assert!(bob.engine.camera_room(bob.server_id).videos_hidden);
    alice.engine.camera_turn_off(alice.server_id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn blocking_ends_the_direct_stream_on_both_sides() {
    let server = FakeServer::start().await;
    let (mut alice, mut bob) = playing(&server).await;

    // Alice blocks Bob: his direct stream and admission end.
    alice
        .engine
        .block_session(alice.server_id, bob.session)
        .expect("blocked");
    camera(&mut alice, "Bob gone from the viewers", |v| {
        v.viewers.is_empty()
    })
    .await;
    // His tile no longer plays; his joins are dropped as long as he is blocked.
    let sharer = alice.session;
    bob.wait_for("the tile to stop playing", |e| match e {
        EngineEvent::CameraRoomChanged(room)
            if room
                .tiles
                .iter()
                .any(|t| t.sharer == sharer && t.state != TileState::Playing) =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    alice.engine.camera_turn_off(alice.server_id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_blocked_camera_has_no_tile() {
    let server = FakeServer::start().await;
    let (alice, mut bob) = playing(&server).await;
    let sharer = alice.session;
    bob.engine
        .block_session(bob.server_id, sharer)
        .expect("blocked");
    bob.wait_for("the tile gone", |e| match e {
        EngineEvent::CameraRoomChanged(room) if room.tiles.iter().all(|t| t.sharer != sharer) => {
            Some(())
        }
        _ => None,
    })
    .await;
    assert_eq!(bob.engine.camera_tile_path(bob.server_id, sharer), None);
}
