//! Lowering other applications while people talk (spec 28): music players, games and browsers
//! get quieter while someone in the own voice channel talks, like Mumble's "attenuate other
//! applications", and come back smoothly afterwards.
//!
//! The UI decides who talks (`other_apps_set_talking`); one worker thread owns the sound
//! system connection, the fades and the restore file. Nothing here runs on an audio thread or
//! on the UI thread, and every failure fails soft (FR-28.17, FR-28.21).

mod controller;
mod journal;
#[cfg(target_os = "linux")]
mod pulse;
mod tracker;
#[cfg(windows)]
mod wasapi;

use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use mumcord_store::Settings;
use serde::Serialize;

use crate::session::Engine;
use controller::{Controller, DuckSettings};
use journal::Journal;
use tracker::{Change, Tracker, is_excluded};

/// Step of the fades.
const STEP: Duration = Duration::from_millis(50);
/// While lowered: how often new streams are looked for (FR-28.11).
const RESCAN: Duration = Duration::from_secs(1);
/// While only restore entries of closed apps wait: how often their apps are looked for.
const ORPHAN_SCAN: Duration = Duration::from_secs(2);
/// After a failed connection to the sound system, the wait before the next try.
const RECONNECT: Duration = Duration::from_secs(5);
/// How long quitting waits for the restore (FR-28.16).
const QUIT_WAIT: Duration = Duration::from_secs(1);
/// How long the running-apps list may take.
const LIST_WAIT: Duration = Duration::from_secs(2);

/// Whether other applications can be lowered on this system (FR-28.18 – FR-28.20).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OtherAppsAvailability {
    Available,
    /// The platform has no way to change another app's volume (macOS, FreeBSD, phones).
    NotOnThisSystem,
    /// Linux without a reachable PipeWire or PulseAudio server.
    NoSoundServer,
}

/// An application with sound right now, for the exclusions list (spec 28, 5.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunningApp {
    pub name: String,
    pub program: String,
    /// Playing right now, not paused.
    pub playing: bool,
}

/// One playback stream (Linux) or audio session (Windows) of another application.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Stream {
    /// Unique while the stream lives.
    pub id: String,
    /// The same for every stream of the app, also after a restart (FR-28.15).
    pub app_key: String,
    /// The name the system shows.
    pub name: String,
    /// The program's file name (Windows without `.exe`), or empty.
    pub program: String,
    pub playing: bool,
    /// Linear amplitude per channel (Windows: one value).
    pub volume: Vec<f64>,
}

/// The sound system of the platform. Created and used on the worker thread only.
pub(crate) trait Backend {
    /// Every stream of other applications (never Mumcord's own or its child processes').
    fn streams(&mut self) -> Result<Vec<Stream>, String>;
    fn set_volume(&mut self, stream: &Stream, volume: &[f64]) -> Result<(), String>;
}

type Connect = fn() -> Result<Box<dyn Backend>, String>;

enum Command {
    Settings {
        duck: DuckSettings,
        exclusions: Vec<String>,
    },
    Talking {
        others: bool,
        me: bool,
    },
    Running(tokio::sync::oneshot::Sender<Vec<RunningApp>>),
    Quit(Sender<()>),
}

/// The engine's handle to the worker; inert where the platform has no backend.
pub(crate) struct OtherApps {
    tx: Option<Sender<Command>>,
}

impl OtherApps {
    /// Starts the worker on Linux and Windows. It restores what a crash left lowered at once
    /// (FR-28.15) and otherwise waits for the first talking.
    pub(crate) fn start(data_dir: &Path, settings: &Settings) -> Self {
        Self::start_with(backend(), data_dir, settings)
    }

    fn start_with(connect: Option<Connect>, data_dir: &Path, settings: &Settings) -> Self {
        let Some(connect) = connect else {
            return Self { tx: None };
        };
        let (tx, rx) = mpsc::channel();
        let journal = data_dir.join(journal::FILE_NAME);
        let spawned = std::thread::Builder::new()
            .name("other-apps".into())
            .spawn(move || Worker::new(connect, Journal::load(journal)).run(&rx));
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "starting the other-apps worker failed");
            return Self { tx: None };
        }
        let apps = Self { tx: Some(tx) };
        apps.settings_changed(settings);
        apps
    }

    pub(crate) fn settings_changed(&self, settings: &Settings) {
        self.send(Command::Settings {
            duck: DuckSettings {
                enabled: settings.other_apps_ducking,
                level: f64::from(settings.other_apps_ducking_percent) / 100.0,
                while_self: settings.other_apps_ducking_self,
            },
            exclusions: settings.other_apps_ducking_exclusions.clone(),
        });
    }

    fn send(&self, command: Command) {
        if let Some(tx) = &self.tx {
            // A worker that has quit ignores everything; nothing to report.
            let _ = tx.send(command);
        }
    }
}

