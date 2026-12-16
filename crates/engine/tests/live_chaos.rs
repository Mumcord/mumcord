//! Chaos scenarios (issue #910): the engine in an active voice call against the local 1.5 test
//! server, behind a netsim proxy that breaks the network in a scripted way. Each scenario checks
//! that the client recovers within a set time: connected, back in its channel, and voice flowing
//! in both directions again.
//!
//! `testenv/up.sh v15`, then `scripts/chaos.sh` (or by hand:
//! `MUMCORD_LIVE=1 cargo test -p mumcord-engine --features test-backend --test live_chaos -- --ignored --test-threads=1`).
//!
//! Every scenario starts its own netsim on free ports, so nothing else on the machine is touched.
//! The bot connects to the server directly; only the engine's path is impaired.
#![cfg(feature = "test-backend")]

mod common;

use std::collections::HashSet;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mumbot::voice::{BotVoice, Clip, PlayOptions};
use mumbot::{Bot, BotConfig, UserCheck, env};
use mumcord_engine::{
    ConnState, Engine, EngineEvent, EventReceiver, PasswordChange, SecretStore, ServerFields,
    ServerId,
};
use netsim::Netsim;

/// Longest wait for a single step while the network is healthy.
const WAIT: Duration = Duration::from_secs(20);
/// Time the client has after the network is healthy again to be back to a working call.
const RECOVERY: Duration = Duration::from_secs(30);
/// How long the 30 % loss lasts.
const LOSS_WINDOW: Duration = Duration::from_secs(15);
/// Added one-way UDP delay of each latency spike, in the order they hit.
const SPIKES_MS: [u32; 5] = [100, 300, 500, 150, 400];
/// The outage lasts until this reconnect attempt has been scheduled: a few failed attempts
/// against a dead server, independent of how fast the machine is.
const OUTAGE_ATTEMPTS: u32 = 3;
const CHANNEL: &str = "Raid";
/// Peak level at which the bot counts the engine's microphone as heard.
const HEARD_DB: f32 = -40.0;

