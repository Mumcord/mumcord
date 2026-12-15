//! "Now gaming" against the fake server: what is shared with whom, what arrives from others,
//! join links, the comment line and the icon lookup.

use std::time::{Duration, Instant};

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;

use super::{COMMENT_SETTLE, DATA_ID, LocalGame, NowGamingView, SharedGame, payload};
use crate::EngineEvent;
use crate::chat::test_support::{ExpectWhere, connect};
use crate::now_playing::comment;
use crate::session::lock;
use crate::test_server::{Connected, OWN_SESSION, Welcome};

const ALEX: u32 = 2;
const BEA: u32 = 3;
const JOIN: &str = "steam://connect/game.example:27015";

fn welcome() -> Welcome {
    Welcome::default()
        .user(ALEX, "Alex", 0, None)
        .user(BEA, "Bea", 0, None)
}

fn game(name: &str, join: Option<&str>) -> LocalGame {
    LocalGame {
        name: name.into(),
        steam_app_id: Some(440),
        join: join.map(str::to_owned),
    }
}

/// The next "now gaming" payload the client sent: receivers and game.
fn shared(c: &Connected) -> (Vec<u32>, Option<SharedGame>) {
    let data = c
        .server
        .expect_where::<proto::PluginDataTransmission>(MessageType::PluginDataTransmission, |d| {
            d.data_id.as_deref() == Some(DATA_ID)
        });
    let mut receivers = data.receiver_sessions.clone();
    receivers.sort_unstable();
    (receivers, payload::decode(data.data()).expect("payload"))
}

