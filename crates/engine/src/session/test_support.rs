//! Helpers for the session tests: an engine with test-fed audio connected to the fake server.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use mumcord_audio::io::{ExternalCapture, ExternalFormat, ExternalPlayback, external};

use crate::test_server::{Connected, FakeServer, WAIT, Welcome, wait_event};
use crate::{Engine, EngineEvent, PasswordChange, SecretStore, ServerFields};

/// The host's ends of the external audio backend; voice runs without real devices while they
/// live. Nothing feeds them until [`Devices::run`]: the pipeline only needs the backend to start.
pub struct Devices {
    capture: ExternalCapture,
    playback: ExternalPlayback,
}

/// The devices' clock: silence in and playback out every 10 ms, until dropped.
pub struct Running {
    stop: Arc<AtomicBool>,
    /// Set once anything but silence was played.
    heard: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Devices {
    /// Runs the devices as the system's audio callbacks do.
    pub fn run(self) -> Running {
        let Self {
            mut capture,
            mut playback,
        } = self;
        let stop = Arc::new(AtomicBool::new(false));
        let heard = Arc::new(AtomicBool::new(false));
        let (stopped, sound) = (stop.clone(), heard.clone());
        let thread = std::thread::spawn(move || {
            let (input, mut output) = ([0.0f32; 480], [0.0f32; 480]);
            // Blocks are counted against the time since the start rather than one per sleep:
            // a sleep often overshoots on a busy runner (macOS especially), and the devices would
            // fall ever further behind real time, stretching every timed phase.
            let start = Instant::now();
            let mut blocks: u128 = 0;
            while !stopped.load(Ordering::Relaxed) {
                let due = start.elapsed().as_millis() / 10 + 1;
                while blocks < due {
                    capture.push_f32(&input);
                    playback.pull_f32(&mut output);
                    if output.iter().any(|s| s.abs() > 1e-4) {
                        sound.store(true, Ordering::Relaxed);
                    }
                    blocks += 1;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        Running {
            stop,
            heard,
            thread: Some(thread),
        }
    }
}

impl Running {
    /// Waits until the speaker played something, failing the test after [`WAIT`].
    pub async fn sound_played(&self) {
        let deadline = tokio::time::Instant::now() + WAIT;
        while !self.heard.load(Ordering::Relaxed) {
            assert!(tokio::time::Instant::now() < deadline, "nothing was played");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Forgets what was played so far.
    pub fn reset(&self) {
        self.heard.store(false, Ordering::Relaxed);
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Like [`crate::test_server::connected`], but the engine's audio is the external backend, so
/// joining voice starts a real voice pipeline.
pub async fn connected_with_audio(welcome: Welcome, username: &str) -> (Connected, Devices) {
    let format = ExternalFormat {
        sample_rate: 48_000,
        channels: 1,
    };
    let (audio, capture, playback) = external(format, format).expect("external audio");
    let server = FakeServer::start(welcome);
    let dir = tempfile::tempdir().expect("tempdir");
    let (engine, mut events) = Engine::with_external_audio(
        dir.path(),
        SecretStore::in_memory(),
        tokio::runtime::Handle::current(),
        audio,
    )
    .expect("engine");
    engine
        .identity_create("Tester".into(), None)
        .await
        .expect("identity");
    let server_id = engine
        .server_add(ServerFields {
            label: "Fake".into(),
            address: "127.0.0.1".into(),
            port: server.port,
            username: username.into(),
            password: PasswordChange::Keep,
        })
        .await
        .expect("server")
        .id;
    engine.connect(server_id, None).expect("connect");
    wait_event(&mut events, |event| match event {
        EngineEvent::CertTrustRequired {
            server_id,
            fingerprint,
            ..
        } => {
            engine
                .cert_trust_decide(server_id, &fingerprint, true)
                .expect("trust");
            None
        }
        EngineEvent::ServerSynced(_) => Some(()),
        _ => None,
    })
    .await;
    (
        Connected {
            dir,
            engine,
            events,
            server_id,
            server,
        },
        Devices { capture, playback },
    )
}

/// A frame body sent as it is, for frames that are no protobuf message (`UDPTunnel`).
#[derive(Debug, Default)]
pub struct Raw(pub Vec<u8>);

impl prost::Message for Raw {
    fn encode_raw(&self, buf: &mut impl bytes::BufMut) {
        buf.put_slice(&self.0);
    }

    fn merge_field(
        &mut self,
        tag: u32,
        wire_type: prost::encoding::WireType,
        buf: &mut impl bytes::Buf,
        ctx: prost::encoding::DecodeContext,
    ) -> Result<(), prost::DecodeError> {
        prost::encoding::skip_field(wire_type, tag, buf, ctx)
    }

    fn encoded_len(&self) -> usize {
        self.0.len()
    }

    fn clear(&mut self) {
        self.0.clear();
    }
}
