//! History sync between engines on the in-process fake server (FR-1.60, spec 16): a late
//! joiner fills its gap from another Mumcord user's history through plugin data or over a
//! direct link, paging back and the end states.

mod fake;

use std::collections::HashMap;
use std::io::Cursor;

use fake::FakeServer;
use fake::client::Client;
use image::{ImageFormat, Rgb, RgbImage};
use mumcord_engine::history_sync::images::ATTRIBUTE;
use mumcord_engine::history_sync::search::RemoteSearchOutcome;
use mumcord_engine::store::{Consent, P2pMode};
use mumcord_engine::{
    ChatMessageView, ConversationRef, EngineEvent, ErrorKind, HistoryImageState, HistorySyncEnd,
};

/// The channel the history lives in ("Lobby" on the fake server).
const LOBBY: u32 = 1;

fn now_ms() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_millis(),
    )
    .expect("time")
}

/// An engine with this connection setting and answer to direct connections.
async fn engine(name: &str, mode: P2pMode, direct: Consent) -> Client {
    let client = Client::new(name).await;
    client
        .settings(|s| {
            s.p2p_mode = mode;
            s.allow_direct_connections = direct;
        })
        .await;
    client
}

/// Stores `bodies` in the Lobby of `client`, one per 5 s, the newest a minute ago, as the
/// engine stores received messages.
fn back_dated(client: &Client, bodies: &[String]) {
    let store = mumcord_store::Store::open(client.dir()).expect("store");
    let conversation = mumcord_store::Conversation::Channel("Lobby".to_owned());
    let newest = now_ms() - 60_000;
    let count = i64::try_from(bodies.len()).expect("count");
    for (i, body) in (0..).zip(bodies) {
        store
            .append_message(
                client.server_id,
                &mumcord_store::NewChatMessage {
                    conversation: conversation.clone(),
                    sender_name: "someone".into(),
                    sender_cert_hash: None,
                    sent_at: newest - (count - 1 - i) * 5000,
                    body: mumcord_engine::chat::sanitize_message_html(body),
                },
            )
            .expect("back-dated message");
    }
    store.flush_pending().expect("written");
}

/// Joins `channel` and waits until the server confirms it.
async fn join(client: &mut Client, channel: u32) {
    client
        .engine
        .join_channel(client.server_id, channel)
        .expect("join");
    let own = client.session;
    client
        .wait_for("the own move", |e| match e {
            EngineEvent::UserUpserted(u) if u.session == own && u.channel_id == channel => Some(()),
            _ => None,
        })
        .await;
}

/// One sync of a channel: the messages added, and how it ended.
struct Page {
    messages: Vec<ChatMessageView>,
    end: HistorySyncEnd,
    /// The holder was asked over a link, or through the server.
    fast: bool,
    slow: bool,
    holder: Option<String>,
    /// Messages that came again with their pictures restored before the page ended, by id.
    /// The pictures load in the background, so on a fast link one can overtake the page's end.
    restored: HashMap<String, String>,
}

/// Collects the synced messages of `channel` until its sync ends.
async fn page(client: &mut Client, channel: u32) -> Page {
    let mut messages: Vec<ChatMessageView> = Vec::new();
    let mut restored = HashMap::new();
    let mut fast = false;
    let mut slow = false;
    let mut holder = None;
    let end = client
        .wait_for("the end of a history page", |e| match e {
            EngineEvent::HistorySynced {
                channel_id,
                messages: m,
            } if *channel_id == channel => {
                for message in m {
                    if messages.iter().any(|known| known.id == message.id) {
                        restored.insert(message.id.clone(), message.body.clone());
                    } else {
                        messages.push(message.clone());
                    }
                }
                None
            }
            EngineEvent::HistorySyncStatus {
                channel_id,
                running: true,
                holder: Some(h),
                fast: f,
                ..
            } if *channel_id == channel => {
                fast |= *f;
                slow |= !*f;
                holder = Some(h.clone());
                None
            }
            EngineEvent::HistorySyncStatus {
                channel_id,
                end: Some(end),
                running: false,
                ..
            } if *channel_id == channel => Some(end.clone()),
            EngineEvent::DirectConsentRequired => {
                panic!("a history sync asked for direct connections")
            }
            _ => None,
        })
        .await;
    Page {
        messages,
        end,
        fast,
        slow,
        holder,
        restored,
    }
}

