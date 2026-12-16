//! Following channels (FR-1.31): listen without joining, audio muted locally, persisted by
//! channel path. Restoring after a reconnect happens in the session's post-sync step.
//!
//! Listening to channels (spec 17) uses the same Mumble channel listener and additionally
//! plays the channel's voices. The two switches are independent: the server-side listener
//! exists while at least one of them is on (FR-17.2, [`release_listener`]).
//!
//! The server confirms or denies listen/profile requests only asynchronously, so commands
//! wait briefly for the own user's state to change or for a matching denial.

#[cfg(test)]
mod engine_tests;

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use mumble_client_protocol::{DenyKind, PermissionDenied, ServerState};
use mumcord_audio::mixer::volume_gain;
use mumcord_store as store;
use mumcord_store::ServerId;
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::TryRecvError;

use crate::chat::{forget_unread, now_millis};
use crate::session::convert::resolve_path;
use crate::session::convert::{
    channel_path, channel_view, command_error, denial_error, join_path, split_path,
};
use crate::session::{
    ConversationRef, Engine, EngineError, EngineEvent, EngineResult, ErrorKind,
    ListenedChannelView, SessionCtx, UnreadView, lock, store_error,
};

/// How long a command waits for the server's answer.
pub(crate) const CONFIRM_TIMEOUT: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(50);

static DENIALS: LazyLock<broadcast::Sender<(ServerId, PermissionDenied)>> =
    // Roomy: "Follow all" on a big server gets one listener-limit denial per refused channel.
    LazyLock::new(|| broadcast::channel(1024).0);

/// Hands a server denial to waiting commands (called from the session hook).
pub(crate) fn publish_denial(server_id: ServerId, denied: &PermissionDenied) {
    // No receiver just means no command is waiting.
    let _ = DENIALS.send((server_id, denied.clone()));
}

/// Subscribe before sending the request, so its denial cannot be missed.
pub(crate) fn subscribe_denials() -> broadcast::Receiver<(ServerId, PermissionDenied)> {
    DENIALS.subscribe()
}

/// What happens when the server neither confirms nor denies in time.
pub(crate) enum OnTimeout {
    Fail(&'static str),
    /// Success after waiting this long without a denial, for requests the server never
    /// confirms (text messages).
    Accept(Duration),
}

/// Waits until `accepted` holds for the server state, a `relevant` denial arrives, or the
/// timeout passes.
pub(crate) async fn confirm(
    ctx: &SessionCtx,
    mut denials: broadcast::Receiver<(ServerId, PermissionDenied)>,
    accepted: impl Fn(&ServerState) -> bool,
    relevant: impl Fn(&PermissionDenied) -> bool,
    on_timeout: OnTimeout,
) -> EngineResult<()> {
    let wait = match on_timeout {
        OnTimeout::Fail(_) => CONFIRM_TIMEOUT,
        OnTimeout::Accept(grace) => grace,
    };
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        loop {
            match denials.try_recv() {
                Ok((server, denied)) if server == ctx.server_id && relevant(&denied) => {
                    return Err(denial_error(&denied));
                }
                Ok(_) | Err(TryRecvError::Lagged(_)) => {}
                Err(TryRecvError::Empty | TryRecvError::Closed) => break,
            }
        }
        if !ctx.handle.is_connected() {
            return Err(EngineError::not_connected());
        }
        if ctx.handle.with_state(&accepted) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return match on_timeout {
                OnTimeout::Fail(what) => Err(EngineError::internal(format!(
                    "the server did not confirm {what}"
                ))),
                OnTimeout::Accept(_) => Ok(()),
            };
        }
        tokio::time::sleep(POLL).await;
    }
}

fn is_listen_denial(denied: &PermissionDenied, channel_id: u32) -> bool {
    match denied.kind {
        DenyKind::ChannelListenerLimit | DenyKind::UserListenerLimit => true,
        DenyKind::Permission => denied.channel_id.is_none_or(|c| c == channel_id),
        _ => false,
    }
}

fn listening(state: &ServerState, channel_id: u32) -> bool {
    state
        .own_user()
        .is_some_and(|u| u.listening.contains(&channel_id))
}

/// The channel the server may list the user as a listener of, after the usual checks.
/// Errors: `ServerTooOld` (< 1.4), `NotFound`, `PermissionDenied`.
fn listenable_path(ctx: &SessionCtx, channel_id: u32, feature: &str) -> EngineResult<String> {
    let (supported, channel) = ctx.handle.with_state(|s| {
        (
            s.server.supports_listening(),
            s.channels.get(&channel_id).map(|c| channel_view(s, c)),
        )
    });
    if !supported {
        return Err(EngineError::new(
            ErrorKind::ServerTooOld,
            format!("{feature} needs server 1.4 or newer"),
        ));
    }
    let channel =
        channel.ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown channel"))?;
    if !channel.permissions.listen {
        return Err(EngineError::new(
            ErrorKind::PermissionDenied,
            "no permission to listen to this channel",
        ));
    }
    ctx.channel_path(channel_id)
        .map(|path| join_path(&path))
        .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown channel"))
}

