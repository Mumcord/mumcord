//! Whether the relay can carry plugin data, and the 1:1 send queues, on a connected engine.

use mumcord_p2p::PeerMessage;
use mumcord_store::P2pMode;

use super::*;
use crate::chat::test_support::connect;
use crate::peer::test_bot;
use crate::test_server::Welcome;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn availability_follows_the_announcement_and_the_p2p_mode() {
    let mut c = connect(Welcome::default().channel(1, 0, "Lobby"), "Me").await;
    let sid = c.server_id;
    assert_eq!(
        c.engine.plugin_relay_availability(sid).await,
        PluginRelayAvailability::NoRelay
    );
    // A bot older than plugin data announces no uses.
    test_bot::announce(&mut c, test_bot::announcement(7, 1)).await;
    assert_eq!(
        c.engine.plugin_relay_availability(sid).await,
        PluginRelayAvailability::UseNotAllowed
    );
    let mut ann = test_bot::announcement(7, 2);
    ann.uses = Some(vec![RelayUse::PluginData]);
    ann.plugin_data_kbps = Some(64);
    test_bot::send(&c, test_bot::BOT, &PeerMessage::Relay(ann));
    c.event(|e| matches!(e, crate::session::EngineEvent::RelayChanged(_)).then_some(()))
        .await;
    assert_eq!(
        c.engine.plugin_relay_availability(sid).await,
        PluginRelayAvailability::Available { kbps: Some(64) }
    );
    // Direct connections only: the relay is not for this user.
    let mut settings = c.engine.settings().expect("settings");
    settings.p2p_mode = P2pMode::DirectOnly;
    c.engine.update_settings(settings).await.expect("settings");
    assert_eq!(
        c.engine.plugin_relay_availability(sid).await,
        PluginRelayAvailability::NotAllowedHere
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_person_gets_one_queue_and_switching_off_ends_them() {
    let c = connect(Welcome::default(), "Me").await;
    let sid = c.server_id;
    let relay = c.engine.direct().plugin_relay();
    let queued = |session: u32| {
        lock(&relay.state)
            .queues
            .get(&(sid, session))
            .is_some_and(|q| !q.is_closed())
    };
    let seq = |session: u32| {
        lock(&relay.state)
            .seqs
            .get(&((sid, session), "dice".to_owned()))
            .copied()
    };
    // Without a valid plugin id nothing is queued.
    c.engine
        .plugin_relay_send(sid, 2, "", (1, 0), b"x".to_vec());
    assert!(!queued(2));
    c.engine
        .plugin_relay_send(sid, 2, "dice", (1, 0), b"x".to_vec());
    c.engine
        .plugin_relay_send(sid, 2, "dice", (1, 0), b"y".to_vec());
    assert!(queued(2));
    assert_eq!(seq(2), Some(2));
    assert_eq!(lock(&relay.state).queues.len(), 1);

    c.engine.plugin_relay_set_enabled(false);
    assert!(!relay.enabled());
    assert!(!queued(2));
    c.engine
        .plugin_relay_send(sid, 2, "dice", (1, 0), b"z".to_vec());
    assert!(!queued(2));
    assert_eq!(
        seq(2),
        Some(2),
        "the sequence keeps counting from where it was"
    );
    c.engine.plugin_relay_set_enabled(true);
    c.engine
        .plugin_relay_send(sid, 2, "dice", (1, 0), b"z".to_vec());
    assert_eq!(seq(2), Some(3));
}

#[test]
fn plugin_bytes_show_only_their_length() {
    assert_eq!(format!("{:?}", Opaque(vec![1, 2, 3])), "<3 bytes>");
}
