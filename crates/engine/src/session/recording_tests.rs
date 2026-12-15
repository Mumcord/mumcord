//! Starting, stopping and ending call recordings against the fake server.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;

use super::test_support::{Devices, connected_with_audio};
use crate::EngineEvent;
use crate::chat::test_support::connect;
use crate::recording::{RecordingEnd, RecordingFormat, RecordingMode, RecordingStartError};
use crate::test_server::{Connected, OWN_SESSION, Welcome};

fn welcome() -> Welcome {
    Welcome::default()
        .channel(1, 0, "Lobby")
        .user(2, "Alex", 1, Some("aa11"))
        .user(3, "Bea", 1, None)
}

async fn in_voice() -> (Connected, Devices) {
    let (mut c, devices) = connected_with_audio(welcome(), "Me").await;
    c.engine.join_channel(c.server_id, 1).expect("join");
    c.event(|e| matches!(e, EngineEvent::VoiceServerChanged(Some(_))).then_some(()))
        .await;
    // The server's echo of the move.
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(OWN_SESSION),
            channel_id: Some(1),
            ..Default::default()
        },
    );
    c.event(|e| match e {
        EngineEvent::UserUpserted(u) if u.session == OWN_SESSION && u.channel_id == 1 => Some(()),
        _ => None,
    })
    .await;
    (c, devices)
}

/// The next recording flag the client sets for itself.
fn flag(c: &Connected) -> bool {
    loop {
        let state: proto::UserState = c.server.expect(MessageType::UserState);
        if let (Some(OWN_SESSION), Some(on)) = (state.session, state.recording) {
            return on;
        }
    }
}

async fn saved(c: &mut Connected) -> crate::recording::RecordingSaved {
    *c.event(|e| match e {
        EngineEvent::RecordingSaved(s) => Some(s),
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recording_needs_voice() {
    let c = connect(welcome(), "Me").await;
    let folder = tempfile::tempdir().expect("folder");
    let err = c
        .engine
        .start_recording(folder.path(), RecordingFormat::Wav, RecordingMode::Mixed)
        .expect_err("not in voice");
    assert!(matches!(err, RecordingStartError::NotInVoice));
    assert!(c.engine.recording_status().is_none());
    assert!(c.engine.repair_interrupted_recordings().is_empty());
    // Nothing to stop is fine.
    c.engine.stop_recording();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mixed_recording_sets_the_flag_and_is_saved_on_stop() {
    let (mut c, _devices) = in_voice().await;
    let folder = tempfile::tempdir().expect("folder");
    c.engine
        .start_recording(folder.path(), RecordingFormat::Wav, RecordingMode::Mixed)
        .expect("start");
    assert!(flag(&c), "everyone sees the recording first");
    c.event(|e| matches!(e, EngineEvent::RecordingChanged(Some(_))).then_some(()))
        .await;
    assert!(c.engine.recording_status().is_some());
    let again = c
        .engine
        .start_recording(folder.path(), RecordingFormat::Wav, RecordingMode::Mixed)
        .expect_err("one at a time");
    assert!(matches!(again, RecordingStartError::AlreadyRecording));

    c.engine.stop_recording();
    assert!(!flag(&c), "the flag is cleared");
    let saved = saved(&mut c).await;
    assert_eq!(saved.end, RecordingEnd::Stopped);
    assert_eq!(saved.mode, RecordingMode::Mixed);
    assert_eq!(saved.channel, "Lobby");
    assert!(saved.file.starts_with(folder.path()));
    assert!(saved.file.exists());
    assert!(c.engine.recording_status().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_per_person_recording_ends_when_voice_is_left() {
    let (mut c, _devices) = in_voice().await;
    // A muted person gets no file.
    c.engine
        .person_set_local_mute(c.server_id, 3, true)
        .expect("mute");
    let folder = tempfile::tempdir().expect("folder");
    c.engine
        .start_recording(
            folder.path(),
            RecordingFormat::Opus,
            RecordingMode::PerPerson,
        )
        .expect("start");
    assert!(flag(&c));
    c.engine.leave_voice();
    let saved = saved(&mut c).await;
    assert_eq!(saved.end, RecordingEnd::Stopped);
    assert_eq!(saved.mode, RecordingMode::PerPerson);
    assert!(saved.file.is_dir());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_forbids_recording_ends_it() {
    let (mut c, _devices) = in_voice().await;
    let folder = tempfile::tempdir().expect("folder");
    c.engine
        .start_recording(folder.path(), RecordingFormat::Wav, RecordingMode::Mixed)
        .expect("start");
    assert!(flag(&c));
    c.server.send(
        MessageType::ServerConfig,
        &proto::ServerConfig {
            recording_allowed: Some(false),
            ..Default::default()
        },
    );
    assert_eq!(saved(&mut c).await.end, RecordingEnd::ServerRefused);

    let err = c
        .engine
        .start_recording(folder.path(), RecordingFormat::Wav, RecordingMode::Mixed)
        .expect_err("forbidden");
    assert!(matches!(err, RecordingStartError::NotAllowed));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_that_cannot_be_written_is_refused() {
    let (c, _devices) = in_voice().await;
    let folder = tempfile::tempdir().expect("folder");
    let file = folder.path().join("not-a-folder");
    std::fs::write(&file, b"x").expect("file");
    let err = c
        .engine
        .start_recording(&file, RecordingFormat::Wav, RecordingMode::Mixed)
        .expect_err("a file is no folder");
    assert!(!matches!(err, RecordingStartError::AlreadyRecording));
    assert!(c.engine.recording_status().is_none());
}
