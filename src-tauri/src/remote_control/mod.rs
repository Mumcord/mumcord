//! Remote control from scripts (spec 23, phase A: the command line).
//!
//! One place holds the rules — the two switches, the rate limits, the safety limit of a remote
//! push-to-talk hold — and the control channel is a thin door into it. Off by default: while
//! "Allow remote control" is off nothing listens at all (FR-23.6). Commands that can make the
//! user audible need the second switch "Allow remote commands to open the microphone" (FR-23.8).
//! Nothing private ever leaves: answers carry only success or a fixed reason, and the log only
//! the command name, the channel and the result (FR-23.5, FR-23.11).

pub mod cli;

mod channel;
mod host;
mod protocol;
mod rules;

pub use rules::{DEFAULT_TALK_LIMIT_SECS, TALK_LIMITS_SECS};

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use mumcord_engine::OwnMuteState;
use mumcord_engine::store::{ServerId, Settings, TalkMode};
use tauri::{AppHandle, Manager};
use tokio::runtime::Handle;

use crate::commands::remote_control::{RemoteControlNotice, RemoteControlState, RemoteNoticeKind};
use channel::{Handler, Refusal};
use protocol::{Command, Failure, Response};
use rules::{Hold, Once, RateLimit, ServerPace, VoiceChange};

/// Shortens the safety limit for tests; it can never extend the configured one (spec 23, §11).
const TALK_LIMIT_OVERRIDE_ENV: &str = "MUMCORD_REMOTE_TALK_LIMIT_MS";

/// Refused, foreign and malformed requests are logged at most this often per kind (FR-23.11).
const LOG_INTERVAL: Duration = Duration::from_secs(10);

/// Unmute notices within this time collapse into one (FR-23.37).
const NOTICE_INTERVAL: Duration = Duration::from_secs(10);

/// The channel name in the log.
const COMMAND_LINE: &str = "command line";

/// Feeds the one push-to-talk switch of the audio pipeline from two sources, the real key and
/// a remote hold, combined with "or" (FR-23.26). Nothing on the audio path changes.
pub struct PttSwitch {
    sink: Box<dyn Fn(bool) + Send + Sync>,
    key: AtomicBool,
    remote: AtomicBool,
}

impl PttSwitch {
    pub fn new(sink: impl Fn(bool) + Send + Sync + 'static) -> Self {
        Self {
            sink: Box::new(sink),
            key: AtomicBool::new(false),
            remote: AtomicBool::new(false),
        }
    }

    /// The real push-to-talk key went down or up.
    pub fn set_key(&self, pressed: bool) {
        self.key.store(pressed, Ordering::SeqCst);
        self.apply();
    }

    fn set_remote(&self, held: bool) {
        self.remote.store(held, Ordering::SeqCst);
        self.apply();
    }

    fn remote_held(&self) -> bool {
        self.remote.load(Ordering::SeqCst)
    }

    fn apply(&self) {
        (self.sink)(self.key.load(Ordering::SeqCst) || self.remote.load(Ordering::SeqCst));
    }
}

/// What remote control acts on: the engine, the window and the UI. The app implements it in
/// `host`; the tests use a fake.
trait Host: Send + Sync + 'static {
    fn own_mute_state(&self) -> OwnMuteState;
    fn voice_server(&self) -> Option<ServerId>;
    /// Mutes or deafens on the voice server, or only remembers the choice without voice; never
    /// starts voice (FR-23.20, FR-23.22).
    fn change_voice(&self, change: VoiceChange) -> Result<(), String>;
    fn window(&self, action: WindowAction);
    fn state_changed(&self, state: RemoteControlState);
    fn notice(&self, notice: RemoteControlNotice);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindowAction {
    Show,
    Hide,
    Toggle,
}

type Listen = dyn Fn(&Handle, Arc<dyn Handler>) -> io::Result<channel::Listener> + Send + Sync;

/// The settings remote control follows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Gate {
    enabled: bool,
    microphone: bool,
    limit_secs: u32,
    notice: bool,
    push_to_talk: bool,
}

impl Gate {
    fn from_settings(s: &Settings) -> Self {
        Self {
            enabled: s.remote_control,
            microphone: s.remote_control_microphone,
            limit_secs: s.remote_talk_limit_secs,
            notice: s.remote_control_notice,
            push_to_talk: s.talk_mode == TalkMode::PushToTalk,
        }
    }
}

