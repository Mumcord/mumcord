//! What the UI asks about other people: moving them, their local volume, mute and note,
//! friends and profiles.
//!
//! Lock order: `core` before `store`. Neither lock is held across an `.await`.

use std::time::{Duration, Instant};

use mumcord_store::ServerId;

use super::{
    Core, Engine, EngineError, EngineEvent, EngineResult, ErrorKind, Inner, ProfileView,
    SessionCtx, convert, lock, store_error,
};
use crate::people;

/// How long `person_profile` waits for requested avatar/comment blobs.
const PROFILE_WAIT: Duration = Duration::from_secs(3);

impl Engine {
    /// Mutes or unmutes the voice of people whose block changed (issue #140); their own
    /// "Mute for me" stays as it is.
    pub(crate) fn apply_block_mutes(
        &self,
        before: &[mumcord_store::BlockedUser],
        after: &[mumcord_store::BlockedUser],
    ) {
        self.plugin_blocks_changed();
        self.camera_blocks_changed();
        let mut core = lock(&self.inner.core);
        let Some(server_id) = core.audio_server else {
            return;
        };
        let Some((changed, users)) = core.session(server_id).ok().map(|s| {
            s.handle.with_state(|st| {
                let changed = crate::blocking::changed_sessions(before, after, st, server_id);
                let users: Vec<_> = changed
                    .iter()
                    .filter_map(|(session, _)| st.users.get(session).cloned())
                    .collect();
                (changed, users)
            })
        }) else {
            return;
        };
        let store = lock(&self.inner.store);
        let Core {
            slots, pipeline, ..
        } = &mut *core;
        let (Some(slot), Some(pipeline)) = (slots.get(&server_id), pipeline.as_mut()) else {
            return;
        };
        for ((session, blocked), user) in changed.into_iter().zip(&users) {
            let setting = slot.people.setting(&store, server_id, user);
            pipeline.apply_person(
                session,
                setting.volume,
                crate::blocking::voice_muted(setting.local_mute, blocked),
            );
        }
    }

    /// Moves a person to another channel (drag in the tree, "Move users here…", `/move`). The
    /// server enforces the move permission and answers with the person's `UserUpserted`, so the
    /// call also reports whether the move was confirmed (issue #378, FR-10.35).
    pub async fn person_move(
        &self,
        server_id: ServerId,
        session: u32,
        channel_id: u32,
    ) -> EngineResult<crate::ActionOutcome> {
        let ctx = self.session_ctx_for(server_id)?;
        let (channel_known, user_known) = ctx.handle.with_state(|s| {
            (
                s.channels.contains_key(&channel_id),
                s.users.contains_key(&session),
            )
        });
        if !channel_known {
            return Err(EngineError::new(ErrorKind::NotFound, "unknown channel"));
        }
        if !user_known {
            return Err(EngineError::new(ErrorKind::NotFound, "unknown person"));
        }
        let outcome = crate::admin::send_and_wait(
            &ctx,
            self.admin_state(),
            session,
            crate::admin::Pending::State(mumble_client_protocol::permissions::MOVE),
            || {
                ctx.handle
                    .move_user(session, channel_id)
                    .map_err(convert::command_error)
            },
        )
        .await;
        crate::admin::report(&ctx, "move", &outcome);
        outcome
    }

    pub fn person_set_volume(
        &self,
        server_id: ServerId,
        session: u32,
        volume: u16,
    ) -> EngineResult<()> {
        if volume > 200 {
            return Err(EngineError::invalid("volume must be 0–200"));
        }
        self.inner
            .change_person(server_id, session, |s| s.volume = volume)
    }

    /// Sets the volume of a person's screen share sound (0–200 %), remembered like their voice
    /// volume and independent of it (issue #333).
    pub fn person_set_share_volume(
        &self,
        server_id: ServerId,
        session: u32,
        volume: u16,
    ) -> EngineResult<()> {
        if volume > 200 {
            return Err(EngineError::invalid("volume must be 0–200"));
        }
        self.inner
            .change_person(server_id, session, |s| s.share_volume = volume)?;
        self.screen_share_apply_volume(server_id, session, volume);
        Ok(())
    }

    /// The share sound volume the user chose for a person; 100 % when unknown.
    pub(crate) fn person_share_volume(&self, server_id: ServerId, session: u32) -> u16 {
        let mut core = lock(&self.inner.core);
        let Ok(user) = Inner::person_in_session(&core, server_id, session) else {
            return mumcord_store::PersonSetting::default().share_volume;
        };
        let store = lock(&self.inner.store);
        core.slots.get_mut(&server_id).map_or_else(
            || mumcord_store::PersonSetting::default().share_volume,
            |slot| slot.people.setting(&store, server_id, &user).share_volume,
        )
    }

    pub fn person_set_local_mute(
        &self,
        server_id: ServerId,
        session: u32,
        muted: bool,
    ) -> EngineResult<()> {
        self.inner
            .change_person(server_id, session, |s| s.local_mute = muted)
    }

