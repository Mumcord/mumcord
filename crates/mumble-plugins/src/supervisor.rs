//! Mumcord's side of a running Mumble plugin: starts one helper process per plugin, watches
//! it and ends it (FR-19.54, FR-19.55).
//!
//! This module is synchronous: every [`PluginProcess`] has three small threads (reading,
//! writing, watchdog). No method of [`PluginProcess`] blocks, so async code may call them
//! directly; the [`PluginHandler`] is called on the reading and watchdog threads and should
//! answer from state it can reach without waiting long.
//!
//! Everything the helper sends is untrusted. A message that breaks the protocol, a helper
//! that stops answering and a helper that floods all end exactly that one plugin; nothing is
//! ever restarted here.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::abi;
use crate::protocol::{
    ApiRequest, ApiResponse, CallResult, HelperMessage, HostMessage, MAX_DATA_BYTES,
    MAX_DATA_ID_BYTES, MAX_DATA_USERS, MAX_HELPER_FRAME, MAX_POSITIONAL_CONTEXT,
    MAX_POSITIONAL_IDENTITY, MAX_UPDATE_URL_CHARS, PROTOCOL_VERSION, PluginCall, PluginEvent,
    PositionalData, ProtocolError, ReportedInfo, ResultKind, SettingValue, StartFailure,
    WireVersion, read_frame, write_frame,
};
use crate::sandbox::{SandboxLimits, SandboxRequest};
use crate::spawn::{ChannelCloser, FilePass, HelperChild, Stream, helper_env, spawn_helper};

/// Longest plugin name and author shown (FR-19.22), in characters.
pub const MAX_NAME_CHARS: usize = 100;
/// Longest plugin description shown (FR-19.22), in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 1000;
/// Longest log line of a plugin (FR-19.37), in characters.
pub const MAX_LOG_LINE_CHARS: usize = 500;
/// Log lines a plugin may write per second (FR-19.37); more are dropped and counted.
pub const MAX_LOG_LINES_PER_SECOND: u32 = 10;
/// Longest explanation kept of why a plugin could not be loaded, in characters.
const MAX_DETAIL_CHARS: usize = 300;

/// Messages that may wait to be written to the helper, and calls that may wait for the
/// plugin. A plugin that falls this far behind counts as not responding; without the limit a
/// stuck helper would make Mumcord collect messages without end.
const MAX_QUEUED: usize = 1024;

/// How long Mumcord waits for a plugin and its helper. The defaults are those of FR-19.55;
/// tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct Timings {
    /// Longest time one plugin call (the start, an event) may take.
    pub call_timeout: Duration,
    /// Longest time the helper may stay silent.
    pub silence_timeout: Duration,
    /// How often the helper is asked for a sign of life; kept below a third of
    /// `silence_timeout`.
    pub ping_interval: Duration,
    /// How long `mumble_shutdown` may take before the helper is ended anyway.
    pub stop_grace: Duration,
}

impl Default for Timings {
    fn default() -> Self {
        Self {
            call_timeout: Duration::from_secs(5),
            silence_timeout: Duration::from_secs(5),
            ping_interval: Duration::from_secs(1),
            stop_grace: Duration::from_secs(3),
        }
    }
}

/// What to start.
#[derive(Debug, Clone)]
pub struct HelperConfig {
    /// The helper program (see [`crate::spawn::helper_path`]).
    pub helper: PathBuf,
    /// The plugin's library. The caller has checked its fingerprint (FR-19.52).
    pub library: PathBuf,
    /// The id the plugin is initialised with and must pass to every API function.
    pub plugin_id: u32,
    /// `abi::FEATURE_*` bits the plugin is told to turn off right after its start (FR-19.28).
    pub deactivate_features: u32,
    /// Extra environment variables for the helper, on top of the allow-list of
    /// [`crate::spawn::helper_env`]. Never put a secret here.
    pub extra_env: Vec<(OsString, OsString)>,
    /// Set: the plugin runs in the OS sandbox (#981, off by default).
    pub sandbox: Option<SandboxRequest>,
    pub timings: Timings,
}

