//! Read aloud (spec 22): the reader that speaks new messages with the system's voices.
//!
//! The UI decides *which* message is read and builds its translated line; the reader owns the
//! queue and every rule about *when*: the main switch, Do Not Disturb, deafen, the queue
//! limits and the flood rules (sections 4.7, 4.8). It also enforces the hard text limits a
//! second time, because the text comes from the network. Speaking itself happens in the
//! `mumcord-speech` worker, never on the audio thread. No text or name is ever logged.

pub mod queue;
pub mod text;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// For an application that supplies the voices itself (Android and iOS), see
/// [`set_host_speech`].
pub use mumcord_speech::{
    Availability, HostFuture, HostSpeech, Unavailable, Utterance, Voice, clear_host_speech,
    set_host_speech,
};
use mumcord_speech::{Outcome, Speech};
use mumcord_store::{ReadAloudSettings, ServerId};
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::time::Instant;

use queue::{Dropped, Item, Queue};

/// After the speech service failed, new items are dropped for this long before the next try
/// (FR-22.49).
const RETRY_AFTER: Duration = Duration::from_secs(60);

/// Whether the system can speak (section 5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReadAloudAvailability {
    /// Not checked yet: read aloud was never turned on and the card never opened.
    #[default]
    Unknown,
    Available,
    /// Speech Dispatcher (or the system's service) is missing or cannot be started.
    NotInstalled,
    /// The service runs but has no voice.
    NoVoice,
    /// The service stopped answering; the next item tries again (FR-22.49).
    NotResponding,
}

impl From<Unavailable> for ReadAloudAvailability {
    fn from(reason: Unavailable) -> Self {
        match reason {
            Unavailable::NotInstalled => Self::NotInstalled,
            Unavailable::NoVoice => Self::NoVoice,
            Unavailable::NotResponding => Self::NotResponding,
        }
    }
}

/// Why read aloud is on but quiet (FR-22.50).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadAloudSilenced {
    DoNotDisturb,
    Deafened,
}

/// What the UI shows about the reader.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReadAloudStatus {
    pub availability: ReadAloudAvailability,
    /// Set while read aloud is on but silent for a reason.
    pub silenced: Option<ReadAloudSilenced>,
    /// The key of the chat message being spoken; `None` for events and while quiet.
    pub speaking: Option<String>,
    /// The keys of the items waiting, in the order they will be spoken (section 5.3); `None`
    /// for events, which the chat does not mark but counts.
    pub waiting: Vec<Option<String>>,
}

/// One item the UI wants read: the finished, translated line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReadAloudItem {
    pub server: Option<ServerId>,
    /// Who sent it (a stable key such as the certificate hash), for the per-person rules.
    pub sender: Option<String>,
    /// Names contained in `line` (sender, channel), limited to 32 characters again here.
    pub names: Vec<String>,
    pub line: String,
    /// The UI's key of the chat message, reported back while it waits or is spoken.
    pub id: Option<String>,
    /// Joins and leaves carry the translated burst line that replaces them (FR-22.34).
    pub burst: Option<String>,
}

/// Why [`ReadAloud::say`] did not queue an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotRead {
    Off,
    Silenced,
    Unavailable,
    Empty,
    Dropped(Dropped),
}

struct State {
    settings: ReadAloudSettings,
    do_not_disturb: bool,
    deafened: bool,
    queue: Queue,
    /// The sample sentence of the Test button; it goes before everything else.
    test: Option<String>,
    availability: ReadAloudAvailability,
    voices: Vec<Voice>,
    failed_at: Option<Instant>,
    /// The key of the chat message being spoken.
    speaking: Option<String>,
}

impl State {
    fn status(&self) -> ReadAloudStatus {
        let silenced = if !self.settings.enabled {
            None
        } else if self.do_not_disturb {
            Some(ReadAloudSilenced::DoNotDisturb)
        } else if self.deafened {
            Some(ReadAloudSilenced::Deafened)
        } else {
            None
        };
        ReadAloudStatus {
            availability: self.availability,
            silenced,
            speaking: self.speaking.clone(),
            waiting: self.queue.waiting_ids(),
        }
    }

