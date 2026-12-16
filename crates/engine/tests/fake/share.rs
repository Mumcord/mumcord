//! Screen sharing between engines on a [`FakeServer`](super::FakeServer): the sharer shares the
//! test pattern (the `MUMCORD_TEST_SHARE_PATTERN` hook, so no display is needed) and viewers
//! watch over loopback direct connections.

use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;
use mumcord_engine::p2p::P2pConfig;
use mumcord_engine::screen_share::signal::{self, Signal};
use mumcord_engine::screen_share::wire::{Codec, Frame, FrameHeader};
use mumcord_engine::screen_share::{
    I420Frame, QualityPrefs, ScreenFrameSink, ScreenShareView, StartOutcome,
};
use mumcord_engine::store::{
    Consent, ScreenCodec, ScreenFps, ScreenOptimize, ScreenResolution, ScreenUploadLimit,
};
use mumcord_engine::{EngineEvent, ServerId};

use super::FakeServer;
use super::client::{Client, WAIT};

/// Small and slow, so the software encoder keeps up in a debug build.
pub const PREFS: QualityPrefs = QualityPrefs {
    resolution: ScreenResolution::P720,
    fps: ScreenFps::Fps15,
    optimize: ScreenOptimize::Motion,
    upload_limit: ScreenUploadLimit::Auto,
};

/// A client that may share the test pattern and take direct connections over loopback.
pub async fn sharing_client(server: &FakeServer, name: &str) -> Client {
    static PATTERN: Once = Once::new();
    // SAFETY: set once, before any share starts; the harness threads only read the environment
    // through std, which locks it.
    PATTERN.call_once(|| unsafe { std::env::set_var("MUMCORD_TEST_SHARE_PATTERN", "1") });
    let mut client = Client::new(name).await;
    client
        .settings(|s| s.allow_direct_connections = Consent::Yes)
        .await;
    client.engine.p2p_set_config(P2pConfig {
        connect_timeout: Duration::from_secs(10),
        port_mapping: false,
        allow_loopback: true,
        ..P2pConfig::default()
    });
    client.connect(server).await;
    client
}

/// Starts sharing with [`PREFS`] and VP9.
pub async fn start_share(client: &Client) {
    let outcome = client
        .engine
        .screen_share_start(client.server_id, false, Some(PREFS), Some(ScreenCodec::Vp9))
        .await
        .expect("share started");
    assert_eq!(outcome, StartOutcome::Started);
}

/// Sends `signal` to `to` as if `from` had sent it.
pub fn inject_signal(server: &FakeServer, from: u32, to: u32, signal: &Signal) {
    server.inject(
        to,
        MessageType::PluginDataTransmission,
        &proto::PluginDataTransmission {
            sender_session: Some(from),
            receiver_sessions: vec![to],
            data: Some(signal::encode(signal)),
            data_id: Some(signal::DATA_ID.to_owned()),
        },
    );
}

/// Whether `data` is a screen share signal from `from` to `to` that `pick` accepts.
pub fn is_signal(
    data: &proto::PluginDataTransmission,
    from: u32,
    to: u32,
    pick: impl FnOnce(&Signal) -> bool,
) -> bool {
    data.data_id.as_deref() == Some(signal::DATA_ID)
        && data.sender_session == Some(from)
        && data.receiver_sessions.contains(&to)
        && data
            .data
            .as_deref()
            .and_then(signal::decode)
            .is_some_and(|s| pick(&s))
}

/// A live share announcement.
pub fn live() -> Signal {
    Signal::Share {
        live: true,
        paused: false,
        sound: false,
        kind: None,
        elapsed_ms: 0,
    }
}

/// The share of `session` in `shares`.
pub fn share_of(shares: &[ScreenShareView], session: u32) -> Option<&ScreenShareView> {
    shares.iter().find(|s| s.session == session)
}

/// Waits for a share list that `check` accepts; the current list counts too.
pub async fn wait_shares(
    client: &mut Client,
    what: &str,
    mut check: impl FnMut(&[ScreenShareView]) -> bool,
) -> Vec<ScreenShareView> {
    let now = client.engine.screen_shares(client.server_id);
    if check(&now) {
        return now;
    }
    client
        .wait_for(what, |e| match e {
            EngineEvent::ScreenSharesChanged(shares) if check(shares) => Some(shares.clone()),
            _ => None,
        })
        .await
}

/// Waits until `viewer` sees `sharer`'s share as watchable.
pub async fn wait_watchable(viewer: &mut Client, sharer: u32) {
    wait_shares(viewer, "a watchable share", |shares| {
        share_of(shares, sharer).is_some_and(|s| s.blocked.is_none())
    })
    .await;
}

/// What one viewer received.
#[derive(Default)]
pub struct Sink {
    encoded: Mutex<Vec<(ServerId, u32, FrameHeader)>>,
    decoded: Mutex<Vec<(u32, Codec, u32, u32)>>,
    notify: tokio::sync::Notify,
}

impl ScreenFrameSink for Sink {
    fn on_encoded(&self, server_id: ServerId, sharer: u32, frame: &Frame) {
        lock(&self.encoded).push((server_id, sharer, frame.header));
        self.notify.notify_waiters();
    }

    fn on_decoded(&self, _: ServerId, sharer: u32, codec: Codec, frame: &I420Frame) {
        lock(&self.decoded).push((sharer, codec, frame.width(), frame.height()));
        self.notify.notify_waiters();
    }
}

impl Sink {
    pub fn install(client: &Client) -> Arc<Self> {
        let sink = Arc::new(Self::default());
        client.engine.set_screen_frame_sink(sink.clone());
        sink
    }

    pub fn encoded(&self) -> Vec<(ServerId, u32, FrameHeader)> {
        lock(&self.encoded).clone()
    }

    pub fn decoded(&self) -> Vec<(u32, Codec, u32, u32)> {
        lock(&self.decoded).clone()
    }

    /// Waits until `check` accepts what arrived; fails the test after [`WAIT`].
    pub async fn wait(&self, what: &str, mut check: impl FnMut(&Self) -> bool) {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let notified = self.notify.notified();
            if check(self) {
                return;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                assert!(check(self), "timed out waiting for {what}");
                return;
            }
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Records every screen share signal from `from` to `to` (they still go through).
pub fn record_signals(
    server: &FakeServer,
    from: u32,
    to: u32,
) -> tokio::sync::mpsc::UnboundedReceiver<Signal> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    server.set_plugin_data_filter(move |data| {
        if is_signal(data, from, to, |_| true)
            && let Some(signal) = data.data.as_deref().and_then(signal::decode)
        {
            let _ = tx.send(signal);
        }
        true
    });
    rx
}

/// The next recorded signal that `pick` accepts; fails the test after [`WAIT`].
pub async fn next_signal(
    signals: &mut tokio::sync::mpsc::UnboundedReceiver<Signal>,
    what: &str,
    mut pick: impl FnMut(&Signal) -> bool,
) -> Signal {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let signal = tokio::time::timeout_at(deadline, signals.recv())
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for {what}"))
            .expect("recording");
        if pick(&signal) {
            return signal;
        }
    }
}
