//! Starting and stopping call recordings (spec 26) and following the voice
//! connection while one runs: the recording flag, reconnects, leaving voice and the server
//! refusing the flag. The audio side is in [`crate::recording`].

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use mumble_client_protocol::proto;
use mumcord_codec::recording::{RecordTap, RecordingMetadata, TapShared};
use mumcord_store::ServerId;

use crate::recording::naming::{mixed_file_path, people_dir_path};
use crate::recording::people::Person;
use crate::recording::repair::{self, OpenRecording};
use crate::recording::writer::{Layout, Writer, WriterEnd};
use crate::recording::{
    RecordingEnd, RecordingFormat, RecordingMode, RecordingSaved, RecordingStartError,
    RecordingStatus, RepairedRecording, allowed, check_folder, create_private_dirs,
};
use crate::session::{Core, Engine, EngineEvent, Inner, lock};
use crate::voice::MIC_RECORD_SESSION;

/// How often a running recording checks the connection and reports its status.
const TICK: Duration = Duration::from_millis(500);
/// A flag still unset this long after it was sent counts as refused by the server (FR-26.5).
/// Watching the flag is the only signal: Mumble servers send no `PermissionDenied` for it.
/// They kick a client that sets it while recording is not allowed, and silently drop a
/// rate-limited or foreign user state.
const FLAG_GRACE: Duration = Duration::from_secs(3);

pub(crate) struct ActiveRecording {
    server_id: ServerId,
    writer: Writer,
    taps: Arc<TapShared>,
    /// The mixed file, or the folder of a per-person recording.
    file: PathBuf,
    mode: RecordingMode,
    channel: String,
    started: Instant,
    /// The own session the flag was last set for and when; a reconnect brings a new session.
    flag_sent: Option<(u32, Instant)>,
    /// A new own session seen at the last check, before the flag was set for it.
    session_seen: Option<u32>,
    reconnecting: bool,
    slow_disk: bool,
    too_many_people: bool,
}

impl Engine {
    /// Starts recording the call on the voice server into `folder` (FR-26.32): one mixed
    /// file or one file per person. Sets the recording flag before the first frame is written
    /// (FR-26.6).
    pub fn start_recording(
        &self,
        folder: &Path,
        format: RecordingFormat,
        mode: RecordingMode,
    ) -> Result<(), RecordingStartError> {
        let inner = &self.inner;
        let mut core = lock(&inner.core);
        if core.recording.is_some() {
            return Err(RecordingStartError::AlreadyRecording);
        }
        let server_id = core.voice_server.ok_or(RecordingStartError::NotInVoice)?;
        let session = core
            .session(server_id)
            .map_err(|_| RecordingStartError::NotInVoice)?;
        let handle = session.handle.clone();
        let (own, own_person, channel, recording_allowed) = handle.with_state(|s| {
            let own = s.own_user();
            let channel = own
                .and_then(|u| s.channels.get(&u.channel_id))
                .map(|c| c.name.clone())
                .unwrap_or_default();
            let person = own.map(|u| Person {
                session: MIC_RECORD_SESSION,
                key: person_key(u),
                name: u.name.clone(),
                present: true,
            });
            (s.session, person, channel, s.server.recording_allowed)
        });
        let own = own.ok_or(RecordingStartError::NotInVoice)?;
        if !allowed(recording_allowed) {
            return Err(RecordingStartError::NotAllowed);
        }
        let label = lock(&inner.store)
            .server(server_id)
            .ok()
            .flatten()
            .map(|s| s.label)
            .unwrap_or_default();
        check_folder(folder)?;
        let now = jiff::ZonedDateTime::now();
        let stamp = now.strftime("%Y-%m-%d %H-%M").to_string();
        let shown = now.strftime("%Y-%m-%d %H:%M").to_string();
        let extension = match format {
            RecordingFormat::Opus => "opus",
            RecordingFormat::Wav => "wav",
        };
        let file = match mode {
            RecordingMode::Mixed => mixed_file_path(folder, &label, &stamp, &channel, extension),
            RecordingMode::PerPerson => people_dir_path(folder, &label, &stamp, &channel),
        };
        let dir = match mode {
            RecordingMode::Mixed => file.parent().unwrap_or(folder),
            RecordingMode::PerPerson => &file,
        };
        create_private_dirs(dir).map_err(|e| RecordingStartError::Folder(e.to_string()))?;
        let layout = match (mode, own_person) {
            (RecordingMode::Mixed, _) => Layout::Mixed(file.clone()),
            (RecordingMode::PerPerson, Some(own)) => Layout::People {
                dir: file.clone(),
                own,
                roster: self.inner.roster(server_id),
            },
            (RecordingMode::PerPerson, None) => return Err(RecordingStartError::NotInVoice),
        };
        let open = OpenRecording {
            path: file.clone(),
            started: shown.clone(),
        };
        if let Err(e) = repair::remember(&inner.data_dir, &open) {
            tracing::warn!(error = %e, "noting the open recording for crash repair failed");
        }
        // Everyone sees the recording before anything is recorded (FR-26.6).
        set_flag(&handle, own, true);
        let meta = RecordingMetadata {
            title: format!("{channel} – {shown}"),
            date: shown,
            encoder: format!("Mumcord {}", env!("CARGO_PKG_VERSION")),
            person: None,
        };
        let started = Instant::now();
        let writer = match Writer::start(layout, format, &meta, started) {
            Ok(writer) => writer,
            Err(e) => {
                set_flag(&handle, own, false);
                repair::forget(&inner.data_dir);
                return Err(RecordingStartError::Folder(e.to_string()));
            }
        };
        let taps = Arc::new(TapShared::default());
        taps.paused
            .store(inner.voice.deaf.load(Ordering::Relaxed), Ordering::Relaxed);
        core.recording = Some(ActiveRecording {
            server_id,
            writer,
            taps,
            file,
            mode,
            channel,
            started,
            flag_sent: Some((own, Instant::now())),
            session_seen: Some(own),
            reconnecting: false,
            slow_disk: false,
            too_many_people: false,
        });
        inner.attach_recording(&mut core);
        tracing::info!(?format, ?mode, "recording started");
        let status = core.recording.as_ref().map(status_of);
        drop(core);
        if let Some(status) = status {
            inner
                .events
                .emit(EngineEvent::RecordingChanged(Some(status)));
        }
        inner.spawn_recording_watch();
        Ok(())
    }

