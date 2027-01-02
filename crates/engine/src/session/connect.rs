//! What the UI asks of a connection: connect, disconnect, reconnect, the trust decision and
//! the shutdown of all connections.
//!
//! Lock order: `core` before `store`. Neither lock is held across an `.await`.

use std::cmp::Reverse;
use std::time::Duration;

use mumcord_store::{SavedServer, ServerId};

use super::convert::resolve_path;
use super::{
    CertQuestion, ConnState, Engine, EngineError, EngineResult, ErrorKind, Slot, lock, store_error,
};

/// Longest wait on quit for the connections to send what is still queued (they drain in parallel,
/// each bounded by the protocol's own drain timeout), so quitting never hangs.
const SHUTDOWN_DRAIN: Duration = Duration::from_secs(2);

/// The error kind for a declined trust question.
fn declined_kind(changed: bool) -> ErrorKind {
    if changed {
        ErrorKind::CertificateChanged
    } else {
        ErrorKind::CertificateRejected
    }
}

impl Engine {
    /// State of the voice server, else of the server the voice pipeline is bound to, else of
    /// any server in a slot; `Disconnected` when no server is.
    pub fn connection_state(&self) -> ConnState {
        let core = lock(&self.inner.core);
        core.voice_server
            .or(core.audio_server)
            .and_then(|id| core.slots.get(&id))
            .or_else(|| core.slots.values().min_by_key(|s| s.generation))
            .map_or(ConnState::Disconnected { error: None }, |slot| {
                slot.machine.state().clone()
            })
    }

    /// State of one server; `Disconnected` when it is in no slot.
    pub fn connection_state_of(&self, server_id: ServerId) -> ConnState {
        lock(&self.inner.core)
            .slots
            .get(&server_id)
            .map_or(ConnState::Disconnected { error: None }, |slot| {
                slot.machine.state().clone()
            })
    }

    /// States of every server that is not disconnected, in connect order.
    pub fn connections(&self) -> Vec<ConnState> {
        let core = lock(&self.inner.core);
        let mut slots: Vec<&Slot> = core.slots.values().collect();
        slots.sort_by_key(|s| s.generation);
        slots.iter().map(|s| s.machine.state().clone()).collect()
    }

    /// Connects to a saved server next to the connected ones (FR-2.1, FR-2.6), within the
    /// limit of the settings. Lands read-only (self-muted and deafened) where the server puts
    /// the user; a `channel_path` (from a link) counts as an explicit join instead and moves
    /// voice there. On a server that is already connected only the `channel_path` is joined.
    pub fn connect(
        &self,
        server_id: ServerId,
        channel_path: Option<Vec<String>>,
    ) -> EngineResult<()> {
        self.connect_with_password(server_id, channel_path, None)
    }

    /// As [`Engine::connect`], with a one-off `password` replacing the saved one for this
    /// connection (retry after a wrong password, FR-2.59). Nothing is saved.
    pub fn connect_with_password(
        &self,
        server_id: ServerId,
        channel_path: Option<Vec<String>>,
        password: Option<String>,
    ) -> EngineResult<()> {
        let max = {
            let store = lock(&self.inner.store);
            if store.server(server_id).map_err(store_error)?.is_none() {
                return Err(EngineError::new(ErrorKind::NotFound, "unknown server"));
            }
            store.settings().map_err(store_error)?.max_connected_servers
        };
        let joined = {
            let core = lock(&self.inner.core);
            if let Some(slot) = core.slots.get(&server_id) {
                let target = slot
                    .session
                    .as_ref()
                    .zip(channel_path.as_ref())
                    .map(|(session, path)| session.handle.with_state(|s| resolve_path(s, path)));
                Some(target.flatten())
            } else {
                if core.slots.len() >= usize::from(max) {
                    return Err(limit_error(max));
                }
                None
            }
        };
        if let Some(target) = joined {
            return match target {
                Some(channel_id) => self.join_channel(server_id, channel_id),
                None => Ok(()),
            };
        }
        match password {
            Some(password) => {
                lock(&self.inner.password_overrides).insert(server_id, password);
            }
            None => {
                lock(&self.inner.password_overrides).remove(&server_id);
            }
        }
        // Taken even when a link joins a channel: the offer is for the first connect only.
        let rejoin = lock(&self.inner.rejoin_offers).remove(&server_id);
        if rejoin.is_some() && lock(&self.inner.core).voice_server.is_none() {
            // Offered once; the stored channel must not offer it again after the next quit.
            self.inner.forget_voice_channel();
        }
        let rejoin = rejoin.filter(|_| channel_path.is_none());
        self.inner.start(server_id, channel_path, rejoin);
        Ok(())
    }