    fn utterance(&self, text: String) -> Utterance {
        // A stored voice the system no longer offers falls back to the default (FR-22.26).
        let voice = self
            .settings
            .voice
            .clone()
            .filter(|id| self.voices.iter().any(|v| &v.id == id));
        Utterance {
            text,
            voice,
            speed_percent: self.settings.speed_percent,
            volume_percent: self.settings.volume_percent,
        }
    }
}

/// The reader; one per app.
pub struct ReadAloud {
    speech: Speech,
    state: Mutex<State>,
    wake: Arc<Notify>,
    publish: Box<dyn Fn(ReadAloudStatus) + Send + Sync>,
}

impl ReadAloud {
    /// Starts the reader on `rt`. `publish` receives every change of the status.
    pub fn new(
        rt: &Handle,
        speech: Speech,
        settings: ReadAloudSettings,
        publish: impl Fn(ReadAloudStatus) + Send + Sync + 'static,
    ) -> Arc<Self> {
        let enabled = settings.enabled;
        let reader = Arc::new(Self {
            speech,
            state: Mutex::new(State {
                settings,
                do_not_disturb: false,
                deafened: false,
                queue: Queue::default(),
                test: None,
                availability: ReadAloudAvailability::Unknown,
                voices: Vec::new(),
                failed_at: None,
                speaking: None,
            }),
            wake: Arc::new(Notify::new()),
            publish: Box::new(publish),
        });
        rt.spawn(drive(Arc::downgrade(&reader)));
        if enabled {
            reader.check_in_background(rt);
        }
        reader
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `change` and tells the UI when the status changed.
    fn update<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let (result, before, after) = {
            let mut state = self.state();
            let before = state.status();
            let result = change(&mut state);
            (result, before, state.status())
        };
        if before != after {
            (self.publish)(after);
        }
        result
    }

    pub fn status(&self) -> ReadAloudStatus {
        self.state().status()
    }

    /// Asks the system which voices it has (card opened, "Check again", turned on).
    pub async fn check(&self) -> (ReadAloudStatus, Vec<Voice>) {
        let result = self.speech.check().await;
        self.update(|state| {
            match result {
                Ok(voices) => {
                    state.availability = ReadAloudAvailability::Available;
                    state.voices = voices;
                    state.failed_at = None;
                }
                Err(reason) => {
                    state.availability = reason.into();
                    state.voices.clear();
                    state.queue.clear();
                }
            }
            (state.status(), state.voices.clone())
        })
    }

    fn check_in_background(self: &Arc<Self>, rt: &Handle) {
        let reader = Arc::downgrade(self);
        rt.spawn(async move {
            if let Some(reader) = reader.upgrade() {
                reader.check().await;
            }
        });
    }

    /// New settings: turning read aloud off stops speech and empties the queue (FR-22.3);
    /// turning it on checks availability (FR-22.48).
    pub fn apply_settings(self: &Arc<Self>, rt: &Handle, settings: &ReadAloudSettings) {
        let turned_on = self.update(|state| {
            let was_on = state.settings.enabled;
            state.settings = settings.clone();
            if !settings.enabled {
                state.queue.clear();
            }
            !was_on && settings.enabled
        });
        if !settings.enabled {
            self.speech.stop();
        }
        if turned_on {
            self.check_in_background(rt);
        }
    }

    /// Do Not Disturb silences read aloud completely (FR-22.39).
    pub fn set_do_not_disturb(&self, on: bool) {
        self.silence(|state| std::mem::replace(&mut state.do_not_disturb, on) != on && on);
    }

    /// Deafened means quiet (FR-22.40). Called for every event, so it only acts on a change.
    pub fn set_deafened(&self, on: bool) {
        if self.state().deafened == on {
            return;
        }
        self.silence(|state| std::mem::replace(&mut state.deafened, on) != on && on);
    }

    /// Applies `change`; when it returns true, speech stops and the queue is emptied.
    fn silence(&self, change: impl FnOnce(&mut State) -> bool) {
        let stop = self.update(|state| {
            let stop = change(state);
            if stop {
                state.queue.clear();
            }
            stop
        });
        if stop {
            self.speech.stop();
        }
    }

    /// Stops speaking and empties the queue; read aloud stays on (FR-22.36).
    pub fn stop_all(&self) {
        self.update(|state| state.queue.clear());
        self.speech.stop();
    }