    /// Stops the running recording and saves it; nothing happens without one (FR-26.34).
    pub fn stop_recording(&self) {
        self.inner.end_recording(RecordingEnd::Stopped);
    }

    /// The running recording, if any.
    pub fn recording_status(&self) -> Option<RecordingStatus> {
        lock(&self.inner.core).recording.as_ref().map(status_of)
    }

    /// Repairs recordings a crash or power loss interrupted (FR-26.29). Call once at start.
    pub fn repair_interrupted_recordings(&self) -> Vec<RepairedRecording> {
        repair::repair_all(&self.inner.data_dir)
    }
}

impl Inner {
    /// Hands fresh recording queues to the voice pipeline, at the start of a recording and
    /// whenever the pipeline starts again (reconnect) during one.
    pub(crate) fn attach_recording(&self, core: &mut Core) {
        let Some(recording) = core.recording.as_ref() else {
            return;
        };
        if core.audio_server != Some(recording.server_id) {
            return;
        }
        let Some(pipeline) = core.pipeline.as_mut() else {
            return;
        };
        let (voices, voices_queue) = RecordTap::people(recording.taps.clone());
        let (mic, mic_queue) = RecordTap::single(recording.taps.clone());
        recording.writer.attach(voices_queue);
        recording.writer.attach(mic_queue);
        if !pipeline.set_record_taps(Some((voices, mic))) {
            tracing::warn!("the voice pipeline did not take the recording queues");
        }
    }

    /// Who the per-person files are for, read by the writer thread (FR-26.14): everyone on
    /// the voice server except the user and people they muted or blocked (FR-26.11); people in
    /// the user's channel count as present.
    fn roster(self: &Arc<Self>, server_id: ServerId) -> crate::recording::people::Roster {
        let weak = Arc::downgrade(self);
        Box::new(move || weak.upgrade()?.recording_roster(server_id))
    }

    fn recording_roster(&self, server_id: ServerId) -> Option<Vec<Person>> {
        let core = lock(&self.core);
        let session = core.session(server_id).ok()?;
        let ctx = self.ctx(session);
        let (users, channel) = session.handle.with_state(|s| {
            let own = s.session;
            let channel = s.own_user().map(|u| u.channel_id);
            let users: Vec<_> = s
                .users
                .values()
                .filter(|u| Some(u.session) != own)
                .cloned()
                .collect();
            (users, channel)
        });
        let slot = core.slots.get(&server_id)?;
        let store = lock(&self.store);
        Some(
            users
                .into_iter()
                .filter(|user| {
                    let setting = slot.people.setting(&store, server_id, user);
                    !crate::blocking::voice_muted(setting.local_mute, self.user_blocked(&ctx, user))
                })
                .map(|user| Person {
                    session: user.session,
                    key: person_key(&user),
                    present: Some(user.channel_id) == channel,
                    name: user.name,
                })
                .collect(),
        )
    }

