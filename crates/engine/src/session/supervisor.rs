//! The supervisor of a slot: starts and ends slots and runs the state machine of spec §7 for
//! one connect: attempt → synced connection → (on loss) reconnect with backoff.
//!
//! Lock order: `core` before `store`. Neither lock is held across an `.await`.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use mumble_client_protocol::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use mumble_client_protocol::{ClientIdentity, ConnectConfig, ConnectError, Connection, ServerCert};
use mumcord_store::{Identity, IdentityId, ServerId};

use super::connection::{Arrival, Ended};
use super::machine::{
    CertCheck, Failure, Machine, ReconnectNow, SelfVoice, Step, check_cert, format_fingerprint,
};
use super::{
    Core, EngineError, EngineEvent, EngineResult, ErrorKind, Inner, PendingTrust, Slot, convert,
    lock, store_error,
};
use crate::people::People;

/// Upper bound for TCP connect + TLS + login of one attempt.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(15);

/// How a connection attempt ended.
enum AttemptError {
    Trust {
        fingerprint: String,
        previous: Option<String>,
    },
    /// `reason` is the log-safe cause from [`convert::failure_reason`] or the error kind.
    Failure { failure: Failure, reason: String },
}

impl Inner {
    /// Starts a fresh connection in a new slot (or in the slot waiting for a trust decision).
    pub(super) fn start(
        self: &Arc<Self>,
        server_id: ServerId,
        channel_path: Option<Vec<String>>,
        rejoin: Option<String>,
    ) {
        let mut core = lock(&self.core);
        core.generations += 1;
        let generation = core.generations;
        let mut machine = Machine::default();
        machine.connect(server_id);
        let wake = Arc::new(ReconnectNow::default());
        let slot = Slot {
            machine,
            generation,
            wake: wake.clone(),
            supervisor: None,
            session: None,
            pending_trust: None,
            self_voice: SelfVoice::read_only(),
            people: People::default(),
            telemetry: crate::telemetry::ConnectionTrack::default(),
        };
        self.telemetry.connection_opened(server_id, &slot.telemetry);
        if let Some(task) = core
            .slots
            .insert(server_id, slot)
            .and_then(|mut previous| previous.supervisor.take())
        {
            task.abort();
        }
        self.emit_state(&mut core, server_id, None);
        let inner = self.clone();
        let task = self.rt.spawn(async move {
            inner
                .supervise(generation, server_id, &wake, channel_path, rejoin)
                .await
        });
        if let Some(slot) = core.slots.get_mut(&server_id) {
            slot.supervisor = Some(task);
        }
    }

    /// Ends a server for good on the user's request or after its connection ended: as
    /// [`Inner::close_slot`], and the voice channel is forgotten if it had voice, so the next
    /// start offers nothing to rejoin.
    pub(super) fn end_slot(
        self: &Arc<Self>,
        core: &mut Core,
        server_id: ServerId,
        error: Option<EngineError>,
    ) {
        if core.voice_server == Some(server_id) {
            self.forget_voice_channel();
        }
        self.close_slot(core, server_id, error);
    }