/// Registers the user as a listener of the channel unless Follow or Listen did so already,
/// and waits for the server's answer. Returns whether a listener was added.
async fn ensure_listener(
    ctx: &SessionCtx,
    channel_id: u32,
    what: &'static str,
) -> EngineResult<bool> {
    if ctx.handle.with_state(|s| listening(s, channel_id)) {
        return Ok(false);
    }
    let denials = subscribe_denials();
    ctx.handle.listen(&[channel_id]).map_err(command_error)?;
    confirm(
        ctx,
        denials,
        |s| listening(s, channel_id),
        |d| is_listen_denial(d, channel_id),
        OnTimeout::Fail(what),
    )
    .await?;
    Ok(true)
}

/// Removes the server-side listener of a channel once neither Follow nor Listen needs it
/// (FR-17.2). `still_wanted`: the other switch is on for the channel.
fn release_listener(ctx: &SessionCtx, channel_id: u32, still_wanted: bool) -> EngineResult<()> {
    let listens = ctx
        .handle
        .with_state(|s| s.server.supports_listening() && listening(s, channel_id));
    if listens && !still_wanted {
        ctx.handle.unlisten(&[channel_id]).map_err(command_error)?;
    }
    Ok(())
}

/// Marks the own listener of a channel on servers with listener volumes (1.5+): 0 while the
/// channel is only followed, neutral 1 while it is listened to (FR-17.22). Only this on/off
/// marker is sent, never the slider value; the level is applied in the mixer.
pub(crate) fn mark_listener(ctx: &SessionCtx, channel_id: u32, volume: f32) {
    if ctx
        .handle
        .with_state(|s| s.server.supports_listener_volume())
        && let Err(e) = ctx.handle.set_listener_volume(channel_id, volume)
    {
        tracing::warn!(error = %e, "setting the listener volume failed");
    }
}

/// The stored channels with Listen switched on.
fn stored_listened(ctx: &SessionCtx) -> Vec<store::ListenedChannel> {
    ctx.store()
        .listened_channels(ctx.server_id)
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "reading listened channels failed");
            Vec::new()
        })
}

/// The channels whose voices are played, per connected server: Listen is switched on and the
/// server confirmed the listener (FR-17.7). Channel id → stored path and settings. Kept in
/// memory because the session looks it up for incoming voice.
pub(crate) type Listened = Mutex<HashMap<ServerId, HashMap<u32, ListenedEntry>>>;

/// A channel heard through listening.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ListenedEntry {
    path: String,
    /// 0–150; the level of everyone heard from this channel (FR-17.18).
    volume_percent: u8,
    /// Drops while someone in the own channel talks (FR-17.24).
    lower: bool,
}

/// How listener audio of one speaker is played: a volume in percent and whether it drops
/// while the own channel talks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Heard {
    percent: u8,
    lower: bool,
}

/// The channels the user hears through listening on `server_id`, sorted by id.
pub(crate) fn listened_views(listened: &Listened, server_id: ServerId) -> Vec<ListenedChannelView> {
    let mut views: Vec<ListenedChannelView> = lock(listened)
        .get(&server_id)
        .into_iter()
        .flatten()
        .map(|(id, entry)| ListenedChannelView {
            channel_id: *id,
            volume_percent: entry.volume_percent,
            lower_while_talking: entry.lower,
        })
        .collect();
    views.sort_unstable_by_key(|view| view.channel_id);
    views
}

/// What [`refresh_listened`] found.
struct Refresh {
    changed: bool,
    /// Channels heard until now that the server no longer lists although Listen is still
    /// switched on: the permission or the channel is gone (FR-17.12). Id and stored path.
    lost: Vec<(u32, String)>,
}

/// Brings `listened` in line with the store and the own user's listeners on the server.
fn refresh_listened(listened: &Listened, ctx: &SessionCtx) -> Refresh {
    let wanted = stored_listened(ctx);
    let now: HashMap<u32, ListenedEntry> = ctx.handle.with_state(|s| {
        if !s.server.supports_listening() {
            return HashMap::new();
        }
        wanted
            .iter()
            .filter_map(|stored| {
                let id = resolve_path(s, &split_path(&stored.channel_path))?;
                let entry = ListenedEntry {
                    path: stored.channel_path.clone(),
                    volume_percent: stored.volume_percent,
                    lower: stored.lower_while_talking,
                };
                listening(s, id).then_some((id, entry))
            })
            .collect()
    });
    let before = lock(listened)
        .insert(ctx.server_id, now.clone())
        .unwrap_or_default();
    let changed = before != now;
    let lost = before
        .into_iter()
        .filter(|(id, entry)| {
            !now.contains_key(id) && wanted.iter().any(|w| w.channel_path == entry.path)
        })
        .map(|(id, entry)| (id, entry.path))
        .collect();
    Refresh { changed, lost }
}

