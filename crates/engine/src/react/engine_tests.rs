//! Reactions against the fake server: whom own reactions reach, the private ones that wait for
//! an offline partner, and reactions of other people arriving as plugin data.

use std::time::{Duration, Instant};

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;

use super::wire::{self, Action, Notice};
use super::{DATA_ID, ReactionView};
use crate::EngineEvent;
use crate::chat::ChatMessageView;
use crate::chat::test_support::{ExpectWhere, connect};
use crate::chat::{changes, now_millis};
use crate::history_sync::v2::refkeys::store_ref_key;
use crate::history_sync::v2::slices::Assembled;
use crate::history_sync::v2::wire::MessageRef;
use crate::msgedit::engine_tests::{hello, plugin_data, welcome};
use crate::session::ErrorKind;
use crate::test_server::{Connected, OWN_SESSION};
use mumcord_store::Conversation;

const LOBBY: u32 = 1;
const ALEX: u32 = 2;
const BEA: u32 = 3;
const CARL: u32 = 4;
const ZED: u32 = 5;
const TWIN: u32 = 6;
const LEE: u32 = 8;
const THUMBS: &str = "\u{1F44D}";
const HEART: &str = "\u{2764}\u{FE0F}";

async fn setup() -> Connected {
    let mut c = connect(welcome(), "Me").await;
    for session in [ALEX, BEA, CARL, ZED, TWIN, LEE] {
        hello(&mut c, session).await;
    }
    c
}

/// Sends what the own clicks settled to, as the sender task does once a second passed.
fn settle(c: &Connected) {
    let ctx = c.engine.session_ctx_for(c.server_id).expect("ctx");
    c.engine
        .send_due_reactions(&ctx, Instant::now() + Duration::from_secs(2));
}

/// The next reaction notice the client sent: its receivers, sorted, and the notice.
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

