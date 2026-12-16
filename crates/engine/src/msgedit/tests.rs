//! The rules of change notices without a server: who may change a message, what is refused,
//! and what becomes of own changes that could not be sent.

use std::time::{Duration, Instant};

use mumcord_store::{
    Conversation, NewChatMessage, NewIdentity, NewServer, PendingKind, ServerId, StoredMessage,
    UnixMillis,
};

use super::receive::{Verdict, Who, Why, authors_copy, edited_body};
use super::wire::{Change, Notice};
use super::{Connection, Entry, Outgoing};
use crate::chat::changes::{
    self, EDIT_LIMIT_MS, EDIT_TOLERANCE_MS, MessageChange, PendingChangeState, Refusal,
};
use crate::chat::now_millis;
use crate::history_sync::images;
use crate::history_sync::v2::refkeys::store_ref_key;
use crate::history_sync::v2::wire::MessageRef;
use crate::session::{ConversationRef, Engine, EngineEvent, EventReceiver, lock};

/// The user of the client under test.
const OWN: &str = "bb22";
/// Alex, who wrote the messages.
const ALEX: &str = "aa11";
/// Someone else.
const CARL: &str = "cc33";
const MINUTE: UnixMillis = 60 * 1000;

struct Fixture {
    dir: tempfile::TempDir,
    engine: Engine,
    events: EventReceiver,
    server: ServerId,
}

fn engine_in(dir: &std::path::Path) -> (Engine, EventReceiver) {
    Engine::new(
        dir,
        crate::SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
    )
    .expect("engine")
}

/// An engine with one saved server and the identity `OWN`. It is not connected; the tests
/// open the state of a connection where a rule needs one.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let (engine, events) = engine_in(dir.path());
    let server = {
        let handle = engine.store_handle();
        let store = lock(&handle);
        store
            .add_identity(&NewIdentity {
                label: "Me".into(),
                cert_name: "Me".into(),
                cert_hash: OWN.into(),
                added_at: 0,
            })
            .expect("identity");
        store
            .add_server(&NewServer {
                label: "Test".into(),
                address: "localhost".into(),
                port: 64738,
                username: "Me".into(),
                save_history: true,
                identity_id: None,
            })
            .expect("server")
            .id
    };
    Fixture {
        dir,
        engine,
        events,
        server,
    }
}

fn lobby() -> Conversation {
    Conversation::Channel("Lobby".into())
}

fn who(session: u32, cert: Option<&str>) -> Who {
    Who {
        session,
        cert: cert.map(str::to_owned),
        own_cert: Some(OWN.to_owned()),
    }
}

/// The notice the author of a message sends for it: `body` edits, `None` deletes.
fn notice(
    conversation: &Conversation,
    name: &str,
    cert: Option<&str>,
    original: &str,
    sent_at: UnixMillis,
    body: Option<&str>,
    rev: u32,
) -> Notice {
    let now = now_millis();
    Notice {
        change: match body {
            Some(body) => Change::Edit {
                body: body.to_owned(),
            },
            None => Change::Delete,
        },
        channel: match conversation {
            Conversation::Channel(key) => Some(key.clone()),
            Conversation::Private(_) => None,
        },
        message: MessageRef {
            k: store_ref_key(
                changes::conversation_part(conversation),
                name,
                cert,
                original,
            ),
            ts: sent_at,
        },
        now,
        at: now,
        rev,
        quote_keys: vec![[5; 16]],
    }
}

impl Fixture {
    fn insert(
        &self,
        conversation: Conversation,
        name: &str,
        cert: Option<&str>,
        sent_at: UnixMillis,
        body: &str,
    ) -> i64 {
        lock(&self.engine.store_handle())
            .insert_message(
                self.server,
                &NewChatMessage {
                    conversation,
                    sender_name: name.into(),
                    sender_cert_hash: cert.map(Into::into),
                    sent_at,
                    body: body.into(),
                },
            )
            .expect("insert")
            .expect("id")
    }

    /// A message Alex wrote in the Lobby `age` ago.
    fn alex_wrote(&self, body: &str, age: UnixMillis) -> (i64, UnixMillis) {
        let sent_at = now_millis() - age;
        (
            self.insert(lobby(), "Alex", Some(ALEX), sent_at, body),
            sent_at,
        )
    }

    fn stored(&self, id: i64) -> StoredMessage {
        lock(&self.engine.store_handle())
            .message_for_change(self.server, id)
            .expect("read")
            .expect("row")
    }

