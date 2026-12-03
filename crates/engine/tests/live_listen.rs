//! Listening to channels without joining them (spec 17) against the local test servers: what
//! is heard and how loud, what stays silent, refusals and restoring after a reconnect.
//! `testenv/up.sh v15`, `v14`, `v13`, `v16` and `limit`, then:
//! `MUMCORD_LIVE=1 cargo test -p mumcord-engine --features test-backend --test live_listen -- --ignored --test-threads=1 --nocapture`
#![cfg(all(feature = "test-backend", not(target_os = "freebsd")))]

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use common::host::{Host, SAMPLE_RATE, rms, speech_like};
use mumble_client_protocol::WhisperKind;
use mumbot::protocol::proto;
use mumbot::voice::{BotVoice, Clip, PlayOptions};
use mumbot::{Bot, BotConfig, env};
use mumcord_engine::store::SecretBackend;
use mumcord_engine::whisper::WhisperTo;
use mumcord_engine::{
    Engine, EngineEvent, ErrorKind, EventReceiver, PasswordChange, SecretStore, ServerFields,
    ServerId, Snapshot,
};

const WAIT: Duration = Duration::from_secs(20);
/// How long a level is measured; the first part is skipped, gains fade and audio is buffered.
const WINDOW: Duration = Duration::from_millis(2500);
const SETTLE: usize = SAMPLE_RATE;
/// The tone bots play at 0.2 peak (0.14 RMS); anything this quiet is silence.
const SILENT: f32 = 0.005;
const HEARD: f32 = 0.05;

