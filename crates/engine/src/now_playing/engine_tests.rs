//! "Now playing" against the fake server: what is shared with whom, what arrives from others,
//! the comment line for official clients and the cover lookup.

use std::time::{Duration, Instant};

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;

use super::{COMMENT_SETTLE, DATA_ID, LocalTrack, SharedTrack, comment, payload};
use crate::EngineEvent;
use crate::chat::test_support::{ExpectWhere, connect};
use crate::session::lock;
use crate::test_server::{Connected, OWN_SESSION, Welcome};

const ALEX: u32 = 2;
const BEA: u32 = 3;

fn welcome() -> Welcome {
    Welcome::default()
        .user(ALEX, "Alex", 0, None)
        .user(BEA, "Bea", 0, None)
}

fn track(title: &str, position_ms: u64, playing: bool) -> LocalTrack {
    LocalTrack {
        title: title.into(),
        artist: "Band".into(),
        album: Some("Album".into()),
        art_url: Some("http://127.0.0.1/cover.png".into()),
        position_ms,
        duration_ms: Some(200_000),
        playing,
    }
}

/// The next "now playing" payload the client sent: receivers and track.
fn shared(c: &Connected) -> (Vec<u32>, Option<SharedTrack>) {
    let data = c
        .server
        .expect_where::<proto::PluginDataTransmission>(MessageType::PluginDataTransmission, |d| {
            d.data_id.as_deref() == Some(DATA_ID)
        });
    let mut receivers = data.receiver_sessions.clone();
    receivers.sort_unstable();
    (receivers, payload::decode(data.data()).expect("payload"))
}

async fn now_playing(c: &mut Connected) -> (u32, Option<super::NowPlayingView>) {
    c.event(|e| match e {
        EngineEvent::NowPlayingChanged { session, track } => Some((session, track)),
        _ => None,
    })
    .await
}

fn from(c: &Connected, sender: u32, data: Vec<u8>) {
    c.server.send(
        MessageType::PluginDataTransmission,
        &proto::PluginDataTransmission {
            sender_session: Some(sender),
            receiver_sessions: vec![OWN_SESSION],
            data: Some(data),
            data_id: Some(DATA_ID.into()),
        },
    );
}

/// The next comment the client set.
fn comment_sent(c: &Connected) -> String {
    c.server
        .expect_where::<proto::UserState>(MessageType::UserState, |u| u.comment.is_some())
        .comment
        .unwrap_or_default()
}

fn own_comment(c: &Connected, comment: &str) {
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(OWN_SESSION),
            comment: Some(comment.into()),
            ..Default::default()
        },
    );
}