    fn receive(&self, who: &Who, notice: &Notice) -> Verdict {
        self.engine
            .carry_out_notice(self.server, who, notice, now_millis())
    }

    /// The changes announced since the last call.
    fn changed(&mut self) -> Vec<MessageChange> {
        let mut changes = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            match event {
                EngineEvent::MessageChanged { change, .. } => changes.push(change),
                // A change of someone else's message must never look like a new message.
                EngineEvent::MessageReceived(_) | EngineEvent::UnreadChanged(_) => {
                    panic!("a change notified")
                }
                _ => {}
            }
        }
        changes
    }
}

#[tokio::test]
async fn the_authors_edit_and_deletion_are_carried_out() {
    let mut f = fixture();
    let (id, sent_at) = f.alex_wrote("crahs", 90_000);
    let alex = who(4, Some(ALEX));
    let edit = notice(
        &lobby(),
        "Alex",
        Some(ALEX),
        "crahs",
        sent_at,
        Some("crash"),
        1,
    );
    assert_eq!(f.receive(&alex, &edit), Verdict::Applied);
    let stored = f.stored(id);
    assert_eq!(stored.message.body, "crash");
    assert_eq!(stored.change.edit_rev, 1);
    assert_eq!(stored.change.quote_keys, [[5; 16]]);
    let changes = f.changed();
    assert_eq!(changes.len(), 1);
    assert_eq!(
        (changes[0].body.as_str(), changes[0].pending.clone()),
        ("crash", None)
    );
    assert!(changes[0].edited_at.is_some());
    // The deletion still names the text as originally sent (FR-21.12).
    let deletion = notice(&lobby(), "Alex", Some(ALEX), "crahs", sent_at, None, 2);
    assert_eq!(f.receive(&alex, &deletion), Verdict::Applied);
    let stored = f.stored(id);
    assert_eq!(stored.message.body, "");
    assert!(stored.change.deleted_at.is_some());
    assert_eq!(f.changed().len(), 1);
    // A deletion is final: nothing more is taken (FR-21.18).
    assert_eq!(
        f.receive(&alex, &deletion),
        Verdict::Refused(Why::Rule(Refusal::Deleted))
    );
    let again = notice(
        &lobby(),
        "Alex",
        Some(ALEX),
        "crahs",
        sent_at,
        Some("back"),
        3,
    );
    assert_eq!(
        f.receive(&alex, &again),
        Verdict::Refused(Why::Rule(Refusal::Deleted))
    );
    assert!(f.changed().is_empty());
}

#[tokio::test]
async fn a_notice_for_another_persons_message_is_refused() {
    let mut f = fixture();
    let (id, sent_at) = f.alex_wrote("what I said", 5_000);
    // Carl sends exactly what Alex's client would send, from his own session.
    for body in [Some("what Carl says I said"), None] {
        let forged = notice(
            &lobby(),
            "Alex",
            Some(ALEX),
            "what I said",
            sent_at,
            body,
            1,
        );
        assert_eq!(
            f.receive(&who(9, Some(CARL)), &forged),
            Verdict::Refused(Why::NotAuthor)
        );
        // So does a session without any certificate.
        assert_eq!(
            f.receive(&who(9, None), &forged),
            Verdict::Refused(Why::NotAuthor)
        );
    }
    let stored = f.stored(id);
    assert_eq!(stored.message.body, "what I said");
    assert_eq!(
        (stored.change.edit_rev, stored.change.deleted_at),
        (0, None)
    );
    assert!(f.changed().is_empty());
}

#[test]
fn the_sender_check_never_returns_a_message_someone_else_wrote() {
    let message = |id, cert: &str, sent_at| StoredMessage {
        server_id: 1,
        message: mumcord_store::ChatMessage {
            id,
            conversation: lobby(),
            sender_name: "x".into(),
            sender_cert_hash: Some(cert.into()),
            sent_at,
            body: "same words".into(),
        },
        ref_key: None,
        orig_ref_key: None,
        synced: false,
        change: Default::default(),
    };
    assert_eq!(
        authors_copy(Vec::new(), Some(ALEX), 1_000),
        Err(Verdict::NotHeld)
    );
    // Two people wrote the same words at the same time: each can only reach the own copy.
    let both = || vec![message(1, ALEX, 1_000), message(2, CARL, 1_001)];
    let found = |cert| authors_copy(both(), cert, 1_000).map(|m| m.message.id);
    assert_eq!(found(Some(ALEX)), Ok(1));
    assert_eq!(found(Some(CARL)), Ok(2));
    let refused = Err(Verdict::Refused(Why::NotAuthor));
    assert_eq!(found(Some("dd44")), refused);
    assert_eq!(found(None), refused);
}

