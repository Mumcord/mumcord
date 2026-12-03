//! The voice server: the one server that has the voice. Taking and leaving the voice, joining
//! a channel, the own mute and deafen state and the voice channel remembered for the next start.
//!
//! Lock order: `core` before `store`. Neither lock is held across an `.await`.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use mumcord_store::{OwnVoice, ServerId};

use crate::session::convert::{channel_path, join_path};
use crate::session::machine::SelfVoice;
use crate::session::{
    Core, Engine, EngineError, EngineEvent, EngineResult, ErrorKind, Inner, OwnMuteState, convert,
    load_server, lock, store_error,
};

impl Engine {
    /// The server that carries voice (FR-2.2), `None` while every server is read-only.
    pub fn voice_server(&self) -> Option<ServerId> {
        lock(&self.inner.core).voice_server
    }

    /// Stops voice on the voice server while keeping every connection (chat and read-along stay
    /// live). Does nothing while no server has voice.
    pub fn leave_voice(&self) {
        let mut core = lock(&self.inner.core);
        self.inner.leave_voice(&mut core);
    }

    /// Mutes the voice server. Without one, it applies to the only connected server (leaving
    /// read-only there, as with a single server); with several read-only servers only the
    /// choice is remembered for the next join.
    pub fn set_self_mute(&self, mute: bool) -> EngineResult<()> {
        self.inner.change_own_voice(|v| v.set_mute(mute))
    }

    /// Deafens like [`Engine::set_self_mute`] mutes.
    pub fn set_self_deaf(&self, deaf: bool) -> EngineResult<()> {
        self.inner.change_own_voice(|v| v.set_deaf(deaf))
    }

    /// The own mute and deafen state that mute and deafen act on: the voice server's, else the
    /// choice remembered for the next join (remote control, FR-23.20).
    pub fn own_mute_state(&self) -> OwnMuteState {
        {
            let core = lock(&self.inner.core);
            if let Some(slot) = core.voice_server.and_then(|id| core.slots.get(&id)) {
                return OwnMuteState {
                    muted: slot.self_voice.mute,
                    deafened: slot.self_voice.deaf,
                };
            }
        }
        let own = self.inner.own_voice();
        OwnMuteState {
            muted: own.mute || own.deaf,
            deafened: own.deaf,
        }
    }

    /// Mutes like [`Engine::set_self_mute`], but never turns voice on: without a voice server
    /// only the choice for the next join changes, even with a single read-only server
    /// (remote control, FR-23.22).
    pub fn set_self_mute_in_voice(&self, mute: bool) -> EngineResult<()> {
        self.inner.change_voice_or_remember(|v| v.set_mute(mute))
    }

    /// Deafens like [`Engine::set_self_mute_in_voice`] mutes.
    pub fn set_self_deaf_in_voice(&self, deaf: bool) -> EngineResult<()> {
        self.inner.change_voice_or_remember(|v| v.set_deaf(deaf))
    }

    /// Explicit join: moves there (unless already there) and turns voice on with the user's last
    /// own mute/deafen choice (QA.7). On a server without voice it moves voice there; the
    /// previous voice server becomes read-only (FR-2.2).
    pub fn join_channel(&self, server_id: ServerId, channel_id: u32) -> EngineResult<()> {
        let ctx = self.session_ctx_for(server_id)?;
        let (known, here) = ctx.handle.with_state(|s| {
            (
                s.channels.contains_key(&channel_id),
                s.own_user().map(|u| u.channel_id) == Some(channel_id),
            )
        });
        if !known {
            return Err(EngineError::new(ErrorKind::NotFound, "unknown channel"));
        }
        if !here {
            // Noted before sending so a quick refusal always finds the attempt.
            lock(&self.inner.password_attempts).request(server_id, channel_id);
            ctx.handle
                .join_channel(channel_id)
                .map_err(convert::command_error)
                .inspect_err(|_| self.inner.forget_password_attempt(server_id))?;
        }
        let own = self.inner.own_voice();
        let joined = {
            let mut core = lock(&self.inner.core);
            self.inner.take_voice(&mut core, server_id);
            let mut voice = core
                .slots
                .get(&server_id)
                .map(|s| s.self_voice)
                .ok_or_else(EngineError::not_connected)?;
            let joins = joins_voice(!here, voice);
            let switches = !here && voice.own().is_some();
            voice.join(own);
            joins.then_some((voice, switches))
        };
        // Before the voice change is sent, so the hub knows its echo when it arrives.
        if let Some((voice, switches)) = joined {
            let sounds = self.inner.events.sounds();
            if switches {
                sounds.channel_switch(channel_id, voice.mute, voice.deaf);
            } else {
                sounds.voice_join((!here).then_some(channel_id), voice.mute, voice.deaf);
            }
        }
        self.inner.change_self_voice(server_id, |v| v.join(own))?;
        // The server's echo of the move may come too late, e.g. when the app quits right away.
        self.inner.remember_voice_channel_at(server_id, channel_id);
        Ok(())
    }
}