#[cfg(target_os = "linux")]
fn backend() -> Option<Connect> {
    Some(|| pulse::Pulse::connect().map(|p| Box::new(p) as Box<dyn Backend>))
}

#[cfg(windows)]
fn backend() -> Option<Connect> {
    Some(|| wasapi::Wasapi::connect().map(|w| Box::new(w) as Box<dyn Backend>))
}

#[cfg(not(any(target_os = "linux", windows)))]
fn backend() -> Option<Connect> {
    None
}

impl Engine {
    /// Whether other applications can be lowered here (FR-28.20).
    pub fn other_apps_availability(&self) -> OtherAppsAvailability {
        #[cfg(target_os = "linux")]
        {
            if pulse::server_present() {
                OtherAppsAvailability::Available
            } else {
                OtherAppsAvailability::NoSoundServer
            }
        }
        #[cfg(windows)]
        {
            OtherAppsAvailability::Available
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            OtherAppsAvailability::NotOnThisSystem
        }
    }

    /// Who talks in the own voice channel right now, as the UI sees it (FR-28.3 – FR-28.6):
    /// other people, and the user. Both false without voice or while deafened.
    pub fn other_apps_set_talking(&self, others: bool, me: bool) {
        self.other_apps().send(Command::Talking { others, me });
    }

    /// The applications with sound right now, one entry per name; empty where there is no
    /// sound system.
    pub async fn other_apps_running(&self) -> Vec<RunningApp> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.other_apps().send(Command::Running(tx));
        tokio::time::timeout(LIST_WAIT, rx)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default()
    }

    /// Restores every lowered application now, without fades, and stops the worker
    /// (FR-28.16). Waits at most a second; the restore file covers the rest.
    pub fn other_apps_quit(&self) {
        let (tx, rx) = mpsc::channel();
        self.other_apps().send(Command::Quit(tx));
        if self.other_apps().tx.is_some() && rx.recv_timeout(QUIT_WAIT).is_err() {
            tracing::debug!("other apps were not all restored before quitting");
        }
    }
}

/// The sound system connection, opened when first needed and reopened after failures.
struct Connection {
    connect: Connect,
    backend: Option<Box<dyn Backend>>,
    retry_at: Option<Instant>,
    /// A failure was logged; the next one is not, until something works again.
    warned: bool,
}

impl Connection {
    fn get(&mut self) -> Option<&mut Box<dyn Backend>> {
        if self.backend.is_none() {
            if self.retry_at.is_some_and(|at| Instant::now() < at) {
                return None;
            }
            match (self.connect)() {
                Ok(backend) => {
                    self.backend = Some(backend);
                    self.retry_at = None;
                }
                Err(e) => {
                    self.failed(&e);
                    return None;
                }
            }
        }
        self.backend.as_mut()
    }

    fn failed(&mut self, error: &str) {
        if !self.warned {
            tracing::warn!(
                error,
                "the sound system for lowering other apps is unavailable"
            );
            self.warned = true;
        }
        self.backend = None;
        self.retry_at = Some(Instant::now() + RECONNECT);
    }

    fn worked(&mut self) {
        if self.warned {
            tracing::info!("the sound system for lowering other apps answers again");
            self.warned = false;
        }
    }
}

struct Worker {
    connection: Connection,
    journal: Journal,
    controller: Controller,
    tracker: Tracker,
    exclusions: Vec<String>,
}

impl Worker {
    fn new(connect: Connect, journal: Journal) -> Self {
        Self {
            connection: Connection {
                connect,
                backend: None,
                retry_at: None,
                warned: false,
            },
            journal,
            controller: Controller::new(Instant::now()),
            tracker: Tracker::default(),
            exclusions: Vec::new(),
        }
    }

