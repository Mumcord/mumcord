//! The camera messages between clients (spec 08, FR-8.8, FR-8.52, FR-8.53, FR-8.56, FR-8.95)
//! on the fake server: a newcomer gets the running camera's `on`, a viewer without the media
//! profile is told it needs 0.9.0, `full` and `needs` show on the tile, a new camera of the same
//! person replaces the tile, nonsense is ignored, and the Show cameras and Data saver settings
//! apply to the tiles at once.

mod camera_support;
mod fake;

use std::sync::{Arc, Mutex};

use camera_support::{camera, client, meet, on_air, playing, tile};
use fake::FakeServer;
use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;
use mumcord_engine::EngineEvent;
use mumcord_engine::camera::TileState;
use mumcord_engine::camera::signal::{self, CameraMessage, DATA_ID};
use mumcord_engine::store::CameraShow;

/// Sends `message` to `to` as if `from` had sent it.
fn inject(server: &FakeServer, from: u32, to: u32, message: &CameraMessage) {
    inject_raw(
        server,
        from,
        to,
        signal::encode(message).expect("valid message"),
    );
}

fn inject_raw(server: &FakeServer, from: u32, to: u32, data: Vec<u8>) {
    let data = proto::PluginDataTransmission {
        sender_session: Some(from),
        receiver_sessions: vec![to],
        data: Some(data),
        data_id: Some(DATA_ID.to_owned()),
    };
    server.inject(to, MessageType::PluginDataTransmission, &data);
}

/// Camera messages the server relayed, as (sender, message); `drop_joins` keeps `cam-join` from
/// reaching the sender so a tile stays Joining.
fn record(server: &FakeServer, drop_joins: bool) -> Arc<Mutex<Vec<(u32, CameraMessage)>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    server.set_plugin_data_filter(move |data| {
        if data.data_id.as_deref() != Some(DATA_ID) {
            return true;
        }
        let Ok(message) = signal::decode(data.data.as_deref().unwrap_or_default()) else {
            return true;
        };
        let join = matches!(message, CameraMessage::CamJoin { .. });
        log.lock()
            .expect("lock")
            .push((data.sender_session.unwrap_or_default(), message));
        !(drop_joins && join)
    });
    seen
}

/// The id in the `on` Alice sent last.
fn last_on(seen: &Mutex<Vec<(u32, CameraMessage)>>, sender: u32) -> Option<String> {
    seen.lock()
        .expect("lock")
        .iter()
        .rev()
        .find_map(|(from, m)| match m {
            CameraMessage::On { id, .. } if *from == sender => Some(id.clone()),
            _ => None,
        })
}

/// Alice streams to Bob before Carol joins: without libvpx the camera has no encoder for him and
/// turns off, so Carol's join could find nothing to answer.
#[cfg(feature = "vp9")]
mod newcomer {
    use super::*;
    use fake::client::Client;
    use mumcord_engine::camera::signal::Codec;