#[tokio::test]
async fn a_message_this_client_does_not_hold_is_not_an_error() {
    let f = fixture();
    let unknown = notice(
        &lobby(),
        "Alex",
        Some(ALEX),
        "never seen",
        now_millis(),
        None,
        1,
    );
    assert_eq!(f.receive(&who(4, Some(ALEX)), &unknown), Verdict::NotHeld);
}

#[tokio::test]
async fn clocks_that_disagree_still_find_the_message() {
    let f = fixture();
    let (id, _) = f.alex_wrote("hello", 93_000);
    // Alex's clock is an hour ahead; the message is 93 seconds old on both.
    let ahead = now_millis() + 60 * MINUTE;
    let mut edit = notice(
        &lobby(),
        "Alex",
        Some(ALEX),
        "hello",
        ahead - 93_000,
        Some("hi"),
        1,
    );
    edit.now = ahead;
    edit.at = ahead;
    assert_eq!(f.receive(&who(4, Some(ALEX)), &edit), Verdict::Applied);
    assert_eq!(f.stored(id).message.body, "hi");
}

#[tokio::test]
async fn receivers_take_edits_for_24_hours_and_five_minutes_and_deletions_always() {
    let f = fixture();
    let alex = who(4, Some(ALEX));
    let (late, late_at) = f.alex_wrote("too old", EDIT_LIMIT_MS + EDIT_TOLERANCE_MS + MINUTE);
    let (just, just_at) = f.alex_wrote("just in time", EDIT_LIMIT_MS + EDIT_TOLERANCE_MS - MINUTE);
    let edit = notice(
        &lobby(),
        "Alex",
        Some(ALEX),
        "too old",
        late_at,
        Some("new"),
        1,
    );
    assert_eq!(
        f.receive(&alex, &edit),
        Verdict::Refused(Why::Rule(Refusal::TooOld))
    );
    assert_eq!(f.stored(late).message.body, "too old");
    let edit = notice(
        &lobby(),
        "Alex",
        Some(ALEX),
        "just in time",
        just_at,
        Some("new"),
        1,
    );
    assert_eq!(f.receive(&alex, &edit), Verdict::Applied);
    assert_eq!(f.stored(just).message.body, "new");
    // Taking something back is always possible (FR-21.3).
    let deletion = notice(&lobby(), "Alex", Some(ALEX), "too old", late_at, None, 1);
    assert_eq!(f.receive(&alex, &deletion), Verdict::Applied);
    assert!(f.stored(late).change.deleted_at.is_some());
}

#[tokio::test]
async fn only_a_newer_revision_is_taken_and_at_most_a_hundred() {
    let f = fixture();
    let alex = who(4, Some(ALEX));
    let (id, sent_at) = f.alex_wrote("v0", 5_000);
    let edit = |body, rev| notice(&lobby(), "Alex", Some(ALEX), "v0", sent_at, Some(body), rev);
    assert_eq!(f.receive(&alex, &edit("v2", 2)), Verdict::Applied);
    let stale = Verdict::Refused(Why::Rule(Refusal::StaleRevision));
    assert_eq!(f.receive(&alex, &edit("v1", 1)), stale);
    // The same revision made earlier loses the tie (FR-21.23).
    let mut earlier = edit("v2 from before", 2);
    earlier.at -= 10_000;
    assert_eq!(f.receive(&alex, &earlier), stale);
    assert_eq!(f.stored(id).message.body, "v2");
    assert_eq!(
        f.receive(&alex, &edit("v0", 0)),
        Verdict::Refused(Why::Revision)
    );
    assert_eq!(
        f.receive(&alex, &edit("v101", 101)),
        Verdict::Refused(Why::Revision)
    );
    assert_eq!(f.receive(&alex, &edit("v100", 100)), Verdict::Applied);
    assert_eq!(f.stored(id).message.body, "v100");
}

