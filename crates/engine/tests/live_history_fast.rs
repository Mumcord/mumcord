//! History sync over the fast link between two Mumcord engines (spec 16 phase B: AC-16.6 to
//! AC-16.9) against the local test server: over a direct connection, through the
//! relay (a local mumpeer; the test plays the relay bot as `live_relay` does), and on the slow
//! path when the connection setting allows no link or the link does not come up. Phase C: a
//! holder set up like a history bot with an open port (fixed port and address, answering
//! without dialling) is reached directly in every mode that allows a direct link.
//! `testenv/up.sh v15`, then:
//! `MUMCORD_LIVE=1 cargo test -p mumcord-engine --features test-backend --test live_history_fast -- --ignored --test-threads=1`
//! The relay test also needs `MUMPEER_BIN=/path/to/mumpeer` and is skipped without it.
#![cfg(feature = "test-backend")]

mod common;

use std::collections::HashSet;
use std::io::Cursor;
use std::net::{TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use image::{ImageFormat, Rgb, RgbImage};
use mumbot::protocol::{Event, PluginData, proto};
use mumbot::{Bot, BotConfig, UserCheck, env};
use mumcord_engine::inspector::TapDirection;
use mumcord_engine::p2p::P2pConfig;
use mumcord_engine::peer::{RelayStatus, RelayUse};
use mumcord_engine::store::{Consent, P2pMode};
use mumcord_engine::{
    ChatMessageView, Engine, EngineEvent, EventReceiver, HistorySyncEnd, PasswordChange,
    SecretStore, ServerFields, ServerId, Snapshot,
};
use mumcord_p2p::{
    ConnectionPath, PEER_DATA_ID, PeerMessage, RelayAnnouncement, RelayState, RelayToken,
    RelayTransport, RequestId,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;

const WAIT: Duration = Duration::from_secs(40);
const HISTORY: &str = "mumcord.history";
const IMAGE: &str = "mumcord.image";
const FEATURE_V2: &str = "hist2";
/// Text messages A holds: three pages of 500.
const MESSAGES: i64 = 1200;
/// Pictures among A's newest messages.
const PICTURES: u32 = 20;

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

/// One page of a history sync as the user sees it.
struct Page {
    messages: Vec<ChatMessageView>,
    end: HistorySyncEnd,
    /// The holder was named with the fast link at some point.
    fast: bool,
    /// The holder was named with the slow path at some point.
    slow: bool,
    /// From naming the holder (discovery is over) to the end of the page.
    transfer: Duration,
}

/// Collects a page of `channel` until its sync ends; `seen` holds the message ids of the
/// pages before, whose pictures may still be arriving. The consent question fails the test:
/// nothing here is allowed to ask it.
async fn wait_page(rx: &mut EventReceiver, channel: u32, seen: &mut HashSet<String>) -> Page {
    let mut started = None;
    let mut page = Page {
        messages: Vec::new(),
        end: HistorySyncEnd::Failed,
        fast: false,
        slow: false,
        transfer: Duration::ZERO,
    };
    wait_for(rx, "the end of a history page", |e| match e {
        EngineEvent::HistorySynced {
            channel_id,
            messages,
        } if *channel_id == channel => {
            // A restored picture arrives as its message again.
            for m in messages {
                if seen.insert(m.id.clone()) {
                    page.messages.push(m.clone());
                }
            }
            None
        }
        EngineEvent::HistorySyncStatus {
            channel_id,
            running: true,
            holder: Some(_),
            fast,
            ..
        } if *channel_id == channel => {
            page.fast |= *fast;
            page.slow |= !*fast;
            started.get_or_insert_with(tokio::time::Instant::now);
            None
        }
        EngineEvent::HistorySyncStatus {
            channel_id,
            end: Some(end),
            ..
        } if *channel_id == channel => {
            page.end = end.clone();
            Some(())
        }
        EngineEvent::DirectConsentRequired => {
            panic!("a history sync asked for direct connections")
        }
        _ => None,
    })
    .await;
    page.transfer = started.map_or(Duration::ZERO, |at| at.elapsed());
    page
}

struct Side {
    engine: Engine,
    rx: EventReceiver,
    name: String,
    dir: PathBuf,
}

impl Side {
    /// An engine with this connection setting and consent that may connect over loopback.
    async fn start(dir: &Path, prefix: &str, mode: P2pMode, consent: Consent) -> Self {
        let name = unique(prefix);
        let dir = dir.join(&name);
        let (engine, rx) = Engine::new(
            &dir,
            SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        engine
            .identity_create(name.clone(), None)
            .await
            .expect("identity");
        let mut settings = engine.settings().expect("settings");
        settings.p2p_mode = mode;
        settings.allow_direct_connections = consent;
        engine.update_settings(settings).await.expect("settings");
        engine.p2p_set_config(P2pConfig {
            connect_timeout: Duration::from_secs(10),
            port_mapping: false,
            allow_loopback: true,
            ..P2pConfig::default()
        });
        Self {
            engine,
            rx,
            name,
            dir,
        }
    }

    /// Connects, trusting the server certificate on first use.
    async fn connect(&mut self) -> Snapshot {
        let server = self
            .engine
            .server_add(ServerFields {
                label: "test".into(),
                address: "127.0.0.1".into(),
                port: common::v15(),
                username: self.name.clone(),
                password: match env::testenv_var("SERVER_PASSWORD") {
                    Some(p) => PasswordChange::Set(p),
                    None => PasswordChange::Keep,
                },
            })
            .await
            .expect("server");
        self.engine.connect(server.id, None).expect("connect");
        loop {
            let event = wait_for(&mut self.rx, "sync", |e| match e {
                EngineEvent::CertTrustRequired { .. } | EngineEvent::ServerSynced(_) => {
                    Some(e.clone())
                }
                _ => None,
            })
            .await;
            match event {
                EngineEvent::CertTrustRequired {
                    server_id,
                    fingerprint,
                    ..
                } => self
                    .engine
                    .cert_trust_decide(server_id, &fingerprint, true)
                    .expect("trust"),
                EngineEvent::ServerSynced(s) => return *s,
                _ => unreachable!(),
            }
        }
    }

    fn server(&self) -> ServerId {
        self.engine
            .connections()
            .first()
            .and_then(mumcord_engine::ConnState::server_id)
            .unwrap_or(0)
    }

    /// The session of `other` once this engine knows that it speaks history sync v2.
    async fn fast_peer(&self, other: &str) -> u32 {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let found = self
                .engine
                .snapshot_of(self.server())
                .and_then(|s| s.users.into_iter().find(|u| u.name == other))
                .map(|u| u.session)
                .filter(|s| {
                    [FEATURE_V2, mumcord_engine::p2p::FEATURE]
                        .iter()
                        .all(|f| self.engine.mumcord_user_has_feature(self.server(), *s, f))
                });
            if let Some(session) = found {
                return session;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "{other} never announced {FEATURE_V2}"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Bodies of the channel `room` as stored, oldest first (read through a second store
    /// handle: the engine's own history call returns one screen of messages at a time).
    fn stored(&self, room: &str) -> Vec<String> {
        let store = mumcord_store::Store::open(&self.dir).expect("store");
        store
            .messages(
                self.server(),
                &mumcord_store::Conversation::Channel(room.to_owned()),
                5000,
            )
            .expect("history")
            .into_iter()
            .map(|m| m.body)
            .collect()
    }

    /// History and full-image packets this engine sent through the server, as
    /// (`part` and `hashes` packets of the slow transfer, image packets).
    fn slow_packets(&self) -> (usize, usize) {
        let packets = self.engine.poll_packet_capture(None).packets;
        let sent = |kind: &str| {
            packets
                .iter()
                .filter(|p| p.direction == TapDirection::Sent && p.kind == kind)
                .collect::<Vec<_>>()
        };
        let transfer = sent(HISTORY)
            .iter()
            .filter(|p| {
                let raw: Vec<u8> = (0..p.raw_hex.len() / 2)
                    .filter_map(|i| u8::from_str_radix(&p.raw_hex[i * 2..i * 2 + 2], 16).ok())
                    .collect();
                let header = raw.split(|&b| b == b'\n').next().unwrap_or(&[]);
                let header = String::from_utf8_lossy(header);
                header.contains("\"t\":\"part\"") || header.contains("\"t\":\"hashes\"")
            })
            .count();
        (transfer, sent(IMAGE).len())
    }
}

fn in_channel(name: &str) -> UserCheck {
    UserCheck {
        in_channel: Some(name.into()),
        ..UserCheck::default()
    }
}

/// A temporary channel, kept alive by the returned SuperUser bot.
async fn temp_room() -> (Bot, String) {
    let room = unique("mc-hfroom");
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
    (admin, room)
}

/// A noisy 36×36 PNG of about 4 KiB.
fn picture(seed: u32) -> Vec<u8> {
    let mut state = seed | 1;
    let image = RgbImage::from_fn(36, 36, |_, _| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let [r, g, b, _] = state.to_le_bytes();
        Rgb([r, g, b])
    });
    let mut out = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .expect("png");
    out
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(TABLE[(n >> (18 - 6 * i)) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A connects and joins `room`; its history gets [`MESSAGES`] back-dated text messages of the
/// last hours, [`PICTURES`] of the newest with an inline picture (test data written through a
/// second store handle, as `live_history_sync` does). Returns the channel id and the bodies,
/// oldest first.
async fn holder_with_history(a: &mut Side, room: &str) -> (u32, Vec<String>) {
    let snapshot = a.connect().await;
    let channel = snapshot
        .channels
        .iter()
        .find(|c| c.name == room)
        .unwrap_or_else(|| panic!("channel {room}"))
        .id;
    a.engine
        .join_channel(a.server(), channel)
        .expect("A joins the room");
    let own = a
        .engine
        .snapshot_of(a.server())
        .expect("snapshot")
        .self_session;
    let deadline = tokio::time::Instant::now() + WAIT;
    while !a.engine.snapshot_of(a.server()).is_some_and(|s| {
        s.users
            .iter()
            .any(|u| u.session == own && u.channel_id == channel)
    }) {
        assert!(tokio::time::Instant::now() < deadline, "A never joined");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_millis(),
    )
    .expect("time");
    let mut bodies = Vec::new();
    {
        let store = mumcord_store::Store::open(&a.dir).expect("A's store");
        let conversation = mumcord_store::Conversation::Channel(room.to_owned());
        for i in 0..MESSAGES {
            let from_newest = MESSAGES - 1 - i;
            let body = match u32::try_from(from_newest) {
                Ok(n) if n < PICTURES => format!(
                    "picture {i}<br /><img src=\"data:image/png;base64,{}\" />",
                    base64(&picture(n + 1))
                ),
                _ => format!("message {i}"),
            };
            // As the engine stores a received message, so both sides hold the same text.
            let body = mumcord_engine::chat::sanitize_message_html(&body);
            store
                .append_message(
                    a.server(),
                    &mumcord_store::NewChatMessage {
                        conversation: conversation.clone(),
                        sender_name: "someone".into(),
                        sender_cert_hash: None,
                        // One per 5 s, the newest a minute ago.
                        sent_at: now - 60_000 - from_newest * 5000,
                        body: body.clone(),
                    },
                )
                .expect("back-dated message");
            bodies.push(body);
        }
        store.flush_pending().expect("written");
    }
    a.engine.set_packet_capture(true);
    a.engine.clear_packet_capture();
    // "Before B started receiving the channel" is measured in whole seconds on some paths.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    (channel, bodies)
}

/// B joins `channel` and loads everything A holds, page by page.
async fn load_everything(b: &mut Side, channel: u32) -> Vec<Page> {
    b.engine
        .join_channel(b.server(), channel)
        .expect("B joins the room");
    let mut seen = HashSet::new();
    let mut pages = vec![wait_page(&mut b.rx, channel, &mut seen).await];
    while pages.last().is_some_and(|p| p.end == HistorySyncEnd::More) {
        b.engine
            .history_sync_request(b.server(), channel, None)
            .expect("load earlier");
        pages.push(wait_page(&mut b.rx, channel, &mut seen).await);
        assert!(pages.len() <= 6, "paging does not end");
    }
    pages
}

/// Waits until every picture B synced is back in its message.
async fn pictures_restored(b: &Side, room: &str, expected: &[String]) {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let stored = b.stored(room);
        if stored == expected {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "B's history differs from A's: {} of {} messages, {} still without their picture",
            stored.len(),
            expected.len(),
            stored
                .iter()
                .filter(|b| b.contains("data-mumcord-image"))
                .count()
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

fn audio_off() {
    // SAFETY: set before any audio thread exists; tests run with --test-threads=1.
    unsafe { std::env::set_var("MUMCORD_AUDIO_BACKEND", "null") };
}

/// AC-16.6: `direct_only` with consent on both sides. 1 200 messages with 20 pictures arrive
/// over the direct link, each page within 2 s, and nothing of it travels through the server.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn history_and_its_pictures_arrive_over_a_direct_link() {
    if !live() {
        return;
    }
    audio_off();
    let dir = work_dir("engine-live-history-fast-direct");
    let mut a = Side::start(&dir, "mc-hfa", P2pMode::DirectOnly, Consent::Yes).await;
    let mut b = Side::start(&dir, "mc-hfb", P2pMode::DirectOnly, Consent::Yes).await;
    let (_admin, room) = temp_room().await;
    let (channel, bodies) = holder_with_history(&mut a, &room).await;

    b.connect().await;
    let a_session = b.fast_peer(&a.name).await;
    let pages = load_everything(&mut b, channel).await;
    let counts: Vec<usize> = pages.iter().map(|p| p.messages.len()).collect();
    assert_eq!(
        counts.iter().sum::<usize>(),
        bodies.len(),
        "pages {counts:?}"
    );
    assert_eq!(counts[0], 500, "one page is 500 messages");
    assert_eq!(
        pages.last().map(|p| p.end.clone()),
        Some(HistorySyncEnd::Exhausted)
    );
    for (i, page) in pages.iter().enumerate() {
        assert!(page.fast && !page.slow, "page {i} came over the fast link");
        // The first page includes the connection setup.
        if i > 0 {
            assert!(
                page.transfer < Duration::from_secs(2),
                "page {i} took {:?}",
                page.transfer
            );
        }
        assert!(
            page.messages
                .iter()
                .all(|m| m.synced_from.as_deref() == Some(a.name.as_str())),
            "marked as from A's history"
        );
    }
    eprintln!(
        "AC-16.6: pages {counts:?}, transfer {:?}",
        pages.iter().map(|p| p.transfer).collect::<Vec<_>>()
    );
    pictures_restored(&b, &room, &bodies).await;

    let link = b
        .engine
        .p2p_link(b.server(), a_session)
        .expect("P2P link open");
    assert_eq!(link.path, ConnectionPath::Direct);
    let (transfer, images) = a.slow_packets();
    assert_eq!(transfer, 0, "no history transfer through the server");
    assert_eq!(images, 0, "no picture through the server");

    a.engine.disconnect(a.server());
    b.engine.disconnect(b.server());
}

/// AC-16.8: with `off`, and with `relay_only` where no relay exists, history arrives over
/// plugin data as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn without_an_allowed_link_history_arrives_over_plugin_data() {
    if !live() {
        return;
    }
    audio_off();
    for (i, (a_mode, b_mode)) in [
        (P2pMode::DirectRelay, P2pMode::Off),
        (P2pMode::RelayOnly, P2pMode::RelayOnly),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = work_dir(&format!("engine-live-history-fast-slow{i}"));
        let mut a = Side::start(&dir, "mc-hsa", a_mode, Consent::Yes).await;
        let mut b = Side::start(&dir, "mc-hsb", b_mode, Consent::Yes).await;
        let (_admin, room) = temp_room().await;
        let (channel, bodies) = holder_with_history(&mut a, &room).await;

        b.connect().await;
        let a_session = b.fast_peer(&a.name).await;
        b.engine
            .join_channel(b.server(), channel)
            .expect("B joins the room");
        let started = tokio::time::Instant::now();
        let page = wait_page(&mut b.rx, channel, &mut HashSet::new()).await;
        assert_eq!(page.messages.len(), 500, "{b_mode:?}");
        assert!(page.slow, "{b_mode:?}: the slow path was named");
        let newest: Vec<&str> = page.messages.iter().map(|m| m.body.as_str()).collect();
        let text = |body: &&str| !body.contains("picture");
        assert_eq!(
            newest.iter().copied().filter(text).collect::<Vec<_>>(),
            bodies[bodies.len() - 500..]
                .iter()
                .map(String::as_str)
                .filter(text)
                .collect::<Vec<_>>(),
            "{b_mode:?}: the newest page, in order"
        );
        assert!(
            b.engine.p2p_link(b.server(), a_session).is_none(),
            "{b_mode:?}: no connection was made"
        );
        let (transfer, _) = a.slow_packets();
        assert!(transfer > 0, "{b_mode:?}: sent as plugin data");
        eprintln!(
            "AC-16.8 {b_mode:?}: first page after {:?}",
            started.elapsed()
        );
        a.engine.disconnect(a.server());
        b.engine.disconnect(b.server());
    }
}

/// AC-16.9, second half: the holder said "no" to direct connections and there is no relay.
/// The requester's attempt is declined, the page runs on the slow path right away and
/// completes. (The 5 s wait for a link that never answers is covered by the unit tests of
/// `history_sync::link`.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_declined_link_falls_back_to_plugin_data() {
    if !live() {
        return;
    }
    audio_off();
    let dir = work_dir("engine-live-history-fast-declined");
    let mut a = Side::start(&dir, "mc-hba", P2pMode::DirectOnly, Consent::No).await;
    let mut b = Side::start(&dir, "mc-hbb", P2pMode::DirectOnly, Consent::Yes).await;
    let (_admin, room) = temp_room().await;
    let (channel, _bodies) = holder_with_history(&mut a, &room).await;

    b.connect().await;
    let a_session = b.fast_peer(&a.name).await;
    b.engine
        .join_channel(b.server(), channel)
        .expect("B joins the room");
    let started = tokio::time::Instant::now();
    wait_for(&mut b.rx, "the slow path being named", |e| match e {
        EngineEvent::HistorySyncStatus {
            channel_id,
            running: true,
            holder: Some(_),
            fast: false,
            ..
        } if *channel_id == channel => Some(()),
        EngineEvent::HistorySyncStatus {
            channel_id,
            end: Some(end),
            ..
        } if *channel_id == channel => panic!("ended early with {end:?}"),
        _ => None,
    })
    .await;
    // Discovery (1.5 s) and at most the wait for the link (5 s).
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "slow path started after {:?}",
        started.elapsed()
    );
    eprintln!("AC-16.9: slow path after {:?}", started.elapsed());
    let page = wait_page(&mut b.rx, channel, &mut HashSet::new()).await;
    assert_eq!(page.end, HistorySyncEnd::More);
    assert_eq!(b.stored(&room).len(), 500);
    assert!(b.engine.p2p_link(b.server(), a_session).is_none());
    let (transfer, _) = a.slow_packets();
    assert!(transfer > 0, "sent as plugin data");
    a.engine.disconnect(a.server());
    b.engine.disconnect(b.server());
}

/// Two consecutive UDP ports that were free a moment ago, for a holder's port range.
fn free_udp_ports() -> std::ops::RangeInclusive<u16> {
    for _ in 0..200 {
        let first = free_udp_port();
        let Some(second) = first.checked_add(1) else {
            continue;
        };
        let free = [first, second].iter().all(|&port| {
            UdpSocket::bind(("0.0.0.0", port)).is_ok() && UdpSocket::bind(("::", port)).is_ok()
        });
        if free {
            return first..=second;
        }
    }
    panic!("no two free consecutive UDP ports");
}

/// Spec 16 phase C, AC-16.14 without the relay: A is set up the way a history bot with an open
/// port is (MB-5): its sockets come from a fixed port range, it announces only the operator's
/// address and it never dials, it only accepts. B follows its connection setting: every mode
/// that allows a direct link reaches A at that address in the background sync, without the
/// consent question; `relay_only` without a relay stays on the slow path.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn an_answer_only_holder_on_a_fixed_port_is_reached_per_mode() {
    if !live() {
        return;
    }
    audio_off();
    for (i, (mode, consent, direct)) in [
        (P2pMode::DirectRelay, Consent::Yes, true),
        // Without a relay "relay first" goes direct and never asks (FR-4.4, FR-16.8).
        (P2pMode::RelayFirst, Consent::Unset, true),
        (P2pMode::DirectOnly, Consent::Yes, true),
        (P2pMode::RelayOnly, Consent::Yes, false),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = work_dir(&format!("engine-live-history-endpoint{i}"));
        // The operator's consent is the bot's setting (MB-5).
        let mut a = Side::start(&dir, "mc-hea", P2pMode::DirectRelay, Consent::Yes).await;
        let ports = free_udp_ports();
        a.engine.p2p_set_config(P2pConfig {
            connect_timeout: Duration::from_secs(10),
            // Ignored with fixed addresses: an operator forwards the port by hand.
            port_mapping: true,
            allow_loopback: true,
            port_range: Some(ports.clone()),
            fixed_addresses: vec![std::net::Ipv4Addr::LOCALHOST.into()],
            accept_only: true,
        });
        let mut b = Side::start(&dir, "mc-heb", mode, consent).await;
        let (_admin, room) = temp_room().await;
        let (channel, bodies) = holder_with_history(&mut a, &room).await;

        b.connect().await;
        let a_session = b.fast_peer(&a.name).await;
        b.engine
            .join_channel(b.server(), channel)
            .expect("B joins the room");
        let page = wait_page(&mut b.rx, channel, &mut HashSet::new()).await;
        assert_eq!(page.messages.len(), 500, "{mode:?}");
        assert_eq!(
            b.stored(&room).len(),
            500,
            "{mode:?}: the newest page is stored"
        );
        let newest = |list: &[String]| -> Vec<String> {
            list.iter()
                .filter(|body| !body.contains("picture"))
                .cloned()
                .collect()
        };
        assert_eq!(
            newest(&b.stored(&room)),
            newest(&bodies[bodies.len() - 500..]),
            "{mode:?}: the newest page, in order"
        );
        let link = b.engine.p2p_link(b.server(), a_session);
        let (transfer, _) = a.slow_packets();
        if direct {
            assert!(page.fast && !page.slow, "{mode:?}: over the fast link");
            // A never dials and announces only 127.0.0.1 with a port of its range, so a direct
            // link means B dialled exactly that.
            assert_eq!(
                link.map(|l| l.path),
                Some(ConnectionPath::Direct),
                "{mode:?}"
            );
            assert_eq!(transfer, 0, "{mode:?}: no history through the server");
        } else {
            assert!(page.slow, "{mode:?}: on the slow path");
            assert!(link.is_none(), "{mode:?}: no connection was made");
            assert!(transfer > 0, "{mode:?}: sent as plugin data");
        }
        eprintln!(
            "phase C {mode:?}: first page in {:?}, ports {ports:?}",
            page.transfer
        );
        a.engine.disconnect(a.server());
        b.engine.disconnect(b.server());
    }
}

/// AC-16.16 with a client as the holder: a message A only has from someone else's history
/// travels with `src` = 1 and is stored and shown on B as passed on by A (FR-16.52).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 (MUMCORD_LIVE=1)"]
async fn a_message_the_holder_had_second_hand_arrives_as_passed_on() {
    if !live() {
        return;
    }
    audio_off();
    let dir = work_dir("engine-live-history-passed-on");
    let mut a = Side::start(&dir, "mc-hpa", P2pMode::DirectRelay, Consent::Yes).await;
    let mut b = Side::start(&dir, "mc-hpb", P2pMode::DirectRelay, Consent::Yes).await;
    let (_admin, room) = temp_room().await;
    let (channel, _) = holder_with_history(&mut a, &room).await;
    let passed = mumcord_engine::chat::sanitize_message_html("passed along by Casey");
    {
        let now = i64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_millis(),
        )
        .expect("time");
        let store = mumcord_store::Store::open(&a.dir).expect("A's store");
        store
            .insert_synced_message(
                a.server(),
                &mumcord_store::NewChatMessage {
                    conversation: mumcord_store::Conversation::Channel(room.clone()),
                    sender_name: "someone".into(),
                    sender_cert_hash: None,
                    sent_at: now - 30_000,
                    body: passed.clone(),
                },
                "Casey",
                false,
            )
            .expect("insert")
            .expect("stored");
    }

    b.connect().await;
    b.fast_peer(&a.name).await;
    b.engine
        .join_channel(b.server(), channel)
        .expect("B joins the room");
    let page = wait_page(&mut b.rx, channel, &mut HashSet::new()).await;
    assert!(page.fast && !page.slow, "over the fast link");
    let shown: Vec<&ChatMessageView> = page.messages.iter().filter(|m| m.passed_on).collect();
    assert_eq!(shown.len(), 1, "only the second-hand message is passed on");
    assert_eq!(shown[0].body, passed);
    assert_eq!(shown[0].synced_from.as_deref(), Some(a.name.as_str()));
    // Stored with the marker, so the label survives a restart.
    let id: i64 = shown[0].id.parse().expect("stored id");
    let store = mumcord_store::Store::open(&b.dir).expect("B's store");
    let origins = store.synced_origins(&[id]).expect("origins");
    assert!(origins[&id].second_hand);
    a.engine.disconnect(a.server());
    b.engine.disconnect(b.server());
}

/// A loopback port that was free a moment ago.
fn free_udp_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0")
        .and_then(|s| s.local_addr())
        .expect("udp port")
        .port()
}

fn free_tcp_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|s| s.local_addr())
        .expect("tcp port")
        .port()
}

/// A running mumpeer on loopback; killed when dropped.
struct Mumpeer {
    _child: Child,
    api: u16,
    secret: String,
    udp: u16,
    tcp: u16,
    fingerprint: [u8; 32],
}

impl Mumpeer {
    async fn start(bin: &Path, dir: &Path) -> Self {
        let (udp, tcp, api) = (free_udp_port(), free_tcp_port(), free_tcp_port());
        let config = dir.join("mumpeer.toml");
        std::fs::write(
            &config,
            format!(
                "public_host = \"127.0.0.1\"\nudp_listen = \"127.0.0.1:{udp}\"\n\
                 tcp_listen = \"127.0.0.1:{tcp}\"\napi_listen = \"127.0.0.1:{api}\"\n\
                 data_dir = \"{}\"\n",
                dir.join("mumpeer-data").display()
            ),
        )
        .expect("mumpeer config");
        let secret: String = (0..4)
            .map(|_| format!("{:016x}", RequestId::random().0))
            .collect();
        let child = Command::new(bin)
            .arg("--config")
            .arg(&config)
            .env("MUMPEER_API_SECRET", &secret)
            .env("RUST_LOG", "info")
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()
            .expect("start mumpeer");
        let mut relay = Self {
            _child: child,
            api,
            secret,
            udp,
            tcp,
            fingerprint: [0; 32],
        };
        let deadline = tokio::time::Instant::now() + WAIT;
        let status = loop {
            if let Ok((200, status)) = relay.request("GET", "/v1/status", None).await {
                break status;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "mumpeer did not answer"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let fp = status["fp"].as_str().expect("fp");
        assert_eq!(fp.len(), 64, "fingerprint {fp}");
        for (i, byte) in relay.fingerprint.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&fp[2 * i..2 * i + 2], 16).expect("hex fingerprint");
        }
        relay
    }

    /// One request to the allowlist API (plain HTTP/1.1 on loopback); status and JSON body.
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&serde_json::Value>,
    ) -> std::io::Result<(u16, serde_json::Value)> {
        let body = body.map(ToString::to_string).unwrap_or_default();
        let mut stream = TcpStream::connect(("127.0.0.1", self.api)).await?;
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.secret,
            body.len()
        );
        stream.write_all(head.as_bytes()).await?;
        stream.write_all(body.as_bytes()).await?;
        let mut response = String::new();
        stream.read_to_string(&mut response).await?;
        let (head, body) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
        let status = head
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let json = serde_json::from_str(body.trim()).unwrap_or(serde_json::Value::Null);
        Ok((status, json))
    }
}

