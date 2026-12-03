//! History sync between two Mumcord engines against the local test server (AC-1.51,
//! AC-1.51c), deleted history staying deleted (issue #119), and locked channels shared only
//! with people inside them (issue #382). `testenv/up.sh v15`, then:
//! `MUMCORD_LIVE=1 cargo test -p mumcord-engine --features test-backend --test live_history_sync -- --ignored --test-threads=1`
#![cfg(feature = "test-backend")]

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use mumbot::{Bot, BotConfig, UserCheck, env};
use mumcord_engine::EventReceiver;
use mumcord_engine::{
    ChatMessageView, Engine, EngineEvent, PasswordChange, SecretStore, ServerFields, ServerView,
    Snapshot,
};
// The bot speaks the published protocol crate it was built with.
use mumbot::protocol::proto;

const WAIT: Duration = Duration::from_secs(20);

fn live() -> bool {
    let on = std::env::var("MUMCORD_LIVE").is_ok_and(|v| v == "1");
    if !on {
        eprintln!("skipped: set MUMCORD_LIVE=1 and start the test servers");
    }
    on
}

fn unique(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    format!("{prefix}-{:06x}", (nanos ^ std::process::id()) & 0xff_ffff)
}

fn work_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("work dir");
    dir
}

async fn wait_for<T>(
    rx: &mut EventReceiver,
    what: &str,
    mut pick: impl FnMut(&EngineEvent) -> Option<T>,
) -> T {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let event = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for {what}"))
            .expect("event stream open");
        if let Some(found) = pick(&event) {
            return found;
        }
    }
}

async fn wait_message(rx: &mut EventReceiver, contains: &str) -> ChatMessageView {
    wait_for(rx, contains, |e| match e {
        EngineEvent::MessageReceived(m) if m.body.contains(contains) => Some((**m).clone()),
        _ => None,
    })
    .await
}

/// Collects synced messages of `channel` until its sync ends; returns them and the count.
async fn wait_sync(rx: &mut EventReceiver, channel: u32) -> (Vec<ChatMessageView>, u32) {
    let mut synced = Vec::new();
    let added = wait_for(rx, "history sync", |e| match e {
        EngineEvent::HistorySynced {
            channel_id,
            messages,
        } if *channel_id == channel => {
            synced.extend(messages.iter().cloned());
            None
        }
        EngineEvent::HistorySyncStatus {
            channel_id,
            running: false,
            added,
            ..
        } if *channel_id == channel => Some(*added),
        _ => None,
    })
    .await;
    (synced, added)
}

async fn start_engine(dir: &Path, name: &str) -> (Engine, EventReceiver) {
    let (engine, rx) = Engine::new(
        &dir.join("data"),
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    engine
        .identity_create(name.to_owned(), None)
        .await
        .expect("identity");
    (engine, rx)
}

async fn add_server(engine: &Engine, name: &str) -> ServerView {
    engine
        .server_add(ServerFields {
            label: "test".into(),
            address: "127.0.0.1".into(),
            port: common::v15(),
            username: name.into(),
            password: match env::testenv_var("SERVER_PASSWORD") {
                Some(p) => PasswordChange::Set(p),
                None => PasswordChange::Keep,
            },
        })
        .await
        .expect("server")
}

/// Connects, trusting the server certificate on first use.
async fn connect(engine: &Engine, rx: &mut EventReceiver, server: &ServerView) -> Snapshot {
    engine.connect(server.id, None).expect("connect");
    loop {
        let event = wait_for(rx, "sync", |e| match e {
            EngineEvent::CertTrustRequired { .. } | EngineEvent::ServerSynced(_) => Some(e.clone()),
            _ => None,
        })
        .await;
        match event {
            EngineEvent::CertTrustRequired {
                server_id,
                fingerprint,
                ..
            } => engine
                .cert_trust_decide(server_id, &fingerprint, true)
                .expect("trust"),
            EngineEvent::ServerSynced(s) => return *s,
            _ => unreachable!(),
        }
    }
}

fn channel(snapshot: &Snapshot, name: &str) -> u32 {
    snapshot
        .channels
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("channel {name}"))
        .id
}