impl HelperConfig {
    /// A configuration with the default timings that tells the plugin to turn off every
    /// feature behind a permission switch (positional data, audio), as phase A requires.
    pub fn new(helper: PathBuf, library: PathBuf, plugin_id: u32) -> Self {
        Self {
            helper,
            library,
            plugin_id,
            deactivate_features: abi::FEATURE_POSITIONAL | abi::FEATURE_AUDIO,
            extra_env: Vec::new(),
            sandbox: None,
            timings: Timings::default(),
        }
    }
}

/// What a running plugin says about itself. Untrusted text, already stripped of control
/// characters and cut to the lengths of FR-19.22; show it as plain text only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginInfo {
    /// The plugin interface version the plugin was built for (1.x).
    pub api_version: WireVersion,
    pub name: String,
    pub version: Option<WireVersion>,
    pub author: Option<String>,
    pub description: Option<String>,
    /// `abi::FEATURE_*` bits the plugin offers.
    pub features: u32,
    /// What the sandbox blocks, if the plugin runs in one (#981).
    pub sandbox: Option<SandboxLimits>,
}

/// How a plugin's helper ended. Final: nothing restarts by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Stopped because Mumcord asked for it.
    Stopped,
    /// The helper ended unexpectedly ("Stopped after a crash", FR-19.54).
    Crashed,
    /// A plugin call did not return in time or the helper went silent or fell hopelessly
    /// behind; the helper was ended ("Not responding", FR-19.55).
    NotResponding,
    /// The plugin wants another major plugin interface version; it was never initialised.
    Incompatible { api_version: WireVersion },
    /// The library could not be loaded or is not a Mumble plugin. `detail` is untrusted text.
    CannotLoad { detail: String },
    /// `mumble_init` returned this error code.
    InitFailed { code: i32 },
    /// The sandbox could not be set up, so the library was not loaded. Untrusted text.
    SandboxFailed { detail: String },
    /// The helper sent something that is not part of the protocol; it was ended.
    ProtocolError { detail: String },
}

impl Outcome {
    /// A short word for logs; carries no text from the plugin.
    fn kind(&self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Crashed => "crashed",
            Self::NotResponding => "not responding",
            Self::Incompatible { .. } => "incompatible",
            Self::CannotLoad { .. } => "cannot load",
            Self::InitFailed { .. } => "init failed",
            Self::SandboxFailed { .. } => "sandbox failed",
            Self::ProtocolError { .. } => "protocol error",
        }
    }
}

/// What the engine implements for one plugin. Called from the plugin's supervisor threads;
/// `started` and `exited` never run at the same time. The functions must not wait for long
/// and must not drop the [`PluginProcess`] themselves (hand that to another thread or task).
pub trait PluginHandler: Send + Sync + 'static {
    /// The plugin is initialised; events may be sent from now on. Not called if the plugin
    /// fails to start.
    fn started(&self, info: &PluginInfo);
    /// Answers an API call of the plugin (FR-19.32, FR-19.38 to FR-19.42). The plugin waits
    /// at most one second for it. Floats in the request are finite and plugin messages within
    /// the `MAX_DATA_*` caps; everything else is unchecked plugin input.
    fn api_request(&self, request: ApiRequest) -> ApiResponse;
    /// One line the plugin wrote with the API function `log`: control characters removed,
    /// cut and rate-limited as FR-19.37 demands.
    fn log(&self, line: &str);
    /// The helper is gone, called exactly once and last.
    fn exited(&self, outcome: &Outcome);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Starting,
    Running,
    Stopping { deadline: Instant },
    Exited,
}

/// A call the plugin has not returned from.
struct Pending {
    seq: u64,
    /// The kind of result the call comes back with, if any.
    expects: Option<ResultKind>,
    /// Who waits for the result; dropped unanswered if the helper ends first.
    reply: Option<SyncSender<Option<CallResult>>>,
}

struct State {
    phase: Phase,
    info: Option<PluginInfo>,
    outcome: Option<Outcome>,
    /// Calls the plugin has not returned from, oldest first.
    pending: VecDeque<Pending>,
    /// Since when the plugin has been working on the oldest pending call (or on its start).
    busy_since: Instant,
    next_seq: u64,
    last_heard: Instant,
    last_ping: Instant,
    ping_nonce: u64,
    log_window: Instant,
    log_lines: u32,
    dropped_log_lines: u64,
}

