//! Helpers for the session tests: an engine with test-fed audio connected to the fake server.

use mumcord_audio::io::{ExternalCapture, ExternalFormat, ExternalPlayback, external};

use crate::test_server::{Connected, FakeServer, Welcome, wait_event};
use crate::{Engine, EngineEvent, PasswordChange, SecretStore, ServerFields};

/// The host's ends of the external audio backend; voice runs without real devices while they
/// live. Nothing feeds them: the pipeline only needs the backend to start.
pub struct Devices {
    _capture: ExternalCapture,
    _playback: ExternalPlayback,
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
        Devices {
            _capture: capture,
            _playback: playback,
        },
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
