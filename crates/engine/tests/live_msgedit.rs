//! Editing and deleting chat messages (spec 21, phase A) against the local test server: change
//! notices between Mumcord clients, and everything a receiver must refuse. The clients that
//! are not Mumcord (the plain client, the forger, the guest, the flooding bot) are plain
//! protocol connections that send hand-made notices. `testenv/up.sh v15`, then:
//! `MUMCORD_LIVE=1 cargo test -p mumcord-engine --features test-backend --test live_msgedit -- --ignored --test-threads=1`
#![cfg(feature = "test-backend")]

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mumbot::env;
use mumbot::protocol::{ConnectConfig, Connection, Event, TextTarget};
use mumcord_engine::chat::{MessageChange, PendingChangeKind, PendingChangeState};
use mumcord_engine::history_sync::hash::{Content, ref_key};
use mumcord_engine::msgedit::wire::{self, Change, MessageRef, Notice};
use mumcord_engine::msgedit::{DATA_ID, FEATURE};
use mumcord_engine::{
    ChatMessageView, ConversationRef, Engine, EngineEvent, EventReceiver, PasswordChange,
    SecretStore, ServerFields, ServerId, Snapshot,
};

const WAIT: Duration = Duration::from_secs(20);
/// How long nothing must happen before a test says that nothing happened.
const QUIET: Duration = Duration::from_secs(5);
const HOUR_MS: i64 = 60 * 60 * 1000;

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

async fn wait_unread(rx: &mut EventReceiver, conversation: &ConversationRef) -> u32 {
    wait_for(rx, "the unread count", |e| match e {
        EngineEvent::UnreadChanged(u) if &u.conversation == conversation => Some(u.count),
        _ => None,
    })
    .await
}

async fn wait_change(rx: &mut EventReceiver, what: &str) -> MessageChange {
    wait_for(rx, what, |e| match e {
        EngineEvent::MessageChanged { change, .. } => Some(change.clone()),
        _ => None,
    })
    .await
}

/// The changes that arrive within `within`; for the tests that expect none.
async fn changes_within(rx: &mut EventReceiver, within: Duration) -> Vec<MessageChange> {
    let deadline = tokio::time::Instant::now() + within;
    let mut changes = Vec::new();
    while let Ok(Some(event)) = tokio::time::timeout_at(deadline, rx.recv()).await {
        if let EngineEvent::MessageChanged { change, .. } = event {
            changes.push(change);
        }
    }
    changes
}

/// One Mumcord client with its own profile.
struct Client {
    engine: Engine,
    rx: EventReceiver,
    server: ServerId,
    name: String,
    lobby: u32,
    data: PathBuf,
    secrets: SecretStore,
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
        secrets,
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

    fn refusals(&self) -> u64 {
        self.engine.message_change_refusals(self.server)
    }

