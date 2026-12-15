//! Figures for the people who debug: the packet inspector, connection statistics, the
//! latency estimate and the diagnostic report.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use mumble_client_protocol::Transport;
use mumcord_audio::io::{AudioIo, Direction};
use mumcord_store::ServerId;

use super::{ConnectionStatsView, Core, Engine, Inner, VoiceTransportKind, lock};

impl Engine {
    /// Starts or stops the packet inspector's capture (issue #60); stopping drops what it holds.
    pub fn set_packet_capture(&self, enabled: bool) {
        self.inner.inspector.set_enabled(enabled);
    }

    /// The packet inspector's capture, for the media paths that frame a stream themselves
    /// (FR-7.101).
    pub(crate) fn inspector(&self) -> Arc<crate::inspector::Inspector> {
        self.inner.inspector.clone()
    }

    /// Drops the captured packets and resets the inspector's counters.
    pub fn clear_packet_capture(&self) {
        self.inner.inspector.clear();
    }

    /// Captured packets with an id above `after`, the counters and the voice packet counts.
    pub fn poll_packet_capture(&self, after: Option<u64>) -> crate::inspector::InspectorPoll {
        let voice = {
            let core = lock(&self.inner.core);
            core.slots
                .keys()
                .filter_map(|&server_id| {
                    let stats = core.session(server_id).ok()?.transport.as_ref()?.stats();
                    let rating = (core.audio_server == Some(server_id))
                        .then(|| core.audio_health(&self.inner.voice))
                        .flatten()
                        .map(|a| (a.rating.rating, a.rating.issue));
                    Some(crate::inspector::VoiceCount {
                        server_id,
                        sent: stats.audio_sent,
                        received: stats.audio_received,
                        rating,
                    })
                })
                .collect()
        };
        self.inner.inspector.poll(after, voice)
    }

    /// Live link figures of a server's connection, `None` when not connected (AC-1.23).
    /// Bitrate and packet counters belong to the voice pipeline's server; elsewhere they are 0.
    pub fn connection_stats(&self, server_id: ServerId) -> Option<ConnectionStatsView> {
        self.inner
            .connection_stats_in(&lock(&self.inner.core), server_id)
    }

    /// Estimated mouth-to-ear latency for Settings → Audio (issue #156): with the ping of the
    /// voice server while connected, without the network part otherwise. `None` while no audio
    /// device runs (nothing is measured yet).
    pub fn latency_estimate(&self) -> Option<crate::latency::LatencyEstimateView> {
        let core = lock(&self.inner.core);
        let rtt_ms = core
            .audio_server
            .and_then(|id| core.session(id).ok())
            .and_then(|s| s.transport.as_ref())
            .and_then(|t| t.stats().rtt)
            .map(|d| d.as_secs_f32() * 1000.0);
        core.latency(&self.inner.voice, &self.inner.controls, rtt_ms)
    }

    /// Devices and connection counters for the diagnostic file (no names or addresses
    /// beyond device names, which the diagnostics module documents).
    pub fn diagnostic_info(&self, app_version: &str) -> crate::diag::DiagnosticInfo {
        let mut info = crate::diag::DiagnosticInfo::new(app_version);
        for (direction, is_input) in [(Direction::Input, true), (Direction::Output, false)] {
            // Without a connection or mic test no audio runs; the list is still wanted then.
            let running = lock(&self.inner.core)
                .audio
                .as_ref()
                .map(|audio| audio.io().devices(direction));
            let devices = running.unwrap_or_else(|| {
                AudioIo::list_devices_with(self.inner.audio_backend()?, direction)
            });
            match devices {
                Ok(devices) => {
                    info.audio_devices.extend(devices.into_iter().map(|d| {
                        crate::diag::DiagAudioDevice {
                            name: d.name,
                            is_input,
                            is_default: d.is_default,
                        }
                    }));
                }
                Err(e) => tracing::warn!(?direction, "listing audio devices failed: {e}"),
            }
        }
        let core = lock(&self.inner.core);
        info.connection.reconnect_count = self.inner.reconnects.load(Ordering::Relaxed);
        let audio_server = core.audio_server;
        let crypt = audio_server
            .and_then(|id| core.session(id).ok())
            .and_then(|s| s.transport.as_ref())
            .map(|t| t.stats().crypt);
        drop(core);
        if let Some(stats) = audio_server.and_then(|id| self.connection_stats(id)) {
            let c = &mut info.connection;
            c.connected = true;
            c.transport = stats.transport.map(|t| {
                match t {
                    VoiceTransportKind::Udp => "udp",
                    VoiceTransportKind::Tcp => "tcp",
                }
                .to_owned()
            });
            c.ping_ms = stats.rtt_ms;
            c.loss_percent = stats.loss_percent;
            c.send_bitrate_kbps = Some(stats.send_bitrate_bps / 1000);
            c.server_max_bandwidth_kbps = stats.server_max_bandwidth_bps.map(|b| b / 1000);
            c.packets_sent = stats.packets_sent;
            c.packets_received = stats.packets_received;
            c.audio = stats.audio;
        }
        if let Some(crypt) = crypt {
            info.connection.packets_good = crypt.good.into();
            info.connection.packets_late = crypt.late.into();
            info.connection.packets_lost = crypt.lost.into();
        }
        info
    }
}

impl Inner {
    /// [`Engine::connection_stats`] under a held `core` lock.
    pub(super) fn connection_stats_in(
        &self,
        core: &Core,
        server_id: ServerId,
    ) -> Option<ConnectionStatsView> {
        let session = core.session(server_id).ok()?;
        let link = session.transport.as_ref().map(|t| t.stats());
        let voice = &self.voice;
        let on_voice = core.audio_server == Some(server_id);
        let count = |n: &std::sync::atomic::AtomicU64| {
            if on_voice {
                n.load(Ordering::Relaxed)
            } else {
                0
            }
        };
        Some(ConnectionStatsView {
            transport: link.map(|l| match l.transport {
                Transport::Udp => VoiceTransportKind::Udp,
                Transport::Tcp => VoiceTransportKind::Tcp,
            }),
            rtt_ms: link.and_then(|l| l.rtt).map(|d| d.as_secs_f32() * 1000.0),
            loss_percent: link.map_or(0.0, |l| l.loss.clamp(0.0, 1.0) * 100.0),
            send_bitrate_bps: if on_voice {
                voice.bitrate_bps.load(Ordering::Relaxed)
            } else {
                0
            },
            server_max_bandwidth_bps: session.handle.with_state(|s| s.server.max_bandwidth),
            packets_sent: count(&voice.packets_sent),
            packets_received: count(&voice.packets_received),
            audio: on_voice.then(|| core.audio_health(voice)).flatten(),
            latency: on_voice
                .then(|| {
                    core.latency(
                        voice,
                        &self.controls,
                        link.and_then(|l| l.rtt).map(|d| d.as_secs_f32() * 1000.0),
                    )
                })
                .flatten(),
        })
    }
}
