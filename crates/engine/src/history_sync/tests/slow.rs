//! The slow carrier of history sync v2 (`mumcord.history2`) between in-memory clients: the
//! packets go through the plugin-data simulation of [`Net::run`], paced like v1.

use tokio::sync::oneshot::error::TryRecvError;

use super::super::core::slow::{DATA_ID, SLICES, SlowFailure, SlowResult};
use super::super::hash::{Content, ref_key};
use super::super::v2::slices::Assembled;
use super::super::v2::wire::{self as v2, Answer, DenyReason, Dir, Request};
use super::*;

fn search() -> Request {
    Request::Search {
        channel: LOBBY,
        query: "pizza".into(),
        before: None,
        limit: 20,
    }
}

/// Asks `holder` from `requester` and runs the net until the answer is there.
fn ask(net: &mut Net, requester: u32, holder: u32, request: &Request) -> SlowResult {
    let now = net.now;
    let mut answer = net
        .node(requester)
        .core
        .slow_ask(holder, LOBBY, request, now)
        .expect("the holder is known");
    for _ in 0..700 {
        net.run(100);
        match answer.try_recv() {
            Ok(result) => return result,
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Closed) => panic!("the request was dropped"),
        }
    }
    panic!("no answer");
}

fn lobby() -> Net {
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    net.place(2, &[LOBBY]);
    net
}

#[test]
fn a_client_refuses_to_search_for_others() {
    let mut net = lobby();
    net.hold(1, LOBBY, 3, START - 10_000, "pizza tonight");
    assert_eq!(
        ask(&mut net, 2, 1, &search()),
        Ok(Answer::Deny {
            why: DenyReason::Unsupported
        })
    );
}

#[test]
fn pages_stay_on_v1_on_the_slow_carrier() {
    let mut net = lobby();
    let list = Request::List {
        channel: LOBBY,
        before: START,
        after: None,
        limit: 50,
        dir: Dir::Back,
    };
    assert_eq!(
        ask(&mut net, 2, 1, &list),
        Ok(Answer::Deny {
            why: DenyReason::UseV1
        })
    );
}

#[test]
fn a_holder_that_does_not_answer_times_out_and_one_that_leaves_ends_the_request() {
    let mut net = lobby();
    net.place(3, &[LOBBY]);
    // Session 3 is known to everyone but has no core: nothing ever answers.
    let now = net.now;
    let mut silent = net
        .node(2)
        .core
        .slow_ask(3, LOBBY, &search(), now)
        .expect("known");
    net.run(59_000);
    assert_eq!(silent.try_recv(), Err(TryRecvError::Empty));
    net.run(1_100);
    assert_eq!(silent.try_recv(), Ok(Err(SlowFailure::Timeout)));

    let now = net.now;
    let mut leaving = net
        .node(2)
        .core
        .slow_ask(3, LOBBY, &search(), now)
        .expect("known");
    net.node(2).core.user_left(3);
    assert_eq!(leaving.try_recv(), Ok(Err(SlowFailure::Gone)));
}

#[test]
fn v2_packets_are_sliced_paced_and_only_for_the_holder() {
    let mut net = lobby();
    let query = "p".repeat(100);
    let request = Request::Search {
        channel: LOBBY,
        query,
        before: None,
        limit: 20,
    };
    let now = net.now;
    let _answer = net.node(2).core.slow_ask(1, LOBBY, &request, now);
    let out = net.node(2).core.take_outgoing(now);
    assert_eq!(out.len(), 1);
    let (to, data_id, packet) = &out[0];
    assert_eq!((to.as_slice(), *data_id), ([1u32].as_slice(), DATA_ID));
    let slice = SLICES.decode_packet(packet).expect("a v2 slice");
    let mut assembler = SLICES.assembler();
    let Assembled::Document(document) = assembler.push(2, slice) else {
        panic!("one slice");
    };
    assert_eq!(v2::decode_request(&document), Ok(request));
}

#[test]
fn unknown_or_own_senders_are_ignored() {
    let mut net = lobby();
    let packet = SLICES.packets(1, &v2::encode_request(&search())).remove(0);
    let now = net.now;
    let node = net.node(1);
    node.core.on_packet2(&node.env, 9, &packet, now);
    node.core.on_packet2(&node.env, 1, &packet, now);
    assert!(node.core.take_outgoing(now + 10_000).is_empty());
}

fn changes(since: Option<(u64, u64)>) -> Request {
    Request::Changes {
        channel: LOBBY,
        since,
        limit: 100,
    }
}

fn log(net: &mut Net, holder: u32, kind: mumcord_store::ChangeKind, sent_at: UnixMillis) -> u64 {
    // One message per kind: the log keeps nothing of a deleted message but its deletion.
    let ref_key = if kind == mumcord_store::ChangeKind::Delete {
        [8; 16]
    } else {
        [7; 16]
    };
    let node = net.node(holder);
    node.env
        .store()
        .log_change(
            node.env.server,
            &mumcord_store::LoggedChange {
                seq: 0,
                channel_key: "Lobby".into(),
                kind,
                ref_key,
                sent_at,
                at: sent_at + 10,
                by_cert: cert(3),
                rev: 2,
                quote_keys: vec![[6; 16]],
            },
        )
        .expect("log")
        .expect("logged")
}