    /// Waits until this client refused `count` notices in all.
    async fn refused(&self, count: u64) {
        let deadline = Instant::now() + WAIT;
        while self.refusals() < count {
            assert!(
                Instant::now() < deadline,
                "only {} of {count} notices were refused",
                self.refusals()
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// The database files as they are on disk, the write-ahead log included.
    fn database_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for entry in std::fs::read_dir(&self.data).expect("data dir") {
            let path = entry.expect("entry").path();
            if path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("mumcord.sqlite3"))
            {
                bytes.extend(std::fs::read(path).expect("database file"));
            }
        }
        assert!(!bytes.is_empty(), "no database found");
        bytes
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

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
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

/// The notice for the Lobby message `original` of the author `name` with the certificate
/// hash `cert`, sent at `sent_at`: `body` edits, `None` deletes.
fn lobby_notice(
    name: &str,
    cert: Option<&str>,
    original: &str,
    sent_at: i64,
    body: Option<&str>,
    rev: u32,
) -> Notice {
    let now = now_ms();
    Notice {
        change: match body {
            Some(body) => Change::Edit {
                body: body.to_owned(),
            },
            None => Change::Delete,
        },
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
        now,
        at: now,
        rev,
        quote_keys: Vec::new(),
    }
}

/// Sends `notice` as plugin data from a plain connection to the sessions `to`.
fn send_notice(connection: &Connection, to: &[u32], document: u32, notice: &Notice) {
    let bytes = wire::encode(notice).expect("notice");
    for packet in wire::packets(document, &bytes) {
        connection
            .handle
            .send_plugin_data(to, DATA_ID, packet)
            .expect("plugin data");
    }
}

/// AC-21.2, AC-21.5, AC-21.11 (first sentence), AC-21.13 (no stray text): A edits and deletes
/// in a channel and in a private chat; B shows it; a plain client receives nothing for it; the
/// deleted text is gone from both databases.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn edits_and_deletions_reach_mumcord_clients_and_nobody_else() {
    if !live() {
        return;
    }
    let dir = work_dir("live_msgedit_basic");
    let mut a = client(&dir, "alex").await;
    let mut b = client(&dir, "bea").await;
    let mut other = plain(&dir, &unique("mumble"), true).await;
    a.knows(&b.name).await;
    b.knows(&a.name).await;

    // Channel: an edit.
    let marker = unique("zq");
    let sent = a.say(&format!("{marker} crahs")).await;
    let at_b = wait_message(&mut b.rx, &marker).await;
    let lobby = b.conversation();
    // The engines of one test process share their unread counts, so only the difference
    // says something here.
    let unread_before = wait_unread(&mut b.rx, &lobby).await;
    let mut unread_at_b = unread_before;
    let started = Instant::now();
    let edited = a
        .engine
        .edit_message(a.server, &sent.id, &format!("{marker} crash"), None)
        .expect("edit");
    assert_eq!(edited.body, format!("{marker} crash"));
    assert!(edited.edited_at.is_some() && edited.pending.is_none());
    let change = wait_for(&mut b.rx, "the edit on B", |e| match e {
        EngineEvent::UnreadChanged(u) if u.conversation == lobby => {
            unread_at_b = u.count;
            None
        }
        EngineEvent::MessageChanged { change, .. } => Some(change.clone()),
        _ => None,
    })
    .await;
    eprintln!("the edit reached B after {:?}", started.elapsed());
    assert_eq!(change.message_id, at_b.id);
    assert_eq!(change.body, format!("{marker} crash"));
    assert!(change.edited_at.is_some() && change.deleted_at.is_none());
    assert_eq!(b.shown(&at_b.id).body, format!("{marker} crash"));
    // An edit is no new message: it raised no unread count on its way (FR-21.41).
    assert_eq!(unread_at_b, unread_before);

    // Channel: the deletion. By now the connection is past its first seconds, in which
    // notices wait for the hellos of the others: it shows on B within a second (section 9).
    let started = Instant::now();
    let deleted = a
        .engine
        .delete_message(a.server, &sent.id, None)
        .expect("delete");
    assert!(deleted.deleted_at.is_some() && deleted.body.is_empty());
    // The unread message is no longer counted (FR-21.41), then the placeholder is shown.
    assert_eq!(wait_unread(&mut b.rx, &lobby).await, unread_before - 1);
    let change = wait_change(&mut b.rx, "the deletion on B").await;
    eprintln!("the deletion reached B after {:?}", started.elapsed());
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(change.message_id, at_b.id);
    assert!(change.deleted_at.is_some() && change.body.is_empty());
    // The placeholder keeps name and time.
    let placeholder = b.shown(&at_b.id);
    assert_eq!(placeholder.sender_name, a.name);
    assert_eq!(placeholder.sent_at, at_b.sent_at);
    assert!(placeholder.body.is_empty() && placeholder.deleted_at.is_some());
    // The text is gone from both databases: by query, and from the files themselves.
    for who in [&a, &b] {
        let left = who.sql(&format!(
            "SELECT count(*) FROM chat_message WHERE body LIKE '%{marker}%'"
        ));
        assert_eq!(left, "0");
        assert_eq!(
            who.sql("SELECT count(*) FROM chat_message WHERE deleted_at IS NOT NULL AND body = ''"),
            "1"
        );
        assert!(
            !contains(&who.database_bytes(), &marker),
            "the deleted text is still in the database files of {}",
            who.name
        );
    }

    // Private chat: edit and deletion.
    let pm_marker = unique("pm");
    let b_session = a.user(&b.name).session;
    let sent = a
        .engine
        .send_private_message(a.server, b_session, &format!("{pm_marker} see you at 8"))
        .await
        .expect("private message");
    let at_b = wait_message(&mut b.rx, &pm_marker).await;
    a.engine
        .edit_message(
            a.server,
            &sent.id,
            &format!("{pm_marker} see you at 9"),
            None,
        )
        .expect("edit");
    let change = wait_change(&mut b.rx, "the private edit on B").await;
    assert_eq!(change.message_id, at_b.id);
    assert_eq!(change.body, format!("{pm_marker} see you at 9"));
    a.engine
        .delete_message(a.server, &sent.id, None)
        .expect("delete");
    let change = wait_change(&mut b.rx, "the private deletion on B").await;
    assert_eq!(change.message_id, at_b.id);
    assert!(change.deleted_at.is_some() && change.body.is_empty());
    assert_eq!(
        b.sql(&format!(
            "SELECT count(*) FROM chat_message WHERE body LIKE '%{pm_marker}%'"
        )),
        "0"
    );

    // The plain client got the one channel message as it was sent, and nothing else: no
    // text for any change, and no plugin data of this feature (FR-21.45).
    tokio::time::sleep(Duration::from_secs(1)).await;
    let (texts, data) = received(&mut other);
    assert_eq!(texts, [format!("{marker} crahs")]);
    assert!(!data.iter().any(|id| id == DATA_ID), "{data:?}");
    assert_eq!(b.refusals(), 0);
}

/// AC-21.7: C sends an edit notice and a deletion notice for A's message. Nothing changes on
/// B and the drop counter rises.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_forged_notice_changes_nothing_and_is_counted() {
    if !live() {
        return;
    }
    let dir = work_dir("live_msgedit_forgery");
    let a = client(&dir, "alex").await;
    let mut b = client(&dir, "bea").await;
    let forger = plain(&dir, &unique("carl"), true).await;
    let marker = unique("fg");
    let original = format!("{marker} what Alex said");
    a.say(&original).await;
    let at_b = wait_message(&mut b.rx, &marker).await;
    let a_cert = b.user(&a.name).cert_hash.expect("A's certificate");
    let to = [b.user(&b.name).session];
    // Exactly what A's client would send, but from C's session.
    let cert = Some(a_cert.as_str());
    let edit = lobby_notice(&a.name, cert, &original, now_ms(), Some("forged"), 1);
    let deletion = lobby_notice(&a.name, cert, &original, now_ms(), None, 2);
    send_notice(&forger, &to, 1, &edit);
    send_notice(&forger, &to, 2, &deletion);
    b.refused(2).await;
    assert!(
        changes_within(&mut b.rx, Duration::from_secs(2))
            .await
            .is_empty()
    );
    let shown = b.shown(&at_b.id);
    assert_eq!(shown.body, original);
    assert_eq!((shown.edited_at, shown.deleted_at), (None, None));
    // Malformed data from the same sender is counted too and breaks nothing.
    forger
        .handle
        .send_plugin_data(&to, DATA_ID, b"not a notice".to_vec())
        .expect("plugin data");
    b.refused(3).await;
}

/// AC-21.8: an edit notice for a message older than 24 hours is ignored by B, although it
/// comes from the author's own certificate; the deletion is still carried out. The author is
/// a bot, its message is back-dated in B's database.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn an_edit_of_a_message_older_than_24_hours_is_ignored() {
    if !live() {
        return;
    }
    let dir = work_dir("live_msgedit_old");
    let mut b = client(&dir, "bea").await;
    let name = unique("author");
    let author = plain(&dir, &name, true).await;
    let marker = unique("old");
    let original = format!("{marker} from yesterday");
    say_plain(&author, &original);
    let at_b = wait_message(&mut b.rx, &marker).await;
    // New messages reach the disk with the next batch write.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let back = 25 * HOUR_MS;
    b.sql(&format!(
        "UPDATE chat_message SET sent_at = sent_at - {back} WHERE id = {}",
        at_b.id
    ));
    let cert = b.user(&name).cert_hash.expect("the author's certificate");
    let to = [b.user(&b.name).session];
    let sent_at = at_b.sent_at - back;
    let edit = lobby_notice(&name, Some(&cert), &original, sent_at, Some("rewritten"), 1);
    send_notice(&author, &to, 1, &edit);
    b.refused(1).await;
    assert_eq!(b.shown(&at_b.id).body, original);
    let deletion = lobby_notice(&name, Some(&cert), &original, sent_at, None, 1);
    send_notice(&author, &to, 2, &deletion);
    let change = wait_change(&mut b.rx, "the deletion of the old message").await;
    assert_eq!(change.message_id, at_b.id);
    assert!(change.deleted_at.is_some());
    assert_eq!(b.refusals(), 1);
}

