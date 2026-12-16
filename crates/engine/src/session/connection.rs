//! One synced connection of a slot: the event pump with its voice transport and bitrate
//! control, what happens right after the sync and how the connection ends.
//!
//! Lock order: `core` before `store`. Neither lock is held across an `.await`.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use mumble_client_protocol::{
    Connection, DisconnectReason, Event, Handle, Transport, VoiceEvent, VoiceTransport,
};
use mumcord_audio::bitrate::{
    BitrateController, LinkStats as BitrateStats, Transport as BitrateTransport,
};
use mumcord_audio::mixer::PacketSender;
use mumcord_store::ServerId;
use tokio::sync::mpsc;

use super::convert::{resolve_path, split_path};
use super::machine::{ReconnectNow, SelfVoice};
use super::{
    EngineError, EngineEvent, ErrorKind, Inner, PumpCmd, Session, SessionCtx, VoiceTransportKind,
    batch, description, extension, lock,
};
use crate::voice;

/// How often link statistics feed the bitrate controller (FR-1.24).
const BITRATE_INTERVAL: Duration = Duration::from_secs(1);

/// How a synced connection came about.
pub(super) enum Arrival {
    /// The user connected (server click, app start, link with an optional channel path).
    Fresh(Option<Vec<String>>),
    /// First fresh connect to the server since app start, which quit while joined to this
    /// channel path for voice: offer to rejoin it (QA.9).
    FreshWithRejoin(String),
    /// Automatic reconnect after the connection was lost.
    Reconnect,
}

/// How an established connection ended.
pub(super) enum Ended {
    Lost,
    Final(Option<EngineError>),
    /// Superseded by a newer connect/disconnect.
    Stale,
}

impl Inner {
    /// The Mumcord features start afresh on `ctx`'s (re)synced session.
    fn features_synced(&self, ctx: &SessionCtx) {
        crate::now_playing::on_synced(&self.now_playing, ctx.server_id);
        crate::now_gaming::on_synced(&self.now_gaming, ctx.server_id);
        crate::mumcord::on_synced(&self.mumcord, ctx);
        crate::plugins::on_synced(ctx.events.plugins(), ctx, &self.blocked);
        crate::history_sync::on_synced(&self.history_sync, &self.history_images, ctx, &self.rt);
        self.message_changes.on_synced(ctx, &self.rt);
        self.reactions.on_synced(ctx, &self.rt);
        self.files.on_connection_reset(ctx.server_id);
        self.full_images.reset(ctx.server_id);
        self.direct.reset(ctx.server_id);
        if self.relays.reset(ctx.server_id) {
            ctx.events
                .emit(EngineEvent::RelayChanged(crate::peer::RelayInfo::default()));
        }
        if crate::watch_party::reset(&self.watch_parties, ctx.server_id) {
            ctx.events.emit(EngineEvent::WatchPartyChanged(None));
        }
        if crate::screen_share::reset(&self.screen_shares, ctx.server_id) {
            ctx.events
                .emit(EngineEvent::ScreenSharesChanged(Vec::new()));
        }
        self.cameras_reset(ctx.server_id);
    }

    /// The connection to `server_id` ended or started afresh: the own camera turns off and
    /// releases the device, and the room of the others' cameras empties. Runs as soon as a
    /// connection ends (kick, ban, loss), not only once a reconnect syncs (FR-8.21, #1124).
    pub(super) fn cameras_reset(&self, server_id: ServerId) {
        let events = self.events.for_server(server_id);
        if let Some(room) = crate::camera::recv::on_connection_reset(&self.cameras, server_id) {
            events.emit(EngineEvent::CameraRoomChanged(room));
        }
        if crate::camera::session::on_connection_reset(
            &self.cameras,
            &self.camera_signals,
            server_id,
        ) {
            events.emit(EngineEvent::CameraChanged(crate::camera::CameraView::off(
                server_id,
            )));
        }
    }