/// Alice holds `bodies` in the Lobby and sits there; Bob is connected in the root channel.
async fn holder_and_joiner(
    mode: P2pMode,
    direct: Consent,
    bodies: &[String],
) -> (FakeServer, Client, Client) {
    let server = FakeServer::start().await;
    let mut alice = engine("alice", mode, direct).await;
    alice.connect(&server).await;
    back_dated(&alice, bodies);
    join(&mut alice, LOBBY).await;
    let mut bob = engine("bob", mode, direct).await;
    bob.connect(&server).await;
    bob.wait_for_mumcord_peer(alice.session, mumcord_engine::history_sync::FEATURE_V2)
        .await;
    (server, alice, bob)
}

fn bodies(count: usize) -> Vec<String> {
    (0..count).map(|i| format!("missed message {i}")).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_joiner_gets_the_missed_messages_through_the_server() {
    let sent = bodies(3);
    let (_server, _alice, mut bob) = holder_and_joiner(P2pMode::Off, Consent::No, &sent).await;
    join(&mut bob, LOBBY).await;
    let page = page(&mut bob, LOBBY).await;
    assert!(page.slow, "the slow path was named");
    assert_eq!(page.holder.as_deref(), Some("alice"));
    assert_eq!(page.end, HistorySyncEnd::Exhausted);
    let got: Vec<&str> = page.messages.iter().map(|m| m.body.as_str()).collect();
    assert_eq!(got, sent);
    assert!(
        page.messages
            .iter()
            .all(|m| m.synced_from.as_deref() == Some("alice") && m.sender_name == "someone"),
        "marked as from Alice's history"
    );
}

/// A noisy 36×36 PNG.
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

/// A chat message with a text and one inline picture.
fn image_message(text: &str, png: &[u8]) -> String {
    format!(
        "{text}<br /><img src=\"data:image/png;base64,{}\" />",
        base64(png)
    )
}

/// The reference that stands in for the first picture of `body`.
fn reference_in(body: &str) -> String {
    let start = body.find(ATTRIBUTE).expect("a placeholder") + ATTRIBUTE.len() + 2;
    let len = body[start..].find('"').expect("closing quote");
    body[start..start + len].to_owned()
}

/// Waits until every message of `ids` arrived again with its picture restored; returns the
/// restored bodies by message id.
async fn restored(client: &mut Client, ids: &[String]) -> HashMap<String, String> {
    let mut bodies = HashMap::new();
    client
        .wait_for("the restored pictures", |e| {
            if let EngineEvent::HistorySynced { messages, .. } = e {
                for m in messages {
                    if ids.contains(&m.id) && m.body.contains(";base64,") {
                        bodies.insert(m.id.clone(), m.body.clone());
                    }
                }
            }
            (bodies.len() == ids.len()).then_some(())
        })
        .await;
    bodies
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn history_and_its_pictures_arrive_over_a_direct_link_page_by_page() {
    // 501 messages: a full page of 500, then one more on the next page.
    let mut sent = bodies(500);
    sent.push(image_message("the newest with a picture", &picture(7)));
    let (server, _alice, mut bob) =
        holder_and_joiner(P2pMode::DirectOnly, Consent::Yes, &sent).await;
    // No message and no picture may come through the server: only finding the holder does.
    server.set_plugin_data_filter(|data| match data.data_id.as_deref() {
        Some("mumcord.image") => false,
        Some("mumcord.history") => {
            let header = data.data().split(|&b| b == b'\n').next().unwrap_or(&[]);
            let header = String::from_utf8_lossy(header);
            !header.contains("\"t\":\"part\"") && !header.contains("\"t\":\"hashes\"")
        }
        _ => true,
    });
    join(&mut bob, LOBBY).await;
    let first = page(&mut bob, LOBBY).await;
    assert!(
        first.fast && !first.slow,
        "over the link: fast {} slow {}",
        first.fast,
        first.slow
    );
    assert_eq!(first.end, HistorySyncEnd::More);
    assert_eq!(first.messages.len(), 500, "one page is 500 messages");
    let newest = first.messages.last().expect("messages");
    assert!(
        newest.body.contains(ATTRIBUTE) && !newest.body.contains(";base64,"),
        "the picture comes as a placeholder first: {}",
        newest.body
    );
    let again = match first.restored.get(&newest.id) {
        Some(body) => body.clone(),
        None => restored(&mut bob, std::slice::from_ref(&newest.id)).await[&newest.id].clone(),
    };
    assert_eq!(
        again,
        mumcord_engine::chat::sanitize_message_html(&sent[500]),
        "the picture is back, exactly as Alice holds it"
    );

    bob.engine
        .history_sync_request(bob.server_id, LOBBY, None)
        .expect("load earlier");
    let second = page(&mut bob, LOBBY).await;
    assert!(second.fast);
    assert_eq!(second.end, HistorySyncEnd::Exhausted);
    let got: Vec<&str> = second.messages.iter().map(|m| m.body.as_str()).collect();
    assert_eq!(got, ["missed message 0"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pictures_of_synced_messages_come_through_the_server_or_on_request() {
    let (red, blue) = (picture(11), picture(23));
    let sent = vec![
        image_message("one red", &red),
        image_message("one blue", &blue),
    ];
    let server = FakeServer::start().await;
    let mut alice = engine("alice", P2pMode::Off, Consent::No).await;
    alice.connect(&server).await;
    back_dated(&alice, &sent);
    join(&mut alice, LOBBY).await;
    let mut bob = engine("bob", P2pMode::Off, Consent::No).await;
    // Bob loads full-size pictures from others only by hand.
    bob.settings(|s| s.load_full_images = false).await;
    bob.connect(&server).await;
    bob.wait_for_mumcord_peer(alice.session, mumcord_engine::history_sync::FEATURE_V2)
        .await;
    join(&mut bob, LOBBY).await;
    let mut placeholders = Vec::new();
    let mut manual = Vec::new();
    bob.wait_for("both placeholders waiting for a manual load", |e| {
        match e {
            EngineEvent::HistorySynced { messages, .. } => {
                placeholders.extend(messages.iter().cloned());
            }
            EngineEvent::HistoryImageStatus {
                reference,
                state: HistoryImageState::Manual,
            } => manual.push(reference.clone()),
            _ => {}
        }
        (manual.len() == 2).then_some(())
    })
    .await;
    assert_eq!(placeholders.len(), 2);
    let red_ref = reference_in(&placeholders[0].body);
    assert!(manual.contains(&red_ref));

    // "Load image" on the red one restores exactly that message.
    bob.engine
        .history_image_load(bob.server_id, &red_ref)
        .expect("load");
    let again = restored(&mut bob, std::slice::from_ref(&placeholders[0].id)).await;
    assert_eq!(
        again[&placeholders[0].id],
        mumcord_engine::chat::sanitize_message_html(&sent[0])
    );

    // A reference nobody offered, and one that is not a reference at all.
    let err = bob
        .engine
        .history_image_load(bob.server_id, &red_ref)
        .expect_err("already loaded");
    assert_eq!(err.kind, ErrorKind::NotFound);
    let err = bob
        .engine
        .history_image_load(bob.server_id, "nonsense")
        .expect_err("not a reference");
    assert_eq!(err.kind, ErrorKind::InvalidInput);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_live_channels_can_load_earlier_messages() {
    let server = FakeServer::start().await;
    let bob = Client::connected(&server, "bob").await;
    let err = bob
        .engine
        .history_sync_request(bob.server_id, LOBBY, None)
        .expect_err("Bob is not in the Lobby");
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(
        bob.engine
            .history_sync_request(bob.server_id + 1, 0, None)
            .is_err(),
        "an unknown server"
    );
}

/// Makes the hello of `session` say it is a bot with the history module, as a history bot's
/// does, so the others search it.
fn history_bot(server: &FakeServer, session: u32) {
    server.set_plugin_data_filter(move |data| {
        if data.data_id.as_deref() == Some(mumcord_engine::mumcord::DATA_ID)
            && data.sender_session == Some(session)
        {
            let mut hello: serde_json::Value =
                serde_json::from_slice(data.data()).expect("a JSON hello");
            hello["bot"] = serde_json::json!({ "name": "mumbot", "modules": ["history"] });
            data.data = Some(serde_json::to_vec(&hello).expect("JSON"));
        }
        true
    });
}

/// Alice, a history bot holding `sent` in the Lobby, and Bob, who joined the Lobby and synced
/// it from her.
async fn searchable(
    mode: P2pMode,
    direct: Consent,
    sent: &[String],
) -> (FakeServer, Client, Client) {
    let server = FakeServer::start().await;
    // Alice is the first to connect.
    history_bot(&server, 1);
    let mut alice = engine("alice", mode, direct).await;
    alice.connect(&server).await;
    assert_eq!(alice.session, 1);
    back_dated(&alice, sent);
    join(&mut alice, LOBBY).await;
    let mut bob = engine("bob", mode, direct).await;
    bob.connect(&server).await;
    bob.wait_for_mumcord_peer(alice.session, mumcord_engine::history_sync::FEATURE_V2)
        .await;
    join(&mut bob, LOBBY).await;
    let synced = page(&mut bob, LOBBY).await;
    assert_eq!(synced.messages.len(), sent.len());
    (server, alice, bob)
}

const LOBBY_CHAT: ConversationRef = ConversationRef::Channel { channel_id: LOBBY };

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_search_finds_local_messages_and_asks_history_bots_over_the_link() {
    let mut sent = bodies(30);
    sent[10] = "the quarterly numbers are in".to_owned();
    let (_server, alice, bob) = searchable(P2pMode::DirectOnly, Consent::Yes, &sent).await;
    let (engine, server_id) = (&bob.engine, bob.server_id);

    // On this device: newest first, with what the hit is about.
    let page = engine
        .history_search_local(server_id, LOBBY_CHAT, "missed", None)
        .expect("local search");
    assert_eq!(page.hits.len(), 29);
    assert!(page.hits[0].excerpt.contains("missed message 29"));
    assert!(page.hits.windows(2).all(|w| w[0].sent_at >= w[1].sent_at));
    let quarterly = engine
        .history_search_local(server_id, LOBBY_CHAT, "quarterly", None)
        .expect("local search");
    assert_eq!(quarterly.hits.len(), 1);
    let hit = &quarterly.hits[0];
    assert_eq!(hit.sender_name, "someone");
    let empty = engine
        .history_search_local(
            server_id,
            ConversationRef::PrivateSession {
                session: alice.session,
            },
            "missed",
            None,
        )
        .expect("an unstored conversation");
    assert!(empty.hits.is_empty() && empty.index_complete);
    assert!(
        engine
            .history_search_local(server_id, LOBBY_CHAT, "", None)
            .is_err(),
        "an empty query"
    );

    // Alice is the history bot to ask; for a channel Bob is not in there is none.
    let holders = engine
        .history_search_holders(server_id, LOBBY)
        .expect("holders");
    assert_eq!(holders.len(), 1);
    assert_eq!(
        (holders[0].session, holders[0].name.as_str()),
        (alice.session, "alice")
    );
    assert!(
        engine
            .history_search_holders(server_id, 2)
            .expect("holders")
            .is_empty()
    );

    // A client never searches for others: Alice's engine refuses, over the link.
    let results = engine
        .history_search_remote(server_id, LOBBY, "quarterly", None)
        .await
        .expect("remote search");
    assert_eq!(results.len(), 1);
    assert!(!results[0].slow);
    assert_eq!(results[0].outcome, RemoteSearchOutcome::Refused);
    let err = engine
        .history_search_remote(server_id, 2, "quarterly", None)
        .await
        .expect_err("not in Games");
    assert_eq!(err.kind, ErrorKind::NotFound);

    // The messages around the hit come from Alice, the hit marked.
    let context = engine
        .history_search_context(server_id, LOBBY, alice.session, &hit.ref_key, hit.sent_at)
        .await
        .expect("context");
    assert_eq!(context.len(), 30, "20 before and the 9 after the hit fit");
    let marked: Vec<&str> = context
        .iter()
        .filter(|m| m.hit)
        .map(|m| m.body.as_str())
        .collect();
    assert_eq!(marked, ["the quarterly numbers are in"]);
    assert!(context.windows(2).all(|w| w[0].sent_at <= w[1].sent_at));

    let err = engine
        .history_search_context(server_id, LOBBY, alice.session, "zz", hit.sent_at)
        .await
        .expect_err("not a reference");
    assert_eq!(err.kind, ErrorKind::InvalidInput);
    let err = engine
        .history_search_context(server_id, LOBBY, bob.session, &hit.ref_key, hit.sent_at)
        .await
        .expect_err("Bob is no history bot");
    assert_eq!(err.kind, ErrorKind::NotFound);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_a_link_a_search_goes_through_the_server() {
    let sent = bodies(5);
    let (_server, alice, bob) = searchable(P2pMode::Off, Consent::No, &sent).await;
    let (engine, server_id) = (&bob.engine, bob.server_id);
    let results = engine
        .history_search_remote(server_id, LOBBY, "missed", None)
        .await
        .expect("remote search");
    assert_eq!(results.len(), 1);
    assert!(results[0].slow, "on the slow carrier");
    assert_eq!(results[0].outcome, RemoteSearchOutcome::Refused);

    // A client gives no search context on the slow carrier: it answers `use-v1`.
    let hit = engine
        .history_search_local(server_id, LOBBY_CHAT, "missed", None)
        .expect("local search")
        .hits
        .remove(0);
    let err = engine
        .history_search_context(server_id, LOBBY, alice.session, &hit.ref_key, hit.sent_at)
        .await
        .expect_err("refused");
    assert_eq!(err.kind, ErrorKind::NotFound);
}

/// Alice sends three messages while Bob is there and syncs them; while Bob is away she edits
/// one, deletes one and reacts to one. When Bob is back, her changes list carries the edit and
/// the deletion to his copies.
async fn changes_reach_a_returning_reader(mode: P2pMode, direct: Consent) {
    let server = FakeServer::start().await;
    let mut alice = engine("alice", mode, direct).await;
    alice.connect(&server).await;
    join(&mut alice, LOBBY).await;
    let mut ids = Vec::new();
    for body in ["with a typo", "to be deleted", "react to me"] {
        let m = alice
            .engine
            .send_channel_message(alice.server_id, LOBBY, body)
            .await
            .expect("sent");
        ids.push(m.id);
    }
    let mut bob = engine("bob", mode, direct).await;
    bob.connect(&server).await;
    bob.wait_for_mumcord_peer(alice.session, mumcord_engine::history_sync::FEATURE_V2)
        .await;
    join(&mut bob, LOBBY).await;
    let first = page(&mut bob, LOBBY).await;
    let held: Vec<(String, String)> = first
        .messages
        .iter()
        .map(|m| (m.id.clone(), m.body.clone()))
        .collect();
    assert_eq!(held.len(), 3);
    bob.engine.disconnect(bob.server_id);

    let server_id = alice.server_id;
    alice
        .engine
        .edit_message(server_id, &ids[0], "without a typo", None)
        .expect("edit");
    alice
        .engine
        .delete_message(server_id, &ids[1], None)
        .expect("delete");
    alice
        .engine
        .message_react(server_id, &ids[2], "👍", true)
        .expect("react");

    bob.engine.connect(bob.server_id, None).expect("reconnect");
    bob.session = bob
        .wait_for("the login", |e| match e {
            EngineEvent::ServerSynced(s) => Some(s.self_session),
            _ => None,
        })
        .await;
    join(&mut bob, LOBBY).await;
    let (mut edited, mut deleted, mut reacted) = (None, None, false);
    bob.wait_for("the edit, the deletion and the reaction", |e| {
        match e {
            EngineEvent::MessageChanged { change, .. } if change.message_id == held[0].0 => {
                edited = Some(change.clone());
            }
            EngineEvent::MessageChanged { change, .. } if change.message_id == held[1].0 => {
                deleted = Some(change.clone());
            }
            EngineEvent::ReactionsChanged {
                message_id,
                reactions,
                ..
            } if *message_id == held[2].0 => {
                reacted = reactions
                    .iter()
                    .any(|r| r.emoji == "👍" && r.reactors.iter().any(|p| p.name == "alice"));
            }
            _ => {}
        }
        (edited.is_some() && deleted.is_some() && reacted).then_some(())
    })
    .await;
    let edited = edited.expect("edited");
    assert_eq!(edited.body, "without a typo");
    assert!(
        edited.edited_at.is_some() && edited.reported.is_none(),
        "from the author"
    );
    let deleted = deleted.expect("deleted");
    assert!(deleted.deleted_at.is_some() && deleted.body.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn changes_come_through_the_server() {
    changes_reach_a_returning_reader(P2pMode::Off, Consent::No).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn changes_come_over_a_direct_link() {
    changes_reach_a_returning_reader(P2pMode::DirectOnly, Consent::Yes).await;
}