/// AC-21.12: a guest without a certificate edits a message of the current connection and B
/// shows it. After the guest reconnected, and for anyone else who takes the name, the old
/// message cannot be changed any more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_guest_changes_messages_of_the_current_connection_only() {
    if !live() {
        return;
    }
    let dir = work_dir("live_msgedit_guest");
    let mut b = client(&dir, "bea").await;
    let name = unique("guest");
    let guest = plain(&dir, &name, false).await;
    let marker = unique("gs");
    let first = format!("{marker} one");
    let second = format!("{marker} two");
    say_plain(&guest, &first);
    let one = wait_message(&mut b.rx, &first).await;
    say_plain(&guest, &second);
    let two = wait_message(&mut b.rx, &second).await;
    assert_eq!(one.sender_cert_hash, None);
    let to = [b.user(&b.name).session];
    let edited = format!("{marker} one, edited");
    let edit = lobby_notice(&name, None, &first, one.sent_at, Some(&edited), 1);
    send_notice(&guest, &to, 1, &edit);
    let change = wait_change(&mut b.rx, "the guest's edit").await;
    assert_eq!(
        (change.message_id.as_str(), change.body.as_str()),
        (one.id.as_str(), edited.as_str())
    );
    // Someone else, also without a certificate, cannot change the guest's message.
    let stranger = plain(&dir, &unique("stranger"), false).await;
    let forged = lobby_notice(&name, None, &second, two.sent_at, Some("forged"), 1);
    send_notice(&stranger, &to, 1, &forged);
    b.refused(1).await;
    // The guest reconnects under the same name: a new session, which is nobody to B.
    drop(guest);
    wait_for(&mut b.rx, "the guest leaving", |e| match e {
        EngineEvent::UserRemoved { .. } => Some(()),
        _ => None,
    })
    .await;
    let again = plain(&dir, &name, false).await;
    let deletion = lobby_notice(&name, None, &second, two.sent_at, None, 1);
    send_notice(&again, &to, 1, &deletion);
    let rewrite = lobby_notice(&name, None, &first, one.sent_at, Some("taken over"), 2);
    send_notice(&again, &to, 2, &rewrite);
    b.refused(3).await;
    assert!(
        changes_within(&mut b.rx, Duration::from_secs(2))
            .await
            .is_empty()
    );
    assert_eq!(b.shown(&two.id).body, second);
    assert_eq!(b.shown(&one.id).body, edited);
}