/// Tells the UI which channels are heard through listening.
fn emit_listened(listened: &Listened, ctx: &SessionCtx) {
    ctx.events
        .emit(EngineEvent::ListenedChannelsChanged(listened_views(
            listened,
            ctx.server_id,
        )));
}

/// After every (re)sync: the listeners the server already confirmed. Nothing counts as lost
/// here, a new connection starts from scratch.
pub(crate) fn on_synced(listened: &Listened, ctx: &SessionCtx) {
    lock(listened).remove(&ctx.server_id);
    refresh_listened(listened, ctx);
    emit_listened(listened, ctx);
}

/// The own user's listeners or the channels changed: follows the server's view. A channel
/// that drops out although Listen is on has lost its permission or was deleted; its ear
/// turns off for good and the UI is told once (FR-17.12).
pub(crate) fn on_listeners_changed(listened: &Listened, ctx: &SessionCtx) {
    let refresh = refresh_listened(listened, ctx);
    if refresh.lost.is_empty() {
        if refresh.changed {
            emit_listened(listened, ctx);
        }
    } else {
        end_listening(listened, ctx, refresh.lost);
    }
}

/// The rights of some channels changed. Mumble servers keep a listener registered when its
/// Listen permission is taken away, so the ear of such a channel is turned off here
/// (FR-17.12): the listener is removed unless Follow still uses it, and the UI is told once.
pub(crate) fn on_permissions(listened: &Listened, ctx: &SessionCtx, changed: impl Fn(u32) -> bool) {
    let refused: Vec<(u32, String)> = {
        let all = lock(listened);
        let Some(channels) = all.get(&ctx.server_id) else {
            return;
        };
        ctx.handle.with_state(|s| {
            channels
                .iter()
                .filter(|(id, _)| changed(**id))
                .filter(|(id, _)| {
                    s.channels
                        .get(id)
                        .is_some_and(|c| !channel_view(s, c).permissions.listen)
                })
                .map(|(id, entry)| (*id, entry.path.clone()))
                .collect()
        })
    };
    if refused.is_empty() {
        return;
    }
    let followed = ctx.followed_channel_ids();
    for (channel_id, _) in &refused {
        if let Err(e) = release_listener(ctx, *channel_id, followed.contains(channel_id)) {
            tracing::warn!(error = %e.message, "removing the channel listener failed");
        }
    }
    end_listening(listened, ctx, refused);
}

/// Switches Listen off for channels that can no longer be heard and tells the UI (FR-17.12).
fn end_listening(listened: &Listened, ctx: &SessionCtx, channels: Vec<(u32, String)>) {
    for (channel_id, path) in channels {
        if let Err(e) = ctx
            .store()
            .set_channel_listening(ctx.server_id, &path, false)
        {
            tracing::warn!(error = %e, "saving the end of listening failed");
        }
        let channel_name = split_path(&path).pop().unwrap_or_default();
        ctx.events.emit(EngineEvent::ListenEnded {
            channel_id,
            channel_name,
        });
    }
    if refresh_listened(listened, ctx).changed {
        emit_listened(listened, ctx);
    }
}

/// Gain for voice of `session` that arrives only because the user is a channel listener:
/// the volume of the speaker's channel if it is listened to (FR-17.18), 0 if it is merely
/// followed (FR-17.3). A speaker heard through a channel link uses the listened channel
/// linked to theirs, the loudest of several; a shout into a listened channel from outside
/// plays like that channel's own voices (FR-17.34). The flag tells whether the voice drops
/// while the own channel talks (FR-17.24).
pub(crate) fn listen_gain(
    listened: &Listened,
    server_id: ServerId,
    state: &ServerState,
    session: u32,
) -> (f32, bool) {
    let all = lock(listened);
    let Some(channels) = all.get(&server_id).filter(|l| !l.is_empty()) else {
        return (0.0, false);
    };
    let heard = volume_of(
        state,
        session,
        |id| {
            channels.get(&id).map(|entry| Heard {
                percent: entry.volume_percent,
                lower: entry.lower,
            })
        },
        |id| listening(state, id),
    );
    // The curve of the per-person slider (FR-17.21).
    (volume_gain(f32::from(heard.percent) / 100.0), heard.lower)
}