    /// Runs a synced connection until it ends.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_connection(
        self: &Arc<Self>,
        generation: u64,
        server_id: ServerId,
        wake: &ReconnectNow,
        connection: Connection,
        host: &str,
        port: u16,
        arrival: Arrival,
    ) -> Ended {
        let Connection {
            handle,
            mut events,
            server_cert,
        } = connection;
        #[cfg(feature = "mumble-plugins")]
        let server_hash = server_cert.as_ref().map(|cert| cert.sha1_hex.clone());
        let (transport, mut voice_rx) = match start_voice(&handle, host, port).await {
            Some((transport, rx)) => (Some(Arc::new(transport)), Some(rx)),
            None => (None, None),
        };
        let (pump_tx, mut pump_rx) = mpsc::unbounded_channel();
        let default_channel_id = handle.with_state(|s| s.own_user().map(|u| u.channel_id));
        let link_join = matches!(arrival, Arrival::Fresh(Some(_)));
        let (followed, rejoin_offer, voice) = self.post_sync(server_id, &handle, arrival);

        let registered = self.transition(server_id, generation, |core| {
            if let Some(slot) = core.slots.get_mut(&server_id) {
                slot.people.clear();
                if let Some(voice) = voice {
                    slot.self_voice = voice;
                }
                slot.telemetry.connected(Instant::now());
                slot.session = Some(Session {
                    server_id,
                    handle: handle.clone(),
                    transport: transport.clone(),
                    pump: pump_tx,
                    rejoin_offer,
                    default_channel_id,
                    description_requests: description::DescriptionRequests::default(),
                    tls: server_cert,
                });
                slot.machine.synced();
            }
            if core
                .slots
                .get(&server_id)
                .is_some_and(|slot| slot.self_voice.own().is_some())
            {
                self.take_voice(core, server_id);
            }
            self.rebind_audio(core);
            self.remember_voice_channel(core);
            core.audio_server == Some(server_id)
        });
        let Some(audio) = registered else {
            handle.disconnect();
            return Ended::Stale;
        };
        tracing::info!(server_id, "connected");
        let ctx = SessionCtx {
            server_id,
            handle: handle.clone(),
            store: self.store.clone(),
            events: self.events.for_server(server_id),
        };
        ctx.events
            .emit(EngineEvent::FollowedChannelsChanged(followed));
        crate::follow::on_synced(&self.listened, &ctx);
        self.rt.spawn(crate::follow::report_restore(ctx.clone()));
        self.features_synced(&ctx);
        if audio {
            // A reconnect of the pipeline's server: fresh counters and game context.
            self.voice.reset_link();
            #[cfg(feature = "positional")]
            self.positional.on_synced();
        }
        let snapshot = self.snapshot(&lock(&self.core), server_id);
        if let Some(mut snapshot) = snapshot {
            extension::on_synced(&ctx, &mut snapshot);
            #[cfg(feature = "mumble-plugins")]
            self.events.mumble().connected(
                server_id,
                Arc::new(handle.clone()),
                server_hash,
                snapshot
                    .users
                    .iter()
                    .filter(|user| user.local_mute)
                    .map(|user| user.session)
                    .collect(),
            );
            ctx.events
                .emit(EngineEvent::ServerSynced(Box::new(snapshot)));
        }
        self.sync_channel_audio(&mut lock(&self.core));
        // A link naming a channel is an explicit join (QA.23); after `ServerSynced`, which
        // resets the sound hub's view of the own state.
        if link_join
            && let Some(voice) = lock(&self.core)
                .slots
                .get(&server_id)
                .map(|slot| slot.self_voice)
        {
            self.events
                .sounds()
                .voice_join(None, voice.mute, voice.deaf);
        }
        // On every sync, reconnects included: the server forgets the avatar of an
        // unregistered user whenever the connection ends (QA.10). In the background:
        // encoding and the server's confirmation must not hold up the event pump.
        self.rt.spawn(crate::profile::restore_avatar(
            ctx.clone(),
            self.data_dir.join(crate::profile::DEFAULT_AVATAR_FILE),
        ));
        // Effective permissions decide which channels the UI offers to join (FR-1.16).
        for id in handle.with_state(|s| s.channels.keys().copied().collect::<Vec<_>>()) {
            let _ = handle.query_permissions(id);
        }

        let mut bitrate = BitrateController::new();
        let mut oversized_seen = 0;
        bitrate.set_user_cap(self.user_cap_bps());
        bitrate.set_server_max_bandwidth(handle.with_state(|s| s.server.max_bandwidth));
        let epoch = Instant::now();
        let mut tick = tokio::time::interval(BITRATE_INTERVAL);
        let mut packets: Option<PacketSender> = None;
        let mut permissions = batch::PermissionBatch::default();
        let mut whispers = crate::whisper::IncomingWhispers::default();
        // Listen gains the current pipeline knows, by session, so only changes are sent.
        let mut listen_gains: HashMap<u32, (f32, bool)> = HashMap::new();
        loop {
            let permissions_due = permissions.deadline();
            let actions_due = lock(&self.context_actions).deadline(server_id);
            let voice_event = async {
                match voice_rx.as_mut() {
                    Some(rx) => rx.recv().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = wake.requested() => {
                    // The app knows the network changed: this socket may be dead without any
                    // sign yet. Close it and connect again at once, as after a lost connection
                    // (channel, mute and deafen are restored).
                    tracing::info!(server_id, "dropping the connection to reconnect now");
                    handle.disconnect();
                    return self.end_connection(generation, server_id, DisconnectReason::Timeout);
                }
                event = events.recv() => {
                    let event = match event {
                        Some(Event::Disconnected(reason)) => {
                            return self.end_connection(generation, server_id, reason);
                        }
                        None => return self.end_connection(generation, server_id, DisconnectReason::Closed),
                        Some(event) => event,
                    };
                    match &event {
                        Event::ServerConfigUpdated(info) => {
                            bitrate.set_server_max_bandwidth(info.max_bandwidth);
                        }
                        // The mixer forgets the person's settings with them.
                        Event::UserRemoved { user, .. } => {
                            listen_gains.remove(&user.session);
                        }
                        Event::PermissionsUpdated { channel_id, flush } => {
                            permissions.add(*channel_id, tokio::time::Instant::now());
                            // A flush (ACL or group change, a move, a registration) drops every
                            // cached right: ask again for all channels, as after the sync (#248).
                            if *flush {
                                for id in handle
                                    .with_state(|s| s.channels.keys().copied().collect::<Vec<_>>())
                                {
                                    if let Some(channel) = channel_id
                                        && *channel == id
                                    {
                                        continue;
                                    }
                                    let _ = handle.query_permissions(id);
                                }
                            }
                        }
                        _ => {}
                    }
                    self.on_event(&ctx, transport.as_deref(), event);
                }
                _ = tokio::time::sleep_until(permissions_due.unwrap_or_else(tokio::time::Instant::now)),
                    if permissions_due.is_some() =>
                {
                    if let Some(channels) = permissions.take() {
                        self.emit_permissions(&ctx, &channels);
                    }
                }
                _ = tokio::time::sleep_until(actions_due.unwrap_or_else(tokio::time::Instant::now)),
                    if actions_due.is_some() =>
                {
                    crate::context_actions::flush(
                        &self.context_actions,
                        &ctx,
                        tokio::time::Instant::now(),
                    );
                }
                Some(event) = voice_event => match event {
                    // Only the pipeline's server plays voice; read-only servers send none.
                    VoiceEvent::Packet(packet) if self.is_audio_server(server_id) => {
                        self.voice.packets_received.fetch_add(1, Ordering::Relaxed);
                        #[cfg(feature = "positional")]
                        if let Some(sending) = self.positional.on_voice_packet(
                            packet.session,
                            packet.positional,
                            packet.via_listener,
                            Instant::now(),
                        ) {
                            ctx.events.emit(EngineEvent::PositionalSendingChanged {
                                session: packet.session,
                                sending,
                            });
                        }
                        if let Some(kind) = whispers.on_packet(
                            packet.session,
                            packet.whisper,
                            packet.is_last,
                            Instant::now(),
                        ) {
                            ctx.events.emit(EngineEvent::IncomingWhisperChanged {
                                session: packet.session,
                                kind,
                            });
                        }
                        if !self.voice.deaf.load(Ordering::Relaxed)
                            && let (Some(tx), Some(p)) = (packets.as_mut(), voice::playback_packet(&packet))
                        {
                            if packet.via_listener {
                                // Before the packet: the mixer applies the gain ahead of its audio.
                                let (gain, lower) = handle.with_state(|s| {
                                    crate::follow::listen_gain(
                                        &self.listened,
                                        server_id,
                                        s,
                                        packet.session,
                                    )
                                });
                                if listen_gains.get(&packet.session) != Some(&(gain, lower))
                                    && lock(&self.core).pipeline.as_mut().is_some_and(|p| {
                                        p.apply_listen_gain(packet.session, gain, lower)
                                    })
                                {
                                    listen_gains.insert(packet.session, (gain, lower));
                                }
                            }
                            tx.push(p);
                        }
                    }
                    VoiceEvent::Packet(_) => {}
                    VoiceEvent::TransportChanged(t) => {
                        tracing::info!(transport = ?t, "voice transport changed");
                        bitrate.set_transport(match t {
                            Transport::Udp => BitrateTransport::Udp,
                            Transport::Tcp => BitrateTransport::TcpTunnel,
                        });
                        ctx.events.emit(EngineEvent::TransportChanged(match t {
                            Transport::Udp => VoiceTransportKind::Udp,
                            Transport::Tcp => VoiceTransportKind::Tcp,
                        }));
                    }
                },
                Some(PumpCmd::Packets(sender)) = pump_rx.recv() => {
                    // A new pipeline starts with a fresh mixer.
                    listen_gains.clear();
                    packets = sender;
                }
                _ = tick.tick() => {
                    crate::watch_party::on_tick(&self.watch_parties, &ctx);
                    crate::screen_share::on_tick(&self.screen_shares, &self.mumcord, &ctx);
                    crate::camera::session::on_tick(&self.cameras, &ctx);
                    crate::mumcord::on_tick(&self.mumcord, &ctx);
                    let audio = self.is_audio_server(server_id);
                    if audio {
                        let mut core = lock(&self.core);
                        core.sample_audio_health(&self.voice);
                        core.sync_queue_target(self.controls.low_latency());
                        drop(core);
                        #[cfg(feature = "positional")]
                        for session in self.positional.expire(Instant::now()) {
                            ctx.events.emit(EngineEvent::PositionalSendingChanged {
                                session,
                                sending: false,
                            });
                        }
                        for session in whispers.expire(Instant::now()) {
                            ctx.events.emit(EngineEvent::IncomingWhisperChanged {
                                session,
                                kind: None,
                            });
                        }
                    }
                                bitrate.set_user_cap(self.user_cap_bps());
                    // Low-latency mode sends 10 ms packets: twice the header overhead.
                    bitrate.set_frames_per_packet(if self.controls.low_latency() { 1 } else { 2 });
                    if audio {
                        self.publish_bitrate_max(Some(bitrate.max_possible()));
                    }
                    if let Some(t) = &transport {
                        let stats = t.stats();
                        handle.report_voice_link(
                            stats.rtt.map(|rtt| mumble_client_protocol::UdpPing {
                                avg_ms: rtt.as_secs_f32() * 1000.0,
                                packets: stats.crypt.good,
                            }),
                            stats.crypt,
                        );
                        bitrate.on_oversized_packets(stats.oversized.saturating_sub(oversized_seen));
                        oversized_seen = stats.oversized;
                        let target = bitrate.update(
                            BitrateStats {
                                loss_fraction: stats.loss,
                                rtt_ms: stats.rtt.map(|d| d.as_millis() as u32),
                            },
                            epoch.elapsed().as_millis() as u64,
                        );
                        if audio {
                            self.voice.bitrate_bps.store(target.bitrate_bps, Ordering::Relaxed);
                            self.voice.loss_percent.store(target.loss_percent.into(), Ordering::Relaxed);
                        }
                    }
                }
            }
        }
    }

    fn end_connection(
        self: &Arc<Self>,
        generation: u64,
        server_id: ServerId,
        reason: DisconnectReason,
    ) -> Ended {
        let mut core = lock(&self.core);
        if core
            .slots
            .get(&server_id)
            .is_none_or(|slot| slot.generation != generation)
        {
            return Ended::Stale;
        }
        self.telemetry_sample(&mut core, server_id);
        let lost = match &reason {
            DisconnectReason::Closed => Some("connection_closed"),
            DisconnectReason::Timeout => Some("connection_timeout"),
            DisconnectReason::Error(_) => Some("connection_error"),
            DisconnectReason::Requested | DisconnectReason::Kicked { .. } => None,
        };
        if let (Some(code), Some(slot)) = (lost, core.slots.get_mut(&server_id)) {
            slot.telemetry.error(code);
        }
        if core.audio_server == Some(server_id) {
            self.stop_pipeline_after_removal(&mut core, &reason);
        }
        if core.voice_server == Some(server_id) {
            self.reset_talking(server_id);
        }
        if let Some(slot) = core.slots.get_mut(&server_id) {
            slot.session = None;
        }
        // A read-only server's pipeline moves on; the voice server keeps voice (FR-2.8).
        self.rebind_audio(&mut core);
        drop(core);
        self.cameras_reset(server_id);
        crate::history_sync::on_disconnect(&self.history_sync, server_id);
        self.forget_password_attempt(server_id);
        match reason {
            DisconnectReason::Requested => Ended::Final(None),
            // The reason is the server's text: untrusted, shown as plain text, never logged.
            DisconnectReason::Kicked {
                reason, ban: true, ..
            } => {
                tracing::info!(server_id, "banned by the server");
                Ended::Final(Some(EngineError::new(
                    ErrorKind::Banned,
                    reason.unwrap_or_default(),
                )))
            }
            DisconnectReason::Kicked {
                reason, ban: false, ..
            } => {
                tracing::info!(server_id, "kicked by the server");
                Ended::Final(Some(EngineError::new(
                    ErrorKind::PermissionDenied,
                    format!("kicked: {}", reason.unwrap_or_default()),
                )))
            }
            DisconnectReason::Closed | DisconnectReason::Timeout | DisconnectReason::Error(_) => {
                tracing::info!(server_id, "connection lost");
                Ended::Lost
            }
        }
    }

    /// Restores followed channels. A fresh connect stays where the server put the user,
    /// read-only (self-muted and deafened), unless a link names a channel: that is an explicit
    /// join with the user's last own mute/deafen choice. A reconnect rejoins the last channel and restores the own
    /// mute/deafen state (continuity). At most three rate-limited messages, inside the
    /// server's burst. Returns the followed channel ids, the channel to offer for
    /// rejoining (QA.9) and the new voice state (`None`: the slot's stays).
    fn post_sync(
        &self,
        server_id: ServerId,
        handle: &Handle,
        arrival: Arrival,
    ) -> (Vec<u32>, Option<u32>, Option<SelfVoice>) {
        let (last, followed_paths, listened_paths) = {
            let store = lock(&self.store);
            let last = store
                .server(server_id)
                .ok()
                .flatten()
                .and_then(|s| s.last_channel);
            let followed = store.followed_channels(server_id).unwrap_or_else(|e| {
                tracing::warn!(error = %e, "reading followed channels failed");
                Vec::new()
            });
            let listened = store.listened_channels(server_id).unwrap_or_else(|e| {
                tracing::warn!(error = %e, "reading listened channels failed");
                Vec::new()
            });
            (last, followed, listened)
        };
        let mut offer_path = None;
        let landing_voice = || self.landing_voice(server_id);
        let (target, voice) = match arrival {
            Arrival::Fresh(Some(path)) => {
                let mut voice = SelfVoice::read_only();
                voice.join(self.own_voice());
                (Some(path), Some(voice))
            }
            Arrival::Fresh(None) => (None, Some(landing_voice())),
            Arrival::FreshWithRejoin(path) => {
                offer_path = Some(split_path(&path));
                (None, Some(landing_voice()))
            }
            Arrival::Reconnect => (last.as_deref().map(split_path), None),
        };
        let (join, offer, followed, listened) = handle.with_state(|s| {
            let enterable = |id: &u32| {
                s.channels
                    .get(id)
                    .is_some_and(|c| c.can_enter != Some(false))
            };
            let own = s.own_user().map(|u| u.channel_id);
            let join = target
                .as_deref()
                .and_then(|p| resolve_path(s, p))
                .filter(|id| Some(*id) != own)
                .filter(enterable);
            let offer = offer_path
                .as_deref()
                .and_then(|p| resolve_path(s, p))
                .filter(enterable);
            let followed: Vec<u32> = followed_paths
                .iter()
                .filter_map(|f| resolve_path(s, &split_path(&f.channel_path)))
                .collect();
            // Listened channels need the same server-side listener as followed ones (FR-17.15).
            let listened: Vec<u32> = listened_paths
                .iter()
                .filter_map(|l| resolve_path(s, &split_path(&l.channel_path)))
                .filter(|id| !followed.contains(id))
                .collect();
            (join, offer, followed, listened)
        });
        if let Some(id) = join
            && let Err(e) = handle.join_channel(id)
        {
            tracing::warn!(error = %e, "joining the channel failed");
        }
        let listeners: Vec<u32> = followed.iter().chain(&listened).copied().collect();
        let followed =
            if !listeners.is_empty() && handle.with_state(|s| s.server.supports_listening()) {
                match handle.listen(&listeners) {
                    Ok(()) => followed,
                    Err(e) => {
                        tracing::warn!(error = %e, "restoring channel listeners failed");
                        Vec::new()
                    }
                }
            } else {
                Vec::new()
            };
        let sending = voice.unwrap_or_else(|| {
            lock(&self.core)
                .slots
                .get(&server_id)
                .map_or(SelfVoice::read_only(), |slot| slot.self_voice)
        });
        // A fresh login starts unmuted on the server, so only a set state needs sending.
        let sent = if sending.deaf {
            handle.set_self_deaf(true)
        } else if sending.mute {
            handle.set_self_mute(true)
        } else {
            Ok(())
        };
        if let Err(e) = sent {
            tracing::warn!(error = %e, "restoring mute state failed");
        }
        (followed, offer, voice)
    }
}

/// Opens the UDP voice transport; voice is unavailable (not fatal) if this fails.
async fn start_voice(
    handle: &Handle,
    host: &str,
    port: u16,
) -> Option<(VoiceTransport, mpsc::UnboundedReceiver<VoiceEvent>)> {
    let addr = match tokio::net::lookup_host((host, port)).await {
        Ok(mut addrs) => addrs.next()?,
        Err(e) => {
            tracing::warn!(error = %e, "resolving the voice address failed");
            return None;
        }
    };
    match VoiceTransport::start(handle.clone(), addr).await {
        Ok(started) => Some(started),
        Err(e) => {
            tracing::error!(error = %e, "starting the voice transport failed");
            None
        }
    }
}