/// AC-21.14: a bot floods 50 notices for its own message. B carries out the burst and what
/// the rate allows, refuses the rest and stays responsive.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_flood_of_notices_is_cut_to_the_rate_limit() {
    if !live() {
        return;
    }
    let dir = work_dir("live_msgedit_flood");
    let mut b = client(&dir, "bea").await;
    let name = unique("flood");
    let bot = plain(&dir, &name, true).await;
    let marker = unique("fl");
    let original = format!("{marker} v0");
    say_plain(&bot, &original);
    let at_b = wait_message(&mut b.rx, &marker).await;
    let cert = b.user(&name).cert_hash.expect("the bot's certificate");
    let to = [b.user(&b.name).session];
    let started = Instant::now();
    for rev in 1..=50u32 {
        let body = format!("{marker} v{rev}");
        let edit = lobby_notice(
            &name,
            Some(&cert),
            &original,
            at_b.sent_at,
            Some(&body),
            rev,
        );
        send_notice(&bot, &to, rev, &edit);
    }
    // The connection paces plugin data below the server's limit, so the flood takes as long
    // as the server lets it; it is over when nothing new happened for a while.
    let mut applied = 0u64;
    let mut last = (0, Instant::now());
    let mut lasted = Duration::ZERO;
    while last.1.elapsed() < Duration::from_secs(8) {
        applied += changes_within(&mut b.rx, Duration::from_millis(250))
            .await
            .len() as u64;
        let seen = applied + b.refusals();
        if seen != last.0 {
            last = (seen, Instant::now());
            lasted = started.elapsed();
        }
        if seen >= 50 {
            break;
        }
    }
    let seconds = lasted.as_secs();
    eprintln!(
        "flood: {applied} carried out, {} refused in {seconds} s",
        b.refusals()
    );
    // The burst of ten, and one more for every two seconds the flood lasted.
    assert!(applied >= 10, "the burst is allowed");
    assert!(applied <= 10 + seconds / 2 + 1, "{applied} in {seconds} s");
    assert!(b.refusals() >= 20, "most of the flood is refused");
    assert!(applied + b.refusals() <= 50);
    // B still works: a new message arrives, and its history can be read.
    say_plain(&bot, &format!("{marker} after the flood"));
    wait_message(&mut b.rx, "after the flood").await;
    assert!(b.shown(&at_b.id).edited_at.is_some());
}

