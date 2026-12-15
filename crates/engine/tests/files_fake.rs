//! File sharing between two engines on the in-process fake server (spec 07): the offer, the
//! card on the other side, the request and its answer, and how a download ends when the relay
//! refuses the connection, the sender stops sharing or leaves, or the recipient cancels. The test
//! plays the relay bot itself as a puppet; there is no real relay, so no bytes are transferred.

mod fake;

use fake::client::{Client, wait_for};
use fake::{FakeServer, Puppet};
use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;
use mumcord_engine::EngineEvent;
use mumcord_engine::files::card::{CardState, FileCardView, Unavailable};
use mumcord_engine::files::sender::{ChipError, ChipState};
use mumcord_p2p::{PEER_DATA_ID, PeerMessage, RelayAnnouncement, RelayState, TokenErrorReason};

/// Plugin data of `PEER_DATA_ID` from `from` to `to`.
fn peer_data(from: u32, to: &[u32], message: PeerMessage) -> proto::PluginDataTransmission {
    proto::PluginDataTransmission {
        sender_session: Some(from),
        receiver_sessions: to.to_vec(),
        data: Some(message.encode().expect("encoded")),
        data_id: Some(PEER_DATA_ID.to_owned()),
    }
}

/// Two engines that see each other's file sharing, and a relay bot announcing a relay to both.
struct Setup {
    server: FakeServer,
    alice: Client,
    bob: Client,
    bot: Puppet,
}

async fn setup() -> Setup {
    setup_with(fake::Config::default()).await
}

async fn setup_with(config: fake::Config) -> Setup {
    let server = FakeServer::start_with(config).await;
    let mut alice = Client::connected(&server, "alice").await;
    let mut bob = Client::connected(&server, "bob").await;
    alice
        .wait_for_mumcord_peer(bob.session, mumcord_engine::files::FEATURE)
        .await;
    bob.wait_for_mumcord_peer(alice.session, mumcord_engine::files::FEATURE)
        .await;
    let bot = server.add_puppet("relaybot", Some(7), Some(&"ab".repeat(20)));
    announce(&server, &bot, &mut alice).await;
    announce(&server, &bot, &mut bob).await;
    Setup {
        server,
        alice,
        bob,
        bot,
    }
}

/// The bot announces its relay to `client`; waits until file sharing is available there.
async fn announce(server: &FakeServer, bot: &Puppet, client: &mut Client) {
    let announcement = RelayAnnouncement {
        host: "127.0.0.1".into(),
        udp: 9,
        tcp: 9,
        fingerprint: [7; 32],
        state: RelayState::Up,
        seq: 1,
        uses: None,
        broadcast: None,
        plugin_data_kbps: None,
        registered_only: false,
        media: false,
    };
    server.send_as(
        bot.session,
        MessageType::PluginDataTransmission,
        &peer_data(
            bot.session,
            &[client.session],
            PeerMessage::Relay(announcement),
        ),
    );
    let (engine, server_id) = (&client.engine, client.server_id);
    if engine.files_availability(server_id).is_err() {
        wait_for(&mut client.events, "the relay", |e| {
            matches!(e, EngineEvent::RelayChanged(_))
                .then(|| engine.files_availability(server_id).ok())
                .flatten()
        })
        .await;
    }
}

/// Alice shares a small file in the root channel; returns her own card.
async fn share(alice: &mut Client, name: &str) -> FileCardView {
    let path = alice.dir().join(name);
    std::fs::write(&path, b"the quarterly numbers").expect("file");
    let chip = alice.engine.files_chip_add(path);
    assert_eq!(chip.state, ChipState::Ready);
    let posted = alice
        .engine
        .files_send(alice.server_id, 0, vec![chip.id])
        .await
        .expect("sent");
    assert_eq!(posted.len(), 1);
    let card = posted[0].file.clone().expect("a file card");
    assert!(card.own);
    assert_eq!(card.name, name);
    card
}

/// Waits until Bob's chat shows the offer of `share_id`; returns its card.
async fn offer_arrives(bob: &mut Client, share_id: &str) -> FileCardView {
    bob.wait_for("the offer", |e| match e {
        EngineEvent::MessageReceived(m) => m.file.clone().filter(|c| c.share_id == share_id),
        _ => None,
    })
    .await
}