    /// Stops the item being spoken; the next one follows (FR-22.36).
    pub fn skip(&self) {
        self.speech.stop();
    }

    /// A server disconnected: its waiting items go (FR-22.37).
    pub fn forget_server(&self, server: ServerId) {
        self.update(|state| state.queue.forget_server(server));
    }

    /// Queues one line, or says why it is not read.
    pub fn say(&self, item: ReadAloudItem) -> Result<(), NotRead> {
        let names: Vec<&str> = item.names.iter().map(String::as_str).collect();
        let line = text::line(&item.line, &names);
        let now = Instant::now();
        let result = self.update(|state| {
            if !state.settings.enabled {
                return Err(NotRead::Off);
            }
            if state.status().silenced.is_some() {
                return Err(NotRead::Silenced);
            }
            match state.availability {
                ReadAloudAvailability::NotInstalled | ReadAloudAvailability::NoVoice => {
                    return Err(NotRead::Unavailable);
                }
                ReadAloudAvailability::NotResponding
                    if state
                        .failed_at
                        .is_some_and(|at| now.saturating_duration_since(at) < RETRY_AFTER) =>
                {
                    return Err(NotRead::Unavailable);
                }
                _ => {}
            }
            if line.is_empty() {
                return Err(NotRead::Empty);
            }
            let dropped = state
                .queue
                .push(Item {
                    server: item.server,
                    sender: item.sender,
                    line,
                    arrived: now,
                    id: item.id,
                    burst: item.burst.map(|burst| text::line(&burst, &[])),
                })
                .map_err(NotRead::Dropped)?;
            if dropped.is_some() {
                tracing::debug!(reason = ?Dropped::QueueFull, "read-aloud item dropped");
            }
            Ok(())
        });
        match result {
            Ok(()) => self.wake.notify_one(),
            // A merged join still wakes the reader up: nothing new to speak, nothing lost.
            Err(NotRead::Dropped(Dropped::Burst)) => {}
            Err(NotRead::Dropped(reason)) => {
                tracing::debug!(?reason, "read-aloud item dropped");
            }
            Err(_) => {}
        }
        result
    }

    /// "Test": speaks the sample sentence now, replacing what is being spoken. Works while
    /// off, during Do Not Disturb and while deafened: it is the user's own action (FR-22.29).
    pub fn test(&self, line: &str) {
        let line = text::line(line, &[]);
        if line.is_empty() {
            return;
        }
        self.state().test = Some(line);
        self.speech.stop();
        self.wake.notify_one();
    }

    /// The next utterance, or `None` when there is nothing to speak now. It also tells the UI
    /// which message is spoken now, so the mark moves without a gap between two items.
    fn next(&self) -> Option<Utterance> {
        self.update(|state| {
            state.speaking = None;
            if let Some(test) = state.test.take() {
                return Some(state.utterance(test));
            }
            if !state.settings.enabled || state.status().silenced.is_some() {
                return None;
            }
            let (item, too_old) = state.queue.next(Instant::now());
            if too_old > 0 {
                tracing::debug!(count = too_old, reason = ?Dropped::TooOld, "read-aloud items dropped");
            }
            let item = item?;
            state.speaking = item.id;
            Some(state.utterance(item.line))
        })
    }

    fn finished(&self, outcome: Outcome) {
        self.update(|state| match outcome {
            Outcome::Failed(reason) => {
                state.queue.clear();
                state.availability = reason.into();
                state.failed_at = Some(Instant::now());
            }
            Outcome::Finished | Outcome::Stopped => {
                if state.availability == ReadAloudAvailability::NotResponding {
                    state.availability = ReadAloudAvailability::Available;
                    state.failed_at = None;
                }
            }
        });
    }
}

/// Speaks one item after the other until the reader is gone.
async fn drive(reader: std::sync::Weak<ReadAloud>) {
    loop {
        let Some(strong) = reader.upgrade() else {
            return;
        };
        match strong.next() {
            Some(utterance) => {
                let speech = strong.speech.clone();
                drop(strong);
                let outcome = speech.speak(utterance).await;
                match reader.upgrade() {
                    Some(strong) => strong.finished(outcome),
                    None => return,
                }
            }
            None => {
                let wake = strong.wake.clone();
                drop(strong);
                wake.notified().await;
            }
        }
    }
}

#[cfg(test)]
mod tests;