/// The test's relay bot: a registered user that announces the relay and answers every
/// `token-req` with a fresh pair from mumpeer, sent to both sides.
struct RelayBot {
    bot: Arc<Bot>,
    tokens: JoinHandle<()>,
}

impl RelayBot {
    async fn start(dir: &Path, relay: Arc<Mumpeer>) -> Self {
        let mut config = BotConfig::new(&unique("relaybot"), common::v15());
        config.data_dir = Some(dir.join("bot-certs"));
        let bot = Bot::connect(config).await.expect("bot connected");
        bot.register().await.expect("bot registered");
        let bot = Arc::new(bot);
        let tokens = tokio::spawn(answer_token_requests(bot.clone(), relay));
        Self { bot, tokens }
    }

    fn announce(&self, names: &[&str], announcement: RelayAnnouncement) {
        let state = self.bot.state();
        let sessions: Vec<u32> = names
            .iter()
            .map(|name| {
                state
                    .users
                    .values()
                    .find(|u| u.name == *name)
                    .map(|u| u.session)
                    .unwrap_or_else(|| panic!("{name} is not on the server"))
            })
            .collect();
        let bytes = PeerMessage::Relay(announcement).encode().expect("encoded");
        self.bot
            .handle()
            .send_plugin_data(&sessions, PEER_DATA_ID, bytes)
            .expect("announced");
    }
}

