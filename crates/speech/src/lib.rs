//! Read aloud (spec 22): hands plain text to the operating system's own speech service.
//!
//! One thin backend per system: Speech Dispatcher over its local socket on Linux and FreeBSD,
//! the WinRT `SpeechSynthesizer` on Windows and `AVSpeechSynthesizer` on macOS. Android and iOS
//! have none; there the app supplies the phone's voices with [`set_host_speech`]. Debug builds can
//! swap in a fake backend that records every utterance (section 8.6). The crate knows nothing
//! about chat: it speaks one utterance at a time and reports how it ended.
//!
//! All backend work runs on its own task (and, on Windows and macOS, its own thread). Every
//! call to the system has a timeout, so a hanging speech service can never block the caller.
//! Text, names and voices are never logged (FR-22.52).

mod fake;
mod host;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", target_os = "macos"))]
mod native;
mod screen_reader;
#[cfg(target_os = "windows")]
mod windows;

pub use host::{HostFuture, HostSpeech, clear_host_speech, set_host_speech};
pub use screen_reader::screen_reader_running;

use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot, watch};

/// Slowest and fastest speed in percent of the engine's normal rate (FR-22.27).
pub const MIN_SPEED_PERCENT: u16 = 50;
pub const MAX_SPEED_PERCENT: u16 = 200;
/// Loudest volume in percent (FR-22.28).
pub const MAX_VOLUME_PERCENT: u8 = 100;

/// How long one request to the system may take before the service counts as not answering.
const CALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
/// Longest time one utterance may take: 1,000 characters at half speed fit easily.
const SPEAK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(240);

/// One voice the system offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voice {
    /// The system's identifier, stored in the settings.
    pub id: String,
    /// Name to show, e.g. "Microsoft Zira".
    pub name: String,
    /// BCP 47 language tag such as "en-US"; empty when the system does not say.
    pub language: String,
}

/// Why speech cannot be used (section 5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unavailable {
    /// The speech service is not installed or cannot be started.
    NotInstalled,
    /// The service runs but offers no voice.
    NoVoice,
    /// The service stopped answering.
    NotResponding,
}

/// Result of an availability check.
pub type Availability = Result<Vec<Voice>, Unavailable>;

/// One plain-text utterance. The caller has already removed markup; no backend ever turns on
/// speech markup, so the text cannot change voice, speed or volume (FR-22.16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Utterance {
    pub text: String,
    /// `None` uses the system default voice.
    pub voice: Option<String>,
    /// 50–200, 100 being the engine's normal rate.
    pub speed_percent: u16,
    /// 0–100.
    pub volume_percent: u8,
}

impl Utterance {
    /// Speed as a factor of the normal rate, kept in range.
    pub fn speed(&self) -> f64 {
        f64::from(
            self.speed_percent
                .clamp(MIN_SPEED_PERCENT, MAX_SPEED_PERCENT),
        ) / 100.0
    }

    /// Volume as 0.0–1.0, kept in range.
    pub fn volume(&self) -> f64 {
        f64::from(self.volume_percent.min(MAX_VOLUME_PERCENT)) / 100.0
    }
}

/// How an utterance ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Spoken to the end.
    Finished,
    /// Stopped by [`Speech::stop`].
    Stopped,
    /// The service failed; the caller drops its queue (FR-22.49).
    Failed(Unavailable),
}

enum Command {
    Check(oneshot::Sender<Availability>),
    Speak(Utterance, oneshot::Sender<Outcome>),
}

/// Handle to the speech worker; cheap to clone. Nothing touches the system until the first
/// check or utterance (spec section 9, "Resources").
#[derive(Clone)]
pub struct Speech {
    commands: mpsc::UnboundedSender<Command>,
    stop: std::sync::Arc<watch::Sender<u64>>,
}

impl Speech {
    /// Starts the worker on `rt` with the voices of the application ([`set_host_speech`]) or else
    /// the backend of this system. A debug build with `MUMCORD_TEST_SPEECH` set uses the fake
    /// backend instead of both.
    pub fn new(rt: &Handle) -> Self {
        let backend = fake::Fake::from_env().map_or_else(Backend::system, Backend::Fake);
        Self::with_backend(rt, backend)
    }

    /// A worker with the fake backend recording into `fake` (tests).
    pub fn fake(rt: &Handle, fake: fake::Fake) -> Self {
        Self::with_backend(rt, Backend::Fake(fake))
    }

    fn with_backend(rt: &Handle, backend: Backend) -> Self {
        let (commands, rx) = mpsc::unbounded_channel();
        let (stop, stop_rx) = watch::channel(0);
        rt.spawn(run(backend, rx, stop_rx));
        Self {
            commands,
            stop: std::sync::Arc::new(stop),
        }
    }

    /// Asks the system which voices it offers; also starts the service where needed.
    pub async fn check(&self) -> Availability {
        let (tx, rx) = oneshot::channel();
        if self.commands.send(Command::Check(tx)).is_err() {
            return Err(Unavailable::NotResponding);
        }
        rx.await.unwrap_or(Err(Unavailable::NotResponding))
    }

    /// Speaks `utterance` and waits until it ended. Waits behind an utterance still speaking.
    pub async fn speak(&self, utterance: Utterance) -> Outcome {
        let (tx, rx) = oneshot::channel();
        if self.commands.send(Command::Speak(utterance, tx)).is_err() {
            return Outcome::Failed(Unavailable::NotResponding);
        }
        rx.await
            .unwrap_or(Outcome::Failed(Unavailable::NotResponding))
    }

    /// Stops the utterance being spoken, if any; it ends as [`Outcome::Stopped`].
    pub fn stop(&self) {
        self.stop.send_modify(|generation| *generation += 1);
    }
}

