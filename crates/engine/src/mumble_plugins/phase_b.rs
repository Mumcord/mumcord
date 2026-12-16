//! The manager's part of phase B (spec 19, FR-19.40 … FR-19.57): the permission switches,
//! plugin data in both directions, key events and the update notice. Positions are in
//! [`super::positional`], the actions themselves in [`super::actions`].

use std::sync::Arc;
use std::time::{Duration, Instant};

use mumcord_mumble_plugins::abi;
use mumcord_mumble_plugins::inspect::Abilities;
use mumcord_mumble_plugins::protocol::{CallResult, PluginCall};
use mumcord_mumble_plugins::supervisor::PluginProcess;
use mumcord_store::{MumblePluginPermissions, MumblePluginProblem, MumblePluginRecord, ServerId};

use super::gate::{self, MumblePluginPermission, Need};
use super::{
    ApiError, ApiRequest, ApiResponse, Handler, Inner, MumblePluginError, MumblePluginManager,
    MumblePluginResult, Phase,
};
use crate::session::lock;

/// How long Mumcord waits for a plugin to say whether it handled plugin data before the next
/// plugin is asked. The watchdog ends a plugin that takes longer than its call limit anyway.
const RECEIVE_WAIT: Duration = Duration::from_secs(5);
/// How long Mumcord waits for an update answer.
const UPDATE_WAIT: Duration = Duration::from_secs(6);

/// Answers one API request of a plugin: the switches and limits first, then the answer.
pub(super) fn answer(inner: &Inner, plugin: &Handler, request: ApiRequest) -> ApiResponse {
    let allowed = |permission| plugin.permissions.get(permission);
    match gate::need(&request) {
        Need::Nothing => {
            if matches!(request, ApiRequest::GetMumbleSetting { .. }) {
                inner.api.act(&plugin.id, request)
            } else {
                inner.api.answer(&plugin.id, request)
            }
        }
        Need::Sample => inner.api.act(&plugin.id, request),
        Need::Act => {
            if !allowed(MumblePluginPermission::Act) {
                return ApiResponse::Error(ApiError::Generic);
            }
            if !plugin.actions.allow(Instant::now()) {
                tracing::debug!(plugin = %plugin.id, "Mumble plugin action over the limit");
                return ApiResponse::Error(ApiError::Generic);
            }
            inner.api.act(&plugin.id, request)
        }
        Need::Messages => {
            if !allowed(MumblePluginPermission::Messages) {
                return ApiResponse::Error(ApiError::Generic);
            }
            let ApiRequest::SendData {
                users,
                data,
                data_id,
                ..
            } = &request
            else {
                return ApiResponse::Error(ApiError::Internal);
            };
            if let Err(error) = gate::check_data(users, data, data_id) {
                if gate::is_mumcord_id(data_id) {
                    // FR-19.44: logged with the plugin id only, never the id or payload.
                    tracing::warn!(
                        plugin = %plugin.id,
                        "Mumble plugin tried to send data under a Mumcord id; refused"
                    );
                }
                return ApiResponse::Error(error);
            }
            if !plugin.messages.allow(Instant::now()) {
                tracing::debug!(plugin = %plugin.id, "Mumble plugin data over the limit");
                return ApiResponse::Error(ApiError::Generic);
            }
            inner.api.act(&plugin.id, request)
        }
    }
}

/// The switches a plugin keeps when a new file replaces it (FR-19.56).
pub(super) struct Kept {
    pub permissions: MumblePluginPermissions,
    pub enabled: bool,
}