impl Drop for RelayBot {
    fn drop(&mut self) {
        self.tokens.abort();
    }
}

async fn answer_token_requests(bot: Arc<Bot>, relay: Arc<Mumpeer>) {
    let mut events = bot.subscribe();
    loop {
        let Ok(event) = events.recv().await else {
            return;
        };
        let Event::PluginData(PluginData {
            sender: Some(requester),
            data_id,
            data,
        }) = event
        else {
            continue;
        };
        if data_id != PEER_DATA_ID {
            continue;
        }
        let Ok(PeerMessage::TokenRequest { rid, peer, .. }) = PeerMessage::decode(&data) else {
            continue;
        };
        let hash_of = |session: u32| {
            bot.state()
                .users
                .get(&session)
                .and_then(|u| u.cert_hash.clone())
                .expect("certificate hash")
        };
        let (status, body) = relay
            .request(
                "POST",
                "/v1/pairs",
                Some(&serde_json::json!({ "a": hash_of(requester), "b": hash_of(peer) })),
            )
            .await
            .expect("pair request");
        assert_eq!(status, 201, "pair created: {body}");
        let token = RelayToken::parse(body["tok"].as_str().expect("tok")).expect("token");
        let message = PeerMessage::Token {
            rid,
            a: requester,
            b: peer,
            token,
            ttl: 120,
        };
        bot.handle()
            .send_plugin_data(
                &[requester, peer],
                PEER_DATA_ID,
                message.encode().expect("encoded"),
            )
            .expect("token sent");
    }
}

