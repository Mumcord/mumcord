//! The watch party against the fake server: what the user's actions send, how messages from the
//! channel change the party, and how people coming and going are handled.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;

use super::playlist::Op;
use super::{DATA_ID, HistoryItem, LastAction, Msg, WatchCommand, WatchPartyView, decode, encode};
use crate::EngineEvent;
use crate::chat::test_support::{ExpectWhere, connect};
use crate::session::ErrorKind;
use crate::test_server::{Connected, OWN_SESSION, Welcome};

const ALEX: u32 = 2;
const BEA: u32 = 3;
/// In the channel, without Mumcord.
const CARL: u32 = 4;
/// A Mumcord user in another channel.
const ZED: u32 = 5;
const VIDEO: &str = "dQw4w9WgXcQ";
const VIDEO_B: &str = "aaaaaaaaaaa";
const VIDEO_C: &str = "bbbbbbbbbbb";

fn welcome() -> Welcome {
    Welcome::default()
        .channel(1, 0, "Lobby")
        .channel(2, 0, "Cinema")
        .user(ALEX, "Alex", 0, None)
        .user(BEA, "Bea", 0, None)
        .user(CARL, "Carl", 0, None)
        .user(ZED, "Zed", 1, None)
}

fn plugin_data(sender: u32, data_id: &str, data: Vec<u8>) -> proto::PluginDataTransmission {
    proto::PluginDataTransmission {
        sender_session: Some(sender),
        receiver_sessions: vec![OWN_SESSION],
        data: Some(data),
        data_id: Some(data_id.into()),
    }
}

/// `session` announces itself as a Mumcord client; returns once the engine knows it.
async fn hello(c: &mut Connected, session: u32) {
    c.server.send(
        MessageType::PluginDataTransmission,
        &plugin_data(
            session,
            crate::mumcord::DATA_ID,
            crate::mumcord::encode(false),
        ),
    );
    c.event(|e| match e {
        EngineEvent::UserUpserted(u) if u.session == session && u.mumcord_features.is_some() => {
            Some(())
        }
        _ => None,
    })
    .await;
}

/// Connected, with Alex, Bea and Zed known as Mumcord users.
async fn setup() -> Connected {
    let mut c = connect(welcome(), "Me").await;
    for session in [ALEX, BEA, ZED] {
        hello(&mut c, session).await;
    }
    c
}

fn watch(c: &Connected, sender: u32, msg: Msg) {
    c.server.send(
        MessageType::PluginDataTransmission,
        &plugin_data(sender, DATA_ID, encode(msg)),
    );
}

async fn changed(c: &mut Connected) -> Option<WatchPartyView> {
    c.event(|e| match e {
        EngineEvent::WatchPartyChanged(view) => Some(view),
        _ => None,
    })
    .await
}

async fn party(c: &mut Connected) -> WatchPartyView {
    changed(c).await.expect("a party")
}

/// The next watch-party message the client sent: its receivers and the message.
fn sent(c: &Connected) -> (Vec<u32>, Msg) {
    sent_where(c, |_, _| true)
}

fn sent_where(c: &Connected, wanted: impl Fn(&[u32], &Msg) -> bool) -> (Vec<u32>, Msg) {
    let data = c.server.expect_where::<proto::PluginDataTransmission>(
        MessageType::PluginDataTransmission,
        |d| {
            d.data_id.as_deref() == Some(DATA_ID)
                && decode(d.data()).is_some_and(|m| wanted(&d.receiver_sessions, &m))
        },
    );
    let mut receivers = data.receiver_sessions.clone();
    receivers.sort_unstable();
    (receivers, decode(data.data()).expect("a watch message"))
}

fn moved(c: &Connected, session: u32, channel: u32) {
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(session),
            channel_id: Some(channel),
            ..Default::default()
        },
    );
}