/// What survives an update: only with the user's confirmation, and never a switch for an
/// ability the replaced file did not have (if those are unknown, none of them).
pub(super) fn kept_switches(
    previous: &MumblePluginRecord,
    old: Option<Abilities>,
    new: &Abilities,
    keep: bool,
) -> Kept {
    if !keep {
        return Kept {
            permissions: MumblePluginPermissions::default(),
            enabled: false,
        };
    }
    let before = previous.permissions();
    let had = |pick: fn(&Abilities) -> bool| old.as_ref().is_some_and(pick) && pick(new);
    Kept {
        permissions: MumblePluginPermissions {
            // Every plugin can act and has settings; no ability is needed for these.
            act: before.act,
            messages: before.messages && had(|a| a.plugin_messages),
            keyboard: before.keyboard && had(|a| a.keyboard),
            positional: before.positional && had(|a| a.positional),
            audio: before.audio && had(|a| a.audio),
        },
        enabled: previous.enabled,
    }
}

impl MumblePluginManager {
    /// Turns one permission switch of a plugin on or off, also while it runs (section 3).
    pub async fn set_permission(
        &self,
        id: &str,
        permission: MumblePluginPermission,
        on: bool,
    ) -> MumblePluginResult<()> {
        let _op = self.inner.ops.lock().await;
        let record = self.record(id)?;
        let mut permissions = record.permissions();
        match permission {
            MumblePluginPermission::Act => permissions.act = on,
            MumblePluginPermission::Messages => permissions.messages = on,
            MumblePluginPermission::Keyboard => permissions.keyboard = on,
            MumblePluginPermission::Positional => permissions.positional = on,
            MumblePluginPermission::Audio => permissions.audio = on,
        }
        if !self
            .inner
            .store()
            .set_mumble_plugin_permissions(id, &permissions)?
        {
            return Err(MumblePluginError::UnknownPlugin);
        }
        if let Some(slot) = lock(&self.inner.state).slots.get(id) {
            slot.permissions.set(permission, on);
        }
        if permission == MumblePluginPermission::Audio {
            if on {
                // Turned on again after Mumcord turned it off: the note goes (FR-19.51b).
                if record.last_problem == Some(MumblePluginProblem::AudioTooSlow) {
                    self.inner
                        .store()
                        .set_mumble_plugin_last_problem(id, None)?;
                }
                let generation = lock(&self.inner.state)
                    .slots
                    .get(id)
                    .filter(|slot| slot.phase == Phase::Running)
                    .map(|slot| slot.generation);
                if let Some(generation) = generation {
                    self.inner.watch_audio(id, generation);
                }
            } else {
                self.inner.end_audio(id, true);
            }
        }
        tracing::info!(plugin = %id, ?permission, on, "Mumble plugin switch changed");
        self.inner.notify();
        // A sandbox is set up once, before the plugin loads: reading game memory is only
        // allowed or forbidden by a new start.
        if record.sandbox && permission == MumblePluginPermission::Positional {
            self.restart(id).await;
        }
        Ok(())
    }

    /// Switches the OS sandbox of a plugin on or off (#981). A running plugin is started
    /// again, because the sandbox is set up before its library is loaded.
    pub async fn set_sandbox(&self, id: &str, on: bool) -> MumblePluginResult<()> {
        let _op = self.inner.ops.lock().await;
        if !self.inner.store().set_mumble_plugin_sandbox(id, on)? {
            return Err(MumblePluginError::UnknownPlugin);
        }
        tracing::info!(plugin = %id, on, "Mumble plugin sandbox changed");
        self.inner.notify();
        self.restart(id).await;
        Ok(())
    }

    /// Stops a plugin that runs or starts and starts it again with its stored settings.
    async fn restart(&self, id: &str) {
        if !lock(&self.inner.state).slots.contains_key(id) {
            return;
        }
        self.end(&[id.to_owned()]).await;
        match self.record(id) {
            Ok(record) if record.enabled && self.gate().is_ok() => self.launch(record).await,
            Ok(_) => {}
            Err(error) => {
                tracing::error!(plugin = %id, %error, "restarting a Mumble plugin failed")
            }
        }
        self.inner.notify();
    }

