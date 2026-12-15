//! The plugin bridge on an engine connected to the fake server: what plugins learn about the
//! session, its chat and plugin data, and what they may send.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;

use super::*;
use crate::chat::test_support::{ExpectWhere, connect};
use crate::test_server::{Connected, FakeUser, OWN_SESSION, WAIT, Welcome};

/// Lobby (1) under Root (0), the own channel; Alex (2, registered), Bea (3, unregistered) and
/// Cy (4, registered) in Root, Dee (6) in the Lobby.
fn welcome() -> Welcome {
    let mut welcome = Welcome::default().channel(1, 0, "Lobby");
    for (session, name, channel, hash, user_id) in [
        (2, "Alex", 0, "aa11", Some(7)),
        (3, "Bea", 0, "bb22", None),
        (4, "Cy", 0, "cc33", Some(8)),
        (6, "Dee", 1, "dd44", None),
    ] {
        welcome.users.push(FakeUser {
            session,
            name: name.into(),
            channel,
            hash: Some(hash.into()),
            user_id,
        });
    }
    welcome
}

async fn setup(welcome: Welcome) -> (Connected, mpsc::Receiver<PluginEngineEvent>) {
    let c = connect(welcome, "Me").await;
    let rx = c.engine.plugin_events().expect("plugin events");
    assert!(c.engine.plugin_events().is_none(), "one consumer only");
    (c, rx)
}

async fn next<T>(
    rx: &mut mpsc::Receiver<PluginEngineEvent>,
    mut pick: impl FnMut(PluginEngineEvent) -> Option<T>,
) -> T {
    tokio::time::timeout(WAIT, async {
        loop {
            if let Some(found) = pick(rx.recv().await.expect("event stream")) {
                return found;
            }
        }
    })
    .await
    .expect("plugin event")
}

fn data(c: &Connected, sender: Option<u32>, data_id: &str, data: Vec<u8>) {
    c.server.send(
        MessageType::PluginDataTransmission,
        &proto::PluginDataTransmission {
            sender_session: sender,
            receiver_sessions: vec![OWN_SESSION],
            data: Some(data),
            data_id: Some(data_id.into()),
        },
    );
}

fn text(c: &Connected, actor: u32, channel: Option<u32>, tree: Option<u32>, message: &str) {
    c.server.send(
        MessageType::TextMessage,
        &proto::TextMessage {
            actor: Some(actor),
            channel_id: channel.into_iter().collect(),
            tree_id: tree.into_iter().collect(),
            message: message.into(),
            ..Default::default()
        },
    );
}