struct Shared {
    plugin_id: u32,
    /// The sandbox the helper was asked for.
    sandbox: Option<SandboxRequest>,
    pid: u32,
    timings: Timings,
    handler: Arc<dyn PluginHandler>,
    state: Mutex<State>,
    /// Held while the handler is told about the start or the end, so that `exited` is the
    /// last word.
    notify: Mutex<()>,
    outgoing: SyncSender<HostMessage>,
    child: Mutex<HelperChild>,
    closer: ChannelCloser,
    /// Hands the helper the audio exchange file open (#981).
    files: FilePass,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Untrusted text as one plain line of at most `max` characters.
fn plain_text(text: &str, max: usize) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// At most `max` bytes of `text`, cut at a character boundary. For texts that are data, not
/// shown, and must stay exactly as the plugin made them (positional context and identity).
fn capped(mut text: String, max: usize) -> String {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}

/// Checks what the helper cannot have sent if it follows the protocol: the floats it refuses
/// and the caps of plugin messages.
fn check_request(request: &ApiRequest) -> Result<(), &'static str> {
    match request {
        ApiRequest::SetMumbleSetting {
            value: SettingValue::Double(value),
            ..
        } if !value.is_finite() => Err("the helper sent a setting that is not a number"),
        ApiRequest::PlaySample { volume, .. } if !volume.is_finite() => {
            Err("the helper sent a volume that is not a number")
        }
        ApiRequest::SendData {
            users,
            data,
            data_id,
            ..
        } if users.len() > MAX_DATA_USERS
            || data.len() > MAX_DATA_BYTES
            || data_id.len() > MAX_DATA_ID_BYTES =>
        {
            Err("the helper sent plugin data beyond the limits")
        }
        _ => Ok(()),
    }
}

/// A call result as Mumcord may use it: texts capped (and the shown ones plain), parts that
/// do not belong to the answer dropped. Coordinates that are no finite numbers or an unknown
/// positional code break the protocol.
fn clean_result(result: CallResult) -> Result<CallResult, &'static str> {
    Ok(match result {
        CallResult::Handled(handled) => CallResult::Handled(handled),
        CallResult::PositionalInit {
            code,
            context_prefix,
        } => {
            if code > abi::PDEC_ERROR_PERM {
                return Err("the helper sent an unknown positional code");
            }
            CallResult::PositionalInit {
                code,
                context_prefix: context_prefix
                    .filter(|_| code == abi::PDEC_OK)
                    .map(|prefix| plain_text(&prefix, MAX_POSITIONAL_CONTEXT))
                    .map(|prefix| capped(prefix, MAX_POSITIONAL_CONTEXT))
                    .filter(|prefix| !prefix.is_empty()),
            }
        }
        CallResult::Positional(None) => CallResult::Positional(None),
        CallResult::Positional(Some(data)) => {
            if !data.is_finite() {
                return Err("the helper sent coordinates that are not numbers");
            }
            CallResult::Positional(Some(PositionalData {
                context: capped(data.context, MAX_POSITIONAL_CONTEXT),
                identity: capped(data.identity, MAX_POSITIONAL_IDENTITY),
                ..data
            }))
        }
        CallResult::Update { available, url } => CallResult::Update {
            available,
            url: url
                .filter(|_| available)
                .map(|url| plain_text(&url, MAX_UPDATE_URL_CHARS))
                .filter(|url| !url.is_empty()),
        },
        CallResult::Audio { lanes } => CallResult::Audio {
            lanes: lanes & crate::audio::ALL_LANES,
        },
    })
}

fn plugin_info(reported: ReportedInfo, sandbox: Option<SandboxLimits>) -> PluginInfo {
    PluginInfo {
        api_version: reported.api_version,
        name: plain_text(&reported.name, MAX_NAME_CHARS),
        version: reported.version,
        author: reported
            .author
            .map(|author| plain_text(&author, MAX_NAME_CHARS)),
        description: reported
            .description
            .map(|description| plain_text(&description, MAX_DESCRIPTION_CHARS)),
        features: reported.features,
        sandbox,
    }
}