    /// A key was pressed or released (FR-19.47): `code` is upstream's key code. Goes to the
    /// running plugins with "Keyboard" on, never while a password field has the focus. Never
    /// waits.
    pub fn key_event(&self, code: u32, pressed: bool) {
        let running = {
            let state = lock(&self.inner.state);
            if state.password_focus {
                return;
            }
            self.inner
                .running_with(&state, MumblePluginPermission::Keyboard)
        };
        for process in running {
            // No answer is expected; a plugin that falls behind is ended by its supervisor.
            let _ = process.call_with_result(PluginCall::KeyEvent { code, pressed });
        }
    }

    /// A key of Mumcord's main window was pressed or released (FR-19.104 … FR-19.106): `key` is
    /// the web's key name, converted to upstream's code; keys upstream has no code for are
    /// dropped. The window sends only keys outside its text fields.
    pub fn window_key_event(&self, key: &str, pressed: bool) {
        if let Some(code) = super::keys::mumble_key_code(key) {
            self.key_event(code, pressed);
        }
    }

    /// Whether a password field of Mumcord has the focus (FR-19.47).
    pub fn set_password_focus(&self, focused: bool) {
        lock(&self.inner.state).password_focus = focused;
    }
}

impl Inner {
    /// The helpers of running plugins whose `permission` is on.
    pub(super) fn running_with(
        &self,
        state: &super::State,
        permission: MumblePluginPermission,
    ) -> Vec<Arc<PluginProcess>> {
        state
            .slots
            .values()
            .filter(|slot| slot.phase == Phase::Running && slot.greeted)
            .filter(|slot| slot.permissions.get(permission))
            .filter_map(|slot| slot.process.clone())
            .collect()
    }

    pub(super) fn deliver_data(
        self: &Arc<Self>,
        server_id: ServerId,
        sender: u32,
        data_id: String,
        data: Vec<u8>,
    ) {
        if gate::is_mumcord_id(&data_id) {
            return;
        }
        let Some(connection) = self.api.connection_of_server(server_id) else {
            return;
        };
        let running = {
            let state = lock(&self.state);
            self.running_with(&state, MumblePluginPermission::Messages)
        };
        if running.is_empty() {
            return;
        }
        // One plugin after the other, off the session task: each may take its time, and the
        // first that handled the data ends the round (FR-19.45).
        self.rt.spawn_blocking(move || {
            for process in running {
                let call = PluginCall::ReceiveData {
                    connection,
                    sender,
                    data: data.clone(),
                    data_id: data_id.clone(),
                };
                let Some(answer) = process.call_with_result(call) else {
                    continue;
                };
                if let Ok(Some(CallResult::Handled(true))) = answer.recv_timeout(RECEIVE_WAIT) {
                    break;
                }
            }
        });
    }

    /// Asks a plugin that just started whether it has an update, then once a day while the
    /// same start runs (FR-19.57). Mumcord only shows the address; it never fetches it.
    pub(super) fn watch_updates(self: &Arc<Self>, id: &str, generation: u64) {
        let inner = Arc::downgrade(self);
        let id = id.to_owned();
        self.rt.spawn(async move {
            loop {
                let Some(manager) = inner.upgrade() else {
                    return;
                };
                let Some(process) = manager.process_of(&id, generation) else {
                    return;
                };
                let asked = tokio::task::spawn_blocking(move || {
                    process
                        .call_with_result(PluginCall::CheckUpdate)
                        .and_then(|answer| answer.recv_timeout(UPDATE_WAIT).ok().flatten())
                })
                .await;
                let url = match asked {
                    Ok(Some(CallResult::Update {
                        available: true,
                        url,
                    })) => gate::update_url(url.as_deref()),
                    _ => None,
                };
                manager.set_update_url(&id, generation, url);
                drop(manager);
                tokio::time::sleep(gate::UPDATE_INTERVAL).await;
            }
        });
    }

    fn process_of(&self, id: &str, generation: u64) -> Option<Arc<PluginProcess>> {
        lock(&self.state)
            .slots
            .get(id)
            .filter(|slot| slot.generation == generation && slot.phase == Phase::Running)
            .and_then(|slot| slot.process.clone())
    }

