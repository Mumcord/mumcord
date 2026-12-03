//! Server-defined menu entries (spec 24) against the local test server with the context-action
//! test script: `testenv/up.sh v15`, `testenv/ctxactions/up.sh`, then:
//! `MUMCORD_LIVE=1 cargo test -p mumcord-engine --features test-backend --test live_context_actions -- --ignored --test-threads=1`
//!
//! The script (testenv/ctxactions) announces "Show stats" (person), "Start trivia round"
//! (channel), "Show server rules" (server) and "Ping" (all three) to every user who connects and
//! records each click. Its control endpoint sits at the v15 port + 22 on loopback. A server
//! refuses entries without a known place itself (`InvalidCallbackException`), so that case is
//! only covered by the unit tests.
// FreeBSD: see the note on the mumbot dev-dependency in Cargo.toml.
#![cfg(all(feature = "test-backend", not(target_os = "freebsd")))]

mod common;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use mumbot::env;
use mumcord_engine::{
    ContextActionView, ContextTarget, Engine, EngineEvent, EventReceiver, PasswordChange,
    SecretStore, ServerFields, ServerId, TriggerOutcome,
};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(20);

fn live() -> bool {
    let on = std::env::var("MUMCORD_LIVE").is_ok_and(|v| v == "1");
    if !on {
        eprintln!(
            "skipped: set MUMCORD_LIVE=1, start testenv/up.sh v15 and testenv/ctxactions/up.sh"
        );
    }
    on
}

fn work_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("work dir");
    dir
}

