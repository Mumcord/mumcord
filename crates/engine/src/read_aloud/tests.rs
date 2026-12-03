use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use mumcord_speech::{Fake, Speech};
use mumcord_store::ReadAloudSettings;

use super::*;

struct Rig {
    _dir: tempfile::TempDir,
    record: PathBuf,
    state: PathBuf,
    reader: Arc<ReadAloud>,
    published: Arc<Mutex<Vec<ReadAloudStatus>>>,
}

fn on() -> ReadAloudSettings {
    ReadAloudSettings {
        enabled: true,
        ..ReadAloudSettings::default()
    }
}

/// A reader with the fake backend; each utterance "speaks" for `speak_ms`.
async fn rig(settings: ReadAloudSettings, speak_ms: u64) -> Rig {
    let dir = tempfile::tempdir().expect("dir");
    let record = dir.path().join("speech.log");
    let state = dir.path().join("state");
    let rt = Handle::current();
    let speech = Speech::fake(
        &rt,
        Fake::new(
            record.clone(),
            Duration::from_millis(speak_ms),
            Some(state.clone()),
        ),
    );
    let published = Arc::new(Mutex::new(Vec::new()));
    let sink = published.clone();
    let reader = ReadAloud::new(&rt, speech, settings, move |status| {
        sink.lock().expect("lock").push(status);
    });
    reader.check().await;
    Rig {
        _dir: dir,
        record,
        state,
        reader,
        published,
    }
}

fn item(sender: &str, line: &str) -> ReadAloudItem {
    ReadAloudItem {
        server: Some(1),
        sender: Some(sender.into()),
        names: vec![sender.into()],
        line: line.into(),
        id: Some(format!("msg-{line}")),
        burst: None,
    }
}

fn presence(line: &str) -> ReadAloudItem {
    ReadAloudItem {
        server: Some(1),
        line: line.into(),
        burst: Some("Several people joined or left.".into()),
        ..ReadAloudItem::default()
    }
}

fn last_status(rig: &Rig) -> ReadAloudStatus {
    rig.published
        .lock()
        .expect("lock")
        .last()
        .cloned()
        .unwrap_or_default()
}

/// The recorded utterances as (outcome, voice, speed, volume, text).
fn recorded(path: &Path) -> Vec<Vec<String>> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|l| l.split('\t').map(str::to_owned).collect())
        .collect()
}

fn texts(path: &Path) -> Vec<String> {
    recorded(path).into_iter().map(|r| r[4].clone()).collect()
}

/// Lets the fake speak until nothing is left.
async fn settle() {
    tokio::time::sleep(Duration::from_secs(5)).await;
}

#[tokio::test(start_paused = true)]
async fn nothing_is_read_while_off() {
    let rig = rig(ReadAloudSettings::default(), 10).await;
    assert_eq!(rig.reader.say(item("Alex", "Alex: hi")), Err(NotRead::Off));
    settle().await;
    assert!(texts(&rig.record).is_empty());
}

#[tokio::test(start_paused = true)]
async fn lines_are_spoken_with_the_chosen_voice_speed_and_volume() {
    let settings = ReadAloudSettings {
        voice: Some("fake-en".into()),
        speed_percent: 150,
        volume_percent: 40,
        ..on()
    };
    let rig = rig(settings, 10).await;
    rig.reader
        .say(item("Alex", "Alex: see you in five"))
        .expect("queued");
    settle().await;
    assert_eq!(
        recorded(&rig.record),
        [["finished", "fake-en", "150", "40", "Alex: see you in five"]]
    );
}

#[tokio::test(start_paused = true)]
async fn a_voice_the_system_no_longer_has_falls_back_to_the_default() {
    let settings = ReadAloudSettings {
        voice: Some("gone".into()),
        ..on()
    };
    let rig = rig(settings, 10).await;
    rig.reader.say(item("Alex", "hi")).expect("queued");
    settle().await;
    assert_eq!(recorded(&rig.record)[0][1], "-");
}

#[tokio::test(start_paused = true)]
async fn eight_messages_at_once_speak_the_first_and_keep_five_waiting() {
    let rig = rig(on(), 1_000).await;
    for n in 0..8 {
        rig.reader
            .say(item(&format!("p{n}"), &format!("m{n}")))
            .expect("queued");
        // The first one starts before the others arrive.
        tokio::task::yield_now().await;
    }
    tokio::time::sleep(Duration::from_secs(20)).await;
    assert_eq!(texts(&rig.record), ["m0", "m3", "m4", "m5", "m6", "m7"]);
}