fn in_channel(name: &str) -> UserCheck {
    UserCheck {
        in_channel: Some(name.into()),
        ..UserCheck::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn late_joiner_receives_missed_lobby_messages() {
    if !live() {
        return;
    }
    // SAFETY: set before any audio thread exists; tests run with --test-threads=1.
    unsafe { std::env::set_var("MUMCORD_AUDIO_BACKEND", "null") };
    let dir = work_dir("engine-live-history-sync");
    let (a_name, b_name, bot_name) = (unique("mc-hsa"), unique("mc-hsb"), unique("mc-hsbot"));
    let (a, mut a_rx) = start_engine(&dir.join("a"), &a_name).await;
    let (b, mut b_rx) = start_engine(&dir.join("b"), &b_name).await;
    let (_admin, bot, room) = temp_room(&dir, &bot_name).await;

    // A stays in the room while messages are sent; one private message too.
    let a_server = add_server(&a, &a_name).await;
    let snapshot = connect(&a, &mut a_rx, &a_server).await;
    let lobby = channel(&snapshot, &room);
    a.join_channel(only_server(&a), lobby)
        .expect("A joins the room");
    bot.wait_user(&a_name, &in_channel(&room))
        .await
        .expect("A in the room");
    for body in ["first missed", "second missed", "third missed"] {
        bot.send_channel(Some(&room), body).expect("send");
        wait_message(&mut a_rx, body).await;
    }
    bot.send_private(&a_name, "private psst").expect("pm");
    wait_message(&mut a_rx, "private psst").await;
    // B's join must be clearly later than the messages (timestamps have second precision).
    tokio::time::sleep(Duration::from_millis(1100)).await;

    // B joins later and gets the missed messages from A's history, in order.
    let b_server = add_server(&b, &b_name).await;
    connect(&b, &mut b_rx, &b_server).await;
    b.join_channel(only_server(&b), lobby)
        .expect("B joins the room");
    let (synced, added) = wait_sync(&mut b_rx, lobby).await;
    let bodies: Vec<&str> = synced.iter().map(|m| m.body.as_str()).collect();
    assert_eq!(bodies, ["first missed", "second missed", "third missed"]);
    assert_eq!(added, 3);
    assert!(
        synced
            .iter()
            .all(|m| m.synced_from.as_deref() == Some(a_name.as_str()))
    );
    assert!(synced.iter().all(|m| m.sender_name == bot_name));
    // The stored copies keep their origin, so the marker survives reopening the chat.
    let stored = b
        .history_load(
            only_server(&b),
            mumcord_engine::ConversationRef::Channel { channel_id: lobby },
            None,
            50,
        )
        .expect("history");
    assert_eq!(
        stored
            .iter()
            .filter(|m| m.synced_from.as_deref() == Some(a_name.as_str()))
            .count(),
        3
    );

    // A message after B's join arrives live and is not synced again by "load earlier".
    bot.send_channel(Some(&room), "live after join")
        .expect("send");
    wait_message(&mut b_rx, "live after join").await;
    b.history_sync_request(only_server(&b), lobby, None)
        .expect("load earlier");
    let (again, added) = wait_sync(&mut b_rx, lobby).await;
    assert!(again.is_empty(), "nothing new: {again:?}");
    assert_eq!(added, 0);

    // With sharing off on A, B gets nothing of what it missed while away.
    let mut settings = a.settings().expect("settings");
    settings.history_sharing = false;
    a.update_settings(settings).await.expect("save");
    b.join_channel(only_server(&b), 0)
        .expect("B leaves the room");
    tokio::time::sleep(Duration::from_millis(500)).await;
    bot.send_channel(Some(&room), "missed while away")
        .expect("send");
    wait_message(&mut a_rx, "missed while away").await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    b.join_channel(only_server(&b), lobby)
        .expect("B rejoins the room");
    let (none, added) = wait_sync(&mut b_rx, lobby).await;
    assert!(none.is_empty());
    assert_eq!(added, 0);

    a.disconnect(only_server(&a));
    b.disconnect(only_server(&b));
}

/// A temporary channel of its own keeps other clients' chatter out of the history. Only an
/// admin may create it; it moves its creator in and disappears when everybody has left, so the
/// returned admin must stay connected for the whole test. The bot `bot_name` is in the room.
async fn temp_room(dir: &Path, bot_name: &str) -> (Bot, Bot, String) {
    let bot = Bot::connect(BotConfig {
        data_dir: Some(dir.join("bot")),
        ..BotConfig::new(bot_name, common::v15())
    })
    .await
    .expect("bot");
    let room = unique("mc-hsroom");
    let admin = Bot::connect(BotConfig::superuser(common::v15()))
        .await
        .expect("SuperUser bot (SUPERUSER_PASSWORD in testenv/.env)");
    admin
        .handle()
        .send_channel_state(proto::ChannelState {
            parent: Some(0),
            name: Some(room.clone()),
            temporary: Some(true),
            ..Default::default()
        })
        .expect("create channel");
    admin
        .wait_user("SuperUser", &in_channel(&room))
        .await
        .expect("room created");
    // The bot learns of the new channel a moment after the admin did.
    for _ in 0..50 {
        if bot.channel_id(&room).is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    bot.join(&room).await.expect("bot joins the room");
    (admin, bot, room)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn deleted_history_stays_deleted_after_rejoining() {
    if !live() {
        return;
    }
    // SAFETY: set before any audio thread exists; tests run with --test-threads=1.
    unsafe { std::env::set_var("MUMCORD_AUDIO_BACKEND", "null") };
    let dir = work_dir("engine-live-history-deleted");
    let (a_name, b_name, bot_name) = (unique("mc-hda"), unique("mc-hdb"), unique("mc-hdbot"));
    let (a, mut a_rx) = start_engine(&dir.join("a"), &a_name).await;
    let (b, mut b_rx) = start_engine(&dir.join("b"), &b_name).await;
    let (_admin, bot, room) = temp_room(&dir, &bot_name).await;

    // B is in the room for the whole conversation, so B holds all of it.
    let b_server = add_server(&b, &b_name).await;
    let snapshot = connect(&b, &mut b_rx, &b_server).await;
    let lobby = channel(&snapshot, &room);
    b.join_channel(only_server(&b), lobby)
        .expect("B joins the room");
    bot.wait_user(&b_name, &in_channel(&room))
        .await
        .expect("B in the room");
    for body in ["old one", "old two"] {
        bot.send_channel(Some(&room), body).expect("send");
        wait_message(&mut b_rx, body).await;
    }
    tokio::time::sleep(Duration::from_millis(1100)).await;

    // A joins, gets the messages from B and deletes them.
    let a_server = add_server(&a, &a_name).await;
    connect(&a, &mut a_rx, &a_server).await;
    let a_id = only_server(&a);
    a.join_channel(a_id, lobby).expect("A joins the room");
    let (synced, _) = wait_sync(&mut a_rx, lobby).await;
    assert_eq!(synced.len(), 2, "A first gets B's copies");
    let room_ref = mumcord_engine::ConversationRef::Channel { channel_id: lobby };
    a.history_clear(mumcord_engine::HistoryScope::Conversation {
        server_id: a_id,
        conversation: room_ref.clone(),
    })
    .expect("A deletes the room's history");

    // A leaves; a message sent meanwhile is new to A and may be synced. It is sent more than the
    // clock-skew margin after the clear, which skips the first seconds after it.
    a.join_channel(a_id, 0).expect("A leaves the room");
    tokio::time::sleep(Duration::from_millis(6000)).await;
    bot.send_channel(Some(&room), "while away").expect("send");
    wait_message(&mut b_rx, "while away").await;
    tokio::time::sleep(Duration::from_millis(1100)).await;

    // A rejoins: B answers, but only with what came after the clear.
    a.join_channel(a_id, lobby).expect("A rejoins the room");
    let (synced, added) = wait_sync(&mut a_rx, lobby).await;
    let bodies: Vec<&str> = synced.iter().map(|m| m.body.as_str()).collect();
    assert_eq!(bodies, ["while away"]);
    assert_eq!(added, 1);
    a.history_sync_request(a_id, lobby, None)
        .expect("load earlier");
    let (again, _) = wait_sync(&mut a_rx, lobby).await;
    assert!(again.is_empty(), "nothing older comes back: {again:?}");
    let stored = a.history_load(a_id, room_ref, None, 50).expect("history");
    let bodies: Vec<&str> = stored.iter().map(|m| m.body.as_str()).collect();
    assert_eq!(bodies, ["while away"]);

    a.disconnect(a_id);
    b.disconnect(only_server(&b));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_password_channel_shares_history_only_with_members_who_know_the_password() {
    if !live() {
        return;
    }
    // SAFETY: set before any audio thread exists; tests run with --test-threads=1.
    unsafe { std::env::set_var("MUMCORD_AUDIO_BACKEND", "null") };
    let dir = work_dir("engine-live-history-locked");
    let (a_name, b_name, c_name) = (unique("mc-hla"), unique("mc-hlb"), unique("mc-hlc"));
    let (a, mut a_rx) = start_engine(&dir.join("a"), &a_name).await;
    let (b, mut b_rx) = start_engine(&dir.join("b"), &b_name).await;
    let (c, mut c_rx) = start_engine(&dir.join("c"), &c_name).await;
    let (admin, _bot, room) = temp_room(&dir, &unique("mc-hlbot")).await;
    admin.require_token(&room, "pw382").await.expect("ACL");

    // A enters with the password; the admin (inside) posts while A is there.
    let a_server = add_server(&a, &a_name).await;
    let snapshot = connect(&a, &mut a_rx, &a_server).await;
    let locked = channel(&snapshot, &room);
    a.channel_join_with_password(only_server(&a), locked, "pw382".into())
        .await
        .expect("A joins with the password");
    admin
        .wait_user(&a_name, &in_channel(&room))
        .await
        .expect("A in the locked room");
    for body in ["locked one", "locked two"] {
        admin.send_channel(Some(&room), body).expect("send");
        wait_message(&mut a_rx, body).await;
    }
    tokio::time::sleep(Duration::from_millis(1100)).await;

    // AC-1: C knows no password. "Follow all" skips the room, following it alone brings no
    // history and "load earlier" is refused.
    let c_server = add_server(&c, &c_name).await;
    connect(&c, &mut c_rx, &c_server).await;
    let c_id = only_server(&c);
    c.channel_follow_all(c_id).await.expect("follow all");
    assert!(
        c.history_sync_request(c_id, locked, None).is_err(),
        "follow all did not follow the locked room"
    );
    c.channel_follow(c_id, locked).await.expect("C listens");
    let refused = c
        .history_sync_request(c_id, locked, None)
        .expect_err("load earlier is refused");
    assert_eq!(refused.kind, mumcord_engine::ErrorKind::PermissionDenied);

    // AC-2: B enters with the password later, proves it to A and gets A's history.
    let b_server = add_server(&b, &b_name).await;
    connect(&b, &mut b_rx, &b_server).await;
    b.channel_join_with_password(only_server(&b), locked, "pw382".into())
        .await
        .expect("B joins with the password");
    let (synced, added) = wait_sync(&mut b_rx, locked).await;
    let bodies: Vec<&str> = synced.iter().map(|m| m.body.as_str()).collect();
    assert_eq!(bodies, ["locked one", "locked two"]);
    assert_eq!(added, 2);
    assert!(
        synced
            .iter()
            .all(|m| m.synced_from.as_deref() == Some(a_name.as_str()))
    );

    // C, still only following, never received any of it.
    while let Ok(event) = c_rx.try_recv() {
        if let EngineEvent::HistorySynced { channel_id, .. } = event {
            assert_ne!(channel_id, locked, "C got locked history");
        }
    }

    a.disconnect(only_server(&a));
    b.disconnect(only_server(&b));
    c.disconnect(c_id);
}

/// The test's only connected server (0, which no call accepts, when none is).
fn only_server(engine: &Engine) -> mumcord_engine::ServerId {
    engine
        .connections()
        .first()
        .and_then(mumcord_engine::ConnState::server_id)
        .unwrap_or(0)
}

/// Collects the synced messages of `channel` until its sync ends; returns them and the end.
async fn wait_sync_end(
    rx: &mut EventReceiver,
    channel: u32,
) -> (Vec<ChatMessageView>, mumcord_engine::HistorySyncEnd) {
    let mut synced = Vec::new();
    let end = wait_for(rx, "history sync end", |e| match e {
        EngineEvent::HistorySynced {
            channel_id,
            messages,
        } if *channel_id == channel => {
            synced.extend(messages.iter().cloned());
            None
        }
        EngineEvent::HistorySyncStatus {
            channel_id,
            end: Some(end),
            ..
        } if *channel_id == channel => Some(end.clone()),
        _ => None,
    })
    .await;
    (synced, end)
}

/// The requester no longer names a 7-day start, but a Mumcord client that answers still shares
/// only its last 7 days (spec 16, FR-16.14, FR-16.15, AC-16.1).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_client_holder_shares_seven_days_however_far_back_is_asked() {
    const DAY: i64 = 24 * 60 * 60 * 1000;
    if !live() {
        return;
    }
    // SAFETY: set before any audio thread exists; tests run with --test-threads=1.
    unsafe { std::env::set_var("MUMCORD_AUDIO_BACKEND", "null") };
    let dir = work_dir("engine-live-history-paging");
    let (a_name, b_name, bot_name) = (unique("mc-hpa"), unique("mc-hpb"), unique("mc-hpbot"));
    let (a, mut a_rx) = start_engine(&dir.join("a"), &a_name).await;
    let (b, mut b_rx) = start_engine(&dir.join("b"), &b_name).await;
    let (_admin, bot, room) = temp_room(&dir, &bot_name).await;

    let a_server = add_server(&a, &a_name).await;
    let snapshot = connect(&a, &mut a_rx, &a_server).await;
    let lobby = channel(&snapshot, &room);
    a.join_channel(only_server(&a), lobby)
        .expect("A joins the room");
    bot.wait_user(&a_name, &in_channel(&room))
        .await
        .expect("A in the room");
    bot.send_channel(Some(&room), "sent today").expect("send");
    wait_message(&mut a_rx, "sent today").await;
    // The stored message is flushed to the database before the back-dated ones join it.
    tokio::time::sleep(Duration::from_millis(1500)).await;

    // A's history also holds messages from 3 and from 10 days ago (back-dated test data).
    {
        let store = mumcord_store::Store::open(&dir.join("a").join("data")).expect("A's store");
        let conversation = mumcord_store::Conversation::Channel(room.clone());
        let stored = store
            .messages(only_server(&a), &conversation, 10)
            .expect("A's history");
        assert_eq!(
            stored.len(),
            1,
            "the room's history is stored under its name"
        );
        let now = stored[0].sent_at;
        for (age, body) in [(10 * DAY, "ten days old"), (3 * DAY, "three days old")] {
            store
                .append_message(
                    only_server(&a),
                    &mumcord_store::NewChatMessage {
                        conversation: conversation.clone(),
                        sender_name: bot_name.clone(),
                        sender_cert_hash: None,
                        sent_at: now - age,
                        body: body.into(),
                    },
                )
                .expect("back-dated message");
        }
        // Written through a second handle: A itself stores nothing more in this test.
        store.flush_pending().expect("written");
    }
    tokio::time::sleep(Duration::from_millis(1100)).await;

    // B joins: everything of the last 7 days arrives, in order; the older message does not.
    let b_server = add_server(&b, &b_name).await;
    connect(&b, &mut b_rx, &b_server).await;
    b.join_channel(only_server(&b), lobby)
        .expect("B joins the room");
    let (synced, end) = wait_sync_end(&mut b_rx, lobby).await;
    let bodies: Vec<&str> = synced.iter().map(|m| m.body.as_str()).collect();
    assert_eq!(bodies, ["three days old", "sent today"]);
    assert!(
        synced
            .iter()
            .all(|m| m.synced_from.as_deref() == Some(a_name.as_str()))
    );
    assert_eq!(end, mumcord_engine::HistorySyncEnd::Exhausted);

    // "Load earlier" asks for everything older and still gets nothing from a client.
    b.history_sync_request(only_server(&b), lobby, None)
        .expect("load earlier");
    let (older, end) = wait_sync_end(&mut b_rx, lobby).await;
    assert!(older.is_empty(), "nothing older than 7 days: {older:?}");
    assert_eq!(end, mumcord_engine::HistorySyncEnd::Exhausted);

    a.disconnect(only_server(&a));
    b.disconnect(only_server(&b));
}

/// Spec 16 phase E (AC-16.21, AC-16.22): B was away while A's change log got the deletion of
/// one of A's own messages (written directly, as the edit/delete feature will write it). On
/// coming back, B's sync round asks A for its changes over plugin data, carries out the
/// author-verified deletion, keeps a deletion marker and stores its cursor.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_deletion_from_the_authors_change_log_reaches_a_returning_member() {
    if !live() {
        return;
    }
    // SAFETY: set before any audio thread exists; tests run with --test-threads=1.
    unsafe { std::env::set_var("MUMCORD_AUDIO_BACKEND", "null") };
    let dir = work_dir("engine-live-history-changes");
    let (a_name, b_name, bot_name) = (unique("mc-hca"), unique("mc-hcb"), unique("mc-hcbot"));
    let (a, mut a_rx) = start_engine(&dir.join("a"), &a_name).await;
    let (b, mut b_rx) = start_engine(&dir.join("b"), &b_name).await;
    let (_admin, bot, room) = temp_room(&dir, &bot_name).await;
    let a_server = add_server(&a, &a_name).await;
    let snapshot = connect(&a, &mut a_rx, &a_server).await;
    let lobby = channel(&snapshot, &room);
    a.join_channel(only_server(&a), lobby).expect("A joins");
    bot.wait_user(&a_name, &in_channel(&room))
        .await
        .expect("A in");
    let b_server = add_server(&b, &b_name).await;
    connect(&b, &mut b_rx, &b_server).await;
    b.join_channel(only_server(&b), lobby).expect("B joins");
    bot.wait_user(&b_name, &in_channel(&room))
        .await
        .expect("B in");

    let sent = a
        .send_channel_message(only_server(&a), lobby, "please forget this")
        .await
        .expect("A sends");
    let on_b = wait_message(&mut b_rx, "please forget this").await;
    bot.send_channel(Some(&room), "stays").expect("send");
    wait_message(&mut a_rx, "stays").await;
    wait_message(&mut b_rx, "stays").await;

    // B goes offline; changes are asked at most every 10 minutes per connection.
    b.disconnect(only_server(&b));
    let a_store = a.store_handle();
    let (a_cert, seq) = {
        let store = a_store.lock().expect("store");
        let id: i64 = sent.id.parse().expect("stored id");
        let stored = store
            .message_for_change(only_server(&a), id)
            .expect("read")
            .expect("A's message");
        let cert = stored.message.sender_cert_hash.clone().expect("A's cert");
        let seq = store
            .log_change(
                only_server(&a),
                &mumcord_store::LoggedChange {
                    seq: 0,
                    channel_key: room.clone(),
                    kind: mumcord_store::ChangeKind::Delete,
                    ref_key: stored.ref_key.expect("reference key"),
                    sent_at: stored.message.sent_at,
                    at: stored.message.sent_at + 1000,
                    by_cert: cert.clone(),
                    rev: 1,
                    quote_keys: Vec::new(),
                },
            )
            .expect("log")
            .expect("logged");
        (cert, seq)
    };
    tokio::time::sleep(Duration::from_millis(1100)).await;

    connect(&b, &mut b_rx, &b_server).await;
    b.join_channel(only_server(&b), lobby).expect("B rejoins");
    let deleted = wait_for(&mut b_rx, "the deletion", |e| match e {
        EngineEvent::MessageChanged { change, .. }
            if change.message_id == on_b.id && change.deleted_at.is_some() =>
        {
            Some(change.clone())
        }
        _ => None,
    })
    .await;
    assert!(deleted.body.is_empty());
    let b_store = b.store_handle();
    let store = b_store.lock().expect("store");
    let cursor = store
        .sync_cursor(only_server(&b), &a_cert, &room)
        .expect("cursor")
        .expect("stored cursor");
    assert_eq!(cursor.seq, seq + 1);
    let kept = store
        .messages(
            only_server(&b),
            &mumcord_store::Conversation::Channel(room.clone()),
            50,
        )
        .expect("messages");
    assert!(kept.iter().any(|m| m.body == "stays"));
    assert!(!kept.iter().any(|m| m.body.contains("please forget")));
    drop(store);

    a.disconnect(only_server(&a));
    b.disconnect(only_server(&b));
}