/// How listener audio of `session` is played. `listened` gives a listened channel's
/// settings, `registered` tells whether the user is a listener of a channel at all
/// (followed or listened).
///
/// - The speaker's channel, or one linked to it, is listened to: that channel's settings, of
///   several the loudest one's.
/// - Otherwise, if one of them is followed: 0, the voice came through Follow (FR-17.3).
/// - Otherwise the speaker shouted into a channel the user is a listener of. The server
///   marks that like talk and does not say which channel, so it plays with the loudest
///   listened channel's settings.
fn volume_of(
    state: &ServerState,
    session: u32,
    listened: impl Fn(u32) -> Option<Heard>,
    registered: impl Fn(u32) -> bool,
) -> Heard {
    let Some(own) = state.users.get(&session).map(|u| u.channel_id) else {
        return Heard::default();
    };
    // Links pass voice on transitively, so walk everything reachable from the speaker.
    let mut reached = vec![own];
    let mut next = 0;
    let mut loudest: Option<Heard> = None;
    let mut followed = false;
    while let Some(&channel) = reached.get(next) {
        if let Some(heard) = listened(channel) {
            loudest = loudest.max(Some(heard));
        } else if registered(channel) {
            followed = true;
        }
        for linked in state
            .channels
            .get(&channel)
            .into_iter()
            .flat_map(|c| &c.links)
        {
            if !reached.contains(linked) {
                reached.push(*linked);
            }
        }
        next += 1;
    }
    match loudest {
        Some(heard) => heard,
        None if followed => Heard::default(),
        None => state
            .channels
            .keys()
            .filter_map(|id| listened(*id))
            .max()
            .unwrap_or_default(),
    }
}

/// After a connect: tells the UI once how many listened channels the server did not take
/// back (FR-17.16). The stored choices stay and are tried again on the next connect.
pub(crate) async fn report_restore(ctx: SessionCtx) {
    let wanted = stored_listened(&ctx);
    if wanted.is_empty() {
        return;
    }
    let missing = |s: &ServerState| {
        wanted
            .iter()
            .filter_map(|l| resolve_path(s, &split_path(&l.channel_path)))
            .filter(|id| !listening(s, *id))
            .count()
    };
    let deadline = tokio::time::Instant::now() + CONFIRM_TIMEOUT;
    let mut refused = ctx.handle.with_state(|s| missing(s));
    while refused > 0 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(POLL).await;
        if !ctx.handle.is_connected() {
            return;
        }
        refused = ctx.handle.with_state(|s| missing(s));
    }
    // A server that remembers listener volumes may still hold Follow's silent marker.
    let heard: Vec<u32> = ctx.handle.with_state(|s| {
        wanted
            .iter()
            .filter_map(|l| resolve_path(s, &split_path(&l.channel_path)))
            .filter(|id| listening(s, *id))
            .collect()
    });
    for channel_id in heard {
        mark_listener(&ctx, channel_id, 1.0);
    }
    if refused > 0 {
        ctx.events.emit(EngineEvent::ListenRestoreFailed {
            count: count(refused),
        });
    }
}

/// Outcome of [`Engine::channel_follow_all`]. Channels that were already followed are not
/// counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FollowAllSummary {
    /// Channels newly followed.
    pub followed: u32,
    /// Skipped because the server's listener limit was reached.
    pub limit_reached: u32,
    /// Skipped because the user may not listen to or enter them.
    pub not_allowed: u32,
    /// Skipped because the server neither confirmed nor refused in time.
    pub no_answer: u32,
}

/// What the server answered to one batched listen request.
#[derive(Debug, Default)]
struct BatchAnswers {
    /// Channels refused with a per-channel permission denial.
    denied: HashSet<u32>,
    /// Permission denials without a channel id.
    unattributed: u32,
    /// Listener-limit denials; the server names no channel in these.
    limit: u32,
}

impl BatchAnswers {
    fn record(&mut self, denied: &PermissionDenied, requested: &[u32]) {
        match (denied.kind, denied.channel_id) {
            (DenyKind::ChannelListenerLimit | DenyKind::UserListenerLimit, _) => self.limit += 1,
            (DenyKind::Permission, Some(c)) if requested.contains(&c) => {
                self.denied.insert(c);
            }
            (DenyKind::Permission, None) => self.unattributed += 1,
            _ => {}
        }
    }

    /// Every requested channel is accounted for (listening or refused).
    fn settled(&self, requested: usize, listening: usize) -> bool {
        listening + self.denied.len() + (self.limit + self.unattributed) as usize >= requested
    }