    /// Ends a server's connection and its tasks and reports it disconnected. Voice moves to
    /// no server; the pipeline moves to another connected server (read-only there).
    pub(super) fn close_slot(
        self: &Arc<Self>,
        core: &mut Core,
        server_id: ServerId,
        error: Option<EngineError>,
    ) {
        self.telemetry_sample(core, server_id);
        if let (Some(error), Some(slot)) = (&error, core.slots.get_mut(&server_id)) {
            slot.telemetry
                .error(&crate::telemetry::error_code(error.kind));
        }
        if core.audio_server == Some(server_id) {
            self.stop_pipeline(core);
        }
        lock(&self.password_overrides).remove(&server_id);
        let Some(mut slot) = core.slots.remove(&server_id) else {
            return;
        };
        self.telemetry.connection_closed(server_id);
        let track = std::mem::take(&mut slot.telemetry);
        if let Some(task) = slot.supervisor.take() {
            task.abort();
        }
        if core.voice_server == Some(server_id) {
            self.reset_talking(server_id);
            core.voice_server = None;
            self.events.emit(EngineEvent::VoiceServerChanged(None));
        }
        if let Some(session) = slot.session.take() {
            crate::now_playing::on_disconnect(&self.now_playing, server_id, &session.handle);
            crate::now_gaming::on_disconnect(&self.now_gaming, server_id, &session.handle);
            crate::mumcord::on_disconnect(&self.mumcord, server_id);
            crate::plugins::on_disconnect(self.events.plugins(), server_id);
            crate::pm_rules::on_disconnect(&self.pm_requests, server_id);
            self.message_changes.on_disconnect(server_id);
            self.reactions.on_disconnect(server_id);
            crate::history_sync::on_disconnect(&self.history_sync, server_id);
            self.history_images.reset(server_id);
            crate::banlist::on_disconnect(&self.ban_lists, server_id);
            if crate::context_actions::on_disconnect(&self.context_actions, server_id) {
                self.events
                    .for_server(server_id)
                    .emit(EngineEvent::ContextActionsChanged(Vec::new()));
            }
            crate::admin::on_disconnect(&self.admin, server_id);
            crate::channel_admin::on_disconnect(&self.channel_admin, server_id);
            crate::channel_acl::on_disconnect(&self.channel_acls, server_id);
            crate::registered::on_disconnect(&self.registered, server_id);
            self.forget_password_attempt(server_id);
            self.files.on_connection_reset(server_id);
            self.full_images.reset(server_id);
            self.direct.reset(server_id);
            if self.relays.reset(server_id) {
                self.events
                    .for_server(server_id)
                    .emit(EngineEvent::RelayChanged(crate::peer::RelayInfo::default()));
            }
            if crate::watch_party::reset(&self.watch_parties, server_id) {
                self.events
                    .for_server(server_id)
                    .emit(EngineEvent::WatchPartyChanged(None));
            }
            if crate::screen_share::reset(&self.screen_shares, server_id) {
                self.events
                    .for_server(server_id)
                    .emit(EngineEvent::ScreenSharesChanged(Vec::new()));
            }
            if let Some(room) = crate::camera::recv::on_connection_reset(&self.cameras, server_id) {
                self.events
                    .for_server(server_id)
                    .emit(EngineEvent::CameraRoomChanged(room));
            }
            if crate::camera::session::on_connection_reset(
                &self.cameras,
                &self.camera_signals,
                server_id,
            ) {
                self.events
                    .for_server(server_id)
                    .emit(EngineEvent::CameraChanged(crate::camera::CameraView::off(
                        server_id,
                    )));
            }
            session.handle.disconnect();
        }
        // After the resets above, so the shares and camera they ended are in the report.
        self.telemetry_connection_ended(track);
        self.rebind_audio(core);
        self.emit_state(core, server_id, error);
    }

