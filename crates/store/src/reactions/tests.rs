use super::*;
use crate::db::tests::temp_store;
use crate::{NewChatMessage, NewServer};

fn test_key(part: &str, name: &str, cert: Option<&str>, body: &str) -> [u8; 16] {
    let mut key = [0u8; 16];
    let parts = [part, cert.unwrap_or(name), body];
    for (i, byte) in parts.iter().flat_map(|p| p.bytes().chain([0])).enumerate() {
        key[i % 16] = key[i % 16].wrapping_mul(31).wrapping_add(byte);
    }
    key
}

fn lobby() -> Conversation {
    Conversation::Channel("Lobby".into())
}

fn setup() -> (tempfile::TempDir, Store, ServerId) {
    let (dir, store) = temp_store();
    store.set_ref_key_fn(test_key);
    let id = store
        .add_server(&NewServer {
            label: "Test".into(),
            address: "localhost".into(),
            port: 64738,
            username: "Tester".into(),
            save_history: true,
            identity_id: None,
        })
        .expect("server")
        .id;
    (dir, store, id)
}

fn message(store: &Store, server: ServerId, body: &str, sent_at: i64) -> (i64, ReactionTarget) {
    let new = NewChatMessage {
        conversation: lobby(),
        sender_name: "Alice".into(),
        sender_cert_hash: Some("aa".into()),
        sent_at,
        body: body.into(),
    };
    let ref_key = store.ref_key_of(&new).expect("key");
    let id = store
        .insert_message(server, &new)
        .expect("insert")
        .expect("id");
    (
        id,
        ReactionTarget {
            conversation: lobby(),
            ref_key,
            sent_at,
        },
    )
}

fn state(
    reactor: &str,
    emoji: &str,
    added: bool,
    at: i64,
    source: ReactionSource,
) -> ReactionState {
    ReactionState {
        reactor: reactor.into(),
        reactor_name: reactor.into(),
        emoji: emoji.into(),
        added,
        at,
        source,
        reporter: None,
    }
}

fn shown(store: &Store, id: i64) -> Vec<(String, String)> {
    store
        .message_reactions(&[id])
        .expect("reactions")
        .remove(&id)
        .unwrap_or_default()
        .into_iter()
        .map(|r| (r.state.reactor, r.state.emoji))
        .collect()
}

#[test]
fn a_reaction_shows_on_its_message_and_the_later_state_wins() {
    let (_dir, store, server) = setup();
    let (id, target) = message(&store, server, "hello", 10_000);
    let first = ReactionSource::FirstHand;
    let apply = |s: &ReactionState| {
        store
            .apply_reaction(server, &target, s, 1, false)
            .expect("test step")
    };
    assert_eq!(
        apply(&state("cert:bb", "👍", true, 100, first)),
        ReactionOutcome::Applied
    );
    assert_eq!(shown(&store, id), [("cert:bb".into(), "👍".into())]);
    // An older removal changes nothing, a newer one removes it; a tie goes to "removed".
    assert_eq!(
        apply(&state("cert:bb", "👍", false, 50, first)),
        ReactionOutcome::Unchanged
    );
    assert_eq!(
        apply(&state("cert:bb", "👍", false, 200, first)),
        ReactionOutcome::Applied
    );
    assert!(shown(&store, id).is_empty());
    assert_eq!(
        apply(&state("cert:bb", "👍", true, 150, first)),
        ReactionOutcome::Unchanged
    );
    assert_eq!(
        apply(&state("cert:bb", "👍", true, 200, first)),
        ReactionOutcome::Unchanged
    );
    assert_eq!(
        apply(&state("cert:bb", "👍", true, 201, first)),
        ReactionOutcome::Applied
    );
    assert_eq!(shown(&store, id).len(), 1);
}