    fn run(mut self, rx: &Receiver<Command>) {
        // A crash left apps lowered: put them back before anything else (FR-28.15).
        if !self.journal.is_empty() {
            self.step(1.0);
        }
        loop {
            let command = match self.wait() {
                Some(wait) => match rx.recv_timeout(wait) {
                    Ok(command) => Some(command),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                },
                None => match rx.recv() {
                    Ok(command) => Some(command),
                    Err(_) => break,
                },
            };
            match command {
                Some(Command::Settings { duck, exclusions }) => {
                    self.controller.set_settings(duck, Instant::now());
                    self.exclusions = exclusions;
                }
                Some(Command::Talking { others, me }) => {
                    self.controller.set_talking(others, me, Instant::now());
                }
                Some(Command::Running(reply)) => {
                    let _ = reply.send(self.running());
                    continue;
                }
                Some(Command::Quit(done)) => {
                    self.step(1.0);
                    let _ = done.send(());
                    return;
                }
                None => {}
            }
            let gain = self.controller.gain(Instant::now());
            if gain < 1.0 || self.tracker.active() || !self.journal.is_empty() {
                self.step(gain);
            }
        }
        // The engine is gone without quitting: restore all the same.
        self.step(1.0);
    }

    /// How long to sleep before the next step; `None` sleeps until a command comes.
    fn wait(&self) -> Option<Duration> {
        if self.controller.moving() {
            Some(STEP)
        } else if self.tracker.active() {
            Some(RESCAN)
        } else if !self.journal.is_empty() {
            Some(ORPHAN_SCAN)
        } else {
            None
        }
    }

    /// Reads the streams, restores what the restore file lists, and moves every stream to
    /// `gain`.
    fn step(&mut self, gain: f64) {
        let Some(backend) = self.connection.get() else {
            return;
        };
        let mut streams = match backend.streams() {
            Ok(streams) => streams,
            Err(e) => {
                self.connection.failed(&e);
                return;
            }
        };
        let mut failed = 0usize;
        let tracker = &self.tracker;
        for recovery in self.journal.recover(&streams, |id| tracker.is_tracked(id)) {
            match backend.set_volume(&streams[recovery.index], &recovery.original) {
                Ok(()) => {
                    streams[recovery.index].volume = recovery.original;
                    self.journal.remove(&recovery.id);
                }
                Err(_) => failed += 1,
            }
        }
        let exclusions = &self.exclusions;
        let changes = self
            .tracker
            .step(&streams, gain, |s| is_excluded(s, exclusions));
        // The restore file first, so a crash right after lowering can be undone (FR-28.14).
        for change in &changes {
            match change {
                Change::Set {
                    index,
                    volume,
                    original,
                    restore: false,
                } => self.journal.upsert(&streams[*index], original, volume),
                Change::Forget { id } => self.journal.remove(id),
                Change::Set { restore: true, .. } => {}
            }
        }
        self.journal.save();
        for change in changes {
            let Change::Set {
                index,
                volume,
                restore,
                ..
            } = change
            else {
                continue;
            };
            match backend.set_volume(&streams[index], &volume) {
                // A failed restore keeps its entry: the next step finds the stream again.
                Ok(()) if restore => self.journal.remove(&streams[index].id),
                Ok(()) => {}
                Err(_) => failed += 1,
            }
        }
        self.journal.save();
        if failed == 0 {
            self.connection.worked();
        } else if !self.connection.warned {
            // Counts only: application names can be personal (FR-28.21).
            tracing::warn!(failed, "changing the volume of other apps failed");
            self.connection.warned = true;
        }
    }

    fn running(&mut self) -> Vec<RunningApp> {
        let Some(backend) = self.connection.get() else {
            return Vec::new();
        };
        match backend.streams() {
            Ok(streams) => running_apps(&streams),
            Err(e) => {
                self.connection.failed(&e);
                Vec::new()
            }
        }
    }
}

