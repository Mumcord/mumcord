//! The stop rules of the own camera (spec 08, FR-8.7, FR-8.21 – FR-8.24, FR-8.49, FR-8.50) on
//! a server without a relay: leaving the channel, leaving voice, the screen lock, an unplugged
//! camera, a lost connection, a P2P mode that leaves no path, and quitting; and a viewer who
//! moves away or leaves is removed from the viewers.

mod camera_support;
mod fake;

use std::time::Duration;

use camera_support::{camera, client, meet, on_air, playing, with_mode};
use fake::FakeServer;
use fake::client::Client;
use mumcord_camera::TestCameraMode;
use mumcord_engine::EngineEvent;
use mumcord_engine::camera::{CameraError, CameraFailure, CameraState, CameraView, StopReason};
use mumcord_engine::store::{Consent, P2pMode};

/// The camera's next off view.
async fn off(client: &mut Client, what: &str) -> CameraView {
    camera(client, what, |v| v.state == CameraState::Off).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn leaving_the_channel_or_voice_turns_the_camera_off() {
    let server = FakeServer::start().await;
    let mut alice = client(&server, "alice").await;
    on_air(&alice).await;
    alice
        .engine
        .join_channel(alice.server_id, 1)
        .expect("moves to Lobby");
    let view = off(&mut alice, "the camera off after the move").await;
    assert_eq!(view.error, None, "the user's own action carries no notice");
    assert_eq!(alice.engine.camera_view(), None);

    on_air(&alice).await;
    alice.engine.leave_voice();
    off(&mut alice, "the camera off after leaving voice").await;
    assert_eq!(alice.engine.camera_view(), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_screen_lock_turns_the_camera_off_only_when_the_setting_says_so() {
    let server = FakeServer::start().await;
    let alice = client(&server, "alice").await;
    alice.settings(|s| s.camera_off_on_lock = false).await;
    on_air(&alice).await;
    alice.engine.camera_screen_locked();
    assert_eq!(
        alice.engine.camera_view().map(|v| v.state),
        Some(CameraState::OnAir),
        "the setting is off"
    );
    // Without the debug hook the test command does nothing.
    assert!(!alice.engine.camera_test_lock_screen());

    alice.settings(|s| s.camera_off_on_lock = true).await;
    alice.engine.camera_screen_locked();
    assert_eq!(alice.engine.camera_view(), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unplugged_camera_turns_off_with_the_device_notice() {
    let server = FakeServer::start().await;
    let mut alice = with_mode(
        &server,
        "alice",
        TestCameraMode::UnplugAfter(Duration::from_millis(300)),
    )
    .await;
    on_air(&alice).await;
    let view = off(&mut alice, "the camera off on the session tick").await;
    assert_eq!(
        view.error,
        Some(CameraFailure::Camera(CameraError::DeviceGone))
    );
    assert_eq!(
        StopReason::DeviceLost(mumcord_engine::camera::SendEnded::DeviceGone).failure(),
        view.error
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_p2p_mode_without_any_path_turns_the_camera_off() {
    let server = FakeServer::start().await;
    let mut alice = client(&server, "alice").await;
    assert_eq!(alice.engine.camera_unavailable(alice.server_id), None);
    on_air(&alice).await;

    alice.settings(|s| s.p2p_mode = P2pMode::Off).await;
    let view = off(&mut alice, "the camera off without a path").await;
    assert_eq!(view.error, Some(CameraFailure::RelayDown));
    assert!(alice.engine.camera_unavailable(alice.server_id).is_some());

    // The preview still opens, but Turn on has no path: the camera stays in the preview.
    alice
        .engine
        .camera_preview_start(alice.server_id)
        .expect("preview opens");
    assert_eq!(
        alice.engine.camera_turn_on(alice.server_id).await,
        Err(CameraFailure::Mode)
    );
    let view = alice.engine.camera_view().expect("still the preview");
    assert_eq!(view.state, CameraState::Preview);
    assert_eq!(view.error, Some(CameraFailure::Mode));
    alice.engine.camera_turn_off(alice.server_id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn turned_off_direct_connections_leave_no_path() {
    let server = FakeServer::start().await;
    let mut alice = client(&server, "alice").await;
    alice
        .settings(|s| s.allow_direct_connections = Consent::No)
        .await;
    alice
        .wait_for("the availability change", |e| match e {
            EngineEvent::CameraAvailabilityChanged(Some(_)) => Some(()),
            _ => None,
        })
        .await;
    alice
        .engine
        .camera_preview_start(alice.server_id)
        .expect("preview opens");
    assert_eq!(
        alice.engine.camera_turn_on(alice.server_id).await,
        Err(CameraFailure::Mode)
    );
    // Turning on is only possible from the preview.
    assert_eq!(
        alice.engine.camera_turn_on(alice.server_id + 1).await,
        Err(CameraFailure::Busy)
    );
    alice.engine.camera_turn_off(alice.server_id);
    assert_eq!(alice.engine.camera_view(), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lost_connection_or_quitting_turns_the_camera_off() {
    let server = FakeServer::start().await;
    let (mut alice, mut bob) = playing(&server).await;
    let bob_session = bob.session;

    // A viewer who moves to another channel is removed from the viewers.
    bob.engine
        .join_channel(bob.server_id, 2)
        .expect("moves to Games");
    camera(&mut alice, "Bob gone from the viewers", |v| {
        v.viewers.iter().all(|x| x.session != bob_session)
    })
    .await;
    bob.wait_for("the room emptied after the move", |e| match e {
        EngineEvent::CameraRoomChanged(room) if room.tiles.is_empty() => Some(()),
        _ => None,
    })
    .await;

    // Alice is kicked; once she is back, the session starts afresh and her camera is off.
    server.kick(alice.session, "test");
    alice
        .wait_for("the lost connection", |e| match e {
            EngineEvent::StateChanged(mumcord_engine::ConnState::Disconnected { .. }) => Some(()),
            _ => None,
        })
        .await;
    alice
        .engine
        .connect(alice.server_id, None)
        .expect("reconnect");
    alice
        .wait_for("the login", |e| match e {
            EngineEvent::ServerSynced(_) => Some(()),
            _ => None,
        })
        .await;
    assert_eq!(alice.engine.camera_view(), None);

    // Bob quits while on air: off goes out before the connections drain.
    let mut carol = client(&server, "carol").await;
    meet(&mut bob, &mut carol).await;
    bob.engine
        .join_channel(bob.server_id, 0)
        .expect("back to the root");
    carol
        .engine
        .join_channel(carol.server_id, 0)
        .expect("in the root");
    // The server's echo of Bob's move ends his own camera (FR-8.21); going on air before it
    // arrives races with that stop and the turn-on finds no preview (`Busy`).
    bob.wait_for("Bob's own move to the root", |e| match e {
        EngineEvent::UserUpserted(u) if u.session == bob_session && u.channel_id == 0 => Some(()),
        _ => None,
    })
    .await;
    on_air(&bob).await;
    bob.engine.shutdown().await;
    assert_eq!(bob.engine.camera_view(), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_viewer_who_leaves_the_server_is_removed() {
    let server = FakeServer::start().await;
    let (mut alice, bob) = playing(&server).await;
    let bob_session = bob.session;
    server.kick(bob_session, "test");
    camera(&mut alice, "Bob gone from the viewers", |v| {
        v.viewers.iter().all(|x| x.session != bob_session)
    })
    .await;
    alice.engine.camera_turn_off(alice.server_id);
}