async fn now_gaming(c: &mut Connected) -> (u32, Option<NowGamingView>) {
    c.event(|e| match e {
        EngineEvent::NowGamingChanged { session, game } => Some((session, game)),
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

fn comment_sent(c: &Connected) -> String {
    c.server
        .expect_where::<proto::UserState>(MessageType::UserState, |u| u.comment.is_some())
        .comment
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_own_game_is_shared_when_it_changes() {
    let mut c = connect(welcome(), "Me").await;
    c.engine.now_gaming_set_enabled(false);
    c.engine.now_gaming_update(Some(game("Fortress", None)));
    assert!(!c.engine.now_gaming_enabled());
    assert_eq!(c.engine.now_gaming_local(), None);

    c.engine.now_gaming_set_enabled(true);
    assert!(c.engine.now_gaming_enabled());
    c.engine.now_gaming_update(Some(game("Fortress", None)));
    let (to, sent) = shared(&c);
    assert_eq!(to, vec![ALEX, BEA]);
    let sent = sent.expect("a game");
    assert_eq!(
        (sent.name.as_str(), sent.steam_app_id, sent.join),
        ("Fortress", Some(440), None)
    );
    let (session, view) = now_gaming(&mut c).await;
    assert_eq!(session, OWN_SESSION);
    let view = view.expect("own game");
    assert!(view.has_icon && !view.can_join);

    // The same game again sends nothing; a join link appearing for it is sent, with the same
    // start time.
    c.engine.now_gaming_update(Some(game("Fortress", None)));
    c.engine
        .now_gaming_update(Some(game("Fortress", Some(JOIN))));
    let again = shared(&c).1.expect("a game");
    assert_eq!(again.join.as_deref(), Some(JOIN));
    assert_eq!(again.started_at_ms, sent.started_at_ms);
    assert!(c.engine.now_gaming_local().expect("local").can_join);

    // Someone joining gets the game with the next update.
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
        .now_gaming_update(Some(game("Fortress", Some(JOIN))));
    assert_eq!(shared(&c).0, vec![7]);

    // Another game starts the play time anew.
    c.engine.now_gaming_update(Some(game("Other", None)));
    assert_eq!(shared(&c).1.map(|g| g.name), Some("Other".to_owned()));

    c.engine.now_gaming_set_enabled(false);
    assert_eq!(shared(&c), (vec![ALEX, BEA, 7], None));
    c.event(|e| match e {
        EngineEvent::NowGamingChanged {
            session: OWN_SESSION,
            game: None,
        } => Some(()),
        _ => None,
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn games_of_others_are_reported_with_their_join_link() {
    let mut c = connect(welcome(), "Me").await;
    let theirs = SharedGame {
        name: "Arena".into(),
        steam_app_id: None,
        // A start in the future (another clock) counts as just started.
        started_at_ms: u64::MAX / 2,
        join: Some(JOIN.into()),
    };
    from(&c, ALEX, b"garbage".to_vec());
    from(&c, OWN_SESSION, payload::encode(Some(&theirs)));
    from(&c, 99, payload::encode(Some(&theirs)));
    from(&c, BEA, payload::encode(None));
    from(&c, ALEX, payload::encode(Some(&theirs)));
    let (session, view) = now_gaming(&mut c).await;
    assert_eq!(session, ALEX);
    let view = view.expect("Alex's game");
    assert_eq!(view.name, "Arena");
    assert!(view.can_join && !view.has_icon);
    assert!(view.played_ms < 60_000);
    assert_eq!(
        c.engine.now_gaming_join_link(c.server_id, ALEX).as_deref(),
        Some(JOIN)
    );
    assert_eq!(c.engine.now_gaming_join_link(c.server_id, BEA), None);

    from(&c, ALEX, payload::encode(None));
    assert_eq!(now_gaming(&mut c).await, (ALEX, None));

    from(&c, BEA, payload::encode(Some(&theirs)));
    assert_eq!(now_gaming(&mut c).await.0, BEA);
    c.server.send(
        MessageType::UserRemove,
        &proto::UserRemove {
            session: BEA,
            ..Default::default()
        },
    );
    c.event(|e| matches!(e, EngineEvent::UserRemoved { .. }).then_some(()))
        .await;
    assert_eq!(c.engine.now_gaming_join_link(c.server_id, BEA), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_settled_game_goes_into_the_comment_and_leaves_with_the_connection() {
    let c = connect(welcome(), "Me").await;
    c.engine.now_gaming_set_enabled(true);
    c.engine.now_gaming_update(Some(game("Fortress", None)));
    shared(&c);
    {
        let mut state = lock(c.engine.now_gaming_state());
        let share = state.servers.get_mut(&c.server_id).expect("share");
        // As if the game had run for a while.
        share.comment_since = Some(Instant::now() - COMMENT_SETTLE - Duration::from_secs(1));
    }
    c.engine.now_gaming_update(Some(game("Fortress", None)));
    let line = comment::game_line("Fortress");
    assert_eq!(comment_sent(&c), line);
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(OWN_SESSION),
            comment: Some(line.clone()),
            ..Default::default()
        },
    );
    assert_eq!(c.engine.with_now_gaming_line(c.server_id, ""), line);

    let mut c = c;
    c.event(|e| match e {
        EngineEvent::UserUpserted(u) if u.session == OWN_SESSION => Some(()),
        _ => None,
    })
    .await;
    c.engine.disconnect(c.server_id);
    assert_eq!(comment_sent(&c), "");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn icons_are_looked_up_only_with_link_previews() {
    let c = connect(welcome(), "Me").await;
    let id = c.server_id;
    c.engine.now_gaming_set_enabled(true);
    c.engine.now_gaming_update(Some(game("Fortress", None)));

    let mut settings = c.engine.settings().expect("settings");
    settings.link_previews = false;
    c.engine
        .update_settings(settings.clone())
        .await
        .expect("save");
    assert_eq!(c.engine.now_gaming_icon(id, OWN_SESSION).await, None);

    settings.link_previews = true;
    c.engine.update_settings(settings).await.expect("save");
    // Alex plays nothing, so there is nothing to fetch.
    assert_eq!(c.engine.now_gaming_icon(id, ALEX).await, None);
    // A known icon comes from the cache, without fetching.
    lock(c.engine.now_gaming_state())
        .icons
        .insert(440, Some("data:image/jpeg;base64,AA".into()));
    assert_eq!(
        c.engine.now_gaming_icon(id, OWN_SESSION).await.as_deref(),
        Some("data:image/jpeg;base64,AA")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn servers_without_plugin_data_still_get_the_comment_line() {
    let old = Welcome {
        version_v2: (1u64 << 48) | (3u64 << 32),
        ..welcome()
    };
    let mut c = connect(old, "Me").await;
    c.engine.now_gaming_set_enabled(true);
    c.engine.now_gaming_update(Some(game("Fortress", None)));
    assert_eq!(now_gaming(&mut c).await.0, OWN_SESSION);
    lock(c.engine.now_gaming_state())
        .servers
        .get_mut(&c.server_id)
        .expect("share")
        .comment_since = Some(Instant::now() - COMMENT_SETTLE - Duration::from_secs(1));
    c.engine.now_gaming_update(Some(game("Fortress", None)));
    assert_eq!(comment_sent(&c), comment::game_line("Fortress"));
}
