//! The slow carrier of history sync v2 (`mumcord.history2`) between in-memory clients: the
//! packets go through the plugin-data simulation of [`Net::run`], paced like v1.

use tokio::sync::oneshot::error::TryRecvError;

use super::super::core::slow::{DATA_ID, SLICES, SlowFailure, SlowResult};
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