/// One entry per application name (ignoring case), playing if any of its streams plays.
fn running_apps(streams: &[Stream]) -> Vec<RunningApp> {
    let mut apps: Vec<RunningApp> = Vec::new();
    for stream in streams {
        if stream.name.trim().is_empty() {
            continue;
        }
        match apps
            .iter_mut()
            .find(|a| a.name.eq_ignore_ascii_case(&stream.name))
        {
            Some(app) => app.playing |= stream.playing,
            None => apps.push(RunningApp {
                name: stream.name.clone(),
                program: stream.program.clone(),
                playing: stream.playing,
            }),
        }
    }
    apps.sort_by_key(|a| (!a.playing, a.name.to_lowercase()));
    apps
}

#[cfg(test)]
mod tests {
    use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

    use super::*;

    fn stream(id: &str, name: &str, playing: bool) -> Stream {
        Stream {
            id: id.into(),
            app_key: name.to_lowercase(),
            name: name.into(),
            program: name.to_lowercase(),
            playing,
            volume: vec![1.0],
        }
    }

    #[test]
    fn running_apps_are_one_per_name_and_playing_first() {
        let apps = running_apps(&[
            stream("1", "VLC media player", false),
            stream("2", "Firefox", false),
            stream("3", "firefox", true),
            stream("4", "", true),
        ]);
        let names: Vec<_> = apps.iter().map(|a| (a.name.as_str(), a.playing)).collect();
        assert_eq!(names, [("Firefox", true), ("VLC media player", false)]);
    }

    /// A sound system in memory, shared with its test through a static (one per test, as
    /// `Connect` cannot capture anything). Every volume change is signalled.
    struct Shared {
        streams: Mutex<Vec<Stream>>,
        changed: Condvar,
    }

    /// How long a test waits for the worker thread at most. Only a safety limit against a
    /// hanging test: every wait ends on the awaited change itself, which takes milliseconds.
    const SAFETY: Duration = Duration::from_secs(60);

    impl Shared {
        const fn new() -> Self {
            Self {
                streams: Mutex::new(Vec::new()),
                changed: Condvar::new(),
            }
        }

        /// The streams, also after a failed test poisoned the lock, so a failure is reported
        /// once and not again by the worker thread still using the fake.
        fn lock(&self) -> MutexGuard<'_, Vec<Stream>> {
            self.streams.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn set(&self, streams: Vec<Stream>) {
            *self.lock() = streams;
        }

        /// Waits until stream `id` is at `volume`. The tracker leaves out changes smaller
        /// than it can tell apart, so a fade can end a hair above its level: it counts as
        /// reached once the tracker sees it as the same volume.
        fn wait_for(&self, id: &str, volume: f64) {
            let reached = |streams: &Vec<Stream>| {
                let stream = streams.iter().find(|s| s.id == id).expect("stream");
                tracker::same(&stream.volume, &[volume])
            };
            let (streams, _) = self
                .changed
                .wait_timeout_while(self.lock(), SAFETY, |streams| !reached(streams))
                .unwrap_or_else(PoisonError::into_inner);
            let done = reached(&streams);
            // Unlocked before failing, so the worker thread does not find a poisoned lock.
            drop(streams);
            assert!(done, "stream {id} never reached {volume}");
        }
    }

