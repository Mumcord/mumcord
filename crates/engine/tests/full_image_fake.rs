//! Full-size images (FR-1.60c, FR-2.37) between two engines on the in-process fake server:
//! fetched from the sender over plugin data or a direct connection, from the cache, refused
//! when the sender does not offer them or does not have them, cancelled by the viewer, and
//! given up when the sender leaves.

mod fake;

use std::io::Cursor;

use fake::FakeServer;
use fake::client::Client;
use image::{ImageFormat, Rgb, RgbImage};
use mumcord_engine::EngineEvent;
use mumcord_engine::full_image::{FEATURE, FullRef};
use mumcord_engine::store::Consent;

/// A noisy PNG (does not compress), `width * height * 3` bytes and more.
fn picture(width: u32, height: u32, seed: u32) -> Vec<u8> {
    let mut state = seed | 1;
    let image = RgbImage::from_fn(width, height, |_, _| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let [r, g, b, _] = state.to_le_bytes();
        Rgb([r, g, b])
    });
    let mut out = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .expect("png");
    out
}

/// Alice and Bob on one server, each knowing the other runs Mumcord with full images.
/// `direct` is both users' answer to direct connections.
async fn pair(direct: Consent) -> (FakeServer, Client, Client) {
    let server = FakeServer::start().await;
    let mut alice = Client::new("alice").await;
    let mut bob = Client::new("bob").await;
    for client in [&alice, &bob] {
        client
            .settings(|s| s.allow_direct_connections = direct)
            .await;
    }
    alice.connect(&server).await;
    bob.connect(&server).await;
    bob.wait_for_mumcord_peer(alice.session, FEATURE).await;
    alice.wait_for_mumcord_peer(bob.session, FEATURE).await;
    (server, alice, bob)
}

/// Bob's fetch of `reference` from Alice's session, run in the background.
fn fetch(
    bob: &Client,
    reference: &str,
    session: Option<u32>,
    cert: Option<String>,
) -> tokio::task::JoinHandle<Option<String>> {
    let engine = bob.engine.clone();
    let server_id = bob.server_id;
    let reference = reference.to_owned();
    tokio::spawn(async move {
        engine
            .full_image_fetch(server_id, &reference, session, cert)
            .await
    })
}