#[derive(Default)]
struct State {
    gate: Gate,
    listener: Option<channel::Listener>,
    rate: RateLimit,
    pace: ServerPace,
    /// A mute or deafen change waiting for its turn at the server (FR-23.9).
    pending: Option<VoiceChange>,
    hold: Hold,
    /// The voice server a remote hold talks on; voice moving elsewhere ends it (FR-23.30).
    hold_server: Option<ServerId>,
    unmute_notice: Option<Once>,
    log_busy: Option<Once>,
    log_refused: Option<Once>,
    log_other_user: Option<Once>,
    log_malformed: Option<Once>,
}

/// What has to happen after the state lock is released: window calls and UI events never run
/// under it.
#[derive(Default)]
struct Effects {
    state_changed: bool,
    notice: Option<RemoteControlNotice>,
    window: Option<WindowAction>,
}

/// Remote control of this Mumcord; managed by the app as `Arc<RemoteControl>`.
pub struct RemoteControl {
    host: Box<dyn Host>,
    ptt: Arc<PttSwitch>,
    runtime: Handle,
    listen: Box<Listen>,
    talk_limit_override_ms: Option<u64>,
    state: Mutex<State>,
}

impl RemoteControl {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn ui_state(&self) -> RemoteControlState {
        Self::ui_state_of(&self.lock())
    }

    fn ui_state_of(state: &State) -> RemoteControlState {
        RemoteControlState {
            command_line_ready: state.listener.is_some(),
            talk_held: state.hold.held(),
        }
    }

    /// Follows the stored settings: opens or closes the channel, and ends a remote hold that
    /// is no longer allowed (FR-23.6, FR-23.30). Changes apply at once, without restart.
    fn apply_settings(self: &Arc<Self>, settings: &Settings) {
        let gate = Gate::from_settings(settings);
        let mut effects = Effects::default();
        {
            let mut state = self.lock();
            state.gate = gate;
            if !gate.enabled || !gate.microphone || !gate.push_to_talk {
                self.end_hold(&mut state, &mut effects);
            }
            if !gate.enabled || (!gate.microphone && state.pending.is_some_and(VoiceChange::opens))
            {
                state.pending = None;
            }
            if gate.enabled && state.listener.is_none() {
                let handler: Arc<dyn Handler> = Arc::new(Door(self.clone()));
                match (self.listen)(&self.runtime, handler) {
                    Ok(listener) => {
                        state.listener = Some(listener);
                        tracing::info!("remote control: on");
                    }
                    Err(e) => tracing::warn!(error = %e, "remote control: no command line"),
                }
                effects.state_changed = true;
            } else if !gate.enabled
                && let Some(listener) = state.listener.take()
            {
                listener.stop();
                tracing::info!("remote control: off");
                effects.state_changed = true;
            }
        }
        self.run(effects);
    }

    /// Runs one command from the channel. `None`: remote control was switched off meanwhile, so
    /// nobody answers (FR-23.6).
    fn execute(self: &Arc<Self>, command: Command) -> Option<Response> {
        let now = Instant::now();
        let mut effects = Effects::default();
        let result = {
            let mut state = self.lock();
            if !state.gate.enabled {
                return None;
            }
            if !state.rate.admit(now, command.only_closes()) {
                if log_once(&mut state.log_busy, now) {
                    tracing::info!(
                        command = command.name(),
                        channel = COMMAND_LINE,
                        result = Failure::Busy.name(),
                        "remote control (logged once per 10 seconds)"
                    );
                }
                return Some(Response::failed(Failure::Busy));
            }
            let result = self.decide(&mut state, command, now, &mut effects);
            let quiet =
                result == Err(Failure::NotAllowed) && !log_once(&mut state.log_refused, now);
            if !quiet {
                tracing::info!(
                    command = command.name(),
                    channel = COMMAND_LINE,
                    result = result.err().map_or("done", Failure::name),
                    "remote control"
                );
            }
            result
        };
        self.run(effects);
        Some(result.map_or_else(Response::failed, |()| Response::OK))
    }

