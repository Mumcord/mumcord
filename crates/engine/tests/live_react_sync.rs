//! Reactions that reach people who were offline (spec 27, phase C) against the local test
//! server: through history sync from the reactor's own client or from someone who saw the
//! reaction live, from a holder that invents reactions, for a newcomer, and through the history
//! bot. `testenv/up.sh v15`, then:
//! `MUMCORD_LIVE=1 cargo test -p mumcord-engine --features test-backend --test live_react_sync -- --ignored --test-threads=1`
//!
//! The bot test also needs a mumbot binary with reactions (mumbot spec 27 work) in
//! `MUMCORD_MUMBOT_BIN`; it starts and stops its own history bot on the test server.

#![cfg(feature = "test-backend")]

mod common;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mumbot::env;
use mumcord_engine::react::FEATURE;
use mumcord_engine::store::{ChangeKind, LoggedChange};
use mumcord_engine::{
    ChatMessageView, ConversationRef, Engine, EngineEvent, EventReceiver, PasswordChange,
    SecretStore, ServerFields, ServerId, Snapshot,
};

const WAIT: Duration = Duration::from_secs(30);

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

/// One Mumcord client with its own profile.
struct Client {
    engine: Engine,
    rx: EventReceiver,
    server: ServerId,
    name: String,
    lobby: u32,
    data: PathBuf,
}

