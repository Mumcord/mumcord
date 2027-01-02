//! Read aloud (spec 22): settings, availability, voices and the lines the UI wants read.
//! The UI builds each line; the engine's reader decides when it is spoken.

use mumcord_engine::Engine;
use mumcord_engine::read_aloud as reader;
use mumcord_engine::store;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use super::types::{ApiResult, ServerId, to_engine_server_id};

/// The "Read aloud" card (spec 22 section 7).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReadAloudSettings {
    pub enabled: bool,
    pub channel_chat: bool,
    pub private_messages: bool,
    pub mentions_only: bool,
    pub joins: bool,
    pub shares: bool,
    pub system_messages: bool,
    /// The system's voice identifier; `null` is the system default.
    pub voice: Option<String>,
    /// 50–200 (0.5× to 2.0×).
    pub speed_percent: u16,
    /// 0–100.
    pub volume_percent: u8,
    pub sender_name: bool,
    pub shorten_long: bool,
}

impl From<&store::ReadAloudSettings> for ReadAloudSettings {
    fn from(s: &store::ReadAloudSettings) -> Self {
        Self {
            enabled: s.enabled,
            channel_chat: s.channel_chat,
            private_messages: s.private_messages,
            mentions_only: s.mentions_only,
            joins: s.joins,
            shares: s.shares,
            system_messages: s.system_messages,
            voice: s.voice.clone(),
            speed_percent: s.speed_percent,
            volume_percent: s.volume_percent,
            sender_name: s.sender_name,
            shorten_long: s.shorten_long,
        }
    }
}

impl ReadAloudSettings {
    /// `base` keeps what only the phones have a switch for.
    pub fn to_store(&self, base: &store::ReadAloudSettings) -> store::ReadAloudSettings {
        store::ReadAloudSettings {
            enabled: self.enabled,
            channel_chat: self.channel_chat,
            private_messages: self.private_messages,
            mentions_only: self.mentions_only,
            mentions: base.mentions,
            joins: self.joins,
            shares: self.shares,
            system_messages: self.system_messages,
            voice: self.voice.clone(),
            speed_percent: self.speed_percent.clamp(
                store::MIN_READ_ALOUD_SPEED_PERCENT,
                store::MAX_READ_ALOUD_SPEED_PERCENT,
            ),
            volume_percent: self.volume_percent.min(100),
            sender_name: self.sender_name,
            shorten_long: self.shorten_long,
        }
    }
}

/// Whether the system can speak (section 5.4).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum ReadAloudAvailability {
    /// Not checked yet.
    Unknown,
    Available,
    NotInstalled,
    NoVoice,
    NotResponding,
}

/// Why read aloud is on but quiet (FR-22.50).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum ReadAloudSilenced {
    DoNotDisturb,
    Deafened,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReadAloudStatus {
    pub availability: ReadAloudAvailability,
    pub silenced: Option<ReadAloudSilenced>,
    /// The `id` of the line being spoken, when it is a chat message (section 5.3).
    pub speaking: Option<String>,
    /// The `id`s of the waiting lines in the order they will be spoken; `null` for events.
    pub waiting: Vec<Option<String>>,
}

impl From<reader::ReadAloudStatus> for ReadAloudStatus {
    fn from(s: reader::ReadAloudStatus) -> Self {
        Self {
            availability: match s.availability {
                reader::ReadAloudAvailability::Unknown => ReadAloudAvailability::Unknown,
                reader::ReadAloudAvailability::Available => ReadAloudAvailability::Available,
                reader::ReadAloudAvailability::NotInstalled => ReadAloudAvailability::NotInstalled,
                reader::ReadAloudAvailability::NoVoice => ReadAloudAvailability::NoVoice,
                reader::ReadAloudAvailability::NotResponding => {
                    ReadAloudAvailability::NotResponding
                }
            },
            silenced: s.silenced.map(|s| match s {
                reader::ReadAloudSilenced::DoNotDisturb => ReadAloudSilenced::DoNotDisturb,
                reader::ReadAloudSilenced::Deafened => ReadAloudSilenced::Deafened,
            }),
            speaking: s.speaking,
            waiting: s.waiting,
        }
    }
}

/// One voice the system offers.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct SpeechVoice {
    pub id: String,
    pub name: String,
    /// BCP 47 tag such as "en-US"; empty when the system does not say.
    pub language: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReadAloudCheck {
    pub status: ReadAloudStatus,
    /// Sorted by language and name; empty while unavailable.
    pub voices: Vec<SpeechVoice>,
    /// A screen reader is running, as far as the system says (FR-22.45).
    pub screen_reader: bool,
}

/// One line to read, built by the UI.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReadAloudLine {
    pub server_id: Option<ServerId>,
    /// Stable key of the sender (certificate hash or name) for the per-person limits.
    pub sender: Option<String>,
    /// Names contained in `line`; the engine limits them again.
    pub names: Vec<String>,
    pub line: String,
    /// The chat message's key, reported back in the status while it waits or is spoken;
    /// `null` for events.
    pub id: Option<String>,
    /// Joins and leaves: the translated line that replaces them in a burst (FR-22.34).
    pub burst: Option<String>,
}

