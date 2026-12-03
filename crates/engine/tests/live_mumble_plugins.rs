//! Installed Mumble plugins against the local test server (spec 19, phase A: AC-19.6 to
//! AC-19.9 and AC-19.15, engine part): the engine runs the test plugin of
//! `mumcord-mumble-plugins` through the real helper program while other clients join, move,
//! talk and leave and channels come and go. The plugin writes what it sees to a result file.
//!
//! The plugin asks about fixed ids (users 1 and 2, channel 5). The test checks its answers
//! against whoever has those ids, but they are the engine, the second client and the test's
//! channel only on a private instance that was just reset (session ids start at 1 again when
//! the server starts): `MUMCORD_PORT_BASE=62450 MUMCORD_PROJECT=plugins testenv/reset.sh v15`,
//! then
//! `MUMCORD_LIVE=1 MUMCORD_PORT_BASE=62450 cargo test -p mumcord-engine --features test-backend --test live_mumble_plugins -- --ignored --test-threads=1`
#![cfg(all(
    feature = "test-backend",
    feature = "mumble-plugins",
    target_os = "linux"
))]

mod common;

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use mumbot::protocol::Event as BotEvent;
use mumbot::protocol::proto;
use mumbot::voice::{BotVoice, Clip, PlayOptions};
use mumbot::{Bot, BotConfig, UserCheck, env};
use mumcord_engine::mumble_plugins::{
    MumblePluginManager, MumblePluginPermission, MumblePluginState,
};
use mumcord_engine::{
    Engine, EngineEvent, EventReceiver, PasswordChange, SecretStore, ServerFields, ServerId,
    Snapshot,
};

const WAIT: Duration = Duration::from_secs(30);
/// The installed plugin's id: its file name without `lib` and `.so`.
const PLUGIN: &str = "mumcordtestplugin";
const ME: &str = "mp-plugin-host";
/// The test plugin searches for this user and this channel.
const BOB: &str = "Bob";
const NOWHERE: &str = "Nowhere";
const TEMP: &str = "mp-plugin-temp";
const TEMP_RENAMED: &str = "mp-plugin-renamed";
const COMMENT: &str = "mp-plugin-comment";
/// Upstream's `MUMBLE_EC_USER_NOT_FOUND`, `MUMBLE_EC_CHANNEL_NOT_FOUND` and
/// `MUMBLE_EC_UNSYNCHRONIZED_BLOB`, as the test plugin records an error.
const USER_NOT_FOUND: &str = "3 -";
const CHANNEL_NOT_FOUND: &str = "4 -";
const UNSYNCHRONIZED_BLOB: &str = "13 -";

fn live() -> bool {
    let on = std::env::var("MUMCORD_LIVE").is_ok_and(|v| v == "1");
    if !on {
        eprintln!("skipped: set MUMCORD_LIVE=1 and start a private test server (see the top)");
    }
    on
}

/// Longer than the 128 bytes up to which the server sends a text itself instead of its hash.
fn description() -> String {
    format!("mp-plugin-description {}", "rules ".repeat(40))
}

/// Everything the engine logs during this test run, as text.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Log {
    /// Collects the log of the whole test program; the tests run one after the other.
    fn capture() -> Self {
        static LOG: OnceLock<Log> = OnceLock::new();
        LOG.get_or_init(|| {
            let log = Log::default();
            let writer = log.clone();
            tracing_subscriber::fmt()
                .with_max_level(tracing::Level::DEBUG)
                .with_ansi(false)
                .with_writer(move || writer.clone())
                .init();
            log
        })
        .clone()
    }

    fn position(&self) -> usize {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    fn since(&self, position: usize) -> String {
        let bytes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes[position..]).into_owned()
    }
}

struct Fixtures {
    helper: PathBuf,
    plugin: PathBuf,
}

/// The helper program and the test plugin; they belong to another package, so they are built
/// on demand (as the manager's own tests do).
fn fixtures() -> &'static Fixtures {
    static FIXTURES: OnceLock<Fixtures> = OnceLock::new();
    FIXTURES.get_or_init(|| {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let build = Command::new(cargo)
            .args([
                "build",
                "--locked",
                "-p",
                "mumcord-mumble-plugins",
                "--bin",
                "mumcord-mumble-plugin-host",
                "--example",
                "test_mumble_plugin",
                "--message-format=json",
            ])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .expect("run cargo to build the helper and the test plugin");
        assert!(
            build.status.success(),
            "building the helper and the test plugin failed: {}",
            String::from_utf8_lossy(&build.stderr)
        );
        let stdout = String::from_utf8_lossy(&build.stdout);
        let artifact = |name: &str| {
            stdout
                .split('"')
                .filter(|part| part.ends_with(name))
                .map(PathBuf::from)
                .find(|path| path.is_file())
                .unwrap_or_else(|| panic!("cargo reported no {name}"))
        };
        Fixtures {
            helper: artifact("/mumcord-mumble-plugin-host"),
            plugin: artifact("libtest_mumble_plugin.so"),
        }
    })
}

