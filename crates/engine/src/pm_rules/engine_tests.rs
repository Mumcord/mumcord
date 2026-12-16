//! The private message rule, message requests and chat requests of a real engine against the
//! fake server.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;
use mumcord_store::{PmRule, Settings};

use super::*;
use crate::chat::test_support::{ExpectWhere, connect};
use crate::test_server::{Connected, OWN_SESSION, Welcome};

const ALEX: u32 = 2;
const GUEST: u32 = 3;
const MIA: u32 = 4;
const OWN_HASH: &str = "ee55";

/// Alex (certificate), a guest without one and Mia (certificate, Mumcord) in the Lobby; the
/// user is in the root channel. Private messages follow `rule`.
async fn server(rule: PmRule) -> Connected {
    let mut welcome = Welcome::default()
        .channel(1, 0, "Lobby")
        .user(ALEX, "Alex", 1, Some("aa11"))
        .user(GUEST, "Guest", 1, None)
        .user(MIA, "Mia", 1, Some("cc33"));
    welcome.own_hash = Some(OWN_HASH.into());
    let mut c = connect(welcome, "Me").await;
    let mut settings: Settings = c.engine.settings().expect("settings");
    settings.private_messages.rule = rule;
    c.engine.update_settings(settings).await.expect("settings");
    // Mia runs Mumcord.
    from(
        &c,
        MIA,
        crate::mumcord::DATA_ID,
        crate::mumcord::encode(false),
    );
    let engine = c.engine.clone();
    let sid = c.server_id;
    c.event(|_| {
        engine
            .mumcord_user_has_feature(sid, MIA, FEATURE)
            .then_some(())
    })
    .await;
    c
}

fn from(c: &Connected, sender: u32, data_id: &str, data: Vec<u8>) {
    c.server.send(
        MessageType::PluginDataTransmission,
        &proto::PluginDataTransmission {
            sender_session: Some(sender),
            receiver_sessions: vec![OWN_SESSION],
            data: Some(data),
            data_id: Some(data_id.to_owned()),
        },
    );
}

fn chat_request(c: &Connected, sender: u32, note: &str) {
    let wire = Wire::Request {
        note: Some(note.to_owned()),
    };
    from(c, sender, DATA_ID, encode(&wire));
}

fn pm(c: &Connected, actor: u32, text: &str) {
    c.server.send(
        MessageType::TextMessage,
        &proto::TextMessage {
            actor: Some(actor),
            session: vec![OWN_SESSION],
            message: text.into(),
            ..Default::default()
        },
    );
}

async fn requests_where(
    c: &mut Connected,
    wanted: impl Fn(&PmRequestsView) -> bool,
) -> PmRequestsView {
    c.event(|e| match e {
        EngineEvent::PmRequestsChanged(view) if wanted(&view) => Some(view),
        _ => None,
    })
    .await
}

async fn shown(c: &mut Connected, text: &str) {
    c.event(|e| match e {
        EngineEvent::MessageReceived(m) if m.body.contains(text) => Some(()),
        _ => None,
    })
    .await;
}

