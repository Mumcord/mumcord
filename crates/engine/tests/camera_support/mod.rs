//! Camera helpers for the integration tests against the fake server (tests/fake): clients
//! with the test camera that agreed to direct connections, and waits for the own camera view
//! and for camera tiles.
#![allow(dead_code)]

use std::sync::Arc;

use crate::fake::FakeServer;
use crate::fake::client::Client;
use mumcord_camera::{TestCamera, TestCameraMode};
use mumcord_engine::EngineEvent;
use mumcord_engine::camera::{CameraView, TileState};
use mumcord_engine::store::Consent;

/// A client that agreed to direct connections, with the test camera.
pub async fn client(server: &FakeServer, name: &str) -> Client {
    with_mode(server, name, TestCameraMode::Present).await
}

/// [`client`] with the test camera in `mode`.
pub async fn with_mode(server: &FakeServer, name: &str, mode: TestCameraMode) -> Client {
    let mut client = Client::new(name).await;
    client
        .settings(|s| s.allow_direct_connections = Consent::Yes)
        .await;
    client
        .engine
        .camera_set_backend(Arc::new(TestCamera::new(mode)));
    client.connect(server).await;
    client
}

/// The next own camera view.
pub async fn camera(
    client: &mut Client,
    what: &str,
    pick: impl Fn(&CameraView) -> bool,
) -> CameraView {
    client
        .wait_for(what, |e| match e {
            EngineEvent::CameraChanged(view) if pick(view) => Some(view.clone()),
            _ => None,
        })
        .await
}

/// Waits until the tile of `sharer` in the camera room is in `state`.
pub async fn tile(client: &mut Client, sharer: u32, state: TileState) {
    let server = client.server_id;
    if client
        .engine
        .camera_room(server)
        .tiles
        .iter()
        .any(|t| t.sharer == sharer && t.state == state)
    {
        return;
    }
    client
        .wait_for("the camera tile", |e| match e {
            EngineEvent::CameraRoomChanged(room)
                if room
                    .tiles
                    .iter()
                    .any(|t| t.sharer == sharer && t.state == state) =>
            {
                Some(())
            }
            _ => None,
        })
        .await;
}

/// Waits until both have each other's camera feature.
pub async fn meet(a: &mut Client, b: &mut Client) {
    let feature = mumcord_engine::camera::signal::FEATURE;
    a.wait_for_mumcord_peer(b.session, feature).await;
    b.wait_for_mumcord_peer(a.session, feature).await;
}

/// Opens the preview and turns the camera on.
pub async fn on_air(client: &Client) {
    client
        .engine
        .camera_preview_start(client.server_id)
        .expect("preview opens");
    client
        .engine
        .camera_turn_on(client.server_id)
        .await
        .expect("on air");
}

/// Bob opens the camera room and waits until Alice's camera plays and Alice admitted him.
pub async fn watch(alice: &mut Client, bob: &mut Client) {
    bob.engine.camera_room_set_open(bob.server_id, true);
    tile(bob, alice.session, TileState::Playing).await;
    let bob_session = bob.session;
    camera(alice, "Bob among the viewers", |v| {
        v.viewers.iter().any(|x| x.session == bob_session)
    })
    .await;
}

/// Alice on air without a relay, Bob's tile of her camera playing over the direct stream.
pub async fn playing(server: &FakeServer) -> (Client, Client) {
    let mut alice = client(server, "alice").await;
    let mut bob = client(server, "bob").await;
    meet(&mut alice, &mut bob).await;
    on_air(&alice).await;
    watch(&mut alice, &mut bob).await;
    (alice, bob)
}
