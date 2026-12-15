//! People on the server and local per-person controls (FR-1.17–1.19).

use mumcord_engine::{Engine, ProfileView, UserView};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use super::admin::PersonAction;
use super::types::{ApiResult, ChannelId, ServerId, SessionId, to_engine_server_id};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub session: SessionId,
    pub channel_id: ChannelId,
    pub name: String,
    /// `null` for people without a client certificate.
    pub cert_hash: Option<String>,
    pub registered: bool,
    pub self_mute: bool,
    pub self_deaf: bool,
    /// Muted by the server/an admin.
    pub server_mute: bool,
    pub server_deaf: bool,
    /// May not speak in the current channel (no Speak permission or suppressed by an admin).
    pub suppressed: bool,
    /// Heard over everyone else in the channel, set by an admin (issue #257).
    pub priority_speaker: bool,
    /// Records the conversation, as their client announced to the server (FR-26.39).
    pub recording: bool,
    /// Channels this person listens to (ear icon).
    pub listening_channel_ids: Vec<ChannelId>,
    pub has_avatar: bool,
    /// Hex of the avatar texture hash; changes when the avatar is replaced.
    pub avatar_hash: Option<String>,
    pub has_comment: bool,
    /// Local playback volume in percent, 0–200 (FR-1.18).
    pub volume: u16,
    pub local_mute: bool,
    /// Local volume of the person's screen share sound in percent (0–200), separate from
    /// their voice.
    pub share_volume: u16,
    /// Another Mumcord client, recognised by its hello (FR-1.61).
    pub is_mumcord: bool,
    /// What that client announced it can do (empty for everyone else).
    pub mumcord_features: Vec<String>,
    /// Software the person's hello announces, e.g. "Mumbot"; only bots send it (issue #459).
    /// Untrusted plain text, already limited to letters, digits, spaces, `-` and `.`.
    pub product: Option<String>,
    /// Version of that software, e.g. "0.4.1".
    pub version: Option<String>,
    /// Set when the person's hello says it is a bot (issue #458).
    pub bot: Option<UserBot>,
}

/// What a bot says about itself in its hello.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct UserBot {
    /// Speaks in its channel, so it stays visible there.
    pub voice: bool,
    /// What it runs, e.g. `history`, `peer`, `webhook`, `music`; sorted.
    pub modules: Vec<String>,
}

/// Comment, avatar and private note, fetched on demand when the profile card opens.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PersonProfile {
    /// Sanitized HTML.
    pub comment: Option<String>,
    /// `data:` URL of the avatar image.
    pub avatar: Option<String>,
    /// The user's private note about this person; empty when there is none.
    pub note: String,
}

/// A person appeared or changed (channel, mute state, name, …).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct UserUpserted {
    pub server_id: ServerId,
    pub user: User,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct UserRemoved {
    pub server_id: ServerId,
    pub session: SessionId,
    /// Who kicked or banned the person; `null` when they left on their own.
    pub actor: Option<SessionId>,
    /// The reason the kicker gave; untrusted plain text from the server.
    pub reason: Option<String>,
    /// A ban rather than a kick.
    pub ban: bool,
}

/// Someone else moved the own user to another channel (spec 22, FR-22.13).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct MovedByOther {
    pub server_id: ServerId,
    /// Who moved the user.
    pub actor: SessionId,
    /// The channel the user is in now.
    pub channel_id: ChannelId,
}

/// Someone (including the own user) started or stopped talking.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct TalkStateChanged {
    pub server_id: ServerId,
    pub session: SessionId,
    pub talking: bool,
}

impl From<UserView> for User {
    fn from(v: UserView) -> Self {
        Self {
            session: v.session,
            channel_id: v.channel_id,
            name: v.name,
            cert_hash: v.cert_hash,
            registered: v.registered,
            self_mute: v.self_mute,
            self_deaf: v.self_deaf,
            server_mute: v.server_mute,
            server_deaf: v.server_deaf,
            suppressed: v.suppressed,
            priority_speaker: v.priority_speaker,
            recording: v.recording,
            listening_channel_ids: v.listening_channel_ids,
            has_avatar: v.has_avatar,
            avatar_hash: v.avatar_hash,
            has_comment: v.has_comment,
            volume: v.volume,
            local_mute: v.local_mute,
            share_volume: v.share_volume,
            is_mumcord: v.mumcord_features.is_some(),
            mumcord_features: v.mumcord_features.unwrap_or_default(),
            product: v.mumcord_bot.as_ref().map(|b| b.product.clone()),
            version: v.mumcord_bot.as_ref().and_then(|b| b.version.clone()),
            bot: v.mumcord_bot.map(|b| UserBot {
                voice: b.voice,
                modules: b.modules,
            }),
        }
    }
}

impl From<ProfileView> for PersonProfile {
    fn from(v: ProfileView) -> Self {
        Self {
            comment: v.comment,
            avatar: v.avatar,
            note: v.note,
        }
    }
}

/// Sets local volume (0–200 %); remembered by certificate hash per server.
#[tauri::command]
pub fn person_set_volume(
    engine: State<'_, Engine>,
    server_id: ServerId,
    session: SessionId,
    volume: u16,
) -> ApiResult<()> {
    Ok(engine.person_set_volume(to_engine_server_id(server_id), session, volume)?)
}