fn id_of(view: &PmRequestsView, session: u32) -> u64 {
    view.incoming
        .iter()
        .find(|r| r.session == session)
        .expect("request")
        .id
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn friends_only_holds_messages_until_the_user_accepts_them() {
    let mut c = server(PmRule::FriendsOnly).await;
    let sid = c.server_id;
    pm(&c, GUEST, "guest one");
    pm(&c, GUEST, "guest two");
    pm(&c, ALEX, "alex one");
    let view = requests_where(&mut c, |v| {
        v.incoming.len() == 2 && v.incoming[0].messages.len() == 2
    })
    .await;
    assert_eq!(view, c.engine.pm_requests(sid));
    assert_eq!(view.incoming[0].name, "Guest");
    assert!(!view.incoming[0].chat_request);
    assert!(view.incoming[0].messages[1].body.contains("guest two"));

    // Accepting Alex stores the conversation and shows what he wrote.
    c.engine
        .pm_request_accept(sid, id_of(&view, ALEX))
        .expect("accept");
    shown(&mut c, "alex one").await;
    let accepted = c.engine.accepted_conversations().expect("accepted");
    assert!(
        accepted
            .iter()
            .any(|a| a.own_cert_hash == OWN_HASH && a.cert_hash == "aa11")
    );
    pm(&c, ALEX, "alex again");
    shown(&mut c, "alex again").await;

    // The guest has no certificate: accepted for this session only.
    c.engine
        .pm_request_accept(sid, id_of(&view, GUEST))
        .expect("accept");
    shown(&mut c, "guest two").await;
    pm(&c, GUEST, "guest three");
    shown(&mut c, "guest three").await;
    assert!(c.engine.pm_requests(sid).incoming.is_empty());
    assert!(c.engine.pm_request_accept(sid, 999).is_err());
    assert!(c.engine.pm_request_decline(sid, 999).is_err());
    assert!(c.engine.pm_request_accept(sid + 1000, 1).is_err());

    // Revoked: Alex is held again, and a decline drops him quietly.
    c.engine
        .accepted_conversation_revoke(OWN_HASH, "aa11")
        .expect("revoke");
    let list = c
        .event(|e| match e {
            EngineEvent::AcceptedConversationsChanged(list) => Some(list),
            _ => None,
        })
        .await;
    assert!(list.iter().all(|a| a.cert_hash != "aa11"));
    pm(&c, ALEX, "alex held");
    let view = requests_where(&mut c, |v| v.incoming.len() == 1).await;
    c.engine
        .pm_request_decline(sid, id_of(&view, ALEX))
        .expect("decline");
    requests_where(&mut c, |v| v.incoming.is_empty()).await;

    // Friends are always shown; writing first accepts the conversation.
    c.engine.friend_add(sid, MIA).expect("friend");
    pm(&c, MIA, "from a friend");
    shown(&mut c, "from a friend").await;
    c.engine
        .send_private_message(sid, ALEX, "hi Alex")
        .await
        .expect("send");
    c.event(|e| match e {
        EngineEvent::AcceptedConversationsChanged(list)
            if list.iter().any(|a| a.cert_hash == "aa11") =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn blocking_or_leaving_ends_open_requests() {
    let mut c = server(PmRule::FriendsOnly).await;
    let sid = c.server_id;
    pm(&c, GUEST, "guest held");
    pm(&c, ALEX, "alex held");
    requests_where(&mut c, |v| v.incoming.len() == 2).await;
    c.engine.block_session(sid, ALEX).expect("block");
    let view = requests_where(&mut c, |v| v.incoming.len() == 1).await;
    assert_eq!(view.incoming[0].session, GUEST);
    // A session-only request ends with its session.
    c.server.send(
        MessageType::UserRemove,
        &proto::UserRemove {
            session: GUEST,
            ..Default::default()
        },
    );
    requests_where(&mut c, |v| v.incoming.is_empty()).await;
    c.engine.disconnect(sid);
    assert_eq!(c.engine.pm_requests(sid), PmRequestsView::default());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chat_requests_are_held_accepted_declined_and_sent() {
    let mut c = server(PmRule::FriendsOnly).await;
    let sid = c.server_id;
    // Mumcord users' plain messages are dropped: they can send a chat request instead.
    pm(&c, MIA, "dropped");
    chat_request(&c, MIA, "  hi\n\tthere ");
    let view = requests_where(&mut c, |v| v.incoming.len() == 1).await;
    let request = &view.incoming[0];
    assert!(request.chat_request);
    assert_eq!(request.note.as_deref(), Some("hi there"));
    assert!(
        request.messages.is_empty(),
        "the plain message was not held"
    );
    // Unreadable, other data, from nobody known or from the user themself: ignored. A second
    // request of the same person too.
    from(&c, MIA, DATA_ID, b"not json".to_vec());
    from(&c, 77, DATA_ID, encode(&Wire::Accepted));
    from(&c, OWN_SESSION, DATA_ID, encode(&Wire::Accepted));
    chat_request(&c, MIA, "again");
    // The guest's request comes after all of them: once it is there, they were handled.
    chat_request(&c, GUEST, "from the guest");
    let view = requests_where(&mut c, |v| v.incoming.len() > 1).await;
    assert_eq!(view.incoming.len(), 2);
    assert_eq!(view.incoming[0].note.as_deref(), Some("hi there"));
    assert_eq!(view.incoming[1].session, GUEST);

    // Accepting tells Mia.
    c.engine.pm_request_accept(sid, request.id).expect("accept");
    let told: proto::PluginDataTransmission = c.server.expect_where(
        MessageType::PluginDataTransmission,
        |m: &proto::PluginDataTransmission| m.data_id.as_deref() == Some(DATA_ID),
    );
    assert_eq!(told.receiver_sessions, vec![MIA]);
    assert_eq!(decode(told.data()), Some(Wire::Accepted));

    // A declined sender is not heard again for a while.
    chat_request(&c, ALEX, "first");
    let view = requests_where(&mut c, |v| v.incoming.iter().any(|r| r.session == ALEX)).await;
    c.engine
        .pm_request_decline(sid, id_of(&view, ALEX))
        .expect("decline");
    requests_where(&mut c, |v| v.incoming.iter().all(|r| r.session != ALEX)).await;
    chat_request(&c, ALEX, "second");
    // Mia was accepted, so her new request is held again; it comes after Alex's.
    chat_request(&c, MIA, "once more");
    let view = requests_where(&mut c, |v| v.incoming.iter().any(|r| r.session == MIA)).await;
    assert!(view.incoming.iter().all(|r| r.session != ALEX));

    // Sending one: only to Mumcord users, once, and their acceptance shows.
    assert!(c.engine.chat_request_send(sid, ALEX, None).is_err());
    c.engine
        .chat_request_send(sid, MIA, Some(" let's\ntalk "))
        .expect("send");
    let sent: proto::PluginDataTransmission = c.server.expect_where(
        MessageType::PluginDataTransmission,
        |m: &proto::PluginDataTransmission| m.data_id.as_deref() == Some(DATA_ID),
    );
    assert_eq!(
        decode(sent.data()),
        Some(Wire::Request {
            note: Some("let's talk".into())
        })
    );
    let view = requests_where(&mut c, |v| v.sent.len() == 1).await;
    assert!(!view.sent[0].accepted);
    assert!(c.engine.chat_request_send(sid, MIA, None).is_err());
    from(&c, MIA, DATA_ID, encode(&Wire::Accepted));
    requests_where(&mut c, |v| v.sent.iter().any(|s| s.accepted)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nobody_drops_messages_and_chat_requests() {
    let mut c = server(PmRule::Nobody).await;
    let sid = c.server_id;
    pm(&c, ALEX, "never shown");
    chat_request(&c, MIA, "never held");
    // A channel message after both: once it is shown, both were handled.
    c.server.send(
        MessageType::TextMessage,
        &proto::TextMessage {
            actor: Some(ALEX),
            channel_id: vec![0],
            message: "in the channel".into(),
            ..Default::default()
        },
    );
    let body = c
        .event(|e| match e {
            EngineEvent::MessageReceived(m) => Some(m.body),
            _ => None,
        })
        .await;
    assert!(
        body.contains("in the channel"),
        "the private one was dropped"
    );
    assert_eq!(c.engine.pm_requests(sid), PmRequestsView::default());
}
