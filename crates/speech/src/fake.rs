//! Fake backend for automatic tests (spec 22 section 8.6): records every utterance in a file
//! instead of speaking it.
//!
//! `MUMCORD_TEST_SPEECH=<file>` chooses it; each utterance becomes one line
//! `<outcome>\t<voice or ->\t<speed %>\t<volume %>\t<text>` once it ended, the outcome being
//! `finished`, `stopped` or `failed`. `MUMCORD_TEST_SPEECH_MS` is how long one utterance
//! "speaks" (default 50 ms), so tests can fill the queue. `MUMCORD_TEST_SPEECH_STATE=<file>`
//! names a file that is read on every check: `not_installed`, `no_voice` or `not_responding`
//! make the fake report that state; a missing file or any other content means available.
//! Release builds ignore all three variables.

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use tokio::sync::watch;

use crate::{Availability, Outcome, Unavailable, Utterance, Voice};

const DEFAULT_SPEAK_TIME: Duration = Duration::from_millis(50);

/// The fake speech backend.
#[derive(Debug, Clone)]
pub struct Fake {
    record: PathBuf,
    speak_time: Duration,
    state: Option<PathBuf>,
}

impl Fake {
    /// A fake that appends its utterances to `record`, speaks each for `speak_time` and reads
    /// its availability from `state`.
    pub fn new(record: PathBuf, speak_time: Duration, state: Option<PathBuf>) -> Self {
        Self {
            record,
            speak_time,
            state,
        }
    }

    /// The fake chosen by the environment, only in debug builds.
    pub(crate) fn from_env() -> Option<Self> {
        if !cfg!(debug_assertions) {
            return None;
        }
        let fake = Self::from_settings(
            std::env::var_os("MUMCORD_TEST_SPEECH"),
            std::env::var("MUMCORD_TEST_SPEECH_MS").ok().as_deref(),
            std::env::var_os("MUMCORD_TEST_SPEECH_STATE"),
        )?;
        tracing::info!("using the fake speech backend (test hook)");
        Some(fake)
    }

    /// The fake for the three test-hook settings; no record file means no fake.
    fn from_settings(
        record: Option<std::ffi::OsString>,
        speak_ms: Option<&str>,
        state: Option<std::ffi::OsString>,
    ) -> Option<Self> {
        let record = record.filter(|v| !v.is_empty())?;
        let speak_time = speak_ms
            .and_then(|v| v.parse().ok())
            .map_or(DEFAULT_SPEAK_TIME, Duration::from_millis);
        let state = state.filter(|v| !v.is_empty()).map(PathBuf::from);
        Some(Self::new(PathBuf::from(record), speak_time, state))
    }

    /// The voices the fake offers.
    pub fn voices() -> Vec<Voice> {
        vec![
            Voice {
                id: "fake-de".into(),
                name: "Fake German".into(),
                language: "de-DE".into(),
            },
            Voice {
                id: "fake-en".into(),
                name: "Fake English".into(),
                language: "en-US".into(),
            },
        ]
    }

    fn state(&self) -> Option<Unavailable> {
        let content = std::fs::read_to_string(self.state.as_ref()?).ok()?;
        match content.trim() {
            "not_installed" => Some(Unavailable::NotInstalled),
            "no_voice" => Some(Unavailable::NoVoice),
            "not_responding" => Some(Unavailable::NotResponding),
            _ => None,
        }
    }

    pub(crate) fn check(&self) -> Availability {
        match self.state() {
            Some(reason) => Err(reason),
            None => Ok(Self::voices()),
        }
    }

    pub(crate) async fn speak(
        &self,
        utterance: &Utterance,
        stop: &mut watch::Receiver<u64>,
    ) -> Outcome {
        let outcome = if let Some(reason) = self.state() {
            Outcome::Failed(reason)
        } else {
            tokio::select! {
                () = tokio::time::sleep(self.speak_time) => Outcome::Finished,
                // A dropped handle (the app quits) stops as well.
                _ = stop.changed() => Outcome::Stopped,
            }
        };
        self.record(utterance, outcome);
        outcome
    }

