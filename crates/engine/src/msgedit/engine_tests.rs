//! Change notices against the fake server: whom own notices reach, the private changes that
//! wait for an offline partner, changes of unstored messages, and notices of other people
//! arriving as plugin data.

use std::time::Instant;

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;

use super::wire::{self, Change, Notice};
use super::{DATA_ID, READY_AFTER};
use crate::EngineEvent;
use crate::chat::now_millis;
use crate::chat::test_support::{ExpectWhere, connect};
use crate::history_sync::v2::refkeys::store_ref_key;
use crate::history_sync::v2::slices::Assembled;
use crate::history_sync::v2::wire::MessageRef;
use crate::session::ErrorKind;
use crate::test_server::{Connected, OWN_SESSION, Welcome};

const LOBBY: u32 = 1;
const OTHER: u32 = 2;
const GONE: u32 = 3;
/// Mumcord user in the Lobby.
const ALEX: u32 = 2;
/// Mumcord user in the Lobby, the partner of private chats.
const BEA: u32 = 3;
/// Mumcord guest (no certificate) in the Lobby.
const CARL: u32 = 4;
/// Mumcord user in another channel.
const ZED: u32 = 5;
/// The user's own other device, in another channel.
const TWIN: u32 = 6;
/// In the Lobby, without Mumcord.
const DORA: u32 = 7;
/// Mumcord user in another channel who listens to the Lobby.
const LEE: u32 = 8;
const OWN_HASH: &str = "00ff00ff";

pub(crate) fn welcome() -> Welcome {
    Welcome::default()
        .channel(LOBBY, 0, "Lobby")
        .channel(OTHER, 0, "Other")
        .channel(GONE, 0, "Gone")
        .user(ALEX, "Alex", LOBBY, Some("aa11"))
        .user(BEA, "Bea", LOBBY, Some("bb22"))
        .user(CARL, "Carl", LOBBY, None)
        .user(ZED, "Zed", OTHER, Some("dd44"))
        .user(TWIN, "Me", OTHER, Some(OWN_HASH))
        .user(DORA, "Dora", LOBBY, Some("ee55"))
        .user(LEE, "Lee", OTHER, Some("ff66"))
}

pub(crate) fn plugin_data(
    sender: u32,
    data_id: &str,
    data: Vec<u8>,
) -> proto::PluginDataTransmission {
    proto::PluginDataTransmission {
        sender_session: Some(sender),
        receiver_sessions: vec![OWN_SESSION],
        data: Some(data),
        data_id: Some(data_id.into()),
    }
}

/// `session` announces itself as a Mumcord client; returns once the engine knows it.
pub(crate) async fn hello(c: &mut Connected, session: u32) {
    c.server.send(
        MessageType::PluginDataTransmission,
        &plugin_data(
            session,
            crate::mumcord::DATA_ID,
            crate::mumcord::encode(false),
        ),
    );
    c.event(|e| match e {
        EngineEvent::UserUpserted(u) if u.session == session && u.mumcord_features.is_some() => {
            Some(())
        }
        _ => None,
    })
    .await;
}

/// Connected with everyone but Dora known as a Mumcord client, Lee listening to the Lobby,
/// and the own notices no longer held back for the hellos of the others.
async fn setup() -> Connected {
    let mut c = connect(welcome(), "Me").await;
    for session in [ALEX, BEA, CARL, ZED, TWIN, LEE] {
        hello(&mut c, session).await;
    }
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(LEE),
            listening_channel_add: vec![LOBBY],
            ..Default::default()
        },
    );
    c.event(|e| match e {
        EngineEvent::UserUpserted(u) if u.session == LEE && !u.listening_channel_ids.is_empty() => {
            Some(())
        }
        _ => None,
    })
    .await;
    let ctx = c.engine.session_ctx_for(c.server_id).expect("ctx");
    c.engine
        .send_due_changes(&ctx, Instant::now() + READY_AFTER);
    assert!(c.engine.message_changes().is_ready(c.server_id));
    c
}

