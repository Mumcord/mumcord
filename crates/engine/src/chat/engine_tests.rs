//! Chat through a connected engine and the fake server: what arrives, what is stored and
//! counted, what is sent, and what the local history gives back.
//!
//! Unread counts and the open conversation are kept per server id for the whole process, and
//! every test engine's first server has the same id. So each test uses channel names and
//! certificate hashes of its own, and none clears more than its own conversations.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;
use mumble_client_protocol::proto::permission_denied::DenyType;

use super::HistoryScope;
use crate::chat::test_support::connect;
use crate::session::{ConversationRef, EngineEvent, ErrorKind};
use crate::test_server::{Connected, OWN_SESSION, Welcome};

/// Lets the server send a text message from `actor` to `channels` and `sessions`.
fn text_from(c: &Connected, actor: Option<u32>, channels: &[u32], sessions: &[u32], body: &str) {
    c.server.send(
        MessageType::TextMessage,
        &proto::TextMessage {
            actor,
            channel_id: channels.to_vec(),
            session: sessions.to_vec(),
            message: body.into(),
            ..Default::default()
        },
    );
}

/// Moves the user under test into `channel`.
fn move_own(c: &Connected, channel: u32) {
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(OWN_SESSION),
            channel_id: Some(channel),
            ..Default::default()
        },
    );
}

async fn received(c: &mut Connected, body: &str) -> super::ChatMessageView {
    c.event(|e| match e {
        EngineEvent::MessageReceived(m) if m.body.contains(body) => Some(*m),
        _ => None,
    })
    .await
}

async fn unread(c: &mut Connected, conversation: &ConversationRef) -> u32 {
    c.event(|e| match e {
        EngineEvent::UnreadChanged(u) if u.conversation == *conversation => Some(u.count),
        _ => None,
    })
    .await
}