#[tokio::test]
async fn two_devices_that_edit_at_once_end_with_the_same_text() {
    // FR-21.23: on the same revision the later change time wins, whichever arrives first.
    let alex = who(4, Some(ALEX));
    let mut bodies = Vec::new();
    for order in [[0, 1], [1, 0]] {
        let f = fixture();
        let (id, sent_at) = f.alex_wrote("v0", 5_000);
        let mut edits = [
            notice(
                &lobby(),
                "Alex",
                Some(ALEX),
                "v0",
                sent_at,
                Some("from the laptop"),
                1,
            ),
            notice(
                &lobby(),
                "Alex",
                Some(ALEX),
                "v0",
                sent_at,
                Some("from the phone"),
                1,
            ),
        ];
        edits[0].at -= 500;
        for index in order {
            f.receive(&alex, &edits[index]);
        }
        bodies.push(f.stored(id).message.body);
    }
    assert_eq!(bodies, ["from the phone", "from the phone"]);
}

#[tokio::test]
async fn the_new_text_is_sanitized_and_kept_within_its_limits() {
    let f = fixture();
    let alex = who(4, Some(ALEX));
    let (id, sent_at) = f.alex_wrote("plain", 5_000);
    let edit = |body, rev| {
        notice(
            &lobby(),
            "Alex",
            Some(ALEX),
            "plain",
            sent_at,
            Some(body),
            rev,
        )
    };
    let hostile = "bold <b>text</b><script>alert(1)</script><img src=x onerror=alert(1)>";
    assert_eq!(
        f.receive(&alex, &edit(hostile, 1)),
        Verdict::Refused(Why::Attachments)
    );
    let script = "bold <b>text</b><script>alert(1)</script>";
    assert_eq!(f.receive(&alex, &edit(script, 1)), Verdict::Applied);
    let body = f.stored(id).message.body;
    assert!(body.contains("<b>text</b>") && !body.contains("script"));
    assert_eq!(
        f.receive(&alex, &edit("   ", 2)),
        Verdict::Refused(Why::Rule(Refusal::Empty))
    );
    let large = "x".repeat(crate::history_sync::MAX_BODY + 1);
    assert_eq!(
        f.receive(&alex, &edit(&large, 2)),
        Verdict::Refused(Why::Rule(Refusal::TooLarge))
    );
}

#[test]
fn an_edit_changes_the_text_and_never_the_pictures_or_the_file_card() {
    let picture = format!("<img src=\"data:image/png;base64,{}\">", images::TEST_PNG);
    let old = format!("{picture} old caption");
    let reference = images::to_references(&old, |_, _| true).0;
    // The notice names the picture; the receiver puts its own copy back.
    let new = reference.replace("old caption", "new caption");
    assert!(!new.contains("base64"));
    assert_eq!(
        edited_body(&new, &old, 0),
        Ok(format!("{picture} new caption"))
    );
    // Without the picture, with a second one, or with picture data of the sender's choosing.
    assert_eq!(edited_body("new caption", &old, 0), Err(Why::Attachments));
    let twice = format!("{new} {}", new.replace("new caption", ""));
    assert_eq!(edited_body(&twice, &old, 0), Err(Why::Attachments));
    assert_eq!(
        edited_body(&format!("{picture} sneaked in"), "old caption", 0),
        Err(Why::Attachments)
    );
    let remote = "<img src=\"https://example.org/a.png\"> caption";
    assert_eq!(edited_body(remote, "caption", 0), Err(Why::Attachments));
    // Plain text stays plain text.
    assert_eq!(edited_body("new", "old", 0), Ok("new".to_owned()));
}