/// Sets the volume of a person's screen share sound (0–200 %), separate from their voice;
/// remembered like the voice volume.
#[tauri::command]
pub fn person_set_share_volume(
    engine: State<'_, Engine>,
    server_id: ServerId,
    session: SessionId,
    volume: u16,
) -> ApiResult<()> {
    Ok(engine.person_set_share_volume(to_engine_server_id(server_id), session, volume)?)
}

/// Moves a person to another channel; the server checks the move permission and answers with the
/// person's `userUpserted` (issue #172). `confirmed` says the server answered the move at all,
/// which the `/move` result line needs (issue #378, FR-10.35).
#[tauri::command]
pub async fn person_move(
    engine: State<'_, Engine>,
    server_id: ServerId,
    session: SessionId,
    channel_id: ChannelId,
) -> ApiResult<PersonAction> {
    Ok(engine
        .person_move(to_engine_server_id(server_id), session, channel_id)
        .await?
        .into())
}

/// Mutes a person locally; remembered by certificate hash per server.
#[tauri::command]
pub fn person_set_local_mute(
    engine: State<'_, Engine>,
    server_id: ServerId,
    session: SessionId,
    muted: bool,
) -> ApiResult<()> {
    Ok(engine.person_set_local_mute(to_engine_server_id(server_id), session, muted)?)
}

/// Saves the private note about a person (at most 1000 characters; empty removes it);
/// remembered by certificate hash per server.
#[tauri::command]
pub fn person_set_note(
    engine: State<'_, Engine>,
    server_id: ServerId,
    session: SessionId,
    note: String,
) -> ApiResult<()> {
    Ok(engine.person_set_note(to_engine_server_id(server_id), session, &note)?)
}

/// Comment and avatar of a person, fetched from the server when not known yet.
#[tauri::command]
pub async fn person_profile(
    engine: State<'_, Engine>,
    server_id: ServerId,
    session: SessionId,
) -> ApiResult<PersonProfile> {
    Ok(engine
        .person_profile(to_engine_server_id(server_id), session)
        .await?
        .into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::types::ErrorCode;
    use crate::test_support::TestApp;

    fn user_view() -> UserView {
        UserView {
            session: 5,
            channel_id: 2,
            name: "Anna".into(),
            cert_hash: Some("aa".into()),
            registered: true,
            self_mute: true,
            self_deaf: false,
            server_mute: false,
            server_deaf: true,
            suppressed: false,
            priority_speaker: true,
            recording: false,
            listening_channel_ids: vec![3],
            has_avatar: true,
            avatar_hash: Some("ff".into()),
            has_comment: true,
            comment_hash: Some("ee".into()),
            volume: 120,
            local_mute: false,
            share_volume: 90,
            mumcord_features: None,
            mumcord_bot: None,
        }
    }

    #[test]
    fn a_mumble_user_is_neither_mumcord_nor_a_bot() {
        let user = User::from(user_view());
        assert_eq!(user.session, 5);
        assert_eq!(user.listening_channel_ids, [3]);
        assert!(user.self_mute && user.server_deaf && user.priority_speaker);
        assert_eq!(user.volume, 120);
        assert_eq!(user.share_volume, 90);
        assert!(!user.is_mumcord);
        assert!(user.mumcord_features.is_empty());
        assert_eq!(user.product, None);
        assert_eq!(user.version, None);
        assert_eq!(user.bot, None);
    }

    #[test]
    fn a_mumcord_bot_names_its_product_and_modules() {
        let mut view = user_view();
        view.mumcord_features = Some(vec!["history".into()]);
        view.mumcord_bot = Some(mumcord_engine::mumcord::Bot {
            name: "Archivist".into(),
            product: "mumbot".into(),
            version: Some("1.2.0".into()),
            modules: vec!["history".into()],
            voice: false,
        });
        let user = User::from(view);
        assert!(user.is_mumcord);
        assert_eq!(user.mumcord_features, ["history"]);
        assert_eq!(user.product.as_deref(), Some("mumbot"));
        assert_eq!(user.version.as_deref(), Some("1.2.0"));
        assert_eq!(
            user.bot,
            Some(UserBot {
                voice: false,
                modules: vec!["history".into()],
            })
        );
    }

    #[test]
    fn a_profile_keeps_comment_avatar_and_note() {
        let profile = PersonProfile::from(ProfileView {
            comment: Some("<b>hi</b>".into()),
            avatar: None,
            note: "met at the meetup".into(),
        });
        assert_eq!(profile.comment.as_deref(), Some("<b>hi</b>"));
        assert_eq!(profile.avatar, None);
        assert_eq!(profile.note, "met at the meetup");
    }

    #[test]
    fn per_person_controls_need_a_connection_to_the_server() {
        let t = TestApp::new();
        let codes = [
            person_set_volume(t.engine(), 1, 5, 100)
                .expect_err("volume")
                .code,
            person_set_share_volume(t.engine(), 1, 5, 100)
                .expect_err("share volume")
                .code,
            person_set_local_mute(t.engine(), 1, 5, true)
                .expect_err("mute")
                .code,
            person_set_note(t.engine(), 1, 5, "note".into())
                .expect_err("note")
                .code,
            t.block_on(person_move(t.engine(), 1, 5, 2))
                .expect_err("move")
                .code,
            t.block_on(person_profile(t.engine(), 1, 5))
                .expect_err("profile")
                .code,
        ];
        assert!(
            codes.iter().all(|c| *c == ErrorCode::NotConnected),
            "{codes:?}"
        );
    }
}