    struct Fake(&'static Shared);

    static FAKE: Shared = Shared::new();

    impl Backend for Fake {
        fn streams(&mut self) -> Result<Vec<Stream>, String> {
            Ok(self.0.lock().clone())
        }
        fn set_volume(&mut self, stream: &Stream, volume: &[f64]) -> Result<(), String> {
            let mut streams = self.0.lock();
            let s = streams
                .iter_mut()
                .find(|s| s.id == stream.id)
                .ok_or("gone")?;
            s.volume = volume.to_vec();
            self.0.changed.notify_all();
            Ok(())
        }
    }

    fn volume_of(id: &str) -> f64 {
        volume_in(&FAKE, id)
    }

    fn volume_in(fake: &Shared, id: &str) -> f64 {
        fake.lock()
            .iter()
            .find(|s| s.id == id)
            .expect("stream")
            .volume[0]
    }

    /// The worker end to end with the fake: lowered while someone talks, restored afterwards,
    /// the restore file in between, and a crash recovered by the next worker.
    #[test]
    fn the_worker_lowers_restores_and_recovers_after_a_crash() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join(journal::FILE_NAME);
        FAKE.set(vec![stream("1", "Spotify", true), stream("2", "OBS", true)]);
        let connect: Connect = || Ok(Box::new(Fake(&FAKE)));
        let mut worker = Worker::new(connect, Journal::load(path.clone()));
        worker.exclusions = vec!["obs".into()];
        let on = DuckSettings {
            enabled: true,
            level: 0.3,
            while_self: false,
        };
        let t0 = Instant::now();
        worker.controller.set_settings(on, t0);
        worker.controller.set_talking(true, false, t0);
        let gain = worker.controller.gain(t0 + Duration::from_secs(1));
        worker.step(gain);
        assert!((volume_of("1") - 0.3).abs() < 1e-9);
        assert_eq!(volume_of("2"), 1.0, "excluded");
        assert!(path.exists(), "written before lowering");

        // "Crash": the worker is dropped while lowered; the next one restores at its start.
        drop(worker);
        let mut next = Worker::new(connect, Journal::load(path.clone()));
        next.step(1.0);
        assert_eq!(volume_of("1"), 1.0);
        assert!(!path.exists(), "removed after the restore");

        // Talking ends: the release and the rise bring the volume back exactly.
        next.controller.set_settings(on, t0);
        next.controller.set_talking(true, false, t0);
        let gain = next.controller.gain(t0 + Duration::from_secs(1));
        next.step(gain);
        assert!((volume_of("1") - 0.3).abs() < 1e-9);
        next.controller
            .set_talking(false, false, t0 + Duration::from_secs(1));
        let gain = next.controller.gain(t0 + Duration::from_secs(3));
        next.step(gain);
        assert_eq!(volume_of("1"), 1.0);
        assert!(!next.tracker.active());
        assert!(!path.exists());
    }

    fn ducking(level: f64) -> Command {
        Command::Settings {
            duck: DuckSettings {
                enabled: true,
                level,
                while_self: false,
            },
            exclusions: Vec::new(),
        }
    }

    /// Asks the worker for the running apps; its answer also means every command sent before
    /// was handled.
    fn running_of(tx: &Sender<Command>) -> Vec<RunningApp> {
        let (reply, rx) = tokio::sync::oneshot::channel();
        tx.send(Command::Running(reply)).expect("send");
        rx.blocking_recv().expect("running")
    }

    static RUN: Shared = Shared::new();

    /// The worker thread driven through its commands: lowered while someone talks, the
    /// running apps listed, and everything restored when quitting.
    #[test]
    fn the_worker_thread_lowers_while_someone_talks_and_restores_when_quitting() {
        let dir = tempfile::tempdir().expect("dir");
        RUN.set(vec![stream("1", "Spotify", true)]);
        let connect: Connect = || Ok(Box::new(Fake(&RUN)));
        let settings = Settings {
            other_apps_ducking: true,
            other_apps_ducking_percent: 30,
            ..Settings::default()
        };
        let apps = OtherApps::start_with(Some(connect), dir.path(), &settings);
        let tx = apps.tx.clone().expect("started");
        apps.send(Command::Talking {
            others: true,
            me: false,
        });
        RUN.wait_for("1", 0.3);
        assert!(
            dir.path().join(journal::FILE_NAME).exists(),
            "restore file while lowered"
        );
        let running = running_of(&tx);
        assert_eq!(
            running,
            [RunningApp {
                name: "Spotify".into(),
                program: "spotify".into(),
                playing: true
            }]
        );
        let (done, rx) = mpsc::channel();
        apps.send(Command::Quit(done));
        rx.recv_timeout(SAFETY).expect("quit");
        assert_eq!(volume_in(&RUN, "1"), 1.0);
        assert!(!dir.path().join(journal::FILE_NAME).exists());
    }

    static GONE: Shared = Shared::new();

    /// The engine going away without quitting restores all the same.
    #[test]
    fn a_worker_whose_engine_is_gone_restores_before_it_ends() {
        let dir = tempfile::tempdir().expect("dir");
        GONE.set(vec![stream("1", "Spotify", true)]);
        let connect: Connect = || Ok(Box::new(Fake(&GONE)));
        let journal = Journal::load(dir.path().join(journal::FILE_NAME));
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::spawn(move || Worker::new(connect, journal).run(&rx));
        tx.send(ducking(0.3)).expect("send");
        tx.send(Command::Talking {
            others: true,
            me: false,
        })
        .expect("send");
        GONE.wait_for("1", 0.3);
        drop(tx);
        thread.join().expect("worker");
        assert_eq!(volume_in(&GONE, "1"), 1.0);
    }