fn live() -> bool {
    let on = std::env::var("MUMCORD_LIVE").is_ok_and(|v| v == "1");
    if !on {
        eprintln!("skipped: set MUMCORD_LIVE=1 and start testenv/up.sh v15");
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

fn speech() -> Clip {
    Clip::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testenv/audio/speech.wav"))
        .expect("speech clip")
}

/// The engine's event stream, with the state the scenarios ask about kept up to date: who is
/// talking and whether the connection was lost at any point.
struct Events {
    rx: EventReceiver,
    talking: HashSet<u32>,
    lost: u32,
}

impl Events {
    async fn next(&mut self, what: &str, deadline: tokio::time::Instant) -> EngineEvent {
        let event = tokio::time::timeout_at(deadline, self.rx.recv())
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for {what}"))
            .expect("event stream open");
        match &event {
            EngineEvent::StateChanged(state) => {
                eprintln!("state: {state:?}");
                if matches!(
                    state,
                    ConnState::Reconnecting { .. } | ConnState::Disconnected { .. }
                ) {
                    self.lost += 1;
                }
            }
            // A new session starts with nobody talking; no "stopped" event follows for the old one.
            EngineEvent::ServerSynced(_) => self.talking.clear(),
            EngineEvent::TalkStateChanged { session, talking } => {
                if *talking {
                    self.talking.insert(*session);
                } else {
                    self.talking.remove(session);
                }
            }
            _ => {}
        }
        event
    }

    /// Waits for the first event matching `pick` before `deadline`, skipping others.
    async fn until<T>(
        &mut self,
        what: &str,
        deadline: tokio::time::Instant,
        mut pick: impl FnMut(&EngineEvent) -> Option<T>,
    ) -> T {
        loop {
            let event = self.next(what, deadline).await;
            if let Some(found) = pick(&event) {
                return found;
            }
        }
    }

    /// Takes in every event until `deadline` and fails if the connection is lost on the way.
    async fn stay_connected(&mut self, deadline: tokio::time::Instant) {
        loop {
            match tokio::time::timeout_at(deadline, self.rx.recv()).await {
                Err(_) => return,
                Ok(None) => panic!("event stream closed"),
                Ok(Some(EngineEvent::StateChanged(state))) => {
                    panic!("connection lost under chaos: {state:?}")
                }
                Ok(Some(EngineEvent::TalkStateChanged { session, talking })) => {
                    if talking {
                        self.talking.insert(session);
                    } else {
                        self.talking.remove(&session);
                    }
                }
                Ok(Some(_)) => {}
            }
        }
    }
}

/// The engine in a voice call with a bot in the same channel, behind its own netsim.
struct Call {
    engine: Engine,
    events: Events,
    netsim: Netsim,
    server: ServerId,
    channel: u32,
    session: u32,
    name: String,
    bot: Bot,
    voice: BotVoice,
    bot_session: u32,
    speech: Clip,
}

impl Call {
    async fn start(scenario: &str) -> Self {
        let dir = work_dir(&format!("engine-chaos-{scenario}"));
        let name = unique(&format!("mc-chaos-{scenario}"));
        let bot_name = unique("mc-chaos-ear");

        // Microphone: speech for several minutes, longer than any scenario takes.
        let speech = speech();
        let (input, output) = (dir.join("in.wav"), dir.join("out.wav"));
        Clip::from_samples(speech.samples.repeat(60))
            .save(&input)
            .expect("save input");
        // SAFETY: set before this test's engine starts its audio threads; the tests run one at a
        // time (--test-threads=1), so no other thread reads the environment meanwhile.
        unsafe {
            std::env::set_var(
                "MUMCORD_AUDIO_BACKEND",
                format!("file:{}:{}", input.display(), output.display()),
            );
        }

        let any: SocketAddr = "127.0.0.1:0".parse().expect("addr");
        let target: SocketAddr = format!("127.0.0.1:{}", common::v15())
            .parse()
            .expect("addr");
        let netsim = netsim::start(any, target, any).await.expect("netsim");

        let (engine, rx) = Engine::new(
            &dir.join("data"),
            SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        let mut events = Events {
            rx,
            talking: HashSet::new(),
            lost: 0,
        };
        engine
            .identity_create(name.clone(), None)
            .await
            .expect("identity");
        let server = engine
            .server_add(ServerFields {
                label: "v15 via netsim (chaos)".into(),
                address: "127.0.0.1".into(),
                port: netsim.proxy_addr.port(),
                username: name.clone(),
                password: match env::testenv_var("SERVER_PASSWORD") {
                    Some(p) => PasswordChange::Set(p),
                    None => PasswordChange::Keep,
                },
            })
            .await
            .expect("server")
            .id;

        let bot = Bot::connect(BotConfig {
            data_dir: Some(dir.join("bot")),
            ..BotConfig::new(&bot_name, common::v15())
        })
        .await
        .expect("bot");
        bot.join(CHANNEL).await.expect("bot joins the channel");
        let voice = BotVoice::start(&bot).await.expect("bot voice");
        let bot_session = voice.session_of(&bot_name).expect("bot session");

        engine.connect(server, None).expect("connect");
        let deadline = tokio::time::Instant::now() + WAIT;
        let snapshot = loop {
            let found = events
                .until("ServerSynced or CertTrustRequired", deadline, |e| match e {
                    EngineEvent::ServerSynced(s) => Some(Ok((**s).clone())),
                    EngineEvent::CertTrustRequired { fingerprint, .. } => {
                        Some(Err(fingerprint.clone()))
                    }
                    _ => None,
                })
                .await;
            match found {
                Ok(snapshot) => break snapshot,
                Err(fingerprint) => engine
                    .cert_trust_decide(server, &fingerprint, true)
                    .expect("trust"),
            }
        };
        let channel = snapshot
            .channels
            .iter()
            .find(|c| c.name == CHANNEL)
            .unwrap_or_else(|| panic!("{CHANNEL} channel"))
            .id;
        let session = snapshot.self_session;
        engine.join_channel(server, channel).expect("join");

        let mut call = Self {
            engine,
            events,
            netsim,
            server,
            channel,
            session,
            name,
            bot,
            voice,
            bot_session,
            speech,
        };
        call.in_channel_and_unmuted(tokio::time::Instant::now() + WAIT)
            .await;
        call.voice_both_ways(tokio::time::Instant::now() + WAIT)
            .await;
        call.events.lost = 0;
        call
    }

    async fn netsim(&self, command: &str) {
        let reply = netsim::send_command(self.netsim.control_addr, command)
            .await
            .expect("netsim control");
        assert!(reply.starts_with("ok"), "netsim {command}: {reply}");
        eprintln!("netsim {command}: {reply}");
    }

    /// The own user is in the call's channel with voice on, seen by the engine and the server.
    async fn in_channel_and_unmuted(&mut self, deadline: tokio::time::Instant) {
        let (session, channel) = (self.session, self.channel);
        let already = self.engine.snapshot().is_some_and(|s| {
            s.users
                .iter()
                .any(|u| u.session == session && u.channel_id == channel)
        });
        if !already {
            self.events
                .until("own user in the channel", deadline, |e| match e {
                    EngineEvent::UserUpserted(u)
                        if u.session == session && u.channel_id == channel =>
                    {
                        Some(())
                    }
                    _ => None,
                })
                .await;
        }
        let check = UserCheck {
            in_channel: Some(CHANNEL.into()),
            muted: Some(false),
            ..UserCheck::default()
        };
        tokio::time::timeout_at(deadline, self.bot.wait_user(&self.name, &check))
            .await
            .expect("timed out waiting for the server to show us in the channel, unmuted")
            .expect("in the channel with voice on");
    }

    /// Voice packets get through both ways: the bot hears the engine's microphone, and the
    /// engine receives the bot's voice (its talking indicator turns on).
    async fn voice_both_ways(&mut self, deadline: tokio::time::Instant) {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        let hit = self
            .voice
            .wait_audio(Some(&self.name), HEARD_DB, Instant::now(), left)
            .await
            .expect("the bot hears the engine");
        eprintln!(
            "bot heard us at {:.1} dB after {:?}",
            hit.level_db, hit.latency
        );

        // The bot only talks here; wait until the engine has seen its last turn end, so the
        // next "talking" really comes from this turn.
        let bot = self.bot_session;
        if self.events.talking.contains(&bot) {
            self.events
                .until("the bot's last turn to end", deadline, |e| match e {
                    EngineEvent::TalkStateChanged { session, talking } if *session == bot => {
                        (!*talking).then_some(())
                    }
                    _ => None,
                })
                .await;
        }
        let play = self.voice.play(
            &self.speech,
            PlayOptions {
                max_duration: Some(Duration::from_secs(2)),
                ..PlayOptions::default()
            },
        );
        let heard = self.events.until("the bot talking", deadline, |e| match e {
            EngineEvent::TalkStateChanged { session, talking } if *session == bot => {
                talking.then_some(())
            }
            _ => None,
        });
        let (played, ()) = tokio::join!(play, heard);
        played.expect("bot plays");
    }

    /// After the network is healthy again: back to a working call within [`RECOVERY`].
    async fn recovered(&mut self, reconnected: bool) {
        let started = tokio::time::Instant::now();
        let deadline = started + RECOVERY;
        if reconnected {
            let snapshot = self
                .events
                .until("ServerSynced after the outage", deadline, |e| match e {
                    EngineEvent::ServerSynced(s) => Some((**s).clone()),
                    EngineEvent::CertTrustRequired { .. } => {
                        panic!("unexpected certificate question")
                    }
                    _ => None,
                })
                .await;
            self.session = snapshot.self_session;
        }
        assert!(
            matches!(self.engine.connection_state(), ConnState::Connected { .. }),
            "connected"
        );
        self.in_channel_and_unmuted(deadline).await;
        self.voice_both_ways(deadline).await;
        eprintln!("recovered in {:?}", started.elapsed());
    }

    /// The connection was never lost, and the server still has the same session for us.
    fn never_disconnected(&self) {
        assert_eq!(self.events.lost, 0, "connection lost under chaos");
        assert_eq!(
            self.engine.snapshot().map(|s| s.self_session),
            Some(self.session),
            "same session as before the chaos"
        );
    }

    async fn finish(mut self) {
        self.engine.disconnect(self.server);
        self.events
            .until(
                "Disconnected",
                tokio::time::Instant::now() + WAIT,
                |e| match e {
                    EngineEvent::StateChanged(ConnState::Disconnected { error: None }) => Some(()),
                    _ => None,
                },
            )
            .await;
    }
}

/// The server drops mid-call and comes back: the client reconnects on its own, rejoins its
/// channel, and voice flows again both ways.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn server_drops_and_comes_back_during_voice() {
    if !live() {
        return;
    }
    let mut call = Call::start("drop").await;

    call.netsim("down on").await;
    // The outage lasts while the client keeps trying against a dead server.
    call.events
        .until(
            "reconnect attempts during the outage",
            tokio::time::Instant::now() + WAIT + WAIT,
            |e| match e {
                EngineEvent::StateChanged(ConnState::Reconnecting { attempt, .. })
                    if *attempt >= OUTAGE_ATTEMPTS =>
                {
                    Some(())
                }
                EngineEvent::StateChanged(ConnState::Disconnected { error }) => {
                    panic!("gave up during the outage: {error:?}")
                }
                _ => None,
            },
        )
        .await;
    call.netsim("down off").await;

    call.recovered(true).await;
    call.finish().await;
}

/// 30 % packet loss both ways during the call: the connection stays up, and voice works
/// normally once the loss stops.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn packet_loss_of_30_percent_during_voice() {
    if !live() {
        return;
    }
    let mut call = Call::start("loss").await;

    call.netsim("loss both 30").await;
    call.events
        .stay_connected(tokio::time::Instant::now() + LOSS_WINDOW)
        .await;
    call.netsim("reset").await;

    call.recovered(false).await;
    call.never_disconnected();
    call.finish().await;
}

/// Latency spikes of 100 to 500 ms: no disconnect, no stuck state, voice keeps flowing during
/// every spike and afterwards.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn latency_spikes_during_voice() {
    if !live() {
        return;
    }
    let mut call = Call::start("latency").await;

    for ms in SPIKES_MS {
        call.netsim(&format!("latency {ms}")).await;
        call.voice_both_ways(tokio::time::Instant::now() + WAIT)
            .await;
    }
    call.netsim("reset").await;

    call.recovered(false).await;
    call.never_disconnected();
    call.finish().await;
}