fn chips(views: &[ReactionView]) -> Vec<(String, u32, bool)> {
    views
        .iter()
        .map(|v| (v.emoji.clone(), v.count, v.own))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn own_reactions_show_at_once_and_reach_those_who_hold_the_channel() {
    let c = setup().await;
    let id = c.server_id;
    let message = c
        .engine
        .send_channel_message(id, LOBBY, "lunch?")
        .await
        .expect("sent");
    let shown = c
        .engine
        .message_react(id, &message.id, THUMBS, true)
        .expect("reacted");
    assert_eq!(chips(&shown), [(THUMBS.to_owned(), 1, true)]);
    settle(&c);
    let (to, notice) = sent(&c);
    // Not Zed and Lee, who are in another channel.
    assert_eq!(to, [ALEX, BEA, CARL, TWIN]);
    assert_eq!(notice.action, Action::Add);
    assert_eq!(notice.emoji, THUMBS);
    assert_eq!(notice.channel.as_deref(), Some("Lobby"));
    assert_eq!(notice.message.ts, message.sent_at);

    // The history shows the chip too.
    let history = c
        .engine
        .history_load(id, message.conversation.clone(), None, 10)
        .expect("history");
    let loaded = history.iter().find(|m| m.id == message.id).expect("loaded");
    assert_eq!(chips(&loaded.reactions), [(THUMBS.to_owned(), 1, true)]);

    let shown = c
        .engine
        .message_react(id, &message.id, THUMBS, false)
        .expect("removed");
    assert!(shown.is_empty());
    settle(&c);
    let (_, notice) = sent(&c);
    assert_eq!(notice.action, Action::Remove);

    let not_emoji = c
        .engine
        .message_react(id, &message.id, "yes", true)
        .expect_err("not an emoji");
    assert_eq!(not_emoji.kind, ErrorKind::InvalidInput);
    for unknown in ["tmp-1", "999999"] {
        let error = c
            .engine
            .message_react(id, unknown, THUMBS, true)
            .expect_err("unknown");
        assert_eq!(error.kind, ErrorKind::NotFound);
    }
    c.engine
        .delete_message(id, &message.id, None)
        .expect("deleted");
    let deleted = c
        .engine
        .message_react(id, &message.id, THUMBS, true)
        .expect_err("deleted");
    assert_eq!(deleted.kind, ErrorKind::InvalidInput);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_private_reaction_waits_for_the_partner_and_goes_out_when_they_are_back() {
    let mut c = setup().await;
    let id = c.server_id;
    let message = c
        .engine
        .send_private_message(id, BEA, "see you")
        .await
        .expect("sent");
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
        .message_react(id, &message.id, HEART, true)
        .expect("reacted");
    settle(&c);
    let (to, notice) = sent(&c);
    assert_eq!(to, [TWIN]);
    assert_eq!(notice.channel, None);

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
    settle(&c);
    let (to, notice) = sent(&c);
    assert_eq!(to, [TWIN, BEA_AGAIN]);
    assert_eq!((notice.action, notice.emoji.as_str()), (Action::Add, HEART));
    assert_eq!(notice.message.ts, message.sent_at);
}

fn notice_for(message: &ChatMessageView, channel: Option<&str>, emoji: &str) -> Notice {
    let part = channel.map_or_else(
        || message.sender_cert_hash.clone().unwrap_or_default(),
        str::to_owned,
    );
    let now = now_millis();
    Notice {
        action: Action::Add,
        channel: channel.map(str::to_owned),
        message: MessageRef {
            k: store_ref_key(
                &part,
                &message.sender_name,
                message.sender_cert_hash.as_deref(),
                &message.body,
            ),
            ts: message.sent_at,
        },
        now,
        at: now,
        emoji: emoji.to_owned(),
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

async fn reactions_of(c: &mut Connected, message_id: &str) -> Vec<ReactionView> {
    let wanted = message_id.to_owned();
    c.event(move |e| match e {
        EngineEvent::ReactionsChanged {
            message_id,
            reactions,
            ..
        } if message_id == wanted => Some(reactions),
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reactions_of_others_are_carried_out_and_junk_is_counted() {
    let mut c = setup().await;
    let id = c.server_id;
    c.server.send(
        MessageType::TextMessage,
        &proto::TextMessage {
            actor: Some(BEA),
            channel_id: vec![LOBBY],
            message: "cake in the kitchen".into(),
            ..Default::default()
        },
    );
    let bea = c
        .event(|e| match e {
            EngineEvent::MessageReceived(m) if m.body == "cake in the kitchen" => Some(*m),
            _ => None,
        })
        .await;

    send_notice(&c, ALEX, 1, &notice_for(&bea, Some("Lobby"), THUMBS));
    let shown = reactions_of(&mut c, &bea.id).await;
    assert_eq!(chips(&shown), [(THUMBS.to_owned(), 1, false)]);
    assert_eq!(shown[0].reactors[0].name, "Alex");
    assert_eq!(c.engine.reaction_refusals(id), 0);

    // An unknown session, a packet that is no slice, a document that is no notice, a word
    // instead of an emoji, a guest's private reaction, a private reaction of the own other
    // device for a chat this client does not hold; the own echo is not even counted.
    c.server.send(
        MessageType::PluginDataTransmission,
        &plugin_data(99, DATA_ID, wire::packets(1, b"x").remove(0)),
    );
    c.server.send(
        MessageType::PluginDataTransmission,
        &plugin_data(ZED, DATA_ID, vec![0xff, 0x00]),
    );
    c.server.send(
        MessageType::PluginDataTransmission,
        &plugin_data(ZED, DATA_ID, wire::packets(2, b"no notice").remove(0)),
    );
    c.server.send(
        MessageType::PluginDataTransmission,
        &plugin_data(OWN_SESSION, DATA_ID, wire::packets(3, b"echo").remove(0)),
    );
    send_notice(&c, ZED, 4, &notice_for(&bea, Some("Lobby"), "yes"));
    send_notice(&c, CARL, 5, &notice_for(&bea, None, THUMBS));
    send_notice(&c, TWIN, 6, &notice_for(&bea, None, THUMBS));
    // Handled in order: once Lee's reaction shows, all of the above was looked at.
    send_notice(&c, LEE, 7, &notice_for(&bea, Some("Lobby"), HEART));
    let shown = reactions_of(&mut c, &bea.id).await;
    assert_eq!(shown.len(), 2);
    assert_eq!(c.engine.reaction_refusals(id), 6);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_own_other_device_reacts_in_a_private_chat_this_client_holds() {
    let mut c = setup().await;
    let id = c.server_id;
    let message = c
        .engine
        .send_private_message(id, BEA, "dinner at 8")
        .await
        .expect("sent");
    let mut notice = notice_for(&message, None, HEART);
    // The key of a private message names the partner's chat, as the author sees it.
    notice.message.k = store_ref_key(
        changes::conversation_part(&Conversation::Private("bb22".into())),
        &message.sender_name,
        message.sender_cert_hash.as_deref(),
        &message.body,
    );
    send_notice(&c, TWIN, 1, &notice);
    let shown = reactions_of(&mut c, &message.id).await;
    // The other device is the user: the chip is the own one.
    assert_eq!(chips(&shown), [(HEART.to_owned(), 1, true)]);
    assert_eq!(c.engine.reaction_refusals(id), 0);
}

/// Bea's message in the Lobby, as stored here.
async fn bea_wrote(c: &mut Connected, body: &str) -> ChatMessageView {
    c.server.send(
        MessageType::TextMessage,
        &proto::TextMessage {
            actor: Some(BEA),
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_person_has_at_most_ten_different_reactions_on_a_message() {
    let c = setup().await;
    let id = c.server_id;
    let message = c
        .engine
        .send_channel_message(id, LOBBY, "vote")
        .await
        .expect("sent");
    for emoji in
        "\u{1F600}\u{1F601}\u{1F602}\u{1F923}\u{1F603}\u{1F604}\u{1F605}\u{1F606}\u{1F609}\u{1F60A}"
            .chars()
    {
        c.engine
            .message_react(id, &message.id, &emoji.to_string(), true)
            .expect("within the limit");
    }
    let error = c
        .engine
        .message_react(id, &message.id, "\u{1F60B}", true)
        .expect_err("over the limit");
    assert_eq!(error.kind, ErrorKind::InvalidInput);
    // Clicking an emoji that is already on does not count twice.
    let shown = c
        .engine
        .message_react(id, &message.id, "\u{1F600}", true)
        .expect("unchanged");
    assert_eq!(shown.len(), 10);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guest_reacts_under_its_name() {
    let mut welcome = welcome();
    welcome.own_hash = None;
    let mut c = connect(welcome, "Me").await;
    hello(&mut c, ALEX).await;
    let id = c.server_id;
    let message = c
        .engine
        .send_channel_message(id, LOBBY, "hi")
        .await
        .expect("sent");
    let shown = c
        .engine
        .message_react(id, &message.id, THUMBS, true)
        .expect("reacted");
    assert_eq!(chips(&shown), [(THUMBS.to_owned(), 1, true)]);
    assert_eq!(shown[0].reactors[0].name, "Me");
    settle(&c);
    let (to, notice) = sent(&c);
    assert_eq!(to, [ALEX]);
    assert_eq!(notice.emoji, THUMBS);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_partner_reacts_in_a_private_chat_once() {
    let mut c = setup().await;
    let id = c.server_id;
    let message = c
        .engine
        .send_private_message(id, BEA, "lunch?")
        .await
        .expect("sent");
    let mut notice = notice_for(&message, None, HEART);
    notice.message.k = store_ref_key(
        changes::conversation_part(&Conversation::Private("bb22".into())),
        &message.sender_name,
        message.sender_cert_hash.as_deref(),
        &message.body,
    );
    send_notice(&c, BEA, 1, &notice);
    let shown = reactions_of(&mut c, &message.id).await;
    assert_eq!(chips(&shown), [(HEART.to_owned(), 1, false)]);
    // The same reaction again changes nothing.
    send_notice(&c, BEA, 2, &notice);
    let mut thumbs = notice.clone();
    thumbs.emoji = THUMBS.into();
    send_notice(&c, TWIN, 1, &thumbs);
    let shown = reactions_of(&mut c, &message.id).await;
    assert_eq!(shown.len(), 2);
    assert_eq!(c.engine.reaction_refusals(id), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reactions_from_history_records_are_named_and_marked_second_hand() {
    use super::{Holder, ReactionRecord};
    use mumcord_store::ReactionSource;

    let mut c = setup().await;
    let id = c.server_id;
    let bea = bea_wrote(&mut c, "pizza tonight").await;
    let key = store_ref_key("Lobby", "Bea", Some("bb22"), "pizza tonight");
    let holder = Holder {
        cert: "bb22",
        name: "Bea",
    };
    let record = |by, emoji| ReactionRecord {
        channel_key: "Lobby",
        ref_key: key,
        sent_at: bea.sent_at,
        at: now_millis(),
        by,
        emoji,
        on: true,
    };
    let carry = |record: &ReactionRecord<'_>| {
        c.engine
            .carry_out_reaction_record(id, &holder, record, now_millis())
    };
    // Bea's own reaction is first-hand; Alex's comes second-hand, named as he is online; a
    // stranger is named by the start of the certificate.
    assert_eq!(
        carry(&record("bb22", THUMBS)),
        Ok(Some(ReactionSource::FirstHand))
    );
    assert_eq!(
        carry(&record("AA11", HEART)),
        Ok(Some(ReactionSource::SecondHand))
    );
    assert_eq!(
        carry(&record("0123456789abcdef", HEART)),
        Ok(Some(ReactionSource::SecondHand))
    );
    assert_eq!(carry(&record("bb22", THUMBS)), Ok(None));
    assert!(carry(&record("bb22", "no")).is_err());
    let history = c
        .engine
        .history_load(id, bea.conversation.clone(), None, 10)
        .expect("history");
    let chips_now = &history
        .iter()
        .find(|m| m.id == bea.id)
        .expect("bea")
        .reactions;
    let mut names: Vec<String> = chips_now
        .iter()
        .flat_map(|chip| chip.reactors.iter().map(|r| r.name.clone()))
        .collect();
    names.sort();
    assert_eq!(names, ["01234567", "Alex", "Bea"]);
    let heart = chips_now
        .iter()
        .find(|chip| chip.emoji == HEART)
        .expect("heart");
    assert_eq!(heart.reporters, ["Bea"]);
}