    /// Connects at app start (FR-2.7): servers marked "Always connect at start" first, then
    /// the servers connected when the app last quit, most recent first (the voice server
    /// before the others, then the saved order), up to the limit. Every connect is read-only.
    /// Nothing connects before the first-run wizard created an identity. With "Forget local
    /// mutes when Mumcord starts" on, every stored local mute is cleared first (FR-15.2).
    pub async fn connect_at_start(&self) -> EngineResult<()> {
        let settings = lock(&self.inner.store).settings().map_err(store_error)?;
        // The one clearing moment (FR-15.2, FR-15.4): once per app start, before any connect,
        // so sessions start from the cleared state (FR-15.7). Reconnects and server switches
        // go through `connect` and never clear. A failed sweep is logged and must not stop
        // the startup connects.
        if settings.forget_local_mutes_on_start {
            match lock(&self.inner.store).clear_local_mutes() {
                // Count only: names and certificate hashes never go into logs.
                Ok(cleared) => {
                    tracing::debug!(cleared, "forgot the stored local mutes at start");
                }
                Err(e) => {
                    tracing::warn!(error = %e, "forgetting the local mutes at start failed");
                }
            }
        }
        if self.inner.default_identity_id().await?.is_none() {
            return Ok(());
        }
        let servers = lock(&self.inner.store).servers().map_err(store_error)?;
        for server_id in start_servers(&servers, settings.max_connected_servers) {
            if let Err(e) = self.connect(server_id, None) {
                tracing::warn!(server_id, error = %e, "connecting at start failed");
            }
        }
        Ok(())
    }

    /// Disconnects one server and cancels its reconnecting or pending trust question
    /// (FR-2.9). A server that is not connected is left alone.
    pub fn disconnect(&self, server_id: ServerId) {
        let mut core = lock(&self.inner.core);
        if !core.slots.contains_key(&server_id) {
            return;
        }
        if core.audio_server == Some(server_id) {
            self.inner.hang_up(&mut core);
        }
        self.inner.end_slot(&mut core, server_id, None);
    }

