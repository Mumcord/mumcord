//! The rules of reaction notices without a server: the reactor is always the sender, what is
//! refused, the limits, and how quick own clicks become one notice.

use std::time::{Duration, Instant};

use mumcord_store::{
    Conversation, NewChatMessage, NewServer, ReactionTarget, ServerId, UnixMillis,
};

use super::receive::{Sender, Why};
use super::wire::{Action, Notice};
use super::{Bucket, Connection, Outgoing};
use crate::chat::changes;
use crate::chat::now_millis;
use crate::history_sync::v2::refkeys::store_ref_key;
use crate::history_sync::v2::wire::MessageRef;
use crate::session::{Engine, lock};

const OWN: &str = "bb22";
const ALEX: &str = "aa11";
const CARL: &str = "cc33";

struct Fixture {
    _dir: tempfile::TempDir,
    engine: Engine,
    server: ServerId,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let (engine, _events) = Engine::new(
        dir.path(),
        crate::SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    let server = lock(&engine.store_handle())
        .add_server(&NewServer {
            label: "Test".into(),
            address: "localhost".into(),
            port: 64738,
            username: "Me".into(),
            save_history: true,
            identity_id: None,
        })
        .expect("server")
        .id;
    engine.reactions().open_for_test(server);
    Fixture {
        _dir: dir,
        engine,
        server,
    }
}

fn lobby() -> Conversation {
    Conversation::Channel("Lobby".into())
}

fn sender(session: u32, name: &str, cert: Option<&str>) -> Sender {
    Sender {
        session,
        name: name.into(),
        cert: cert.map(str::to_owned),
        own_cert: Some(OWN.into()),
    }
}

/// Stores Alex's message `body` in the Lobby and returns its id and reference key.
fn alex_says(f: &Fixture, body: &str, sent_at: UnixMillis) -> (i64, [u8; 16]) {
    let message = NewChatMessage {
        conversation: lobby(),
        sender_name: "Alex".into(),
        sender_cert_hash: Some(ALEX.into()),
        sent_at,
        body: body.into(),
    };
    let key = store_ref_key(
        changes::conversation_part(&lobby()),
        "Alex",
        Some(ALEX),
        body,
    );
    let id = lock(&f.engine.store_handle())
        .insert_message(f.server, &message)
        .expect("insert")
        .expect("id");
    (id, key)
}

fn notice(key: [u8; 16], sent_at: UnixMillis, emoji: &str, action: Action) -> Notice {
    let now = now_millis();
    Notice {
        action,
        channel: Some("Lobby".into()),
        message: MessageRef {
            k: key,
            ts: sent_at,
        },
        now,
        at: now,
        emoji: emoji.into(),
    }
}

fn reactors(f: &Fixture, id: i64) -> Vec<(String, String)> {
    lock(&f.engine.store_handle())
        .message_reactions(&[id])
        .expect("reactions")
        .remove(&id)
        .unwrap_or_default()
        .into_iter()
        .map(|r| (r.state.reactor, r.state.emoji))
        .collect()
}

#[tokio::test]
async fn a_notice_is_always_the_senders_own_reaction() {
    let f = fixture();
    let sent_at = now_millis() - 60_000;
    let (id, key) = alex_says(&f, "Patch is out", sent_at);
    let carl = sender(7, "Carl", Some(CARL));
    let add = notice(key, sent_at, "👍", Action::Add);
    assert_eq!(
        f.engine
            .carry_out_reaction(f.server, &carl, &add, now_millis()),
        Ok(())
    );
    assert_eq!(reactors(&f, id), [(format!("cert:{CARL}"), "👍".into())]);
    // Alex's own reaction cannot be removed by Carl: Carl's notice only ever names Carl.
    let alex = sender(8, "Alex", Some(ALEX));
    let heart = notice(key, sent_at, "❤️", Action::Add);
    f.engine
        .carry_out_reaction(f.server, &alex, &heart, now_millis())
        .expect("test step");
    let remove = notice(key, sent_at, "❤️", Action::Remove);
    f.engine
        .carry_out_reaction(f.server, &carl, &remove, now_millis())
        .expect("test step");
    assert_eq!(reactors(&f, id).len(), 2);
}

#[tokio::test]
async fn anything_but_one_fully_qualified_emoji_is_refused() {
    let f = fixture();
    let sent_at = now_millis() - 60_000;
    let (id, key) = alex_says(&f, "hello", sent_at);
    let carl = sender(7, "Carl", Some(CARL));
    for bad in ["❤", "👍👍", "ok", ""] {
        let n = notice(key, sent_at, bad, Action::Add);
        assert_eq!(
            f.engine
                .carry_out_reaction(f.server, &carl, &n, now_millis()),
            Err(Why::NotOneEmoji),
            "{bad}"
        );
    }
    assert!(reactors(&f, id).is_empty());
}

#[tokio::test]
async fn limits_hold_per_message_and_per_person() {
    let f = fixture();
    let sent_at = now_millis() - 60_000;
    let (id, key) = alex_says(&f, "hello", sent_at);
    let emoji: Vec<&str> = vec![
        "😀", "😃", "😄", "😁", "😆", "😅", "🤣", "😂", "🙂", "🙃", "🫠", "😉", "😊", "😇", "🥰",
        "😍", "🤩", "😘", "😗", "😚", "😙", "🥲", "😋", "😛", "😜",
    ];
    let one = sender(7, "One", Some("one"));
    let refused = emoji[..15]
        .iter()
        .filter(|e| {
            let n = notice(key, sent_at, e, Action::Add);
            f.engine
                .carry_out_reaction(f.server, &one, &n, now_millis())
                == Err(Why::Limit)
        })
        .count();
    assert_eq!(refused, 5);
    let two = sender(8, "Two", Some("two"));
    for e in &emoji[10..25] {
        let n = notice(key, sent_at, e, Action::Add);
        let _ = f
            .engine
            .carry_out_reaction(f.server, &two, &n, now_millis());
    }
    let distinct: std::collections::HashSet<_> =
        reactors(&f, id).into_iter().map(|(_, e)| e).collect();
    assert_eq!(distinct.len(), 20);
}

#[tokio::test]
async fn a_guest_can_only_remove_what_it_added_in_this_connection() {
    let f = fixture();
    let sent_at = now_millis() - 60_000;
    let (id, key) = alex_says(&f, "hello", sent_at);
    let guest = sender(9, "Gus", None);
    let add = notice(key, sent_at, "🎉", Action::Add);
    f.engine
        .carry_out_reaction(f.server, &guest, &add, now_millis())
        .expect("test step");
    assert_eq!(reactors(&f, id), [("name:Gus".into(), "🎉".into())]);
    // Gus again, in a new session, or someone who took the name: refused.
    let again = sender(10, "Gus", None);
    let remove = notice(key, sent_at, "🎉", Action::Remove);
    assert_eq!(
        f.engine
            .carry_out_reaction(f.server, &again, &remove, now_millis()),
        Err(Why::Guest)
    );
    assert_eq!(reactors(&f, id).len(), 1);
    f.engine
        .carry_out_reaction(f.server, &guest, &remove, now_millis())
        .expect("test step");
    assert!(reactors(&f, id).is_empty());
}

#[tokio::test]
async fn a_reaction_for_a_deleted_message_is_dropped_and_deleting_erases_them() {
    let f = fixture();
    let sent_at = now_millis() - 60_000;
    let (id, key) = alex_says(&f, "hello", sent_at);
    let carl = sender(7, "Carl", Some(CARL));
    let add = notice(key, sent_at, "👍", Action::Add);
    f.engine
        .carry_out_reaction(f.server, &carl, &add, now_millis())
        .expect("test step");
    assert!(
        lock(&f.engine.store_handle())
            .apply_message_deletion(id, now_millis(), &[])
            .expect("test step")
    );
    assert!(reactors(&f, id).is_empty());
    let late = notice(key, sent_at, "🎉", Action::Add);
    assert_eq!(
        f.engine
            .carry_out_reaction(f.server, &carl, &late, now_millis()),
        Err(Why::Deleted)
    );
}

/// The reaction records of the own change log of the Lobby, as (reactor, emoji, added).
fn logged(f: &Fixture) -> Vec<(String, String, bool)> {
    lock(&f.engine.store_handle())
        .changes_from(f.server, "Lobby", 0, 100, true)
        .expect("log")
        .0
        .into_iter()
        .filter_map(|c| match c.kind {
            mumcord_store::ChangeKind::React { emoji, added } => Some((c.by_cert, emoji, added)),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn first_hand_channel_reactions_enter_the_change_log_and_guests_never() {
    let f = fixture();
    let sent_at = now_millis() - 60_000;
    let (_, key) = alex_says(&f, "hello", sent_at);
    let carl = sender(7, "Carl", Some(CARL));
    f.engine
        .carry_out_reaction(
            f.server,
            &carl,
            &notice(key, sent_at, "👍", Action::Add),
            now_millis(),
        )
        .expect("test step");
    f.engine
        .carry_out_reaction(
            f.server,
            &carl,
            &notice(key, sent_at, "👍", Action::Remove),
            now_millis() + 1,
        )
        .expect("test step");
    let guest = sender(9, "Gus", None);
    f.engine
        .carry_out_reaction(
            f.server,
            &guest,
            &notice(key, sent_at, "🎉", Action::Add),
            now_millis(),
        )
        .expect("test step");
    // One record per reactor and emoji, holding the newest state.
    assert_eq!(logged(&f), [(CARL.into(), "👍".into(), false)]);
}

#[test]
fn quick_clicks_become_one_notice_with_the_final_state_or_none() {
    let start = Instant::now();
    let mut connection = Connection::new(start);
    let target = ReactionTarget {
        conversation: lobby(),
        ref_key: [1; 16],
        sent_at: 5,
    };
    let click = |added| Outgoing {
        target: target.clone(),
        emoji: "👍".into(),
        added,
        at: 1,
    };
    // Five clicks: on, off, on, off, on.
    for (i, added) in [true, false, true, false, true].into_iter().enumerate() {
        connection.settle(
            click(added),
            false,
            start + Duration::from_millis(i as u64 * 100),
        );
    }
    connection.settled(start + Duration::from_millis(1_000));
    assert!(connection.queue.is_empty(), "still settling");
    connection.settled(start + Duration::from_millis(1_500));
    assert_eq!(connection.queue.len(), 1);
    assert!(connection.queue[0].added);
    // Clicks that end where they started send nothing.
    let mut connection = Connection::new(start);
    connection.settle(click(true), false, start);
    connection.settle(click(false), false, start);
    connection.settled(start + Duration::from_secs(2));
    assert!(connection.queue.is_empty());
}

#[test]
fn a_sender_gets_a_burst_of_twenty_and_then_two_per_second() {
    let start = Instant::now();
    let mut bucket = Bucket::full(start);
    assert_eq!((0..100).filter(|_| bucket.take(start)).count(), 20);
    // 100 notices within 5 seconds: the burst and what 5 seconds refill.
    let mut bucket = Bucket::full(start);
    let taken = (0..100u64)
        .filter(|n| bucket.take(start + Duration::from_millis(n * 50)))
        .count();
    assert_eq!(taken, 29);
}