    /// Saves the private note about a person (FR-1.63); an empty note removes it.
    pub fn person_set_note(
        &self,
        server_id: ServerId,
        session: u32,
        note: &str,
    ) -> EngineResult<()> {
        let mut core = lock(&self.inner.core);
        let user = Inner::person_in_session(&core, server_id, session)?;
        let store = lock(&self.inner.store);
        let slot = core
            .slots
            .get_mut(&server_id)
            .ok_or_else(EngineError::not_connected)?;
        slot.people.save_note(&store, server_id, &user, note)
    }

    /// Friends with their online state, online first (FR-1.64).
    pub fn friends(&self) -> Vec<crate::friends::FriendView> {
        self.inner.events.friends().views()
    }

    /// Adds a person on a connected server as a friend (FR-1.64); friends are known by
    /// certificate on every server. People without a certificate cannot be friends; neither
    /// can the user.
    pub fn friend_add(&self, server_id: ServerId, session: u32) -> EngineResult<()> {
        let friend = {
            let core = lock(&self.inner.core);
            let user = Inner::person_in_session(&core, server_id, session)?;
            let own = core.session(server_id)?.handle.with_state(|st| st.session);
            if own == Some(session) {
                return Err(EngineError::invalid("you cannot be your own friend"));
            }
            let cert_hash = user.cert_hash.ok_or_else(|| {
                EngineError::invalid("people without a certificate cannot be friends")
            })?;
            let now = crate::chat::now_millis();
            lock(&self.inner.store)
                .add_friend(&cert_hash, &user.name, now)
                .map_err(store_error)?;
            mumcord_store::Friend {
                cert_hash,
                name: user.name,
                added_at: now,
                last_seen_at: None,
            }
        };
        let friends = self.inner.events.friends().added(friend);
        self.inner.events.emit(EngineEvent::FriendsChanged(friends));
        Ok(())
    }

    /// Removes a friend by certificate hash; unknown hashes are a no-op (FR-1.64).
    pub fn friend_remove(&self, cert_hash: &str) -> EngineResult<()> {
        lock(&self.inner.store)
            .remove_friend(cert_hash)
            .map_err(store_error)?;
        let friends = self.inner.events.friends().removed(cert_hash);
        self.inner.events.emit(EngineEvent::FriendsChanged(friends));
        Ok(())
    }

    /// Avatar and comment of a person, fetched from the server if only announced by hash.
    pub async fn person_profile(
        &self,
        server_id: ServerId,
        session: u32,
    ) -> EngineResult<ProfileView> {
        let ctx = self.session_ctx_for(server_id)?;
        let user = |ctx: &SessionCtx| {
            ctx.handle
                .with_state(|s| s.users.get(&session).cloned())
                .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown person"))
        };
        let mut current = user(&ctx)?;
        let (texture, comment) = people::missing_blobs(&current);
        if texture || comment {
            let pick = |want: bool| if want { vec![session] } else { Vec::new() };
            ctx.handle
                .request_blobs(&pick(texture), &pick(comment), &[])
                .map_err(convert::command_error)?;
            let deadline = Instant::now() + PROFILE_WAIT;
            while people::missing_blobs(&current) != (false, false) && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(100)).await;
                current = user(&ctx)?;
            }
        }
        let mut profile = people::profile(&current);
        {
            let core = lock(&self.inner.core);
            if let Some(slot) = core.slots.get(&server_id) {
                profile.note = slot
                    .people
                    .note(&lock(&self.inner.store), server_id, &current);
            }
        }
        // The own profile is edited from here; the status lines are not part of it.
        if ctx.handle.with_state(|s| s.session) == Some(session) {
            profile.comment = profile
                .comment
                .map(|c| crate::now_playing::comment::strip(&c).to_owned())
                .filter(|c| !c.is_empty());
        }
        Ok(profile)
    }
}

impl Inner {
    fn change_person(
        &self,
        server_id: ServerId,
        session: u32,
        change: impl FnOnce(&mut mumcord_store::PersonSetting),
    ) -> EngineResult<()> {
        let mut core = lock(&self.core);
        let user = Self::person_in_session(&core, server_id, session)?;
        let blocked = core
            .session(server_id)
            .is_ok_and(|s| self.user_blocked(&self.ctx(s), &user));
        let setting = {
            let store = lock(&self.store);
            let slot = core
                .slots
                .get_mut(&server_id)
                .ok_or_else(EngineError::not_connected)?;
            let mut setting = slot.people.setting(&store, server_id, &user);
            change(&mut setting);
            slot.people.save(&store, server_id, &user, setting)?;
            setting
        };
        if core.audio_server == Some(server_id)
            && let Some(pipeline) = core.pipeline.as_mut()
        {
            pipeline.apply_person(
                session,
                setting.volume,
                crate::blocking::voice_muted(setting.local_mute, blocked),
            );
        }
        drop(core);
        self.events
            .for_server(server_id)
            .emit(EngineEvent::UserUpserted(
                self.user_view_of(server_id, &user, setting),
            ));
        Ok(())
    }

    /// The person with this session on the server.
    fn person_in_session(
        core: &Core,
        server_id: ServerId,
        session: u32,
    ) -> EngineResult<mumble_client_protocol::User> {
        core.session(server_id)?
            .handle
            .with_state(|st| st.users.get(&session).cloned())
            .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown person"))
    }
}