impl Shared {
    /// Ends the helper for good. The first outcome counts; a helper that was asked to stop
    /// has stopped, however it went.
    fn finish(&self, outcome: Outcome) {
        let outcome = {
            let mut state = lock(&self.state);
            if state.outcome.is_some() {
                return;
            }
            let outcome = match state.phase {
                Phase::Stopping { .. } => Outcome::Stopped,
                _ => outcome,
            };
            state.phase = Phase::Exited;
            state.pending.clear();
            state.outcome = Some(outcome.clone());
            outcome
        };
        self.kill();
        tracing::info!(
            plugin_id = self.plugin_id,
            outcome = outcome.kind(),
            "Mumble plugin helper ended"
        );
        let _order = lock(&self.notify);
        self.handler.exited(&outcome);
    }

    fn kill(&self) {
        self.closer.close();
        if let Err(error) = lock(&self.child).kill() {
            tracing::warn!(plugin_id = self.plugin_id, %error, "could not end a Mumble plugin helper");
        }
    }

    /// Queues a message for the helper; never waits. Call with the state locked when the
    /// order relative to other messages matters.
    fn queue(&self, message: HostMessage) -> Result<(), TrySendError<HostMessage>> {
        self.outgoing.try_send(message)
    }

    fn call(&self, mut call: PluginCall, reply: Option<SyncSender<Option<CallResult>>>) -> bool {
        let sent = {
            let mut state = lock(&self.state);
            if state.phase != Phase::Running {
                return false;
            }
            if state.pending.len() >= MAX_QUEUED {
                Err(())
            } else {
                let seq = state.next_seq;
                state.next_seq += 1;
                if state.pending.is_empty() {
                    state.busy_since = Instant::now();
                }
                state.pending.push_back(Pending {
                    seq,
                    expects: call.result_kind(),
                    reply,
                });
                // Handed over before the call is queued, so it is waiting when the helper
                // reads the call. Without it the helper answers with no audio.
                if let PluginCall::StartAudio { path, file } = &mut call {
                    match self.files.send(path) {
                        Ok(handed_over) => *file = handed_over,
                        Err(error) => {
                            tracing::warn!(plugin_id = self.plugin_id, %error, "could not hand the shared audio file to a Mumble plugin helper");
                        }
                    }
                }
                self.queue(HostMessage::Call { seq, call }).map_err(|_| ())
            }
        };
        if sent.is_err() {
            self.finish(Outcome::NotResponding);
        }
        sent.is_ok()
    }

    fn protocol_error(&self, detail: &str) {
        self.finish(Outcome::ProtocolError {
            detail: detail.to_owned(),
        });
    }

    /// Handles one message of the helper. `false` ends the reading.
    fn receive(&self, message: HelperMessage) -> bool {
        lock(&self.state).last_heard = Instant::now();
        match message {
            HelperMessage::Ready {
                protocol,
                info,
                sandbox,
            } => {
                if protocol != PROTOCOL_VERSION || info.api_version.major != abi::API_VERSION.major
                {
                    self.protocol_error("the helper reported an unsupported version");
                    return false;
                }
                // A sandbox that was asked for must be confirmed; one that was not cannot be.
                if self.sandbox.is_some() != sandbox.is_some() {
                    self.protocol_error("the helper did not report the sandbox it was asked for");
                    return false;
                }
                let info = plugin_info(info, sandbox);
                let order = lock(&self.notify);
                let started = {
                    let mut state = lock(&self.state);
                    if state.info.is_some() {
                        None
                    } else {
                        state.info = Some(info.clone());
                        if state.phase == Phase::Starting {
                            state.phase = Phase::Running;
                        }
                        Some(state.phase == Phase::Running)
                    }
                };
                match started {
                    Some(true) => self.handler.started(&info),
                    // Asked to stop (or ended) before the start was through.
                    Some(false) => {}
                    None => {
                        drop(order);
                        self.protocol_error("the helper reported its start twice");
                        return false;
                    }
                }
            }
            HelperMessage::Failed(failure) => {
                if lock(&self.state).info.is_some() {
                    self.protocol_error("the helper reported a failed start after its start");
                } else {
                    self.finish(match failure {
                        StartFailure::Incompatible { api_version } => {
                            Outcome::Incompatible { api_version }
                        }
                        StartFailure::CannotLoad { detail } => Outcome::CannotLoad {
                            detail: plain_text(&detail, MAX_DETAIL_CHARS),
                        },
                        StartFailure::InitFailed { code } => Outcome::InitFailed { code },
                        StartFailure::Sandbox { detail } => Outcome::SandboxFailed {
                            detail: plain_text(&detail, MAX_DETAIL_CHARS),
                        },
                    });
                }
                return false;
            }
            HelperMessage::Done { seq, result } => {
                let pending = {
                    let mut state = lock(&self.state);
                    // The plugin works through its calls in order, so only the oldest can
                    // be done.
                    if state
                        .pending
                        .front()
                        .is_some_and(|pending| pending.seq == seq)
                    {
                        state.busy_since = Instant::now();
                        state.pending.pop_front()
                    } else if state.phase == Phase::Exited {
                        return true;
                    } else {
                        None
                    }
                };
                let Some(pending) = pending else {
                    self.protocol_error("the helper confirmed a call that was not open");
                    return false;
                };
                if result.as_ref().map(CallResult::kind) != pending.expects {
                    self.protocol_error("the helper answered a call with the wrong result");
                    return false;
                }
                let result = match result.map(clean_result).transpose() {
                    Ok(result) => result,
                    Err(detail) => {
                        self.protocol_error(detail);
                        return false;
                    }
                };
                if let Some(reply) = pending.reply {
                    // Whoever asked may have stopped waiting.
                    let _ = reply.try_send(result);
                }
            }
            HelperMessage::ApiRequest { id, request } => {
                if let Err(detail) = check_request(&request) {
                    self.protocol_error(detail);
                    return false;
                }
                let response = self.handler.api_request(request);
                if let Err(TrySendError::Full(_)) =
                    self.queue(HostMessage::ApiAnswer { id, response })
                {
                    self.finish(Outcome::NotResponding);
                    return false;
                }
            }
            HelperMessage::Log { line } => self.log(&line),
            HelperMessage::Pong { nonce } => {
                let sent = lock(&self.state).ping_nonce;
                if nonce == 0 || nonce > sent {
                    self.protocol_error("the helper answered a ping that was never sent");
                    return false;
                }
            }
        }
        true
    }