    fn spawn_recording_watch(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        self.rt.spawn(async move {
            let mut tick = tokio::time::interval(TICK);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            tick.tick().await;
            loop {
                tick.tick().await;
                let Some(end) = watch_once(&weak) else {
                    continue;
                };
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                if let Some(end) = end {
                    // Closing the file may wait for the disk; not on the async threads.
                    let _ = tokio::task::spawn_blocking(move || inner.end_recording(end)).await;
                }
                return;
            }
        });
    }

    /// Ends the running recording: clears the flag, closes the file and reports it saved.
    pub(crate) fn end_recording(&self, end: RecordingEnd) {
        let mut core = lock(&self.core);
        let Some(recording) = core.recording.take() else {
            return;
        };
        if core.audio_server == Some(recording.server_id)
            && let Some(pipeline) = core.pipeline.as_mut()
        {
            pipeline.set_record_taps(None);
        }
        if let Ok(session) = core.session(recording.server_id)
            && let Some(own) = session.handle.with_state(|s| s.session)
        {
            set_flag(&session.handle, own, false);
        }
        drop(core);
        let status = recording.writer.status.clone();
        recording.writer.stop();
        // A write error found while closing wins over a plain stop.
        let end = match (end, lock(&status.ended).take()) {
            (RecordingEnd::Stopped, Some(WriterEnd::WriteError(e))) => RecordingEnd::WriteError(e),
            (end, _) => end,
        };
        repair::forget(&self.data_dir);
        let lost_audio = recording.slow_disk || recording.taps.dropped.load(Ordering::Relaxed) > 0;
        let duration_ms = status.frames.load(Ordering::Relaxed) * 10;
        let files = lock(&status.paths).len();
        tracing::info!(
            duration_s = duration_ms / 1000,
            dropped = recording.taps.dropped.load(Ordering::Relaxed),
            ?end,
            "recording stopped"
        );
        self.events.emit(EngineEvent::RecordingChanged(None));
        self.events
            .emit(EngineEvent::RecordingSaved(Box::new(RecordingSaved {
                end,
                file: recording.file,
                mode: recording.mode,
                files: u32::try_from(files).unwrap_or(u32::MAX),
                channel: recording.channel,
                duration_ms,
                bytes: status.bytes.load(Ordering::Relaxed),
                lost_audio,
            })));
    }
}

/// One check of the running recording. `None`: keep going; `Some(None)`: no recording any
/// more; `Some(Some(end))`: end it for that reason.
fn watch_once(weak: &Weak<Inner>) -> Option<Option<RecordingEnd>> {
    let Some(inner) = weak.upgrade() else {
        return Some(None);
    };
    let mut core = lock(&inner.core);
    let voice_server = core.voice_server;
    let deaf = inner.voice.deaf.load(Ordering::Relaxed);
    let session = core
        .recording
        .as_ref()
        .and_then(|r| core.session(r.server_id).ok())
        .map(|s| s.handle.clone());
    let Some(recording) = core.recording.as_mut() else {
        return Some(None);
    };
    if let Some(end) = lock(&recording.writer.status.ended).take() {
        return Some(Some(match end {
            WriterEnd::LowSpace => RecordingEnd::LowSpace,
            WriterEnd::WriteError(e) => RecordingEnd::WriteError(e),
        }));
    }
    // Leaving voice, moving voice to another server, or giving up reconnecting (FR-26.22,
    // FR-26.23).
    if voice_server != Some(recording.server_id) {
        return Some(Some(RecordingEnd::Stopped));
    }
    recording.taps.paused.store(deaf, Ordering::Relaxed);
    recording.slow_disk |= recording.taps.dropped.load(Ordering::Relaxed) > 0;
    recording.too_many_people |= recording.writer.status.too_many.load(Ordering::Relaxed);
    match session {
        None => recording.reconnecting = true,
        Some(handle) => {
            recording.reconnecting = false;
            let (own, flag, recording_allowed) = handle.with_state(|s| {
                (
                    s.session,
                    s.own_user().map(|u| u.recording),
                    s.server.recording_allowed,
                )
            });
            if let Some(own) = own {
                match flag_step(
                    recording.flag_sent,
                    recording.session_seen,
                    own,
                    flag,
                    recording_allowed,
                ) {
                    FlagStep::Send => {
                        set_flag(&handle, own, true);
                        recording.flag_sent = Some((own, Instant::now()));
                    }
                    FlagStep::Wait => recording.session_seen = Some(own),
                    FlagStep::Refused => return Some(Some(RecordingEnd::ServerRefused)),
                    FlagStep::Keep => {}
                }
            }
        }
    }
    let status = status_of(recording);
    drop(core);
    inner
        .events
        .emit(EngineEvent::RecordingChanged(Some(status)));
    None
}

