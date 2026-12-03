//! Edits and deletions that reach people who were offline (spec 21, phase B) against the
//! local test server: through history sync from the author or from someone who witnessed the
//! change, from a holder that forges changes, and private changes resent to a partner who was
//! away. `testenv/up.sh v15`, then:
//! `MUMCORD_LIVE=1 cargo test -p mumcord-engine --features test-backend --test live_msgedit_sync -- --ignored --test-threads=1`
#![cfg(feature = "test-backend")]

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mumbot::env;
use mumcord_engine::chat::MessageChange;
use mumcord_engine::msgedit::FEATURE;
use mumcord_engine::store::{ChangeKind, LoggedChange, ReportedKind};
use mumcord_engine::{
    ChatMessageView, ConversationRef, Engine, EngineEvent, EventReceiver, PasswordChange,
    SecretStore, ServerFields, ServerId, Snapshot,
};

const WAIT: Duration = Duration::from_secs(20);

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

async fn wait_change(rx: &mut EventReceiver, what: &str) -> MessageChange {
    wait_for(rx, what, |e| match e {
        EngineEvent::MessageChanged { change, .. } => Some(change.clone()),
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

impl Client {
    /// Leaves the server; the profile stays.
    async fn leave(&mut self) {
        self.engine.disconnect(self.server);
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    /// Comes back and joins the Lobby again, which starts a history sync round there.
    async fn come_back(&mut self) {
        connect(&self.engine, &mut self.rx, self.server).await;
        self.engine
            .join_channel(self.server, self.lobby)
            .expect("join Lobby");
    }

    /// Waits until the message `id` shows the state `done` says.
    async fn until(&mut self, what: &str, id: &str, done: impl Fn(&MessageChange) -> bool) {
        wait_for(&mut self.rx, what, |e| match e {
            EngineEvent::MessageChanged { change, .. }
                if change.message_id == id && done(change) =>
            {
                Some(())
            }
            _ => None,
        })
        .await;
    }

    /// How many stored messages hold `text`, read from the database file.
    fn stored_with(&self, text: &str) -> String {
        self.sql(&format!(
            "SELECT count(*) FROM chat_message WHERE body LIKE '%{text}%'"
        ))
    }

    fn cert(&self) -> String {
        self.user(&self.name).cert_hash.expect("certificate")
    }
}

/// A (author), B and C in the Lobby; A writes M1 and M2, B and C receive them. Then B goes
/// offline, A edits M1 and deletes M2 while C witnesses it live.
struct Scene {
    a: Client,
    b: Client,
    c: Client,
    m1_at_b: ChatMessageView,
    m2_at_b: ChatMessageView,
}

async fn changes_while_b_is_away(dir: &Path) -> Scene {
    let mut a = client(dir, "alex").await;
    let mut b = client(dir, "bea").await;
    let mut c = client(dir, "cem").await;
    for name in [&b.name, &c.name] {
        a.knows(name).await;
    }
    c.knows(&a.name).await;
    b.knows(&a.name).await;
    let marker = unique("ofl");
    let m1 = a.say(&format!("{marker} raid at wednesday")).await;
    let m1_at_b = wait_message(&mut b.rx, "raid at wednesday").await;
    wait_message(&mut c.rx, "raid at wednesday").await;
    let m2 = a.say(&format!("{marker} the password is hunter2")).await;
    let m2_at_b = wait_message(&mut b.rx, "hunter2").await;
    wait_message(&mut c.rx, "hunter2").await;

    b.leave().await;
    a.engine
        .edit_message(
            a.server,
            &m1.id,
            &format!("{marker} raid at thursday"),
            None,
        )
        .expect("edit");
    a.engine
        .delete_message(a.server, &m2.id, None)
        .expect("delete");
    // C witnessed both and logged them for history sync (FR-21.27).
    wait_change(&mut c.rx, "the edit on C").await;
    wait_change(&mut c.rx, "the deletion on C").await;
    Scene {
        a,
        b,
        c,
        m1_at_b,
        m2_at_b,
    }
}

/// AC-21.16: B returns while A is online. M1 shows the new text and M2 the placeholder, the
/// text of M2 is gone from B's database, and the change came from A's own client. Then
/// AC-21.18: D, who never had either, gets M1 in its edited form and never M2.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_returning_member_gets_the_authors_changes() {
    if !live() {
        return;
    }
    let dir = work_dir("live_msgedit_sync_author");
    let Scene {
        mut a,
        mut b,
        mut c,
        m1_at_b,
        m2_at_b,
    } = changes_while_b_is_away(&dir).await;
    b.come_back().await;
    let m1 = m1_at_b.id.clone();
    let m2 = m2_at_b.id.clone();
    b.until("M1 edited on B", &m1, |c| {
        c.body.contains("thursday") && c.reported.is_none()
    })
    .await;
    if b.shown(&m2).deleted_at.is_none() || b.shown(&m2).reported.is_some() {
        b.until("M2 erased on B", &m2, |c| {
            c.deleted_at.is_some() && c.reported.is_none()
        })
        .await;
    }
    let m1_view = b.shown(&m1);
    assert!(m1_view.edited_at.is_some());
    assert_eq!(m1_view.reported, None);
    let m2_view = b.shown(&m2);
    assert_eq!(m2_view.body, "");
    assert_eq!(m2_view.reported, None);
    assert_eq!(
        b.stored_with("hunter2"),
        "0",
        "the deleted text is erased on B"
    );
    assert_eq!(
        b.stored_with("wednesday"),
        "0",
        "no earlier version is kept"
    );
    // B never passes hearsay on: what it logged came from A's own client, with A as author.
    let a_cert = a.cert();
    let logged = b.sql(&format!(
        "SELECT count(*) FROM history_change WHERE by_cert <> '{a_cert}'"
    ));
    assert_eq!(logged, "0");

    // AC-21.18: D joins later and never had either: M1 arrives edited from someone's history,
    // M2 never, and no placeholder for it.
    let mut d = client(&dir, "dan").await;
    wait_for(&mut d.rx, "M1 synced to D", |e| match e {
        EngineEvent::HistorySynced { messages, .. } => messages
            .iter()
            .find(|m| m.body.contains("raid at thursday"))
            .cloned(),
        _ => None,
    })
    .await;
    let synced = d.history();
    let m1_at_d = synced
        .iter()
        .find(|m| m.body.contains("raid at thursday"))
        .expect("M1 on D");
    assert!(m1_at_d.synced_from.is_some());
    assert!(m1_at_d.edited_at.is_some(), "arrives as an edited message");
    assert!(!synced.iter().any(|m| m.body.contains("wednesday")));
    assert!(!synced.iter().any(|m| m.body.contains("hunter2")));
    assert_eq!(d.stored_with("hunter2"), "0");
    for client in [&mut a, &mut b, &mut c, &mut d] {
        client.leave().await;
    }
}

/// AC-21.17: B returns while A is offline and only C is there. M2 is hidden (its text still in
/// B's database, not found by search), M1 keeps its text with the second-hand marker; "Show
/// message" brings M2 back. When A comes online, A's client confirms without a click.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_witness_only_hides_and_marks_until_the_author_confirms() {
    if !live() {
        return;
    }
    let dir = work_dir("live_msgedit_sync_witness");
    let Scene {
        mut a,
        mut b,
        mut c,
        m1_at_b,
        m2_at_b,
    } = changes_while_b_is_away(&dir).await;
    a.leave().await;
    b.come_back().await;
    let m1 = m1_at_b.id.clone();
    let m2 = m2_at_b.id.clone();
    b.until("M2 hidden on B", &m2, |c| {
        c.reported
            .as_ref()
            .is_some_and(|r| r.kind == ReportedKind::Deletion)
    })
    .await;
    if b.shown(&m1).reported.is_none() {
        b.until("M1 marked on B", &m1, |c| c.reported.is_some())
            .await;
    }
    let hidden = b.shown(&m2);
    assert_eq!(hidden.body, "", "a hidden message shows no text");
    assert!(hidden.deleted_at.is_some());
    assert_eq!(
        hidden.reported.as_ref().map(|r| r.by.as_str()),
        Some(c.name.as_str())
    );
    assert_eq!(
        b.stored_with("hunter2"),
        "1",
        "kept until the author confirms"
    );
    let found = b
        .engine
        .history_search_local(b.server, b.conversation(), "hunter2", None)
        .expect("search");
    assert!(
        found.hits.is_empty(),
        "a hidden message is not found by search"
    );
    let marked = b.shown(&m1);
    assert!(
        marked.body.contains("wednesday"),
        "the text B received stays"
    );
    assert_eq!(
        marked.reported.as_ref().map(|r| r.kind),
        Some(ReportedKind::Edit)
    );

    // "Show message" brings it back; hiding it again needs a new report.
    let shown = b.engine.message_show_reported(b.server, &m2).expect("show");
    assert!(shown.body.contains("hunter2"));
    assert_eq!(shown.deleted_at, None);

    // A comes online: B asks A's client, which confirms both, without a click.
    a.come_back().await;
    b.until("M2 erased on B", &m2, |c| {
        c.deleted_at.is_some() && c.reported.is_none()
    })
    .await;
    if !b.shown(&m1).body.contains("thursday") {
        b.until("M1 edited on B", &m1, |c| c.body.contains("thursday"))
            .await;
    }
    assert_eq!(b.shown(&m1).reported, None);
    assert_eq!(b.stored_with("hunter2"), "0");
    for client in [&mut a, &mut b, &mut c] {
        client.leave().await;
    }
}

/// AC-21.19: a dishonest holder serves an invented edit and an invented deletion of A's
/// messages to B, who received them live. The text stays, the deletion only hides and names
/// the holder, and B does not pass the records on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_forging_holder_never_changes_what_was_received_first_hand() {
    if !live() {
        return;
    }
    let dir = work_dir("live_msgedit_sync_forger");
    let mut a = client(&dir, "alex").await;
    let mut b = client(&dir, "bea").await;
    let mut f = client(&dir, "forger").await;
    a.knows(&b.name).await;
    let marker = unique("fg");
    let m1 = a.say(&format!("{marker} meet at nine")).await;
    let m1_at_b = wait_message(&mut b.rx, "meet at nine").await;
    wait_message(&mut f.rx, "meet at nine").await;
    let m2 = a.say(&format!("{marker} bring snacks")).await;
    let m2_at_b = wait_message(&mut b.rx, "bring snacks").await;
    wait_message(&mut f.rx, "bring snacks").await;
    let a_cert = a.cert();
    // The forger writes records A never made into the change log it serves.
    let forge = |kind: ChangeKind, view: &ChatMessageView| {
        let store = f.engine.store_handle();
        let store = store.lock().expect("store");
        let id: i64 = view.id.parse().expect("stored id");
        let held = store
            .message_for_change(f.server, id)
            .expect("read")
            .expect("held");
        store
            .log_change(
                f.server,
                &LoggedChange {
                    seq: 0,
                    channel_key: "Lobby".into(),
                    kind,
                    ref_key: held.original_ref_key().expect("key"),
                    sent_at: held.message.sent_at,
                    at: held.message.sent_at + 1000,
                    by_cert: a_cert.clone(),
                    rev: 1,
                    quote_keys: Vec::new(),
                },
            )
            .expect("log")
            .expect("logged");
    };
    let m1_at_f = f
        .history()
        .into_iter()
        .find(|m| m.body.contains("meet at nine"))
        .expect("M1 at the forger");
    let m2_at_f = f
        .history()
        .into_iter()
        .find(|m| m.body.contains("bring snacks"))
        .expect("M2 at the forger");
    forge(
        ChangeKind::Edit {
            body: format!("{marker} meet at the forger's place"),
        },
        &m1_at_f,
    );
    forge(ChangeKind::Delete, &m2_at_f);
    // A goes away, so only the forger can be asked; B rejoins and syncs.
    a.leave().await;
    b.leave().await;
    b.come_back().await;
    b.until("M2 hidden on B", &m2_at_b.id, |c| c.reported.is_some())
        .await;
    if b.shown(&m1_at_b.id).reported.is_none() {
        b.until("M1 marked on B", &m1_at_b.id, |c| c.reported.is_some())
            .await;
    }
    let m1_view = b.shown(&m1_at_b.id);
    assert!(
        m1_view.body.contains("meet at nine"),
        "never the forged text"
    );
    assert!(!m1_view.body.contains("forger"));
    assert_eq!(b.stored_with("forger''s place"), "0");
    let m2_view = b.shown(&m2_at_b.id);
    assert_eq!(
        m2_view.reported.as_ref().map(|r| r.by.as_str()),
        Some(f.name.as_str()),
        "the placeholder names the holder"
    );
    // Shown again with one click; and nothing of it is passed on by B.
    let shown = b
        .engine
        .message_show_reported(b.server, &m2_at_b.id)
        .expect("show");
    assert!(shown.body.contains("bring snacks"));
    assert_eq!(b.sql("SELECT count(*) FROM history_change"), "0");
    let _ = (m1, m2);
    for client in [&mut b, &mut f] {
        client.leave().await;
    }
}

/// AC-21.20: A deletes and edits private messages while B is offline; when B is back, B shows
/// both without any action by A.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_private_change_reaches_a_partner_who_was_offline() {
    if !live() {
        return;
    }
    let dir = work_dir("live_msgedit_sync_private");
    let mut a = client(&dir, "alex").await;
    let mut b = client(&dir, "bea").await;
    a.knows(&b.name).await;
    let marker = unique("pv");
    let b_session = a.user(&b.name).session;
    let gone = a
        .engine
        .send_private_message(a.server, b_session, &format!("{marker} my pin is 4711"))
        .await
        .expect("private message");
    let gone_at_b = wait_message(&mut b.rx, "4711").await;
    let fixed = a
        .engine
        .send_private_message(a.server, b_session, &format!("{marker} see you at 7"))
        .await
        .expect("private message");
    let fixed_at_b = wait_message(&mut b.rx, "see you at 7").await;

    b.leave().await;
    a.engine
        .delete_message(a.server, &gone.id, None)
        .expect("delete");
    a.engine
        .edit_message(a.server, &fixed.id, &format!("{marker} see you at 8"), None)
        .expect("edit");
    tokio::time::sleep(Duration::from_millis(500)).await;
    b.come_back().await;
    let deleted = wait_for(&mut b.rx, "the private deletion on B", |e| match e {
        EngineEvent::MessageChanged { change, .. }
            if change.message_id == gone_at_b.id && change.deleted_at.is_some() =>
        {
            Some(change.clone())
        }
        _ => None,
    })
    .await;
    assert_eq!(deleted.body, "");
    let conversation = gone_at_b.conversation.clone();
    let edited = b
        .engine
        .history_load(b.server, conversation, None, 50)
        .expect("private history")
        .into_iter()
        .find(|m| m.id == fixed_at_b.id)
        .expect("edited message");
    if !edited.body.contains("see you at 8") {
        b.until("the private edit on B", &fixed_at_b.id, |c| {
            c.body.contains("see you at 8")
        })
        .await;
    }
    assert_eq!(b.stored_with("4711"), "0");
    // Sent once: the partner got it, nothing is waiting any more.
    assert_eq!(a.sql("SELECT count(*) FROM chat_partner_change"), "0");
    for client in [&mut a, &mut b] {
        client.leave().await;
    }
}