/// AC-21.15: A is blocked on B, so A's notices change nothing on B.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn notices_of_a_blocked_person_change_nothing() {
    if !live() {
        return;
    }
    let dir = work_dir("live_msgedit_blocked");
    let mut a = client(&dir, "alex").await;
    let mut b = client(&dir, "bea").await;
    a.knows(&b.name).await;
    let marker = unique("bl");
    let original = format!("{marker} before the block");
    let sent = a.say(&original).await;
    let at_b = wait_message(&mut b.rx, &marker).await;
    b.engine
        .block_session(b.server, b.user(&a.name).session)
        .expect("block");
    a.engine
        .edit_message(a.server, &sent.id, &format!("{marker} edited"), None)
        .expect("edit");
    a.engine
        .delete_message(a.server, &sent.id, None)
        .expect("delete");
    // A's own client shows the deletion; B hears nothing of either change.
    wait_change(&mut a.rx, "A's own change").await;
    assert!(changes_within(&mut b.rx, QUIET).await.is_empty());
    let stored = b.sql(&format!(
        "SELECT body FROM chat_message WHERE id = {}",
        at_b.id
    ));
    assert_eq!(stored, original);
    // Dropped before the feature sees it: not even counted.
    assert_eq!(b.refusals(), 0);
}

/// AC-21.10: changes made while A is not connected wait, survive a restart of A and are sent
/// without a click when the connection is back. A discarded edit sends nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn changes_made_while_not_connected_are_sent_when_the_connection_is_back() {
    if !live() {
        return;
    }
    let dir = work_dir("live_msgedit_pending");
    let mut a = client(&dir, "alex").await;
    let mut b = client(&dir, "bea").await;
    a.knows(&b.name).await;
    let marker = unique("pd");
    let edited_later = a.say(&format!("{marker} first")).await;
    let first_at_b = wait_message(&mut b.rx, "first").await;
    let deleted_later = a.say(&format!("{marker} second")).await;
    let second_at_b = wait_message(&mut b.rx, "second").await;
    let kept = a.say(&format!("{marker} third")).await;
    let third_at_b = wait_message(&mut b.rx, "third").await;

    // A loses the connection and changes all three.
    a.engine.disconnect(a.server);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let waiting = a
        .engine
        .edit_message(
            a.server,
            &edited_later.id,
            &format!("{marker} first, edited"),
            None,
        )
        .expect("edit while not connected");
    let pending = waiting.pending.expect("the edit waits");
    assert_eq!(
        (pending.kind, pending.state),
        (PendingChangeKind::Edit, PendingChangeState::Waiting)
    );
    assert_eq!(waiting.body, format!("{marker} first, edited"));
    let erased = a
        .engine
        .delete_message(a.server, &deleted_later.id, None)
        .expect("delete while not connected");
    assert!(erased.body.is_empty());
    assert_eq!(
        erased.pending.map(|p| (p.kind, p.state)),
        Some((PendingChangeKind::Delete, PendingChangeState::Waiting))
    );
    a.engine
        .edit_message(a.server, &kept.id, &format!("{marker} third, edited"), None)
        .expect("edit");
    let discarded = a
        .engine
        .message_change_discard(a.server, &kept.id)
        .expect("discard");
    assert_eq!(
        (discarded.body, discarded.pending),
        (format!("{marker} third"), None)
    );
    assert!(
        changes_within(&mut b.rx, Duration::from_secs(2))
            .await
            .is_empty()
    );

    // A restarts: the state is still there.
    let Client {
        engine,
        rx,
        server,
        data,
        secrets,
        ..
    } = a;
    drop((engine, rx));
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (engine, mut rx) =
        Engine::new(&data, secrets.reopen(), tokio::runtime::Handle::current()).expect("restart");
    let stored = |id: &str| {
        let out = std::process::Command::new("sqlite3")
            .arg(data.join("mumcord.sqlite3"))
            .arg(".timeout 5000")
            .arg(format!(
                "SELECT kind || ':' || coalesce(new_body, '') FROM chat_pending_change \
                 WHERE message_id = {id}"
            ))
            .output()
            .expect("sqlite3");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    assert_eq!(
        stored(&edited_later.id),
        format!("edit:{marker} first, edited")
    );
    assert_eq!(stored(&deleted_later.id), "delete:");
    assert_eq!(stored(&kept.id), "");

    // The connection is back: both changes reach B without a click, oldest first.
    connect(&engine, &mut rx, server).await;
    let started = Instant::now();
    let first = wait_change(&mut b.rx, "the edit that waited").await;
    let second = wait_change(&mut b.rx, "the deletion that waited").await;
    eprintln!(
        "the waiting changes reached B {:?} after the sync",
        started.elapsed()
    );
    assert_eq!(first.message_id, first_at_b.id);
    assert_eq!(first.body, format!("{marker} first, edited"));
    assert!(first.edited_at.is_some());
    assert_eq!(second.message_id, second_at_b.id);
    assert!(second.deleted_at.is_some());
    // The discarded edit was never sent.
    assert!(changes_within(&mut b.rx, QUIET).await.is_empty());
    assert_eq!(b.shown(&third_at_b.id).body, format!("{marker} third"));
    assert_eq!(stored(&edited_later.id), "");
    assert_eq!(stored(&deleted_later.id), "");
    assert_eq!(b.refusals(), 0);
}