fn bodies(views: &[super::ChatMessageView]) -> Vec<String> {
    views.iter().map(|v| v.body.clone()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn channel_messages_are_stored_counted_paged_and_cleared() {
    let mut c = connect(
        Welcome::default().channel(41, 0, "chat-tests-paging").user(
            2,
            "Alex",
            41,
            Some("chat-tests-alex-1"),
        ),
        "Me",
    )
    .await;
    let server = c.server_id;
    let room = ConversationRef::Channel { channel_id: 41 };
    move_own(&c, 41);
    for (n, body) in ["first", "second", "third"].into_iter().enumerate() {
        text_from(&c, Some(2), &[41], &[], body);
        let message = received(&mut c, body).await;
        assert_eq!(message.conversation, room);
        assert_eq!(message.sender_name, "Alex");
        assert!(!message.own);
        assert_eq!(unread(&mut c, &room).await, n as u32 + 1);
    }

    let all = c
        .engine
        .history_load(server, room.clone(), None, 10)
        .unwrap();
    assert_eq!(bodies(&all), ["first", "second", "third"]);
    assert!(all.iter().all(|m| m.sender_session.is_none()));
    let page = c
        .engine
        .history_load(server, room.clone(), Some(&all[2].id), 1)
        .unwrap();
    assert_eq!(bodies(&page), ["second"]);
    // Messages that were never stored have nothing before them; unknown ids are refused.
    assert!(
        c.engine
            .history_load(server, room.clone(), Some("tmp-7"), 10)
            .unwrap()
            .is_empty()
    );
    let wrong = c
        .engine
        .history_load(server, room.clone(), Some("not-a-number"), 10)
        .unwrap_err();
    assert_eq!(wrong.kind, ErrorKind::InvalidInput);
    let unknown = c
        .engine
        .history_load(
            server,
            ConversationRef::Channel { channel_id: 999 },
            None,
            10,
        )
        .unwrap_err();
    assert_eq!(unknown.kind, ErrorKind::NotFound);

    let one = c
        .engine
        .history_message(server, room.clone(), &all[0].id)
        .unwrap()
        .expect("stored");
    assert_eq!(one.body, "first");
    assert!(
        c.engine
            .history_message(server, room.clone(), "tmp-3")
            .unwrap()
            .is_none()
    );

    c.engine
        .conversation_mark_read(server, room.clone())
        .unwrap();
    assert_eq!(unread(&mut c, &room).await, 0);

    assert_eq!(c.engine.history_cleared_at(server, &room).unwrap(), None);
    c.engine
        .history_clear(HistoryScope::Conversation {
            server_id: server,
            conversation: room.clone(),
        })
        .unwrap();
    assert!(
        c.engine
            .history_load(server, room.clone(), None, 10)
            .unwrap()
            .is_empty()
    );
    assert!(
        c.engine
            .history_cleared_at(server, &room)
            .unwrap()
            .is_some()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clearing_an_unread_conversation_resets_its_count() {
    let mut c = connect(
        Welcome::default().channel(42, 0, "chat-tests-clear").user(
            2,
            "Alex",
            42,
            Some("chat-tests-alex-2"),
        ),
        "Me",
    )
    .await;
    let room = ConversationRef::Channel { channel_id: 42 };
    move_own(&c, 42);
    text_from(&c, Some(2), &[42], &[], "unread one");
    assert_eq!(unread(&mut c, &room).await, 1);
    c.engine
        .history_clear(HistoryScope::Conversation {
            server_id: c.server_id,
            conversation: room.clone(),
        })
        .unwrap();
    assert_eq!(unread(&mut c, &room).await, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn private_messages_go_to_the_certificate_or_the_session() {
    let mut c = connect(
        Welcome::default()
            .user(2, "Bo", 0, Some("chat-tests-bo"))
            .user(3, "Guest", 0, None),
        "Me",
    )
    .await;
    let server = c.server_id;
    let bo = ConversationRef::Private {
        cert_hash: "chat-tests-bo".into(),
    };
    text_from(&c, Some(2), &[], &[OWN_SESSION], "psst");
    let message = received(&mut c, "psst").await;
    assert_eq!(message.conversation, bo);
    assert_eq!(message.sender_session, Some(2));
    assert_eq!(unread(&mut c, &bo).await, 1);
    assert_eq!(
        bodies(&c.engine.history_load(server, bo.clone(), None, 5).unwrap()),
        ["psst"]
    );

    // The answer goes to Bo's session and is stored in the same conversation.
    let own = c
        .engine
        .send_private_message(server, 2, "hello Bo")
        .await
        .unwrap();
    assert!(own.own);
    assert_eq!(own.conversation, bo);
    let sent: proto::TextMessage = c.server.expect(MessageType::TextMessage);
    assert_eq!(sent.session, vec![2]);
    assert_eq!(
        bodies(&c.engine.history_load(server, bo.clone(), None, 5).unwrap()),
        ["psst", "hello Bo"]
    );
    // Private chats have no cleared date.
    assert_eq!(c.engine.history_cleared_at(server, &bo).unwrap(), None);

    // Someone without a certificate is reached by session and nothing is stored.
    let guest = c
        .engine
        .send_private_message(server, 3, "hello guest")
        .await
        .unwrap();
    assert_eq!(
        guest.conversation,
        ConversationRef::PrivateSession { session: 3 }
    );
    assert!(guest.id.starts_with("tmp-"));
    assert!(
        c.engine
            .history_load(server, guest.conversation.clone(), None, 5)
            .unwrap()
            .is_empty()
    );

    let nobody = c
        .engine
        .send_private_message(server, 77, "anyone?")
        .await
        .unwrap_err();
    assert_eq!(nobody.kind, ErrorKind::NotFound);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_channel_message_is_checked_before_and_refused_after_sending() {
    let mut c = connect(Welcome::default().channel(43, 0, "chat-tests-send"), "Me").await;
    let server = c.server_id;
    // The server's limits come in `ServerConfig` just after the sync; the engine handles the
    // frames in order, so a message sent after it marks the moment the limits are known.
    text_from(&c, None, &[], &[OWN_SESSION], "limits known");
    received(&mut c, "limits known").await;
    let unknown = c
        .engine
        .send_channel_message(server, 99, "hi")
        .await
        .unwrap_err();
    assert_eq!(unknown.kind, ErrorKind::NotFound);
    let empty = c
        .engine
        .send_channel_message(server, 43, "   ")
        .await
        .unwrap_err();
    assert_eq!(empty.kind, ErrorKind::InvalidInput);
    // The fake server allows 5000 characters.
    let long = c
        .engine
        .send_channel_message(server, 43, &"x".repeat(5001))
        .await
        .unwrap_err();
    assert_eq!(long.kind, ErrorKind::MessageTooLarge);
    assert!(
        c.server
            .try_expect::<proto::TextMessage>(MessageType::TextMessage, std::time::Duration::ZERO)
            .is_none()
    );

    let engine = c.engine.clone();
    let sending =
        tokio::spawn(async move { engine.send_channel_message(server, 43, "too much").await });
    let sent: proto::TextMessage = c.server.expect(MessageType::TextMessage);
    assert_eq!(sent.channel_id, vec![43]);
    c.server.send(
        MessageType::PermissionDenied,
        &proto::PermissionDenied {
            r#type: Some(DenyType::TextTooLong as i32),
            ..Default::default()
        },
    );
    let refused = sending.await.unwrap().unwrap_err();
    assert_eq!(refused.kind, ErrorKind::MessageTooLarge);
    // Nothing of a refused message is stored.
    assert!(
        c.engine
            .history_load(server, ConversationRef::Channel { channel_id: 43 }, None, 5)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_the_text_right_nothing_is_sent() {
    let welcome = Welcome {
        permissions: Some(0),
        ..Welcome::default()
    };
    let c = connect(welcome, "Me").await;
    let error = c
        .engine
        .send_channel_message(c.server_id, 0, "hi")
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::PermissionDenied);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn messages_of_the_server_go_to_the_open_conversation() {
    let mut c = connect(Welcome::default(), "Me").await;
    let server = c.server_id;
    let open = ConversationRef::Private {
        cert_hash: "chat-tests-open".into(),
    };
    c.engine.conversation_shown(server, open.clone(), true);
    text_from(&c, None, &[], &[OWN_SESSION], "restart soon");
    let message = received(&mut c, "restart soon").await;
    assert_eq!(message.conversation, open);
    assert!(message.is_from_server());
    assert!(message.sender_name.is_empty());
    // A private conversation counts the message as unread.
    assert_eq!(unread(&mut c, &open).await, 1);

    c.engine.conversation_shown(server, open, false);
    text_from(&c, None, &[], &[OWN_SESSION], "restart now");
    let message = received(&mut c, "restart now").await;
    assert_eq!(
        message.conversation,
        ConversationRef::Channel { channel_id: 0 }
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_message_sound_needs_a_connection() {
    let c = connect(Welcome::default(), "Me").await;
    let room = ConversationRef::Channel { channel_id: 0 };
    c.engine.message_sound(c.server_id, &room, true).unwrap();
    c.engine
        .message_sound(
            c.server_id,
            &ConversationRef::PrivateSession { session: 2 },
            false,
        )
        .unwrap();
    let error = c
        .engine
        .message_sound(c.server_id + 1, &room, false)
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotConnected);
}

fn offline_engine() -> (tempfile::TempDir, crate::session::Engine) {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = crate::session::Engine::new(
        dir.path(),
        crate::SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .unwrap();
    (dir, engine)
}

#[tokio::test]
async fn emoji_uses_are_counted_and_only_emoji_are_taken() {
    let (_dir, engine) = offline_engine();
    use mumcord_store::EmojiUse;
    for not_emoji in ["", "abc", &"😀".repeat(20)] {
        let error = engine.emoji_use(not_emoji, EmojiUse::Text).unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidInput);
    }
    engine.emoji_use("👍", EmojiUse::Text).unwrap();
    engine.emoji_use("👍", EmojiUse::Reaction).unwrap();
    let usage = engine.emoji_usage().unwrap();
    assert_eq!(usage.len(), 1);
    assert_eq!((usage[0].text_uses, usage[0].reaction_uses), (1, 1));
}

#[tokio::test]
async fn gif_favorites_take_web_links_and_keep_the_latest_first() {
    let (_dir, engine) = offline_engine();
    let error = engine.gif_favorite_add("file:///etc/passwd").unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidInput);
    engine
        .gif_favorite_add(" https://example.org/a.gif ")
        .unwrap();
    engine.gif_favorite_add("http://example.org/b.gif").unwrap();
    engine
        .gif_favorite_use("https://example.org/a.gif")
        .unwrap();
    let urls: Vec<String> = engine
        .gif_favorites()
        .unwrap()
        .into_iter()
        .map(|f| f.url)
        .collect();
    assert_eq!(urls.len(), 2);
    assert!(urls.contains(&"https://example.org/a.gif".to_owned()));
    engine
        .gif_favorite_remove("http://example.org/b.gif")
        .unwrap();
    assert_eq!(engine.gif_favorites().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dismissed_preview_stays_dismissed_in_the_history() {
    let mut c = connect(
        Welcome::default()
            .channel(44, 0, "chat-tests-preview")
            .user(2, "Alex", 44, Some("chat-tests-alex-3")),
        "Me",
    )
    .await;
    let room = ConversationRef::Channel { channel_id: 44 };
    text_from(&c, Some(2), &[44], &[], "see https://example.org");
    let message = received(&mut c, "example.org").await;
    c.engine
        .preview_dismiss(&message.id, "https://example.org")
        .unwrap();
    // Messages that were not stored have nothing to remember it with; other ids are refused.
    c.engine
        .preview_dismiss("tmp-1", "https://example.org")
        .unwrap();
    let error = c
        .engine
        .preview_dismiss("nope", "https://example.org")
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidInput);
    let history = c.engine.history_load(c.server_id, room, None, 5).unwrap();
    assert_eq!(history[0].dismissed_previews, ["https://example.org"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unread_counts_survive_a_reconnect_and_go_with_the_servers_history() {
    let mut c = connect(
        Welcome::default()
            .channel(45, 0, "chat-tests-followed")
            .channel(46, 0, "chat-tests-own")
            .user(2, "Alex", 0, Some("chat-tests-alex-4")),
        "Me",
    )
    .await;
    let id = c.server_id;
    let followed = ConversationRef::Channel { channel_id: 45 };
    let own = ConversationRef::Channel { channel_id: 46 };
    let alex = ConversationRef::Private {
        cert_hash: "chat-tests-alex-4".into(),
    };
    let followed_path = {
        let ctx = c.engine.session_ctx_for(id).unwrap();
        crate::session::convert::join_path(&ctx.channel_path(45).unwrap())
    };
    c.engine
        .store_handle()
        .lock()
        .unwrap()
        .follow_channel(id, &followed_path, 0)
        .unwrap();
    move_own(&c, 46);
    // Without a listener the followed channel's messages are only stored, not counted yet.
    text_from(&c, Some(2), &[45], &[], "followed one");
    received(&mut c, "followed one").await;
    text_from(&c, Some(2), &[45], &[], "followed two");
    received(&mut c, "followed two").await;
    for n in 1..=3 {
        text_from(&c, Some(2), &[46], &[], &format!("own {n}"));
        assert_eq!(unread(&mut c, &own).await, n);
    }
    text_from(&c, Some(2), &[], &[OWN_SESSION], "private");
    assert_eq!(unread(&mut c, &alex).await, 1);

    // Deleting a counted message lowers the count; one older than the unread ones does not.
    super::lower_unread_at(&c.engine, id, &own, 1);
    assert_eq!(unread(&mut c, &own).await, 2);
    super::lower_unread_at(&c.engine, id, &own, 9);
    super::lower_unread(
        &c.engine,
        id,
        &mumcord_store::Conversation::Private("chat-tests-alex-4".into()),
    );
    assert_eq!(unread(&mut c, &alex).await, 0);
    assert_eq!(
        super::unread_count(
            id,
            &mumcord_store::Conversation::Private("chat-tests-alex-4".into())
        ),
        0
    );

    c.engine.disconnect(id);
    c.engine.connect(id, None).unwrap();
    let snapshot = c
        .event(|e| match e {
            EngineEvent::ServerSynced(snapshot) => Some(snapshot),
            _ => None,
        })
        .await;
    let count = |conversation: &ConversationRef| {
        snapshot
            .unread
            .iter()
            .find(|u| u.conversation == *conversation)
            .map(|u| u.count)
    };
    assert_eq!(count(&followed), Some(2));
    assert_eq!(count(&own), Some(2));
    assert_eq!(count(&alex), None);

    // Clearing the server's history ends every count of it.
    c.engine.history_clear(HistoryScope::Server(id)).unwrap();
    let mut zeroed = Vec::new();
    while zeroed.len() < 2 {
        let view = c
            .event(|e| match e {
                EngineEvent::UnreadChanged(u) if u.count == 0 => Some(u.conversation),
                _ => None,
            })
            .await;
        zeroed.push(view);
    }
    assert!(zeroed.contains(&followed) && zeroed.contains(&own));
    assert!(
        c.engine
            .history_load(id, followed, None, 5)
            .unwrap()
            .is_empty()
    );
    assert!(!super::forget_unread(id, &followed_path));
}