impl Inner {
    pub(crate) fn is_audio_server(&self, server_id: ServerId) -> bool {
        load_server(&self.events.routing.audio) == Some(server_id)
    }

    /// Self-deafens and mutes a still connected server; the user stays in their channel.
    fn make_read_only(core: &mut Core, server_id: ServerId) {
        let Some(slot) = core.slots.get_mut(&server_id) else {
            return;
        };
        slot.self_voice = SelfVoice::read_only();
        // Deafening on the server mutes too.
        if let Some(session) = &slot.session
            && let Err(e) = session.handle.set_self_deaf(true)
        {
            tracing::warn!(error = %e, "making the server read-only failed");
        }
    }

    /// A whisper or shout going to `server_id` ends: voice no longer goes there.
    fn end_whisper_on(&self, server_id: ServerId) {
        crate::whisper::on_voice_lost(
            &self.active_whisper,
            &self.controls,
            &self.events,
            server_id,
        );
    }

    /// The voice server's connection ended: nothing of the talking there carries over to the
    /// next connection. A whisper ends, and a push-to-talk key counts as released, so a key
    /// whose release was missed cannot keep the microphone open after a reconnect.
    pub(crate) fn reset_talking(&self, server_id: ServerId) {
        self.end_whisper_on(server_id);
        self.controls.set_ptt_pressed(false);
    }

    /// Stops voice on the voice server without leaving it ("Leave voice"): the server becomes
    /// read-only like any other connected one and no server has voice until the next explicit
    /// join. Uses only the self-deafen flag, so it works on every standard Mumble server.
    fn leave_voice(self: &Arc<Self>, core: &mut Core) {
        let Some(server_id) = core.voice_server.take() else {
            return;
        };
        self.end_whisper_on(server_id);
        Self::make_read_only(core, server_id);
        // Nothing to offer for rejoining after a restart, as after a disconnect.
        self.forget_voice_channel();
        crate::camera::stop::on_voice_server_changed(&self.cameras, None);
        self.events.emit(EngineEvent::VoiceServerChanged(None));
        self.rebind_audio(core);
    }

    /// Makes `server_id` the voice server (FR-2.2). The previous voice server becomes
    /// read-only again: self-deafened and muted, the user stays in their channel.
    pub(crate) fn take_voice(self: &Arc<Self>, core: &mut Core, server_id: ServerId) {
        if core.voice_server == Some(server_id) {
            return;
        }
        if let Some(previous) = core.voice_server.take() {
            self.end_whisper_on(previous);
            Self::make_read_only(core, previous);
        }
        core.voice_server = Some(server_id);
        // Only the voice server's channel is offered for rejoining after a restart (FR-2.3).
        self.forget_voice_channel();
        crate::camera::stop::on_voice_server_changed(&self.cameras, Some(server_id));
        self.events
            .emit(EngineEvent::VoiceServerChanged(Some(server_id)));
        self.rebind_audio(core);
    }

    /// While voice is on, remembers the voice server's channel so a restart can offer to
    /// rejoin it (QA.9). Unlike `last_channel` it is never the read-only channel of a fresh
    /// connect.
    pub(crate) fn remember_voice_channel(&self, core: &Core) {
        let Some(server_id) = core.voice_server else {
            return;
        };
        let Some(slot) = core.slots.get(&server_id) else {
            return;
        };
        let Some(session) = &slot.session else {
            return;
        };
        if slot.self_voice.own().is_none() {
            return;
        }
        let Some(path) = session
            .handle
            .with_state(|s| s.own_user().and_then(|u| channel_path(s, u.channel_id)))
        else {
            return;
        };
        if let Err(e) = lock(&self.store).set_voice_channel(server_id, &join_path(&path)) {
            tracing::warn!(error = %e, "saving the voice channel failed");
        }
    }