pub use fake::Fake;

/// The backend of this system, or the fake one.
enum Backend {
    Fake(fake::Fake),
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    Dispatcher(linux::Dispatcher),
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    Native(native::Native),
    /// A system without a speech backend.
    #[cfg(not(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "windows",
        target_os = "macos"
    )))]
    None,
}

impl Backend {
    fn system() -> Self {
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        return Self::Dispatcher(linux::Dispatcher::default());
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        return Self::Native(native::Native::default());
        #[cfg(not(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "windows",
            target_os = "macos"
        )))]
        return Self::None;
    }

    fn name(&self) -> &'static str {
        if self.host().is_some() {
            return "host";
        }
        match self {
            Self::Fake(_) => "fake",
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            Self::Dispatcher(_) => "speech-dispatcher",
            #[cfg(target_os = "windows")]
            Self::Native(_) => "winrt",
            #[cfg(target_os = "macos")]
            Self::Native(_) => "avspeech",
            #[cfg(not(any(
                target_os = "linux",
                target_os = "freebsd",
                target_os = "windows",
                target_os = "macos"
            )))]
            Self::None => "none",
        }
    }

    /// The application's voices, which go before the system's; tests keep the fake backend.
    fn host(&self) -> Option<std::sync::Arc<dyn HostSpeech>> {
        match self {
            Self::Fake(_) => None,
            _ => host::current(),
        }
    }

    async fn check(&mut self) -> Availability {
        if let Some(host) = self.host() {
            return host::check(&*host).await;
        }
        match self {
            Self::Fake(fake) => fake.check(),
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            Self::Dispatcher(d) => d.check().await,
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            Self::Native(n) => n.check().await,
            #[cfg(not(any(
                target_os = "linux",
                target_os = "freebsd",
                target_os = "windows",
                target_os = "macos"
            )))]
            Self::None => Err(Unavailable::NotInstalled),
        }
    }

    async fn speak(&mut self, utterance: &Utterance, stop: &mut watch::Receiver<u64>) -> Outcome {
        if let Some(host) = self.host() {
            return host::speak(&*host, utterance, stop).await;
        }
        match self {
            Self::Fake(fake) => fake.speak(utterance, stop).await,
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            Self::Dispatcher(d) => d.speak(utterance, stop).await,
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            Self::Native(n) => n.speak(utterance, stop).await,
            #[cfg(not(any(
                target_os = "linux",
                target_os = "freebsd",
                target_os = "windows",
                target_os = "macos"
            )))]
            Self::None => {
                let _ = (utterance, stop);
                Outcome::Failed(Unavailable::NotInstalled)
            }
        }
    }
}

async fn run(
    mut backend: Backend,
    mut commands: mpsc::UnboundedReceiver<Command>,
    mut stop: watch::Receiver<u64>,
) {
    tracing::debug!(backend = backend.name(), "speech worker started");
    while let Some(command) = commands.recv().await {
        match command {
            Command::Check(reply) => {
                let availability = backend.check().await;
                if let Err(reason) = availability {
                    tracing::info!(backend = backend.name(), ?reason, "speech is not available");
                }
                let _ = reply.send(availability);
            }
            Command::Speak(utterance, reply) => {
                // A stop that arrived before this utterance does not end it.
                stop.mark_unchanged();
                let outcome = backend.speak(&utterance, &mut stop).await;
                if let Outcome::Failed(reason) = outcome {
                    tracing::warn!(backend = backend.name(), ?reason, "speaking failed");
                }
                let _ = reply.send(outcome);
            }
        }
    }
}

/// Runs one call to the system with [`CALL_TIMEOUT`]; a timeout counts as not answering.
async fn timed<T>(call: impl Future<Output = Result<T, Unavailable>>) -> Result<T, Unavailable> {
    tokio::time::timeout(CALL_TIMEOUT, call)
        .await
        .unwrap_or(Err(Unavailable::NotResponding))
}

/// Sorts voices by language, then name (FR-22.24).
fn sorted(mut voices: Vec<Voice>) -> Vec<Voice> {
    voices.sort_by(|a, b| {
        a.language
            .cmp(&b.language)
            .then_with(|| a.name.cmp(&b.name))
    });
    voices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_and_volume_stay_in_range() {
        let u = |speed_percent, volume_percent| Utterance {
            text: String::new(),
            voice: None,
            speed_percent,
            volume_percent,
        };
        assert!((u(100, 70).speed() - 1.0).abs() < f64::EPSILON);
        assert!((u(10, 70).speed() - 0.5).abs() < f64::EPSILON);
        assert!((u(900, 70).speed() - 2.0).abs() < f64::EPSILON);
        assert!((u(100, 250).volume() - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn voices_are_sorted_by_language_then_name() {
        let v = |name: &str, language: &str| Voice {
            id: name.into(),
            name: name.into(),
            language: language.into(),
        };
        let got = sorted(vec![v("B", "en-US"), v("Z", "de-DE"), v("A", "en-US")]);
        let names: Vec<_> = got.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(names, ["Z", "A", "B"]);
    }

    #[test]
    fn a_gone_worker_reports_not_responding() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        let speech = Speech::fake(
            rt.handle(),
            fake::Fake::new("unused".into(), std::time::Duration::ZERO, None),
        );
        // The worker task dies with its runtime, closing the command channel.
        drop(rt);
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        rt.block_on(async {
            assert_eq!(speech.check().await, Err(Unavailable::NotResponding));
            let utterance = Utterance {
                text: "x".into(),
                voice: None,
                speed_percent: 100,
                volume_percent: 50,
            };
            assert_eq!(
                speech.speak(utterance).await,
                Outcome::Failed(Unavailable::NotResponding)
            );
        });
    }
}