    /// Disconnects every server for quitting or restarting the app (FR-2.9). Unlike
    /// [`Engine::disconnect`] it keeps the voice channel, so the next start offers to rejoin
    /// it (QA.9), and records which servers were connected for the next start (FR-2.7). The
    /// returned future resolves once the connections have sent what was still queued (chat,
    /// status, plugin data), at most [`SHUTDOWN_DRAIN`] later; await it before exiting. While
    /// in a voice channel it also waits for the quit sound (#325), at most
    /// [`QUIT_WAIT_MAX`](crate::sounds::QUIT_WAIT_MAX), in parallel with the drain.
    pub fn shutdown(&self) -> impl Future<Output = ()> + Send + use<> {
        // Quitting saves a running recording (FR-26.23).
        self.stop_recording();
        // Never leave other apps quiet (FR-28.16).
        self.other_apps_quit();
        self.files_quit();
        self.camera_quit();
        // Quitting never waits for speech (FR-22.37).
        self.inner.events.read_aloud().stop_all();
        self.flush_chat_pending();
        let mut core = lock(&self.inner.core);
        let mut slots: Vec<(ServerId, u64)> = core
            .slots
            .iter()
            .map(|(id, s)| (*id, s.generation))
            .collect();
        slots.sort_by_key(|(_, generation)| *generation);
        let connected: Vec<ServerId> = slots.iter().map(|(id, _)| *id).collect();
        if let Err(e) = lock(&self.inner.store).set_quit_state(
            &connected,
            core.voice_server,
            crate::chat::now_millis(),
        ) {
            tracing::warn!(error = %e, "saving the connected servers failed");
        }
        let closed: Vec<_> = core
            .slots
            .values()
            .filter_map(|slot| slot.session.as_ref().map(|s| s.handle.closed()))
            .collect();
        let sound = self.inner.quit_sound(&mut core);
        for server_id in connected {
            self.inner.close_slot(&mut core, server_id, None);
        }
        // The connections drain in their own tasks, in parallel; this only waits for the last.
        let all_closed = async move {
            for closed in closed {
                closed.await;
            }
        };
        let drained = async move {
            if tokio::time::timeout(SHUTDOWN_DRAIN, all_closed)
                .await
                .is_err()
            {
                tracing::warn!("connections did not close in time on shutdown");
            }
        };
        #[cfg(feature = "mumble-plugins")]
        let mumble_plugins = self.inner.mumble_plugins.get().cloned();
        // The helper processes of Mumble plugins end with Mumcord.
        let helpers = async move {
            #[cfg(feature = "mumble-plugins")]
            if let Some(plugins) = mumble_plugins {
                plugins.shutdown().await;
            }
        };
        // The quit sound plays while the connections drain, not after.
        async move {
            tokio::join!(drained, tokio::time::sleep(sound), helpers);
        }
    }

    /// Reconnects `server_id` at once, for an app that just got a working network again (a phone
    /// moving between Wi-Fi and mobile data): while reconnecting, the wait before the next attempt
    /// ends now; while connected, the connection is dropped, because its socket may be dead
    /// without any sign yet, and set up again right away. Either way the reconnect returns to
    /// the last channel with the own mute and deafen, like any reconnect. Does nothing while the
    /// first connect is still running or a trust decision is pending.
    pub fn reconnect_now(&self, server_id: ServerId) -> EngineResult<()> {
        let core = lock(&self.inner.core);
        let slot = core
            .slots
            .get(&server_id)
            .ok_or_else(|| EngineError::new(ErrorKind::NotConnected, "not connected"))?;
        let running = matches!(slot.machine.state(), ConnState::Reconnecting { .. })
            || (matches!(slot.machine.state(), ConnState::Connected { .. })
                && slot.session.is_some());
        if running && slot.pending_trust.is_none() {
            slot.wake.request();
        }
        Ok(())
    }

    /// Stops reconnecting; same as disconnecting.
    pub fn reconnect_cancel(&self, server_id: ServerId) {
        self.disconnect(server_id);
    }

    /// The certificate questions still waiting for an answer, in connect order. The servers
    /// connected at app start can ask before the UI listens to `CertTrustRequired`.
    pub fn cert_trust_pending(&self) -> Vec<CertQuestion> {
        let core = lock(&self.inner.core);
        let mut slots: Vec<(&ServerId, &Slot)> = core.slots.iter().collect();
        slots.sort_by_key(|(_, slot)| slot.generation);
        slots
            .into_iter()
            .filter_map(|(server_id, slot)| {
                let pending = slot.pending_trust.as_ref()?;
                Some(CertQuestion {
                    server_id: *server_id,
                    fingerprint: pending.fingerprint.clone(),
                    previous_fingerprint: pending.previous.clone(),
                })
            })
            .collect()
    }

    /// Answers a `CertTrustRequired` event.
    pub fn cert_trust_decide(
        &self,
        server_id: ServerId,
        fingerprint: &str,
        trust: bool,
    ) -> EngineResult<()> {
        let pending = {
            let mut core = lock(&self.inner.core);
            let slot = core
                .slots
                .get_mut(&server_id)
                .filter(|slot| {
                    slot.pending_trust
                        .as_ref()
                        .is_some_and(|p| p.fingerprint == fingerprint)
                })
                .ok_or_else(|| EngineError::invalid("no such certificate question"))?;
            let pending = slot.pending_trust.take().expect("checked above");
            if !trust {
                let error = EngineError::new(
                    declined_kind(pending.previous.is_some()),
                    "server certificate not trusted",
                );
                self.inner.end_slot(&mut core, server_id, Some(error));
                return Ok(());
            }
            pending
        };
        lock(&self.inner.store)
            .set_trusted_cert(server_id, &pending.fingerprint)
            .map_err(store_error)?;
        self.inner
            .start(server_id, pending.channel_path, pending.rejoin);
        Ok(())
    }
}