/// `(emoji, count, holders named)` of each chip, in order.
type Chips = Vec<(String, u32, Vec<String>)>;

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
    let lobby = snapshot
        .channels
        .iter()
        .find(|c| c.name == "Lobby")
        .expect("Lobby")
        .id;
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
    /// Waits until this client knows that `name` takes reactions and sits in the Lobby.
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
            .history_load(
                self.server,
                ConversationRef::Channel {
                    channel_id: self.lobby,
                },
                None,
                100,
            )
            .expect("history")
    }

    /// The stored Lobby message holding `text`, if any.
    fn find(&self, text: &str) -> Option<ChatMessageView> {
        self.history().into_iter().find(|m| m.body.contains(text))
    }

    fn react(&self, message: &ChatMessageView, emoji: &str, add: bool) {
        self.engine
            .message_react(self.server, &message.id, emoji, add)
            .expect("react");
    }

    fn chips(&self, text: &str) -> Chips {
        self.find(text)
            .map(|m| {
                m.reactions
                    .iter()
                    .map(|r| (r.emoji.clone(), r.count, r.reporters.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Waits until the Lobby message holding `text` shows the chips `want`.
    async fn shows(&self, text: &str, want: &[(&str, u32, &[&str])]) {
        let want: Chips = want
            .iter()
            .map(|(e, c, r)| {
                (
                    (*e).to_owned(),
                    *c,
                    r.iter().map(|r| (*r).to_owned()).collect(),
                )
            })
            .collect();
        let deadline = Instant::now() + WAIT;
        loop {
            let now = self.chips(text);
            if now == want {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{} shows {now:?} instead of {want:?} on {text}",
                self.name
            );
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// Runs `sql` on this client's database, as a second program would.
    fn sql(&self, sql: &str) -> String {
        sqlite(&self.data.join("mumcord.sqlite3"), sql)
    }

    fn cert(&self) -> String {
        self.engine
            .snapshot()
            .expect("synced")
            .users
            .into_iter()
            .find(|u| u.name == self.name)
            .and_then(|u| u.cert_hash)
            .expect("certificate")
    }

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
}

fn sqlite(file: &Path, sql: &str) -> String {
    let out = Command::new("sqlite3")
        .arg(file)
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

/// An own reaction goes out once no click followed for a second (FR-27.29).
async fn settle() {
    tokio::time::sleep(Duration::from_millis(2500)).await;
}

/// A (reactor), B and C in the Lobby; A writes M1 and M2 and reacts 🎉 to M2, which B and C
/// see. Then B goes offline, and A reacts 👍 to M1 and removes the 🎉 while C sees it live.
struct Scene {
    a: Client,
    b: Client,
    c: Client,
    m1: String,
    m2: String,
}

async fn reactions_while_b_is_away(dir: &Path) -> Scene {
    let mut a = client(dir, "alex").await;
    let mut b = client(dir, "bea").await;
    let mut c = client(dir, "cem").await;
    for name in [&b.name, &c.name] {
        a.knows(name).await;
    }
    b.knows(&a.name).await;
    c.knows(&a.name).await;
    let marker = unique("rx");
    let m1 = format!("{marker} raid at nine");
    let m2 = format!("{marker} bring snacks");
    let sent1 = a.say(&m1).await;
    wait_message(&mut b.rx, &m1).await;
    wait_message(&mut c.rx, &m1).await;
    let sent2 = a.say(&m2).await;
    wait_message(&mut b.rx, &m2).await;
    wait_message(&mut c.rx, &m2).await;
    a.react(&sent2, "🎉", true);
    b.shows(&m2, &[("🎉", 1, &[])]).await;
    c.shows(&m2, &[("🎉", 1, &[])]).await;

    b.leave().await;
    a.react(&sent1, "👍", true);
    a.react(&sent2, "🎉", false);
    c.shows(&m1, &[("👍", 1, &[])]).await;
    c.shows(&m2, &[]).await;
    Scene { a, b, c, m1, m2 }
}

/// AC-27.22: B returns while A is online → 👍 on M1 and no 🎉 on M2, first-hand from A's own
/// client, so no holder is named.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_returning_member_gets_the_reactors_own_reactions() {
    if !live() {
        return;
    }
    let dir = work_dir("live_react_sync_author");
    let Scene {
        mut a,
        mut b,
        mut c,
        m1,
        m2,
    } = reactions_while_b_is_away(&dir).await;
    b.come_back().await;
    b.shows(&m1, &[("👍", 1, &[])]).await;
    b.shows(&m2, &[]).await;
    assert_eq!(
        b.sql("SELECT source, reporter IS NULL FROM chat_reaction WHERE emoji = '👍'"),
        "1|1"
    );
    for client in [&mut a, &mut b, &mut c] {
        client.leave().await;
    }
}

/// AC-27.23: A is offline when B returns and only C is there → A's 👍 shows with C named as
/// the source. When A comes online, it becomes first-hand and C's name goes, without a click;
/// A's removal of 🎉, which B saw live, takes effect only then.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_witness_passes_on_reactions_until_the_reactor_confirms() {
    if !live() {
        return;
    }
    let dir = work_dir("live_react_sync_witness");
    let Scene {
        mut a,
        mut b,
        mut c,
        m1,
        m2,
    } = reactions_while_b_is_away(&dir).await;
    a.leave().await;
    b.come_back().await;
    let c_name = c.name.clone();
    b.shows(&m1, &[("👍", 1, &[c_name.as_str()])]).await;
    // Hearsay never removes what B saw itself.
    b.shows(&m2, &[("🎉", 1, &[])]).await;
    // B passes on nothing it only heard.
    assert_eq!(
        b.sql("SELECT count(*) FROM history_reaction_change WHERE emoji = '👍'"),
        "0"
    );

    a.come_back().await;
    b.shows(&m1, &[("👍", 1, &[])]).await;
    b.shows(&m2, &[]).await;
    for client in [&mut a, &mut b, &mut c] {
        client.leave().await;
    }
}

/// AC-27.24: a dishonest holder serves an invented "A reacted 👎" for M1 and an invented
/// "A removed 👍" for M2, whose 👍 B saw live → the 👎 shows with the holder named, the 👍
/// stays, and B passes on neither.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn an_inventing_holder_never_overrides_what_was_seen_live() {
    if !live() {
        return;
    }
    let dir = work_dir("live_react_sync_forger");
    let mut a = client(&dir, "alex").await;
    let mut b = client(&dir, "bea").await;
    let mut f = client(&dir, "forger").await;
    a.knows(&b.name).await;
    a.knows(&f.name).await;
    b.knows(&a.name).await;
    let marker = unique("fg");
    let m1 = format!("{marker} meet at nine");
    let m2 = format!("{marker} bring snacks");
    a.say(&m1).await;
    wait_message(&mut b.rx, &m1).await;
    wait_message(&mut f.rx, &m1).await;
    let sent2 = a.say(&m2).await;
    wait_message(&mut b.rx, &m2).await;
    wait_message(&mut f.rx, &m2).await;
    a.react(&sent2, "👍", true);
    b.shows(&m2, &[("👍", 1, &[])]).await;
    f.shows(&m2, &[("👍", 1, &[])]).await;

    let a_cert = a.cert();
    // The forger writes records A never made into the change log it serves.
    let forge = |text: &str, emoji: &str, added: bool| {
        let view = f.find(text).expect("held by the forger");
        let store = f.engine.store_handle();
        let store = store.lock().expect("store");
        let held = store
            .message_for_change(f.server, view.id.parse().expect("stored id"))
            .expect("read")
            .expect("held");
        store
            .log_change(
                f.server,
                &LoggedChange {
                    seq: 0,
                    channel_key: "Lobby".into(),
                    kind: ChangeKind::React {
                        emoji: emoji.into(),
                        added,
                    },
                    ref_key: held.original_ref_key().expect("key"),
                    sent_at: held.message.sent_at,
                    at: held.message.sent_at + 60_000,
                    by_cert: a_cert.clone(),
                    rev: 0,
                    quote_keys: Vec::new(),
                },
            )
            .expect("log")
            .expect("logged");
    };
    forge(&m1, "👎", true);
    forge(&m2, "👍", false);
    // A goes away, so only the forger can be asked; B rejoins and syncs.
    a.leave().await;
    b.leave().await;
    b.come_back().await;
    let f_name = f.name.clone();
    b.shows(&m1, &[("👎", 1, &[f_name.as_str()])]).await;
    b.shows(&m2, &[("👍", 1, &[])]).await;
    // B logged only what it saw live: A's 👍, still in place.
    assert_eq!(
        b.sql("SELECT emoji, added FROM history_reaction_change"),
        "👍|1"
    );
    for client in [&mut b, &mut f] {
        client.leave().await;
    }
}

/// AC-27.25: D joins later and never had the messages → D gets them with their current
/// reactions; the reaction to a message deleted before D joined never reaches D.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_newcomer_gets_the_reactions_in_place() {
    if !live() {
        return;
    }
    let dir = work_dir("live_react_sync_newcomer");
    let mut a = client(&dir, "alex").await;
    let mut c = client(&dir, "cem").await;
    a.knows(&c.name).await;
    c.knows(&a.name).await;
    let marker = unique("nc");
    let m1 = format!("{marker} raid at nine");
    let m2 = format!("{marker} wrong channel");
    a.say(&m1).await;
    let at_c1 = wait_message(&mut c.rx, &m1).await;
    let sent2 = a.say(&m2).await;
    let at_c2 = wait_message(&mut c.rx, &m2).await;
    c.react(&at_c1, "👍", true);
    c.react(&at_c1, "🎉", true);
    c.react(&at_c2, "😂", true);
    a.shows(&m1, &[("👍", 1, &[]), ("🎉", 1, &[])]).await;
    a.shows(&m2, &[("😂", 1, &[])]).await;
    c.react(&at_c1, "🎉", false);
    a.shows(&m1, &[("👍", 1, &[])]).await;
    a.engine
        .delete_message(a.server, &sent2.id, None)
        .expect("delete");
    settle().await;

    let mut d = client(&dir, "dana").await;
    let deadline = Instant::now() + WAIT;
    while d.find(&m1).is_none() {
        assert!(Instant::now() < deadline, "M1 never reached D");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    d.shows(&m1, &[("👍", 1, &[])]).await;
    assert!(d.find(&m2).is_none());
    assert_eq!(
        d.sql("SELECT count(*) FROM chat_reaction WHERE emoji IN ('😂', '🎉') AND added = 1"),
        "0"
    );
    for client in [&mut a, &mut c, &mut d] {
        client.leave().await;
    }
}

/// The history bot of `MUMCORD_MUMBOT_BIN`, run on the test server with its own data.
struct Bot {
    bin: PathBuf,
    dir: PathBuf,
    name: String,
    child: Option<Child>,
}

impl Bot {
    fn new(bin: PathBuf, dir: &Path) -> Self {
        let dir = dir.join("bot");
        std::fs::create_dir_all(&dir).expect("bot dir");
        let name = unique("HistBot");
        let config = format!(
            "[server]\nhost = \"127.0.0.1\"\nport = {}\nname = \"{name}\"\nchannel = \"Lobby\"\n\n\
             [history]\nchannels = [\"Lobby\"]\nlink = \"off\"\n",
            common::v15()
        );
        std::fs::write(dir.join("bot.toml"), config).expect("bot config");
        Self {
            bin,
            dir,
            name,
            child: None,
        }
    }

    fn start(&mut self) {
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("bot.log"))
            .expect("bot log");
        let child = Command::new(&self.bin)
            .args(["history", "--config"])
            .arg(self.dir.join("bot.toml"))
            .env("MUMBOT_DATA", &self.dir)
            .env("RUST_LOG", "debug")
            .stdout(Stdio::from(log.try_clone().expect("log")))
            .stderr(Stdio::from(log))
            .spawn()
            .expect("start mumbot");
        self.child = Some(child);
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn sql(&self, sql: &str) -> String {
        sqlite(&self.dir.join("history.sqlite3"), sql)
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("bot.log")).unwrap_or_default()
    }
}

impl Drop for Bot {
    fn drop(&mut self) {
        self.stop();
    }
}

/// AC-27.26 with mumbot: the bot records reactions live and serves them to someone who was
/// away and to a newcomer; after downtime it takes a reaction from someone's change list only
/// when it is their own and never serves the rest; after the author deletes the message it
/// serves neither the message nor its reactions. Private reactions never reach it, and its log
/// names no emoji, person or certificate (AC-27.27).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1) and MUMCORD_MUMBOT_BIN"]
async fn the_history_bot_serves_first_hand_reactions_only() {
    if !live() {
        return;
    }
    let Some(bin) = std::env::var_os("MUMCORD_MUMBOT_BIN").map(PathBuf::from) else {
        eprintln!("skipped: set MUMCORD_MUMBOT_BIN to a mumbot binary with reactions");
        return;
    };
    let dir = work_dir("live_react_sync_bot");
    let mut bot = Bot::new(bin, &dir);
    bot.start();
    let mut a = client(&dir, "alex").await;
    let mut b = client(&dir, "bea").await;
    let bot_name = bot.name.clone();
    for client in [&mut a, &mut b] {
        client.knows(&bot_name).await;
    }
    a.knows(&b.name).await;
    b.knows(&a.name).await;
    let marker = unique("bt");
    let m1 = format!("{marker} raid at nine");
    let sent = a.say(&m1).await;
    let at_b = wait_message(&mut b.rx, &m1).await;
    b.react(&at_b, "👍", true);
    a.shows(&m1, &[("👍", 1, &[])]).await;

    // A private reaction never reaches the bot.
    let b_session = a
        .engine
        .snapshot()
        .expect("synced")
        .users
        .into_iter()
        .find(|u| u.name == b.name)
        .expect("B online")
        .session;
    let private = a
        .engine
        .send_private_message(a.server, b_session, &format!("{marker} just us"))
        .await
        .expect("private message");
    let private_at_b = wait_message(&mut b.rx, "just us").await;
    b.react(&private_at_b, "❤️", true);
    settle().await;
    let _ = private;
    assert_eq!(bot.sql("SELECT count(*) FROM reaction"), "1");

    // B is away while A reacts; only the bot is left when B returns.
    b.leave().await;
    a.react(&sent, "🎉", true);
    settle().await;
    a.leave().await;
    b.come_back().await;
    b.shows(&m1, &[("👍", 1, &[]), ("🎉", 1, &[bot_name.as_str()])])
        .await;
    b.leave().await;

    // A newcomer with only the bot there gets M1 and its reactions.
    let mut e = client(&dir, "emil").await;
    let deadline = Instant::now() + WAIT;
    while e.find(&m1).is_none() {
        assert!(Instant::now() < deadline, "M1 never reached E");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    e.shows(
        &m1,
        &[
            ("👍", 1, &[bot_name.as_str()]),
            ("🎉", 1, &[bot_name.as_str()]),
        ],
    )
    .await;

    // While the bot is down, E reacts 🔥 and A reacts 😂 (E sees it live). Back, the bot
    // catches up from E's change list: E's own 🔥 is first-hand, A's 😂 is not. A's client,
    // asked by E, confirms the 🎉 the bot passed on (FR-27.56).
    bot.stop();
    a.come_back().await;
    e.knows(&a.name).await;
    let at_e = e.find(&m1).expect("M1 at E");
    e.react(&at_e, "🔥", true);
    let at_a = a.find(&m1).expect("M1 at A");
    a.react(&at_a, "😂", true);
    e.shows(
        &m1,
        &[
            ("👍", 1, &[bot_name.as_str()]),
            ("🎉", 1, &[]),
            ("🔥", 1, &[]),
            ("😂", 1, &[]),
        ],
    )
    .await;
    a.leave().await;
    bot.start();
    e.knows(&bot_name).await;
    let deadline = Instant::now() + WAIT;
    while bot.sql("SELECT count(*) FROM reaction WHERE emoji = '🔥'") != "1" {
        assert!(Instant::now() < deadline, "the bot never caught up from E");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    e.leave().await;
    let mut g = client(&dir, "gus").await;
    let deadline = Instant::now() + WAIT;
    while g.find(&m1).is_none() {
        assert!(Instant::now() < deadline, "M1 never reached G");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    g.shows(
        &m1,
        &[
            ("👍", 1, &[bot_name.as_str()]),
            ("🎉", 1, &[bot_name.as_str()]),
            ("🔥", 1, &[bot_name.as_str()]),
        ],
    )
    .await;
    g.leave().await;

    // A deletes M1: the bot serves neither the message nor its reactions any more.
    a.come_back().await;
    a.knows(&bot_name).await;
    a.engine
        .delete_message(a.server, &at_a.id, None)
        .expect("delete");
    let deadline = Instant::now() + WAIT;
    while bot.sql("SELECT count(*) FROM reaction") != "0" {
        assert!(Instant::now() < deadline, "the bot kept the reactions");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    a.leave().await;
    let mut h = client(&dir, "hana").await;
    h.knows(&bot_name).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(h.find(&m1).is_none());
    assert_eq!(h.sql("SELECT count(*) FROM chat_reaction"), "0");
    h.leave().await;

    bot.stop();
    let log = bot.log();
    for secret in [
        "👍", "🎉", "😂", "🔥", "❤", &a.name, &b.name, &e.name, &marker,
    ] {
        assert!(!log.contains(secret), "the bot log names {secret}");
    }
}
