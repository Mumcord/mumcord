//! Wiring of "Help improve Mumcord" (issue #908): the install report at start or when its switch
//! is turned on, the usage report when a connection ends, and the preview. The reports
//! themselves are built in [`crate::telemetry`].

use std::sync::Arc;
use std::time::Instant;

use mumcord_store::{ServerId, TelemetryInstallEvent, TelemetryInstallKind};

use super::{Core, Engine, Inner, lock};
use crate::telemetry::{
    self, ConnectionTrack, MetricsReport, SystemReport, TelemetryPreview, TelemetryPreviewSource,
};

impl Engine {
    /// Notes this start for the install report and sends a due install or update report when
    /// "Install and update reports" is on. `app_version` is the numeric package version; call
    /// once at start.
    pub fn telemetry_start(&self, app_version: &str) {
        if self
            .inner
            .telemetry
            .app_version
            .set(app_version.to_owned())
            .is_err()
        {
            return;
        }
        let event = {
            let store = lock(&self.inner.store);
            let mut settings = match store.settings() {
                Ok(settings) => settings,
                Err(e) => {
                    tracing::warn!(error = %e, "reading the settings for the install report failed");
                    return;
                }
            };
            telemetry::note_start(&mut settings, app_version);
            let event = telemetry::take_pending(&mut settings);
            if let Err(e) = store.save_settings(&settings) {
                tracing::warn!(error = %e, "saving the install report state failed");
                return;
            }
            event
        };
        if let Some(event) = event {
            self.inner.send_install(&event);
        }
    }

    /// Where an own screen share or camera send on `server_id` leaves its usage report entry.
    pub(crate) fn telemetry_share_sink(
        &self,
        server_id: ServerId,
    ) -> Option<crate::telemetry::ShareSink> {
        self.inner.telemetry.share_sink(server_id)
    }

    /// The reports as they would be sent now, built by the same code that sends them (the
    /// "Show what is sent" view). Blocking: reads the hardware once; call it off the UI thread.
    pub fn telemetry_preview(&self) -> TelemetryPreview {
        let inner = &self.inner;
        let version = inner.telemetry.app_version.get().map_or("", String::as_str);
        let os = telemetry::os_name();
        let arch = telemetry::arch_name();
        let pending = lock(&inner.store)
            .settings()
            .ok()
            .and_then(|s| s.telemetry_install_pending);
        let (event, install_source) = match pending {
            Some(event) => (event, TelemetryPreviewSource::Pending),
            None => (
                TelemetryInstallEvent {
                    kind: TelemetryInstallKind::Install,
                    from_version: None,
                },
                TelemetryPreviewSource::Example,
            ),
        };
        let system =
            telemetry::system_report(version, os, arch, inner.telemetry.hardware_blocking());
        let last = lock(&inner.telemetry.last_metrics).clone();
        let (metrics, metrics_source) = match (last, system) {
            (Some(last), _) => (Some(last), TelemetryPreviewSource::Last),
            (None, Some(system)) => match inner.current_metrics(system.clone()) {
                Some(current) => (Some(current), TelemetryPreviewSource::Current),
                None => (
                    Some(telemetry::system_only(system)),
                    TelemetryPreviewSource::Example,
                ),
            },
            (None, None) => (None, TelemetryPreviewSource::Example),
        };
        TelemetryPreview {
            install: telemetry::install_report(version, os, arch, &event),
            install_source,
            metrics,
            metrics_source,
        }
    }
}

impl Inner {
    /// "Install and update reports" was just turned on: the pending event goes out once.
    pub(super) fn telemetry_install_switched_on(&self) {
        let event = {
            let store = lock(&self.store);
            let Ok(mut settings) = store.settings() else {
                return;
            };
            let Some(event) = telemetry::take_pending(&mut settings) else {
                return;
            };
            // Cleared before sending: fire and forget, never twice.
            if let Err(e) = store.save_settings(&settings) {
                tracing::warn!(error = %e, "saving the install report state failed");
                return;
            }
            event
        };
        self.send_install(&event);
    }

    fn send_install(&self, event: &TelemetryInstallEvent) {
        let Some(version) = self.telemetry.app_version.get() else {
            return;
        };
        let Some(report) =
            telemetry::install_report(version, telemetry::os_name(), telemetry::arch_name(), event)
        else {
            return;
        };
        let base = self.telemetry.base_url();
        self.rt.spawn(async move {
            telemetry::post(&base, "install", &report).await;
        });
    }

    /// Takes the live figures of a connection into its track before it goes away.
    pub(super) fn telemetry_sample(&self, core: &mut Core, server_id: ServerId) {
        if core
            .slots
            .get(&server_id)
            .is_none_or(|slot| slot.session.is_none())
        {
            return;
        }
        let stats = self.connection_stats_in(core, server_id);
        let relay = self.relays.info(server_id);
        let mumpeer = relay.host.is_some().then_some(relay.version).flatten();
        let mumbot = crate::mumcord::mumbot_version(&self.mumcord, server_id);
        if let Some(slot) = core.slots.get_mut(&server_id) {
            slot.telemetry.sample(stats, mumpeer, mumbot);
        }
    }

    /// A connection ended for good: its usage report is built and remembered for the preview,
    /// and sent while "Usage measurements" is on (checked now, so turning it off stops at once).
    pub(super) fn telemetry_connection_ended(self: &Arc<Self>, track: ConnectionTrack) {
        if !track.was_connected() {
            return;
        }
        let Some(version) = self.telemetry.app_version.get().cloned() else {
            return;
        };
        let ended = Instant::now();
        let inner = self.clone();
        self.rt.spawn(async move {
            let hardware = inner.telemetry.hardware().await;
            let Some(system) = telemetry::system_report(
                &version,
                telemetry::os_name(),
                telemetry::arch_name(),
                &hardware,
            ) else {
                return;
            };
            let report = telemetry::metrics_report(system, &track, ended);
            *lock(&inner.telemetry.last_metrics) = Some(report.clone());
            let enabled = lock(&inner.store)
                .settings()
                .is_ok_and(|s| s.telemetry_metrics);
            if enabled {
                telemetry::post(&inner.telemetry.base_url(), "metrics", &report).await;
            }
        });
    }

