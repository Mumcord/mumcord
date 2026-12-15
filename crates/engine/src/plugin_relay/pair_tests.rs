//! The 1:1 plugin-data stream over a direct QUIC connection on this machine: the sender's queue
//! with its resend on a fresh stream, and the receiver's checks.

use mumble_client_protocol::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use mumble_client_protocol::{ClientIdentity, cert_hash};
use mumcord_p2p::{P2p, P2pConfig, PeerConnection};

use super::*;
use crate::chat::test_support::connect;
use crate::test_server::{Connected, Welcome};

fn identity() -> (ClientIdentity, String) {
    let generated =
        rcgen::generate_simple_self_signed(vec!["mumcord-test".to_owned()]).expect("cert");
    let hash = cert_hash(generated.cert.der());
    let identity = ClientIdentity {
        chain: vec![CertificateDer::clone(generated.cert.der())],
        key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
            generated.signing_key.serialize_der(),
        )),
    };
    (identity, hash)
}

fn p2p(identity: &ClientIdentity) -> P2p {
    P2p::new(
        identity,
        P2pConfig {
            port_mapping: false,
            allow_loopback: true,
            ..P2pConfig::default()
        },
    )
}

/// Both ends of a direct connection on this machine.
async fn pair() -> (PeerConnection, PeerConnection) {
    let (alice, alice_hash) = identity();
    let (bob, bob_hash) = identity();
    let offer = p2p(&alice).offer(&bob_hash).await.expect("offer");
    let answer = p2p(&bob)
        .answer(offer.signal(), &alice_hash)
        .await
        .expect("answer");
    let reply = answer.signal().clone();
    let (a, b) = tokio::join!(offer.complete(&reply), answer.connect());
    (a.expect("offering side"), b.expect("answering side"))
}

fn envelope(seq: u64, data: &[u8]) -> Vec<u8> {
    envelope::encode(&Envelope {
        api_major: 1,
        api_minor: 2,
        seq,
        plugin: "dice".into(),
        data: data.to_vec(),
    })
    .expect("envelope")
}

async fn next_data(c: &mut Connected) -> (u32, Vec<u8>) {
    c.event(|e| match e {
        EngineEvent::PluginRelayData {
            session,
            plugin,
            api,
            data,
        } => {
            assert_eq!((plugin.as_str(), api), ("dice", (1, 2)));
            Some((session, data.0))
        }
        _ => None,
    })
    .await
}

/// Hands every plugin-data stream `conn` accepts to the engine as `key`'s.
fn receive(c: &Connected, key: Key, conn: &PeerConnection) -> tokio::task::JoinHandle<()> {
    let engine = c.engine.downgrade();
    let conn = conn.connection().clone();
    tokio::spawn(async move {
        while let Ok(mut recv) = conn.accept_uni().await {
            let mut kind = [0u8; 1];
            recv.read_exact(&mut kind).await.expect("kind");
            assert_eq!(kind, [STREAM_PLUGIN_DATA]);
            tokio::spawn(accept(engine.clone(), key, recv));
        }
    })
}

async fn open_on(conn: &PeerConnection) -> Result<SendStream, DirectError> {
    let mut send = conn
        .connection()
        .open_uni()
        .await
        .map_err(|e| DirectError::Stream(e.to_string()))?;
    send.write_all(&[STREAM_PLUGIN_DATA])
        .await
        .map_err(|e| DirectError::Stream(e.to_string()))?;
    Ok(send)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queued_messages_arrive_once_and_in_order_even_after_a_broken_stream() {
    let mut c = connect(Welcome::default(), "Me").await;
    let key = (c.server_id, 10);
    let (broken, _broken_peer) = pair().await;
    let (ours, theirs) = pair().await;
    let _receiver = receive(&c, key, &theirs);
    let (tx, rx) = mpsc::unbounded_channel();
    // The first stream cannot be opened, the second breaks before anything is written on it,
    // the next one works.
    let mut opened = 0;
    let task = tokio::spawn(send_queued(
        c.engine.downgrade(),
        key,
        rx,
        async move || {
            opened += 1;
            match opened {
                1 => Err(DirectError::NotConnected),
                2 => {
                    let stream = open_on(&broken).await;
                    broken.close();
                    stream
                }
                _ => open_on(&ours).await,
            }
        },
    ));
    // Dropped: no stream for it. The next one is sent once more on a fresh stream.
    tx.send(envelope(1, b"lost")).expect("queued");
    tx.send(envelope(2, b"two")).expect("queued");
    tx.send(envelope(3, b"three")).expect("queued");
    assert_eq!(next_data(&mut c).await, (10, b"two".to_vec()));
    assert_eq!(next_data(&mut c).await, (10, b"three".to_vec()));
    // A full-size message, then one that has to wait for the relay's per-sender rate.
    let big = vec![5u8; envelope::MAX_DATA];
    let paced = vec![6u8; 4096];
    tx.send(envelope(4, &big)).expect("queued");
    tx.send(envelope(5, &paced)).expect("queued");
    assert_eq!(next_data(&mut c).await, (10, big));
    assert_eq!(next_data(&mut c).await, (10, paced));
    drop(tx);
    task.await.expect("outbox ends with its queue");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_receiver_drops_repeats_and_invalid_messages_and_stops_on_oversize_or_switch_off() {
    let mut c = connect(Welcome::default(), "Me").await;
    let key = (c.server_id, 11);
    let (ours, theirs) = pair().await;
    let _receiver = receive(&c, key, &theirs);
    let mut send = open_on(&ours).await.expect("stream");
    for bytes in [
        envelope(1, b"one"),
        b"not an envelope".to_vec(),
        envelope(1, b"repeat"),
        envelope(2, b"two"),
    ] {
        write(&mut send, &bytes).await.expect("written");
    }
    assert_eq!(next_data(&mut c).await, (11, b"one".to_vec()));
    assert_eq!(next_data(&mut c).await, (11, b"two".to_vec()));
    // A message larger than any envelope stops the stream.
    send.write_all(&u32::MAX.to_be_bytes())
        .await
        .expect("prefix");
    assert!(send.stopped().await.expect("stopped").is_some());

    // Switched off: the next message stops the stream undelivered.
    let mut send = open_on(&ours).await.expect("stream");
    c.engine.plugin_relay_set_enabled(false);
    write(&mut send, &envelope(3, b"off"))
        .await
        .expect("written");
    assert!(send.stopped().await.expect("stopped").is_some());
    c.engine.plugin_relay_set_enabled(true);
    // A stream that ends mid-message delivers nothing more.
    let mut send = open_on(&ours).await.expect("stream");
    write(&mut send, &envelope(4, b"four"))
        .await
        .expect("written");
    send.write_all(&[0, 0, 0, 9, 1]).await.expect("partial");
    send.finish().expect("finish");
    assert_eq!(next_data(&mut c).await, (11, b"four".to_vec()));
}