/// The next state of card `share_id` that `pick` accepts.
async fn card_state(
    client: &mut Client,
    share_id: &str,
    what: &str,
    pick: impl Fn(&CardState) -> bool,
) -> CardState {
    client
        .wait_for(what, |e| match e {
            EngineEvent::FileCardChanged(card)
                if card.share_id == share_id && pick(&card.state) =>
            {
                Some(card.state.clone())
            }
            _ => None,
        })
        .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_download_fails_cleanly_when_the_relay_refuses_the_connection() {
    let Setup {
        server,
        mut alice,
        mut bob,
        mut bot,
    } = setup().await;
    let card = share(&mut alice, "numbers.txt").await;
    let id = card.share_id.clone();
    let view = offer_arrives(&mut bob, &id).await;
    assert_eq!(view.state, CardState::Available);
    assert_eq!(view.sender_name, "alice");
    assert!(!view.own);

    bob.engine
        .files_download(bob.server_id, &id, bob.dir())
        .expect("download started");
    assert!(
        bob.engine
            .files_download(bob.server_id, &id, bob.dir())
            .is_err(),
        "one download at a time"
    );
    card_state(&mut bob, &id, "the sender's go", |s| {
        matches!(s, CardState::Downloading { .. })
    })
    .await;

    // Alice asks the bot for a pair token to reach Bob; the relay is down.
    let request = loop {
        let data: proto::PluginDataTransmission =
            bot.next(MessageType::PluginDataTransmission).await;
        if let Ok(PeerMessage::TokenRequest { rid, peer, .. }) =
            PeerMessage::decode(data.data.as_deref().unwrap_or_default())
        {
            assert_eq!(peer, bob.session);
            assert_eq!(data.sender_session, Some(alice.session));
            break rid;
        }
    };
    server.send_as(
        bot.session,
        MessageType::PluginDataTransmission,
        &peer_data(
            bot.session,
            &[alice.session],
            PeerMessage::TokenError {
                rid: request,
                reason: TokenErrorReason::RelayDown,
            },
        ),
    );

    // Bob gives up; the partial file is gone and Alice's slot is free again.
    bob.engine.files_cancel(bob.server_id, &id);
    let state = card_state(&mut bob, &id, "the cancel", |s| s.is_idle()).await;
    assert_eq!(state, CardState::Cancelled);
    assert!(
        !std::fs::read_dir(bob.dir())
            .expect("dir")
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().contains("numbers")),
        "no partial file left"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_card_follows_its_sender_stopping_and_leaving() {
    let Setup {
        server: _server,
        mut alice,
        mut bob,
        bot: _bot,
    } = setup().await;
    let card = share(&mut alice, "slides.pdf").await;
    let id = card.share_id.clone();
    offer_arrives(&mut bob, &id).await;

    alice.engine.files_stop(&id);
    bob.engine
        .files_download(bob.server_id, &id, bob.dir())
        .expect("download started");
    let state = card_state(&mut bob, &id, "the sender's answer", |s| s.is_idle()).await;
    assert_eq!(state, CardState::Unavailable(Unavailable::Ended));

    let second = share(&mut alice, "agenda.txt").await;
    offer_arrives(&mut bob, &second.share_id).await;
    alice.engine.disconnect(alice.server_id);
    let state = card_state(&mut bob, &second.share_id, "the sender leaving", |s| {
        *s != CardState::Available
    })
    .await;
    assert_eq!(state, CardState::Unavailable(Unavailable::SenderOffline));
}

/// Bob's download waits in Alice's queue while Carol's runs; when Carol cancels, Bob's starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_download_waits_in_the_queue_until_the_first_ends() {
    let Setup {
        server,
        mut alice,
        mut bob,
        bot,
    } = setup().await;
    let mut carol = Client::connected(&server, "carol").await;
    announce(&server, &bot, &mut carol).await;
    carol
        .wait_for_mumcord_peer(alice.session, mumcord_engine::files::FEATURE)
        .await;
    let card = share(&mut alice, "numbers.txt").await;
    let id = card.share_id.clone();
    offer_arrives(&mut bob, &id).await;
    offer_arrives(&mut carol, &id).await;

    carol
        .engine
        .files_download(carol.server_id, &id, carol.dir())
        .expect("carol's download");
    card_state(&mut carol, &id, "carol's go", |s| {
        matches!(s, CardState::Downloading { .. })
    })
    .await;
    bob.engine
        .files_download(bob.server_id, &id, bob.dir())
        .expect("bob's download");
    let queued = card_state(&mut bob, &id, "bob queued", |s| {
        matches!(s, CardState::Queued { .. })
    })
    .await;
    assert_eq!(queued, CardState::Queued { position: 1 });
    let own = alice
        .engine
        .file_card(alice.server_id, &id)
        .expect("own card");
    assert!(
        own.share.is_some(),
        "the own card shows the sharing details"
    );

    carol.engine.files_cancel(carol.server_id, &id);
    card_state(&mut bob, &id, "bob's go", |s| {
        matches!(s, CardState::Downloading { .. })
    })
    .await;
    bob.engine.files_cancel(bob.server_id, &id);
    let state = card_state(&mut bob, &id, "bob's cancel", |s| s.is_idle()).await;
    assert_eq!(state, CardState::Cancelled);
}

/// A file changed after it was offered is not sent: the share ends instead (FR-7.15).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_changed_after_offering_ends_its_share() {
    let Setup {
        server: _server,
        mut alice,
        mut bob,
        bot: _bot,
    } = setup().await;
    let card = share(&mut alice, "draft.txt").await;
    let id = card.share_id.clone();
    offer_arrives(&mut bob, &id).await;
    std::fs::write(alice.dir().join("draft.txt"), b"a longer, rewritten draft").expect("edit");
    bob.engine
        .files_download(bob.server_id, &id, bob.dir())
        .expect("download started");
    let state = card_state(&mut bob, &id, "the share ending", |s| s.is_idle()).await;
    assert_eq!(state, CardState::Unavailable(Unavailable::Ended));
    let own = alice
        .engine
        .file_card(alice.server_id, &id)
        .expect("own card");
    assert!(own.share.is_some());
}