#[tokio::test]
async fn a_guest_changes_only_what_the_same_session_sent() {
    let mut f = fixture();
    f.engine.message_changes().open_for_test(f.server);
    let sent_at = now_millis() - 5_000;
    let id = f.insert(lobby(), "Gast", None, sent_at, "from a guest");
    let entry = |id: String, session| {
        Entry::new(
            id,
            ConversationRef::Channel { channel_id: 1 },
            lobby(),
            "Gast",
            None,
            Some(session),
            sent_at,
            "from a guest",
            false,
        )
    };
    f.engine
        .message_changes()
        .record(f.server, entry(id.to_string(), 7));
    let edit = |body, rev| {
        notice(
            &lobby(),
            "Gast",
            None,
            "from a guest",
            sent_at,
            Some(body),
            rev,
        )
    };
    // Another guest, also one with the same name, and a person with a certificate.
    assert_eq!(
        f.receive(&who(8, None), &edit("forged", 1)),
        Verdict::Refused(Why::NotAuthor)
    );
    assert_eq!(
        f.receive(&who(8, Some(CARL)), &edit("forged", 1)),
        Verdict::Refused(Why::NotAuthor)
    );
    assert_eq!(f.stored(id).message.body, "from a guest");
    // The session that sent it.
    assert_eq!(
        f.receive(&who(7, None), &edit("edited", 1)),
        Verdict::Applied
    );
    assert_eq!(f.stored(id).message.body, "edited");
    assert_eq!(f.changed().len(), 1);
    // The guest left and someone else got the session number (FR-21.22).
    f.engine.message_changes().on_user_removed(f.server, 7);
    assert_eq!(
        f.receive(&who(7, None), &edit("taken over", 2)),
        Verdict::Refused(Why::NotAuthor)
    );
    let deletion = notice(&lobby(), "Gast", None, "from a guest", sent_at, None, 2);
    assert_eq!(
        f.receive(&who(7, None), &deletion),
        Verdict::Refused(Why::NotAuthor)
    );
    assert_eq!(f.stored(id).message.body, "edited");
    // After the connection ended nobody can vouch for a guest's message any more.
    f.engine.message_changes().on_disconnect(f.server);
    assert_eq!(
        f.receive(&who(7, None), &deletion),
        Verdict::Refused(Why::NotAuthor)
    );
    assert_eq!(f.stored(id).message.body, "edited");
}

#[tokio::test]
async fn a_message_that_is_not_stored_is_changed_in_the_index_of_the_connection() {
    let mut f = fixture();
    f.engine.message_changes().open_for_test(f.server);
    let sent_at = now_millis() - 5_000;
    // A private message of a guest: shown, never stored.
    f.engine.message_changes().record(
        f.server,
        Entry::new(
            "tmp-41".into(),
            ConversationRef::PrivateSession { session: 7 },
            Conversation::Private(String::new()),
            "Gast",
            None,
            Some(7),
            sent_at,
            "psst",
            true,
        ),
    );
    let private = Conversation::Private(String::new());
    let edit = notice(&private, "Gast", None, "psst", sent_at, Some("pst"), 1);
    assert_eq!(
        f.receive(&who(8, None), &edit),
        Verdict::Refused(Why::NotAuthor)
    );
    assert_eq!(f.receive(&who(7, None), &edit), Verdict::Applied);
    let deletion = notice(&private, "Gast", None, "psst", sent_at, None, 2);
    assert_eq!(f.receive(&who(7, None), &deletion), Verdict::Applied);
    let mut changes = Vec::new();
    while let Ok(event) = f.events.try_recv() {
        if let EngineEvent::MessageChanged { change, .. } = event {
            changes.push(change);
        }
    }
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0].message_id, "tmp-41");
    assert_eq!(changes[0].body, "pst");
    assert_eq!(
        (changes[1].body.as_str(), changes[1].deleted_at.is_some()),
        ("", true)
    );
}

#[tokio::test]
async fn the_authors_other_device_changes_own_messages_also_in_private_chats() {
    let f = fixture();
    let sent_at = now_millis() - 5_000;
    let with_alex = Conversation::Private(ALEX.into());
    // What the user wrote to Alex, and what Alex wrote back.
    let own = f.insert(with_alex.clone(), "Me", Some(OWN), sent_at, "see you at 8");
    let theirs = f.insert(with_alex.clone(), "Alex", Some(ALEX), sent_at, "ok");
    // The same certificate on another session (FR-21.23). The notice does not say whom the
    // chat is with.
    let other_device = who(12, Some(OWN));
    let edit = notice(
        &with_alex,
        "Me",
        Some(OWN),
        "see you at 8",
        sent_at,
        Some("at 9"),
        1,
    );
    assert_eq!(edit.channel, None);
    assert_eq!(f.receive(&other_device, &edit), Verdict::Applied);
    assert_eq!(f.stored(own).message.body, "at 9");
    // Alex deletes the answer: the chat follows from who sends the notice (FR-21.11).
    let deletion = notice(&with_alex, "Alex", Some(ALEX), "ok", sent_at, None, 1);
    // Carl has no such chat with the user, so his copy of the notice finds nothing.
    assert_eq!(f.receive(&who(9, Some(CARL)), &deletion), Verdict::NotHeld);
    assert_eq!(f.stored(theirs).message.body, "ok");
    // The user's other device did not write it either.
    assert_eq!(f.receive(&other_device, &deletion), Verdict::NotHeld);
    assert_eq!(f.receive(&who(4, Some(ALEX)), &deletion), Verdict::Applied);
    assert!(f.stored(theirs).change.deleted_at.is_some());
    // In a channel the other device is the author like any session with the certificate.
    let in_lobby = f.insert(lobby(), "Me", Some(OWN), sent_at, "typo");
    let edit = notice(&lobby(), "Me", Some(OWN), "typo", sent_at, Some("fixed"), 1);
    assert_eq!(f.receive(&other_device, &edit), Verdict::Applied);
    assert_eq!(f.stored(in_lobby).message.body, "fixed");
}