    /// The camera id Alice announces while on air.
    fn camera_id(alice: &Client) -> String {
        alice
            .engine
            .camera_view()
            .and_then(|v| v.broadcast)
            .unwrap_or_default()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_newcomer_gets_the_running_camera_and_an_old_viewer_is_told_what_it_needs() {
        let server = FakeServer::start().await;
        let seen = record(&server, false);
        let mut alice = client(&server, "alice").await;
        on_air(&alice).await;
        assert!(camera_id(&alice).is_empty(), "no broadcast without a relay");

        // Bob comes after the camera went on: Alice answers his hello with her `on`.
        let mut bob = client(&server, "bob").await;
        meet(&mut alice, &mut bob).await;
        let sharer = alice.session;
        bob.engine.camera_room_set_open(bob.server_id, true);
        tile(&mut bob, sharer, TileState::Playing).await;
        let id = last_on(&seen, sharer).expect("Alice's on");
        assert_eq!(id.len(), 16);

        // A viewer that does not read the media profile gets `needs` instead of a stream. Carol's
        // own engine must not join: with "Show cameras: Always" Alice's `on` opens her room, and
        // a join of her own reaching Alice first would use up her one join per 10 s (FR-8.47),
        // so the injected one below would be dropped.
        let mut carol = Client::new("carol").await;
        carol.settings(|s| s.camera_show = CameraShow::OnOpen).await;
        carol.connect(&server).await;
        // Alice drops a join from someone she does not know yet (not in her channel, no certificate).
        meet(&mut alice, &mut carol).await;
        inject(
            &server,
            carol.session,
            alice.session,
            &CameraMessage::CamJoin {
                id: id.clone(),
                codecs: vec![Codec::Vp9],
                media: false,
            },
        );
        let carol_session = carol.session;
        let needs = id.clone();
        poll_seen(&seen, "needs for Carol", |(from, m)| {
            *from == sharer && matches!(m, CameraMessage::Needs { id } if *id == needs)
        })
        .await;
        assert!(
            !alice
                .engine
                .camera_view()
                .expect("on air")
                .viewers
                .iter()
                .any(|v| v.session == carol_session)
        );

        // A join for another camera and a leave from someone who does not watch change nothing.
        inject(
            &server,
            carol.session,
            alice.session,
            &CameraMessage::CamJoin {
                id: "ffffffffffffffff".into(),
                codecs: vec![Codec::Av1],
                media: true,
            },
        );
        inject(
            &server,
            carol.session,
            alice.session,
            &CameraMessage::CamLeave { id: id.clone() },
        );
        // Nonsense is dropped.
        inject_raw(
            &server,
            carol.session,
            alice.session,
            b"{not bovnar".to_vec(),
        );
        let viewers = alice.engine.camera_view().expect("on air").viewers;
        assert_eq!(viewers.len(), 1, "only Bob watches");
        alice.engine.camera_turn_off(alice.server_id);
        drop(bob);
    }

    /// Waits until the server relayed a message `pick` accepts.
    async fn poll_seen(
        seen: &Mutex<Vec<(u32, CameraMessage)>>,
        what: &str,
        pick: impl Fn(&(u32, CameraMessage)) -> bool,
    ) {
        let deadline = tokio::time::Instant::now() + fake::client::WAIT;
        while !seen.lock().expect("lock").iter().any(&pick) {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for {what}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_and_needs_show_on_the_tile_until_the_next_announcement() {
    let server = FakeServer::start().await;
    let seen = record(&server, true);
    let mut alice = client(&server, "alice").await;
    let mut bob = client(&server, "bob").await;
    meet(&mut alice, &mut bob).await;
    on_air(&alice).await;
    let sharer = alice.session;
    bob.engine.camera_room_set_open(bob.server_id, true);
    // Bob's joins never reach Alice: the tile waits.
    tile(&mut bob, sharer, TileState::Joining).await;
    let id = last_on(&seen, sharer).expect("Alice's on");

    // Answers for another camera are ignored; the right ones show.
    inject(
        &server,
        sharer,
        bob.session,
        &CameraMessage::Full {
            id: "0000000000000001".into(),
        },
    );
    inject(
        &server,
        sharer,
        bob.session,
        &CameraMessage::Full { id: id.clone() },
    );
    tile(&mut bob, sharer, TileState::Full).await;
    inject(
        &server,
        sharer,
        bob.session,
        &CameraMessage::Needs { id: id.clone() },
    );
    tile(&mut bob, sharer, TileState::NeedsUpdate).await;

    // Alice's camera comes back with a new id: the tile starts afresh and keeps Bob's choices.
    bob.engine.camera_tile_set_quality(
        bob.server_id,
        sharer,
        mumcord_engine::camera::TileQuality::Best,
    );
    inject(
        &server,
        sharer,
        bob.session,
        &CameraMessage::On {
            id: "0123456789abcdef".into(),
            media: true,
            paused: true,
        },
    );
    bob.wait_for("the new camera", |e| match e {
        EngineEvent::CameraRoomChanged(room) => room
            .tiles
            .iter()
            .any(|t| {
                t.sharer == sharer
                    && t.paused
                    && t.quality == mumcord_engine::camera::TileQuality::Best
                    && t.state != TileState::NeedsUpdate
            })
            .then_some(()),
        _ => None,
    })
    .await;
    alice.engine.camera_turn_off(alice.server_id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn show_cameras_and_data_saver_apply_to_the_tiles_at_once() {
    let server = FakeServer::start().await;
    let (mut alice, mut bob) = playing(&server).await;
    let sharer = alice.session;

    bob.settings(|s| s.camera_data_saver = true).await;
    bob.wait_for("the data saver on the tile", |e| match e {
        EngineEvent::CameraRoomChanged(room) => room
            .tiles
            .iter()
            .any(|t| t.sharer == sharer && t.data_saver)
            .then_some(()),
        _ => None,
    })
    .await;

    // Never: the room shows no video, the camera is let go.
    bob.settings(|s| s.camera_show = CameraShow::Never).await;
    tile(&mut bob, sharer, TileState::Hidden).await;
    camera(&mut alice, "Bob gone from the viewers", |v| {
        v.viewers.is_empty()
    })
    .await;
    alice.engine.camera_turn_off(alice.server_id);
}