    fn decide(
        self: &Arc<Self>,
        state: &mut State,
        command: Command,
        now: Instant,
        effects: &mut Effects,
    ) -> Result<(), Failure> {
        let engine_state = self.host.own_mute_state();
        let current = state
            .pending
            .map_or(engine_state, |p| p.applied_to(engine_state));
        if rules::needs_microphone(command, current) && !state.gate.microphone {
            return Err(Failure::NotAllowed);
        }
        if let Some(change) = rules::voice_change(command, current) {
            if !change.opens() {
                // Muting or deafening ends a remote hold (FR-23.30).
                self.end_hold(state, effects);
            }
            self.change_voice(state, change, now)?;
            let kind = match change {
                VoiceChange::Deaf(false) if current.deafened => Some(RemoteNoticeKind::Undeafened),
                VoiceChange::Mute(false) if current.muted => Some(RemoteNoticeKind::Unmuted),
                _ => None,
            };
            if let Some(kind) = kind
                && state.gate.notice
                && state
                    .unmute_notice
                    .get_or_insert_with(|| Once::every(NOTICE_INTERVAL))
                    .pass(now)
            {
                effects.notice = Some(RemoteControlNotice {
                    kind,
                    limit_ms: None,
                });
            }
            return Ok(());
        }
        match command {
            Command::StartTalking => self.start_talking(state, current, now, effects),
            Command::StopTalking => {
                self.end_hold(state, effects);
                Ok(())
            }
            Command::Show => {
                effects.window = Some(WindowAction::Show);
                Ok(())
            }
            Command::Hide => {
                effects.window = Some(WindowAction::Hide);
                Ok(())
            }
            Command::ToggleWindow => {
                effects.window = Some(WindowAction::Toggle);
                Ok(())
            }
            Command::Mute
            | Command::Unmute
            | Command::ToggleMute
            | Command::Deaf
            | Command::Undeaf
            | Command::ToggleDeaf => Err(Failure::Internal),
        }
    }

    fn start_talking(
        self: &Arc<Self>,
        state: &mut State,
        current: OwnMuteState,
        now: Instant,
        effects: &mut Effects,
    ) -> Result<(), Failure> {
        let Some(voice) = self.host.voice_server() else {
            return Err(Failure::NotInVoice);
        };
        if !state.gate.push_to_talk {
            return Err(Failure::NotApplicable);
        }
        if current.muted || current.deafened {
            // Mute wins, exactly like the real key while muted; it never unmutes (FR-23.28).
            return Ok(());
        }
        let limit = rules::talk_limit(state.gate.limit_secs, self.talk_limit_override_ms);
        effects.state_changed |= !state.hold.held();
        let generation = state.hold.start(now, limit);
        state.hold_server = Some(voice);
        self.ptt.set_remote(true);
        let this = self.clone();
        self.runtime.spawn(async move {
            tokio::time::sleep(limit).await;
            this.expire(generation, limit);
        });
        Ok(())
    }

    /// The safety timer of one start fired (FR-23.29).
    fn expire(&self, generation: u64, limit: Duration) {
        let mut effects = Effects::default();
        {
            let mut state = self.lock();
            if !state.hold.expire(generation, Instant::now()) {
                return;
            }
            state.hold_server = None;
            self.ptt.set_remote(false);
            effects.state_changed = true;
            effects.notice = Some(RemoteControlNotice {
                kind: RemoteNoticeKind::TalkLimit,
                limit_ms: Some(u32::try_from(limit.as_millis()).unwrap_or(u32::MAX)),
            });
        }
        tracing::info!("remote control: push-to-talk stopped by the safety limit");
        self.run(effects);
    }

    fn end_hold(&self, state: &mut State, effects: &mut Effects) {
        if state.hold.stop() {
            state.hold_server = None;
            self.ptt.set_remote(false);
            effects.state_changed = true;
        }
    }

    /// Sends a mute or deafen change now, or queues it when changes come faster than the
    /// server should see them; queued changes collapse into the last one (FR-23.9).
    fn change_voice(
        self: &Arc<Self>,
        state: &mut State,
        change: VoiceChange,
        now: Instant,
    ) -> Result<(), Failure> {
        let slot = state.pace.next_slot(now);
        if slot <= now && state.pending.is_none() {
            state.pace.sent(now);
            return self.send_change(change);
        }
        if state.pending.replace(change).is_none() {
            let this = self.clone();
            self.runtime.spawn(async move {
                tokio::time::sleep_until(slot.into()).await;
                this.send_pending();
            });
        }
        Ok(())
    }

