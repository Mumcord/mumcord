//! Phase B requests carried out on an engine connected to the fake server.

use std::sync::Arc;

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;

use super::*;
use crate::chat::test_support::{ExpectWhere, connect};
use crate::mumble_plugins::MumbleApiSource;
use crate::test_server::{Connected, OWN_SESSION, Welcome};

fn actions(c: &Connected) -> Actions {
    Actions {
        engine: c.engine.downgrade(),
        rt: Runtime::current(),
        controls: c.engine.dsp_controls(),
    }
}

/// Carries out `request` the way the plugin supervisor does: on a thread of its own.
fn spawn_act(c: &Connected, request: ApiRequest) -> tokio::task::JoinHandle<ApiResponse> {
    let actions = actions(c);
    let sessions = Arc::clone(c.engine.events().mumble());
    tokio::task::spawn_blocking(move || actions.act(&sessions, "actor", request))
}

async fn act(c: &Connected, request: ApiRequest) -> ApiResponse {
    spawn_act(c, request).await.expect("acted")
}

fn sent<M: prost::Message + Default>(
    c: &Connected,
    kind: MessageType,
    pick: impl Fn(&M) -> bool,
) -> M {
    tokio::task::block_in_place(|| c.server.expect_where(kind, pick))
}

async fn connected() -> (Connected, i32) {
    let c = connect(
        Welcome::default()
            .channel(1, 0, "Lobby")
            .user(2, "Alex", 0, Some("aa11")),
        "Me",
    )
    .await;
    let connection = c
        .engine
        .events()
        .mumble()
        .connection_of_server(c.server_id)
        .expect("offered to plugins");
    (c, connection)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn actions_reach_the_server_like_the_users_own() {
    let (c, connection) = connected().await;
    let ok = ApiResponse::Ok;
    let moved = ApiRequest::RequestUserMove {
        connection,
        user: 2,
        channel: 1,
        password: None,
    };
    let moving = spawn_act(&c, moved.clone());
    let state: proto::UserState = sent(&c, MessageType::UserState, |m: &proto::UserState| {
        m.session == Some(2)
    });
    assert_eq!(state.channel_id, Some(1));
    c.server.send(MessageType::UserState, &state);
    assert_eq!(moving.await.expect("acted"), ok);
    // The server never confirms this one: the plugin hears it failed.
    assert_eq!(act(&c, moved).await, ApiResponse::Error(ApiError::Generic));
    for (channel, connection, error) in [
        (-1, connection, ApiError::ChannelNotFound),
        (1, connection + 100, ApiError::ConnectionNotFound),
    ] {
        let request = ApiRequest::RequestUserMove {
            connection,
            user: 2,
            channel,
            password: None,
        };
        assert_eq!(act(&c, request).await, ApiResponse::Error(error));
    }

    assert_eq!(
        act(&c, ApiRequest::RequestLocalUserMute { muted: true }).await,
        ok
    );
    assert_eq!(
        act(&c, ApiRequest::RequestLocalUserDeaf { deafened: true }).await,
        ok
    );

    let comment = ApiRequest::RequestSetLocalUserComment {
        connection,
        comment: "from a plugin".into(),
    };
    let commenting = spawn_act(&c, comment);
    let mut state: proto::UserState = sent(&c, MessageType::UserState, |m: &proto::UserState| {
        m.comment.is_some()
    });
    assert_eq!(state.comment.as_deref(), Some("from a plugin"));
    state.session = Some(OWN_SESSION);
    c.server.send(MessageType::UserState, &state);
    assert_eq!(commenting.await.expect("acted"), ok);

    let data = ApiRequest::SendData {
        connection,
        users: vec![2],
        data: b"hi".to_vec(),
        data_id: "game.sync".into(),
    };
    assert_eq!(act(&c, data).await, ok);
    let data: proto::PluginDataTransmission = sent(
        &c,
        MessageType::PluginDataTransmission,
        |m: &proto::PluginDataTransmission| m.data_id.as_deref() == Some("game.sync"),
    );
    assert_eq!(
        (&data.receiver_sessions[..], data.data()),
        (&[2][..], &b"hi"[..])
    );
    let to_nobody = ApiRequest::SendData {
        connection,
        users: vec![99],
        data: b"hi".to_vec(),
        data_id: "game.sync".into(),
    };
    assert_eq!(
        act(&c, to_nobody).await,
        ApiResponse::Error(ApiError::UserNotFound)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn local_mutes_spare_the_user_and_need_someone_known() {
    let (c, connection) = connected().await;
    let mute = |user| ApiRequest::RequestLocalMute {
        connection,
        user,
        muted: true,
    };
    assert_eq!(act(&c, mute(2)).await, ApiResponse::Ok);
    assert_eq!(
        act(&c, mute(OWN_SESSION)).await,
        ApiResponse::Error(ApiError::InvalidMuteTarget)
    );
    assert_eq!(
        act(&c, mute(99)).await,
        ApiResponse::Error(ApiError::UserNotFound)
    );
    // The microphone overwrite holds push-to-talk.
    let overwrite = ApiRequest::RequestMicrophoneActivationOverwrite { activate: true };
    assert_eq!(act(&c, overwrite).await, ApiResponse::Ok);
    assert!(c.engine.dsp_controls().ptt_pressed());
    assert_eq!(
        act(&c, ApiRequest::GetActiveServerConnection).await,
        ApiResponse::Error(ApiError::Internal)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_changes_are_stored_and_reported() {
    let (c, _) = connected().await;
    let mut changes = c.engine.mumble_plugins_settings_changes();
    let mode = ApiRequest::RequestLocalUserTransmissionMode {
        mode: TransmissionMode::PushToTalk,
    };
    assert_eq!(act(&c, mode).await, ApiResponse::Ok);
    assert_eq!(
        c.engine.settings().expect("settings").talk_mode,
        TalkMode::PushToTalk
    );
    assert!(changes.has_changed().expect("watch"));
    changes.mark_unchanged();
    for (mode, talk) in [
        (TransmissionMode::Continuous, TalkMode::Continuous),
        (TransmissionMode::VoiceActivation, TalkMode::VoiceActivation),
    ] {
        let request = ApiRequest::RequestLocalUserTransmissionMode { mode };
        assert_eq!(act(&c, request).await, ApiResponse::Ok);
        assert_eq!(c.engine.settings().expect("settings").talk_mode, talk);
    }

    let set = ApiRequest::SetMumbleSetting {
        key: abi::SK_AUDIO_OUTPUT_PA_MAXIMUM_DISTANCE,
        value: SettingValue::Double(40.0),
    };
    assert_eq!(act(&c, set).await, ApiResponse::Ok);
    let get = ApiRequest::GetMumbleSetting {
        key: abi::SK_AUDIO_OUTPUT_PA_MAXIMUM_DISTANCE,
        kind: SettingKind::Double,
    };
    assert_eq!(act(&c, get).await, ApiResponse::Double(40.0));
    let unknown = ApiRequest::SetMumbleSetting {
        key: 99,
        value: SettingValue::Double(1.0),
    };
    assert_eq!(
        act(&c, unknown).await,
        ApiResponse::Error(ApiError::UnknownSettingsKey)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn samples_must_be_playable_sound_files() {
    let (c, _) = connected().await;
    let dir = tempfile::tempdir().expect("dir");
    let wav = dir.path().join("ding.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&wav, spec).expect("wav");
    for i in 0..4800i16 {
        writer.write_sample(i % 200 - 100).expect("sample");
    }
    writer.finalize().expect("wav");
    let junk = dir.path().join("junk.wav");
    std::fs::write(&junk, b"not a sound").expect("junk");
    let play = |path: &Path, volume| ApiRequest::PlaySample {
        path: path.to_string_lossy().into_owned(),
        volume,
    };
    let invalid = ApiResponse::Error(ApiError::InvalidSample);
    assert_eq!(act(&c, play(&wav, 1.0)).await, ApiResponse::Ok);
    assert_eq!(
        act(&c, play(&wav, 1.5)).await,
        ApiResponse::Error(ApiError::Generic)
    );
    assert_eq!(
        act(&c, play(&wav, f32::NAN)).await,
        ApiResponse::Error(ApiError::Generic)
    );
    assert_eq!(act(&c, play(&junk, 1.0)).await, invalid);
    assert_eq!(act(&c, play(dir.path(), 1.0)).await, invalid);
    assert_eq!(
        act(&c, play(&dir.path().join("missing.wav"), 1.0)).await,
        invalid
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_session_api_answers_from_the_engine_and_acts_through_it() {
    let (c, connection) = connected().await;
    let api = crate::mumble_plugins::sessions::SessionApi {
        sessions: Arc::clone(c.engine.events().mumble()),
        controls: c.engine.dsp_controls(),
        voice: Arc::clone(c.engine.voice_shared()),
        actions: actions(&c),
    };
    assert_eq!(api.connection_of_server(c.server_id), Some(connection));
    let mut greeted = Vec::new();
    api.with_connections(&mut |ids| greeted.extend_from_slice(ids));
    assert_eq!(greeted, vec![connection]);
    let mode = api.answer("actor", ApiRequest::GetLocalUserTransmissionMode);
    let expected = match c.engine.dsp_controls().mode() {
        mumcord_audio::dsp::TalkMode::Continuous => TransmissionMode::Continuous,
        mumcord_audio::dsp::TalkMode::VoiceActivation => TransmissionMode::VoiceActivation,
        mumcord_audio::dsp::TalkMode::PushToTalk => TransmissionMode::PushToTalk,
    };
    assert_eq!(mode, ApiResponse::TransmissionMode(expected));
    let response = tokio::task::spawn_blocking(move || {
        api.act(
            "actor",
            ApiRequest::RequestLocalUserDeaf { deafened: false },
        )
    })
    .await
    .expect("acted");
    assert_eq!(response, ApiResponse::Ok);
}