fn add_ids(msg: &Msg) -> Vec<u32> {
    match msg {
        Msg::Pl { ops } => ops
            .iter()
            .filter_map(|op| match op {
                Op::Add { id, .. } => Some(*id),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn starting_invites_the_mumcord_users_of_the_channel() {
    let mut c = setup().await;
    let bad = c.engine.watch_party_start(c.server_id, "bad");
    assert_eq!(bad.expect_err("an error").kind, ErrorKind::InvalidInput);

    let view = c
        .engine
        .watch_party_start(c.server_id, VIDEO)
        .expect("start");
    assert!(view.joined);
    assert_eq!(view.participants, vec![OWN_SESSION]);
    assert_eq!(view.host, OWN_SESSION);
    assert_eq!(view.channel_id, 0);
    // Carl has no Mumcord and Zed is in another channel.
    assert_eq!(
        sent(&c),
        (
            vec![ALEX, BEA],
            Msg::Start {
                video: VIDEO.into()
            }
        )
    );
    assert_eq!(party(&mut c).await.video_id, VIDEO);

    let again = c.engine.watch_party_start(c.server_id, VIDEO_B);
    assert_eq!(again.expect_err("an error").kind, ErrorKind::InvalidInput);
    assert_eq!(
        c.engine.watch_party(c.server_id).map(|v| v.video_id),
        Some(VIDEO.to_owned())
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_invitation_is_joined_commanded_reported_and_left() {
    let mut c = setup().await;
    let id = c.server_id;
    watch(
        &c,
        ALEX,
        Msg::Start {
            video: VIDEO.into(),
        },
    );
    let invite = party(&mut c).await;
    assert!(!invite.joined);
    assert_eq!((invite.participants, invite.host), (vec![ALEX], ALEX));

    // Until the user joins, nothing can be done in the party.
    let not_joined = [
        c.engine
            .watch_party_command(id, WatchCommand::Play { position_ms: 0 }),
        c.engine.watch_party_report(id, 0, true, false),
        c.engine.watch_party_next(id, 0, true),
        c.engine.watch_party_previous(id),
        c.engine.watch_party_add(id, VIDEO_B).map(|_| ()),
        c.engine.watch_party_remove(id, 1),
        c.engine.watch_party_move(id, 1, 0),
    ];
    for result in not_joined {
        assert_eq!(result.expect_err("an error").kind, ErrorKind::NotFound);
    }
    c.engine.watch_party_leave(id).expect("leaving nothing");

    let joined = c.engine.watch_party_join(id).expect("join");
    assert!(joined.joined);
    assert_eq!(joined.participants, vec![OWN_SESSION, ALEX]);
    assert_eq!(sent(&c), (vec![ALEX, BEA], Msg::Join));
    party(&mut c).await;

    let play = WatchCommand::Play { position_ms: 5000 };
    c.engine.watch_party_command(id, play).expect("play");
    assert_eq!(sent(&c), (vec![ALEX, BEA], Msg::Cmd { cmd: play }));
    let view = party(&mut c).await;
    assert!(view.playing);
    assert_eq!(view.last_action.map(|a| a.session), Some(OWN_SESSION));

    c.engine
        .watch_party_report(id, 6000, true, true)
        .expect("report");
    assert_eq!(
        sent(&c),
        (
            vec![ALEX, BEA],
            Msg::Pos {
                pos: 6000,
                play: true,
                buf: true
            }
        )
    );
    let own = party(&mut c)
        .await
        .positions
        .into_iter()
        .find(|p| p.session == OWN_SESSION)
        .expect("own position");
    assert_eq!((own.position_ms, own.buffering), (6000, true));

    c.engine.watch_party_leave(id).expect("leave");
    assert_eq!(sent(&c), (vec![ALEX, BEA], Msg::Leave));
    let left = party(&mut c).await;
    assert!(!left.joined);
    assert_eq!(left.participants, vec![ALEX]);

    watch(&c, ALEX, Msg::Leave);
    assert_eq!(changed(&mut c).await, None);
    assert_eq!(
        c.engine.watch_party_join(id).expect_err("an error").kind,
        ErrorKind::NotFound
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_messages_from_the_channel_change_the_party() {
    let mut c = setup().await;
    let start = || Msg::Start {
        video: VIDEO.into(),
    };
    // Ignored: another channel, the own session, no sender, a bad video, garbage, and a join
    // while there is no party.
    watch(&c, ZED, start());
    watch(&c, OWN_SESSION, start());
    c.server.send(
        MessageType::PluginDataTransmission,
        &proto::PluginDataTransmission {
            sender_session: None,
            ..plugin_data(ALEX, DATA_ID, encode(start()))
        },
    );
    watch(
        &c,
        ALEX,
        Msg::Start {
            video: "bad".into(),
        },
    );
    c.server.send(
        MessageType::PluginDataTransmission,
        &plugin_data(ALEX, DATA_ID, b"{not json".to_vec()),
    );
    watch(&c, BEA, Msg::Join);
    watch(&c, ALEX, start());
    let view = party(&mut c).await;
    assert_eq!((view.participants, view.host), (vec![ALEX], ALEX));

    // Carl is not in the party, so his commands and positions do not count.
    watch(
        &c,
        CARL,
        Msg::Cmd {
            cmd: WatchCommand::Play { position_ms: 1 },
        },
    );
    watch(
        &c,
        CARL,
        Msg::Pos {
            pos: 1,
            play: true,
            buf: false,
        },
    );
    // A later start (higher session) does not replace the party.
    watch(
        &c,
        BEA,
        Msg::Start {
            video: VIDEO_B.into(),
        },
    );
    watch(&c, BEA, Msg::Join);
    let view = party(&mut c).await;
    assert_eq!(view.participants, vec![ALEX, BEA]);
    assert_eq!(view.video_id, VIDEO);
    assert!(!view.playing);

    let play = WatchCommand::Play { position_ms: 1000 };
    watch(&c, BEA, Msg::Cmd { cmd: play });
    let view = party(&mut c).await;
    assert!(view.playing);
    assert_eq!(
        view.last_action.map(|a| (a.session, a.command)),
        Some((BEA, play))
    );

    watch(
        &c,
        ALEX,
        Msg::Pos {
            pos: 900,
            play: false,
            buf: true,
        },
    );
    let alex = party(&mut c)
        .await
        .positions
        .into_iter()
        .find(|p| p.session == ALEX)
        .expect("Alex's position");
    assert_eq!(
        (alex.position_ms, alex.playing, alex.buffering),
        (900, false, true)
    );

    watch(&c, BEA, Msg::Leave);
    assert_eq!(party(&mut c).await.participants, vec![ALEX]);
    // Leaving twice changes nothing; the last one leaving ends the party.
    watch(&c, BEA, Msg::Leave);
    watch(&c, ALEX, Msg::Leave);
    assert_eq!(changed(&mut c).await, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_earlier_starter_replaces_a_party_started_at_the_same_time() {
    let mut c = setup().await;
    watch(
        &c,
        BEA,
        Msg::Start {
            video: VIDEO.into(),
        },
    );
    assert_eq!(party(&mut c).await.host, BEA);
    c.engine.watch_party_join(c.server_id).expect("join");
    party(&mut c).await;

    watch(
        &c,
        ALEX,
        Msg::Start {
            video: VIDEO_B.into(),
        },
    );
    let view = party(&mut c).await;
    assert_eq!((view.host, view.video_id.as_str()), (ALEX, VIDEO_B));
    assert!(!view.joined);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_state_fills_in_a_party_this_client_missed() {
    let mut c = setup().await;
    let state = |video: &str| Msg::State {
        video: video.into(),
        playing: false,
        pos: 42_000,
        starter: ALEX,
        // 9 is not in the channel.
        members: vec![ALEX, BEA, 9],
        last: Some(LastAction {
            by: BEA,
            cmd: WatchCommand::Pause {
                position_ms: 42_000,
            },
        }),
        cur: 7,
        skip: Some(9),
        hist: vec![
            HistoryItem {
                id: 5,
                v: VIDEO_C.into(),
            },
            HistoryItem {
                id: 6,
                v: "bad".into(),
            },
        ],
    };
    watch(&c, ALEX, state("bad"));
    watch(&c, ALEX, state(VIDEO));
    let view = party(&mut c).await;
    assert_eq!(view.video_id, VIDEO);
    assert_eq!(view.participants, vec![ALEX, BEA]);
    assert_eq!(view.position_ms, 42_000);
    assert_eq!(view.last_action.map(|a| a.session), Some(BEA));
    assert_eq!((view.current_entry, view.skipped_by), (7, None));
    assert_eq!(
        view.history,
        vec![HistoryItem {
            id: 5,
            v: VIDEO_C.into()
        }]
    );

    // A second state is the answerer repeating itself.
    watch(&c, BEA, state(VIDEO_B));
    watch(&c, CARL, Msg::Join);
    let view = party(&mut c).await;
    assert_eq!(view.video_id, VIDEO);
    assert_eq!(view.participants, vec![ALEX, BEA, CARL]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_playlist_is_edited_and_moves_on_for_everyone() {
    let mut c = setup().await;
    let id = c.server_id;
    c.engine.watch_party_start(id, VIDEO).expect("start");
    party(&mut c).await;

    assert_eq!(
        c.engine
            .watch_party_add(id, "bad")
            .expect_err("an error")
            .kind,
        ErrorKind::InvalidInput
    );
    let a = c.engine.watch_party_add(id, VIDEO_B).expect("add");
    let b = c.engine.watch_party_add(id, VIDEO_C).expect("add");
    // The edits leave bundled, at most one message a second.
    let mut seen = Vec::new();
    while !(seen.contains(&a) && seen.contains(&b)) {
        let (receivers, msg) = sent_where(&c, |_, m| matches!(m, Msg::Pl { .. }));
        assert_eq!(receivers, vec![ALEX, BEA]);
        seen.extend(add_ids(&msg));
    }

    c.engine.watch_party_move(id, b, 0).expect("move");
    assert_eq!(
        c.engine
            .watch_party_move(id, 999, 0)
            .expect_err("an error")
            .kind,
        ErrorKind::NotFound
    );
    assert_eq!(
        c.engine
            .watch_party_remove(id, 999)
            .expect_err("an error")
            .kind,
        ErrorKind::NotFound
    );
    c.engine.watch_party_remove(id, a).expect("remove");
    let order: Vec<u32> = c
        .engine
        .watch_party(id)
        .expect("party")
        .playlist
        .iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(order, vec![b]);

    c.engine.watch_party_next(id, 0, true).expect("skip");
    let next = Msg::Next {
        from: 0,
        id: b,
        video: VIDEO_C.into(),
        skip: true,
    };
    assert_eq!(sent_where(&c, |_, m| *m == next).0, vec![ALEX, BEA]);
    let view = c.engine.watch_party(id).expect("party");
    assert_eq!(
        (view.current_entry, view.video_id.as_str(), view.skipped_by),
        (b, VIDEO_C, Some(OWN_SESSION))
    );
    assert_eq!(
        view.history,
        vec![HistoryItem {
            id: 0,
            v: VIDEO.into()
        }]
    );

    // The party already left entry 0, and nothing is left to skip to.
    c.engine.watch_party_next(id, 0, true).expect("stale next");
    assert_eq!(
        c.engine
            .watch_party_next(id, b, true)
            .expect_err("an error")
            .kind,
        ErrorKind::InvalidInput
    );

    // The message to the others is not checked: `Prev` does not survive the wire format (its
    // `v` clashes with the version field), so it cannot be decoded here either.
    c.engine.watch_party_previous(id).expect("previous");
    assert_eq!(c.engine.watch_party(id).expect("party").video_id, VIDEO);
    assert_eq!(
        c.engine
            .watch_party_previous(id)
            .expect_err("an error")
            .kind,
        ErrorKind::InvalidInput
    );

    // The video ended with nothing queued: the party rests at its end, once.
    c.engine.watch_party_next(id, 0, false).expect("end");
    assert!(!c.engine.watch_party(id).expect("party").playing);
    c.engine.watch_party_next(id, 0, false).expect("end again");

    // Something added after the end plays at once.
    let d = c
        .engine
        .watch_party_add(id, VIDEO_B)
        .expect("add after end");
    let resume = Msg::Next {
        from: 0,
        id: d,
        video: VIDEO_B.into(),
        skip: false,
    };
    sent_where(&c, |_, m| *m == resume);
    let view = c.engine.watch_party(id).expect("party");
    assert_eq!((view.current_entry, view.playing), (d, true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn playlist_edits_and_moves_from_others_are_applied() {
    let mut c = setup().await;
    watch(
        &c,
        ALEX,
        Msg::Start {
            video: VIDEO.into(),
        },
    );
    party(&mut c).await;
    watch(&c, BEA, Msg::Join);
    party(&mut c).await;

    let add = |id, v: &str, k, by| Op::Add {
        id,
        v: v.into(),
        k,
        c: id,
        by,
    };
    // Carl is no participant.
    watch(
        &c,
        CARL,
        Msg::Pl {
            ops: vec![add(10, VIDEO_B, 0.5, None)],
        },
    );
    watch(
        &c,
        ALEX,
        Msg::Pl {
            ops: vec![
                add(11, VIDEO_B, 1.0, Some(BEA)),
                add(12, VIDEO_C, 2.0, None),
            ],
        },
    );
    let list: Vec<(u32, Option<String>)> = party(&mut c)
        .await
        .playlist
        .into_iter()
        .map(|e| (e.id, e.added_by_name))
        .collect();
    assert_eq!(
        list,
        vec![(11, Some("Bea".into())), (12, Some("Alex".into()))]
    );

    // A stale move (the party is not on entry 5) is ignored; the first one moving on wins.
    let next = |from, id, video: &str| Msg::Next {
        from,
        id,
        video: video.into(),
        skip: true,
    };
    watch(&c, ALEX, next(5, 12, VIDEO_C));
    watch(&c, CARL, next(0, 12, VIDEO_C));
    watch(&c, ALEX, next(0, 11, VIDEO_B));
    let view = party(&mut c).await;
    assert_eq!(
        (view.current_entry, view.video_id.as_str(), view.skipped_by),
        (11, VIDEO_B, Some(ALEX))
    );
    assert_eq!(
        view.playlist.iter().map(|e| e.id).collect::<Vec<_>>(),
        vec![12]
    );
    assert_eq!(
        view.history,
        vec![HistoryItem {
            id: 0,
            v: VIDEO.into()
        }]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn people_moving_away_or_leaving_the_server_leave_the_party() {
    let mut c = setup().await;
    c.engine
        .watch_party_start(c.server_id, VIDEO)
        .expect("start");
    party(&mut c).await;
    watch(&c, ALEX, Msg::Join);
    party(&mut c).await;
    watch(&c, BEA, Msg::Join);
    assert_eq!(
        party(&mut c).await.participants,
        vec![OWN_SESSION, ALEX, BEA]
    );

    moved(&c, ALEX, 1);
    assert_eq!(party(&mut c).await.participants, vec![OWN_SESSION, BEA]);
    c.server.send(
        MessageType::UserRemove,
        &proto::UserRemove {
            session: BEA,
            ..Default::default()
        },
    );
    assert_eq!(party(&mut c).await.participants, vec![OWN_SESSION]);

    // The user changing channel leaves the party.
    moved(&c, OWN_SESSION, 2);
    assert_eq!(changed(&mut c).await, None);
    assert_eq!(c.engine.watch_party(c.server_id), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mumcord_newcomers_get_the_party_and_again_a_little_later() {
    let mut c = setup().await;
    let id = c.server_id;
    c.engine.watch_party_start(id, VIDEO).expect("start");
    let entry = c.engine.watch_party_add(id, VIDEO_B).expect("add");
    sent_where(&c, |_, m| matches!(m, Msg::Pl { .. }));

    // Zed comes into the channel: the state follows, then the playlist.
    moved(&c, ZED, 0);
    let (to, state) = sent_where(&c, |_, m| matches!(m, Msg::State { .. }));
    assert_eq!(to, vec![ZED]);
    let Msg::State {
        video,
        starter,
        members,
        ..
    } = state
    else {
        unreachable!()
    };
    assert_eq!(
        (video.as_str(), starter, members),
        (VIDEO, OWN_SESSION, vec![OWN_SESSION])
    );
    let (to, list) = sent_where(&c, |_, m| matches!(m, Msg::Pl { .. }));
    assert_eq!((to, add_ids(&list)), (vec![ZED], vec![entry]));

    // Dan comes without a hello; once it arrives, he gets the state too.
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(6),
            name: Some("Dan".into()),
            channel_id: Some(0),
            ..Default::default()
        },
    );
    hello(&mut c, 6).await;
    let (to, _) = sent_where(&c, |_, m| matches!(m, Msg::State { .. }));
    assert_eq!(to, vec![6]);

    // Newcomers who did not join get the state once more, in case the first one was lost.
    let (to, _) = sent_where(&c, |to, m| to == [ZED] && matches!(m, Msg::State { .. }));
    assert_eq!(to, vec![ZED]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_connection_every_action_fails() {
    let c = connect(welcome(), "Me").await;
    // The placeholder servers saved before the real one are not connected.
    let id = c.server_id - 1;
    let results = [
        c.engine.watch_party_start(id, VIDEO).map(|_| ()),
        c.engine.watch_party_join(id).map(|_| ()),
        c.engine
            .watch_party_command(id, WatchCommand::Seek { position_ms: 0 }),
        c.engine.watch_party_report(id, 0, false, false),
        c.engine.watch_party_leave(id),
        c.engine.watch_party_add(id, VIDEO).map(|_| ()),
        c.engine.watch_party_remove(id, 1),
        c.engine.watch_party_move(id, 1, 0),
        c.engine.watch_party_next(id, 0, false),
        c.engine.watch_party_previous(id),
    ];
    for result in results {
        assert_eq!(result.expect_err("an error").kind, ErrorKind::NotConnected);
    }
    assert_eq!(c.engine.watch_party(id), None);
}