    fn log(&self, line: &str) {
        let allowed = {
            let mut state = lock(&self.state);
            let now = Instant::now();
            if now.duration_since(state.log_window) >= Duration::from_secs(1) {
                state.log_window = now;
                state.log_lines = 0;
            }
            state.log_lines = state.log_lines.saturating_add(1);
            if state.log_lines <= MAX_LOG_LINES_PER_SECOND {
                Ok(())
            } else {
                state.dropped_log_lines += 1;
                Err(state.dropped_log_lines)
            }
        };
        match allowed {
            Ok(()) => self.handler.log(&plain_text(line, MAX_LOG_LINE_CHARS)),
            // Slows the reading down, so a flooding helper is held back by its full
            // channel instead of keeping a processor of Mumcord busy.
            Err(dropped) if dropped % 10 == 0 => thread::sleep(Duration::from_millis(1)),
            Err(_) => {}
        }
    }

    fn read(&self, mut reader: Stream) {
        loop {
            match read_frame::<HelperMessage>(&mut reader, MAX_HELPER_FRAME) {
                Ok(message) => {
                    if !self.receive(message) {
                        return;
                    }
                }
                Err(ProtocolError::Closed | ProtocolError::Truncated | ProtocolError::Io(_)) => {
                    return self.finish(Outcome::Crashed);
                }
                Err(error @ (ProtocolError::TooLarge { .. } | ProtocolError::Malformed(_))) => {
                    return self.finish(Outcome::ProtocolError {
                        detail: plain_text(&error.to_string(), MAX_DETAIL_CHARS),
                    });
                }
            }
        }
    }

    /// One look of the watchdog. `false` once the helper is gone.
    fn watch(&self) -> bool {
        let now = Instant::now();
        let timings = &self.timings;
        let verdict = {
            let mut state = lock(&self.state);
            let silent = now.duration_since(state.last_heard) > timings.silence_timeout;
            let stuck = now.duration_since(state.busy_since) > timings.call_timeout;
            match state.phase {
                Phase::Exited => return false,
                Phase::Stopping { deadline } => (now >= deadline).then_some(Outcome::Stopped),
                Phase::Starting if stuck => Some(Outcome::NotResponding),
                Phase::Running if stuck && !state.pending.is_empty() => {
                    Some(Outcome::NotResponding)
                }
                _ if silent => Some(Outcome::NotResponding),
                _ => {
                    let interval = timings.ping_interval.min(timings.silence_timeout / 3);
                    if now.duration_since(state.last_ping) >= interval {
                        state.last_ping = now;
                        state.ping_nonce += 1;
                        let nonce = state.ping_nonce;
                        self.queue(HostMessage::Ping { nonce })
                            .err()
                            .map(|_| Outcome::NotResponding)
                    } else {
                        None
                    }
                }
            }
        };
        match verdict {
            Some(outcome) => {
                self.finish(outcome);
                false
            }
            None => true,
        }
    }
}

