//! The in-process fake Mumble server (tests/fake) works for engines: two engines log in and see
//! each other, their Mumcord hellos (plugin data) and a chat message arrive, and a leaving user
//! is removed for the other.

mod fake;

use fake::FakeServer;
use fake::client::Client;
use mumcord_engine::EngineEvent;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_engines_meet_on_the_fake_server() {
    let server = FakeServer::start().await;
    let mut alice = Client::connected(&server, "alice").await;
    let mut bob = Client::connected(&server, "bob").await;
    assert_ne!(alice.session, bob.session);
    assert_eq!(
        server.users(),
        vec![
            (alice.session, "alice".to_owned()),
            (bob.session, "bob".to_owned())
        ]
    );

    let bob_session = bob.session;
    alice
        .wait_for("bob to arrive", |e| match e {
            EngineEvent::UserUpserted(u) if u.session == bob_session && u.name == "bob" => Some(()),
            _ => None,
        })
        .await;
    // The hellos travel as plugin data, so both must have been relayed.
    let feature = mumcord_engine::full_image::FEATURE;
    alice.wait_for_mumcord_peer(bob.session, feature).await;
    bob.wait_for_mumcord_peer(alice.session, feature).await;

    alice
        .engine
        .send_channel_message(alice.server_id, 0, "hello bob")
        .await
        .expect("sent");
    let message = bob
        .wait_for("alice's message", |e| match e {
            EngineEvent::MessageReceived(m) => Some((**m).clone()),
            _ => None,
        })
        .await;
    assert_eq!(message.sender_name, "alice");
    assert_eq!(message.sender_session, Some(alice.session));
    assert!(message.body.contains("hello bob"), "{}", message.body);

    alice.engine.disconnect(alice.server_id);
    let alice_session = alice.session;
    bob.wait_for("alice to leave", |e| match e {
        EngineEvent::UserRemoved { session, .. } if *session == alice_session => Some(()),
        _ => None,
    })
    .await;
    assert_eq!(server.users(), vec![(bob.session, "bob".to_owned())]);
}