    static CONNECTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    #[test]
    fn a_missing_sound_system_is_tried_again_only_after_a_pause() {
        let dir = tempfile::tempdir().expect("dir");
        let connect: Connect = || {
            CONNECTS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Err("no sound server".into())
        };
        let mut worker = Worker::new(connect, Journal::load(dir.path().join(journal::FILE_NAME)));
        assert!(worker.running().is_empty());
        assert!(worker.connection.warned);
        worker.step(0.5);
        assert!(worker.running().is_empty());
        assert_eq!(
            CONNECTS.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "no new try before the pause is over"
        );
        worker.connection.retry_at = Some(Instant::now());
        assert!(worker.running().is_empty());
        assert_eq!(CONNECTS.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    /// A sound system that lists streams but refuses every change, or lists nothing at all.
    struct Refusing {
        list: bool,
        volume: f64,
    }

    impl Backend for Refusing {
        fn streams(&mut self) -> Result<Vec<Stream>, String> {
            if self.list {
                let mut s = stream("1", "Spotify", true);
                s.volume = vec![self.volume];
                Ok(vec![s])
            } else {
                Err("connection lost".into())
            }
        }
        fn set_volume(&mut self, _: &Stream, _: &[f64]) -> Result<(), String> {
            Err("refused".into())
        }
    }

    #[test]
    fn refused_changes_warn_once_and_a_lost_connection_is_reopened_later() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join(journal::FILE_NAME);
        let connect: Connect = || {
            Ok(Box::new(Refusing {
                list: true,
                volume: 1.0,
            }))
        };
        let mut worker = Worker::new(connect, Journal::load(path.clone()));
        worker.step(0.3);
        assert!(worker.connection.warned, "the failure was reported");
        assert!(
            path.exists(),
            "the lowering is remembered before it is tried"
        );
        // The next worker finds the stream still lowered but cannot restore it either: the
        // entry stays.
        let lowered: Connect = || {
            Ok(Box::new(Refusing {
                list: true,
                volume: 0.3,
            }))
        };
        let mut next = Worker::new(lowered, Journal::load(path.clone()));
        next.step(1.0);
        assert!(!next.journal.is_empty());

        let lost: Connect = || {
            Ok(Box::new(Refusing {
                list: false,
                volume: 1.0,
            }))
        };
        let mut worker = Worker::new(lost, Journal::load(dir.path().join("other.json")));
        assert!(worker.running().is_empty());
        assert!(
            worker.connection.backend.is_none(),
            "dropped after the failure"
        );
        assert!(worker.connection.retry_at.is_some());
        worker.connection.retry_at = None;
        worker.step(0.3);
        assert!(worker.connection.backend.is_none());
    }

    #[test]
    fn the_worker_waits_as_long_as_its_state_allows() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join(journal::FILE_NAME);
        let connect: Connect = || {
            Ok(Box::new(Refusing {
                list: true,
                volume: 1.0,
            }))
        };
        let mut worker = Worker::new(connect, Journal::load(path.clone()));
        assert_eq!(worker.wait(), None, "idle until a command comes");
        let t0 = Instant::now();
        worker.controller.set_settings(
            DuckSettings {
                enabled: true,
                level: 0.3,
                while_self: false,
            },
            t0,
        );
        worker.controller.set_talking(true, false, t0);
        assert_eq!(worker.wait(), Some(STEP), "fading");
        worker
            .journal
            .upsert(&stream("1", "Spotify", true), &[1.0], &[0.3]);
        let mut idle = Worker::new(connect, Journal::load(path.clone()));
        idle.journal = worker.journal;
        assert_eq!(
            idle.wait(),
            Some(ORPHAN_SCAN),
            "restore entries wait for their apps"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn after_quitting_no_apps_are_listed() {
        let dir = tempfile::tempdir().expect("dir");
        let (engine, _events) = Engine::new(
            dir.path(),
            crate::SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        #[cfg(target_os = "linux")]
        assert_eq!(
            engine.other_apps_availability() == OtherAppsAvailability::Available,
            pulse::server_present()
        );
        engine.other_apps_quit();
        engine.other_apps_set_talking(true, true);
        assert!(engine.other_apps_running().await.is_empty());
    }
}