    /// The report of the connection that has been up longest, with its values so far.
    fn current_metrics(&self, system: SystemReport) -> Option<MetricsReport> {
        let mut core = lock(&self.core);
        let server_id = core
            .slots
            .iter()
            .filter(|(_, slot)| slot.session.is_some() && slot.telemetry.was_connected())
            .min_by_key(|(_, slot)| slot.generation)
            .map(|(id, _)| *id)?;
        self.telemetry_sample(&mut core, server_id);
        let track = core.slots.get(&server_id)?.telemetry.clone();
        drop(core);
        let mut report = telemetry::metrics_report(system, &track, Instant::now());
        // Shares still running show as they would be reported if they ended now.
        let live = [
            crate::screen_share::live_share_facts(&self.screen_shares, server_id),
            crate::camera::session::live_share_facts(&self.cameras, server_id),
        ];
        telemetry::add_shares(&mut report.shares, live.iter().flatten());
        Some(report)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io::{Read, Write};
    use std::time::Duration;

    use super::*;

    /// Answers every request with 204 for `window` and hands back the requests it got.
    fn counting_server(window: Duration) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/api/v1/telemetry", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let until = Instant::now() + window;
            let mut requests = Vec::new();
            while Instant::now() < until {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_millis(500)))
                    .unwrap();
                let mut received = Vec::new();
                let mut buf = [0u8; 4096];
                while let Ok(n) = stream.read(&mut buf) {
                    received.extend_from_slice(&buf[..n]);
                    if n == 0 || received.ends_with(b"}") {
                        break;
                    }
                }
                let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n");
                requests.push(String::from_utf8_lossy(&received).to_string());
            }
            requests
        });
        (url, server)
    }

    /// The API takes only some systems (no FreeBSD, for one); on any other nothing may go out.
    fn api_knows_this_machine() -> bool {
        telemetry::os_name().is_some() && telemetry::arch_name().is_some()
    }

    async fn engine(base: &str) -> (tempfile::TempDir, Engine) {
        let dir = tempfile::tempdir().unwrap();
        let (engine, _rx) = Engine::new(
            dir.path(),
            crate::SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .unwrap();
        engine
            .inner
            .telemetry
            .base_url
            .set(base.to_owned())
            .unwrap();
        (dir, engine)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn nothing_is_sent_while_off_and_the_install_once_when_turned_on() {
        let (url, server) = counting_server(Duration::from_secs(3));
        let (_dir, engine) = engine(&url).await;
        engine.telemetry_start("0.14.0");
        let mut settings = engine.settings().unwrap();
        assert!(settings.telemetry_install_pending.is_some());
        // Usage measurements alone send no install report.
        settings.telemetry_metrics = true;
        engine.update_settings(settings.clone()).await.unwrap();
        settings.telemetry_install = true;
        engine.update_settings(settings.clone()).await.unwrap();
        // Off and on again: the install was already reported.
        settings.telemetry_install = false;
        engine.update_settings(settings.clone()).await.unwrap();
        settings.telemetry_install = true;
        engine.update_settings(settings).await.unwrap();
        assert_eq!(engine.settings().unwrap().telemetry_install_pending, None);
        let requests = server.join().unwrap();
        if !api_knows_this_machine() {
            assert!(requests.is_empty(), "{requests:?}");
            return;
        }
        assert_eq!(requests.len(), 1, "{requests:?}");
        assert!(requests[0].starts_with("POST /api/v1/telemetry/install "));
        let body = requests[0].split("\r\n\r\n").nth(1).unwrap();
        let report: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(report["kind"], "install");
        assert_eq!(report["app_version"], "0.14.0");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_switched_on_install_report_goes_out_at_start() {
        let (url, server) = counting_server(Duration::from_secs(2));
        let (_dir, engine) = engine(&url).await;
        let mut settings = engine.settings().unwrap();
        settings.telemetry_install = true;
        settings.wizard_completed = true;
        // A profile from before 0.14 that saw 0.13.0's "What's new".
        settings.whats_new_seen = Some("0.13.0".into());
        engine.update_settings(settings).await.unwrap();
        engine.telemetry_start("0.14.0");
        let requests = server.join().unwrap();
        if !api_knows_this_machine() {
            assert!(requests.is_empty(), "{requests:?}");
            return;
        }
        assert_eq!(requests.len(), 1, "{requests:?}");
        assert!(requests[0].contains(r#""kind":"update","from_version":"0.13.0""#));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_preview_shows_the_pending_install_and_this_machine() {
        let (_dir, engine) = engine("http://127.0.0.1:9").await;
        engine.telemetry_start("0.14.0");
        let preview = tokio::task::spawn_blocking(move || engine.telemetry_preview())
            .await
            .unwrap();
        assert_eq!(preview.install_source, TelemetryPreviewSource::Pending);
        assert_eq!(preview.metrics_source, TelemetryPreviewSource::Example);
        if api_knows_this_machine() {
            let metrics = preview.metrics.unwrap();
            assert_eq!(metrics.system.app_version, "0.14.0");
            assert_eq!(metrics.voice, None);
            assert_eq!(preview.install.unwrap().app_version, "0.14.0");
        }
    }
}