/// The reader's status changed.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ReadAloudChanged {
    pub status: ReadAloudStatus,
}

/// Queues one line; `false` when it is not read (off, silenced, unavailable, flood rules).
#[tauri::command]
pub fn read_aloud_say(engine: State<'_, Engine>, line: ReadAloudLine) -> bool {
    engine
        .read_aloud_say(reader::ReadAloudItem {
            server: line.server_id.map(to_engine_server_id),
            sender: line.sender,
            names: line.names,
            line: line.line,
            id: line.id,
            burst: line.burst,
        })
        .is_ok()
}

/// "Skip": stops the line being spoken; the next one follows (FR-22.36).
#[tauri::command]
pub fn read_aloud_skip(engine: State<'_, Engine>) {
    engine.read_aloud_skip();
}

/// "Stop all" and the hotkey: stops speaking and empties the queue (FR-22.36).
#[tauri::command]
pub fn read_aloud_stop_all(engine: State<'_, Engine>) {
    engine.read_aloud_stop_all();
}

/// "Test": speaks the sample sentence with the current settings (FR-22.29).
#[tauri::command]
pub fn read_aloud_test(engine: State<'_, Engine>, line: String) {
    engine.read_aloud_test(&line);
}

/// Checks whether the system can speak and lists its voices (FR-22.48).
#[tauri::command]
pub async fn read_aloud_check(engine: State<'_, Engine>) -> ApiResult<ReadAloudCheck> {
    let (status, voices) = engine.read_aloud_check().await;
    let screen_reader = engine.read_aloud_screen_reader().await;
    Ok(ReadAloudCheck {
        screen_reader,
        status: status.into(),
        voices: voices
            .into_iter()
            .map(|v| SpeechVoice {
                id: v.id,
                name: v.name,
                language: v.language,
            })
            .collect(),
    })
}

#[tauri::command]
pub fn read_aloud_status(engine: State<'_, Engine>) -> ReadAloudStatus {
    engine.read_aloud_status().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_are_clamped() {
        let stored = store::ReadAloudSettings {
            mentions: false,
            ..Default::default()
        };
        let api = ReadAloudSettings::from(&stored);
        assert_eq!(api.to_store(&stored), stored);
        let wild = ReadAloudSettings {
            speed_percent: 999,
            volume_percent: 200,
            ..api
        };
        let back = wild.to_store(&stored);
        assert_eq!((back.speed_percent, back.volume_percent), (200, 100));
    }

    #[test]
    fn every_availability_and_silence_reaches_the_ui() {
        use reader::{ReadAloudAvailability as A, ReadAloudSilenced as S};
        for (engine, ui) in [
            (A::Unknown, ReadAloudAvailability::Unknown),
            (A::Available, ReadAloudAvailability::Available),
            (A::NotInstalled, ReadAloudAvailability::NotInstalled),
            (A::NoVoice, ReadAloudAvailability::NoVoice),
            (A::NotResponding, ReadAloudAvailability::NotResponding),
        ] {
            let status = ReadAloudStatus::from(reader::ReadAloudStatus {
                availability: engine,
                ..Default::default()
            });
            assert_eq!(status.availability, ui);
        }
        for (engine, ui) in [
            (S::DoNotDisturb, ReadAloudSilenced::DoNotDisturb),
            (S::Deafened, ReadAloudSilenced::Deafened),
        ] {
            let status = ReadAloudStatus::from(reader::ReadAloudStatus {
                silenced: Some(engine),
                speaking: Some("m1".into()),
                waiting: vec![Some("m2".into()), None],
                ..Default::default()
            });
            assert_eq!(status.silenced, Some(ui));
            assert_eq!(status.speaking.as_deref(), Some("m1"));
            assert_eq!(status.waiting, [Some("m2".into()), None]);
        }
    }

    #[test]
    fn nothing_is_read_while_read_aloud_is_off() {
        let t = crate::test_support::TestApp::new();
        assert!(!t.engine().settings().expect("settings").read_aloud.enabled);
        let said = read_aloud_say(
            t.engine(),
            ReadAloudLine {
                server_id: Some(1),
                sender: Some("Anna".into()),
                names: vec!["Me".into()],
                line: "Hello".into(),
                id: Some("m1".into()),
                burst: None,
            },
        );
        assert!(!said);
        read_aloud_skip(t.engine());
        read_aloud_stop_all(t.engine());
        let status = read_aloud_status(t.engine());
        assert_eq!((status.speaking, status.waiting), (None, Vec::new()));
    }

    #[test]
    fn a_check_settles_the_status_the_ui_shows() {
        let t = crate::test_support::TestApp::new();
        let check = t.block_on(read_aloud_check(t.engine())).expect("check");
        assert_ne!(check.status.availability, ReadAloudAvailability::Unknown);
        assert_eq!(
            read_aloud_status(t.engine()).availability,
            check.status.availability
        );
    }
}