fn live() -> bool {
    let on = std::env::var("MUMCORD_LIVE").is_ok_and(|v| v == "1");
    if !on {
        eprintln!("skipped: set MUMCORD_LIVE=1 and start the testenv servers");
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

/// Secrets that outlive one engine, like the system keyring outlives an app run.
#[derive(Clone, Default)]
struct Keyring(Arc<Mutex<HashMap<String, Vec<u8>>>>);

impl SecretBackend for Keyring {
    fn set(&self, account: &str, secret: &[u8]) -> mumcord_engine::store::Result<()> {
        self.items().insert(account.to_owned(), secret.to_vec());
        Ok(())
    }

    fn get(&self, account: &str) -> mumcord_engine::store::Result<Option<Vec<u8>>> {
        Ok(self.items().get(account).cloned())
    }

    fn delete(&self, account: &str) -> mumcord_engine::store::Result<()> {
        self.items().remove(account);
        Ok(())
    }
}

impl Keyring {
    fn items(&self) -> std::sync::MutexGuard<'_, HashMap<String, Vec<u8>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A running Mumcord with its own audio, connected to one test server.
struct App {
    engine: Engine,
    events: EventReceiver,
    host: Host,
    server: ServerId,
    session: u32,
    snapshot: Snapshot,
}

/// The state of the first sync after a connect.
async fn synced(engine: &Engine, events: &mut EventReceiver, server: ServerId) -> Snapshot {
    engine.connect(server, None).expect("connect");
    wait_for(events, "synced", |e| match e {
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

impl App {
    async fn start(data: &Path, name: &str, port: u16) -> Self {
        Self::start_with(data, name, port, &Keyring::default()).await
    }

    /// Starts the app on the profile in `data` with the secrets in `keyring`; the same two
    /// again are the same profile after a restart.
    async fn start_with(data: &Path, name: &str, port: u16, keyring: &Keyring) -> Self {
        let (host, audio) = Host::start();
        let (engine, events) = Engine::with_external_audio(
            data,
            SecretStore::with_backend(Arc::new(keyring.clone())),
            tokio::runtime::Handle::current(),
            audio,
        )
        .expect("engine");
        let server = match engine.servers().await.expect("servers").first() {
            Some(saved) => saved.id,
            None => {
                engine
                    .identity_create(name.to_owned(), None)
                    .await
                    .expect("identity");
                engine
                    .server_add(ServerFields {
                        label: "test".into(),
                        address: env::HOST.into(),
                        port,
                        username: name.to_owned(),
                        password: match env::testenv_var("SERVER_PASSWORD") {
                            Some(p) => PasswordChange::Set(p),
                            None => PasswordChange::Keep,
                        },
                    })
                    .await
                    .expect("server")
                    .id
            }
        };
        let mut events = events;
        let snapshot = synced(&engine, &mut events, server).await;
        Self {
            engine,
            events,
            host,
            server,
            session: snapshot.self_session,
            snapshot,
        }
    }

    async fn connect(&mut self) {
        self.snapshot = synced(&self.engine, &mut self.events, self.server).await;
        self.session = self.snapshot.self_session;
    }

    fn channel(&self, name: &str) -> u32 {
        self.snapshot
            .channels
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("channel {name}"))
            .id
    }

    /// Joins a channel for voice and waits until the server moved the user there.
    async fn join(&mut self, name: &str) {
        let id = self.channel(name);
        self.engine.join_channel(self.server, id).expect("join");
        let me = self.session;
        wait_for(&mut self.events, "the own move", |e| match e {
            EngineEvent::UserUpserted(u) if u.session == me && u.channel_id == id => Some(()),
            _ => None,
        })
        .await;
    }

    async fn listen(&self, name: &str) {
        self.engine
            .channel_listen(self.server, self.channel(name))
            .await
            .unwrap_or_else(|e| panic!("listening to {name}: {e:?}"));
    }

    fn listened(&self) -> Vec<u32> {
        self.engine
            .snapshot_of(self.server)
            .expect("snapshot")
            .listened_channels
            .iter()
            .map(|c| c.channel_id)
            .collect()
    }

    /// Level of what the app plays during the next [`WINDOW`].
    async fn level(&self) -> f32 {
        let from = self.host.played_len();
        tokio::time::sleep(WINDOW).await;
        let played = self.host.played_from(from);
        rms(&played[SETTLE.min(played.len())..])
    }

    /// The listening volume of a listened channel, as the UI is told.
    fn volume(&self, channel: u32) -> Option<u8> {
        self.engine
            .snapshot_of(self.server)
            .expect("snapshot")
            .listened_channels
            .iter()
            .find(|c| c.channel_id == channel)
            .map(|c| c.volume_percent)
    }

    fn set_volume(&self, channel: u32, percent: u8) {
        self.engine
            .channel_set_listen_volume(self.server, channel, percent, true)
            .expect("listen volume");
    }

    /// The session of the only person in `channel`.
    fn person_in(&self, channel: u32) -> u32 {
        let users = self
            .engine
            .snapshot_of(self.server)
            .expect("snapshot")
            .users;
        let mut there = users.iter().filter(|u| u.channel_id == channel);
        let session = there.next().expect("someone in the channel").session;
        assert!(there.next().is_none(), "only one person in the channel");
        session
    }

    /// Amplitude of each tone in what the app plays during the next [`WINDOW`], so several
    /// bots with different tones can be told apart.
    async fn tones<const N: usize>(&self, hz: [f32; N]) -> [f32; N] {
        let from = self.host.played_len();
        tokio::time::sleep(WINDOW).await;
        let played = self.host.played_from(from);
        let steady = &played[SETTLE.min(played.len())..];
        hz.map(|hz| {
            let step = hz * std::f32::consts::TAU / SAMPLE_RATE as f32;
            let (re, im) = steady
                .iter()
                .enumerate()
                .fold((0.0, 0.0), |(re, im), (i, x)| {
                    let phase = i as f32 * step;
                    (re + x * phase.cos(), im + x * phase.sin())
                });
            2.0 * (re * re + im * im).sqrt() / steady.len() as f32
        })
    }

    async fn wait_listened(&mut self, expected: &[u32]) {
        if self.listened() == expected {
            return;
        }
        wait_for(&mut self.events, "the listened channels", |e| match e {
            EngineEvent::ListenedChannelsChanged(channels)
                if channels
                    .iter()
                    .map(|c| c.channel_id)
                    .eq(expected.iter().copied()) =>
            {
                Some(())
            }
            _ => None,
        })
        .await;
    }
}

/// A bot that plays a steady tone into `channel` until it is dropped.
struct ToneBot {
    /// Keeps the bot connected.
    _bot: Bot,
    playing: tokio::task::JoinHandle<()>,
}

impl ToneBot {
    async fn start(dir: &Path, port: u16, channel: &str, hz: f32) -> Self {
        let name = unique("mc-tone");
        let bot = Bot::connect(BotConfig {
            data_dir: Some(dir.join(&name)),
            ..BotConfig::new(&name, port)
        })
        .await
        .expect("tone bot");
        bot.join(channel).await.expect("tone bot joins");
        let voice = BotVoice::start(&bot).await.expect("tone bot voice");
        let tone = Clip::from_samples(
            (0..SAMPLE_RATE)
                .map(|i| 0.2 * (i as f32 * hz * std::f32::consts::TAU / SAMPLE_RATE as f32).sin())
                .collect(),
        );
        let playing = tokio::spawn(async move {
            let options = PlayOptions {
                forever: true,
                max_duration: Some(Duration::from_secs(120)),
                ..PlayOptions::default()
            };
            if let Err(e) = voice.play(&tone, options).await {
                eprintln!("tone bot stopped: {e}");
            }
        });
        Self { _bot: bot, playing }
    }
}

impl Drop for ToneBot {
    fn drop(&mut self) {
        self.playing.abort();
    }
}

async fn observer(dir: &Path, port: u16, channel: &str) -> (Bot, BotVoice) {
    let name = unique("mc-watch");
    let bot = Bot::connect(BotConfig {
        data_dir: Some(dir.join(&name)),
        ..BotConfig::new(&name, port)
    })
    .await
    .expect("observer");
    bot.join(channel).await.expect("observer joins");
    let voice = BotVoice::start(&bot).await.expect("observer voice");
    (bot, voice)
}

/// Whether `watcher` sees `session` as a listener of `channel`, polled until it is `expected`.
async fn sees_listener(watcher: &Bot, session: u32, channel: u32, expected: bool) -> bool {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let listens = watcher
            .state()
            .users
            .get(&session)
            .is_some_and(|u| u.listening.contains(&channel));
        if listens == expected {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// AC-17.1 – AC-17.4 and AC-17.10 on the server at `port`.
async fn listen_flow(label: &str, port: u16) {
    let dir = work_dir(&format!("engine-live-listen-{label}"));
    let name = unique("mc-ear");
    let mut app = App::start(&dir.join("data"), &name, port).await;
    app.join("Lobby").await;
    let (raid, afk) = (app.channel("Raid"), app.channel("AFK"));
    let _raid_bot = ToneBot::start(&dir, port, "Raid", 440.0).await;
    let (watcher, watcher_voice) = observer(&dir, port, "Raid").await;
    tokio::time::sleep(Duration::from_secs(2)).await;

    // Not listening: nothing is heard.
    assert!(app.level().await < SILENT, "{label}: silent before");
    assert!(app.listened().is_empty());

    // Follow alone (the star) stays silent and shows no ear (FR-17.3).
    app.engine
        .channel_follow(app.server, raid)
        .await
        .expect("follow");
    assert!(app.level().await < SILENT, "{label}: follow is silent");
    assert!(app.listened().is_empty(), "{label}: follow is not listen");

    // Listen: the bot is heard.
    app.listen("Raid").await;
    assert_eq!(app.listened(), [raid]);
    let one = app.level().await;
    assert!(one > HEARD, "{label}: heard while listening: {one}");
    // Others see a listener; the own microphone never reaches the channel (AC-17.3).
    assert!(sees_listener(&watcher, app.session, raid, true).await);
    app.host.speak(&speech_like(SAMPLE_RATE * 2, 0.5));
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(
        watcher_voice.packet_count(app.session),
        0,
        "{label}: the own voice stays in the own channel"
    );

    // Unfollow while listening: still heard (AC-17.2).
    app.engine
        .channel_unfollow(app.server, raid)
        .expect("unfollow");
    assert!(app.level().await > HEARD, "{label}: heard without follow");
    assert!(sees_listener(&watcher, app.session, raid, true).await);

    // Deafen silences, the listener stays; mute changes nothing (AC-17.10).
    app.engine.set_self_deaf(true).expect("deafen");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(app.level().await < SILENT, "{label}: deafened");
    assert!(sees_listener(&watcher, app.session, raid, true).await);
    app.engine.set_self_deaf(false).expect("undeafen");
    app.engine.set_self_mute(true).expect("mute");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(app.level().await > HEARD, "{label}: muted mic still hears");

    // A second listened channel is heard at the same time (AC-17.4).
    let _afk_bot = ToneBot::start(&dir, port, "AFK", 620.0).await;
    app.listen("AFK").await;
    assert_eq!(app.listened(), [raid.min(afk), raid.max(afk)]);
    let two = app.level().await;
    assert!(two > one * 1.2, "{label}: both channels: {one} then {two}");

    // Stop listening to both: silent, and the listener is gone for others.
    app.engine
        .channel_unlisten(app.server, afk)
        .expect("unlisten");
    app.engine
        .channel_unlisten(app.server, raid)
        .expect("unlisten");
    assert!(app.listened().is_empty());
    assert!(
        sees_listener(&watcher, app.session, raid, false).await,
        "{label}: listener removed"
    );
    assert!(app.level().await < SILENT, "{label}: silent after");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn listening_plays_a_channel_and_follow_alone_stays_silent() {
    if live() {
        listen_flow("v15", common::v15()).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v14 (MUMCORD_LIVE=1)"]
async fn listening_works_the_same_on_a_1_4_server() {
    if live() {
        listen_flow("v14", common::v14()).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v16 (MUMCORD_LIVE=1)"]
async fn listening_works_the_same_on_a_1_6_server() {
    if live() {
        listen_flow("v16", common::v16()).await;
    }
}

/// AC-17.8: a 1.3 server cannot listen at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v13 (MUMCORD_LIVE=1)"]
async fn a_1_3_server_is_too_old_for_listening() {
    if !live() {
        return;
    }
    let dir = work_dir("engine-live-listen-v13");
    let app = App::start(&dir.join("data"), &unique("mc-ear"), common::v13()).await;
    assert!(!app.snapshot.info.follow_supported);
    let refused = app
        .engine
        .channel_listen(app.server, app.channel("Raid"))
        .await
        .expect_err("refused");
    assert_eq!(refused.kind, ErrorKind::ServerTooOld);
    assert!(app.listened().is_empty());
}

/// AC-17.9: inside a listened channel its voices are simply the own channel; leaving it
/// brings listening back without asking again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn joining_a_listened_channel_keeps_the_choice() {
    if !live() {
        return;
    }
    let dir = work_dir("engine-live-listen-join");
    let port = common::v15();
    let mut app = App::start(&dir.join("data"), &unique("mc-ear"), port).await;
    app.join("Lobby").await;
    let raid = app.channel("Raid");
    let _bot = ToneBot::start(&dir, port, "Raid", 440.0).await;
    app.listen("Raid").await;
    assert!(app.level().await > HEARD, "heard while listening");

    app.join("Raid").await;
    assert!(app.level().await > HEARD, "heard inside the channel");
    assert_eq!(app.listened(), [raid], "the choice stays");

    app.join("Lobby").await;
    assert!(app.level().await > HEARD, "heard again after leaving");
    assert_eq!(app.listened(), [raid]);
    app.engine
        .channel_unlisten(app.server, raid)
        .expect("unlisten");
}

/// AC-17.5: listened channels come back after a reconnect and after an app restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn listened_channels_are_restored_on_connect() {
    if !live() {
        return;
    }
    let dir = work_dir("engine-live-listen-restore");
    let port = common::v15();
    let name = unique("mc-ear");
    let data = dir.join("data");
    let keyring = Keyring::default();
    let mut app = App::start_with(&data, &name, port, &keyring).await;
    app.join("Lobby").await;
    let raid = app.channel("Raid");
    let _bot = ToneBot::start(&dir, port, "Raid", 440.0).await;
    app.listen("Raid").await;
    assert!(app.level().await > HEARD, "heard before");

    // Reconnect.
    app.engine.disconnect(app.server);
    tokio::time::sleep(Duration::from_secs(1)).await;
    app.connect().await;
    app.wait_listened(&[raid]).await;
    app.join("Lobby").await;
    assert!(app.level().await > HEARD, "heard after the reconnect");

    // Restart: a new engine on the same profile.
    app.engine.disconnect(app.server);
    tokio::time::sleep(Duration::from_secs(1)).await;
    drop(app);
    let mut app = App::start_with(&data, &name, port, &keyring).await;
    app.wait_listened(&[raid]).await;
    app.join("Lobby").await;
    assert!(app.level().await > HEARD, "heard after the restart");
    app.engine
        .channel_unlisten(app.server, raid)
        .expect("unlisten");
}

/// AC-17.6 and AC-17.13: the `limit` server refuses every listener. The request fails with
/// the limit (not a permission) error, and remembered channels that are refused on connect
/// are reported once, together.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv limit (MUMCORD_LIVE=1)"]
async fn the_listener_limit_refuses_listening() {
    if !live() {
        return;
    }
    let dir = work_dir("engine-live-listen-limit");
    let name = unique("mc-ear");
    let data = dir.join("data");
    let mut app = App::start(&data, &name, common::limit()).await;
    let refused = app
        .engine
        .channel_listen(app.server, app.channel("Raid"))
        .await
        .expect_err("refused");
    assert_eq!(refused.kind, ErrorKind::ListenerLimitReached);
    assert!(app.listened().is_empty(), "the ear never turns on");

    // Two channels remembered from better days: one summary on the next connect.
    app.engine.disconnect(app.server);
    tokio::time::sleep(Duration::from_secs(1)).await;
    {
        let store = mumcord_engine::store::Store::open(&data).expect("store");
        for path in ["Raid", "AFK"] {
            store
                .set_channel_listening(app.server, path, true)
                .expect("remember");
        }
    }
    app.connect().await;
    let mut reports = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    while let Ok(Some(event)) = tokio::time::timeout_at(deadline, app.events.recv()).await {
        if let EngineEvent::ListenRestoreFailed { count } = event {
            reports.push(count);
        }
    }
    assert_eq!(reports, [2], "exactly one summary for both channels");
    assert!(app.listened().is_empty());
    // The choice is kept for the next connect (FR-17.16).
    let store = mumcord_engine::store::Store::open(&data).expect("store");
    assert_eq!(
        store
            .listened_channels(app.server)
            .expect("listened")
            .into_iter()
            .map(|c| c.channel_path)
            .collect::<Vec<_>>(),
        ["AFK", "Raid"]
    );
}

/// AC-17.7: without the Listen permission the request is refused, and losing the permission
/// while listening ends it with one notice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn the_listen_permission_decides() {
    if !live() {
        return;
    }
    let dir = work_dir("engine-live-listen-acl");
    let port = common::v15();
    let admin = Bot::connect(BotConfig {
        data_dir: Some(dir.join("admin")),
        ..BotConfig::superuser(port)
    })
    .await
    .expect("superuser");
    admin.deny_listen("AFK").await.expect("deny listen");

    let mut app = App::start(&dir.join("data"), &unique("mc-ear"), port).await;
    app.join("Lobby").await;
    let afk = app.channel("AFK");
    let refused = app
        .engine
        .channel_listen(app.server, afk)
        .await
        .expect_err("refused");
    assert_eq!(refused.kind, ErrorKind::PermissionDenied);
    assert!(app.listened().is_empty());

    admin.allow_listen("AFK").await.expect("allow listen");
    // The server tells the new rights a moment later.
    let mut allowed = Err(refused);
    for _ in 0..20 {
        allowed = app.engine.channel_listen(app.server, afk).await;
        if allowed.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    allowed.expect("listening once allowed");
    assert_eq!(app.listened(), [afk]);

    while app.events.try_recv().is_ok() {}
    admin.deny_listen("AFK").await.expect("deny listen again");
    let ended = wait_for(&mut app.events, "listening to end", |e| match e {
        EngineEvent::ListenEnded {
            channel_id,
            channel_name,
        } => Some((*channel_id, channel_name.clone())),
        _ => None,
    })
    .await;
    assert_eq!(ended, (afk, "AFK".to_owned()));
    assert!(app.listened().is_empty(), "the ear is off");
    // Exactly one notice, and the choice is not tried again.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while let Ok(Some(event)) = tokio::time::timeout_at(deadline, app.events.recv()).await {
        assert!(
            !matches!(event, EngineEvent::ListenEnded { .. }),
            "a second notice"
        );
    }
    admin.allow_listen("AFK").await.expect("clean up");
}

/// What a listener of Raid gets from a speaker, as far as the engine shows it.
#[derive(Debug, PartialEq)]
struct Reached {
    /// The speaker showed as talking: their voice arrived.
    arrived: bool,
    whisper: Option<WhisperKind>,
    heard: bool,
}

/// Lets `speaker` talk for two seconds and reports what `listener` got from them. `to` picks
/// a whisper or shout target; it is set inside the observed time because a whisper sends
/// from the moment it starts.
async fn reach(listener: &mut App, speaker: &App, to: Option<WhisperTo>) -> Reached {
    while listener.events.try_recv().is_ok() {}
    let from = listener.host.played_len();
    if let Some(to) = &to {
        speaker
            .engine
            .whisper_start_to(speaker.server, to)
            .expect("whisper or shout");
    }
    speaker.host.speak(&speech_like(SAMPLE_RATE * 2, 0.5));
    let (mut arrived, mut whisper) = (false, None);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    while let Ok(Some(event)) = tokio::time::timeout_at(deadline, listener.events.recv()).await {
        match event {
            EngineEvent::TalkStateChanged {
                session,
                talking: true,
            } if session == speaker.session => arrived = true,
            EngineEvent::IncomingWhisperChanged {
                session,
                kind: Some(kind),
            } if session == speaker.session => whisper = Some(kind),
            _ => {}
        }
    }
    if to.is_some() {
        speaker.engine.whisper_stop();
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let heard = rms(&listener.host.played_from(from)) > 0.01;
    Reached {
        arrived,
        whisper,
        heard,
    }
}

/// AC-17.11, FR-17.30 and FR-17.34 on the server at `port`: how whispers, shouts and linked
/// channels reach somebody who listens to Raid from the Lobby.
async fn whisper_shout_and_link_flow(label: &str, port: u16) {
    let dir = work_dir(&format!("engine-live-listen-paths-{label}"));
    let mut listener = App::start(&dir.join("listener"), &unique("mc-ear"), port).await;
    listener.join("Lobby").await;
    let mut speaker = App::start(&dir.join("speaker"), &unique("mc-voice"), port).await;
    let (raid, afk) = (listener.channel("Raid"), listener.channel("AFK"));
    listener.listen("Raid").await;

    // Plain talk in the listened channel.
    speaker.join("Raid").await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let plain = reach(&mut listener, &speaker, None).await;
    eprintln!("{label}: talk in the listened channel: {plain:?}");
    assert_eq!(
        plain,
        Reached {
            arrived: true,
            whisper: None,
            heard: true
        },
        "{label}: plain talk"
    );

    // A whisper from the listened channel to the listener plays as a whisper (AC-17.11).
    let to = WhisperTo::Sessions(vec![listener.session]);
    let whispered = reach(&mut listener, &speaker, Some(to)).await;
    eprintln!("{label}: whisper from the listened channel: {whispered:?}");
    assert_eq!(
        whispered,
        Reached {
            arrived: true,
            whisper: Some(WhisperKind::Whisper),
            heard: true
        },
        "{label}: whisper"
    );

    // A shout into the listened channel from somebody outside it.
    speaker.join("AFK").await;
    let to = WhisperTo::Channel {
        channel_id: raid,
        children: false,
        links: false,
        group: None,
    };
    let shouted = reach(&mut listener, &speaker, Some(to)).await;
    eprintln!("{label}: shout into the listened channel from outside: {shouted:?}");
    // The server marks it as plain listener audio, without a shout mark. The speaker sits in
    // no channel the user is a listener of, so it is played like the listened channel's own
    // voices (FR-17.34).
    assert_eq!(
        shouted,
        Reached {
            arrived: true,
            whisper: None,
            heard: true
        },
        "{label}: shout from outside"
    );

    // Talk in a channel linked to the listened one (FR-17.34).
    let admin = Bot::connect(BotConfig {
        data_dir: Some(dir.join("admin")),
        ..BotConfig::superuser(port)
    })
    .await
    .expect("superuser");
    let link = |add: bool| proto::ChannelState {
        channel_id: Some(afk),
        links_add: if add { vec![raid] } else { Vec::new() },
        links_remove: if add { Vec::new() } else { vec![raid] },
        ..proto::ChannelState::default()
    };
    admin
        .handle()
        .send_channel_state(link(true))
        .expect("link AFK and Raid");
    tokio::time::sleep(Duration::from_secs(1)).await;
    let linked = reach(&mut listener, &speaker, None).await;
    admin
        .handle()
        .send_channel_state(link(false))
        .expect("unlink");
    admin.flush().await.expect("unlink sent");
    eprintln!("{label}: talk in a channel linked to the listened one: {linked:?}");
    assert_eq!(
        linked,
        Reached {
            arrived: true,
            whisper: None,
            heard: true
        },
        "{label}: linked channel"
    );

    // Unlinked again, the speaker's channel is not listened: nothing arrives.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let apart = reach(&mut listener, &speaker, None).await;
    assert!(!apart.arrived && !apart.heard, "{label}: {apart:?}");
    listener
        .engine
        .channel_unlisten(listener.server, raid)
        .expect("unlisten");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn whispers_shouts_and_links_reach_a_listener_on_1_5() {
    if live() {
        whisper_shout_and_link_flow("v15", common::v15()).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v14 (MUMCORD_LIVE=1)"]
async fn whispers_shouts_and_links_reach_a_listener_on_1_4() {
    if live() {
        whisper_shout_and_link_flow("v14", common::v14()).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v16 (MUMCORD_LIVE=1)"]
async fn whispers_shouts_and_links_reach_a_listener_on_1_6() {
    if live() {
        whisper_shout_and_link_flow("v16", common::v16()).await;
    }
}

/// AC-17.14 – AC-17.17 on the server at `port`: the volume of a listened channel.
async fn volume_flow(label: &str, port: u16) {
    let dir = work_dir(&format!("engine-live-listen-volume-{label}"));
    let name = unique("mc-ear");
    let data = dir.join("data");
    let keyring = Keyring::default();
    let mut app = App::start_with(&data, &name, port, &keyring).await;
    app.join("Lobby").await;
    let raid = app.channel("Raid");
    let raid_bot = ToneBot::start(&dir, port, "Raid", 440.0).await;
    app.listen("Raid").await;
    assert_eq!(app.volume(raid), Some(100), "{label}: default volume");
    let normal = app.level().await;
    assert!(normal > HEARD, "{label}: heard at 100 %: {normal}");

    // AC-17.14: 50 % is clearly quieter (the slider curve: −18 dB), 150 % louder.
    app.set_volume(raid, 50);
    assert_eq!(app.volume(raid), Some(50));
    let half = app.level().await;
    let ratio = half / normal;
    assert!((0.09..0.17).contains(&ratio), "{label}: 50 %: {ratio}");
    app.set_volume(raid, 150);
    let loud = app.level().await;
    assert!(loud > normal * 2.0, "{label}: 150 %: {loud} vs {normal}");
    assert!(
        app.engine
            .channel_set_listen_volume(app.server, raid, 155, true)
            .is_err(),
        "above 150 % is refused"
    );

    // AC-17.16: the channel volume multiplies with the person's, and a local mute wins.
    app.set_volume(raid, 50);
    let speaker = app.person_in(raid);
    app.engine
        .person_set_volume(app.server, speaker, 50)
        .expect("person volume");
    let both = app.level().await;
    assert!(both < half * 0.3, "{label}: both at 50 %: {both} vs {half}");
    assert!(both > 0.0, "{label}: still audible");
    app.engine
        .person_set_volume(app.server, speaker, 100)
        .expect("person volume");
    app.engine
        .person_set_local_mute(app.server, speaker, true)
        .expect("local mute");
    assert_eq!(app.level().await, 0.0, "{label}: locally muted");
    app.engine
        .person_set_local_mute(app.server, speaker, false)
        .expect("local unmute");

    // AC-17.15: 0 % is silent, but the listener stays registered for everyone to see.
    let (watcher, _watcher_voice) = observer(&dir, port, "AFK").await;
    app.set_volume(raid, 0);
    assert_eq!(app.level().await, 0.0, "{label}: muted channel");
    assert_eq!(app.listened(), [raid], "{label}: still listened at 0 %");
    assert!(sees_listener(&watcher, app.session, raid, true).await);

    // AC-17.14: someone in the own channel is not touched by the channel's volume.
    drop(raid_bot);
    let _lobby_bot = ToneBot::start(&dir, port, "Lobby", 660.0).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let own = app.level().await;
    assert!(
        (own / normal - 1.0).abs() < 0.15,
        "{label}: own channel at its level: {own} vs {normal}"
    );

    // AC-17.17: the level outlives stopping to listen and an app restart.
    app.set_volume(raid, 60);
    app.engine
        .channel_unlisten(app.server, raid)
        .expect("unlisten");
    app.engine.disconnect(app.server);
    tokio::time::sleep(Duration::from_secs(1)).await;
    drop(app);
    let mut app = App::start_with(&data, &name, port, &keyring).await;
    app.join("Lobby").await;
    assert!(
        app.listened().is_empty(),
        "{label}: not listened after the restart"
    );
    app.listen("Raid").await;
    assert_eq!(
        app.volume(raid),
        Some(60),
        "{label}: the earlier level is back"
    );
    app.engine
        .channel_set_listen_volume(app.server, raid, 100, true)
        .expect("reset volume");
    app.engine
        .channel_unlisten(app.server, raid)
        .expect("unlisten");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_listened_channel_has_its_own_volume() {
    if live() {
        volume_flow("v15", common::v15()).await;
    }
}

/// AC-17.18: the volume is applied in the app, so a 1.4 server behaves the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v14 (MUMCORD_LIVE=1)"]
async fn a_listened_channel_has_its_own_volume_on_a_1_4_server() {
    if live() {
        volume_flow("v14", common::v14()).await;
    }
}

/// AC-17.20 – AC-17.23, FR-17.24 – FR-17.27: listened channels drop while the own channel
/// talks. The decision "someone in my channel talks" is the UI's ducking logic (FR-2.76,
/// covered by its own tests); this test plays its part from the engine's talk events and
/// measures what the mixer does with the level.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn listened_channels_drop_while_the_own_channel_talks() {
    if !live() {
        return;
    }
    const RAID_HZ: f32 = 440.0;
    const AFK_HZ: f32 = 550.0;
    const OWN_HZ: f32 = 660.0;
    let near = |value: f32, expected: f32| (value / expected - 1.0).abs() < 0.2;
    let dir = work_dir("engine-live-listen-lower");
    let port = common::v15();
    let mut app = App::start(&dir.join("data"), &unique("mc-ear"), port).await;
    app.join("Lobby").await;
    let (raid, afk) = (app.channel("Raid"), app.channel("AFK"));
    let _raid_bot = ToneBot::start(&dir, port, "Raid", RAID_HZ).await;
    let _afk_bot = ToneBot::start(&dir, port, "AFK", AFK_HZ).await;
    app.listen("Raid").await;
    app.listen("AFK").await;
    let flags = |app: &App| -> Vec<(u32, bool)> {
        let snapshot = app.engine.snapshot_of(app.server).expect("snapshot");
        snapshot
            .listened_channels
            .iter()
            .map(|c| (c.channel_id, c.lower_while_talking))
            .collect()
    };
    // FR-17.24: on by default; AC-17.21: switched off for AFK.
    assert!(flags(&app).iter().all(|(_, lower)| *lower), "on by default");
    app.engine
        .channel_set_listen_lowering(app.server, afk, false)
        .expect("lowering off");
    assert!(flags(&app).contains(&(afk, false)) && flags(&app).contains(&(raid, true)));
    let [raid_normal, afk_normal, _] = app.tones([RAID_HZ, AFK_HZ, OWN_HZ]).await;
    assert!(raid_normal > HEARD && afk_normal > HEARD, "both heard");

    // Someone starts talking in the own channel; the engine reports it like to the UI.
    let own_bot = ToneBot::start(&dir, port, "Lobby", OWN_HZ).await;
    let own = app.session;
    wait_for(&mut app.events, "talking in the own channel", |e| match e {
        EngineEvent::TalkStateChanged {
            session,
            talking: true,
        } if *session != own => Some(()),
        _ => None,
    })
    .await;
    app.engine.listen_set_lowered_level(0.3);
    let [raid_low, afk_low, own_level] = app.tones([RAID_HZ, AFK_HZ, OWN_HZ]).await;
    assert!(
        near(raid_low, raid_normal * 0.3),
        "Raid at 30 %: {raid_low} of {raid_normal}"
    );
    assert!(near(afk_low, afk_normal), "AFK keeps its level: {afk_low}");
    assert!(
        own_level > HEARD,
        "the own channel is not lowered: {own_level}"
    );

    // AC-17.22: another level from the settings.
    app.engine.listen_set_lowered_level(0.6);
    let [raid_60, _, _] = app.tones([RAID_HZ, AFK_HZ, OWN_HZ]).await;
    assert!(near(raid_60, raid_normal * 0.6), "Raid at 60 %: {raid_60}");

    // FR-17.26: a share of the channel's own volume; 50 % is a gain of 0.125.
    app.set_volume(raid, 50);
    app.engine.listen_set_lowered_level(0.3);
    let [raid_both, _, _] = app.tones([RAID_HZ, AFK_HZ, OWN_HZ]).await;
    assert!(
        near(raid_both, raid_normal * 0.125 * 0.3),
        "50 % lowered to 30 %: {raid_both} of {raid_normal}"
    );
    assert_eq!(app.volume(raid), Some(50), "the stored volume is untouched");
    app.set_volume(raid, 100);

    // The talking stops; the level comes back.
    drop(own_bot);
    wait_for(&mut app.events, "silence in the own channel", |e| match e {
        EngineEvent::TalkStateChanged {
            session,
            talking: false,
        } if *session != own => Some(()),
        _ => None,
    })
    .await;
    app.engine.listen_set_lowered_level(1.0);
    let [raid_back, _, _] = app.tones([RAID_HZ, AFK_HZ, OWN_HZ]).await;
    assert!(near(raid_back, raid_normal), "Raid is back: {raid_back}");

    // FR-17.23: the choice outlives stopping to listen.
    app.engine
        .channel_unlisten(app.server, afk)
        .expect("unlisten");
    app.listen("AFK").await;
    assert!(
        flags(&app).contains(&(afk, false)),
        "the choice is remembered"
    );
    app.engine
        .channel_set_listen_lowering(app.server, afk, true)
        .expect("lowering on");
    for channel in [raid, afk] {
        app.engine
            .channel_unlisten(app.server, channel)
            .expect("unlisten");
    }
}
