//! Applies the events of a synced connection to the engine state and tells the UI.
//!
//! Lock order: `core` before `store`. Neither lock is held across an `.await`.

use mumble_client_protocol::{Event, VoiceTransport};
use mumcord_store::ServerId;

use super::convert::{channel_path, channel_view, join_path, user_view};
use super::{EngineEvent, Inner, SessionCtx, UserView, batch, convert, extension, lock};
use crate::people;

impl Inner {
    pub(super) fn on_event(
        &self,
        ctx: &SessionCtx,
        transport: Option<&VoiceTransport>,
        event: Event,
    ) {
        let server_id = ctx.server_id;
        match &event {
            Event::ChannelUpdated(channel) => {
                let (view, unknown) = ctx.handle.with_state(|s| {
                    (
                        channel_view(s, channel),
                        !s.permissions.contains_key(&channel.id),
                    )
                });
                ctx.events.emit(EngineEvent::ChannelUpserted(view));
                #[cfg(feature = "mumble-plugins")]
                ctx.events.mumble().channel_updated(server_id, channel);
                crate::channel_admin::on_channel(&self.channel_admin, server_id, channel);
                // A channel created after the sync has no known rights yet. Asking also makes the
                // server include it when it later flushes the rights (#248).
                if unknown {
                    let _ = ctx.handle.query_permissions(channel.id);
                }
            }
            Event::ChannelRemoved(channel) => {
                crate::channel_admin::on_removed(&self.channel_admin, ctx.server_id, channel.id);
                ctx.events.emit(EngineEvent::ChannelRemoved(channel.id));
                crate::follow::on_listeners_changed(&self.listened, ctx);
                #[cfg(feature = "mumble-plugins")]
                ctx.events.mumble().channel_removed(server_id, channel.id);
            }
            Event::UserUpdated(change) => {
                let user = &change.user;
                let blocked = change.joined && self.user_blocked(ctx, user);
                let mut core = lock(&self.core);
                let audio = core.audio_server == Some(server_id);
                let setting = core
                    .slots
                    .get(&server_id)
                    .map(|slot| slot.people.setting(&lock(&self.store), server_id, user));
                if change.joined
                    && audio
                    && let Some(setting) = setting.filter(|s| blocked || !people::is_default(*s))
                    && let Some(pipeline) = core.pipeline.as_mut()
                {
                    pipeline.apply_person(
                        user.session,
                        setting.volume,
                        crate::blocking::voice_muted(setting.local_mute, blocked),
                    );
                }
                drop(core);
                let own = ctx.handle.with_state(|s| s.session) == Some(user.session);
                if change.joined {
                    crate::now_playing::on_user_joined(&self.now_playing, ctx, user.session);
                    crate::now_gaming::on_user_joined(&self.now_gaming, ctx, user.session);
                    crate::mumcord::on_user_joined(&self.mumcord, ctx, user.session);
                }
                crate::history_sync::on_user(&self.history_sync, ctx, user);
                if change.joined || change.moved_from.is_some() {
                    crate::watch_party::on_user_moved(
                        &self.watch_parties,
                        &self.mumcord,
                        ctx,
                        user.session,
                    );
                    crate::screen_share::on_user_moved(
                        &self.screen_shares,
                        &self.mumcord,
                        ctx,
                        user.session,
                    );
                    crate::camera::session::on_user_moved(
                        &self.cameras,
                        &self.mumcord,
                        ctx,
                        user.session,
                    );
                }
                if change.moved_from.is_some() {
                    self.direct.moved(ctx, user.session, own);
                    #[cfg(feature = "positional")]
                    if audio {
                        self.positional.on_user_moved(user.session, own);
                    }
                }
                if own {
                    crate::follow::on_listeners_changed(&self.listened, ctx);
                }
                if own
                    && change.moved_from.is_some()
                    && let Some(actor) = change.actor.filter(|a| *a != user.session)
                {
                    ctx.events.emit(EngineEvent::MovedByOther {
                        actor,
                        channel_id: user.channel_id,
                    });
                }
                if own && change.moved_from.is_some() {
                    self.remember_channel(ctx, user.channel_id);
                    self.on_own_channel(ctx, user.channel_id);
                    self.sync_channel_audio(&mut lock(&self.core));
                }
                if let Some(setting) = setting {
                    ctx.events.emit(EngineEvent::UserUpserted(
                        self.user_view_of(server_id, user, setting),
                    ));
                }
                #[cfg(feature = "mumble-plugins")]
                ctx.events.mumble().user_updated(server_id, change);
                // The echo of a person's state confirms an open admin action on them (issue #378).
                crate::admin::on_state(&self.admin, server_id, user.session, change.echoed_rights);
                if change.joined {
                    self.files
                        .on_user_joined(server_id, user.cert_hash.as_deref());
                }
                crate::plugins::on_users_changed(ctx.events.plugins(), ctx, &self.blocked);
            }
            Event::UserRemoved {
                user,
                actor,
                reason,
                ban,
            } => {
                let mut core = lock(&self.core);
                if let Some(slot) = core.slots.get_mut(&server_id) {
                    slot.people.forget(user.session);
                }
                if core.audio_server == Some(server_id)
                    && let Some(pipeline) = core.pipeline.as_mut()
                {
                    pipeline.forget(user.session);
                }
                #[cfg(feature = "positional")]
                let audio = core.audio_server == Some(server_id);
                drop(core);
                crate::now_playing::on_user_removed(&self.now_playing, server_id, user.session);
                crate::now_gaming::on_user_removed(&self.now_gaming, server_id, user.session);
                if crate::mumcord::on_user_removed(&self.mumcord, server_id, user.session) {
                    // Plugins drop the person's bot info, so a reused session is not a bot.
                    crate::plugins::on_peer_known(
                        ctx.events.plugins(),
                        &self.mumcord,
                        server_id,
                        user.session,
                    );
                }
                crate::pm_rules::on_user_removed(ctx, &self.pm_requests, user.session);
                self.message_changes
                    .on_user_removed(server_id, user.session);
                self.reactions.on_user_removed(server_id, user.session);
                crate::history_sync::on_user_removed(&self.history_sync, server_id, user.session);
                crate::watch_party::on_user_removed(&self.watch_parties, ctx, user.session);
                crate::screen_share::on_user_removed(
                    &self.screen_shares,
                    &self.mumcord,
                    ctx,
                    user.session,
                );
                crate::camera::session::on_user_removed(
                    &self.cameras,
                    &self.camera_signals,
                    ctx,
                    user.session,
                );
                self.full_images.forget(server_id, user.session);
                self.files.on_user_removed(server_id, user.session);
                self.direct.forget(server_id, user.session);
                self.relays.on_user_removed(ctx, user.session);
                #[cfg(feature = "positional")]
                if audio {
                    self.positional.on_user_removed(user.session);
                }
                crate::stats::on_user_removed(&self.user_stats, server_id, user.session);
                crate::admin::on_removed(&self.admin, server_id, user.session);
                crate::whisper::on_user_removed(
                    &self.active_whisper,
                    &self.controls,
                    ctx,
                    user.session,
                );
                crate::plugins::on_users_changed(ctx.events.plugins(), ctx, &self.blocked);
                #[cfg(feature = "mumble-plugins")]
                ctx.events.mumble().user_removed(server_id, user);
                ctx.events.emit(EngineEvent::UserRemoved {
                    session: user.session,
                    actor: *actor,
                    reason: reason.clone(),
                    ban: *ban,
                });
            }
            Event::PermissionDenied(denied) => {
                // A refusal answers the open kick or ban dialog (issue #253, FR-10.59).
                crate::admin::on_denied(&self.admin, ctx.server_id, denied);
                let kick_or_ban = denied.session.is_some()
                    && denied.permission.is_some_and(|bits| {
                        bits & (mumble_client_protocol::permissions::KICK
                            | mumble_client_protocol::permissions::BAN)
                            != 0
                    });
                // A refused read, rename or unregister of the registered accounts, and a refused
                // group read, are answered by that tab (issue #256).
                let registered =
                    crate::registered::on_denied(&self.registered, ctx.server_id, denied);
                // A ban-list query is refused with the Ban permission (issue #254).
                let ban_list = denied.session.is_none()
                    && denied.permission == Some(mumble_client_protocol::permissions::BAN);
                if ban_list {
                    crate::banlist::on_denied(
                        &self.ban_lists,
                        ctx.server_id,
                        convert::denial_error(denied),
                    );
                }
                let password = self.on_channel_denied(ctx, denied);
                // A refused rules read answers the Permissions tab (#252); otherwise a refused
                // create, edit, link or delete answers the channel dialog (#250).
                let own_session = ctx.handle.with_state(|state| state.session);
                let channel_change = crate::channel_acl::on_denied(
                    &self.channel_acls,
                    ctx.server_id,
                    own_session,
                    denied,
                ) || crate::channel_admin::on_denied(
                    &self.channel_admin,
                    ctx.server_id,
                    own_session,
                    denied,
                );
                ctx.events.emit(EngineEvent::ServerDenied {
                    error: convert::denial_error(denied),
                    channel_id: denied.channel_id,
                    kind: convert::denial_kind(denied),
                    permission: denied.permission.and_then(convert::right_of),
                    // Shown by the dialog that asked; the UI adds no second notice (#248).
                    handled: kick_or_ban || ban_list || password || channel_change || registered,
                });
            }
            // Collected by the session loop and emitted in batches (`emit_permissions`); history
            // sync needs each answer at once for its password check (issue #382).
            Event::PermissionsUpdated { channel_id, .. } => {
                if let Some(channel_id) = channel_id {
                    crate::history_sync::on_permissions(&self.history_sync, ctx, *channel_id);
                }
            }
            // The Permissions and Password tabs read the rules (Epic 4, #251, #252), and so does
            // the detail panel of the Registered users tab (issue #256).
            Event::Acl(acl) => {
                crate::channel_acl::on_acl(&self.channel_acls, ctx.server_id, acl);
                crate::registered::on_acl(&self.registered, ctx.server_id, acl);
            }
            Event::UsersQueried(users) => {
                crate::channel_acl::on_users(&self.channel_acls, ctx.server_id, users);
            }
            Event::CryptSetup(setup) => {
                if let Some(t) = transport {
                    t.on_crypt_setup(setup.clone());
                }
            }
            Event::UdpTunnel(packet) => {
                if let Some(t) = transport {
                    t.on_tunnel(packet.clone());
                }
            }
            // Nothing a blocked person sends reaches any feature (issue #140).
            Event::PluginData(data)
                if crate::blocking::sent_by_blocked(ctx, &self.blocked, data) =>
            {
                self.files.on_blocked_data(ctx, data);
                crate::plugins::on_blocked_data(ctx.events.plugins(), ctx, data);
            }
            Event::PluginData(data) => {
                crate::now_playing::on_plugin_data(&self.now_playing, ctx, data);
                crate::now_gaming::on_plugin_data(&self.now_gaming, ctx, data);
                if let Some(session) = crate::mumcord::on_plugin_data(&self.mumcord, ctx, data) {
                    self.republish_user(ctx, session);
                    {
                        let bot = crate::mumcord::is_bot(&self.mumcord, server_id, session);
                        let mut core = lock(&self.core);
                        if core.audio_server == Some(server_id)
                            && let Some(pipeline) = core.pipeline.as_mut()
                        {
                            pipeline.apply_bot(session, bot);
                        }
                    }
                    self.message_changes.on_peer_known(ctx, session);
                    self.reactions.on_peer_known(ctx, session);
                    crate::plugins::on_peer_known(
                        ctx.events.plugins(),
                        &self.mumcord,
                        server_id,
                        session,
                    );
                    crate::watch_party::on_peer_known(
                        &self.watch_parties,
                        &self.mumcord,
                        ctx,
                        session,
                    );
                    crate::screen_share::on_peer_known(
                        &self.screen_shares,
                        &self.mumcord,
                        ctx,
                        session,
                    );
                    crate::camera::session::on_peer_known(
                        &self.cameras,
                        &self.mumcord,
                        ctx,
                        session,
                    );
                }
                crate::watch_party::on_plugin_data(&self.watch_parties, ctx, data);
                crate::screen_share::on_plugin_data(&self.screen_shares, &self.mumcord, ctx, data);
                crate::camera::session::on_plugin_data(
                    &self.cameras,
                    &self.camera_signals,
                    ctx,
                    data,
                );
                crate::history_sync::on_plugin_data(
                    &self.history_sync,
                    &self.history_images,
                    &self.mumcord,
                    ctx,
                    data,
                );
                crate::pm_rules::on_plugin_data(ctx, &self.pm_requests, data);
                #[cfg(feature = "mumble-plugins")]
                ctx.events
                    .mumble()
                    .plugin_data(server_id, data.sender, &data.data_id, &data.data);
                self.message_changes
                    .on_plugin_data(ctx, &self.pm_requests, data);
                self.reactions.on_plugin_data(ctx, data);
                crate::full_image::on_plugin_data(
                    &self.full_images,
                    &self.previews,
                    &self.history_sync,
                    ctx,
                    data,
                );
                self.files.on_plugin_data(ctx, data);
                self.direct.on_plugin_data(ctx, data);
                self.relays.on_plugin_data(ctx, data, &self.inspector);
                crate::plugins::on_plugin_data(ctx.events.plugins(), ctx, data, &self.inspector);
            }
            Event::UserStats(stats) => {
                crate::stats::on_stats(&self.user_stats, ctx, stats);
                // The kick and ban dialogs read the address out of the same answer (issue #253).
                crate::admin::on_stats(&self.admin, ctx.server_id, stats);
            }
            // The Server administration window's Bans tab is the consumer (issue #254).
            Event::BanList(list) => crate::banlist::on_answer(&self.ban_lists, ctx.server_id, list),
            // Its Registered users tab is the consumer of the same kind of read (issue #256).
            Event::UserList(list) => {
                crate::registered::on_answer(&self.registered, ctx.server_id, list)
            }
            // Here rather than in the extension hooks: the private message rule needs to know
            // who runs Mumcord (issue #141).
            Event::TextMessage(message) => {
                let shown = crate::chat::on_text(
                    ctx,
                    message,
                    &self.mumcord,
                    &self.pm_requests,
                    &self.blocked,
                    &self.files,
                    &self.message_changes,
                );
                crate::plugins::on_text(
                    ctx.events.plugins(),
                    ctx,
                    &self.blocked,
                    message,
                    shown.as_deref(),
                );
            }
            Event::ContextAction(change) => crate::context_actions::on_change(
                &self.context_actions,
                ctx,
                change,
                tokio::time::Instant::now(),
            ),
            Event::ServerConfigUpdated(_) | Event::Disconnected(_) => {}
        }
        extension::on_event(ctx, &event);
    }

