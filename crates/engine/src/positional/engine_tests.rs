//! The engine side of positional audio against the fake server: polling a game, announcing
//! its context, the own "sending positions" mark and the viewer.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;
use mumcord_positional::{Fetch, Pose, PositionSource, Positional as Data};

use crate::EngineEvent;
use crate::chat::test_support::ExpectWhere;
use crate::session::test_support::connected_with_audio;
use crate::test_server::{Connected, OWN_SESSION, Welcome};

struct FakeGame {
    playing: Arc<AtomicBool>,
}

impl PositionSource for FakeGame {
    fn fetch(&mut self, _now: Instant) -> Option<Fetch> {
        self.playing.load(Ordering::Relaxed).then(|| Fetch {
            source: "Fake source".into(),
            game: Some("Fake Game".into()),
            data: Data {
                avatar: Pose {
                    position: [2.0, 0.0, 0.0],
                    front: [0.0, 0.0, 1.0],
                    top: [0.0, 1.0, 0.0],
                },
                camera: Pose {
                    position: [0.0; 3],
                    front: [0.0, 0.0, 1.0],
                    top: [0.0, 1.0, 0.0],
                },
                context: b"Fake\0map".to_vec(),
                identity: "me".into(),
            },
        })
    }
}

fn settings(enabled: bool) -> mumcord_store::PositionalSettings {
    mumcord_store::PositionalSettings {
        enabled,
        ..Default::default()
    }
}

/// Connected and in voice, with a fake game as the only position source.
async fn in_voice(playing: &Arc<AtomicBool>) -> Connected {
    let (mut c, _devices) =
        connected_with_audio(Welcome::default().channel(1, 0, "Raid"), "Me").await;
    c.engine.set_position_sources(vec![Box::new(FakeGame {
        playing: playing.clone(),
    })]);
    c.engine.join_channel(c.server_id, 1).expect("join");
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(Some(_))).then_some(()))
        .await;
    c
}

async fn own_sending(c: &mut Connected, wanted: bool) {
    c.event(|e| match e {
        EngineEvent::PositionalSendingChanged { session, sending }
            if session == OWN_SESSION && sending == wanted =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_game_is_announced_and_positions_stop_when_switched_off() {
    let playing = Arc::new(AtomicBool::new(true));
    let mut c = in_voice(&playing).await;

    c.engine.positional_configure(&settings(true));
    let status = c
        .event(|e| match e {
            EngineEvent::PositionalStatusChanged(s) if s.source.is_some() => Some(s),
            _ => None,
        })
        .await;
    assert!(status.enabled);
    assert_eq!(status.source.as_deref(), Some("Fake source"));
    assert_eq!(status.game.as_deref(), Some("Fake Game"));
    let state = c
        .server
        .expect_where::<proto::UserState>(MessageType::UserState, |s| s.plugin_context.is_some());
    assert_eq!(state.plugin_context.as_deref(), Some(&b"Fake\0map"[..]));
    assert_eq!(state.plugin_identity.as_deref(), Some("me"));
    own_sending(&mut c, true).await;
    assert_eq!(c.engine.positional_status().senders, vec![OWN_SESSION]);

    // The game quits: the status says so and the own mark goes.
    playing.store(false, Ordering::Relaxed);
    let status = c
        .event(|e| match e {
            EngineEvent::PositionalStatusChanged(s) if s.source.is_none() => Some(s),
            _ => None,
        })
        .await;
    assert!(status.enabled);
    own_sending(&mut c, false).await;
    let state = c
        .server
        .expect_where::<proto::UserState>(MessageType::UserState, |s| s.plugin_context.is_some());
    assert_eq!(state.plugin_context.as_deref(), Some(&[][..]));

    // Back in the game, then positional audio is switched off.
    playing.store(true, Ordering::Relaxed);
    own_sending(&mut c, true).await;
    c.engine.positional_configure(&settings(false));
    let status = c
        .event(|e| match e {
            EngineEvent::PositionalStatusChanged(s) if !s.enabled => Some(s),
            _ => None,
        })
        .await;
    assert_eq!(status.source, None);
    own_sending(&mut c, false).await;
    assert_eq!(c.engine.positional_status(), Default::default());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_viewer_shows_the_own_pose_only_while_open() {
    let playing = Arc::new(AtomicBool::new(true));
    let mut c = in_voice(&playing).await;
    c.engine.positional_configure(&settings(true));
    own_sending(&mut c, true).await;

    let first = c.engine.positional_viewer_open();
    assert!(first.connected);
    assert!(first.enabled);
    assert_eq!(first.game.as_deref(), Some("Fake Game"));
    let snapshot = c
        .event(|e| match e {
            EngineEvent::PositionalViewerUpdated(s) if s.own.is_some() => Some(s),
            _ => None,
        })
        .await;
    let own = snapshot.own.expect("own pose");
    assert_eq!(own.avatar.position, [2.0, 0.0, 0.0]);
    assert_eq!(own.camera.front, [0.0, 0.0, 1.0]);
    assert_eq!(own.context, "Fake map");
    assert_eq!(own.identity, "me");
    // Opening again keeps the viewer and its pose.
    assert!(c.engine.positional_viewer_open().own.is_some());

    c.engine.positional_viewer_close();
    assert_eq!(c.engine.positional_viewer_snapshot().own, None);
}
