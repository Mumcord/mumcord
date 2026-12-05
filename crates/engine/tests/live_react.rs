//! Reactions on chat messages (spec 27, phase B) against the local test server: live
//! `mumcord.react` notices between two Mumcord clients, and what a receiver refuses. The
//! clients that are not Mumcord (the plain Mumble client, the forger, the flooding bot) are
//! plain protocol connections that send hand-made notices in the layout mumbot uses.
//! `testenv/up.sh v15`, then:
//! `MUMCORD_LIVE=1 cargo test -p mumcord-engine --features test-backend --test live_react -- --ignored --test-threads=1`

#![cfg(feature = "test-backend")]

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mumbot::env;
use mumbot::protocol::{ConnectConfig, Connection, Event, TextTarget};
use mumcord_engine::history_sync::hash::{Content, ref_key};
use mumcord_engine::msgedit::FEATURE;
use mumcord_engine::react::wire::{self, Action, MessageRef, Notice};
use mumcord_engine::react::{DATA_ID, ReactionView};
use mumcord_engine::{
    ChatMessageView, ConversationRef, Engine, EngineEvent, EventReceiver, PasswordChange,
    SecretStore, ServerFields, ServerId, Snapshot,
};

const WAIT: Duration = Duration::from_secs(20);
/// How long nothing must happen before a test says that nothing happened.
const QUIET: Duration = Duration::from_secs(5);

fn live() -> bool {
    let on = std::env::var("MUMCORD_LIVE").is_ok_and(|v| v == "1");
    if !on {
        eprintln!("skipped: set MUMCORD_LIVE=1 and start the test servers");
    }
    on
}