/// The refusal for connecting (or marking) more servers than the limit allows (FR-2.1).
pub(crate) fn limit_error(max: u8) -> EngineError {
    EngineError::new(
        ErrorKind::ServerLimitReached,
        format!(
            "at most {max} servers can be connected at the same time; \
             change the limit in Settings → Servers"
        ),
    )
}

/// Servers to connect at app start (FR-2.7): "Always connect at start" first, then the
/// servers connected at the last quit, most recent first (the voice server before the others,
/// then the saved order), up to `max`.
fn start_servers(servers: &[SavedServer], max: u8) -> Vec<ServerId> {
    let mut previous: Vec<&SavedServer> = servers
        .iter()
        .filter(|s| !s.always_connect_at_start && s.connected_at_quit.is_some())
        .collect();
    // Stable: equal servers keep the saved order.
    previous.sort_by_key(|s| (Reverse(s.connected_at_quit), !s.was_voice_server_at_quit));
    servers
        .iter()
        .filter(|s| s.always_connect_at_start)
        .chain(previous)
        .map(|s| s.id)
        .take(usize::from(max))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(id: ServerId, always: bool, quit_at: Option<i64>, voice: bool) -> SavedServer {
        SavedServer {
            id,
            label: format!("s{id}"),
            address: "localhost".into(),
            port: 64738,
            username: "me".into(),
            last_channel: None,
            save_history: true,
            sort_order: id,
            always_connect_at_start: always,
            connected_at_quit: quit_at,
            was_voice_server_at_quit: voice,
            notifications_muted: false,
            group_mentions_muted: false,
            theme_id: None,
            identity_id: None,
            p2p_mode_override: None,
        }
    }

    #[test]
    fn start_connects_marked_servers_first_then_the_most_recent_up_to_the_limit() {
        let servers = [
            saved(1, false, Some(100), false),
            saved(2, false, Some(100), true),
            saved(3, true, None, false),
            saved(4, false, None, false),
            saved(5, false, Some(50), false),
        ];
        assert_eq!(start_servers(&servers, 5), [3, 2, 1, 5]);
        assert_eq!(
            start_servers(&servers, 2),
            [3, 2],
            "AC-2.6: C plus the most recent"
        );
        assert_eq!(start_servers(&servers, 1), [3]);
    }

    #[test]
    fn limit_error_names_limit_and_setting() {
        let error = limit_error(2);
        assert_eq!(error.kind, ErrorKind::ServerLimitReached);
        assert!(error.message.contains('2') && error.message.contains("Settings → Servers"));
    }

    #[test]
    fn declined_changed_cert_keeps_its_kind() {
        assert_eq!(declined_kind(true), ErrorKind::CertificateChanged);
        assert_eq!(declined_kind(false), ErrorKind::CertificateRejected);
    }
}

#[cfg(test)]
mod password_override_tests {
    use super::*;
    use crate::{PasswordChange, SecretStore, ServerFields};

    // Single-threaded runtime: the connect task cannot run (and close the slot) before the
    // assertions, so the override is observable right after the call.
    #[tokio::test]
    async fn retry_password_is_kept_for_this_connect_only() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (engine, _rx) = Engine::new(
            dir.path(),
            SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        engine
            .identity_create("Tester".into(), None)
            .await
            .expect("identity");
        let server = engine
            .server_add(ServerFields {
                label: "s".into(),
                address: "127.0.0.1".into(),
                port: 1,
                username: "me".into(),
                password: PasswordChange::Set("saved".into()),
            })
            .await
            .expect("server");

        engine
            .connect_with_password(server.id, None, Some("typed".into()))
            .expect("connect");
        assert_eq!(
            lock(&engine.inner.password_overrides).get(&server.id),
            Some(&"typed".to_owned())
        );

        // The slot closing (disconnect or fatal failure) drops the override: the next plain
        // connect uses the saved password again.
        engine
            .inner
            .close_slot(&mut lock(&engine.inner.core), server.id, None);
        assert!(lock(&engine.inner.password_overrides).is_empty());
        engine.connect(server.id, None).expect("plain connect");
        assert!(lock(&engine.inner.password_overrides).is_empty());
    }
}