    /// Splits the requested channels into followed and skipped. Limit denials carry no channel
    /// id, so any refused channel without its own denial counts as limit reached once the
    /// server reported the limit.
    fn tally(&self, requested: &[u32], listening: impl Fn(u32) -> bool) -> FollowAllSummary {
        let mut summary = FollowAllSummary::default();
        for &channel in requested {
            if listening(channel) {
                summary.followed += 1;
            } else if self.denied.contains(&channel) {
                summary.not_allowed += 1;
            } else if self.limit > 0 {
                summary.limit_reached += 1;
            } else if self.unattributed > 0 {
                summary.not_allowed += 1;
            } else {
                summary.no_answer += 1;
            }
        }
        summary
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl Engine {
    /// Starts following a channel. Errors: `ServerTooOld` (< 1.4), `PermissionDenied`,
    /// `ListenerLimitReached`.
    pub async fn channel_follow(&self, server_id: ServerId, channel_id: u32) -> EngineResult<()> {
        let ctx = self.session_ctx_for(server_id)?;
        let path = listenable_path(&ctx, channel_id, "following channels")?;
        let volume = ctx
            .handle
            .with_state(|s| s.server.supports_listener_volume());
        // The mixer drops listener audio anyway; 1.5+ servers also keep it silent.
        if ensure_listener(&ctx, channel_id, "following the channel").await?
            && volume
            && let Err(e) = ctx.handle.set_listener_volume(channel_id, 0.0)
        {
            tracing::warn!(error = %e, "setting the listener volume failed");
        }
        ctx.store()
            .follow_channel(ctx.server_id, &path, now_millis())
            .map_err(store_error)?;
        ctx.events.emit(EngineEvent::FollowedChannelsChanged(
            ctx.followed_channel_ids(),
        ));
        Ok(())
    }

    /// Stops following a channel.
    pub fn channel_unfollow(&self, server_id: ServerId, channel_id: u32) -> EngineResult<()> {
        let ctx = self.session_ctx_for(server_id)?;
        let path = ctx
            .channel_path(channel_id)
            .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown channel"))?;
        let path = join_path(&path);
        // Listen keeps the server-side listener when Follow goes (FR-17.2).
        let listened = stored_listened(&ctx).iter().any(|l| l.channel_path == path);
        release_listener(&ctx, channel_id, listened)?;
        ctx.store()
            .unfollow_channel(ctx.server_id, &path)
            .map_err(store_error)?;
        ctx.events.emit(EngineEvent::FollowedChannelsChanged(
            ctx.followed_channel_ids(),
        ));
        if forget_unread(ctx.server_id, &path) {
            ctx.events.emit(EngineEvent::UnreadChanged(UnreadView {
                conversation: ConversationRef::Channel { channel_id },
                count: 0,
            }));
        }
        Ok(())
    }
}

impl Engine {
    /// Starts listening to a channel: its voices are played while the user stays in their own
    /// channel (FR-17.1). Returns once the server confirmed. Errors: `ServerTooOld` (< 1.4),
    /// `PermissionDenied`, `ListenerLimitReached`.
    pub async fn channel_listen(&self, server_id: ServerId, channel_id: u32) -> EngineResult<()> {
        let ctx = self.session_ctx_for(server_id)?;
        let path = listenable_path(&ctx, channel_id, "listening to channels")?;
        ensure_listener(&ctx, channel_id, "listening to the channel").await?;
        // Follow may have marked the listener silent on the server (FR-17.22).
        mark_listener(&ctx, channel_id, 1.0);
        ctx.store()
            .set_channel_listening(ctx.server_id, &path, true)
            .map_err(store_error)?;
        on_listeners_changed(self.listened_state(), &ctx);
        Ok(())
    }

    /// Stops listening to a channel. Following it, if switched on, goes on (FR-17.2).
    pub fn channel_unlisten(&self, server_id: ServerId, channel_id: u32) -> EngineResult<()> {
        let ctx = self.session_ctx_for(server_id)?;
        let path = ctx
            .channel_path(channel_id)
            .map(|path| join_path(&path))
            .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown channel"))?;
        let followed = ctx.followed_channel_ids().contains(&channel_id);
        release_listener(&ctx, channel_id, followed)?;
        if followed {
            // Back to followed only: silent on the server as well (FR-17.22).
            mark_listener(&ctx, channel_id, 0.0);
        }
        ctx.store()
            .set_channel_listening(ctx.server_id, &path, false)
            .map_err(store_error)?;
        on_listeners_changed(self.listened_state(), &ctx);
        Ok(())
    }
}

impl Engine {
    /// Sets the volume of a listened channel in percent (0–150, FR-17.18); it applies from
    /// the next voice packet on. `save` remembers it for the channel; a drag passes `false`
    /// until it ends, so the store is written once.
    pub fn channel_set_listen_volume(
        &self,
        server_id: ServerId,
        channel_id: u32,
        percent: u8,
        save: bool,
    ) -> EngineResult<()> {
        if percent > store::MAX_LISTEN_VOLUME_PERCENT {
            return Err(EngineError::invalid("listening volume must be 0–150"));
        }
        let ctx = self.session_ctx_for(server_id)?;
        let path = ctx
            .channel_path(channel_id)
            .map(|path| join_path(&path))
            .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown channel"))?;
        if save {
            ctx.store()
                .set_listen_volume(ctx.server_id, &path, percent)
                .map_err(store_error)?;
        }
        let listened = self.listened_state();
        let changed = lock(listened)
            .get_mut(&server_id)
            .and_then(|channels| channels.get_mut(&channel_id))
            .is_some_and(|entry| std::mem::replace(&mut entry.volume_percent, percent) != percent);
        if changed {
            emit_listened(listened, &ctx);
        }
        Ok(())
    }
}

impl Engine {
    /// Switches "Lower while my channel talks" for a channel (FR-17.24); remembered like its
    /// volume, also while the channel is not listened to.
    pub fn channel_set_listen_lowering(
        &self,
        server_id: ServerId,
        channel_id: u32,
        lower: bool,
    ) -> EngineResult<()> {
        let ctx = self.session_ctx_for(server_id)?;
        let path = ctx
            .channel_path(channel_id)
            .map(|path| join_path(&path))
            .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown channel"))?;
        ctx.store()
            .set_listen_lowering(ctx.server_id, &path, lower)
            .map_err(store_error)?;
        let listened = self.listened_state();
        let changed = lock(listened)
            .get_mut(&server_id)
            .and_then(|channels| channels.get_mut(&channel_id))
            .is_some_and(|entry| std::mem::replace(&mut entry.lower, lower) != lower);
        if changed {
            emit_listened(listened, &ctx);
        }
        Ok(())
    }

    /// Level of auto-lowered listened channels, 0.0–1.0 as a share of each channel's own
    /// volume (FR-17.24 to FR-17.26): below 1 while someone in the own channel talks. Decided
    /// by the same talking signal as the video ducking (FR-2.76); the playback thread fades
    /// to it, and it carries over to the next voice connection.
    pub fn listen_set_lowered_level(&self, level: f32) {
        self.voice_shared().listen_duck.set(level);
    }
}

impl Engine {
    /// Follows every channel the user may listen to and enter, except their own voice channel
    /// (QA.13, issue #382).
    /// One batched listen request; the server refuses what exceeds its listener limit.
    /// Errors: `ServerTooOld` (< 1.4).
    pub async fn channel_follow_all(&self, server_id: ServerId) -> EngineResult<FollowAllSummary> {
        let ctx = self.session_ctx_for(server_id)?;
        let followed = ctx.followed_channel_ids();
        let (supported, volume, candidates, not_allowed) = ctx.handle.with_state(|s| {
            let (candidates, not_allowed) = follow_all_candidates(s, &followed);
            (
                s.server.supports_listening(),
                s.server.supports_listener_volume(),
                candidates,
                not_allowed,
            )
        });
        if !supported {
            return Err(EngineError::new(
                ErrorKind::ServerTooOld,
                "following channels needs server 1.4 or newer",
            ));
        }
        let requested: Vec<u32> = ctx.handle.with_state(|s| {
            candidates
                .iter()
                .map(|(id, _)| *id)
                .filter(|id| !listening(s, *id))
                .collect()
        });
        let mut answers = BatchAnswers::default();
        if !requested.is_empty() {
            let mut denials = subscribe_denials();
            ctx.handle.listen(&requested).map_err(command_error)?;
            let listening_count =
                |s: &ServerState| requested.iter().filter(|id| listening(s, **id)).count();
            // The deadline moves with every answer, so big batches are not cut short.
            let mut progress = 0;
            let mut deadline = tokio::time::Instant::now() + CONFIRM_TIMEOUT;
            loop {
                loop {
                    match denials.try_recv() {
                        Ok((server, denied)) if server == ctx.server_id => {
                            answers.record(&denied, &requested);
                        }
                        Ok(_) | Err(TryRecvError::Lagged(_)) => {}
                        Err(TryRecvError::Empty | TryRecvError::Closed) => break,
                    }
                }
                if !ctx.handle.is_connected() {
                    return Err(EngineError::not_connected());
                }
                let granted = ctx.handle.with_state(listening_count);
                if answers.settled(requested.len(), granted) {
                    break;
                }
                let now = tokio::time::Instant::now();
                let answered = granted + answers.denied.len() + answers.limit as usize;
                if answered > progress {
                    progress = answered;
                    deadline = now + CONFIRM_TIMEOUT;
                } else if now >= deadline {
                    break;
                }
                tokio::time::sleep(POLL).await;
            }
        }
        let (granted, mut summary) = ctx.handle.with_state(|s| {
            let granted: Vec<u32> = requested
                .iter()
                .copied()
                .filter(|id| listening(s, *id))
                .collect();
            (granted, answers.tally(&requested, |id| listening(s, id)))
        });
        if volume {
            for &channel_id in &granted {
                // The mixer drops listener audio anyway; 1.5+ servers also keep it silent.
                if let Err(e) = ctx.handle.set_listener_volume(channel_id, 0.0) {
                    tracing::warn!(error = %e, "setting the listener volume failed");
                }
            }
        }
        // Channels already listened to (but not yet stored) count as followed too.
        let paths: Vec<String> = ctx.handle.with_state(|s| {
            candidates
                .iter()
                .filter(|(id, _)| listening(s, *id))
                .map(|(_, path)| path.clone())
                .collect()
        });
        summary.followed += count(paths.len()).saturating_sub(count(granted.len()));
        summary.not_allowed += not_allowed;
        if !paths.is_empty() {
            ctx.store()
                .follow_channels(ctx.server_id, &paths, now_millis())
                .map_err(store_error)?;
            ctx.events.emit(EngineEvent::FollowedChannelsChanged(
                ctx.followed_channel_ids(),
            ));
        }
        Ok(summary)
    }

    /// Stops following every channel of the connected server `server_id` (QA.13).
    pub fn channel_unfollow_all(&self, server_id: ServerId) -> EngineResult<()> {
        let ctx = self.session_ctx_for(server_id)?;
        let paths = ctx
            .store()
            .followed_channels(ctx.server_id)
            .map_err(store_error)?;
        let followed = ctx.followed_channel_ids();
        // Channels with Listen on keep their server-side listener (FR-17.2).
        let kept = stored_listened(&ctx);
        let released: Vec<u32> = ctx.handle.with_state(|s| {
            followed
                .iter()
                .copied()
                .filter(|id| listening(s, *id))
                .filter(|id| {
                    channel_path(s, *id).is_none_or(|path| {
                        let path = join_path(&path);
                        !kept.iter().any(|l| l.channel_path == path)
                    })
                })
                .collect()
        });
        if !released.is_empty() {
            ctx.handle.unlisten(&released).map_err(command_error)?;
        }
        ctx.store()
            .unfollow_all_channels(ctx.server_id)
            .map_err(store_error)?;
        ctx.events
            .emit(EngineEvent::FollowedChannelsChanged(Vec::new()));
        for stored in paths {
            if forget_unread(ctx.server_id, &stored.channel_path)
                && let Some(channel_id) =
                    ctx.resolve_channel_path(&split_path(&stored.channel_path))
            {
                ctx.events.emit(EngineEvent::UnreadChanged(UnreadView {
                    conversation: ConversationRef::Channel { channel_id },
                    count: 0,
                }));
            }
        }
        Ok(())
    }
}

/// The channels "Follow all" asks for, with their paths, and how many it skips as not allowed.
/// Channels the user may not enter are skipped too: "all" means the channels the user belongs
/// in, and a locked channel's history is never shared with followers (issue #382).
fn follow_all_candidates(s: &ServerState, followed: &[u32]) -> (Vec<(u32, String)>, u32) {
    let own = s.own_user().map(|u| u.channel_id);
    let mut candidates = Vec::new();
    let mut not_allowed = 0;
    for channel in s.channels.values() {
        if Some(channel.id) == own || followed.contains(&channel.id) {
            continue;
        }
        let permissions = channel_view(s, channel).permissions;
        if permissions.listen && permissions.enter {
            if let Some(path) = channel_path(s, channel.id) {
                candidates.push((channel.id, join_path(&path)));
            }
        } else {
            not_allowed += 1;
        }
    }
    (candidates, not_allowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn denial(kind: DenyKind, channel_id: Option<u32>) -> PermissionDenied {
        PermissionDenied {
            kind,
            permission: None,
            channel_id,
            session: None,
            reason: None,
            name: None,
        }
    }

    #[test]
    fn listen_denials_are_recognised_and_mapped() {
        let limit = denial(DenyKind::ChannelListenerLimit, None);
        assert!(is_listen_denial(&limit, 2));
        assert_eq!(denial_error(&limit).kind, ErrorKind::ListenerLimitReached);
        assert!(is_listen_denial(
            &denial(DenyKind::UserListenerLimit, None),
            2
        ));
        let perm = denial(DenyKind::Permission, Some(2));
        assert!(is_listen_denial(&perm, 2));
        assert_eq!(denial_error(&perm).kind, ErrorKind::PermissionDenied);
        assert!(!is_listen_denial(&denial(DenyKind::Permission, Some(3)), 2));
        assert!(!is_listen_denial(&denial(DenyKind::TextTooLong, None), 2));
    }

    #[test]
    fn follow_all_skips_channels_the_user_may_not_enter() {
        use mumble_client_protocol::{Channel, User};
        let mut s = ServerState {
            session: Some(5),
            ..ServerState::default()
        };
        let channel = |id, parent, name: &str, locked, can_enter| Channel {
            id,
            parent,
            name: name.into(),
            is_enter_restricted: locked,
            can_enter,
            ..Channel::default()
        };
        s.channels.insert(0, channel(0, None, "Root", false, None));
        s.channels
            .insert(1, channel(1, Some(0), "Open", false, None));
        s.channels
            .insert(2, channel(2, Some(0), "Locked", true, Some(false)));
        s.channels
            .insert(3, channel(3, Some(0), "Mine", true, Some(true)));
        s.users.insert(
            5,
            User {
                session: 5,
                channel_id: 0,
                ..User::default()
            },
        );
        let (candidates, not_allowed) = follow_all_candidates(&s, &[]);
        assert_eq!(
            candidates,
            vec![(1, "Open".to_owned()), (3, "Mine".to_owned())]
        );
        assert_eq!(not_allowed, 1);
    }

    #[test]
    fn listen_gain_follows_the_speakers_channel_and_its_links() {
        use mumble_client_protocol::{Channel, User};
        let mut s = ServerState::default();
        let channel = |id, links: &[u32]| Channel {
            id,
            parent: (id != 0).then_some(0),
            name: format!("c{id}"),
            links: links.iter().copied().collect(),
            ..Channel::default()
        };
        // 2 – 3 – 4 are linked in a chain; 5 stands alone.
        for (id, links) in [
            (0, &[][..]),
            (1, &[]),
            (2, &[3]),
            (3, &[2, 4]),
            (4, &[3]),
            (5, &[]),
        ] {
            s.channels.insert(id, channel(id, links));
        }
        // 16 sits in the root, outside every channel the user is a listener of.
        for (session, channel_id) in [(10, 1), (12, 2), (14, 4), (15, 5), (16, 0)] {
            s.users.insert(
                session,
                User {
                    session,
                    channel_id,
                    ..User::default()
                },
            );
        }
        let at = |percent| Heard {
            percent,
            lower: true,
        };
        let listened = |id| match id {
            1 => Some(at(100)),
            4 => Some(Heard {
                percent: 60,
                lower: false,
            }),
            _ => None,
        };
        // The user is a listener of 1 and 4 (listened) and of 5 (followed only).
        let registered = |id| matches!(id, 1 | 4 | 5);
        let heard = |session| volume_of(&s, session, listened, registered);
        let volume = |session| heard(session).percent;
        // The auto-lower choice comes from the same channel as the volume (FR-17.24).
        assert!(heard(10).lower);
        assert!(!heard(12).lower, "linked to 4, which is not lowered");
        assert_eq!(volume(10), 100, "in a listened channel");
        assert_eq!(volume(14), 60);
        assert_eq!(volume(12), 60, "linked through 3 to 4");
        assert_eq!(volume(15), 0, "followed only");
        assert_eq!(volume(99), 0, "unknown speaker");
        assert_eq!(
            volume_of(&s, 15, |_| None, registered),
            Heard::default(),
            "nothing listened"
        );
        // FR-17.34: a shout into a listened channel by someone outside every channel the
        // user is a listener of plays at the loudest listened channel's volume.
        assert_eq!(volume(16), 100, "shout from outside");
        let muted = |id| (id == 4).then_some(at(0));
        assert_eq!(volume_of(&s, 14, muted, registered).percent, 0, "muted");
        assert_eq!(
            volume_of(&s, 16, |_| None, registered),
            Heard::default(),
            "follow only"
        );
        // FR-17.34: several listened channels on the way, the loudest counts.
        let both = |id| match id {
            2 => Some(at(40)),
            4 => Some(at(120)),
            _ => None,
        };
        assert_eq!(volume_of(&s, 12, both, registered), at(120));
        assert_eq!(volume_of(&s, 14, both, registered), at(120));
    }

    #[test]
    fn follow_all_stops_at_the_listener_limit() {
        let requested = [1, 2, 3, 4, 5];
        let mut answers = BatchAnswers::default();
        answers.record(&denial(DenyKind::Permission, Some(2)), &requested);
        assert!(!answers.settled(requested.len(), 2));
        answers.record(&denial(DenyKind::UserListenerLimit, None), &requested);
        answers.record(&denial(DenyKind::ChannelListenerLimit, None), &requested);
        // Unrelated denials neither settle the batch nor count.
        answers.record(&denial(DenyKind::TextTooLong, None), &requested);
        answers.record(&denial(DenyKind::Permission, Some(9)), &requested);
        assert!(answers.settled(requested.len(), 2));
        let summary = answers.tally(&requested, |id| id == 1 || id == 3);
        assert_eq!(
            summary,
            FollowAllSummary {
                followed: 2,
                limit_reached: 2,
                not_allowed: 1,
                no_answer: 0,
            }
        );
    }

    #[test]
    fn follow_all_without_answers_reports_no_answer() {
        let answers = BatchAnswers::default();
        assert!(answers.settled(0, 0));
        assert!(!answers.settled(2, 1));
        let summary = answers.tally(&[1, 2], |id| id == 1);
        assert_eq!(summary.followed, 1);
        assert_eq!(summary.no_answer, 1);
    }
}