fn unique(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    format!("{prefix}-{:06x}", (nanos ^ std::process::id()) & 0xff_ffff)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn work_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("work dir");
    // SAFETY: set before any audio thread exists; tests run with --test-threads=1.
    unsafe { std::env::set_var("MUMCORD_AUDIO_BACKEND", "null") };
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

/// One Mumcord client with its own profile.
struct Client {
    engine: Engine,
    rx: EventReceiver,
    server: ServerId,
    name: String,
    lobby: u32,
    data: PathBuf,
}

async fn connect(engine: &Engine, rx: &mut EventReceiver, server: ServerId) -> Snapshot {
    engine.connect(server, None).expect("connect");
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

fn lobby_of(snapshot: &Snapshot) -> u32 {
    snapshot
        .channels
        .iter()
        .find(|c| c.name == "Lobby")
        .expect("Lobby")
        .id
}

/// Starts a Mumcord client `who` and puts it into the Lobby.
async fn client(dir: &Path, who: &str) -> Client {
    let data = dir.join(who);
    let secrets = SecretStore::in_memory();
    let (engine, mut rx) =
        Engine::new(&data, secrets.reopen(), tokio::runtime::Handle::current()).expect("engine");
    engine
        .identity_create(format!("{who} Tester"), None)
        .await
        .expect("identity");
    let name = unique(who);
    let server = engine
        .server_add(ServerFields {
            label: format!("test {who}"),
            address: "127.0.0.1".into(),
            port: common::v15(),
            username: name.clone(),
            password: match env::testenv_var("SERVER_PASSWORD") {
                Some(p) => PasswordChange::Set(p),
                None => PasswordChange::Keep,
            },
        })
        .await
        .expect("server")
        .id;
    let snapshot = connect(&engine, &mut rx, server).await;
    let lobby = lobby_of(&snapshot);
    engine.join_channel(server, lobby).expect("join Lobby");
    Client {
        engine,
        rx,
        server,
        name,
        lobby,
        data,
    }
}

impl Client {
    fn conversation(&self) -> ConversationRef {
        ConversationRef::Channel {
            channel_id: self.lobby,
        }
    }

    fn user(&self, name: &str) -> mumcord_engine::UserView {
        self.engine
            .snapshot()
            .expect("synced")
            .users
            .into_iter()
            .find(|u| u.name == name)
            .unwrap_or_else(|| panic!("{name} not on the server"))
    }

    /// Waits until this client knows that `name` carries out change notices and sits in the
    /// Lobby: from then on a notice is addressed to them.
    async fn knows(&mut self, name: &str) {
        let deadline = Instant::now() + WAIT;
        loop {
            let users = self.engine.snapshot().expect("synced").users;
            let ready = users.iter().any(|u| {
                u.name == name
                    && u.channel_id == self.lobby
                    && u.mumcord_features
                        .as_ref()
                        .is_some_and(|f| f.iter().any(|f| f == FEATURE))
            });
            if ready {
                return;
            }
            assert!(Instant::now() < deadline, "{name} never said hello");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn say(&self, html: &str) -> ChatMessageView {
        self.engine
            .send_channel_message(self.server, self.lobby, html)
            .await
            .expect("send")
    }

    fn history(&self) -> Vec<ChatMessageView> {
        self.engine
            .history_load(self.server, self.conversation(), None, 100)
            .expect("history")
    }

    fn shown(&self, id: &str) -> ChatMessageView {
        self.history()
            .into_iter()
            .find(|m| m.id == id)
            .unwrap_or_else(|| panic!("message {id} in the history"))
    }

    /// Runs `sql` on this client's database, as a second program would.
    fn sql(&self, sql: &str) -> String {
        let out = std::process::Command::new("sqlite3")
            .arg(self.data.join("mumcord.sqlite3"))
            .arg(".timeout 5000")
            .arg(sql)
            .output()
            .expect("sqlite3");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }
}

/// A program that is not Mumcord: it says no hello and reads no notice.
async fn plain(dir: &Path, name: &str, certificate: bool) -> Connection {
    let identity = certificate
        .then(|| mumbot::cert::load_or_create(&dir.join("certs"), name).expect("certificate"));
    let connection = mumbot::protocol::connect(ConnectConfig {
        host: env::HOST.into(),
        port: common::v15(),
        username: name.to_owned(),
        password: env::testenv_var("SERVER_PASSWORD"),
        tokens: Vec::new(),
        identity,
        verify_cert: std::sync::Arc::new(|_| true),
        login_timeout: WAIT,
    })
    .await
    .expect("plain client");
    let lobby = connection
        .handle
        .with_state(|s| {
            s.channels
                .values()
                .find(|c| c.name == "Lobby")
                .map(|c| c.id)
        })
        .expect("Lobby");
    connection.handle.join_channel(lobby).expect("join Lobby");
    tokio::time::sleep(Duration::from_millis(500)).await;
    connection
}

fn say_plain(connection: &Connection, html: &str) {
    let lobby = connection
        .handle
        .with_state(|s| s.own_user().map(|u| u.channel_id))
        .expect("own channel");
    connection
        .handle
        .send_text(&TextTarget::channel(lobby), html)
        .expect("send");
}

/// What a plain client was sent since the last call: chat texts, and plugin data ids.
fn received(connection: &mut Connection) -> (Vec<String>, Vec<String>) {
    let (mut texts, mut data) = (Vec::new(), Vec::new());
    while let Ok(event) = connection.events.try_recv() {
        match event {
            Event::TextMessage(message) => texts.push(message.message),
            Event::PluginData(packet) => data.push(packet.data_id),
            _ => {}
        }
    }
    (texts, data)
}

/// The chips of the message `id` from the next `reactionsChanged` for it.
async fn wait_reactions(rx: &mut EventReceiver, id: &str) -> Vec<ReactionView> {
    wait_for(rx, "reactions", |e| match e {
        EngineEvent::ReactionsChanged {
            message_id,
            reactions,
            ..
        } if message_id == id => Some(reactions.clone()),
        _ => None,
    })
    .await
}

/// `(emoji, count, own)` of each chip, in order.
fn chips(reactions: &[ReactionView]) -> Vec<(String, u32, bool)> {
    reactions
        .iter()
        .map(|r| (r.emoji.clone(), r.count, r.own))
        .collect()
}

/// Waits until `client`'s message `id` shows the chips `want`.
async fn shows(client: &Client, id: &str, want: &[(&str, u32, bool)]) {
    let want: Vec<_> = want
        .iter()
        .map(|(e, c, o)| ((*e).to_owned(), *c, *o))
        .collect();
    let deadline = Instant::now() + WAIT;
    loop {
        let now = chips(&client.shown(id).reactions);
        if now == want {
            return;
        }
        assert!(Instant::now() < deadline, "{now:?} instead of {want:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// A reaction notice of a plain connection for the Lobby message `original` of `name`.
fn react_notice(
    name: &str,
    cert: Option<&str>,
    original: &str,
    sent_at: i64,
    emoji: &str,
    add: bool,
    at: i64,
) -> Notice {
    Notice {
        action: if add { Action::Add } else { Action::Remove },
        channel: Some("Lobby".to_owned()),
        message: MessageRef {
            k: ref_key(&Content {
                channel: "Lobby",
                sender_name: name,
                sender_cert_hash: cert,
                sent_at: 0,
                body: original,
            }),
            ts: sent_at,
        },
        now: now_ms(),
        at,
        emoji: emoji.to_owned(),
    }
}

fn send_react(connection: &Connection, to: &[u32], document: u32, notice: &Notice) {
    let bytes = wire::encode(notice).expect("notice");
    for packet in wire::packets(document, &bytes) {
        connection
            .handle
            .send_plugin_data(to, DATA_ID, packet)
            .expect("plugin data");
    }
}

fn refusals(client: &Client) -> u64 {
    client.engine.reaction_refusals(client.server)
}

/// AC-27.10, AC-27.11, AC-27.16: A reacts to B's message and B sees it; B adds and removes its
/// own; quick clicks send one notice; a plain Mumble client receives nothing; an edit keeps the
/// chips and a deletion erases them in both databases.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn reactions_reach_mumcord_clients_and_nobody_else() {
    if !live() {
        return;
    }
    let dir = work_dir("live_react_basic");
    let mut a = client(&dir, "alex").await;
    let mut b = client(&dir, "bea").await;
    let mut other = plain(&dir, &unique("mumble"), true).await;
    a.knows(&b.name).await;
    b.knows(&a.name).await;
    let marker = unique("rq");
    let sent = b.say(&format!("{marker} raid at eight")).await;
    let at_a = wait_message(&mut a.rx, &marker).await;
    let _ = received(&mut other);

    let started = Instant::now();
    let own = a
        .engine
        .message_react(a.server, &at_a.id, "👍", true)
        .expect("react");
    assert_eq!(chips(&own), [("👍".to_owned(), 1, true)]);
    let seen = wait_reactions(&mut b.rx, &sent.id).await;
    assert_eq!(chips(&seen), [("👍".to_owned(), 1, false)]);
    assert_eq!(seen[0].reactors[0].name, a.name);
    eprintln!("reaction shown on B after {:?}", started.elapsed());

    // B adds and removes its own (❤ is normalized to ❤️).
    b.engine
        .message_react(b.server, &sent.id, "👍", true)
        .expect("react");
    shows(&a, &at_a.id, &[("👍", 2, true)]).await;
    b.engine
        .message_react(b.server, &sent.id, "👍", false)
        .expect("unreact");
    shows(&a, &at_a.id, &[("👍", 1, true)]).await;
    let heart = b
        .engine
        .message_react(b.server, &sent.id, "❤", true)
        .expect("heart");
    assert_eq!(heart[1].emoji, "❤️");
    shows(&a, &at_a.id, &[("👍", 1, true), ("❤️", 1, false)]).await;

    // Five quick clicks: B ends with the reaction, and A gets one notice for it.
    for add in [true, false, true, false, true] {
        b.engine
            .message_react(b.server, &sent.id, "🎉", add)
            .expect("click");
    }
    shows(
        &a,
        &at_a.id,
        &[("👍", 1, true), ("❤️", 1, false), ("🎉", 1, false)],
    )
    .await;
    assert_eq!(
        a.sql("SELECT COUNT(*) FROM chat_reaction WHERE emoji = '🎉'"),
        "1"
    );

    // Nothing reached the plain client: no plugin data, no stray text.
    tokio::time::sleep(QUIET).await;
    let (texts, data) = received(&mut other);
    assert!(texts.iter().all(|t| !t.contains("👍")), "{texts:?}");
    assert!(data.iter().all(|d| d != DATA_ID), "{data:?}");

    // An edit keeps the chips; a deletion erases them on both sides.
    let edited = b
        .engine
        .edit_message(b.server, &sent.id, &format!("{marker} raid at nine"), None)
        .expect("edit");
    assert!(edited.edited_at.is_some());
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(a.shown(&at_a.id).reactions.len(), 3);
    b.engine
        .delete_message(b.server, &sent.id, None)
        .expect("delete");
    let deadline = Instant::now() + WAIT;
    while a.shown(&at_a.id).deleted_at.is_none() {
        assert!(Instant::now() < deadline, "the deletion did not arrive");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(a.shown(&at_a.id).reactions.is_empty());
    assert_eq!(a.sql("SELECT COUNT(*) FROM chat_reaction"), "0");
    assert_eq!(b.sql("SELECT COUNT(*) FROM chat_reaction"), "0");
}

/// AC-27.14, AC-27.16 (last part): a notice of C for A's message counts as C's reaction and
/// cannot remove A's; a reaction for a deleted message is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_notice_is_always_the_senders_own_reaction() {
    if !live() {
        return;
    }
    let dir = work_dir("live_react_forge");
    let mut a = client(&dir, "alex").await;
    let mut b = client(&dir, "bea").await;
    a.knows(&b.name).await;
    let name = unique("carl");
    let carl = plain(&dir, &name, true).await;
    let marker = unique("fg");
    let original = format!("{marker} hello");
    let sent = a.say(&original).await;
    let at_b = wait_message(&mut b.rx, &marker).await;
    a.engine
        .message_react(a.server, &sent.id, "👍", true)
        .expect("react");
    shows(&b, &at_b.id, &[("👍", 1, false)]).await;

    let a_cert = b.user(&a.name).cert_hash;
    let to = [b.user(&b.name).session];
    let now = now_ms();
    let add = react_notice(
        &a.name,
        a_cert.as_deref(),
        &original,
        at_b.sent_at,
        "😂",
        true,
        now,
    );
    send_react(&carl, &to, 1, &add);
    let remove = react_notice(
        &a.name,
        a_cert.as_deref(),
        &original,
        at_b.sent_at,
        "👍",
        false,
        now + 1,
    );
    send_react(&carl, &to, 2, &remove);
    shows(&b, &at_b.id, &[("👍", 1, false), ("😂", 1, false)]).await;
    let shown = b.shown(&at_b.id);
    assert_eq!(shown.reactions[1].reactors[0].name, name);
    assert_eq!(shown.reactions[0].reactors[0].name, a.name);

    // Not one emoji: refused and counted.
    let before = refusals(&b);
    let bad = react_notice(
        &a.name,
        a_cert.as_deref(),
        &original,
        at_b.sent_at,
        "❤",
        true,
        now,
    );
    send_react(&carl, &to, 3, &bad);
    let deadline = Instant::now() + WAIT;
    while refusals(&b) == before {
        assert!(Instant::now() < deadline, "the notice was not refused");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // After the deletion, a late reaction is dropped.
    a.engine
        .delete_message(a.server, &sent.id, None)
        .expect("delete");
    while b.shown(&at_b.id).deleted_at.is_none() {
        assert!(Instant::now() < deadline, "the deletion did not arrive");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let before = refusals(&b);
    let late = react_notice(
        &a.name,
        a_cert.as_deref(),
        &original,
        at_b.sent_at,
        "🎉",
        true,
        now_ms(),
    );
    send_react(&carl, &to, 4, &late);
    while refusals(&b) == before {
        assert!(
            Instant::now() < deadline,
            "the late reaction was not refused"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(b.sql("SELECT COUNT(*) FROM chat_reaction"), "0");
}

/// AC-27.15: a flood of reaction notices is cut to the burst of 20 and 2 per second. The
/// server itself forwards a burst of 15 plugin messages and then 4 per second and drops the
/// rest, so the flood is sent at the server's pace: everything reaches B, which must refuse
/// what goes beyond its own limit.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_flood_of_reactions_is_cut_to_the_rate_limit() {
    if !live() {
        return;
    }
    let dir = work_dir("live_react_flood");
    let mut b = client(&dir, "bea").await;
    let name = unique("flood");
    let bot = plain(&dir, &name, true).await;
    let marker = unique("fl");
    say_plain(&bot, &marker);
    let at_b = wait_message(&mut b.rx, &marker).await;
    let cert = b.user(&name).cert_hash;
    let to = [b.user(&b.name).session];
    let started = Instant::now();
    let mut sent = 0u32;
    while sent < 60 {
        sent += 1;
        let add = sent % 2 == 1;
        let at = now_ms() + i64::from(sent);
        let notice = react_notice(&name, cert.as_deref(), &marker, at_b.sent_at, "👍", add, at);
        send_react(&bot, &to, sent, &notice);
        if sent > 15 {
            tokio::time::sleep(Duration::from_millis(260)).await;
        }
    }
    tokio::time::sleep(Duration::from_secs(3)).await;
    let refused = refusals(&b);
    eprintln!(
        "flood: {sent} sent, {refused} refused in {:?}",
        started.elapsed()
    );
    // At most the burst and what the time refilled were taken; the rest was refused.
    let allowed = 20 + 2 * started.elapsed().as_secs() + 1;
    assert!(refused + allowed >= u64::from(sent), "{refused} refused");
    assert!(refused >= 10, "the flood was not cut: {refused} refused");
    // B still works.
    say_plain(&bot, &format!("{marker} after the flood"));
    wait_message(&mut b.rx, "after the flood").await;
}