#[cfg(test)]
mod forget_local_mutes_tests {
    use super::*;
    use crate::{PasswordChange, SecretStore, ServerFields};
    use mumcord_store::PersonSetting;

    const HASH: &str = "aa11";

    // Single-threaded runtime: the connect task cannot run before the assertions, so the
    // stored person setting is observable right after the call. Port 1 is unreachable; the
    // sweep must not depend on a connect succeeding.
    async fn engine_with_muted_person(forget: bool) -> (Engine, tempfile::TempDir, ServerId) {
        let dir = tempfile::tempdir().expect("tempdir");
        let (engine, _rx) = Engine::new(
            dir.path(),
            SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        engine
            .identity_create("Tester".into(), None)
            .await
            .expect("identity");
        let server = engine
            .server_add(ServerFields {
                label: "s".into(),
                address: "127.0.0.1".into(),
                port: 1,
                username: "me".into(),
                password: PasswordChange::Keep,
            })
            .await
            .expect("server");
        let store = engine.store_handle();
        let stored = lock(&store);
        let mut settings = stored.settings().expect("settings");
        settings.forget_local_mutes_on_start = forget;
        stored.save_settings(&settings).expect("save settings");
        stored
            .set_person_setting(
                server.id,
                HASH,
                &PersonSetting {
                    volume: 80,
                    local_mute: true,
                    share_volume: 60,
                },
            )
            .expect("person setting");
        let mut saved = stored.server(server.id).expect("server").expect("saved");
        saved.always_connect_at_start = true;
        stored.update_server(&saved).expect("always connect");
        drop(stored);
        (engine, dir, server.id)
    }

    fn person(engine: &Engine, server_id: ServerId) -> PersonSetting {
        lock(&engine.store_handle())
            .person_setting(server_id, HASH)
            .expect("person setting")
            .expect("stored")
    }

    #[tokio::test]
    async fn start_with_the_flag_on_clears_mutes_before_connecting() {
        let (engine, _dir, server_id) = engine_with_muted_person(true).await;
        engine.connect_at_start().await.expect("connect at start");
        let setting = person(&engine, server_id);
        assert!(!setting.local_mute, "FR-15.2: the sweep ran at start");
        assert_eq!(setting.volume, 80, "volumes are never touched");
        assert_eq!(setting.share_volume, 60, "share volumes are never touched");
    }

    #[tokio::test]
    async fn start_with_the_flag_off_keeps_mutes() {
        let (engine, _dir, server_id) = engine_with_muted_person(false).await;
        engine.connect_at_start().await.expect("connect at start");
        assert!(person(&engine, server_id).local_mute, "FR-15.3");
    }

    #[tokio::test]
    async fn connect_never_clears_even_with_the_flag_on() {
        let (engine, _dir, server_id) = engine_with_muted_person(true).await;
        // `connect` is also the reconnect and server-switch path (FR-15.4).
        engine.connect(server_id, None).expect("connect");
        assert!(person(&engine, server_id).local_mute);
    }

    #[tokio::test]
    async fn turning_the_flag_on_clears_nothing_immediately() {
        let (engine, _dir, server_id) = engine_with_muted_person(false).await;
        let mut settings = engine.settings().expect("settings");
        settings.forget_local_mutes_on_start = true;
        engine.update_settings(settings).await.expect("update");
        assert!(
            person(&engine, server_id).local_mute,
            "FR-15.5: only the next app start clears"
        );
    }
}