/// Lets the comment line of `c`'s server settle as if the track had played for a while.
fn settle_comment(c: &Connected) {
    let mut state = lock(c.engine.now_playing_state());
    let share = state.servers.get_mut(&c.server_id).expect("share");
    share.comment.since = Some(Instant::now() - COMMENT_SETTLE - Duration::from_secs(1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_own_track_is_shared_on_change_and_seek_only() {
    let mut c = connect(welcome(), "Me").await;
    // Nothing is read or shared while the setting is off.
    c.engine.now_playing_set_enabled(false);
    c.engine.now_playing_update(Some(track("Song", 0, true)));
    assert!(!c.engine.now_playing_enabled());
    assert_eq!(c.engine.now_playing_local(), None);

    c.engine.now_playing_set_enabled(true);
    assert!(c.engine.now_playing_enabled());
    c.engine.now_playing_update(Some(track("Song", 1000, true)));
    let (to, sent) = shared(&c);
    assert_eq!(to, vec![ALEX, BEA]);
    let sent = sent.expect("a track");
    assert_eq!((sent.title.as_str(), sent.playing), ("Song", true));
    assert_eq!(sent.art.as_deref(), Some("http://127.0.0.1/cover.png"));
    let (session, view) = now_playing(&mut c).await;
    assert_eq!(session, OWN_SESSION);
    assert!(view.expect("own view").has_cover);
    assert_eq!(
        c.engine.now_playing_local().map(|v| v.title),
        Some("Song".to_owned())
    );

    // The same track playing on is not sent again; a seek is.
    c.engine.now_playing_update(Some(track("Song", 1000, true)));
    c.engine
        .now_playing_update(Some(track("Song", 90_000, true)));
    assert_eq!(shared(&c).1.map(|t| t.position_ms), Some(90_000));

    // Someone joining gets the track with the next update, the others do not.
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(7),
            name: Some("Cleo".into()),
            channel_id: Some(0),
            ..Default::default()
        },
    );
    c.event(|e| match e {
        EngineEvent::UserUpserted(u) if u.session == 7 => Some(()),
        _ => None,
    })
    .await;
    c.engine
        .now_playing_update(Some(track("Song", 90_000, true)));
    assert_eq!(shared(&c).0, vec![7]);

    // Turning the setting off tells everyone that nothing plays any more.
    c.engine.now_playing_set_enabled(false);
    let (to, sent) = shared(&c);
    assert_eq!((to, sent), (vec![ALEX, BEA, 7], None));
    c.event(|e| match e {
        EngineEvent::NowPlayingChanged {
            session: OWN_SESSION,
            track: None,
        } => Some(()),
        _ => None,
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tracks_of_others_are_reported_until_they_stop() {
    let mut c = connect(welcome(), "Me").await;
    let theirs = SharedTrack {
        title: "Tune".into(),
        artist: "Alex".into(),
        album: None,
        art: None,
        position_ms: 5000,
        duration_ms: None,
        playing: false,
        ts_ms: 0,
    };
    // Ignored: garbage, the own session and someone not on the server.
    from(&c, ALEX, b"garbage".to_vec());
    from(&c, OWN_SESSION, payload::encode(Some(&theirs)));
    from(&c, 99, payload::encode(Some(&theirs)));
    // "Nothing playing" from someone without a track changes nothing either.
    from(&c, BEA, payload::encode(None));
    from(&c, ALEX, payload::encode(Some(&theirs)));
    let (session, view) = now_playing(&mut c).await;
    assert_eq!(session, ALEX);
    let view = view.expect("Alex's track");
    assert_eq!(
        (view.title.as_str(), view.position_ms, view.has_cover),
        ("Tune", 5000, false)
    );

    from(&c, ALEX, payload::encode(None));
    assert_eq!(now_playing(&mut c).await, (ALEX, None));

    // Someone leaving takes their track along.
    from(&c, BEA, payload::encode(Some(&theirs)));
    assert_eq!(now_playing(&mut c).await.0, BEA);
    c.server.send(
        MessageType::UserRemove,
        &proto::UserRemove {
            session: BEA,
            ..Default::default()
        },
    );
    c.event(|e| matches!(e, EngineEvent::UserRemoved { .. }).then_some(()))
        .await;
    let share_has_bea = lock(c.engine.now_playing_state())
        .servers
        .get(&c.server_id)
        .is_some_and(|s| s.remote.contains_key(&BEA));
    assert!(!share_has_bea);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_settled_track_goes_into_the_comment_and_leaves_with_the_connection() {
    let mut c = connect(welcome(), "Me").await;
    // The own comment is only announced by hash; the client asks for it first.
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(OWN_SESSION),
            comment_hash: Some(vec![1, 2, 3]),
            ..Default::default()
        },
    );
    c.event(|e| match e {
        EngineEvent::UserUpserted(u) if u.session == OWN_SESSION => Some(()),
        _ => None,
    })
    .await;
    c.engine.now_playing_set_enabled(true);
    c.engine.now_playing_update(Some(track("Song", 0, true)));
    shared(&c);
    settle_comment(&c);
    c.engine.now_playing_update(Some(track("Song", 0, true)));
    let asked = c
        .server
        .expect_where::<proto::RequestBlob>(MessageType::RequestBlob, |r| {
            r.session_comment == [OWN_SESSION]
        });
    assert_eq!(asked.session_comment, vec![OWN_SESSION]);
    own_comment(&c, "Hello");

    let line = comment::line("Band", "Song");
    let with_line = comment_sent(&c);
    assert!(with_line.starts_with("Hello"));
    assert!(with_line.contains(&line));
    own_comment(&c, &with_line);
    // An update for "Hello" may still be queued, so waiting for any update of the own user is
    // not enough. The engine handles the frames in order: once a message sent after the
    // comment arrives, the comment with the line is in place.
    c.server.send(
        MessageType::TextMessage,
        &proto::TextMessage {
            session: vec![OWN_SESSION],
            message: "comment applied".into(),
            ..Default::default()
        },
    );
    c.event(|e| match e {
        EngineEvent::MessageReceived(m) if m.body.contains("comment applied") => Some(()),
        _ => None,
    })
    .await;
    // A comment the user saves keeps the line at its end.
    assert!(
        c.engine
            .with_now_playing_line(c.server_id, "New")
            .contains(&line)
    );

    // Leaving the server removes the line while the connection still exists.
    c.engine.disconnect(c.server_id);
    assert_eq!(comment_sent(&c), "Hello");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn covers_are_fetched_only_with_link_previews_and_through_the_guard() {
    let c = connect(welcome(), "Me").await;
    let id = c.server_id;
    c.engine.now_playing_set_enabled(true);
    c.engine.now_playing_update(Some(track("Song", 0, true)));

    let mut settings = c.engine.settings().expect("settings");
    settings.link_previews = false;
    c.engine
        .update_settings(settings.clone())
        .await
        .expect("save");
    assert_eq!(c.engine.now_playing_cover(id, OWN_SESSION).await, None);

    settings.link_previews = true;
    c.engine.update_settings(settings).await.expect("save");
    // Nobody else has a track.
    assert_eq!(c.engine.now_playing_cover(id, ALEX).await, None);
    // The guarded fetcher refuses loopback addresses; the miss is remembered.
    assert_eq!(c.engine.now_playing_cover(id, OWN_SESSION).await, None);
    let cached = lock(c.engine.now_playing_state())
        .covers
        .get("http://127.0.0.1/cover.png")
        .cloned();
    assert_eq!(cached, Some(None));
    lock(c.engine.now_playing_state()).covers.insert(
        "http://127.0.0.1/cover.png".into(),
        Some("data:image/png;base64,AA".into()),
    );
    assert_eq!(
        c.engine.now_playing_cover(id, OWN_SESSION).await.as_deref(),
        Some("data:image/png;base64,AA")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn servers_without_plugin_data_still_get_the_comment_line() {
    let old = Welcome {
        version_v2: (1u64 << 48) | (3u64 << 32),
        ..welcome()
    };
    let mut c = connect(old, "Me").await;
    c.engine.now_playing_set_enabled(true);
    c.engine.now_playing_update(Some(track("Song", 0, true)));
    // The own track is still reported to the UI.
    assert_eq!(now_playing(&mut c).await.0, OWN_SESSION);
    settle_comment(&c);
    c.engine.now_playing_update(Some(track("Song", 0, true)));
    assert_eq!(comment_sent(&c), comment::line("Band", "Song"));
}
