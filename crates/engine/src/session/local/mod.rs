//! Local data that needs no connection: identities, saved servers and settings (FR-1.2, 1.3,
//! 1.7, 1.8, §7 settings, issue #148). Secure-storage calls block, so they run on the blocking
//! pool.

mod identities;

pub(crate) use identities::bootstrap_identities;

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use mumble_client_protocol::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use mumble_client_protocol::{ClientIdentity, ConnectConfig, ConnectError};
use mumcord_audio::dsp::{
    Backend as DspBackend, DspControls, SuppressionLevel as DspSuppressionLevel,
    TalkMode as DspTalkMode,
};
use mumcord_store::{
    IdentityId, NewServer, NoiseBackend, P2pMode, SavedServer, SecretStore, ServerId, Settings,
    TalkMode, UnixMillis, VoiceActivation,
};

use super::channel_audio::effective_settings;
use super::machine::{CertCheck, Failure, check_cert, format_fingerprint};
use super::{
    CertificateState, EchoCancellationMode, PasswordChange, ServerFields, ServerTestInput,
    ServerView, TestConnectionView,
};
use super::{Engine, EngineError, EngineResult, ErrorKind, lock, store_error};

/// Upper bound for a test connection, from TCP connect to the ping answer.
const TEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Applies the DSP switches and talk mode of `settings`. With [`EchoCancellationMode::System`]
/// the engine's echo canceller stays off whatever the setting says: two cancellers in a row
/// distort the voice.
pub(crate) fn apply_dsp(controls: &DspControls, settings: &Settings, echo: EchoCancellationMode) {
    controls
        .set_echo_cancellation(echo == EchoCancellationMode::Engine && settings.echo_cancellation);
    controls.set_noise_suppression(settings.noise_suppression);
    // The backend is built here, on the settings thread, never in the audio path. Every choice is
    // a plain level without its own options, so `sonora-ns` (Light) runs at one fixed strength:
    // Moderate, about 12 dB, which removes steady noise without thinning the voice.
    controls.set_noise_backend(
        match settings.noise_suppression_backend {
            NoiseBackend::Light => DspBackend::Sonora,
            NoiseBackend::Standard => DspBackend::Nnnoiseless,
            NoiseBackend::Advanced => DspBackend::Rnnoise,
        },
        DspSuppressionLevel::Moderate,
    );
    controls.set_auto_gain(settings.auto_gain);
    controls.set_input_gain_percent(settings.input_gain_percent);
    controls.set_music_quality(settings.music_quality);
    controls.set_low_latency(settings.low_latency);
    controls.set_bitrate_cap_kbps(settings.bitrate_kbps);
    controls.set_manual_threshold(settings.voice_activation == VoiceActivation::Manual);
    controls.set_threshold_dbfs(settings.voice_threshold_dbfs as f32);
    controls.set_mode(match settings.talk_mode {
        TalkMode::VoiceActivation => DspTalkMode::VoiceActivation,
        TalkMode::PushToTalk => DspTalkMode::PushToTalk,
        TalkMode::Continuous => DspTalkMode::Continuous,
    });
}

/// Maps a failed probe to the same error kinds a normal connect uses.
fn test_failure(err: ConnectError) -> EngineError {
    match super::convert::connect_failure(&err) {
        Failure::Transient(error) | Failure::Fatal(error) => error,
    }
}

/// A probe that held the password back (untrusted certificate) and was then refused for the
/// missing password: says why the password was not sent instead of calling it wrong.
fn withheld_failure(error: EngineError, cert_changed: bool) -> EngineError {
    if error.kind != ErrorKind::WrongPassword {
        return error;
    }
    let (kind, state) = if cert_changed {
        (ErrorKind::CertificateChanged, "has changed")
    } else {
        (ErrorKind::CertificateRejected, "is not trusted yet")
    };
    EngineError::new(
        kind,
        format!("the server certificate {state}, so the password was not sent"),
    )
}