#[test]
fn the_own_queue_sends_a_burst_and_then_one_notice_per_two_seconds_and_loses_none() {
    let start = Instant::now();
    let mut connection = Connection::new(start);
    for id in 0..15 {
        connection.enqueue(Outgoing::Stored(id));
    }
    // A message that already waits is not queued twice: its notice tells the newest state.
    connection.enqueue(Outgoing::Stored(14));
    let mut sent = Vec::new();
    let mut at_once = 0;
    for second in 0..=10 {
        let now = start + Duration::from_secs(second);
        while let Some((Outgoing::Stored(id), document)) = connection.next_due(now) {
            sent.push((id, document));
        }
        if second == 0 {
            at_once = sent.len();
        }
    }
    assert_eq!(at_once, 10);
    // Oldest first, every one once, each document with its own number.
    let expected: Vec<(i64, u32)> = (0..15).map(|n| (n, n as u32 + 1)).collect();
    assert_eq!(sent, expected);
    assert_eq!(connection.next_due(start + Duration::from_secs(60)), None);
}

#[tokio::test]
async fn changes_that_waited_are_sent_oldest_first_when_the_connection_is_back() {
    let mut f = fixture();
    let first = f.insert(lobby(), "Me", Some(OWN), now_millis() - 9_000, "one");
    let second = f.insert(lobby(), "Me", Some(OWN), now_millis() - 8_000, "two");
    let third = f.insert(lobby(), "Me", Some(OWN), now_millis() - 7_000, "three");
    // Made while not connected, in this order.
    let engine = f.engine.clone();
    engine
        .delete_message(f.server, &second.to_string(), None)
        .expect("delete");
    tokio::time::sleep(Duration::from_millis(5)).await;
    engine
        .edit_message(f.server, &third.to_string(), "three!", Some("three"))
        .expect("edit");
    tokio::time::sleep(Duration::from_millis(5)).await;
    engine
        .edit_message(f.server, &first.to_string(), "one!", None)
        .expect("edit");
    assert_eq!(f.stored(third).message.body, "three");
    assert_eq!(
        engine
            .message_change_retry(f.server, &third.to_string())
            .expect_err("not connected")
            .kind,
        crate::session::ErrorKind::NotConnected
    );
    f.changed();
    // The connection is back.
    engine.message_changes().open_for_test(f.server);
    engine.send_pending_changes(f.server);
    assert_eq!(
        engine.message_changes().queued(f.server),
        [
            Outgoing::Stored(second),
            Outgoing::Stored(third),
            Outgoing::Stored(first)
        ]
    );
    let edited = f.stored(third);
    assert_eq!(edited.message.body, "three!");
    assert_eq!((edited.change.edit_rev, &edited.change.pending), (1, &None));
    assert_eq!(
        edited.change.quote_keys,
        [changes::quote_key("Lobby", "Me", "three")]
    );
    assert_eq!(f.stored(second).change.pending, None);
    assert_eq!(f.stored(first).message.body, "one!");
    let changes = f.changed();
    assert_eq!(changes.len(), 3);
    assert!(changes.iter().all(|c| c.pending.is_none()));
}

#[tokio::test]
async fn retry_sends_one_waiting_change_by_hand() {
    let f = fixture();
    let id = f.insert(lobby(), "Me", Some(OWN), now_millis() - 9_000, "one");
    f.engine
        .edit_message(f.server, &id.to_string(), "one!", None)
        .expect("edit");
    f.engine.message_changes().open_for_test(f.server);
    // Without a session the command still says so; the step behind it is the same.
    let change = f.engine.send_pending_change(f.server, id).expect("sent");
    assert_eq!((change.body.as_str(), change.pending), ("one!", None));
    assert!(change.edited_at.is_some());
    assert_eq!(
        f.engine.message_changes().queued(f.server),
        [Outgoing::Stored(id)]
    );
    assert!(f.engine.send_pending_change(f.server, id).is_err());
}