#[test]
fn a_reaction_that_came_first_waits_for_its_message_and_matches_within_five_seconds() {
    let (_dir, store, server) = setup();
    let new = NewChatMessage {
        conversation: lobby(),
        sender_name: "Alice".into(),
        sender_cert_hash: Some("aa".into()),
        sent_at: 20_000,
        body: "later".into(),
    };
    let target = ReactionTarget {
        conversation: lobby(),
        ref_key: store.ref_key_of(&new).expect("key"),
        sent_at: 23_000,
    };
    let s = state("cert:bb", "🎉", true, 1, ReactionSource::FirstHand);
    store
        .apply_reaction(server, &target, &s, 1, false)
        .expect("test step");
    let id = store
        .insert_message(server, &new)
        .expect("test step")
        .expect("test step");
    assert_eq!(shown(&store, id), [("cert:bb".into(), "🎉".into())]);
    assert_eq!(
        store
            .messages_for_reaction(server, &target)
            .expect("test step"),
        [id]
    );
    let far = ReactionTarget {
        sent_at: 26_000,
        ..target
    };
    assert!(
        store
            .messages_for_reaction(server, &far)
            .expect("test step")
            .is_empty()
    );
}

#[test]
fn second_hand_never_overrides_first_hand_and_first_hand_replaces_second_hand() {
    let (_dir, store, server) = setup();
    let (id, target) = message(&store, server, "hello", 10_000);
    let apply = |s: &ReactionState| {
        store
            .apply_reaction(server, &target, s, 1, false)
            .expect("test step")
    };
    apply(&state(
        "cert:bb",
        "👍",
        true,
        100,
        ReactionSource::FirstHand,
    ));
    let hearsay = state("cert:bb", "👍", false, 500, ReactionSource::SecondHand);
    assert_eq!(apply(&hearsay), ReactionOutcome::Unchanged);
    assert_eq!(shown(&store, id).len(), 1);
    // Hearsay of a removal with nothing held is kept as "removed".
    assert_eq!(
        apply(&state(
            "cert:cc",
            "👎",
            false,
            100,
            ReactionSource::SecondHand
        )),
        ReactionOutcome::Applied
    );
    assert_eq!(
        apply(&state(
            "cert:cc",
            "👎",
            true,
            50,
            ReactionSource::SecondHand
        )),
        ReactionOutcome::Unchanged
    );
    assert_eq!(
        apply(&state("cert:cc", "👎", true, 10, ReactionSource::FirstHand)),
        ReactionOutcome::Applied
    );
    assert_eq!(shown(&store, id).len(), 2);
}

#[test]
fn a_message_takes_twenty_emoji_and_a_person_ten() {
    let (_dir, store, server) = setup();
    let (id, target) = message(&store, server, "hello", 10_000);
    let emoji: Vec<String> = (0..25)
        .map(|i| char::from_u32(0x1F600 + i).expect("test step").to_string())
        .collect();
    let apply = |s: &ReactionState| {
        store
            .apply_reaction(server, &target, s, 1, false)
            .expect("test step")
    };
    let first = ReactionSource::FirstHand;
    for e in &emoji[..10] {
        assert_eq!(
            apply(&state("cert:one", e, true, 1, first)),
            ReactionOutcome::Applied
        );
    }
    assert_eq!(
        apply(&state("cert:one", &emoji[10], true, 1, first)),
        ReactionOutcome::PersonFull
    );
    for e in &emoji[10..20] {
        assert_eq!(
            apply(&state("cert:two", e, true, 1, first)),
            ReactionOutcome::Applied
        );
    }
    assert_eq!(
        apply(&state("cert:three", &emoji[20], true, 1, first)),
        ReactionOutcome::MessageFull
    );
    // An emoji already on the message can still be added to.
    assert_eq!(
        apply(&state("cert:three", &emoji[0], true, 1, first)),
        ReactionOutcome::Applied
    );
    assert_eq!(shown(&store, id).len(), 21);
}

#[test]
fn deleting_a_message_erases_its_reactions_and_later_ones_see_the_deletion() {
    let (_dir, store, server) = setup();
    let (id, target) = message(&store, server, "hello", 10_000);
    let s = state("cert:bb", "👍", true, 1, ReactionSource::FirstHand);
    store
        .apply_reaction(server, &target, &s, 1, false)
        .expect("test step");
    store
        .log_change(
            server,
            &crate::LoggedChange {
                seq: 0,
                channel_key: "Lobby".into(),
                kind: crate::ChangeKind::React {
                    emoji: "👍".into(),
                    added: true,
                },
                ref_key: target.ref_key,
                sent_at: target.sent_at + 2_000,
                at: 1,
                by_cert: "bb".into(),
                rev: 0,
                quote_keys: Vec::new(),
            },
        )
        .expect("test step");
    assert!(
        !store
            .reaction_target_deleted(server, &target)
            .expect("test step")
    );
    assert!(
        store
            .apply_message_deletion(id, 50, &[])
            .expect("test step")
    );
    for table in ["chat_reaction", "history_reaction_change"] {
        let left: i64 = store
            .conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .expect("test step");
        assert_eq!(left, 0, "{table}");
    }
    assert!(
        store
            .reaction_target_deleted(server, &target)
            .expect("test step")
    );
}