fn now_ms() -> UnixMillis {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn server_view(server: SavedServer, has_password: bool) -> ServerView {
    ServerView {
        id: server.id,
        label: server.label,
        address: server.address,
        port: server.port,
        username: server.username,
        has_password,
        save_history: server.save_history,
        always_connect_at_start: server.always_connect_at_start,
        was_voice_server_at_quit: server.was_voice_server_at_quit,
        notifications_muted: server.notifications_muted,
        group_mentions_muted: server.group_mentions_muted,
        theme_id: server.theme_id,
        identity_id: server.identity_id,
        p2p_mode_override: server.p2p_mode_override,
    }
}

/// Trims and checks user input for a saved server; an empty label falls back to the address.
fn validated(fields: &ServerFields) -> EngineResult<(String, String, String)> {
    let address = fields.address.trim();
    let username = fields.username.trim();
    if address.is_empty() || address.contains(char::is_whitespace) {
        return Err(EngineError::invalid("server address is empty or invalid"));
    }
    if username.is_empty() {
        return Err(EngineError::invalid("username is empty"));
    }
    if fields.port == 0 {
        return Err(EngineError::invalid("port 0 is not valid"));
    }
    let label = match fields.label.trim() {
        "" => address,
        label => label,
    };
    Ok((label.to_owned(), address.to_owned(), username.to_owned()))
}

impl Engine {
    async fn blocking<T: Send + 'static>(
        &self,
        f: impl FnOnce(&SecretStore) -> mumcord_store::Result<T> + Send + 'static,
    ) -> EngineResult<T> {
        let secrets: Arc<SecretStore> = self.inner.secrets.clone();
        self.inner
            .rt
            .spawn_blocking(move || f(&secrets))
            .await
            .map_err(|e| EngineError::internal(e.to_string()))?
            .map_err(store_error)
    }

    /// Label of a saved server as the server bar shows it (the address when none was given).
    pub fn server_name(&self, server_id: ServerId) -> EngineResult<Option<String>> {
        let server = lock(&self.inner.store)
            .server(server_id)
            .map_err(store_error)?;
        Ok(server.map(|s| s.label))
    }

    /// One-shot login probe for the add/edit dialog (issue #151): connects with the values from
    /// the form, reads the server version and one ping, then closes again. Nothing is saved,
    /// no certificate decision is stored and no server connection is created.
    pub async fn server_test_connection(
        &self,
        input: ServerTestInput,
    ) -> EngineResult<TestConnectionView> {
        let address = input.address.trim().to_owned();
        if address.is_empty() || address.contains(char::is_whitespace) {
            return Err(EngineError::invalid("server address is empty or invalid"));
        }
        if input.port == 0 {
            return Err(EngineError::invalid("port 0 is not valid"));
        }
        let username = input.username.trim().to_owned();
        if username.is_empty() {
            return Err(EngineError::invalid("username is empty"));
        }
        let saved_password = input.password == PasswordChange::Keep;
        let password = self.test_password(input.server_id, input.password).await?;
        let identity = match input.identity_id {
            Some(id) => self.inner.identity_by_id(id).await?,
            None => self.inner.default_identity().await?,
        };
        let identity =
            identity.ok_or_else(|| EngineError::new(ErrorKind::NotFound, "no identity yet"))?;
        let trusted = match input.server_id {
            Some(id) => lock(&self.inner.store)
                .trusted_cert(id)
                .map_err(store_error)?,
            None => None,
        };

        // The probe accepts the certificate to read the version; the trust decision itself is
        // reported, never stored (FR-3.43). A password, though, never goes to a certificate that
        // differs from the one trusted for this server, and the saved password only goes to
        // the trusted one. A password typed for a server without a trusted certificate is sent,
        // as on a first connection, so the test can still say that it is wrong (AC-3.23). An
        // attempt that must not send the password refuses the certificate, and the probe then
        // tries again without it.
        let presented = Arc::new(std::sync::Mutex::new(None::<String>));
        // Probes the server a connect would reach, behind an SRV record too (issue #859).
        let targets = crate::srv::targets(&address, input.port).await;
        let config = |target: &crate::srv::Target, password: Option<String>| {
            let seen = presented.clone();
            let trusted = trusted.clone();
            let needs_trust = password.is_some();
            ConnectConfig {
                host: target.host.clone(),
                port: target.port,
                username: username.clone(),
                password,
                tokens: Vec::new(),
                identity: Some(ClientIdentity {
                    chain: vec![CertificateDer::from(identity.cert_der().to_vec())],
                    key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                        identity.key_pkcs8_der().to_vec(),
                    )),
                }),
                verify_cert: Arc::new(move |cert| {
                    let fingerprint = format_fingerprint(&cert.sha256_hex);
                    let accept = !needs_trust
                        || match check_cert(trusted.as_deref(), &fingerprint) {
                            CertCheck::Trusted => true,
                            CertCheck::Unknown => !saved_password,
                            CertCheck::Changed { .. } => false,
                        };
                    *lock(&seen) = Some(fingerprint);
                    accept
                }),
                login_timeout: TEST_TIMEOUT,
            }
        };

        let probe = async {
            let mut outcome = Err(EngineError::new(
                ErrorKind::ServerUnreachable,
                "no address to connect to",
            ));
            for (index, target) in targets.iter().enumerate() {
                let last = index + 1 == targets.len();
                outcome = match mumble_client_protocol::connect(config(target, password.clone()))
                    .await
                {
                    Err(ConnectError::CertificateRejected(_)) => {
                        mumble_client_protocol::connect(config(target, None))
                            .await
                            .map_err(|err| withheld_failure(test_failure(err), trusted.is_some()))
                    }
                    Err(err) if !last && crate::srv::unreachable(&err) => continue,
                    attempt => attempt.map_err(test_failure),
                };
                break;
            }
            let connection = outcome?;
            let info = super::convert::server_info_view(&connection.handle.state());
            let ping = connection.handle.ping().await;
            connection.handle.disconnect();
            Ok::<_, EngineError>((info.version, ping))
        };
        let (version, ping) = tokio::time::timeout(TEST_TIMEOUT, probe)
            .await
            .map_err(|_| {
                EngineError::new(
                    ErrorKind::ServerUnreachable,
                    "the server did not answer in time",
                )
            })??;

        let fingerprint = lock(&presented).clone().unwrap_or_default();
        let certificate = match check_cert(trusted.as_deref(), &fingerprint) {
            CertCheck::Trusted => CertificateState::Trusted,
            CertCheck::Unknown => CertificateState::Unknown,
            CertCheck::Changed { .. } => CertificateState::Changed,
        };
        Ok(TestConnectionView {
            ping_ms: ping.map_or(0, |rtt| u32::try_from(rtt.as_millis()).unwrap_or(u32::MAX)),
            version,
            fingerprint,
            certificate,
        })
    }

    /// Password a test connection uses: the typed one, or the saved one of the server.
    async fn test_password(
        &self,
        server_id: Option<ServerId>,
        change: PasswordChange,
    ) -> EngineResult<Option<String>> {
        match change {
            PasswordChange::Keep => match server_id {
                Some(id) => {
                    self.blocking(move |secrets| secrets.server_password(id))
                        .await
                }
                None => Ok(None),
            },
            PasswordChange::Clear => Ok(None),
            PasswordChange::Set(value) if value.is_empty() => Ok(None),
            PasswordChange::Set(value) => Ok(Some(value)),
        }
    }

    /// Saved servers in server-bar order.
    pub async fn servers(&self) -> EngineResult<Vec<ServerView>> {
        let servers = lock(&self.inner.store).servers().map_err(store_error)?;
        let ids: Vec<ServerId> = servers.iter().map(|s| s.id).collect();
        let has_password = self
            .blocking(move |secrets| {
                // An unreadable password (logged by the store) must not hide the whole server
                // list; the server shows as without password until the next start.
                Ok(ids
                    .iter()
                    .map(|id| secrets.server_password(*id).is_ok_and(|p| p.is_some()))
                    .collect::<Vec<bool>>())
            })
            .await?;
        Ok(servers
            .into_iter()
            .zip(has_password)
            .map(|(s, p)| server_view(s, p))
            .collect())
    }

    async fn apply_password(&self, id: ServerId, change: PasswordChange) -> EngineResult<bool> {
        self.blocking(move |secrets| match change {
            PasswordChange::Keep => secrets.server_password(id).map(|p| p.is_some()),
            PasswordChange::Clear => secrets.delete_server_password(id).map(|()| false),
            PasswordChange::Set(value) if value.is_empty() => {
                secrets.delete_server_password(id).map(|()| false)
            }
            PasswordChange::Set(value) => secrets.set_server_password(id, &value).map(|()| true),
        })
        .await
    }

    /// Adds a server at the end of the server bar (FR-1.7).
    pub async fn server_add(&self, fields: ServerFields) -> EngineResult<ServerView> {
        let (label, address, username) = validated(&fields)?;
        let mut new = NewServer::new(&label, &address, &username);
        new.port = fields.port;
        let saved = lock(&self.inner.store)
            .add_server(&new)
            .map_err(store_error)?;
        let has_password = self.apply_password(saved.id, fields.password).await?;
        Ok(server_view(saved, has_password))
    }

    pub async fn server_update(
        &self,
        id: ServerId,
        fields: ServerFields,
    ) -> EngineResult<ServerView> {
        let (label, address, username) = validated(&fields)?;
        let saved = {
            let store = lock(&self.inner.store);
            let mut saved = store
                .server(id)
                .map_err(store_error)?
                .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown server"))?;
            saved.label = label;
            saved.address = address;
            saved.port = fields.port;
            saved.username = username;
            store.update_server(&saved).map_err(store_error)?;
            saved
        };
        let has_password = self.apply_password(id, fields.password).await?;
        Ok(server_view(saved, has_password))
    }

    /// Marks a server "Always connect at start" (FR-2.7); marking more servers than the
    /// limit of connected servers allows is refused.
    pub async fn server_set_always_connect(
        &self,
        id: ServerId,
        enabled: bool,
    ) -> EngineResult<ServerView> {
        let saved = {
            let store = lock(&self.inner.store);
            let max = store.settings().map_err(store_error)?.max_connected_servers;
            let servers = store.servers().map_err(store_error)?;
            let marked = servers
                .iter()
                .filter(|s| s.always_connect_at_start && s.id != id)
                .count();
            let mut saved = servers
                .into_iter()
                .find(|s| s.id == id)
                .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown server"))?;
            if enabled && marked >= usize::from(max) {
                return Err(super::limit_error(max));
            }
            saved.always_connect_at_start = enabled;
            store.update_server(&saved).map_err(store_error)?;
            saved
        };
        let has_password = self.apply_password(id, PasswordChange::Keep).await?;
        Ok(server_view(saved, has_password))
    }

    /// Chooses the identity a server connects with (issue #148); `None` uses the default. The
    /// caller decides whether to reconnect.
    pub async fn server_set_identity(
        &self,
        id: ServerId,
        identity: Option<IdentityId>,
    ) -> EngineResult<ServerView> {
        let saved = {
            let store = lock(&self.inner.store);
            store
                .set_server_identity(id, identity)
                .map_err(store_error)?;
            store
                .server(id)
                .map_err(store_error)?
                .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown server"))?
        };
        let has_password = self.apply_password(id, PasswordChange::Keep).await?;
        Ok(server_view(saved, has_password))
    }

    /// Sets the theme shown with the server (FR-2.17); `None` or a blank id goes back to the
    /// app theme. The id isn't checked against the themes: an unknown one shows the app theme.
    pub async fn server_set_theme(
        &self,
        id: ServerId,
        theme_id: Option<String>,
    ) -> EngineResult<ServerView> {
        let saved = {
            let store = lock(&self.inner.store);
            let mut saved = store
                .server(id)
                .map_err(store_error)?
                .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown server"))?;
            saved.theme_id = theme_choice(theme_id);
            store.update_server(&saved).map_err(store_error)?;
            saved
        };
        let has_password = self.apply_password(id, PasswordChange::Keep).await?;
        Ok(server_view(saved, has_password))
    }

    /// Mutes or unmutes all notifications of the server, mentions included (FR-2.10).
    pub async fn server_set_notifications_muted(
        &self,
        id: ServerId,
        muted: bool,
    ) -> EngineResult<ServerView> {
        let saved = {
            let store = lock(&self.inner.store);
            let mut saved = store
                .server(id)
                .map_err(store_error)?
                .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown server"))?;
            saved.notifications_muted = muted;
            store.update_server(&saved).map_err(store_error)?;
            saved
        };
        let has_password = self.apply_password(id, PasswordChange::Keep).await?;
        Ok(server_view(saved, has_password))
    }

    /// Turns `@all` and `@channel` mentions on this server off or back on (issue #70).
    pub async fn server_set_group_mentions_muted(
        &self,
        id: ServerId,
        muted: bool,
    ) -> EngineResult<ServerView> {
        let saved = {
            let store = lock(&self.inner.store);
            let mut saved = store
                .server(id)
                .map_err(store_error)?
                .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown server"))?;
            saved.group_mentions_muted = muted;
            store.update_server(&saved).map_err(store_error)?;
            saved
        };
        let has_password = self.apply_password(id, PasswordChange::Keep).await?;
        Ok(server_view(saved, has_password))
    }

    /// Sets the P2P mode of this server; `None` goes back to the global setting (spec 04,
    /// FR-4.2).
    pub async fn server_set_p2p_mode_override(
        &self,
        id: ServerId,
        mode: Option<P2pMode>,
    ) -> EngineResult<ServerView> {
        let saved = {
            let store = lock(&self.inner.store);
            let mut saved = store
                .server(id)
                .map_err(store_error)?
                .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown server"))?;
            saved.p2p_mode_override = mode;
            store.update_server(&saved).map_err(store_error)?;
            saved
        };
        self.camera_availability_refresh(id);
        let has_password = self.apply_password(id, PasswordChange::Keep).await?;
        Ok(server_view(saved, has_password))
    }

    /// Removes a server with password, trust decision, follows and history. Disconnects
    /// it first.
    pub async fn server_remove(&self, id: ServerId) -> EngineResult<()> {
        self.disconnect(id);
        let store = self.inner.store.clone();
        self.blocking(move |secrets| lock(&store).remove_server(id, secrets))
            .await
    }

    /// Sets the server-bar order; `ids` must list every saved server once.
    pub fn servers_reorder(&self, ids: &[ServerId]) -> EngineResult<()> {
        let store = lock(&self.inner.store);
        let mut known: Vec<ServerId> = store
            .servers()
            .map_err(store_error)?
            .iter()
            .map(|s| s.id)
            .collect();
        let mut given = ids.to_vec();
        known.sort_unstable();
        given.sort_unstable();
        if known != given {
            return Err(EngineError::invalid(
                "the order must list every server exactly once",
            ));
        }
        store.reorder_servers(ids).map_err(store_error)
    }

    /// Per-server "Save history" switch (FR-1.33).
    pub fn set_save_history(&self, id: ServerId, enabled: bool) -> EngineResult<()> {
        lock(&self.inner.store)
            .set_save_history(id, enabled)
            .map_err(store_error)
    }

    pub fn settings(&self) -> EngineResult<Settings> {
        self.inner.migrate_audio_devices();
        lock(&self.inner.store).settings().map_err(store_error)
    }

    /// Do Not Disturb is in effect or not (FR-3.111): notification sounds stay silent while it
    /// is. The app shell combines the switch with the followed system state.
    pub fn set_do_not_disturb(&self, on: bool) {
        self.inner.events.sounds().set_do_not_disturb(on);
    }

    /// Stores the settings and applies DSP switches, talk mode and devices immediately.
    /// Log level and the push-to-talk key are applied by the app shell.
    pub async fn update_settings(&self, settings: Settings) -> EngineResult<Settings> {
        self.inner.migrate_audio_devices();
        let previous = {
            let store = lock(&self.inner.store);
            let previous = store.settings().map_err(store_error)?;
            store.save_settings(&settings).map_err(store_error)?;
            previous
        };
        {
            // A channel audio profile in effect keeps overriding its values (issue #171).
            let mut core = lock(&self.inner.core);
            let profile = core.channel_audio.map(|a| a.profile);
            let before = effective_settings(&previous, profile.as_ref());
            let after = effective_settings(&settings, profile.as_ref());
            apply_dsp(
                &self.inner.controls,
                &after,
                self.inner.echo_cancellation_mode(),
            );
            if before.low_latency != after.low_latency {
                core.set_low_latency(after.low_latency);
            }
        }
        if previous.preview_cache_days != settings.preview_cache_days
            || previous.history_max_age_days != settings.history_max_age_days
        {
            self.run_maintenance_in_background();
        }
        if previous.camera_show != settings.camera_show
            || previous.camera_data_saver != settings.camera_data_saver
        {
            self.camera_settings_changed(&settings);
        }
        if previous.now_playing != settings.now_playing {
            self.now_playing_set_enabled(settings.now_playing);
        }
        if previous.now_gaming != settings.now_gaming {
            self.now_gaming_set_enabled(settings.now_gaming);
        }
        if previous.allow_direct_connections != settings.allow_direct_connections {
            self.direct()
                .consent_changed(settings.allow_direct_connections);
        }
        if previous.files_receive != settings.files_receive
            || previous.files_max_size != settings.files_max_size
            || previous.p2p_mode != settings.p2p_mode
        {
            self.files_settings_changed();
        }
        // Consent alone can take the last camera path away (`direct_only` with direct
        // connections turned off, FR-8.4). A mode change was the only refresh before, so the
        // button stayed enabled after the switch.
        if previous.p2p_mode != settings.p2p_mode
            || previous.allow_direct_connections != settings.allow_direct_connections
        {
            self.camera_availability_refresh_all();
        }
        #[cfg(feature = "positional")]
        if previous.positional != settings.positional {
            self.positional_configure(&settings.positional);
        }
        if settings.talk_mode != TalkMode::PushToTalk {
            self.inner.controls.set_ptt_pressed(false);
        }
        if previous.output_volume_percent != settings.output_volume_percent
            && let Some(audio) = &lock(&self.inner.core).audio
        {
            audio.set_output_volume_percent(settings.output_volume_percent);
        }
        if previous.input_device != settings.input_device
            || previous.output_device != settings.output_device
        {
            let inner = self.inner.clone();
            let (input, output) = (
                settings.input_device.clone(),
                settings.output_device.clone(),
            );
            self.inner
                .rt
                .spawn_blocking(move || {
                    let core = lock(&inner.core);
                    match &core.audio {
                        Some(audio) => audio.set_devices(input, output),
                        None => Ok(()),
                    }
                })
                .await
                .map_err(|e| EngineError::internal(e.to_string()))??;
        }
        Ok(settings)
    }
}