    fn send_pending(&self) {
        let mut state = self.lock();
        let Some(change) = state.pending.take() else {
            return;
        };
        state.pace.sent(Instant::now());
        // Logged inside; nobody waits for this answer any more.
        let _ = self.send_change(change);
    }

    fn send_change(&self, change: VoiceChange) -> Result<(), Failure> {
        self.host.change_voice(change).map_err(|e| {
            tracing::warn!(error = %e, "remote control: changing mute or deafen failed");
            Failure::Internal
        })
    }

    /// Ends a remote hold once the user is muted or deafened by any means, or voice ended or
    /// moved to another server (FR-23.30).
    fn engine_changed(&self) {
        if !self.ptt.remote_held() {
            return;
        }
        let mut effects = Effects::default();
        {
            let mut state = self.lock();
            let own = self.host.own_mute_state();
            if own.muted || own.deafened || self.host.voice_server() != state.hold_server {
                self.end_hold(&mut state, &mut effects);
            }
        }
        self.run(effects);
    }

    /// Closes the channel and releases a hold when Mumcord quits.
    fn shut_down(&self) {
        let mut state = self.lock();
        if let Some(listener) = state.listener.take() {
            listener.stop();
        }
        let mut effects = Effects::default();
        self.end_hold(&mut state, &mut effects);
    }

    fn refused(&self, why: Refusal) {
        let now = Instant::now();
        let mut state = self.lock();
        let (slot, message) = match why {
            Refusal::OtherUser => (
                &mut state.log_other_user,
                "remote control: refused a connection, same user: no (logged once per 10 seconds)",
            ),
            Refusal::Malformed => (
                &mut state.log_malformed,
                "remote control: dropped a malformed request (logged once per 10 seconds)",
            ),
        };
        if log_once(slot, now) {
            tracing::info!(channel = COMMAND_LINE, "{message}");
        }
    }

    fn run(&self, effects: Effects) {
        if effects.state_changed {
            self.host.state_changed(self.ui_state());
        }
        if let Some(notice) = effects.notice {
            self.host.notice(notice);
        }
        if let Some(action) = effects.window {
            self.host.window(action);
        }
    }
}

fn log_once(slot: &mut Option<Once>, now: Instant) -> bool {
    slot.get_or_insert_with(|| Once::every(LOG_INTERVAL))
        .pass(now)
}

/// The channel's way into the rules.
struct Door(Arc<RemoteControl>);

impl Handler for Door {
    fn command(&self, command: Result<Command, Failure>) -> Option<Response> {
        match command {
            Ok(command) => self.0.execute(command),
            Err(failure) => Some(Response::failed(failure)),
        }
    }

    fn refused(&self, why: Refusal) {
        self.0.refused(why);
    }
}

/// Sets up remote control: the push-to-talk switch shared with the real key, and the channel
/// if the stored settings allow it.
pub fn init(app: &AppHandle, ptt: Arc<PttSwitch>, settings: &Settings) {
    let remote = Arc::new(RemoteControl {
        host: Box::new(host::AppHost(app.clone())),
        ptt,
        runtime: tauri::async_runtime::handle().inner().clone(),
        listen: Box::new(channel::listen),
        talk_limit_override_ms: std::env::var(TALK_LIMIT_OVERRIDE_ENV)
            .ok()
            .and_then(|v| v.parse().ok()),
        state: Mutex::new(State::default()),
    });
    remote.apply_settings(settings);
    app.manage(remote);
}

/// Applies changed settings at once (FR-23.6).
pub fn settings_changed(app: &AppHandle, settings: &Settings) {
    if let Some(remote) = app.try_state::<Arc<RemoteControl>>() {
        remote.apply_settings(settings);
    }
}

pub fn on_engine_event(app: &AppHandle) {
    if let Some(remote) = app.try_state::<Arc<RemoteControl>>() {
        remote.engine_changed();
    }
}

pub fn shut_down(app: &AppHandle) {
    if let Some(remote) = app.try_state::<Arc<RemoteControl>>() {
        remote.shut_down();
    }
}

// The end-to-end tests go through a Unix socket; the Windows pipe has its own tests.
#[cfg(all(test, unix))]
mod tests;