    /// Remembers `channel_id` as the voice channel if `server_id` has voice (QA.9).
    fn remember_voice_channel_at(&self, server_id: ServerId, channel_id: u32) {
        let core = lock(&self.core);
        if core.voice_server != Some(server_id) {
            return;
        }
        let Some(path) = core
            .session(server_id)
            .ok()
            .and_then(|s| s.handle.with_state(|st| channel_path(st, channel_id)))
        else {
            return;
        };
        if let Err(e) = lock(&self.store).set_voice_channel(server_id, &join_path(&path)) {
            tracing::warn!(error = %e, "saving the voice channel failed");
        }
    }

    /// Voice ended other than by quitting the app: nothing to offer on the next start.
    pub(crate) fn forget_voice_channel(&self) {
        if let Err(e) = lock(&self.store).clear_voice_channels() {
            tracing::warn!(error = %e, "clearing the voice channel failed");
        }
    }

    /// Voice state of a fresh connect without a link: read-only, or (setting "Connect muted
    /// until I join a channel" off, QA.22) the last own mute/deafen choice right away, unless
    /// another server already has voice (FR-2.2).
    pub(crate) fn landing_voice(&self, server_id: ServerId) -> SelfVoice {
        let connect_muted = lock(&self.store)
            .settings()
            .map(|s| s.connect_muted)
            .unwrap_or_else(|e| {
                tracing::warn!(error = %e, "reading the settings failed");
                true
            });
        let voice_elsewhere = lock(&self.core)
            .voice_server
            .is_some_and(|id| id != server_id);
        fresh_voice(connect_muted || voice_elsewhere, self.own_voice())
    }

    /// The remembered own mute/deafen choice; neither if it cannot be read.
    pub(crate) fn own_voice(&self) -> OwnVoice {
        lock(&self.store).own_voice().unwrap_or_else(|e| {
            tracing::warn!(error = %e, "reading the remembered mute state failed");
            OwnVoice::default()
        })
    }

    /// Mute/deafen without a server (user panel, tray, shortcuts): the voice server, else the
    /// only connected server; with several read-only servers only the choice is remembered.
    fn change_own_voice(self: &Arc<Self>, change: impl FnOnce(&mut SelfVoice)) -> EngineResult<()> {
        let target = {
            let core = lock(&self.core);
            core.voice_server.or_else(|| {
                let mut connected = core
                    .slots
                    .iter()
                    .filter(|(_, slot)| slot.session.is_some())
                    .map(|(id, _)| *id);
                connected.next().filter(|_| connected.next().is_none())
            })
        };
        if let Some(server_id) = target {
            return self.change_self_voice(server_id, change);
        }
        self.remember_own_change(change)
    }

    fn change_voice_or_remember(
        self: &Arc<Self>,
        change: impl FnOnce(&mut SelfVoice),
    ) -> EngineResult<()> {
        let target = lock(&self.core).voice_server;
        match target {
            Some(server_id) => self.change_self_voice(server_id, change),
            None => self.remember_own_change(change),
        }
    }

    /// Applies `change` to the remembered choice only, without touching any connection.
    fn remember_own_change(&self, change: impl FnOnce(&mut SelfVoice)) -> EngineResult<()> {
        let mut voice = SelfVoice::read_only();
        voice.join(self.own_voice());
        change(&mut voice);
        if let Some(own) = voice.own() {
            lock(&self.store).save_own_voice(own).map_err(store_error)?;
        }
        Ok(())
    }