/// The next change notice the client sent: its receivers, sorted, and the notice.
fn sent(c: &Connected) -> (Vec<u32>, Notice) {
    let data = c
        .server
        .expect_where::<proto::PluginDataTransmission>(MessageType::PluginDataTransmission, |d| {
            d.data_id.as_deref() == Some(DATA_ID)
        });
    let slice = wire::decode_packet(data.data()).expect("a slice");
    let Assembled::Document(document) = wire::SLICES.assembler().push(OWN_SESSION, slice) else {
        panic!("a notice in one packet");
    };
    let mut to = data.receiver_sessions.clone();
    to.sort_unstable();
    (to, wire::decode(&document).expect("a notice"))
}

fn edited_body(notice: &Notice) -> &str {
    match &notice.change {
        Change::Edit { body } => body,
        Change::Delete => panic!("an edit"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn own_channel_changes_reach_only_mumcord_clients_that_hold_the_channel() {
    let c = setup().await;
    let id = c.server_id;
    let message = c
        .engine
        .send_channel_message(id, LOBBY, "hello")
        .await
        .expect("sent");
    c.engine
        .edit_message(id, &message.id, "hello again", None)
        .expect("edited");
    let (to, notice) = sent(&c);
    // Not Dora (no Mumcord), not Zed (elsewhere); Lee listens, the twin is the own device.
    assert_eq!(to, [ALEX, BEA, CARL, TWIN, LEE]);
    assert_eq!(notice.channel.as_deref(), Some("Lobby"));
    assert_eq!(edited_body(&notice), "hello again");
    assert_eq!(notice.rev, 1);
    assert_eq!(notice.message.ts, message.sent_at);

    c.engine
        .delete_message(id, &message.id, None)
        .expect("deleted");
    let (to, notice) = sent(&c);
    assert_eq!(to, [ALEX, BEA, CARL, TWIN, LEE]);
    assert_eq!(notice.change, Change::Delete);
    assert_eq!(notice.rev, 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_in_a_channel_that_is_gone_reaches_nobody() {
    let mut c = setup().await;
    let id = c.server_id;
    let gone = c
        .engine
        .send_channel_message(id, GONE, "bye")
        .await
        .expect("sent");
    let lobby = c
        .engine
        .send_channel_message(id, LOBBY, "hi")
        .await
        .expect("sent");
    c.server.send(
        MessageType::ChannelRemove,
        &proto::ChannelRemove { channel_id: GONE },
    );
    c.event(|e| matches!(e, EngineEvent::ChannelRemoved(GONE)).then_some(()))
        .await;
    let change = c
        .engine
        .edit_message(id, &gone.id, "bye all", None)
        .expect("edited here all the same");
    assert_eq!(change.body, "bye all");
    c.engine
        .edit_message(id, &lobby.id, "hi all", None)
        .expect("edited");
    // The next notice is the one of the Lobby: the other went to nobody, not even the twin.
    let (_, notice) = sent(&c);
    assert_eq!(notice.channel.as_deref(), Some("Lobby"));
    assert_eq!(edited_body(&notice), "hi all");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_private_change_waits_for_the_partner_and_goes_out_when_they_are_back() {
    let mut c = setup().await;
    let id = c.server_id;
    let message = c
        .engine
        .send_private_message(id, BEA, "secret")
        .await
        .expect("sent");
    c.engine
        .edit_message(id, &message.id, "secret plan", None)
        .expect("edited");
    let (to, notice) = sent(&c);
    assert_eq!(to, [BEA, TWIN]);
    assert_eq!(notice.channel, None);
    assert_eq!(edited_body(&notice), "secret plan");

    c.server.send(
        MessageType::UserRemove,
        &proto::UserRemove {
            session: BEA,
            ..Default::default()
        },
    );
    c.event(|e| match e {
        EngineEvent::UserRemoved { session, .. } if session == BEA => Some(()),
        _ => None,
    })
    .await;
    c.engine
        .delete_message(id, &message.id, None)
        .expect("deleted");
    // Only the own other device gets it now; the partner's copy waits.
    let (to, notice) = sent(&c);
    assert_eq!(to, [TWIN]);
    assert_eq!(notice.change, Change::Delete);

    const BEA_AGAIN: u32 = 9;
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(BEA_AGAIN),
            name: Some("Bea".into()),
            channel_id: Some(LOBBY),
            hash: Some("bb22".into()),
            ..Default::default()
        },
    );
    hello(&mut c, BEA_AGAIN).await;
    let (to, notice) = sent(&c);
    assert_eq!(to, [TWIN, BEA_AGAIN]);
    assert_eq!(notice.change, Change::Delete);
    assert_eq!(notice.message.ts, message.sent_at);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_to_a_guest_is_changed_for_this_connection_only() {
    let mut c = setup().await;
    let id = c.server_id;
    let message = c
        .engine
        .send_private_message(id, CARL, "psst")
        .await
        .expect("sent");
    assert!(message.id.starts_with("tmp-"), "not stored: {}", message.id);

    let change = c
        .engine
        .edit_message(id, &message.id, "psst, Carl", Some("psst"))
        .expect("edited");
    assert_eq!(change.message_id, message.id);
    assert_eq!(change.body, "psst, Carl");
    let (to, notice) = sent(&c);
    assert_eq!(to, [CARL, TWIN]);
    assert_eq!(notice.channel, None);
    assert_eq!(edited_body(&notice), "psst, Carl");
    assert_eq!(notice.rev, 1);
    assert_eq!(notice.quote_keys.len(), 1);

    // The same text again changes nothing and sends nothing (FR-21.8).
    let same = c
        .engine
        .edit_message(id, &message.id, "psst, Carl", None)
        .expect("unchanged");
    assert_eq!(same.body, "psst, Carl");

    c.engine
        .delete_message(id, &message.id, None)
        .expect("deleted");
    let (to, notice) = sent(&c);
    assert_eq!(to, [CARL, TWIN]);
    assert_eq!(notice.change, Change::Delete);
    assert_eq!(notice.rev, 2);

    let unknown = c
        .engine
        .edit_message(id, "tmp-999999", "x", None)
        .expect_err("unknown");
    assert_eq!(unknown.kind, ErrorKind::NotFound);

    // A guest's message to the user is not the user's to change.
    c.server.send(
        MessageType::TextMessage,
        &proto::TextMessage {
            actor: Some(CARL),
            session: vec![OWN_SESSION],
            message: "hi there".into(),
            ..Default::default()
        },
    );
    let theirs = c
        .event(|e| match e {
            EngineEvent::MessageReceived(m) if m.body == "hi there" => Some(m),
            _ => None,
        })
        .await;
    let denied = c
        .engine
        .delete_message(id, &theirs.id, None)
        .expect_err("not own");
    assert_eq!(denied.kind, ErrorKind::PermissionDenied);
}

/// A channel message of `sender` (name, certificate) in the Lobby, as stored here.
async fn written_in_lobby(
    c: &mut Connected,
    sender: u32,
    body: &str,
) -> crate::chat::ChatMessageView {
    c.server.send(
        MessageType::TextMessage,
        &proto::TextMessage {
            actor: Some(sender),
            channel_id: vec![LOBBY],
            message: body.into(),
            ..Default::default()
        },
    );
    let wanted = body.to_owned();
    c.event(move |e| match e {
        EngineEvent::MessageReceived(m) if m.body == wanted => Some(*m),
        _ => None,
    })
    .await
}

fn notice_for(message: &crate::chat::ChatMessageView, change: Change, rev: u32) -> Notice {
    let now = now_millis();
    Notice {
        change,
        channel: Some("Lobby".into()),
        message: MessageRef {
            k: store_ref_key(
                "Lobby",
                &message.sender_name,
                message.sender_cert_hash.as_deref(),
                &message.body,
            ),
            ts: message.sent_at,
        },
        now,
        at: now,
        rev,
        quote_keys: Vec::new(),
    }
}

fn send_notice(c: &Connected, sender: u32, document: u32, notice: &Notice) {
    let bytes = wire::encode(notice).expect("encoded");
    for packet in wire::packets(document, &bytes) {
        c.server.send(
            MessageType::PluginDataTransmission,
            &plugin_data(sender, DATA_ID, packet),
        );
    }
}

async fn changed(c: &mut Connected, message_id: &str) -> crate::chat::changes::MessageChange {
    let wanted = message_id.to_owned();
    c.event(move |e| match e {
        EngineEvent::MessageChanged { change, .. } if change.message_id == wanted => Some(change),
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn notices_of_others_are_carried_out_within_their_rate_limit_and_junk_is_counted() {
    let mut c = setup().await;
    let id = c.server_id;
    let alex = written_in_lobby(&mut c, ALEX, "first draft").await;
    let bea = written_in_lobby(&mut c, BEA, "bea writes").await;

    send_notice(
        &c,
        ALEX,
        1,
        &notice_for(
            &alex,
            Change::Edit {
                body: "edit 1".into(),
            },
            1,
        ),
    );
    assert_eq!(changed(&mut c, &alex.id).await.body, "edit 1");
    assert_eq!(c.engine.message_change_refusals(id), 0);

    // An unknown session, a packet that is no slice, a document that is no notice, and the
    // own session's echo, which is not even counted.
    c.server.send(
        MessageType::PluginDataTransmission,
        &plugin_data(99, DATA_ID, wire::packets(2, b"x").remove(0)),
    );
    c.server.send(
        MessageType::PluginDataTransmission,
        &plugin_data(ZED, DATA_ID, vec![0xff, 0x00, 0x01]),
    );
    c.server.send(
        MessageType::PluginDataTransmission,
        &plugin_data(ZED, DATA_ID, wire::packets(3, b"no notice").remove(0)),
    );
    c.server.send(
        MessageType::PluginDataTransmission,
        &plugin_data(OWN_SESSION, DATA_ID, wire::packets(4, b"echo").remove(0)),
    );
    // Fifteen more edits at once: the burst of ten is used up long before the last.
    for rev in 2..=16 {
        send_notice(
            &c,
            ALEX,
            10 + rev,
            &notice_for(
                &alex,
                Change::Edit {
                    body: format!("edit {rev}"),
                },
                rev,
            ),
        );
    }
    // Plugin data is handled in order: once Bea's deletion is carried out, so is all above.
    send_notice(&c, BEA, 1, &notice_for(&bea, Change::Delete, 1));
    assert!(changed(&mut c, &bea.id).await.deleted_at.is_some());

    let refused = c.engine.message_change_refusals(id);
    assert!(refused >= 3 + 4, "refused {refused}");
    let history = c
        .engine
        .history_load(id, alex.conversation.clone(), None, 50)
        .expect("history");
    let now = history.iter().find(|m| m.id == alex.id).expect("alex");
    assert_ne!(now.body, "edit 16");
    assert!(now.body.starts_with("edit "));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_history_a_channel_message_is_changed_for_this_connection_only() {
    let c = setup().await;
    let id = c.server_id;
    c.engine.set_save_history(id, false).expect("history off");
    let message = c
        .engine
        .send_channel_message(id, LOBBY, "draft")
        .await
        .expect("sent");
    assert!(message.id.starts_with("tmp-"), "not stored: {}", message.id);
    c.engine
        .edit_message(id, &message.id, "draft 1", None)
        .expect("edited");
    let (to, notice) = sent(&c);
    assert_eq!(to, [ALEX, BEA, CARL, TWIN, LEE]);
    assert_eq!(notice.channel.as_deref(), Some("Lobby"));
    assert_eq!(edited_body(&notice), "draft 1");
    // Receivers take at most a hundred revisions of one message.
    for rev in 2..=wire::MAX_REVISION {
        c.engine
            .edit_message(id, &message.id, &format!("draft {rev}"), None)
            .expect("edited");
    }
    let error = c
        .engine
        .edit_message(id, &message.id, "one more", None)
        .expect_err("too often");
    assert_eq!(error.kind, ErrorKind::InvalidInput);
}
