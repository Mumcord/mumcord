//! Rolling connection statistics of Mumble 1.6 servers (`UserStats.rolling_stats`, issue #955)
//! against the local test servers: a 1.6 server sends them with its time window, a 1.5 server
//! does not. `testenv/up.sh v15` and `testenv/up.sh v16`, then:
//! `MUMCORD_LIVE=1 cargo test -p mumcord-engine --features test-backend --test live_rolling_stats -- --ignored --test-threads=1`
//! (`MUMCORD_PORT_BASE` selects another testenv instance, as in `testenv/env.sh`).
#![cfg(feature = "test-backend")]

mod common;

use std::path::Path;
use std::time::Duration;

use mumbot::voice::{BotVoice, Clip, PlayOptions};
use mumbot::{Bot, BotConfig, env};
use mumcord_engine::{
    Engine, EngineEvent, EventReceiver, PasswordChange, SecretStore, ServerFields, UserStatsView,
};

const WAIT: Duration = Duration::from_secs(20);
const SAMPLE_RATE: usize = 48_000;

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

fn live() -> bool {
    let live = std::env::var("MUMCORD_LIVE").is_ok_and(|v| v == "1");
    if !live {
        eprintln!("skipped: set MUMCORD_LIVE=1 and start the test servers");
    }
    live
}

/// The figures the server on `port` returns for a bot that talked for three seconds, asked by a
/// user in the same channel (packet counts are only sent for the own channel).
async fn stats_of_a_talking_bot(port: u16, tag: &str) -> UserStatsView {
    // SAFETY: set before any audio thread exists; tests run with --test-threads=1.
    unsafe { std::env::set_var("MUMCORD_AUDIO_BACKEND", "null") };
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("live_rolling_stats_{tag}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("work dir");
    let (engine, mut rx) = Engine::new(
        &dir.join("data"),
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    engine
        .identity_create("Rolling Tester".into(), None)
        .await
        .expect("identity");
    let password =
        env::testenv_var("SUPERUSER_PASSWORD").expect("SUPERUSER_PASSWORD in testenv/.env");
    let server = engine
        .server_add(ServerFields {
            label: format!("test {port} rolling stats"),
            address: env::HOST.into(),
            port,
            username: "SuperUser".into(),
            password: PasswordChange::Set(password),
        })
        .await
        .expect("server");
    engine.connect(server.id, None).expect("connect");
    wait_for(&mut rx, "sync", |e| match e {
        EngineEvent::CertTrustRequired {
            server_id,
            fingerprint,
            ..
        } => {
            engine
                .cert_trust_decide(*server_id, fingerprint, true)
                .expect("trust");
            None
        }
        EngineEvent::ServerSynced(_) => Some(()),
        _ => None,
    })
    .await;

    let name = format!("roll-{tag}-{:06x}", std::process::id() & 0xff_ffff);
    let bot = Bot::connect(BotConfig {
        data_dir: Some(dir.join("bot")),
        ..BotConfig::new(&name, port)
    })
    .await
    .expect("bot");
    let bot_session = bot.own_user().expect("bot user").session;
    let voice = BotVoice::start(&bot).await.expect("bot voice");
    let tone = Clip::from_samples(
        (0..SAMPLE_RATE)
            .map(|i| 0.2 * (i as f32 * 440.0 * std::f32::consts::TAU / SAMPLE_RATE as f32).sin())
            .collect(),
    );
    voice
        .play(
            &tone,
            PlayOptions {
                repeat: 3,
                ..PlayOptions::default()
            },
        )
        .await
        .expect("bot talks");

    engine
        .user_stats_watch(server.id, vec![bot_session])
        .expect("watch");
    let stats = wait_for(&mut rx, "user stats", |e| match e {
        EngineEvent::UserStatsChanged(s) if s.session == bot_session => Some(s.clone()),
        _ => None,
    })
    .await;

    engine
        .user_stats_watch(server.id, Vec::new())
        .expect("stop");
    drop(voice);
    drop(bot);
    engine.disconnect(server.id);
    stats
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v16 (MUMCORD_LIVE=1)"]
async fn a_1_6_server_sends_rolling_stats_with_its_window() {
    if !live() {
        return;
    }
    let stats = stats_of_a_talking_bot(common::v16(), "v16").await;
    eprintln!("1.6 server: {stats:?}");
    let rolling = stats.rolling.unwrap_or_else(|| panic!("{stats:?}"));
    // The window is a server setting; anything from a second to a day is a sane value.
    assert!((1..=86_400).contains(&rolling.window_secs), "{stats:?}");
    // The bot talked a moment ago, well within any window.
    let loss = rolling.loss_percent.unwrap_or_else(|| panic!("{stats:?}"));
    let late = rolling.late_percent.unwrap_or_else(|| panic!("{stats:?}"));
    assert!((0.0..=100.0).contains(&loss), "{stats:?}");
    assert!((0.0..=100.0).contains(&late), "{stats:?}");
    assert!(stats.loss_percent.is_some(), "{stats:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_1_5_server_sends_no_rolling_stats() {
    if !live() {
        return;
    }
    let stats = stats_of_a_talking_bot(common::v15(), "v15").await;
    eprintln!("1.5 server: {stats:?}");
    // The lifetime figures are there, so the answer was a full one for the own channel.
    assert!(stats.loss_percent.is_some(), "{stats:?}");
    assert_eq!(stats.rolling, None, "{stats:?}");
}