#[tokio::test(start_paused = true)]
async fn items_waiting_longer_than_thirty_seconds_are_not_spoken() {
    let rig = rig(on(), 31_000).await;
    rig.reader.say(item("a", "first")).expect("queued");
    tokio::task::yield_now().await;
    rig.reader.say(item("b", "late")).expect("queued");
    tokio::time::sleep(Duration::from_secs(40)).await;
    assert_eq!(texts(&rig.record), ["first"]);
}

#[tokio::test(start_paused = true)]
async fn do_not_disturb_stops_empties_and_silences_but_test_still_speaks() {
    let rig = rig(on(), 5_000).await;
    rig.reader.say(item("a", "one")).expect("queued");
    rig.reader.say(item("b", "two")).expect("queued");
    tokio::time::sleep(Duration::from_millis(100)).await;
    rig.reader.set_do_not_disturb(true);
    assert_eq!(
        rig.reader.status().silenced,
        Some(ReadAloudSilenced::DoNotDisturb)
    );
    assert_eq!(rig.reader.say(item("c", "three")), Err(NotRead::Silenced));
    rig.reader.test("This is how Mumcord reads messages aloud.");
    settle().await;
    settle().await;
    rig.reader.set_do_not_disturb(false);
    settle().await;
    let log = recorded(&rig.record);
    let lines: Vec<(&str, &str)> = log.iter().map(|r| (r[0].as_str(), r[4].as_str())).collect();
    assert_eq!(
        lines,
        [
            ("stopped", "one"),
            ("finished", "This is how Mumcord reads messages aloud.")
        ]
    );
    assert!(
        rig.published
            .lock()
            .expect("lock")
            .iter()
            .any(|s| s.silenced == Some(ReadAloudSilenced::DoNotDisturb))
    );
}

#[tokio::test(start_paused = true)]
async fn deafen_silences_and_undeafen_reads_new_items() {
    let rig = rig(on(), 5_000).await;
    rig.reader.say(item("a", "one")).expect("queued");
    tokio::time::sleep(Duration::from_millis(100)).await;
    rig.reader.set_deafened(true);
    assert_eq!(rig.reader.say(item("b", "two")), Err(NotRead::Silenced));
    rig.reader.set_deafened(false);
    rig.reader.say(item("c", "three")).expect("queued");
    tokio::time::sleep(Duration::from_secs(20)).await;
    let log = recorded(&rig.record);
    let lines: Vec<(&str, &str)> = log.iter().map(|r| (r[0].as_str(), r[4].as_str())).collect();
    assert_eq!(lines, [("stopped", "one"), ("finished", "three")]);
}

#[tokio::test(start_paused = true)]
async fn turning_off_stops_and_turning_on_never_reads_older_items() {
    let rig = rig(on(), 5_000).await;
    rig.reader.say(item("a", "one")).expect("queued");
    rig.reader.say(item("b", "two")).expect("queued");
    tokio::time::sleep(Duration::from_millis(100)).await;
    let rt = Handle::current();
    rig.reader
        .apply_settings(&rt, &ReadAloudSettings::default());
    rig.reader.apply_settings(&rt, &on());
    tokio::time::sleep(Duration::from_secs(20)).await;
    let log = recorded(&rig.record);
    let lines: Vec<(&str, &str)> = log.iter().map(|r| (r[0].as_str(), r[4].as_str())).collect();
    assert_eq!(lines, [("stopped", "one")]);
}

#[tokio::test(start_paused = true)]
async fn the_engine_limits_names_and_removes_control_characters_again() {
    let rig = rig(on(), 10).await;
    let name = format!("{}\u{0007}", "N".repeat(60));
    rig.reader
        .say(ReadAloudItem {
            names: vec![name.clone()],
            ..item("x", &format!("{name}: hi\u{202E}"))
        })
        .expect("queued");
    settle().await;
    assert_eq!(texts(&rig.record), [format!("{}: hi", "N".repeat(32))]);
}

#[tokio::test(start_paused = true)]
async fn not_installed_is_reported_and_check_again_recovers() {
    let rig = rig(on(), 10).await;
    std::fs::write(&rig.state, "not_installed").expect("write");
    let (status, voices) = rig.reader.check().await;
    assert_eq!(status.availability, ReadAloudAvailability::NotInstalled);
    assert!(voices.is_empty());
    assert_eq!(rig.reader.say(item("a", "x")), Err(NotRead::Unavailable));
    std::fs::write(&rig.state, "no_voice").expect("write");
    assert_eq!(
        rig.reader.check().await.0.availability,
        ReadAloudAvailability::NoVoice
    );
    std::fs::remove_file(&rig.state).expect("remove");
    let (status, voices) = rig.reader.check().await;
    assert_eq!(status.availability, ReadAloudAvailability::Available);
    assert_eq!(voices, Fake::voices());
}