/// AC-16.7: `relay_first` (the default) with a relay that allows `hist`. The same history
/// arrives through the relay, and neither side sent its addresses.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs testenv v15 and MUMPEER_BIN (MUMCORD_LIVE=1)"]
async fn history_and_its_pictures_arrive_through_the_relay() {
    if !live() {
        return;
    }
    let Some(bin) = std::env::var_os("MUMPEER_BIN").map(PathBuf::from) else {
        eprintln!("skipped: set MUMPEER_BIN to a built mumpeer binary");
        return;
    };
    audio_off();
    let dir = work_dir("engine-live-history-fast-relay");
    let relay = Arc::new(Mumpeer::start(&bin, &dir).await);
    let bot = RelayBot::start(&dir, relay.clone()).await;
    // The consent is "no": only the relay may carry anything.
    let mut a = Side::start(&dir, "mc-hra", P2pMode::RelayFirst, Consent::No).await;
    let mut b = Side::start(&dir, "mc-hrb", P2pMode::RelayFirst, Consent::No).await;
    let (_admin, room) = temp_room().await;
    let (channel, bodies) = holder_with_history(&mut a, &room).await;

    b.connect().await;
    let a_session = b.fast_peer(&a.name).await;
    bot.announce(
        &[&a.name, &b.name],
        RelayAnnouncement {
            host: "127.0.0.1".into(),
            udp: relay.udp,
            tcp: relay.tcp,
            fingerprint: relay.fingerprint,
            state: RelayState::Up,
            seq: 1,
            uses: Some(vec![RelayUse::History]),
            broadcast: None,
            plugin_data_kbps: None,
            registered_only: false,
            media: false,
        },
    );
    for side in [&a, &b] {
        let deadline = tokio::time::Instant::now() + WAIT;
        while side.engine.relay_info(side.server()).status != RelayStatus::Available {
            assert!(
                tokio::time::Instant::now() < deadline,
                "relay not available"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    let pages = load_everything(&mut b, channel).await;
    let counts: Vec<usize> = pages.iter().map(|p| p.messages.len()).collect();
    assert_eq!(
        counts.iter().sum::<usize>(),
        bodies.len(),
        "pages {counts:?}"
    );
    assert!(
        pages.iter().all(|p| p.fast && !p.slow),
        "every page came over the fast link"
    );
    eprintln!(
        "AC-16.7: pages {counts:?}, transfer {:?}",
        pages.iter().map(|p| p.transfer).collect::<Vec<_>>()
    );
    pictures_restored(&b, &room, &bodies).await;

    let link = b
        .engine
        .p2p_link(b.server(), a_session)
        .expect("P2P link open");
    assert_eq!(link.path, ConnectionPath::Relay(RelayTransport::Udp));
    assert!(link.ip_hidden, "B sent no addresses");
    let (transfer, images) = a.slow_packets();
    assert_eq!(transfer, 0, "no history transfer through the server");
    assert_eq!(images, 0, "no picture through the server");

    a.engine.disconnect(a.server());
    b.engine.disconnect(b.server());
}