#[test]
fn private_reactions_wait_for_the_partner_and_stop_after_the_wait() {
    let (_dir, store, server) = setup();
    let target = ReactionTarget {
        conversation: Conversation::Private("bb".into()),
        ref_key: [3; 16],
        sent_at: 1_000,
    };
    let s = state("cert:me", "👍", true, 5_000, ReactionSource::Own);
    store
        .apply_reaction(server, &target, &s, 5_000, true)
        .expect("test step");
    let waiting = store
        .pending_partner_reactions(server, "bb", 0)
        .expect("test step");
    assert_eq!(waiting.len(), 1);
    assert!(waiting[0].added);
    store
        .set_reaction_pending(server, &target, "cert:me", "👍", false)
        .expect("test step");
    assert!(
        store
            .pending_partner_reactions(server, "bb", 0)
            .expect("test step")
            .is_empty()
    );
    store
        .set_reaction_pending(server, &target, "cert:me", "👍", true)
        .expect("test step");
    store.prune_reactions(10_000, 1_000).expect("test step");
    assert!(
        store
            .pending_partner_reactions(server, "bb", 0)
            .expect("test step")
            .is_empty()
    );
}

#[test]
fn clearing_history_and_pruning_remove_reactions() {
    let (_dir, store, server) = setup();
    let (_, target) = message(&store, server, "hello", 10_000);
    let orphan = ReactionTarget {
        ref_key: [9; 16],
        ..target.clone()
    };
    let s = state("cert:bb", "👍", true, 1, ReactionSource::FirstHand);
    store
        .apply_reaction(server, &target, &s, 1, false)
        .expect("test step");
    store
        .apply_reaction(server, &orphan, &s, 1, false)
        .expect("test step");
    let count = |store: &Store| -> i64 {
        store
            .conn
            .query_row("SELECT COUNT(*) FROM chat_reaction", [], |r| r.get(0))
            .expect("test step")
    };
    // The reaction whose message never arrived goes after 90 days; the other stays.
    store
        .prune_reactions(REACTION_KEEP_MS + 2, 1)
        .expect("test step");
    assert_eq!(count(&store), 1);
    store
        .clear_conversation_history(server, &lobby(), 5)
        .expect("test step");
    assert_eq!(count(&store), 0);
}

#[test]
fn second_hand_reactors_and_last_names_are_found() {
    let (_dir, store, server) = setup();
    let (_, target) = message(&store, server, "hello", 10_000);
    let mut passed_on = state("cert:bb", "👍", true, 1, ReactionSource::SecondHand);
    passed_on.reactor_name = "Hearsay".into();
    store
        .apply_reaction(server, &target, &passed_on, 1, false)
        .expect("test step");
    let guest = state("name:G", "👍", true, 1, ReactionSource::FirstHand);
    store
        .apply_reaction(server, &target, &guest, 1, false)
        .expect("test step");
    assert_eq!(
        store.second_hand_reactors(server).expect("test step"),
        [("bb".to_owned(), "Lobby".to_owned())]
    );
    // A name only a holder reported is not taken; the author of a message is known.
    assert_eq!(store.last_name_of(server, "bb").expect("test step"), None);
    assert_eq!(
        store
            .last_name_of(server, "aa")
            .expect("test step")
            .as_deref(),
        Some("Alice")
    );
    let mut own = state("cert:aa", "🎉", true, 2, ReactionSource::FirstHand);
    own.reactor_name = "Alice now".into();
    store
        .apply_reaction(server, &target, &own, 2, false)
        .expect("test step");
    assert_eq!(
        store
            .last_name_of(server, "aa")
            .expect("test step")
            .as_deref(),
        Some("Alice now")
    );
}