#[derive(Debug, PartialEq, Eq)]
enum FlagStep {
    Send,
    /// A new session: set the flag at the next check.
    Wait,
    Refused,
    Keep,
}

/// What to do about the own recording flag: set it for a new session (a reconnect, FR-26.7),
/// treat it as refused when the server still shows it unset well after it was sent (FR-26.5).
///
/// A server that forbids recording refuses it at once, also right after a reconnect: such a
/// server kicks a client that sets the flag, and setting it again after every automatic
/// reconnect would get the user kicked over and over (a server restarted with recording
/// forbidden). A new session waits one check before the flag is set, because the server's
/// `ServerConfig` with that setting arrives just after the sync.
fn flag_step(
    sent: Option<(u32, Instant)>,
    seen: Option<u32>,
    own: u32,
    flag: Option<bool>,
    recording_allowed: Option<bool>,
) -> FlagStep {
    if !allowed(recording_allowed) {
        return FlagStep::Refused;
    }
    match sent {
        Some((sent_for, at)) if sent_for == own => {
            if flag == Some(false) && at.elapsed() >= FLAG_GRACE {
                FlagStep::Refused
            } else {
                FlagStep::Keep
            }
        }
        _ if seen == Some(own) => FlagStep::Send,
        _ => FlagStep::Wait,
    }
}

fn status_of(recording: &ActiveRecording) -> RecordingStatus {
    RecordingStatus {
        elapsed_ms: u64::try_from(recording.started.elapsed().as_millis()).unwrap_or(u64::MAX),
        bytes: recording.writer.status.bytes.load(Ordering::Relaxed),
        slow_disk: recording.slow_disk,
        reconnecting: recording.reconnecting,
        too_many_people: recording.too_many_people,
    }
}

/// Who someone is across sessions: the certificate hash, or the name without one (FR-26.15).
fn person_key(user: &mumble_client_protocol::User) -> String {
    match user.cert_hash.as_deref() {
        Some(hash) if !hash.is_empty() => format!("cert:{hash}"),
        _ => format!("name:{}", user.name),
    }
}

/// Sets or clears the own recording flag. `mumble-client-protocol` has no setter for it, so
/// this is a user state for the own session (FR-26.8 fallback).
fn set_flag(handle: &mumble_client_protocol::Handle, own: u32, on: bool) {
    let state = proto::UserState {
        session: Some(own),
        recording: Some(on),
        ..Default::default()
    };
    if let Err(e) = handle.send_admin_user_state(state) {
        tracing::warn!(error = %e, on, "sending the recording flag failed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_is_set_again_for_a_new_session_after_a_reconnect() {
        let now = Instant::now();
        assert_eq!(
            flag_step(None, Some(5), 5, Some(false), None),
            FlagStep::Send
        );
        assert_eq!(
            flag_step(Some((4, now)), Some(5), 5, Some(false), Some(true)),
            FlagStep::Send
        );
    }

    #[test]
    fn a_new_session_waits_one_check_for_the_server_config() {
        let now = Instant::now();
        assert_eq!(
            flag_step(Some((4, now)), None, 5, Some(false), None),
            FlagStep::Wait
        );
        assert_eq!(
            flag_step(Some((4, now)), Some(4), 5, Some(false), None),
            FlagStep::Wait
        );
    }

    /// A server restarted with recording forbidden kicks a client that sets the flag; setting it
    /// again after every automatic reconnect would get the user kicked over and over. The
    /// recording stops instead and the flag is never set for the new session.
    #[test]
    fn a_server_that_forbids_recording_after_a_reconnect_stops_it_without_setting_the_flag() {
        let now = Instant::now();
        for seen in [None, Some(5)] {
            assert_eq!(
                flag_step(Some((4, now)), seen, 5, Some(false), Some(false)),
                FlagStep::Refused
            );
        }
    }

    #[test]
    fn a_server_that_forbids_recording_during_one_stops_it() {
        let now = Instant::now();
        assert_eq!(
            flag_step(Some((5, now)), Some(5), 5, Some(true), Some(false)),
            FlagStep::Refused
        );
    }

    #[test]
    fn an_unset_flag_counts_as_refused_only_after_the_grace_time() {
        let now = Instant::now();
        let step = |at, flag| flag_step(Some((5, at)), Some(5), 5, flag, None);
        assert_eq!(step(now, Some(false)), FlagStep::Keep);
        assert_eq!(step(now, Some(true)), FlagStep::Keep);
        let long_ago = now - FLAG_GRACE - Duration::from_millis(1);
        assert_eq!(step(long_ago, Some(true)), FlagStep::Keep);
        assert_eq!(step(long_ago, Some(false)), FlagStep::Refused);
    }
}
