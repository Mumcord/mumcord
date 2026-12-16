//! Server-defined menu entries through a connected engine and the fake server: what reaches the
//! UI, what is ignored, and what a click sends back.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;
use mumble_client_protocol::proto::context_action_modify::{Context, Operation};

use super::{ContextActionView, ContextTarget, TriggerOutcome};
use crate::chat::test_support::connect;
use crate::session::EngineEvent;
use crate::test_server::{Connected, Welcome};

fn modify(c: &Connected, action: &str, text: &str, context: u32, operation: Operation) {
    c.server.send(
        MessageType::ContextActionModify,
        &proto::ContextActionModify {
            action: action.into(),
            text: Some(text.into()),
            context: Some(context),
            operation: Some(operation as i32),
        },
    );
}

async fn changed(c: &mut Connected) -> Vec<ContextActionView> {
    c.event(|e| match e {
        EngineEvent::ContextActionsChanged(list) => Some(list),
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn entries_reach_the_menus_cleaned_and_invalid_ones_are_ignored() {
    let mut c = connect(Welcome::default().user(2, "Alex", 0, None), "Me").await;
    let user = Context::User as u32;
    modify(
        &c,
        "greet",
        "Say\nhello",
        user | Context::Channel as u32,
        Operation::Add,
    );
    let list = changed(&mut c).await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].label, "Say hello");
    assert!(list[0].user && list[0].channel && !list[0].server);

    // No place, no identifier and no label are all ignored; the next valid entry shows the list
    // without them, after the update gap.
    modify(&c, "nowhere", "Nowhere", 0, Operation::Add);
    modify(&c, "", "No id", user, Operation::Add);
    modify(&c, "blank", " \u{200B} ", user, Operation::Add);
    modify(&c, &"x".repeat(300), "Long id", user, Operation::Add);
    modify(
        &c,
        "info",
        "Server info",
        Context::Server as u32,
        Operation::Add,
    );
    let list = changed(&mut c).await;
    let labels: Vec<&str> = list.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(labels, ["Say hello", "Server info"]);

    // Removing an entry that is not there changes nothing; removing one that is updates.
    modify(&c, "unknown", "", 0, Operation::Remove);
    modify(&c, "info", "", 0, Operation::Remove);
    let list = changed(&mut c).await;
    assert_eq!(list.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_entry_limit_holds_further_entries_back() {
    let mut c = connect(Welcome::default(), "Me").await;
    for n in 0..super::MAX_ENTRIES + 2 {
        modify(
            &c,
            &format!("a{n}"),
            "Entry",
            Context::Server as u32,
            Operation::Add,
        );
    }
    let list = loop {
        let list = changed(&mut c).await;
        if list.len() == super::MAX_ENTRIES {
            break list;
        }
    };
    assert_eq!(list.last().map(|e| e.key), Some(29));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_click_sends_the_identifier_back_within_the_limit() {
    let mut c = connect(
        Welcome::default()
            .channel(95, 0, "Menus")
            .user(2, "Alex", 0, None),
        "Me",
    )
    .await;
    let id = c.server_id;
    modify(&c, "poke", "Poke", Context::User as u32, Operation::Add);
    let key = changed(&mut c).await[0].key;

    let trigger = |target| c.engine.trigger_context_action(id, key, target).unwrap();
    assert_eq!(trigger(ContextTarget::Person(2)), TriggerOutcome::Sent);
    let sent: proto::ContextAction = c.server.expect(MessageType::ContextAction);
    assert_eq!(sent.action, "poke");
    assert_eq!((sent.session, sent.channel_id), (Some(2), None));
    // The entry is not offered for channels or the server, nor for people who left.
    assert_eq!(trigger(ContextTarget::Channel(95)), TriggerOutcome::Gone);
    assert_eq!(trigger(ContextTarget::Server), TriggerOutcome::Gone);
    assert_eq!(trigger(ContextTarget::Person(42)), TriggerOutcome::Gone);
    for _ in 1..super::CLICK_LIMIT {
        assert_eq!(trigger(ContextTarget::Person(2)), TriggerOutcome::Sent);
    }
    assert_eq!(trigger(ContextTarget::Person(2)), TriggerOutcome::TooFast);
    assert_eq!(
        c.engine
            .trigger_context_action(id + 1, key, ContextTarget::Server)
            .unwrap(),
        TriggerOutcome::NotConnected
    );

    // Nothing is kept across connections.
    c.engine.disconnect(id);
    assert_eq!(
        c.engine
            .trigger_context_action(id, key, ContextTarget::Person(2))
            .unwrap(),
        TriggerOutcome::NotConnected
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_without_entries_has_nothing_to_click() {
    let c = connect(Welcome::default(), "Me").await;
    assert_eq!(
        c.engine
            .trigger_context_action(c.server_id, 0, ContextTarget::Server)
            .unwrap(),
        TriggerOutcome::Gone
    );
}