    fn set_update_url(&self, id: &str, generation: u64, url: Option<String>) {
        let changed = {
            let mut state = lock(&self.state);
            match state.slots.get_mut(id) {
                Some(slot) if slot.generation == generation && slot.update_url != url => {
                    slot.update_url = url;
                    true
                }
                _ => false,
            }
        };
        if changed {
            tracing::info!(plugin = %id, "Mumble plugin reports an update");
            self.notify();
        }
    }

    /// Whether the plugin's file offers positional data and the plugin may deliver it.
    pub(super) fn positional_plugins(&self) -> Vec<super::positional::PositionHelper> {
        let state = lock(&self.state);
        state
            .slots
            .iter()
            .filter(|(_, slot)| slot.phase == Phase::Running && slot.greeted)
            .filter(|(_, slot)| slot.permissions.get(MumblePluginPermission::Positional))
            .filter_map(|(id, slot)| {
                let process = slot.process.clone()?;
                let info = process.info()?;
                (info.features & abi::FEATURE_POSITIONAL != 0).then(|| {
                    super::positional::PositionHelper {
                        id: id.clone(),
                        generation: slot.generation,
                        name: info.name.clone(),
                        process,
                    }
                })
            })
            .collect()
    }

    pub(super) fn set_delivering(&self, id: &str, generation: u64, delivering: bool) {
        let changed = {
            let mut state = lock(&self.state);
            match state.slots.get_mut(id) {
                Some(slot)
                    if slot.generation == generation && slot.delivering_positions != delivering =>
                {
                    slot.delivering_positions = delivering;
                    true
                }
                _ => false,
            }
        };
        if changed {
            tracing::info!(plugin = %id, delivering, "Mumble plugin positional data");
            self.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(permissions: MumblePluginPermissions) -> MumblePluginRecord {
        MumblePluginRecord {
            id: "radio".into(),
            file_name: "libradio.so".into(),
            size: 1,
            sha256: "a".repeat(64),
            approved_at: 0,
            bundle_name: None,
            bundle_version: None,
            reported_name: None,
            reported_version: None,
            author: None,
            description: None,
            api_version: None,
            enabled: true,
            allow_act: permissions.act,
            allow_messages: permissions.messages,
            allow_keyboard: permissions.keyboard,
            allow_positional: permissions.positional,
            allow_audio: permissions.audio,
            audio_confirmed: false,
            last_problem: None,
            sandbox: false,
        }
    }

    const ALL_ON: MumblePluginPermissions = MumblePluginPermissions {
        act: true,
        messages: true,
        keyboard: true,
        positional: true,
        audio: true,
    };

    #[test]
    fn an_update_keeps_nothing_without_the_users_confirmation() {
        let kept = kept_switches(
            &record(ALL_ON),
            Some(Abilities::default()),
            &Abilities::default(),
            false,
        );
        assert_eq!(kept.permissions, MumblePluginPermissions::default());
        assert!(!kept.enabled);
    }

    #[test]
    fn an_update_never_keeps_a_switch_for_a_new_ability() {
        let old = Abilities {
            keyboard: true,
            ..Abilities::default()
        };
        let new = Abilities {
            keyboard: true,
            positional: true,
            plugin_messages: true,
            audio: true,
            ..Abilities::default()
        };
        let kept = kept_switches(&record(ALL_ON), Some(old), &new, true);
        assert_eq!(
            kept.permissions,
            MumblePluginPermissions {
                act: true,
                messages: false,
                keyboard: true,
                positional: false,
                audio: false,
            }
        );
        assert!(kept.enabled);
        let unknown = kept_switches(&record(ALL_ON), None, &new, true);
        assert!(!unknown.permissions.keyboard && unknown.permissions.act);
        assert!(!unknown.permissions.audio);

        let audio = Abilities {
            audio: true,
            ..Abilities::default()
        };
        let kept = kept_switches(&record(ALL_ON), Some(audio), &new, true);
        assert!(kept.permissions.audio);
    }
}