fn write(outgoing: &Receiver<HostMessage>, mut writer: Stream) {
    for message in outgoing {
        // A failed write means the helper is gone; the reading thread reports that.
        if write_frame(&mut writer, &message).is_err() {
            return;
        }
    }
}

/// One Mumble plugin running in its own helper process. Dropping it ends the helper at once.
pub struct PluginProcess {
    shared: Arc<Shared>,
}

impl PluginProcess {
    /// Starts the helper and, in it, the plugin. Returns as soon as the process runs;
    /// `handler.started` or `handler.exited` report how the plugin's start went.
    pub fn start(config: HelperConfig, handler: Arc<dyn PluginHandler>) -> io::Result<Self> {
        let HelperConfig {
            helper,
            library,
            plugin_id,
            deactivate_features,
            extra_env,
            sandbox,
            timings,
        } = config;
        let (mut child, channel) = spawn_helper(&helper, &helper_env(&extra_env))?;
        let closer = match channel.closer() {
            Ok(closer) => closer,
            Err(error) => {
                // Without the closer the helper cannot be supervised; it must not stay.
                if let Err(error) = child.kill() {
                    tracing::warn!(plugin_id, %error, "could not end a Mumble plugin helper");
                }
                return Err(error);
            }
        };
        let (outgoing, queued) = mpsc::sync_channel(MAX_QUEUED);
        let now = Instant::now();
        let shared = Arc::new(Shared {
            plugin_id,
            sandbox,
            pid: child.id(),
            timings,
            handler,
            state: Mutex::new(State {
                phase: Phase::Starting,
                info: None,
                outcome: None,
                pending: VecDeque::new(),
                busy_since: now,
                next_seq: 1,
                last_heard: now,
                last_ping: now,
                ping_nonce: 0,
                log_window: now,
                log_lines: 0,
                dropped_log_lines: 0,
            }),
            notify: Mutex::new(()),
            outgoing,
            child: Mutex::new(child),
            closer,
            files: channel.files,
        });
        let start = HostMessage::Start {
            protocol: PROTOCOL_VERSION,
            library,
            plugin_id,
            deactivate_features,
            sandbox,
        };
        let spawned = shared
            .queue(start)
            .map_err(|_| io::Error::other("the helper's queue is closed"))
            .and_then(|()| Self::spawn_threads(&shared, queued, channel.reader, channel.writer));
        if let Err(error) = spawned {
            lock(&shared.state).phase = Phase::Exited;
            shared.kill();
            return Err(error);
        }
        tracing::info!(plugin_id, "Mumble plugin helper started");
        Ok(Self { shared })
    }

    fn spawn_threads(
        shared: &Arc<Shared>,
        queued: Receiver<HostMessage>,
        reader: Stream,
        writer: Stream,
    ) -> io::Result<()> {
        let name = |role: &str| format!("mumble-plugin-{}-{role}", shared.plugin_id);
        thread::Builder::new()
            .name(name("write"))
            .spawn(move || write(&queued, writer))?;
        let reading = Arc::clone(shared);
        thread::Builder::new()
            .name(name("read"))
            .spawn(move || reading.read(reader))?;
        let watching = Arc::clone(shared);
        let timings = shared.timings;
        let tick = (timings
            .ping_interval
            .min(timings.call_timeout)
            .min(timings.silence_timeout)
            .min(timings.stop_grace)
            / 4)
        .clamp(Duration::from_millis(5), Duration::from_millis(250));
        thread::Builder::new().name(name("watch")).spawn(move || {
            while watching.watch() {
                thread::sleep(tick);
            }
        })?;
        Ok(())
    }