/// The last progress event of `reference`, once everything arrived.
async fn loaded(bob: &mut Client, reference: &str, total: u32) {
    bob.wait_for("the last progress event", |e| match e {
        EngineEvent::FullImageProgress {
            reference: r,
            received,
            total: t,
        } if r == reference && *t == total && *received == total => Some(()),
        _ => None,
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_image_comes_over_plugin_data_and_then_from_the_cache() {
    let (_server, alice, mut bob) = pair(Consent::No).await;
    let original = picture(40, 30, 7);
    let reference = alice
        .engine
        .full_image_keep(original.clone())
        .await
        .expect("kept");
    assert_eq!(
        FullRef::parse(&reference, usize::MAX),
        Some(FullRef::of(&original))
    );

    let running = fetch(&bob, &reference, Some(alice.session), None);
    let total = u32::try_from(original.len()).expect("size");
    loaded(&mut bob, &reference, total).await;
    let data_url = running.await.expect("task").expect("full image");
    assert!(data_url.starts_with("data:image/png;base64,"), "{data_url}");

    // Cached now: no sender needed.
    assert_eq!(
        bob.engine
            .full_image_fetch(bob.server_id, &reference, None, None)
            .await,
        Some(data_url)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sender_is_found_by_certificate_after_a_new_session() {
    let (server, alice, mut bob) = pair(Consent::No).await;
    let cert = server
        .cert_hash(alice.session)
        .expect("alice has a certificate");
    let original = picture(10, 10, 3);
    let reference = alice
        .engine
        .full_image_keep(original.clone())
        .await
        .expect("kept");
    // An old session that no longer exists, but the certificate still finds Alice.
    let running = fetch(&bob, &reference, Some(999), Some(cert));
    let total = u32::try_from(original.len()).expect("size");
    loaded(&mut bob, &reference, total).await;
    assert!(running.await.expect("task").is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_is_fetched_from_unknown_people_or_oneself() {
    let (_server, alice, bob) = pair(Consent::No).await;
    let reference = alice
        .engine
        .full_image_keep(picture(8, 8, 1))
        .await
        .expect("kept");
    let other = FullRef::of(&picture(9, 9, 2)).to_string();
    assert_eq!(
        bob.engine
            .full_image_fetch(bob.server_id, &reference, Some(999), None)
            .await,
        None,
        "nobody with that session"
    );
    assert_eq!(
        bob.engine
            .full_image_fetch(bob.server_id, &other, Some(bob.session), None)
            .await,
        None,
        "not from oneself"
    );
    assert_eq!(
        bob.engine
            .full_image_fetch(bob.server_id, "not a reference", Some(alice.session), None)
            .await,
        None,
        "a broken reference"
    );
    assert_eq!(
        bob.engine
            .full_image_fetch(bob.server_id + 100, &reference, Some(alice.session), None)
            .await,
        None,
        "not connected to that server"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_image_the_sender_does_not_have_stays_a_thumbnail() {
    let (_server, alice, bob) = pair(Consent::No).await;
    let missing = FullRef::of(&picture(12, 12, 5)).to_string();
    assert_eq!(
        bob.engine
            .full_image_fetch(bob.server_id, &missing, Some(alice.session), None)
            .await,
        None
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sender_who_stopped_offering_refuses() {
    let (_server, alice, bob) = pair(Consent::No).await;
    let reference = alice
        .engine
        .full_image_keep(picture(12, 12, 6))
        .await
        .expect("kept");
    alice.settings(|s| s.offer_full_images = false).await;
    assert_eq!(
        bob.engine
            .full_image_fetch(bob.server_id, &reference, Some(alice.session), None)
            .await,
        None
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn closing_the_viewer_cancels_the_fetch() {
    let (_server, alice, mut bob) = pair(Consent::No).await;
    // Several chunks, so the transfer is still running after the first one.
    let original = picture(40, 40, 8);
    let reference = alice.engine.full_image_keep(original).await.expect("kept");
    let running = fetch(&bob, &reference, Some(alice.session), None);
    bob.wait_for("the first chunk", |e| match e {
        EngineEvent::FullImageProgress { reference: r, .. } if *r == reference => Some(()),
        _ => None,
    })
    .await;
    bob.engine.full_image_cancel(bob.server_id, &reference);
    assert_eq!(running.await.expect("task"), None);
    // Cancelling again, or something that is not running, does nothing.
    bob.engine.full_image_cancel(bob.server_id, &reference);
    bob.engine
        .full_image_cancel(bob.server_id, "not a reference");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sender_who_leaves_mid_transfer_ends_the_fetch() {
    let (server, alice, mut bob) = pair(Consent::No).await;
    let original = picture(40, 40, 9);
    let reference = alice.engine.full_image_keep(original).await.expect("kept");
    let running = fetch(&bob, &reference, Some(alice.session), None);
    bob.wait_for("the first chunk", |e| match e {
        EngineEvent::FullImageProgress { reference: r, .. } if *r == reference => Some(()),
        _ => None,
    })
    .await;
    server.kick(alice.session, "gone");
    assert_eq!(running.await.expect("task"), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_image_comes_over_a_direct_connection() {
    let (server, alice, mut bob) = pair(Consent::Yes).await;
    // Nothing goes over plugin data, so only the direct connection can deliver the image.
    server.set_plugin_data_filter(|data| {
        data.data_id.as_deref() != Some(mumcord_engine::full_image::wire::DATA_ID)
    });
    let original = picture(60, 40, 11);
    let reference = alice
        .engine
        .full_image_keep(original.clone())
        .await
        .expect("kept");
    let running = fetch(&bob, &reference, Some(alice.session), None);
    let total = u32::try_from(original.len()).expect("size");
    loaded(&mut bob, &reference, total).await;
    let data_url = running.await.expect("task").expect("full image");
    assert!(data_url.starts_with("data:image/png;base64,"));

    // An image Alice does not have: she says so directly, no plugin data fallback.
    let missing = FullRef::of(&picture(12, 12, 12)).to_string();
    assert_eq!(
        bob.engine
            .full_image_fetch(bob.server_id, &missing, Some(alice.session), None)
            .await,
        None
    );
}