    fn change_self_voice(
        self: &Arc<Self>,
        server_id: ServerId,
        change: impl FnOnce(&mut SelfVoice),
    ) -> EngineResult<()> {
        let mut core = lock(&self.core);
        let slot = core
            .slots
            .get_mut(&server_id)
            .ok_or_else(EngineError::not_connected)?;
        let before = slot.self_voice;
        change(&mut slot.self_voice);
        let after = slot.self_voice;
        let leaves_read_only = before.own().is_none() && after.own().is_some();
        if leaves_read_only && let Some(session) = slot.session.as_mut() {
            session.rejoin_offer = None;
        }
        // The user's own choice while voice is on is remembered, never the forced read-only
        // state (QA.7). Leaving read-only by undeafening or unmuting is such a choice too:
        // otherwise the next Join would restore an older, possibly deafened, setting.
        if let Some(own) = after.own()
            && before.own() != Some(own)
            && let Err(e) = lock(&self.store).save_own_voice(own)
        {
            tracing::warn!(error = %e, "remembering the mute state failed");
        }
        if leaves_read_only {
            self.take_voice(&mut core, server_id);
            self.remember_voice_channel(&core);
        }
        if core.audio_server == Some(server_id) {
            self.voice.muted.store(after.mute, Ordering::Relaxed);
            self.voice.deaf.store(after.deaf, Ordering::Relaxed);
        }
        let Ok(session) = core.session(server_id) else {
            return Ok(());
        };
        let handle = &session.handle;
        let result = if before.deaf != after.deaf {
            // The server keeps self-mute when undeafening; unmute explicitly if needed.
            handle.set_self_deaf(after.deaf).and_then(|()| {
                if !after.deaf && !after.mute {
                    handle.set_self_mute(false)
                } else {
                    Ok(())
                }
            })
        } else if before.mute != after.mute {
            handle.set_self_mute(after.mute)
        } else {
            Ok(())
        };
        result.map_err(convert::command_error)
    }
}

/// Whether an explicit join turns voice on in a new way and so gets the join sound (QA.23):
/// moving to another channel, or leaving read-only in the current one. Re-joining the channel
/// one already talks in changes nothing audible.
fn joins_voice(moves: bool, voice: SelfVoice) -> bool {
    moves || voice.own().is_none()
}

/// The voice state a fresh connect without a link starts with (QA.22).
fn fresh_voice(connect_muted: bool, own: OwnVoice) -> SelfVoice {
    let mut voice = SelfVoice::read_only();
    if !connect_muted {
        voice.join(own);
    }
    voice
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Remote control never turns voice on: without a voice server only the remembered choice
    /// changes, and the state it reports follows that choice (FR-23.20, FR-23.22).
    #[tokio::test]
    async fn remote_mute_without_voice_only_remembers() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (engine, _rx) = Engine::new(
            dir.path(),
            crate::SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        assert_eq!(engine.own_mute_state(), OwnMuteState::default());
        engine.set_self_mute_in_voice(true).expect("mute");
        assert_eq!(
            engine.own_mute_state(),
            OwnMuteState {
                muted: true,
                deafened: false
            }
        );
        engine.set_self_deaf_in_voice(true).expect("deafen");
        engine.set_self_deaf_in_voice(false).expect("undeafen");
        assert_eq!(
            engine.own_mute_state(),
            OwnMuteState {
                muted: true,
                deafened: false
            },
            "undeafening restores the earlier mute"
        );
        engine.set_self_mute_in_voice(false).expect("unmute");
        assert_eq!(engine.own_mute_state(), OwnMuteState::default());
        assert_eq!(engine.voice_server(), None, "no voice was started");
    }

    /// Like the mute button, unmuting while deafened undeafens too (FR-1.22, FR-23.20).
    #[tokio::test]
    async fn remote_unmute_while_deafened_undeafens() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (engine, _rx) = Engine::new(
            dir.path(),
            crate::SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        engine.set_self_mute_in_voice(true).expect("mute");
        engine.set_self_deaf_in_voice(true).expect("deafen");
        engine.set_self_mute_in_voice(false).expect("unmute");
        assert_eq!(engine.own_mute_state(), OwnMuteState::default());
    }

    #[test]
    fn fresh_connect_is_read_only_unless_the_setting_is_off() {
        let own = OwnVoice {
            mute: true,
            deaf: false,
        };
        let on = fresh_voice(true, own);
        assert!(on.mute && on.deaf && on.own().is_none());
        let off = fresh_voice(false, own);
        assert_eq!(off.own(), Some(own), "last own choice, no read-only hint");
        assert!(off.mute && !off.deaf);
    }

    #[test]
    fn join_sound_only_when_voice_changes() {
        let read_only = SelfVoice::read_only();
        let mut talking = SelfVoice::read_only();
        talking.join(OwnVoice::default());
        assert!(joins_voice(true, read_only), "joining another channel");
        assert!(
            joins_voice(false, read_only),
            "leaving read-only by joining here"
        );
        assert!(
            joins_voice(true, talking),
            "moving to another channel with voice on"
        );
        assert!(
            !joins_voice(false, talking),
            "re-joining the channel one talks in"
        );
    }
}