#[tokio::test]
async fn an_edit_that_waited_longer_than_24_hours_expires_with_the_original_text() {
    let f = fixture();
    let sent_at = now_millis() - EDIT_LIMIT_MS + 400;
    let id = f.insert(lobby(), "Me", Some(OWN), sent_at, "original");
    f.engine
        .edit_message(f.server, &id.to_string(), "too late", None)
        .expect("edit");
    // The limit passes before the connection is back (FR-21.35).
    tokio::time::sleep(Duration::from_millis(500)).await;
    f.engine.message_changes().open_for_test(f.server);
    f.engine.send_pending_changes(f.server);
    assert!(f.engine.message_changes().queued(f.server).is_empty());
    let stored = f.stored(id);
    assert_eq!(stored.message.body, "original");
    assert_eq!(stored.change.edit_rev, 0);
    let shown = changes::message_change(&stored, now_millis());
    assert_eq!(shown.body, "original");
    assert_eq!(
        shown.pending.map(|p| p.state),
        Some(PendingChangeState::Expired)
    );
}

#[tokio::test]
async fn a_change_the_connection_could_not_send_any_more_waits_for_the_next_one() {
    let mut f = fixture();
    let id = f.insert(lobby(), "Me", Some(OWN), now_millis() - 9_000, "one");
    let gone = f.insert(lobby(), "Me", Some(OWN), now_millis() - 8_000, "two");
    let engine = f.engine.clone();
    engine.message_changes().open_for_test(f.server);
    // Carried out while connected, still behind the rate limit when the connection ends.
    let edit = changes::Edit {
        body: "one!",
        rev: 1,
        at: now_millis(),
        quote_keys: &[],
    };
    engine
        .edit_stored(f.server, &f.stored(id), &edit, now_millis(), 0)
        .expect("edit");
    engine
        .delete_stored(f.server, &f.stored(gone), &[], now_millis())
        .expect("delete");
    engine.enqueue_change(f.server, Outgoing::Stored(id));
    engine.enqueue_change(f.server, Outgoing::Stored(gone));
    f.changed();
    engine.message_changes().on_disconnect(f.server);
    let waiting = f.stored(id).change.pending.expect("kept");
    assert_eq!(
        (waiting.kind, waiting.new_body.as_deref(), waiting.rev),
        (PendingKind::Edit, Some("one!"), 1)
    );
    assert_eq!(
        f.stored(gone).change.pending.map(|p| p.kind),
        Some(PendingKind::Delete)
    );
    let shown = f.changed();
    assert_eq!(shown.len(), 2);
    assert!(
        shown
            .iter()
            .all(|c| { c.pending.as_ref().map(|p| p.state) == Some(PendingChangeState::Waiting) })
    );
    // The next connection sends them without carrying them out a second time.
    engine.message_changes().open_for_test(f.server);
    engine.send_pending_changes(f.server);
    assert_eq!(
        engine.message_changes().queued(f.server),
        [Outgoing::Stored(id), Outgoing::Stored(gone)]
    );
    let after = f.stored(id);
    assert_eq!((after.change.edit_rev, &after.change.pending), (1, &None));
    assert_eq!(f.stored(gone).change.pending, None);
}

#[tokio::test]
async fn a_waiting_change_survives_a_restart() {
    let f = fixture();
    let kept = f.insert(lobby(), "Me", Some(OWN), now_millis() - 9_000, "before");
    let gone = f.insert(lobby(), "Me", Some(OWN), now_millis() - 8_000, "secret");
    f.engine
        .edit_message(f.server, &kept.to_string(), "after", None)
        .expect("edit");
    f.engine
        .delete_message(f.server, &gone.to_string(), None)
        .expect("delete");
    let Fixture {
        dir,
        engine,
        events,
        server,
    } = f;
    drop((engine, events));
    // The app starts again on the same data.
    let store = mumcord_store::Store::open(dir.path()).expect("reopen");
    let waiting = store.pending_changes(server).expect("pending");
    let kinds: Vec<_> = waiting.iter().map(|p| (p.message_id, p.kind)).collect();
    assert_eq!(
        kinds,
        [(kept, PendingKind::Edit), (gone, PendingKind::Delete)]
    );
    assert_eq!(waiting[0].new_body.as_deref(), Some("after"));
    let message = |id| {
        store
            .message_for_change(server, id)
            .expect("read")
            .expect("row")
    };
    assert_eq!(message(kept).message.body, "before");
    // The deleted text was erased at once and stays erased.
    assert_eq!(message(gone).message.body, "");
    assert!(message(gone).change.deleted_at.is_some());
}