    async fn supervise(
        self: Arc<Self>,
        generation: u64,
        server_id: ServerId,
        wake: &ReconnectNow,
        mut path: Option<Vec<String>>,
        mut rejoin: Option<String>,
    ) {
        let mut synced_before = false;
        loop {
            let step = match self.attempt(server_id).await {
                Ok((connection, host, port)) => {
                    let arrival = if synced_before {
                        Arrival::Reconnect
                    } else if let Some(rejoin) = rejoin.take() {
                        Arrival::FreshWithRejoin(rejoin)
                    } else {
                        Arrival::Fresh(path.take())
                    };
                    // `attempt` returns once the login is through.
                    let logged_in = Instant::now();
                    // A request made while this attempt ran is answered by it.
                    wake.take();
                    match self
                        .run_connection(
                            generation, server_id, wake, connection, &host, port, arrival,
                        )
                        .await
                    {
                        Ended::Lost => {
                            synced_before = true;
                            let survived = logged_in.elapsed();
                            self.step(server_id, generation, |machine| machine.lost(survived))
                        }
                        Ended::Final(error) => {
                            self.finish(server_id, generation, error);
                            return;
                        }
                        Ended::Stale => return,
                    }
                }
                Err(AttemptError::Trust {
                    fingerprint,
                    previous,
                }) => {
                    let current = self.transition(server_id, generation, |c| {
                        if let Some(slot) = c.slots.get_mut(&server_id) {
                            slot.machine.connect(server_id);
                            slot.pending_trust = Some(PendingTrust {
                                fingerprint: fingerprint.clone(),
                                changed: previous.is_some(),
                                channel_path: path.take(),
                                rejoin: rejoin.take(),
                            });
                        }
                    });
                    if current.is_some() {
                        tracing::info!(
                            server_id,
                            changed = previous.is_some(),
                            "server certificate needs a trust decision"
                        );
                        self.events
                            .for_server(server_id)
                            .emit(EngineEvent::CertTrustRequired {
                                server_id,
                                fingerprint,
                                previous_fingerprint: previous,
                            });
                    }
                    return;
                }
                Err(AttemptError::Failure { failure, reason }) => {
                    tracing::info!(server_id, %reason, "connection attempt failed");
                    self.step(server_id, generation, |m| m.failed(failure))
                }
            };
            match step {
                Some(Step::Retry(delay)) => {
                    self.reconnects.fetch_add(1, Ordering::Relaxed);
                    tracing::info!(server_id, delay_secs = delay.as_secs(), "reconnecting");
                    if wake.take() {
                        tracing::info!(server_id, "reconnecting now on request");
                    } else {
                        tokio::select! {
                            () = tokio::time::sleep(delay) => {}
                            () = wake.requested() => {
                                tracing::info!(server_id, "reconnecting now on request");
                            }
                        }
                    }
                }
                Some(Step::Stop) | None => return,
            }
        }
    }