    fn record(&self, utterance: &Utterance, outcome: Outcome) {
        let outcome = match outcome {
            Outcome::Finished => "finished",
            Outcome::Stopped => "stopped",
            Outcome::Failed(_) => "failed",
        };
        let line = format!(
            "{outcome}\t{}\t{}\t{}\t{}\n",
            utterance.voice.as_deref().unwrap_or("-"),
            utterance.speed_percent,
            utterance.volume_percent,
            utterance.text.replace(['\n', '\t'], " "),
        );
        let written = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.record)
            .and_then(|mut file| file.write_all(line.as_bytes()));
        if let Err(error) = written {
            tracing::warn!(%error, "the fake speech backend could not record");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Speech;

    fn utterance(text: &str) -> Utterance {
        Utterance {
            text: text.into(),
            voice: Some("fake-en".into()),
            speed_percent: 150,
            volume_percent: 40,
        }
    }

    #[tokio::test]
    async fn records_each_utterance_with_its_voice_speed_and_volume() {
        let dir = tempfile::tempdir().expect("dir");
        let record = dir.path().join("speech.log");
        let speech = Speech::fake(
            &tokio::runtime::Handle::current(),
            Fake::new(record.clone(), Duration::from_millis(1), None),
        );
        assert_eq!(speech.check().await, Ok(Fake::voices()));
        assert_eq!(speech.speak(utterance("Alex: hi")).await, Outcome::Finished);
        let log = std::fs::read_to_string(&record).expect("log");
        assert_eq!(log, "finished\tfake-en\t150\t40\tAlex: hi\n");
    }

    #[tokio::test]
    async fn stop_ends_the_utterance_being_spoken() {
        let dir = tempfile::tempdir().expect("dir");
        let record = dir.path().join("speech.log");
        let speech = Speech::fake(
            &tokio::runtime::Handle::current(),
            Fake::new(record.clone(), Duration::from_secs(30), None),
        );
        let speaking = tokio::spawn({
            let speech = speech.clone();
            async move { speech.speak(utterance("long")).await }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        speech.stop();
        assert_eq!(speaking.await.expect("join"), Outcome::Stopped);
        let log = std::fs::read_to_string(&record).expect("log");
        assert!(log.starts_with("stopped\t"));
    }

    #[tokio::test]
    async fn a_stop_before_speaking_does_not_end_the_next_utterance() {
        let dir = tempfile::tempdir().expect("dir");
        let speech = Speech::fake(
            &tokio::runtime::Handle::current(),
            Fake::new(dir.path().join("s.log"), Duration::from_millis(1), None),
        );
        speech.stop();
        assert_eq!(speech.speak(utterance("x")).await, Outcome::Finished);
    }

    #[tokio::test]
    async fn the_state_file_reports_unavailable_states() {
        let dir = tempfile::tempdir().expect("dir");
        let state = dir.path().join("state");
        let speech = Speech::fake(
            &tokio::runtime::Handle::current(),
            Fake::new(
                dir.path().join("s.log"),
                Duration::from_millis(1),
                Some(state.clone()),
            ),
        );
        std::fs::write(&state, "not_installed").expect("write");
        assert_eq!(speech.check().await, Err(Unavailable::NotInstalled));
        std::fs::write(&state, "no_voice\n").expect("write");
        assert_eq!(speech.check().await, Err(Unavailable::NoVoice));
        std::fs::remove_file(&state).expect("remove");
        assert!(speech.check().await.is_ok());
    }

    #[test]
    fn the_test_hook_settings_build_the_fake() {
        assert!(Fake::from_settings(None, None, None).is_none());
        assert!(Fake::from_settings(Some("".into()), None, None).is_none());
        let fake = Fake::from_settings(Some("rec.log".into()), Some("7"), Some("st".into()))
            .expect("fake");
        assert_eq!(fake.record, PathBuf::from("rec.log"));
        assert_eq!(fake.speak_time, Duration::from_millis(7));
        assert_eq!(fake.state, Some(PathBuf::from("st")));
        let fake = Fake::from_settings(Some("rec.log".into()), Some("soon"), Some("".into()))
            .expect("fake");
        assert_eq!(fake.speak_time, DEFAULT_SPEAK_TIME);
        assert_eq!(fake.state, None);
    }

    #[tokio::test]
    async fn every_state_fails_the_utterance_and_is_recorded() {
        let dir = tempfile::tempdir().expect("dir");
        let state = dir.path().join("state");
        let record = dir.path().join("s.log");
        let speech = Speech::fake(
            &tokio::runtime::Handle::current(),
            Fake::new(
                record.clone(),
                Duration::from_millis(1),
                Some(state.clone()),
            ),
        );
        std::fs::write(&state, "not_responding").expect("write");
        assert_eq!(speech.check().await, Err(Unavailable::NotResponding));
        let plain = Utterance {
            text: "a\tb\nc".into(),
            voice: None,
            speed_percent: 100,
            volume_percent: 70,
        };
        assert_eq!(
            speech.speak(plain).await,
            Outcome::Failed(Unavailable::NotResponding)
        );
        assert_eq!(
            std::fs::read_to_string(&record).expect("log"),
            "failed\t-\t100\t70\ta b c\n"
        );
        std::fs::write(&state, "something else").expect("write");
        assert!(speech.check().await.is_ok());
    }

    #[tokio::test]
    async fn an_unwritable_record_does_not_change_the_outcome() {
        let dir = tempfile::tempdir().expect("dir");
        let speech = Speech::fake(
            &tokio::runtime::Handle::current(),
            Fake::new(
                dir.path().join("missing/dir/s.log"),
                Duration::from_millis(1),
                None,
            ),
        );
        assert_eq!(speech.speak(utterance("x")).await, Outcome::Finished);
    }

    #[tokio::test]
    async fn the_environment_chooses_the_fake_in_debug_builds() {
        let dir = tempfile::tempdir().expect("dir");
        let record = dir.path().join("env.log");
        let state = dir.path().join("env-state");
        std::fs::write(&state, "no_voice").expect("write");
        // SAFETY: only this test reads or writes these three variables.
        unsafe {
            std::env::set_var("MUMCORD_TEST_SPEECH", &record);
            std::env::set_var("MUMCORD_TEST_SPEECH_MS", "1");
            std::env::set_var("MUMCORD_TEST_SPEECH_STATE", &state);
        }
        let speech = Speech::new(&tokio::runtime::Handle::current());
        // SAFETY: as above.
        unsafe {
            std::env::remove_var("MUMCORD_TEST_SPEECH");
            std::env::remove_var("MUMCORD_TEST_SPEECH_MS");
            std::env::remove_var("MUMCORD_TEST_SPEECH_STATE");
        }
        assert_eq!(speech.check().await, Err(Unavailable::NoVoice));
        assert_eq!(
            speech.speak(utterance("hi")).await,
            Outcome::Failed(Unavailable::NoVoice)
        );
        assert!(record.exists());
        assert!(Fake::from_env().is_none());
    }
}