#[tokio::test(start_paused = true)]
async fn a_failing_service_drops_the_queue_and_retries_after_a_minute() {
    let rig = rig(on(), 1_000).await;
    std::fs::write(&rig.state, "not_responding").expect("write");
    rig.reader.say(item("a", "one")).expect("queued");
    rig.reader.say(item("b", "two")).expect("queued");
    settle().await;
    assert_eq!(
        rig.reader.status().availability,
        ReadAloudAvailability::NotResponding
    );
    assert_eq!(
        rig.reader.say(item("c", "three")),
        Err(NotRead::Unavailable)
    );
    std::fs::remove_file(&rig.state).expect("remove");
    tokio::time::sleep(RETRY_AFTER).await;
    rig.reader.say(item("d", "four")).expect("queued");
    settle().await;
    let log = recorded(&rig.record);
    let lines: Vec<(&str, &str)> = log.iter().map(|r| (r[0].as_str(), r[4].as_str())).collect();
    assert_eq!(lines, [("failed", "one"), ("finished", "four")]);
    assert_eq!(
        rig.reader.status().availability,
        ReadAloudAvailability::Available
    );
}

#[tokio::test(start_paused = true)]
async fn a_disconnected_server_loses_its_waiting_items() {
    let rig = rig(on(), 1_000).await;
    rig.reader.say(item("a", "one")).expect("queued");
    tokio::task::yield_now().await;
    rig.reader
        .say(ReadAloudItem {
            server: Some(2),
            ..item("b", "other server")
        })
        .expect("queued");
    rig.reader.say(item("c", "gone")).expect("queued");
    rig.reader.forget_server(1);
    settle().await;
    assert_eq!(texts(&rig.record), ["one", "other server"]);
}

#[tokio::test(start_paused = true)]
async fn skip_stops_the_current_item_and_the_next_one_follows() {
    let rig = rig(on(), 1_000).await;
    rig.reader.say(item("a", "one")).expect("queued");
    tokio::task::yield_now().await;
    rig.reader.say(item("b", "two")).expect("queued");
    tokio::time::sleep(Duration::from_millis(100)).await;
    rig.reader.skip();
    settle().await;
    let outcomes: Vec<(String, String)> = recorded(&rig.record)
        .into_iter()
        .map(|r| (r[0].clone(), r[4].clone()))
        .collect();
    assert_eq!(
        outcomes,
        [
            ("stopped".to_owned(), "one".to_owned()),
            ("finished".to_owned(), "two".to_owned())
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn stop_all_empties_the_queue_and_the_next_new_item_is_read_again() {
    let rig = rig(on(), 1_000).await;
    rig.reader.say(item("a", "one")).expect("queued");
    tokio::task::yield_now().await;
    rig.reader.say(item("b", "two")).expect("queued");
    rig.reader.say(item("c", "three")).expect("queued");
    tokio::time::sleep(Duration::from_millis(100)).await;
    rig.reader.stop_all();
    settle().await;
    rig.reader.say(item("d", "four")).expect("queued");
    settle().await;
    assert_eq!(texts(&rig.record), ["one", "four"]);
}

#[tokio::test(start_paused = true)]
async fn the_status_names_the_message_spoken_and_those_waiting() {
    let rig = rig(on(), 1_000).await;
    rig.reader.say(item("a", "one")).expect("queued");
    tokio::task::yield_now().await;
    rig.reader.say(presence("Mara joined.")).expect("queued");
    rig.reader.say(item("b", "two")).expect("queued");
    tokio::time::sleep(Duration::from_millis(100)).await;
    let status = last_status(&rig);
    assert_eq!(status.speaking.as_deref(), Some("msg-one"));
    assert_eq!(status.waiting, [None, Some("msg-two".to_owned())]);
    settle().await;
    let status = last_status(&rig);
    assert_eq!((status.speaking, status.waiting.len()), (None, 0));
}

#[tokio::test(start_paused = true)]
async fn joins_while_one_waits_are_read_as_one_burst() {
    let rig = rig(on(), 1_000).await;
    rig.reader.say(presence("Ada joined.")).expect("queued");
    tokio::task::yield_now().await;
    rig.reader.say(presence("Mara joined.")).expect("queued");
    for name in ["Jonas", "Tess", "Alex", "Ben"] {
        assert_eq!(
            rig.reader.say(presence(&format!("{name} joined."))),
            Err(NotRead::Dropped(Dropped::Burst))
        );
    }
    settle().await;
    assert_eq!(
        texts(&rig.record),
        ["Ada joined.", "Several people joined or left."]
    );
}