    /// One connection attempt including the certificate check.
    async fn attempt(
        &self,
        server_id: ServerId,
    ) -> Result<(Connection, String, u16), AttemptError> {
        let fatal = |e: EngineError| AttemptError::Failure {
            reason: format!("{:?}", e.kind),
            failure: Failure::Fatal(e),
        };
        let (server, trusted) = {
            let store = lock(&self.store);
            let server = store
                .server(server_id)
                .map_err(store_error)
                .and_then(|s| {
                    s.ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown server"))
                })
                .map_err(fatal)?;
            let trusted = store
                .trusted_cert(server_id)
                .map_err(store_error)
                .map_err(fatal)?;
            (server, trusted)
        };
        let overridden = lock(&self.password_overrides).get(&server_id).cloned();
        let secrets = self.secrets.clone();
        let has_override = overridden.is_some();
        let (saved, tokens) = self
            .rt
            .spawn_blocking(move || {
                let password = if has_override {
                    None
                } else {
                    secrets.server_password(server_id)?
                };
                Ok::<_, mumcord_store::Error>((password, secrets.access_tokens(server_id)?))
            })
            .await
            .map_err(|e| fatal(EngineError::internal(e.to_string())))?
            .map_err(store_error)
            .map_err(fatal)?;
        let password = overridden.or(saved);
        // The server's own identity, or the default when it uses none or its identity is gone
        // (issue #148).
        let identity = match server.identity_id {
            Some(id) => match self.identity_by_id(id).await.map_err(fatal)? {
                Some(identity) => identity,
                None => {
                    tracing::warn!(
                        server_id,
                        "the identity chosen for this server is missing; using the default"
                    );
                    self.events
                        .for_server(server_id)
                        .emit(EngineEvent::ServerIdentityMissing { server_id });
                    self.default_identity()
                        .await
                        .map_err(fatal)?
                        .ok_or_else(|| {
                            fatal(EngineError::new(ErrorKind::NotFound, "no identity yet"))
                        })?
                }
            },
            None => self
                .default_identity()
                .await
                .map_err(fatal)?
                .ok_or_else(|| fatal(EngineError::new(ErrorKind::NotFound, "no identity yet")))?,
        };

        let expected = trusted.clone();
        // The check is pinned to the saved server, not to the host name, so an SRV target
        // (issue #859) cannot pass for a different server and a changed certificate still asks.
        let verify_cert = Arc::new(move |cert: &ServerCert| {
            check_cert(expected.as_deref(), &format_fingerprint(&cert.sha256_hex))
                == CertCheck::Trusted
        });
        let events = self.events.for_server(server_id);
        let progress: mumble_client_protocol::SyncProgress = Arc::new(move |channels| {
            events.emit(EngineEvent::SyncProgress {
                channels: u32::try_from(channels).unwrap_or(u32::MAX),
            });
        });
        let targets = crate::srv::targets(&server.address, server.port).await;
        let mut outcome = Err(ConnectError::Resolve(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "no address to connect to",
        )));
        for (index, target) in targets.iter().enumerate() {
            let config = ConnectConfig {
                host: target.host.clone(),
                port: target.port,
                username: server.username.clone(),
                password: password.clone(),
                tokens: tokens.clone(),
                identity: Some(ClientIdentity {
                    chain: vec![CertificateDer::from(identity.cert_der().to_vec())],
                    key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                        identity.key_pkcs8_der().to_vec(),
                    )),
                }),
                verify_cert: verify_cert.clone(),
                login_timeout: LOGIN_TIMEOUT,
            };
            let tap = Some(self.inspector.tap(server_id));
            outcome =
                mumble_client_protocol::connect_with_tap(config, Some(progress.clone()), tap).await;
            let unreachable = outcome.as_ref().is_err_and(crate::srv::unreachable);
            if !unreachable || index + 1 == targets.len() {
                break;
            }
            tracing::info!(server_id, "SRV target unreachable; trying the next one");
        }
        match outcome {
            Ok(connection) => Ok((connection, server.address, server.port)),
            Err(ConnectError::CertificateRejected(cert)) => {
                let fingerprint = format_fingerprint(&cert.sha256_hex);
                match check_cert(trusted.as_deref(), &fingerprint) {
                    CertCheck::Unknown => Err(AttemptError::Trust {
                        fingerprint,
                        previous: None,
                    }),
                    CertCheck::Changed { previous } => {
                        tracing::warn!(server_id, "server certificate changed");
                        Err(AttemptError::Trust {
                            fingerprint,
                            previous: Some(previous),
                        })
                    }
                    CertCheck::Trusted => Err(fatal(EngineError::new(
                        ErrorKind::CertificateRejected,
                        "certificate rejected",
                    ))),
                }
            }
            Err(e) => Err(AttemptError::Failure {
                failure: convert::connect_failure(&e),
                reason: convert::failure_reason(&e),
            }),
        }
    }

    /// Identity `id` from secure storage; the secret store caches it for the session, so
    /// several connects and reconnects cost one read (and at most one OS prompt).
    pub(super) async fn identity_by_id(&self, id: IdentityId) -> EngineResult<Option<Identity>> {
        let secrets = self.secrets.clone();
        // An OS prompt that nobody can see (e.g. macOS asking another app's permission) blocks
        // this read for good; the pair of lines shows such a hang in the log.
        tracing::info!(identity_id = id, "reading identity from secure storage");
        let identity = self
            .rt
            .spawn_blocking(move || secrets.load_identity(id))
            .await
            .map_err(|e| EngineError::internal(e.to_string()))?
            .map_err(store_error)?;
        tracing::info!(
            identity_id = id,
            found = identity.is_some(),
            "identity read"
        );
        Ok(identity)
    }

    /// Id of the default identity, or `None` before the wizard created one.
    pub(super) async fn default_identity_id(&self) -> EngineResult<Option<IdentityId>> {
        Ok(lock(&self.store)
            .default_identity()
            .map_err(store_error)?
            .map(|record| record.id))
    }

    /// The default identity itself.
    pub(super) async fn default_identity(&self) -> EngineResult<Option<Identity>> {
        match self.default_identity_id().await? {
            Some(id) => self.identity_by_id(id).await,
            None => Ok(None),
        }
    }
}
