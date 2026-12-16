//! A relay bot played by the test against the fake server: it joins as a registered user,
//! announces a relay and answers the engine's relay messages.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;
use mumcord_p2p::{PEER_DATA_ID, PeerMessage, RelayAnnouncement, RelayState};

use crate::chat::test_support::ExpectWhere;
use crate::session::EngineEvent;
use crate::test_server::{Connected, OWN_SESSION};

/// The bot's session.
pub(crate) const BOT: u32 = 5;
/// The bot's certificate hash.
pub(crate) const BOT_HASH: &str = "b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0";

/// An announcement of a relay on this machine where nothing listens: connecting to it fails.
pub(crate) fn announcement(fp: u8, seq: u32) -> RelayAnnouncement {
    let tcp = std::net::TcpListener::bind("127.0.0.1:0").expect("tcp");
    let udp = std::net::UdpSocket::bind("127.0.0.1:0").expect("udp");
    RelayAnnouncement {
        host: "127.0.0.1".to_owned(),
        udp: udp.local_addr().expect("udp addr").port(),
        tcp: tcp.local_addr().expect("tcp addr").port(),
        fingerprint: [fp; 32],
        state: RelayState::Up,
        seq,
        uses: None,
        broadcast: None,
        plugin_data_kbps: None,
        registered_only: false,
        media: false,
    }
}

/// `session` joins with `hash`, registered when `user_id` is set.
pub(crate) fn join(c: &Connected, session: u32, hash: &str, user_id: Option<u32>) {
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(session),
            name: Some(format!("Relay{session}")),
            channel_id: Some(1),
            hash: Some(hash.to_owned()),
            user_id,
            ..Default::default()
        },
    );
}

/// Relay discovery data from `sender` to the engine.
pub(crate) fn send_raw(c: &Connected, sender: u32, data: Vec<u8>) {
    c.server.send(
        MessageType::PluginDataTransmission,
        &proto::PluginDataTransmission {
            sender_session: Some(sender),
            receiver_sessions: vec![OWN_SESSION],
            data: Some(data),
            data_id: Some(PEER_DATA_ID.to_owned()),
        },
    );
}

pub(crate) fn send(c: &Connected, sender: u32, message: &PeerMessage) {
    send_raw(c, sender, message.encode().expect("encode"));
}

/// The next relay message the engine sent to the bot.
pub(crate) fn received(c: &Connected) -> PeerMessage {
    let m: proto::PluginDataTransmission = tokio::task::block_in_place(|| {
        c.server.expect_where(
            MessageType::PluginDataTransmission,
            |m: &proto::PluginDataTransmission| m.data_id.as_deref() == Some(PEER_DATA_ID),
        )
    });
    assert_eq!(m.receiver_sessions, vec![BOT]);
    PeerMessage::decode(m.data()).expect("relay message")
}

/// The registered bot joins and announces `ann`; returns once the engine shows the relay.
pub(crate) async fn announce(c: &mut Connected, ann: RelayAnnouncement) {
    join(c, BOT, BOT_HASH, Some(42));
    send(c, BOT, &PeerMessage::Relay(ann));
    c.event(|e| matches!(e, EngineEvent::RelayChanged(_)).then_some(()))
        .await;
}