#[tokio::test]
async fn refused_notices_are_counted_per_server() {
    let f = fixture();
    assert_eq!(f.engine.message_change_refusals(f.server), 0);
    f.engine.message_changes().refuse(f.server, Why::NotAuthor);
    f.engine.message_changes().refuse(f.server, Why::RateLimit);
    assert_eq!(f.engine.message_change_refusals(f.server), 2);
    assert_eq!(f.engine.message_change_refusals(f.server + 1), 0);
}

#[tokio::test]
async fn witnessed_changes_are_logged_for_history_sync_and_hearsay_is_not() {
    let f = fixture();
    let sent = now_millis() - 60_000;
    // A deletion and an edit of messages this client never held, seen live from their author.
    let deleted = notice(&lobby(), "Alex", Some(ALEX), "gone", sent, None, 1);
    let edited = notice(&lobby(), "Alex", Some(ALEX), "old", sent, Some("new"), 1);
    assert_eq!(f.receive(&who(4, Some(ALEX)), &deleted), Verdict::NotHeld);
    assert_eq!(f.receive(&who(4, Some(ALEX)), &edited), Verdict::NotHeld);
    // A message this client holds, changed by its author.
    let (id, held_at) = f.alex_wrote("typo", 10_000);
    let fix = notice(
        &lobby(),
        "Alex",
        Some(ALEX),
        "typo",
        held_at,
        Some("fixed"),
        1,
    );
    assert_eq!(f.receive(&who(4, Some(ALEX)), &fix), Verdict::Applied);
    assert_eq!(f.stored(id).message.body, "fixed");
    // A guest's change and a private change stay out of the log (FR-21.22, FR-21.27).
    let guest = notice(&lobby(), "Guest", None, "hi", sent, None, 1);
    f.receive(&who(9, None), &guest);
    let private = notice(
        &Conversation::Private(ALEX.into()),
        "Alex",
        Some(ALEX),
        "psst",
        sent,
        None,
        1,
    );
    f.receive(&who(4, Some(ALEX)), &private);
    let handle = f.engine.store_handle();
    let store = lock(&handle);
    let (logged, _) = store
        .changes_from(f.server, "Lobby", 0, 10, false)
        .expect("log");
    assert_eq!(logged.len(), 3);
    assert!(logged.iter().all(|c| c.by_cert == ALEX));
    assert!(
        logged
            .iter()
            .any(|c| c.kind == mumcord_store::ChangeKind::Delete && c.ref_key == deleted.message.k)
    );
    assert!(
        logged
            .iter()
            .any(|c| c.kind == mumcord_store::ChangeKind::Edit { body: "new".into() })
    );
    assert!(logged.iter().any(|c| c.kind
        == mumcord_store::ChangeKind::Edit {
            body: "fixed".into()
        }));
    // The deletion of a message not held keeps it from arriving later (FR-21.16).
    assert!(
        store
            .is_tombstoned(f.server, "Lobby", &deleted.message.k, sent)
            .expect("marker")
    );
}

#[tokio::test]
async fn a_waiting_edit_that_grew_too_large_is_refused_and_keeps_waiting() {
    let f = fixture();
    let id = f.insert(lobby(), "Me", Some(OWN), now_millis() - 9_000, "short");
    lock(&f.engine.store_handle())
        .set_pending_change(&mumcord_store::PendingChange {
            message_id: id,
            kind: PendingKind::Edit,
            new_body: Some("x".repeat(crate::history_sync::MAX_BODY + 1)),
            rev: 1,
            created_at: now_millis(),
            quote_key: None,
            last_error: None,
        })
        .expect("pending");
    f.engine.message_changes().open_for_test(f.server);
    let error = f
        .engine
        .send_pending_change(f.server, id)
        .expect_err("too large");
    assert_eq!(error.kind, crate::session::ErrorKind::MessageTooLarge);
    assert!(f.engine.message_changes().queued(f.server).is_empty());
    let stored = f.stored(id);
    assert_eq!(stored.message.body, "short");
    assert!(stored.change.pending.is_some());
}