fn theme_choice(theme_id: Option<String>) -> Option<String> {
    theme_id
        .map(|id| id.trim().to_owned())
        .filter(|id| !id.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn fields(label: &str, address: &str, username: &str) -> ServerFields {
        ServerFields {
            label: label.into(),
            address: address.into(),
            port: 64738,
            username: username.into(),
            password: PasswordChange::Keep,
        }
    }

    #[test]
    fn server_input_is_validated() {
        assert_eq!(
            validated(&fields("", " example.org ", " me ")).expect("valid"),
            ("example.org".into(), "example.org".into(), "me".into())
        );
        assert!(validated(&fields("x", "", "me")).is_err());
        assert!(validated(&fields("x", "a b", "me")).is_err());
        assert!(validated(&fields("x", "host", " ")).is_err());
        let mut zero = fields("x", "host", "me");
        zero.port = 0;
        assert!(validated(&zero).is_err());
    }

    /// The phone system cancels the echo (FR-5.25): the engine's canceller stays off, noise
    /// suppression and automatic gain follow the settings as on desktop.
    #[test]
    fn system_echo_cancellation_keeps_the_engine_canceller_off() {
        let controls = DspControls::default();
        let settings = Settings::default();
        assert!(settings.echo_cancellation);
        apply_dsp(&controls, &settings, EchoCancellationMode::Engine);
        assert!(controls.echo_cancellation());
        apply_dsp(&controls, &settings, EchoCancellationMode::System);
        assert!(!controls.echo_cancellation());
        assert!(controls.noise_suppression() && controls.auto_gain());
        let quiet = Settings {
            noise_suppression: false,
            auto_gain: false,
            ..settings
        };
        apply_dsp(&controls, &quiet, EchoCancellationMode::System);
        assert!(!controls.noise_suppression() && !controls.auto_gain());
    }

    /// The Settings choices (FR-3.65) select their libraries; Light runs at its fixed strength.
    #[test]
    fn each_noise_choice_selects_its_backend() {
        let controls = DspControls::default();
        apply_dsp(
            &controls,
            &Settings::default(),
            EchoCancellationMode::Engine,
        );
        assert_eq!(controls.noise_backend(), DspBackend::Nnnoiseless);

        for (choice, backend) in [
            (NoiseBackend::Light, DspBackend::Sonora),
            (NoiseBackend::Advanced, DspBackend::Rnnoise),
            (NoiseBackend::Standard, DspBackend::Nnnoiseless),
        ] {
            let settings = Settings {
                noise_suppression_backend: choice,
                ..Settings::default()
            };
            apply_dsp(&controls, &settings, EchoCancellationMode::Engine);
            assert_eq!(controls.noise_backend(), backend);
        }
        assert_eq!(controls.suppression_level(), DspSuppressionLevel::Moderate);
    }

    pub(super) async fn engine() -> (tempfile::TempDir, Engine) {
        let dir = tempfile::tempdir().expect("tempdir");
        let (engine, _rx) = Engine::new(
            dir.path(),
            crate::SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        (dir, engine)
    }

    #[test]
    fn blank_theme_choice_means_app_theme() {
        assert_eq!(theme_choice(None), None);
        assert_eq!(theme_choice(Some("  ".into())), None);
        assert_eq!(
            theme_choice(Some(" preset:ocean ".into())),
            Some("preset:ocean".into())
        );
    }

    #[tokio::test]
    async fn notification_mute_is_saved_per_server() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (engine, _rx) = Engine::new(
            dir.path(),
            crate::SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        let muted = engine
            .server_add(fields("a", "a.example", "me"))
            .await
            .expect("server");
        let other = engine
            .server_add(fields("b", "b.example", "me"))
            .await
            .expect("server");

        assert_eq!(
            engine.server_name(other.id).expect("name"),
            Some("b".into())
        );
        assert_eq!(engine.server_name(other.id + 100).expect("name"), None);

        let view = engine
            .server_set_notifications_muted(muted.id, true)
            .await
            .expect("mute");
        assert!(view.notifications_muted);
        let servers = engine.servers().await.expect("servers");
        let muted_of = |id| {
            servers
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.notifications_muted)
        };
        assert_eq!(muted_of(muted.id), Some(true));
        assert_eq!(muted_of(other.id), Some(false));

        let view = engine
            .server_set_notifications_muted(muted.id, false)
            .await
            .expect("unmute");
        assert!(!view.notifications_muted);
    }

    #[tokio::test]
    async fn group_mentions_mute_is_saved_per_server() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (engine, _rx) = Engine::new(
            dir.path(),
            crate::SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        let muted = engine
            .server_add(fields("a", "a.example", "me"))
            .await
            .expect("server");
        let other = engine
            .server_add(fields("b", "b.example", "me"))
            .await
            .expect("server");
        assert!(!muted.group_mentions_muted);

        let view = engine
            .server_set_group_mentions_muted(muted.id, true)
            .await
            .expect("mute");
        assert!(view.group_mentions_muted && !view.notifications_muted);
        let servers = engine.servers().await.expect("servers");
        let muted_of = |id| {
            servers
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.group_mentions_muted)
        };
        assert_eq!(muted_of(muted.id), Some(true));
        assert_eq!(muted_of(other.id), Some(false));

        let view = engine
            .server_set_group_mentions_muted(muted.id, false)
            .await
            .expect("unmute");
        assert!(!view.group_mentions_muted);
    }

    #[tokio::test]
    async fn p2p_mode_override_is_saved_per_server() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (engine, _rx) = Engine::new(
            dir.path(),
            crate::SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        let server = engine
            .server_add(fields("a", "a.example", "me"))
            .await
            .expect("server");
        assert_eq!(server.p2p_mode_override, None);

        let view = engine
            .server_set_p2p_mode_override(server.id, Some(P2pMode::RelayOnly))
            .await
            .expect("override");
        assert_eq!(view.p2p_mode_override, Some(P2pMode::RelayOnly));
        let servers = engine.servers().await.expect("servers");
        assert_eq!(servers[0].p2p_mode_override, Some(P2pMode::RelayOnly));

        let view = engine
            .server_set_p2p_mode_override(server.id, None)
            .await
            .expect("reset");
        assert_eq!(view.p2p_mode_override, None);
    }

    /// A TLS server with a fresh self-signed certificate that records every byte a client sends
    /// after the handshake, then hangs up. Stands in for a man in the middle.
    fn eavesdropper() -> (u16, Arc<std::sync::Mutex<Vec<u8>>>) {
        use std::io::Read;

        let generated =
            rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).expect("server cert");
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .expect("protocol versions")
        .with_no_client_auth()
        .with_single_cert(
            vec![generated.cert.der().clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                generated.signing_key.serialize_der(),
            )),
        )
        .expect("server config");
        let config = Arc::new(config);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let received = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = received.clone();
        std::thread::spawn(move || {
            for tcp in listener.incoming() {
                let Ok(tcp) = tcp else { break };
                tcp.set_read_timeout(Some(std::time::Duration::from_millis(500)))
                    .expect("read timeout");
                let tls = rustls::ServerConnection::new(config.clone()).expect("tls");
                let mut stream = rustls::StreamOwned::new(tls, tcp);
                let mut buf = [0u8; 4096];
                // A rejected handshake or the read timeout ends this connection.
                while let Ok(n @ 1..) = stream.read(&mut buf) {
                    lock(&sink).extend_from_slice(&buf[..n]);
                }
            }
        });
        (port, received)
    }

    /// The probe must never send a password to a certificate that differs from the trusted one,
    /// neither the saved nor a typed one, and never the saved one to a server without a trusted
    /// certificate. A password typed for a server without a trusted certificate is sent, as on
    /// a first connection.
    #[tokio::test]
    async fn a_test_connection_withholds_the_password_from_an_untrusted_certificate() {
        let (_dir, engine) = engine().await;
        engine
            .identity_create("Zoe".into(), None)
            .await
            .expect("identity");
        let (port, received) = eavesdropper();
        let saved = "saved-secret-4711";
        let typed = "typed-secret-0815";
        let server = engine
            .server_add(ServerFields {
                password: PasswordChange::Set(saved.into()),
                ..fields("home", "127.0.0.1", "Zoe")
            })
            .await
            .expect("server");
        lock(&engine.inner.store)
            .set_trusted_cert(server.id, "AA:BB:CC")
            .expect("trust another certificate");
        let input = |server_id, password| ServerTestInput {
            address: "127.0.0.1".into(),
            port,
            username: "Zoe".into(),
            password,
            server_id,
            identity_id: None,
        };

        let changed = engine
            .server_test_connection(input(Some(server.id), PasswordChange::Keep))
            .await
            .expect_err("the eavesdropper never completes a login");
        let retyped = engine
            .server_test_connection(input(Some(server.id), PasswordChange::Set(typed.into())))
            .await
            .expect_err("the eavesdropper never completes a login");
        let untrusted = engine
            .server_add(ServerFields {
                password: PasswordChange::Set(saved.into()),
                ..fields("never connected", "127.0.0.1", "Zoe")
            })
            .await
            .expect("server");
        let never_trusted = engine
            .server_test_connection(input(Some(untrusted.id), PasswordChange::Keep))
            .await
            .expect_err("the eavesdropper never completes a login");

        let contains = |secret: &str| {
            lock(&received)
                .windows(secret.len())
                .any(|w| w == secret.as_bytes())
        };
        assert!(
            !lock(&received).is_empty(),
            "the probe still logs in without a password"
        );
        for secret in [saved, typed] {
            assert!(
                !contains(secret),
                "the password reached an untrusted certificate"
            );
        }
        for kind in [changed.kind, retyped.kind, never_trusted.kind] {
            assert_ne!(kind, ErrorKind::WrongPassword);
        }

        let first_contact = "first-contact-2342";
        engine
            .server_test_connection(input(None, PasswordChange::Set(first_contact.into())))
            .await
            .expect_err("the eavesdropper never completes a login");
        assert!(
            contains(first_contact),
            "a typed password is tested against a server without a trusted certificate"
        );
    }

    /// A server that refuses the password-less login is reported as an untrusted certificate,
    /// not as a wrong password.
    #[test]
    fn a_refused_login_without_the_password_names_the_certificate() {
        let refused = EngineError::new(ErrorKind::WrongPassword, "WrongServerPassword: ");
        assert_eq!(
            withheld_failure(refused.clone(), false).kind,
            ErrorKind::CertificateRejected
        );
        assert_eq!(
            withheld_failure(refused, true).kind,
            ErrorKind::CertificateChanged
        );
        let unreachable = EngineError::new(ErrorKind::ServerUnreachable, "closed");
        assert_eq!(withheld_failure(unreachable.clone(), false), unreachable);
    }
}
