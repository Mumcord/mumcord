//! Speech supplied by the application the engine runs in, for systems whose speech service only
//! the app itself can reach (Android and iOS).

use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::watch;

use crate::{Availability, Outcome, SPEAK_TIMEOUT, Unavailable, Utterance, sorted, timed};

/// What a [`HostSpeech`] call returns: a boxed future the speech worker waits for.
pub type HostFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// The phone's voices, see [`set_host_speech`].
///
/// No method may block the thread it is called on. The text is private: it may only go to the
/// system's speech service on this device and never into a log.
pub trait HostSpeech: Send + Sync + 'static {
    /// The installed voices, in any order; only those that work offline. An empty list counts as
    /// [`Unavailable::NoVoice`]. An answer that takes longer than five seconds counts as
    /// [`Unavailable::NotResponding`].
    fn voices(&self) -> HostFuture<Availability>;

    /// Speaks one utterance as plain text, never as speech markup. Resolves to `Ok` once it was
    /// spoken to the end and to the reason when it failed. The next utterance only comes after
    /// this one ended or was stopped. Without a voice the system default is used, which must
    /// work offline too.
    fn speak(&self, utterance: Utterance) -> HostFuture<Result<(), Unavailable>>;

    /// Silences the utterance being spoken at once. Its future is dropped without waiting for
    /// it, so a late report about that utterance must not end the next one.
    fn stop(&self);
}

/// One for the whole process, like the voices it stands for: they belong to the device.
static HOST: Mutex<Option<Arc<dyn HostSpeech>>> = Mutex::new(None);

/// Lets the application the engine runs in speak in place of the system backend.
///
/// Set it before the engine starts: read aloud asks for the voices at start when it is on. Set
/// later, it is used from the next check or utterance on. A host set earlier is replaced.
pub fn set_host_speech(host: impl HostSpeech) {
    *slot() = Some(Arc::new(host));
}

/// Removes the host set with [`set_host_speech`]; the system backend is used again, where there
/// is one.
pub fn clear_host_speech() {
    *slot() = None;
}

fn slot() -> std::sync::MutexGuard<'static, Option<Arc<dyn HostSpeech>>> {
    HOST.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn current() -> Option<Arc<dyn HostSpeech>> {
    slot().clone()
}

pub(crate) async fn check(host: &dyn HostSpeech) -> Availability {
    let voices = timed(host.voices()).await?;
    if voices.is_empty() {
        return Err(Unavailable::NoVoice);
    }
    Ok(sorted(voices))
}

pub(crate) async fn speak(
    host: &dyn HostSpeech,
    utterance: &Utterance,
    stop: &mut watch::Receiver<u64>,
) -> Outcome {
    let speaking = tokio::time::timeout(SPEAK_TIMEOUT, host.speak(utterance.clone()));
    let ended = tokio::select! {
        ended = speaking => ended,
        // Also when the last handle is gone: nobody could stop the speech any more.
        _ = stop.changed() => {
            host.stop();
            return Outcome::Stopped;
        }
    };
    match ended {
        Ok(Ok(())) => Outcome::Finished,
        Ok(Err(reason)) => Outcome::Failed(reason),
        Err(_) => {
            host.stop();
            Outcome::Failed(Unavailable::NotResponding)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{Speech, Voice};

    /// The host is one per process, so the tests that set it take turns.
    static ALONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[derive(Clone)]
    struct Phone {
        voices: Availability,
        /// How long an utterance takes and how it ends.
        speaks: (Duration, Result<(), Unavailable>),
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl Phone {
        fn new(speak_ms: u64) -> Self {
            Self {
                voices: Ok(vec![voice("b", "en-US"), voice("a", "de-DE")]),
                speaks: (Duration::from_millis(speak_ms), Ok(())),
                calls: Arc::default(),
            }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().expect("calls").clone()
        }
    }

    impl HostSpeech for Phone {
        fn voices(&self) -> HostFuture<Availability> {
            let voices = self.voices.clone();
            Box::pin(async move { voices })
        }

        fn speak(&self, utterance: Utterance) -> HostFuture<Result<(), Unavailable>> {
            self.calls.lock().expect("calls").push(utterance.text);
            let (time, end) = self.speaks;
            Box::pin(async move {
                tokio::time::sleep(time).await;
                end
            })
        }

        fn stop(&self) {
            self.calls.lock().expect("calls").push("<stop>".into());
        }
    }

    fn voice(id: &str, language: &str) -> Voice {
        Voice {
            id: id.into(),
            name: id.into(),
            language: language.into(),
        }
    }

    fn utterance(text: &str) -> Utterance {
        Utterance {
            text: text.into(),
            voice: None,
            speed_percent: 100,
            volume_percent: 70,
        }
    }

    fn speech(phone: &Phone) -> Speech {
        set_host_speech(phone.clone());
        Speech::new(&tokio::runtime::Handle::current())
    }

    #[tokio::test(start_paused = true)]
    async fn the_hosts_voices_are_sorted_and_speak() {
        let _alone = ALONE.lock().await;
        let phone = Phone::new(10);
        let speech = speech(&phone);
        let voices = speech.check().await.expect("voices");
        assert_eq!(voices, [voice("a", "de-DE"), voice("b", "en-US")]);
        assert_eq!(speech.speak(utterance("one")).await, Outcome::Finished);
        assert_eq!(speech.speak(utterance("two")).await, Outcome::Finished);
        assert_eq!(phone.calls(), ["one", "two"]);
        clear_host_speech();
        assert!(current().is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn stopping_silences_the_host_and_the_next_utterance_follows() {
        let _alone = ALONE.lock().await;
        let phone = Phone::new(1_000);
        let speech = speech(&phone);
        let (outcome, ()) = tokio::join!(speech.speak(utterance("long")), async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            speech.stop();
        });
        assert_eq!(outcome, Outcome::Stopped);
        assert_eq!(speech.speak(utterance("next")).await, Outcome::Finished);
        assert_eq!(phone.calls(), ["long", "<stop>", "next"]);
        clear_host_speech();
    }

    #[tokio::test(start_paused = true)]
    async fn a_host_without_voices_or_that_fails_says_why() {
        let _alone = ALONE.lock().await;
        let mut phone = Phone::new(10);
        phone.voices = Ok(Vec::new());
        phone.speaks.1 = Err(Unavailable::NotInstalled);
        let failing = speech(&phone);
        assert_eq!(failing.check().await, Err(Unavailable::NoVoice));
        assert_eq!(
            failing.speak(utterance("x")).await,
            Outcome::Failed(Unavailable::NotInstalled)
        );

        // A host that never reports the end is silenced and given up on.
        let hanging = Phone::new(3_600_000);
        let speech = speech(&hanging);
        assert_eq!(
            speech.speak(utterance("x")).await,
            Outcome::Failed(Unavailable::NotResponding)
        );
        assert_eq!(hanging.calls(), ["x", "<stop>"]);
        clear_host_speech();
    }

    #[tokio::test(start_paused = true)]
    async fn the_test_backend_ignores_the_host() {
        let _alone = ALONE.lock().await;
        let phone = Phone::new(10);
        set_host_speech(phone.clone());
        let dir = tempfile::tempdir().expect("dir");
        let speech = Speech::fake(
            &tokio::runtime::Handle::current(),
            crate::Fake::new(dir.path().join("log"), Duration::ZERO, None),
        );
        assert_eq!(speech.speak(utterance("x")).await, Outcome::Finished);
        assert!(phone.calls().is_empty());
        clear_host_speech();
    }
}