    /// Hands an event to the plugin; events reach it in the order of these calls. `false` if
    /// the plugin is not running (not started yet, stopping or gone). Never waits: a plugin
    /// that cannot keep up is ended as not responding.
    pub fn send_event(&self, event: PluginEvent) -> bool {
        self.shared.call(PluginCall::Event(event), None)
    }

    /// Hands any call to the plugin, in order with the events, and returns where its result
    /// arrives: `Some(result)` for a call with a result, `None` for one without, once the
    /// plugin returned. The receiver disconnects without a message if the helper ends first.
    /// `None` if the plugin is not running. Never waits.
    pub fn call_with_result(&self, call: PluginCall) -> Option<Receiver<Option<CallResult>>> {
        let (reply, result) = mpsc::sync_channel(1);
        self.shared.call(call, Some(reply)).then_some(result)
    }

    /// Tells the plugin that `abi::FEATURE_*` features were switched off (FR-19.28). `false`
    /// if the plugin is not running.
    pub fn deactivate_features(&self, features: u32) -> bool {
        self.shared
            .call(PluginCall::DeactivateFeatures { features }, None)
    }

    /// Asks the plugin to shut down and returns at once. The helper ends by itself or is
    /// ended after `Timings::stop_grace`; `handler.exited(Outcome::Stopped)` follows.
    pub fn stop(&self) {
        let mut state = lock(&self.shared.state);
        if matches!(state.phase, Phase::Starting | Phase::Running) {
            state.phase = Phase::Stopping {
                deadline: Instant::now() + self.shared.timings.stop_grace,
            };
            if self.shared.queue(HostMessage::Shutdown).is_err() {
                // The plugin is too far behind to even hear it; the deadline is now.
                state.phase = Phase::Stopping {
                    deadline: Instant::now(),
                };
            }
        }
    }

    /// What the plugin reported about itself, once it runs.
    pub fn info(&self) -> Option<PluginInfo> {
        lock(&self.shared.state).info.clone()
    }

    /// How the helper ended; `None` while it runs.
    pub fn outcome(&self) -> Option<Outcome> {
        lock(&self.shared.state).outcome.clone()
    }

    /// The helper's process id.
    pub fn pid(&self) -> u32 {
        self.shared.pid
    }

    /// How many log lines of the plugin were dropped by the rate limit (FR-19.37).
    pub fn dropped_log_lines(&self) -> u64 {
        lock(&self.shared.state).dropped_log_lines
    }
}

impl Drop for PluginProcess {
    fn drop(&mut self) {
        self.shared.finish(Outcome::Stopped);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reported_text_becomes_one_capped_plain_line() {
        let info = plugin_info(
            ReportedInfo {
                api_version: abi::API_VERSION.into(),
                name: format!("  <b>Na\u{0}me</b>\r\n\u{1b}[31m{}", "x".repeat(500)),
                version: None,
                author: Some("a".repeat(101)),
                description: Some("d".repeat(1001)),
                features: 0,
            },
            None,
        );
        assert!(info.name.starts_with("<b>Na me</b>   [31mxxx"));
        assert_eq!(info.name.chars().count(), MAX_NAME_CHARS - 2);
        assert_eq!(info.author.map(|a| a.len()), Some(MAX_NAME_CHARS));
        assert_eq!(
            info.description.map(|d| d.len()),
            Some(MAX_DESCRIPTION_CHARS)
        );
        assert_eq!(plain_text("ä\tö\u{7f}ü", 4), "ä ö");
    }

    #[test]
    fn outcomes_have_a_short_word_for_logs_without_plugin_text() {
        let text = || "secret".to_owned();
        let words: Vec<_> = [
            Outcome::Stopped,
            Outcome::Crashed,
            Outcome::NotResponding,
            Outcome::Incompatible {
                api_version: WireVersion {
                    major: 2,
                    minor: 0,
                    patch: 0,
                },
            },
            Outcome::CannotLoad { detail: text() },
            Outcome::InitFailed { code: 3 },
            Outcome::SandboxFailed { detail: text() },
            Outcome::ProtocolError { detail: text() },
        ]
        .iter()
        .map(Outcome::kind)
        .collect();
        assert_eq!(
            words,
            [
                "stopped",
                "crashed",
                "not responding",
                "incompatible",
                "cannot load",
                "init failed",
                "sandbox failed",
                "protocol error"
            ]
        );
    }
}