/// One request to the script's control endpoint (plain HTTP on loopback).
fn control(method: &str, path: &str, body: Option<Value>) -> Value {
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let mut stream =
        TcpStream::connect(("127.0.0.1", common::v15() + 22)).expect("ctxactions control endpoint");
    write!(
        stream,
        "{method} {path} HTTP/1.0\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .expect("request");
    let mut response = String::new();
    stream.read_to_string(&mut response).expect("response");
    let (head, json) = response.split_once("\r\n\r\n").expect("http response");
    assert!(head.starts_with("HTTP/1.0 200"), "control {path}: {head}");
    serde_json::from_str(json).expect("json")
}

fn clicks() -> Vec<Value> {
    control("GET", "/clicks", None)
        .as_array()
        .cloned()
        .unwrap_or_default()
}

async fn engine(dir: &Path) -> (Engine, EventReceiver, ServerId) {
    // SAFETY: set before any audio thread exists; tests run with --test-threads=1.
    unsafe { std::env::set_var("MUMCORD_AUDIO_BACKEND", "null") };
    let (engine, rx) = Engine::new(
        &dir.join("data"),
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine");
    let name = format!("mc-ctx-{:06x}", std::process::id() & 0xff_ffff);
    engine
        .identity_create(name.clone(), None)
        .await
        .expect("identity");
    let server = engine
        .server_add(ServerFields {
            label: "v15".into(),
            address: env::HOST.into(),
            port: common::v15(),
            username: name,
            password: match env::testenv_var("SERVER_PASSWORD") {
                Some(p) => PasswordChange::Set(p),
                None => PasswordChange::Keep,
            },
        })
        .await
        .expect("server")
        .id;
    (engine, rx, server)
}

/// Connects and returns the own session once synced.
async fn connect(engine: &Engine, rx: &mut EventReceiver, server: ServerId) -> u32 {
    engine.connect(server, None).expect("connect");
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        match tokio::time::timeout_at(deadline, rx.recv()).await {
            Ok(Some(EngineEvent::CertTrustRequired { fingerprint, .. })) => engine
                .cert_trust_decide(server, &fingerprint, true)
                .expect("trust"),
            Ok(Some(EngineEvent::ServerSynced(s))) => return s.self_session,
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => panic!("no sync within {WAIT:?}"),
        }
    }
}

/// The next list of entries that satisfies `done`; also counts the updates seen on the way.
async fn wait_actions(
    rx: &mut EventReceiver,
    done: impl Fn(&[ContextActionView]) -> bool,
) -> (Vec<ContextActionView>, usize) {
    let deadline = tokio::time::Instant::now() + WAIT;
    let mut updates = 0;
    loop {
        match tokio::time::timeout_at(deadline, rx.recv()).await {
            Ok(Some(EngineEvent::ContextActionsChanged(actions))) => {
                updates += 1;
                if done(&actions) {
                    return (actions, updates);
                }
            }
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => panic!("the expected context actions did not arrive"),
        }
    }
}

/// The script's recorded clicks once there are `count` of them.
async fn wait_clicks(count: usize) -> Vec<Value> {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let recorded = clicks();
        if recorded.len() >= count || tokio::time::Instant::now() > deadline {
            return recorded;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn labels(actions: &[ContextActionView]) -> Vec<&str> {
    actions.iter().map(|a| a.label.as_str()).collect()
}

fn key_of(actions: &[ContextActionView], label: &str) -> u32 {
    actions
        .iter()
        .find(|a| a.label == label)
        .unwrap_or_else(|| panic!("no entry {label:?}"))
        .key
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testenv v15 with the ctxactions script and MUMCORD_LIVE=1"]
async fn entries_arrive_and_clicks_reach_the_script() {
    if !live() {
        return;
    }
    let dir = work_dir("engine-live-context-actions");
    let (engine, mut rx, server) = engine(&dir).await;
    control("POST", "/clicks/clear", None);
    let session = connect(&engine, &mut rx, server).await;

    // AC-24.1 – AC-24.3: the script's defaults, in its order, each with its places.
    let (actions, _) = wait_actions(&mut rx, |a| a.len() == 4).await;
    assert_eq!(
        labels(&actions),
        [
            "Show stats",
            "Start trivia round",
            "Show server rules",
            "Ping"
        ]
    );
    assert!(actions[0].user && !actions[0].channel && !actions[0].server);
    assert!(!actions[1].user && actions[1].channel && !actions[1].server);
    assert!(!actions[2].user && !actions[2].channel && actions[2].server);
    assert!(actions[3].user && actions[3].channel && actions[3].server);

    // AC-24.4, AC-24.6: a person click carries that session and no channel.
    let stats = key_of(&actions, "Show stats");
    let sent = engine.trigger_context_action(server, stats, ContextTarget::Person(session));
    assert_eq!(sent.expect("trigger"), TriggerOutcome::Sent);
    // AC-24.5: a channel click carries the channel and no session; a server click neither.
    let trivia = key_of(&actions, "Start trivia round");
    let rules = key_of(&actions, "Show server rules");
    for (key, target) in [
        (trivia, ContextTarget::Channel(0)),
        (rules, ContextTarget::Server),
    ] {
        let sent = engine.trigger_context_action(server, key, target);
        assert_eq!(sent.expect("trigger"), TriggerOutcome::Sent);
    }
    let recorded = wait_clicks(3).await;
    let summary: Vec<(String, i64, i64, i64)> = recorded
        .iter()
        .map(|c| {
            (
                c["action"].as_str().unwrap_or_default().to_owned(),
                c["userSession"].as_i64().unwrap_or(-2),
                c["session"].as_i64().unwrap_or(-2),
                c["channel"].as_i64().unwrap_or(-2),
            )
        })
        .collect();
    let own = i64::from(session);
    assert_eq!(
        summary,
        [
            ("showstats".to_owned(), own, own, -1),
            ("trivia".to_owned(), own, 0, 0),
            ("rules".to_owned(), own, 0, -1),
        ]
    );

    // A wrong place or a person who is not there sends nothing (FR-24.15).
    let gone = engine.trigger_context_action(server, stats, ContextTarget::Channel(0));
    assert_eq!(gone.expect("trigger"), TriggerOutcome::Gone);
    let gone = engine.trigger_context_action(server, stats, ContextTarget::Person(999_999));
    assert_eq!(gone.expect("trigger"), TriggerOutcome::Gone);

    // AC-24.13: at most 5 clicks in 10 seconds; the three above count.
    let ping = key_of(&actions, "Ping");
    let outcomes: Vec<TriggerOutcome> = (0..4)
        .map(|_| {
            engine
                .trigger_context_action(server, ping, ContextTarget::Server)
                .expect("trigger")
        })
        .collect();
    assert_eq!(
        outcomes,
        [
            TriggerOutcome::Sent,
            TriggerOutcome::Sent,
            TriggerOutcome::TooFast,
            TriggerOutcome::TooFast
        ]
    );
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(
        wait_clicks(5).await.len(),
        5,
        "exactly five clicks reached the script"
    );

    // AC-24.15: disconnecting drops every entry, and a click is not sent.
    engine.disconnect(server);
    let (actions, _) = wait_actions(&mut rx, <[ContextActionView]>::is_empty).await;
    assert!(actions.is_empty());
    let after = engine.trigger_context_action(server, ping, ContextTarget::Server);
    assert_eq!(after.expect("trigger"), TriggerOutcome::NotConnected);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testenv v15 with the ctxactions script and MUMCORD_LIVE=1"]
async fn untrusted_entries_are_cleaned_limited_and_paced() {
    if !live() {
        return;
    }
    let dir = work_dir("engine-live-context-actions-limits");
    let (engine, mut rx, server) = engine(&dir).await;
    let session = connect(&engine, &mut rx, server).await;
    wait_actions(&mut rx, |a| a.len() == 4).await;

    // AC-24.8: re-announcing replaces the entry and moves it to the end.
    let add = |entries: Value| {
        control(
            "POST",
            "/add",
            Some(json!({ "entries": entries, "session": session })),
        )
    };
    add(json!([{ "action": "showstats", "text": "Show statistics", "context": 4 }]));
    let (actions, _) = wait_actions(&mut rx, |a| {
        a.last().is_some_and(|l| l.label == "Show statistics")
    })
    .await;
    assert_eq!(
        labels(&actions),
        [
            "Start trivia round",
            "Show server rules",
            "Ping",
            "Show statistics"
        ]
    );

    // AC-24.7: removing takes the entry away.
    control("POST", "/remove", Some(json!({ "action": "showstats" })));
    let (actions, _) = wait_actions(&mut rx, |a| a.len() == 3).await;
    assert!(!labels(&actions).contains(&"Show statistics"));

    // AC-24.10: labels are cleaned plain text, cut at 100 characters.
    let html = r#"<b>Bold</b> <a href="https://example.org">link</a> <img src="http://127.0.0.1:9/x.png">"#;
    add(json!([
        { "action": "html", "text": html, "context": 4 },
        { "action": "breaks", "text": "line one\nline\ttwo", "context": 4 },
        { "action": "rtl", "text": "abc\u{202E}def", "context": 4 },
        { "action": "long", "text": "x".repeat(300), "context": 4 },
        { "action": "empty", "text": " \n ", "context": 4 },
    ]));
    let (actions, _) =
        wait_actions(&mut rx, |a| a.iter().any(|e| e.label.starts_with("xxx"))).await;
    let shown = labels(&actions);
    assert_eq!(
        &shown[3..],
        [
            html,
            "line one line two",
            "abcdef",
            format!("{}…", "x".repeat(100)).as_str()
        ]
    );

    // AC-24.11: at most 30 entries; removing one lets a new one in.
    let many: Vec<Value> = (0..40)
        .map(
            |n| json!({ "action": format!("many{n}"), "text": format!("Entry {n}"), "context": 4 }),
        )
        .collect();
    add(Value::Array(many));
    let (actions, _) = wait_actions(&mut rx, |a| a.len() == 30).await;
    assert_eq!(
        actions[29].label, "Entry 22",
        "7 existing entries plus the first 23 new ones"
    );
    control("POST", "/remove", Some(json!({ "action": "many0" })));
    add(json!([{ "action": "late", "text": "Late", "context": 4 }]));
    wait_actions(&mut rx, |a| a.last().is_some_and(|l| l.label == "Late")).await;

    // AC-24.12: a flood reaches the UI at most 4 times per second and ends in the right state.
    // One free place first, or the flood's entry would be ignored as the 31st.
    let started = tokio::time::Instant::now();
    control("POST", "/remove", Some(json!({ "action": "late" })));
    control(
        "POST",
        "/flood",
        Some(
            json!({ "action": "flood", "text": "Flood", "context": 4, "session": session, "count": 1000 }),
        ),
    );
    control("POST", "/remove", Some(json!({ "action": "many1" })));
    let (actions, updates) =
        wait_actions(&mut rx, |a| !a.iter().any(|e| e.label == "Entry 1")).await;
    let seconds = started.elapsed().as_secs_f64();
    assert!(!labels(&actions).contains(&"Flood"));
    assert_eq!(actions.len(), 28);
    let allowed = (seconds * 4.0).ceil() as usize + 1;
    assert!(
        updates <= allowed,
        "{updates} updates in {seconds:.1} s (at most {allowed})"
    );

    engine.disconnect(server);
    wait_actions(&mut rx, <[ContextActionView]>::is_empty).await;
}