    /// Whether `user` on the server of `ctx` is blocked (issue #140).
    pub(super) fn user_blocked(
        &self,
        ctx: &SessionCtx,
        user: &mumble_client_protocol::User,
    ) -> bool {
        let blocks = lock(&self.blocked);
        ctx.handle
            .with_state(|s| crate::blocking::user_blocked(&blocks, s, ctx.server_id, user))
    }

    /// The person as the UI shows them, with the Mumcord features they announced there.
    pub(super) fn user_view_of(
        &self,
        server_id: ServerId,
        user: &mumble_client_protocol::User,
        setting: mumcord_store::PersonSetting,
    ) -> UserView {
        let peers = lock(&self.mumcord);
        let known = peers.get(&server_id);
        let features = known.and_then(|p| p.features(user.session));
        let bot = known.and_then(|p| p.bot(user.session));
        user_view(user, setting, features, bot)
    }

    /// Emits the person again, e.g. after they were recognised as a Mumcord user.
    fn republish_user(&self, ctx: &SessionCtx, session: u32) {
        let Some(user) = ctx.handle.with_state(|s| s.users.get(&session).cloned()) else {
            return;
        };
        let setting = {
            // Lock order (see module docs): taking `store` first deadlocks against `snapshot`.
            let core = lock(&self.core);
            let Some(slot) = core.slots.get(&ctx.server_id) else {
                return;
            };
            slot.people
                .setting(&lock(&self.store), ctx.server_id, &user)
        };
        ctx.events.emit(EngineEvent::UserUpserted(self.user_view_of(
            ctx.server_id,
            &user,
            setting,
        )));
    }

    /// One `ChannelsUpserted` for a settled burst of permission answers (see `batch`).
    pub(super) fn emit_permissions(&self, ctx: &SessionCtx, channels: &batch::Channels) {
        let views = ctx.handle.with_state(|s| {
            s.channels
                .values()
                .filter(|c| channels.contains(c.id))
                .map(|c| channel_view(s, c))
                .collect::<Vec<_>>()
        });
        if !views.is_empty() {
            ctx.events.emit(EngineEvent::ChannelsUpserted(views));
        }
        crate::follow::on_permissions(&self.listened, ctx, |id| channels.contains(id));
    }

    /// Remembers the own channel for the next connection (FR-1.14).
    fn remember_channel(&self, ctx: &SessionCtx, channel_id: u32) {
        let Some(path) = ctx.handle.with_state(|s| channel_path(s, channel_id)) else {
            return;
        };
        if let Err(e) = lock(&self.store).set_last_channel(ctx.server_id, Some(&join_path(&path))) {
            tracing::warn!(error = %e, "saving the last channel failed");
        }
        self.remember_voice_channel(&lock(&self.core));
    }
}