#[test]
fn a_holder_lists_its_changes_from_the_cursor_and_starts_over_for_an_unknown_epoch() {
    let mut net = lobby();
    let recent = START - 60_000;
    let old = START - MAX_AGE_MS - 60_000;
    log(&mut net, 1, mumcord_store::ChangeKind::Delete, old);
    log(
        &mut net,
        1,
        mumcord_store::ChangeKind::Edit { body: "new".into() },
        old,
    );
    log(
        &mut net,
        1,
        mumcord_store::ChangeKind::Edit {
            body: "fresh".into(),
        },
        recent,
    );
    let Ok(Answer::Changes {
        epoch,
        next,
        more,
        reset,
        records,
    }) = ask(&mut net, 2, 1, &changes(None))
    else {
        panic!("changes expected");
    };
    assert!(!more && !reset);
    // The deletion is listed whatever its age; the old edit goes without its text.
    assert_eq!(
        records.iter().map(|r| r.what.clone()).collect::<Vec<_>>(),
        [
            v2::ChangeWhat::Delete,
            v2::ChangeWhat::Edit { body: None },
            v2::ChangeWhat::Edit {
                body: Some("fresh".into())
            },
        ]
    );
    assert_eq!(records[0].by, cert(3));
    assert_eq!(records[0].qk, vec![[6; 16]]);

    let added = log(&mut net, 1, mumcord_store::ChangeKind::Delete, recent);
    let Ok(Answer::Changes { records, .. }) = ask(&mut net, 2, 1, &changes(Some((epoch, next))))
    else {
        panic!("changes expected");
    };
    assert_eq!(records.iter().map(|r| r.q).collect::<Vec<_>>(), [added]);

    let Ok(Answer::Changes { reset, records, .. }) =
        ask(&mut net, 2, 1, &changes(Some((epoch + 1, next))))
    else {
        panic!("changes expected");
    };
    assert!(reset);
    assert_eq!(records.len(), 4);
}

#[test]
fn reaction_records_go_only_to_reacting_clients_and_only_for_readable_messages() {
    let mut net = lobby();
    let recent = START - 60_000;
    let old = START - MAX_AGE_MS - 60_000;
    let react = |emoji: &str| mumcord_store::ChangeKind::React {
        emoji: emoji.into(),
        added: true,
    };
    let deleted = log(&mut net, 1, mumcord_store::ChangeKind::Delete, recent);
    log(&mut net, 1, react("🎉"), old);
    let fresh = log(&mut net, 1, react("👍"), recent);
    let Ok(Answer::Changes { next, records, .. }) = ask(&mut net, 2, 1, &changes(None)) else {
        panic!("changes expected");
    };
    // The reaction to a message older than the requester may read is left out, and the
    // cursor still moves past it.
    assert_eq!(
        records
            .iter()
            .map(|r| (r.q, r.what.clone(), r.rev))
            .collect::<Vec<_>>(),
        [
            (deleted, v2::ChangeWhat::Delete, 2),
            (
                fresh,
                v2::ChangeWhat::React {
                    emoji: "👍".into(),
                    on: true
                },
                0
            ),
        ]
    );
    assert_eq!(records[1].by, cert(3));
    assert!(records[1].qk.is_empty());
    assert_eq!(next, fresh + 1);

    // A client that did not announce `react` gets no reaction records and no error.
    net.node(1).env.no_react.insert(2);
    let Ok(Answer::Changes { records, .. }) = ask(&mut net, 2, 1, &changes(None)) else {
        panic!("changes expected");
    };
    assert_eq!(records.iter().map(|r| r.q).collect::<Vec<_>>(), [deleted]);
}

#[test]
fn changes_follow_the_access_rules_of_a_list() {
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    net.place(2, &[RAID]);
    log(&mut net, 1, mumcord_store::ChangeKind::Delete, START - 1000);
    assert_eq!(
        ask(&mut net, 2, 1, &changes(None)),
        Ok(Answer::Deny {
            why: DenyReason::NotAllowed
        })
    );
}

#[test]
fn a_deleted_message_does_not_come_back_through_sync() {
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    net.hold(1, LOBBY, 3, START - 30_000, "kept");
    net.hold(1, LOBBY, 3, START - 20_000, "deleted");
    let key = ref_key(&Content {
        channel: "Lobby",
        sender_name: "user3",
        sender_cert_hash: Some(&cert(3)),
        sent_at: START - 20_000,
        body: "deleted",
    });
    {
        let node = net.node(2);
        node.env
            .store()
            .add_tombstone(
                node.env.server,
                &mumcord_store::Tombstone {
                    channel_key: "Lobby".into(),
                    ref_key: key,
                    sent_at: START - 20_000,
                    deleted_at: START - 10_000,
                    quote_keys: Vec::new(),
                    verified: true,
                },
            )
            .expect("tombstone");
    }
    net.place(2, &[LOBBY]);
    net.run(10_000);
    assert_eq!(bodies(&net.synced(2)), ["kept"]);
}

#[test]
fn holders_of_a_round_are_due_for_their_changes_once_per_ten_minutes() {
    let mut net = Net::new(&[1, 2]);
    net.place(1, &[LOBBY]);
    net.hold(1, LOBBY, 3, START - 30_000, "one");
    net.place(2, &[LOBBY]);
    net.run(10_000);
    let now = net.now;
    let asks = net.node(2).core.take_changes_asks(now);
    assert_eq!(
        asks.iter()
            .map(|a| (a.holder, a.cert.clone()))
            .collect::<Vec<_>>(),
        [(1, cert(1))]
    );
    net.request(2, LOBBY, None).expect("load earlier");
    net.run(10_000);
    let now = net.now;
    assert!(net.node(2).core.take_changes_asks(now).is_empty());
}