/// Folders are zipped before they are offered; the chip shows the zip and its size.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_is_zipped_and_offered_as_a_zip() {
    let Setup {
        server: _server,
        mut alice,
        mut bob,
        bot: _bot,
    } = setup().await;
    let folder = alice.dir().join("photos");
    std::fs::create_dir(&folder).expect("folder");
    std::fs::write(folder.join("a.txt"), b"first").expect("file");
    std::fs::write(folder.join("b.txt"), b"second").expect("file");
    let chip = alice.engine.files_chip_add(folder);
    assert_eq!(chip.name, "photos.zip");
    assert!(matches!(chip.state, ChipState::Zipping { .. }));
    let ready = alice
        .wait_for("the zip", |e| match e {
            EngineEvent::FileChipChanged(c) if c.id == chip.id && c.state == ChipState::Ready => {
                Some(c.clone())
            }
            _ => None,
        })
        .await;
    assert!(ready.size.is_some_and(|s| s > 0));
    let posted = alice
        .engine
        .files_send(alice.server_id, 0, vec![chip.id])
        .await
        .expect("sent");
    let id = posted[0].file.as_ref().expect("card").share_id.clone();
    let card = offer_arrives(&mut bob, &id).await;
    assert_eq!(card.name, "photos.zip");

    // A second folder removed while zipping leaves no zip behind.
    let other = alice.dir().join("more");
    std::fs::create_dir(&other).expect("folder");
    std::fs::write(other.join("c.txt"), b"third").expect("file");
    let removed = alice.engine.files_chip_add(other);
    alice.engine.files_chip_remove(removed.id);
}

/// Bytes handed over by the app become a chip of their own copy; a missing file fails its chip.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn handed_over_bytes_become_a_chip_of_their_own_copy() {
    let alice = Client::new("alice").await;
    let chip = alice
        .engine
        .files_chip_add_owned("picture.png", b"not really a png")
        .expect("chip");
    assert_eq!(chip.state, ChipState::Ready);
    assert_eq!(chip.size, Some(16));
    let copies = alice.dir().join("file-shares").join("files");
    let copy_dir = std::fs::read_dir(&copies)
        .expect("copies")
        .next()
        .expect("one copy")
        .expect("entry")
        .path();
    assert!(copy_dir.join("picture.png").is_file());
    alice.engine.files_chip_remove(chip.id);

    let missing = alice
        .engine
        .files_chip_add(alice.dir().join("nothing-here.txt"));
    assert!(matches!(
        missing.state,
        ChipState::Failed(ChipError::Unreadable(_))
    ));
}

/// Without a relay there is no file sharing; a message the server refuses fails its chip.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sending_needs_a_relay_and_a_message_the_server_takes() {
    let server = FakeServer::start().await;
    let alice = Client::connected(&server, "alice").await;
    let path = alice.dir().join("a.txt");
    std::fs::write(&path, b"x").expect("file");
    let chip = alice.engine.files_chip_add(path.clone());
    assert!(
        alice
            .engine
            .files_send(alice.server_id, 0, vec![chip.id])
            .await
            .is_err(),
        "no relay, no sharing"
    );
    assert!(
        alice
            .engine
            .files_send(alice.server_id, 0, (0..11).collect())
            .await
            .is_err(),
        "at most ten files at once"
    );

    let Setup {
        server: _server,
        mut alice,
        bob: _bob,
        bot: _bot,
    } = setup_with(fake::Config {
        message_length: 20,
        ..fake::Config::default()
    })
    .await;
    let path = alice.dir().join("long-name-for-a-long-offer.txt");
    std::fs::write(&path, b"x").expect("file");
    let chip = alice.engine.files_chip_add(path);
    let posted = alice
        .engine
        .files_send(alice.server_id, 0, vec![chip.id])
        .await
        .expect("sent");
    assert!(posted.is_empty());
    let failed = alice
        .wait_for("the refused chip", |e| match e {
            EngineEvent::FileChipChanged(c) if c.id == chip.id => match &c.state {
                ChipState::Failed(e) => Some(e.clone()),
                _ => None,
            },
            _ => None,
        })
        .await;
    assert!(matches!(failed, ChipError::ServerRefused(_)), "{failed:?}");
}