/// The lines the test plugin wrote so far.
struct ResultFile(PathBuf);

impl ResultFile {
    fn lines(&self) -> Vec<String> {
        std::fs::read_to_string(&self.0)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Waits until `count` lines are `line`.
    async fn wait_count(&self, line: &str, count: usize) {
        let deadline = tokio::time::Instant::now() + WAIT;
        while self.lines().iter().filter(|l| *l == line).count() < count {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for {count} x {line:?}; the plugin wrote: {:#?}",
                self.lines()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn wait(&self, line: &str) {
        self.wait_count(line, 1).await;
    }

    /// Waits for a line that starts with `start`.
    async fn wait_start(&self, start: &str) {
        let deadline = tokio::time::Instant::now() + WAIT;
        while !self.lines().iter().any(|l| l.starts_with(start)) {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for {start:?}; the plugin wrote: {:#?}",
                self.lines()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Waits for the plugin's `round`th series of API calls (it makes one after every
    /// `mumble_onServerSynchronized`) and returns its answers by function.
    async fn answers(&self, round: usize) -> HashMap<String, String> {
        // The last call of a series.
        let last = |line: &String| line.starts_with("api playSample ");
        let deadline = tokio::time::Instant::now() + WAIT;
        while self.lines().iter().filter(|l| last(l)).count() < round {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for API round {round}; the plugin wrote: {:#?}",
                self.lines()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let lines = self.lines();
        let starts: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.starts_with("event onServerSynchronized "))
            .map(|(i, _)| i)
            .collect();
        lines[starts[round - 1]..]
            .iter()
            .filter_map(|line| line.strip_prefix("api "))
            .filter_map(|line| line.split_once(' '))
            .scan(false, |done, (name, answer)| {
                let take = !*done;
                *done |= name == "playSample";
                take.then(|| (name.to_owned(), answer.to_owned()))
            })
            .collect()
    }

    /// The events without the talking states, which come from the voice task and so have no
    /// fixed place among the others.
    fn events(&self) -> Vec<String> {
        self.lines()
            .into_iter()
            .filter_map(|line| line.strip_prefix("event ").map(str::to_owned))
            .filter(|event| !event.starts_with("onUserTalkingStateChanged"))
            .collect()
    }
}

struct Run {
    engine: Engine,
    rx: EventReceiver,
    manager: MumblePluginManager,
    result: ResultFile,
    server: ServerId,
    dir: PathBuf,
}

impl Run {
    /// An engine with the test plugin installed, switched on and running in `mode`.
    async fn start(name: &str, mode: &str) -> Self {
        Self::start_with(name, mode, &[]).await
    }

    /// Like `start`, with these permission switches on before the plugin starts.
    async fn start_with(name: &str, mode: &str, permissions: &[MumblePluginPermission]) -> Self {
        Self::start_full(name, mode, permissions, false).await
    }

    /// Like `start`, with a steady tone as the microphone (`<dir>/in.wav`) and always sending.
    async fn start_talking(name: &str, mode: &str) -> Self {
        let run = Self::start_full(name, mode, &[], true).await;
        let mut settings = run.engine.settings().expect("settings");
        settings.talk_mode = mumcord_engine::store::TalkMode::Continuous;
        run.engine.update_settings(settings).await.expect("talk");
        run
    }

    async fn start_full(
        name: &str,
        mode: &str,
        permissions: &[MumblePluginPermission],
        talking: bool,
    ) -> Self {
        let fixtures = fixtures();
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("work dir");
        let backend = if talking {
            let (input, output) = (dir.join("in.wav"), dir.join("out.wav"));
            // A 440 Hz tone at -14 dBFS for a minute: loud enough for any gate, far from
            // the limiter.
            Clip::from_samples(
                (0..48_000 * 60)
                    .map(|i| 0.2 * (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin())
                    .collect(),
            )
            .save(&input)
            .expect("save the microphone");
            format!("file:{}:{}", input.display(), output.display())
        } else {
            "null".to_owned()
        };
        let result = dir.join("result.txt");
        // The helper starts with an empty environment, so the plugin's mode and result file
        // are set by a script standing in for the helper.
        let script = dir.join("mumble-plugin-host.sh");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nMUMCORD_TEST_MUMBLE_PLUGIN_MODE='{mode}' \
                 MUMCORD_TEST_MUMBLE_PLUGIN_RESULT='{}' exec '{}' \"$@\"\n",
                result.display(),
                fixtures.helper.display()
            ),
        )
        .expect("write the helper script");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("make the helper script executable");
        // SAFETY: set before any audio thread exists; tests run with --test-threads=1.
        unsafe {
            std::env::set_var("MUMCORD_AUDIO_BACKEND", backend);
            std::env::set_var("MUMCORD_MUMBLE_PLUGIN_HOST", &script);
        }
        let (engine, rx) = Engine::new(
            &dir.join("data"),
            SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        engine
            .identity_create(ME.into(), None)
            .await
            .expect("identity");
        let server = engine
            .server_add(ServerFields {
                label: "plugins".into(),
                address: env::HOST.into(),
                port: common::v15(),
                username: ME.into(),
                password: match env::testenv_var("SERVER_PASSWORD") {
                    Some(p) => PasswordChange::Set(p),
                    None => PasswordChange::Keep,
                },
            })
            .await
            .expect("server");
        let mut settings = engine.settings().expect("settings");
        settings.mumble_plugins_allowed = true;
        engine.update_settings(settings).await.expect("allow");
        let manager = engine.open_mumble_plugins(false).await.expect("manager");
        let picked = dir.join(format!("lib{PLUGIN}.so"));
        std::fs::copy(&fixtures.plugin, &picked).expect("copy the test plugin");
        let candidate = manager.inspect(&picked).await.expect("inspect");
        let id = manager
            .install(&candidate.token, false)
            .await
            .expect("install");
        assert_eq!(id, PLUGIN);
        let run = Self {
            engine,
            rx,
            manager,
            result: ResultFile(result),
            server: server.id,
            dir,
        };
        for permission in permissions {
            run.manager
                .set_permission(PLUGIN, *permission, true)
                .await
                .expect("switch on");
        }
        run.manager.set_enabled(PLUGIN, true).await.expect("enable");
        run.wait_state(MumblePluginState::Running).await;
        run
    }

    async fn state(&self) -> MumblePluginState {
        let list = self.manager.list().await.expect("list");
        list.iter().find(|p| p.id == PLUGIN).expect("plugin").state
    }

    async fn wait_state(&self, wanted: MumblePluginState) {
        let deadline = tokio::time::Instant::now() + WAIT;
        while self.state().await != wanted {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for the plugin to be {wanted:?}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn wait_event<T>(
        &mut self,
        what: &str,
        mut pick: impl FnMut(&EngineEvent) -> Option<T>,
    ) -> T {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let event = tokio::time::timeout_at(deadline, self.rx.recv())
                .await
                .unwrap_or_else(|_| panic!("timed out waiting for {what}"))
                .expect("event stream open");
            if let Some(found) = pick(&event) {
                return found;
            }
        }
    }

    async fn connect(&mut self) -> Snapshot {
        self.engine.connect(self.server, None).expect("connect");
        let (engine, server) = (self.engine.clone(), self.server);
        self.wait_event("sync", |e| match e {
            EngineEvent::CertTrustRequired { fingerprint, .. } => {
                engine
                    .cert_trust_decide(server, fingerprint, true)
                    .expect("trust");
                None
            }
            EngineEvent::ServerSynced(s) => Some((**s).clone()),
            _ => None,
        })
        .await
    }

    /// Stops the plugin and starts it again while the server is connected.
    async fn restart_plugin(&self) {
        self.manager.set_enabled(PLUGIN, false).await.expect("off");
        self.manager.set_enabled(PLUGIN, true).await.expect("on");
        self.wait_state(MumblePluginState::Running).await;
    }

    fn bot(&self, name: &str) -> BotConfig {
        BotConfig {
            data_dir: Some(self.dir.join(name)),
            ..BotConfig::new(name, common::v15())
        }
    }
}

fn channel(snapshot: &Snapshot, name: &str) -> u32 {
    let found = snapshot.channels.iter().find(|c| c.name == name);
    found.unwrap_or_else(|| panic!("channel {name}")).id
}

/// Waits until the admin sees a channel called `name` and returns its id.
async fn wait_channel(admin: &Bot, name: &str) -> u32 {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let state = admin.state();
        if let Some(found) = state.channels.values().find(|c| c.name == name) {
            return found.id;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for channel {name}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Removes what an earlier, failed run may have left behind and returns those channels.
async fn remove_leftovers(admin: &Bot) -> Vec<u32> {
    let mut removed = Vec::new();
    for channel in admin.state().channels.values() {
        if [NOWHERE, TEMP, TEMP_RENAMED].contains(&channel.name.as_str()) {
            admin
                .handle()
                .send_channel_remove(channel.id)
                .expect("remove a leftover channel");
            removed.push(channel.id);
        }
    }
    removed
}

/// The people and channels of the server, as far as the plugin's questions go.
#[derive(Default)]
struct View {
    /// Name, channel and certificate hash by session.
    users: BTreeMap<u32, (String, u32, Option<String>)>,
    /// Names by channel id.
    channels: BTreeMap<u32, String>,
}

impl View {
    fn of_snapshot(snapshot: &Snapshot) -> Self {
        Self {
            users: snapshot
                .users
                .iter()
                .map(|u| {
                    (
                        u.session,
                        (u.name.clone(), u.channel_id, u.cert_hash.clone()),
                    )
                })
                .collect(),
            channels: snapshot
                .channels
                .iter()
                .map(|c| (c.id, c.name.clone()))
                .collect(),
        }
    }

    fn of_state(state: &mumbot::protocol::ServerState) -> Self {
        Self {
            users: state
                .users
                .values()
                .map(|u| {
                    (
                        u.session,
                        (u.name.clone(), u.channel_id, u.cert_hash.clone()),
                    )
                })
                .collect(),
            channels: state
                .channels
                .values()
                .map(|c| (c.id, c.name.clone()))
                .collect(),
        }
    }

    fn users_in(&self, channel: u32) -> String {
        list(
            self.users
                .iter()
                .filter(|(_, user)| user.1 == channel)
                .map(|(session, _)| *session),
        )
    }

    /// What the test plugin must have recorded for its questions about the fixed ids (users
    /// 1 and 2, channel 5), given who is muted locally.
    fn expected(&self, locally_muted: &[u32]) -> Vec<(&'static str, String)> {
        let text = |text: &str| format!("0 {text} freed=0");
        let (user_1, user_2) = (self.users.get(&1), self.users.get(&2));
        let channel_5 = self.channels.get(&5);
        let found = |id: Option<&u32>, missing: &str| {
            id.map_or_else(|| missing.to_owned(), |id| format!("0 {id}"))
        };
        vec![
            ("getActiveServerConnection", "0 1".to_owned()),
            ("isConnectionSynchronized", "0 true".to_owned()),
            (
                "getUserName",
                user_1.map_or(USER_NOT_FOUND.to_owned(), |u| text(&u.0)),
            ),
            (
                "getChannelName",
                channel_5.map_or(CHANNEL_NOT_FOUND.to_owned(), |name| text(name)),
            ),
            ("getAllUsers", list(self.users.keys().copied())),
            ("getAllChannels", list(self.channels.keys().copied())),
            (
                "getChannelOfUser",
                user_2.map_or(USER_NOT_FOUND.to_owned(), |u| format!("0 {}", u.1)),
            ),
            (
                "getUsersInChannel",
                channel_5.map_or(CHANNEL_NOT_FOUND.to_owned(), |_| self.users_in(5)),
            ),
            ("getUsersInChannel:empty", self.users_in(0)),
            // Voice activation, Mumcord's default.
            ("getLocalUserTransmissionMode", "0 1".to_owned()),
            (
                "isUserLocallyMuted",
                user_2.map_or(USER_NOT_FOUND.to_owned(), |_| {
                    format!("0 {}", locally_muted.contains(&2))
                }),
            ),
            (
                "getUserHash",
                user_1.map_or(USER_NOT_FOUND.to_owned(), |u| {
                    text(u.2.as_deref().unwrap_or_default())
                }),
            ),
            (
                "findUserByName",
                found(
                    self.users
                        .iter()
                        .find(|(_, u)| u.0 == BOB)
                        .map(|(id, _)| id),
                    USER_NOT_FOUND,
                ),
            ),
            (
                "findChannelByName",
                found(
                    self.channels
                        .iter()
                        .find(|(_, name)| *name == NOWHERE)
                        .map(|(id, _)| id),
                    CHANNEL_NOT_FOUND,
                ),
            ),
            ("getLocalUserID:unknown", "5 -".to_owned()),
            ("log", "0 ".to_owned()),
        ]
    }
}

/// The SHA-1 of the test server's certificate, read without the engine.
fn server_certificate_sha1() -> String {
    let shown = Command::new("sh")
        .arg("-c")
        .arg(format!(
            "openssl s_client -connect {}:{} </dev/null 2>/dev/null \
             | openssl x509 -noout -fingerprint -sha1",
            env::HOST,
            common::v15()
        ))
        .output()
        .expect("run openssl");
    let text = String::from_utf8_lossy(&shown.stdout);
    let (_, fingerprint) = text.trim().split_once('=').expect("a fingerprint");
    fingerprint.replace(':', "").to_lowercase()
}

fn list(ids: impl IntoIterator<Item = u32>) -> String {
    let ids: Vec<String> = ids.into_iter().map(|id| id.to_string()).collect();
    format!("0 [{}] freed=0", ids.join(","))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a private testenv v15 (MUMCORD_LIVE=1)"]
async fn a_plugin_sees_the_events_and_the_state_of_the_server() {
    if !live() {
        return;
    }
    let log = Log::capture();
    let logged_from = log.position();
    let mut run = Run::start("live_mumble_plugins", "").await;
    assert_eq!(run.result.events(), [] as [&str; 0], "not connected yet");

    // Connected: the server is announced and the answers describe it.
    let snapshot = run.connect().await;
    let me = snapshot.self_session;
    let (root, raid) = (0, channel(&snapshot, "Raid"));
    let own = snapshot.users.iter().find(|u| u.session == me).expect("me");
    let own_hash = own.cert_hash.clone().expect("own certificate hash");
    assert_eq!(own.channel_id, root);
    let server_hash = server_certificate_sha1();
    let first = run.result.answers(1).await;
    let mut expected = View::of_snapshot(&snapshot).expected(&[]);
    expected.extend([
        ("getLocalUserID", format!("0 {me}")),
        ("isLocalUserMuted", format!("0 {}", own.self_mute)),
        ("isLocalUserDeafened", format!("0 {}", own.self_deaf)),
        ("getServerHash", format!("0 {server_hash} freed=0")),
    ]);
    for (function, expected) in expected {
        assert_eq!(first[function], expected, "{function} after the sync");
    }
    // Functions behind a switch that is off answer an error and write nothing, and the plugin
    // goes on (AC-19.8, AC-19.20 off). Voice hold has no counterpart in Mumcord.
    for function in ["requestLocalUserMute", "requestUserMove", "sendData"] {
        assert_eq!(first[function], "-1 -", "{function} needs its switch");
    }
    assert_eq!(first["getMumbleSetting_int"], "14 -");
    // No switch, but the file does not exist.
    assert_eq!(first["playSample"], "8 -");
    assert_eq!(run.state().await, MumblePluginState::Running);

    // The own comment, to be read back in the next round.
    run.engine
        .set_own_comment(run.server, COMMENT.into())
        .await
        .expect("own comment");
    // The own move, and with it voice on this server, so that talking is heard.
    run.engine
        .join_channel(run.server, raid)
        .expect("join Raid");
    run.result
        .wait(&format!("event onChannelEntered 1 {me} {root} {raid}"))
        .await;

    // A second client joins, moves and talks.
    let bob = Bot::connect(run.bot(BOB)).await.expect("Bob");
    let bob_session = bob.own_user().expect("Bob's user").session;
    let bob_voice = BotVoice::start(&bob).await.expect("Bob's voice");
    bob.join("Raid").await.expect("Bob joins Raid");
    run.result
        .wait(&format!(
            "event onChannelEntered 1 {bob_session} {root} {raid}"
        ))
        .await;
    let speech =
        Clip::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testenv/audio/speech.wav"))
            .expect("speech clip");
    bob_voice
        .play(
            &speech,
            PlayOptions {
                max_duration: Some(Duration::from_secs(2)),
                ..PlayOptions::default()
            },
        )
        .await
        .expect("Bob talks");
    let talking = |state: u8| format!("event onUserTalkingStateChanged 1 {bob_session} {state}");
    run.result.wait(&talking(1)).await;
    run.result.wait(&talking(0)).await;

    // An admin joins and adds, renames and removes channels.
    let admin = Bot::connect(BotConfig::superuser(common::v15()))
        .await
        .expect("SuperUser");
    let admin_session = admin.own_user().expect("admin's user").session;
    let leftovers = remove_leftovers(&admin).await;
    let create = |name: &str, description: Option<String>| {
        admin
            .handle()
            .send_channel_state(proto::ChannelState {
                parent: Some(root),
                name: Some(name.into()),
                description,
                ..Default::default()
            })
            .expect("create a channel");
    };
    create(TEMP, None);
    let temp = wait_channel(&admin, TEMP).await;
    create(NOWHERE, Some(description()));
    let nowhere = wait_channel(&admin, NOWHERE).await;
    let change = |state: proto::ChannelState| {
        admin
            .handle()
            .send_channel_state(proto::ChannelState {
                channel_id: Some(temp),
                ..state
            })
            .expect("change a channel");
    };
    change(proto::ChannelState {
        name: Some(TEMP_RENAMED.into()),
        ..Default::default()
    });
    // Waited for: the server silently drops commands that come faster than its rate limit.
    assert_eq!(wait_channel(&admin, TEMP_RENAMED).await, temp);
    admin
        .handle()
        .send_channel_remove(temp)
        .expect("remove a channel");
    run.result
        .wait(&format!("event onChannelRemoved 1 {temp}"))
        .await;

    // A plugin started while connected gets the same picture (second round of answers).
    run.engine
        .person_set_local_mute(run.server, bob_session, true)
        .expect("mute Bob locally");
    run.restart_plugin().await;
    let second = run.result.answers(2).await;
    let view = View::of_state(&admin.state());
    assert_eq!(view.users[&me].2.as_deref(), Some(own_hash.as_str()));
    let mut expected = view.expected(&[bob_session]);
    expected.push(("getLocalUserID", format!("0 {me}")));
    if me == 1 {
        expected.push(("getUserComment", format!("0 {COMMENT} freed=0")));
    }
    for (function, expected) in expected {
        assert_eq!(
            second[function], expected,
            "{function} with Bob and the admin"
        );
    }
    // On a server that was just reset and restarted the plugin's fixed ids are the engine,
    // Bob and the new channel; otherwise they are whoever has them, or nobody.
    let fresh = (me, bob_session, nowhere) == (1, 2, 5);
    if fresh {
        assert_eq!(second["isUserLocallyMuted"], "0 true");
        assert_eq!(second["getChannelOfUser"], format!("0 {raid}"));
        // Only the hash of the long description is known: asked for now, there next time.
        assert_eq!(second["getChannelDescription"], UNSYNCHRONIZED_BLOB);
        run.restart_plugin().await;
        let third = run.result.answers(3).await;
        assert_eq!(
            third["getChannelDescription"],
            format!("0 {} freed=0", description())
        );
    } else {
        eprintln!(
            "not a fresh server (sessions {me} and {bob_session}, channel {nowhere}): local \
             mute and the requested description were not checked"
        );
    }
    let rounds = if fresh { 3 } else { 2 };

    // Everybody leaves, the channel goes, the connection ends.
    bob.disconnect().await.expect("Bob leaves");
    run.result
        .wait(&format!("event onUserRemoved 1 {bob_session}"))
        .await;
    admin
        .handle()
        .send_channel_remove(nowhere)
        .expect("remove the channel");
    run.result
        .wait(&format!("event onChannelRemoved 1 {nowhere}"))
        .await;
    admin.disconnect().await.expect("admin leaves");
    run.result
        .wait(&format!("event onUserRemoved 1 {admin_session}"))
        .await;
    run.engine.disconnect(run.server);
    run.result.wait("event onServerDisconnected 1").await;

    // AC-19.6: the events in the order things happened.
    // Connecting announces what is already there as upstream's header documents it: every
    // channel but the root (its first name counts as a rename), then everyone on the server.
    let mut expected = vec!["onServerConnected 1".to_owned()];
    let mut channels_at_sync: Vec<u32> = snapshot
        .channels
        .iter()
        .map(|c| c.id)
        .filter(|id| *id != root)
        .collect();
    channels_at_sync.sort_unstable();
    for id in channels_at_sync {
        expected.push(format!("onChannelAdded 1 {id}"));
        expected.push(format!("onChannelRenamed 1 {id}"));
    }
    let mut users_at_sync: Vec<(u32, u32)> = snapshot
        .users
        .iter()
        .map(|u| (u.session, u.channel_id))
        .collect();
    users_at_sync.sort_unstable();
    for (session, channel) in users_at_sync {
        expected.push(format!("onUserAdded 1 {session}"));
        expected.push(format!("onChannelEntered 1 {session} -1 {channel}"));
    }
    expected.extend([
        "onServerSynchronized 1".to_owned(),
        format!("onChannelExited 1 {me} {root}"),
        format!("onChannelEntered 1 {me} {root} {raid}"),
        format!("onUserAdded 1 {bob_session}"),
        format!("onChannelEntered 1 {bob_session} -1 {root}"),
        format!("onChannelExited 1 {bob_session} {root}"),
        format!("onChannelEntered 1 {bob_session} {root} {raid}"),
        format!("onUserAdded 1 {admin_session}"),
        format!("onChannelEntered 1 {admin_session} -1 {root}"),
    ]);
    expected.extend(
        leftovers
            .iter()
            .map(|id| format!("onChannelRemoved 1 {id}")),
    );
    expected.extend([
        format!("onChannelAdded 1 {temp}"),
        format!("onChannelRenamed 1 {temp}"),
        format!("onChannelAdded 1 {nowhere}"),
        format!("onChannelRenamed 1 {nowhere}"),
        format!("onChannelRenamed 1 {temp}"),
        format!("onChannelRemoved 1 {temp}"),
    ]);
    for _ in 1..rounds {
        expected.push("onServerConnected 1".to_owned());
        expected.push("onServerSynchronized 1".to_owned());
    }
    expected.extend([
        format!("onChannelExited 1 {bob_session} {raid}"),
        format!("onUserRemoved 1 {bob_session}"),
        format!("onChannelRemoved 1 {nowhere}"),
        format!("onChannelExited 1 {admin_session} {root}"),
        format!("onUserRemoved 1 {admin_session}"),
        "onServerDisconnected 1".to_owned(),
    ]);
    assert_eq!(run.result.events(), expected);
    assert_eq!(run.state().await, MumblePluginState::Running);
    run.manager.shutdown().await;

    // AC-19.15: the log names the plugin and its states, marks the plugin's own text, and
    // says nothing about the people and channels of the server.
    let logged = log.since(logged_from);
    let about_plugins: Vec<&str> = logged
        .lines()
        .filter(|line| line.contains("mumble_plugins"))
        .collect();
    let has = |needle: &str| about_plugins.iter().any(|line| line.contains(needle));
    assert!(has(&format!("Mumble plugin running plugin={PLUGIN}")));
    assert!(has(&format!("Mumble plugin stopped plugin={PLUGIN}")));
    let own_text = about_plugins
        .iter()
        .find(|line| line.contains("hello from the test plugin"))
        .expect("the plugin's own line");
    assert!(own_text.contains(&format!("Mumble plugin wrote to the log plugin={PLUGIN}")));
    for private in [
        ME,
        BOB,
        "SuperUser",
        NOWHERE,
        TEMP,
        TEMP_RENAMED,
        "Raid",
        "Lobby",
        COMMENT,
        "mp-plugin-description",
        own_hash.as_str(),
        server_hash.as_str(),
    ] {
        let leak = about_plugins.iter().find(|line| line.contains(private));
        assert_eq!(
            leak, None,
            "a log line about Mumble plugins names {private:?}"
        );
    }
}

/// AC-19.9, engine part: a plugin that crashes when the second client joins ends alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a private testenv v15 (MUMCORD_LIVE=1)"]
async fn a_plugin_that_crashes_on_a_join_leaves_the_engine_connected() {
    if !live() {
        return;
    }
    Log::capture();
    let mut run = Run::start("live_mumble_plugins_crash", "crash").await;
    let snapshot = run.connect().await;
    let raid = channel(&snapshot, "Raid");
    run.result.wait("event onServerSynchronized 1").await;
    assert_eq!(run.state().await, MumblePluginState::Running);

    let bob = Bot::connect(run.bot(BOB)).await.expect("Bob");
    let bob_session = bob.own_user().expect("Bob's user").session;
    run.result
        .wait(&format!("event onUserAdded 1 {bob_session}"))
        .await;
    run.wait_state(MumblePluginState::StoppedAfterCrash).await;
    let list = run.manager.list().await.expect("list");
    assert!(!list[0].enabled, "switched off after the crash");
    assert_eq!(run.manager.helper_crashes(), 1);

    // The engine is still connected and follows the server.
    bob.join("Raid").await.expect("Bob joins Raid");
    run.wait_event("Bob in Raid", |e| {
        matches!(e, EngineEvent::UserUpserted(u) if u.session == bob_session && u.channel_id == raid)
            .then_some(())
    })
    .await;
    run.engine
        .join_channel(run.server, raid)
        .expect("join Raid");
    bob.wait_user(
        ME,
        &UserCheck {
            in_channel: Some("Raid".into()),
            ..UserCheck::default()
        },
    )
    .await
    .expect("the engine still acts on the server");
    assert_eq!(run.state().await, MumblePluginState::StoppedAfterCrash);
    bob.disconnect().await.expect("Bob leaves");
    run.engine.disconnect(run.server);
    run.manager.shutdown().await;
}

/// AC-19.20 (on): with "Act for me" the plugin's requests take effect like the user's own:
/// the second client sees the comment the plugin set, and the settings show its values.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a private testenv v15 (MUMCORD_LIVE=1)"]
async fn act_for_me_acts_on_the_server_like_the_user() {
    if !live() {
        return;
    }
    Log::capture();
    let mut run = Run::start_with(
        "live_mumble_plugins_act",
        "actions",
        &[MumblePluginPermission::Act],
    )
    .await;
    let bob = Bot::connect(run.bot(BOB)).await.expect("Bob");
    run.connect().await;
    run.result.wait_start("api playSample:null").await;
    let answers = run.result.lines();
    let code = |name: &str| {
        answers
            .iter()
            .find(|l| l.starts_with(&format!("api {name} ")))
            .cloned()
            .unwrap_or_default()
    };
    assert!(code("requestLocalUserMute").starts_with("api requestLocalUserMute 0"));
    assert!(code("requestSetLocalUserComment").starts_with("api requestSetLocalUserComment 0"));
    bob.wait_user(
        ME,
        &UserCheck {
            comment_contains: Some("from the plugin".into()),
            ..UserCheck::default()
        },
    )
    .await
    .expect("Bob sees the comment the plugin set");
    let settings = run.engine.settings().expect("settings");
    assert!((settings.positional.max_distance - 40.0).abs() < f32::EPSILON);
    bob.disconnect().await.expect("Bob leaves");
    run.engine.disconnect(run.server);
    run.manager.shutdown().await;
}

/// AC-19.21 to AC-19.23 between the engine and a second client: the plugin's own data
/// arrives, `mumcord.` ids never leave with the plugin's payload and never reach the plugin,
/// and a flood is held to the burst.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a private testenv v15 (MUMCORD_LIVE=1)"]
async fn plugin_data_goes_both_ways_without_mumcord_ids() {
    if !live() {
        return;
    }
    Log::capture();
    let mut run = Run::start_with(
        "live_mumble_plugins_data",
        "messages",
        &[MumblePluginPermission::Messages],
    )
    .await;
    let bob = Bot::connect(run.bot(BOB)).await.expect("Bob");
    let mut seen = bob.subscribe();
    run.connect().await;
    run.result.wait_start("api sendData:flood").await;
    let me = bob
        .wait_user(ME, &UserCheck::default())
        .await
        .expect("the engine is there")
        .session;
    let mut received = Vec::new();
    let until = tokio::time::Instant::now() + Duration::from_secs(8);
    while let Ok(Ok(event)) = tokio::time::timeout_at(until, seen.recv()).await {
        if let BotEvent::PluginData(data) = event
            && data.sender == Some(me)
        {
            received.push((data.data_id.clone(), data.data.to_vec()));
        }
    }
    assert!(
        received.contains(&("test.chat".to_owned(), b"hello".to_vec())),
        "{received:?}"
    );
    assert!(!received.iter().any(|(id, _)| id == "MUMCORD.p.dice"));
    assert!(
        !received
            .iter()
            .any(|(id, data)| id == "mumcord.hello" && data == b"hello")
    );
    let flood = received.iter().filter(|(id, _)| id == "test.flood").count();
    assert!(flood <= 4, "{flood} flood messages left the client");

    let bob_session = bob.own_user().expect("Bob").session;
    bob.handle()
        .send_plugin_data(&[me], "mumcord.hello", b"forged".to_vec())
        .expect("send");
    bob.handle()
        .send_plugin_data(&[me], "test.chat", b"from-bob".to_vec())
        .expect("send");
    run.result
        .wait(&format!(
            "event onReceiveData 1 {bob_session} test.chat from-bob"
        ))
        .await;
    assert!(
        !run.result
            .lines()
            .iter()
            .any(|l| l.starts_with("event onReceiveData") && l.contains("mumcord")),
        "a Mumcord id reached the plugin"
    );
    bob.disconnect().await.expect("Bob leaves");
    run.engine.disconnect(run.server);
    run.manager.shutdown().await;
}

/// The engine's voice as Bob hears it, in dBFS, over `window`.
async fn heard_db(voice: &BotVoice, session: u32, window: Duration) -> f32 {
    let from = std::time::Instant::now();
    tokio::time::sleep(window).await;
    let samples = voice.render(Some(session), from, std::time::Instant::now());
    mumbot::voice::analysis::rms_db(&samples)
}

/// AC-19.40 against the server: "Audio access" off, Bob hears the tone as it is; on, the gain
/// mode halves what Bob hears (-6 dB).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a private testenv v15 (MUMCORD_LIVE=1)"]
async fn audio_access_halves_what_the_other_client_hears() {
    if !live() {
        return;
    }
    Log::capture();
    let mut run = Run::start_talking("live_mumble_plugins_gain", "audio_gain").await;
    let bob = Bot::connect(run.bot(BOB)).await.expect("Bob");
    let voice = BotVoice::start(&bob).await.expect("Bob's voice");
    let snapshot = run.connect().await;
    let me = snapshot.self_session;
    // A fresh connect keeps the engine muted until it joins a channel (QA.2).
    bob.join("Raid").await.expect("Bob joins Raid");
    run.engine
        .join_channel(run.server, channel(&snapshot, "Raid"))
        .expect("join Raid");
    tokio::time::sleep(Duration::from_secs(2)).await;
    let plain = heard_db(&voice, me, Duration::from_secs(2)).await;
    assert!(plain > -30.0, "Bob hears nothing: {plain} dBFS");
    run.manager
        .set_permission(PLUGIN, MumblePluginPermission::Audio, true)
        .await
        .expect("audio on");
    run.result
        .wait_start("audio onAudioInput 480 1 48000")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let halved = heard_db(&voice, me, Duration::from_secs(2)).await;
    eprintln!("Bob hears {plain:.1} dBFS, with the plugin {halved:.1} dBFS");
    assert!((plain - halved - 6.0).abs() < 1.5, "{plain} → {halved}");
    bob.disconnect().await.expect("Bob leaves");
    run.engine.disconnect(run.server);
    run.manager.shutdown().await;
}

/// AC-19.41 against the server: with a plugin that takes 20 ms per frame Bob hears the tone
/// unchanged and without gaps, and "Audio access" turns itself off within 15 seconds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a private testenv v15 (MUMCORD_LIVE=1)"]
async fn a_slow_audio_plugin_never_breaks_the_voice_and_loses_audio_access() {
    if !live() {
        return;
    }
    Log::capture();
    let mut run = Run::start_talking("live_mumble_plugins_slow", "audio_slow").await;
    let bob = Bot::connect(run.bot(BOB)).await.expect("Bob");
    let voice = BotVoice::start(&bob).await.expect("Bob's voice");
    let snapshot = run.connect().await;
    let me = snapshot.self_session;
    // A fresh connect keeps the engine muted until it joins a channel (QA.2).
    bob.join("Raid").await.expect("Bob joins Raid");
    run.engine
        .join_channel(run.server, channel(&snapshot, "Raid"))
        .expect("join Raid");
    tokio::time::sleep(Duration::from_secs(2)).await;
    let plain = heard_db(&voice, me, Duration::from_secs(2)).await;
    let from = std::time::Instant::now();
    run.manager
        .set_permission(PLUGIN, MumblePluginPermission::Audio, true)
        .await
        .expect("audio on");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        let list = run.manager.list().await.expect("list");
        let plugin = list.iter().find(|p| p.id == PLUGIN).expect("plugin");
        if plugin.audio_too_slow {
            assert!(!plugin.permissions.audio);
            assert_eq!(plugin.state, MumblePluginState::Running);
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "audio access stayed on"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // Nothing missing and nothing changed while the plugin was too slow.
    let levels = voice.levels(Some(me), from, std::time::Instant::now(), 100);
    let quiet = levels.iter().filter(|db| **db < plain - 3.0).count();
    eprintln!(
        "{} windows of 100 ms, {quiet} quieter than {plain:.1} dBFS - 3 dB",
        levels.len()
    );
    assert!(quiet <= 1, "{levels:?}");
    bob.disconnect().await.expect("Bob leaves");
    run.engine.disconnect(run.server);
    run.manager.shutdown().await;
}