/// The next `mumcord.p.dice` message from someone: sender session and data.
async fn peer_data(rx: &mut mpsc::Receiver<PluginEngineEvent>) -> (u32, Vec<u8>) {
    next(rx, |e| match e {
        PluginEngineEvent::PeerData { sender, data, .. } => Some((sender.session, data)),
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugin_data_reaches_plugins_only_within_the_rules() {
    let (c, mut rx) = setup(welcome()).await;
    let sid = c.server_id;
    let supported = next(&mut rx, |e| match e {
        PluginEngineEvent::SharedState { supported, .. } => Some(supported),
        _ => None,
    })
    .await;
    assert!(supported);
    assert!(c.engine.plugin_shared_supported(sid));
    let around: Vec<u32> = c
        .engine
        .plugin_presence(sid)
        .into_iter()
        .map(|p| p.session)
        .collect();
    assert_eq!(around, vec![2, 3, 4]);

    data(&c, Some(2), "mumcord.p.dice", b"one".to_vec());
    assert_eq!(peer_data(&mut rx).await, (2, b"one".to_vec()));
    // Not plugin traffic, without a sender, or too large: dropped.
    data(&c, Some(2), "mumcord.other", b"x".to_vec());
    data(&c, None, "mumcord.p.dice", b"x".to_vec());
    data(&c, Some(2), "mumcord.p.dice", vec![0; PLUGIN_DATA_MAX + 1]);
    // Server plugin lists: an unregistered sender is dropped; the first registered one is
    // pinned and every other one dropped.
    data(&c, Some(3), SERVER_PLUGINS_ID, b"list".to_vec());
    data(&c, Some(2), SERVER_PLUGINS_ID, b"list".to_vec());
    data(&c, Some(4), SERVER_PLUGINS_ID, b"list".to_vec());
    data(&c, Some(2), SERVER_PLUGINS_ID, b"again".to_vec());
    data(&c, Some(3), ANNOUNCE_ID, b"two".to_vec());
    let mut lists = Vec::new();
    let announced = next(&mut rx, |e| match e {
        PluginEngineEvent::ServerPlugins { sender, data, .. } => {
            lists.push((sender.session, data));
            None
        }
        PluginEngineEvent::PeerData {
            sender, data_id, ..
        } => Some((sender.session, data_id)),
        _ => None,
    })
    .await;
    assert_eq!(announced, (3, ANNOUNCE_ID.to_owned()));
    assert_eq!(
        lists,
        vec![(2, b"list".to_vec()), (2, b"again".to_vec())],
        "only the pinned sender"
    );
    let stats = c.engine.plugin_stats(sid);
    assert_eq!(
        (stats.oversized_dropped, stats.unregistered_dropped),
        (1, 2)
    );

    // Bea gets blocked: she vanishes for plugins and her data is dropped and counted.
    c.engine.block_session(sid, 3).expect("block");
    let left = next(&mut rx, |e| match e {
        PluginEngineEvent::Left { peer, .. } => Some(peer.session),
        _ => None,
    })
    .await;
    assert_eq!(left, 3);
    data(&c, Some(3), "mumcord.p.dice", b"blocked".to_vec());
    data(&c, Some(3), "mumcord.other", b"blocked".to_vec());
    data(&c, Some(2), "mumcord.p.dice", b"after".to_vec());
    assert_eq!(peer_data(&mut rx).await, (2, b"after".to_vec()));
    assert_eq!(c.engine.plugin_stats(sid).blocked_dropped, 1);

    // Mentions: only from people plugins may see.
    c.engine.plugin_mentioned(sid, 3).expect("blocked");
    c.engine.plugin_mentioned(sid, OWN_SESSION).expect("own");
    c.engine.plugin_mentioned(sid, 99).expect("unknown");
    c.engine.plugin_mentioned(sid, 2).expect("mention");
    let mentioned = next(&mut rx, |e| match e {
        PluginEngineEvent::Mentioned { sender, .. } => Some(sender.session),
        _ => None,
    })
    .await;
    assert_eq!(mentioned, 2);
    assert!(c.engine.plugin_mentioned(sid + 1000, 2).is_err());

    c.engine.disconnect(sid);
    let gone = next(&mut rx, |e| match e {
        PluginEngineEvent::Disconnected { server_id } => Some(server_id),
        _ => None,
    })
    .await;
    assert_eq!(gone, sid);
    assert!(!c.engine.plugin_shared_supported(sid));
    assert!(c.engine.plugin_presence(sid).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chat_reaches_plugins_as_activity_triggers_and_matches() {
    let (c, mut rx) = setup(welcome()).await;
    let sid = c.server_id;
    c.engine
        .plugin_set_chat_patterns(Some(regex::RegexSet::new(["hello"]).expect("patterns")));
    text(&c, 2, Some(0), None, "!roll 2d6");
    let trigger = next(&mut rx, |e| match e {
        PluginEngineEvent::ChatTrigger {
            sender,
            channel,
            trigger,
            args,
            message_id,
            ..
        } => Some((
            sender.session,
            channel.id,
            trigger,
            args,
            message_id.is_some(),
        )),
        _ => None,
    })
    .await;
    assert_eq!(trigger, (2, 0, "!roll".into(), "2d6".into(), true));
    // A tree message counts for the own channel; one in another channel matches nothing.
    text(&c, 6, Some(1), None, "hello lobby");
    text(&c, 2, None, Some(0), "hello there");
    let mut activity = Vec::new();
    let matched = next(&mut rx, |e| match e {
        PluginEngineEvent::ChatActivity {
            sender, channel, ..
        } => {
            activity.push((sender.session, channel.id));
            None
        }
        PluginEngineEvent::ChatMatch {
            sender,
            channel,
            text,
            ..
        } => Some((sender.session, channel.id, text)),
        _ => None,
    })
    .await;
    assert_eq!(matched, (2, 0, "hello there".into()));
    assert_eq!(activity, vec![(2, 0), (6, 1)]);
    // The user's own channel message is activity too.
    c.engine
        .send_channel_message(sid, 0, "hello from me")
        .await
        .expect("sent");
    let own = next(&mut rx, |e| match e {
        PluginEngineEvent::ChatMatch { sender, text, .. } => Some((sender.session, text)),
        _ => None,
    })
    .await;
    assert_eq!(own, (OWN_SESSION, "hello from me".into()));
    text(&c, 2, Some(0), None, "[Dice] rolled 5");
    text(&c, 2, Some(0), None, "nothing to see");
    for _ in 0..2 {
        next(&mut rx, |e| {
            matches!(e, PluginEngineEvent::ChatActivity { .. }).then_some(())
        })
        .await;
    }

    // The history replay holds only what plugins could have seen live.
    let lines = c.engine.plugin_stored_lines(sid, 0, 50).expect("lines");
    let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(
        texts,
        vec![
            "!roll 2d6",
            "hello there",
            "hello from me",
            "[Dice] rolled 5"
        ]
    );
    assert_eq!(lines[0].trigger, Some(("!roll".into(), "2d6".into())));
    assert_eq!(lines[0].sender.session, 0);
    assert!(
        c.engine
            .plugin_stored_lines(sid, 1, 50)
            .expect("lines")
            .is_empty()
    );
    assert!(c.engine.plugin_stored_lines(sid + 1000, 0, 50).is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugin_messages_go_only_to_capable_people_plugins_may_see() {
    let (c, mut rx) = setup(welcome()).await;
    let sid = c.server_id;
    data(
        &c,
        Some(2),
        crate::mumcord::DATA_ID,
        crate::mumcord::encode(false),
    );
    let capable = next(&mut rx, |e| match e {
        PluginEngineEvent::PeerCapable {
            session, plugins, ..
        } => Some((session, plugins)),
        _ => None,
    })
    .await;
    assert_eq!(capable, (2, true));
    c.engine
        .plugin_send(
            sid,
            &[2, 2, 3, 99, OWN_SESSION],
            "mumcord.p.dice",
            b"x".to_vec(),
        )
        .expect("sent");
    let sent: proto::PluginDataTransmission = tokio::task::block_in_place(|| {
        c.server.expect_where(
            MessageType::PluginDataTransmission,
            |m: &proto::PluginDataTransmission| m.data_id.as_deref() == Some("mumcord.p.dice"),
        )
    });
    assert_eq!(sent.receiver_sessions, vec![2]);
    assert_eq!(sent.data(), b"x");

    let send = |to: &[u32], id: &str, len: usize| {
        c.engine
            .plugin_send(sid, to, id, vec![0; len])
            .expect_err("refused")
    };
    assert_eq!(send(&[2], "mumcord.other", 1), PluginSendError::InvalidId);
    assert_eq!(send(&[2], SERVER_PLUGINS_ID, 1), PluginSendError::InvalidId);
    assert_eq!(
        send(&[2], ANNOUNCE_ID, PLUGIN_DATA_MAX + 1),
        PluginSendError::TooLarge
    );
    assert_eq!(send(&[3, 4], ANNOUNCE_ID, 1), PluginSendError::NoRecipients);
    assert_eq!(
        c.engine
            .plugin_send(sid + 1000, &[2], ANNOUNCE_ID, Vec::new())
            .expect_err("refused"),
        PluginSendError::NotConnected
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn servers_before_1_4_have_no_shared_plugin_features() {
    let welcome = Welcome {
        version_v2: (1u64 << 48) | (3u64 << 32),
        ..welcome()
    };
    let (c, mut rx) = setup(welcome).await;
    let supported = next(&mut rx, |e| match e {
        PluginEngineEvent::SharedState { supported, .. } => Some(supported),
        _ => None,
    })
    .await;
    assert!(!supported);
    assert_eq!(
        c.engine
            .plugin_send(c.server_id, &[2], ANNOUNCE_ID, Vec::new())
            .expect_err("refused"),
        PluginSendError::Unsupported
    );
}
