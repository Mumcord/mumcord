//! Channel tree, joining channels and channel passwords (FR-1.15, FR-1.16, FR-2.78).

use mumcord_engine::{ChannelPasswordState, ChannelPasswordView, ChannelView, Engine};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use super::chat::rfc3339;
use super::types::{ApiResult, ChannelId, ServerId, to_engine_server_id};

/// What the server's ACL allows the own user in a channel (from PermissionQuery).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct ChannelPermissions {
    pub enter: bool,
    pub text_message: bool,
    pub listen: bool,
    /// Only meaningful on the root channel: "Register self" (FR-1.34).
    pub register_self: bool,
    pub speak: bool,
    pub whisper: bool,
    /// Edit the channel's ACL; only true once the server confirmed it.
    pub write: bool,
    /// Move other people out of this channel (drag a person, "Move users here…"); only true
    /// once the server confirmed it.
    pub move_users: bool,
    /// Ban right, granted on the root channel; decides whether the Ban list entry shows
    /// (Epic 4, issue #254).
    pub ban: bool,
    /// Kick right, granted on the root channel; decides whether "Kick…" shows in a person's menu
    /// (Epic 4, issue #253).
    pub kick: bool,
    /// Server-mute, deafen or un-suppress people here; only true once the server confirmed it (#248).
    pub mute_deafen: bool,
    /// Create channels below this one (#248).
    pub make_channel: bool,
    /// Create temporary channels below this one (#248).
    pub make_temp_channel: bool,
    /// Link and unlink this channel (#248).
    pub link_channel: bool,
    /// Register other people (root channel, #248).
    pub register: bool,
    /// Reset other people's comment and avatar (root channel, #248).
    pub reset_user_content: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct ChannelInfo {
    pub id: ChannelId,
    /// `null` for the root channel.
    pub parent_id: Option<ChannelId>,
    pub name: String,
    /// Sort position among siblings (ties sorted by name).
    pub position: i32,
    pub permissions: ChannelPermissions,
    /// Sanitized description HTML; `null` when there is none or it has not been fetched yet.
    pub description: Option<String>,
    /// True when the channel has a description, even if only its hash is known yet; then
    /// `channel_description_request` fetches the text (FR-1.48b).
    pub has_description: bool,
    /// User limit; `null` when the channel has none (the server's limit still applies).
    pub max_users: Option<u32>,
    pub temporary: bool,
    /// Channels linked to this one, sorted by id.
    pub links: Vec<ChannelId>,
    /// Entering needs a password (access token) or group membership.
    pub enter_restricted: bool,
}

/// A channel was added or changed.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ChannelUpserted {
    pub server_id: ServerId,
    pub channel: ChannelInfo,
}

/// Several channels changed at once, e.g. a burst of permission answers after connecting; sent
/// as one event so the UI updates once instead of once per channel.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ChannelsUpserted {
    pub server_id: ServerId,
    pub channels: Vec<ChannelInfo>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ChannelRemoved {
    pub server_id: ServerId,
    pub channel_id: ChannelId,
}

/// What the channel-password dialog shows for a refused join (FR-2.78).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum ChannelPasswordStep {
    /// The join was refused: ask for a password.
    Required,
    /// The typed password was refused too.
    Wrong,
    /// The attempt is over (joined, or refused for another reason).
    Ended,
}

impl From<ChannelPasswordState> for ChannelPasswordStep {
    fn from(state: ChannelPasswordState) -> Self {
        match state {
            ChannelPasswordState::Required => Self::Required,
            ChannelPasswordState::Wrong => Self::Wrong,
            ChannelPasswordState::Ended => Self::Ended,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ChannelPasswordPrompt {
    pub server_id: ServerId,
    pub channel_id: ChannelId,
    pub step: ChannelPasswordStep,
}

/// A stored channel password without the password itself (FR-2.78, issue #146).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct SavedChannelPassword {
    /// The user's own name; `null` shows the channels, or "Password N" without any.
    pub label: Option<String>,
    /// The channels the password was entered for.
    pub channels: Vec<SavedPasswordChannel>,
    /// RFC 3339; `null` if not used since Mumcord remembers it.
    pub last_used_at: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct SavedPasswordChannel {
    pub channel_id: ChannelId,
    /// Path below the root as the channel was named then.
    pub path: Vec<String>,
    /// `false` when the channel was renamed or removed; `null` while not connected.
    pub found: Option<bool>,
}

impl From<ChannelPasswordView> for SavedChannelPassword {
    fn from(v: ChannelPasswordView) -> Self {
        Self {
            label: v.label,
            channels: v
                .channels
                .into_iter()
                .map(|c| SavedPasswordChannel {
                    channel_id: c.channel_id,
                    path: c.path,
                    found: c.found,
                })
                .collect(),
            last_used_at: v.last_used_at.map(rfc3339),
        }
    }
}

impl From<ChannelView> for ChannelInfo {
    fn from(v: ChannelView) -> Self {
        Self {
            id: v.id,
            parent_id: v.parent_id,
            name: v.name,
            position: v.position,
            permissions: ChannelPermissions {
                enter: v.permissions.enter,
                text_message: v.permissions.text_message,
                listen: v.permissions.listen,
                register_self: v.permissions.register_self,
                speak: v.permissions.speak,
                whisper: v.permissions.whisper,
                write: v.permissions.write,
                move_users: v.permissions.move_users,
                ban: v.permissions.ban,
                kick: v.permissions.kick,
                mute_deafen: v.permissions.mute_deafen,
                make_channel: v.permissions.make_channel,
                make_temp_channel: v.permissions.make_temp_channel,
                link_channel: v.permissions.link_channel,
                register: v.permissions.register,
                reset_user_content: v.permissions.reset_user_content,
            },
            description: v.description,
            has_description: v.has_description,
            max_users: v.max_users,
            temporary: v.temporary,
            links: v.links,
            enter_restricted: v.enter_restricted,
        }
    }
}

/// Enters the channel's voice; fails with `permissionDenied` if not permitted.
#[tauri::command]
pub fn channel_join(
    engine: State<'_, Engine>,
    server_id: ServerId,
    channel_id: ChannelId,
) -> ApiResult<()> {
    Ok(engine.join_channel(to_engine_server_id(server_id), channel_id)?)
}

/// Stops voice on the voice server but keeps every connection: the server turns read-only
/// (self-deafened) and no server has voice until the next explicit join.
#[tauri::command]
pub fn voice_leave(engine: State<'_, Engine>) -> ApiResult<()> {
    engine.leave_voice();
    Ok(())
}

/// Retries a refused join with a channel password, which is stored for the server; the
/// outcome arrives as `channelPasswordPrompt` (FR-2.78).
#[tauri::command]
pub async fn channel_join_with_password(
    engine: State<'_, Engine>,
    server_id: ServerId,
    channel_id: ChannelId,
    password: String,
) -> ApiResult<()> {
    Ok(engine
        .channel_join_with_password(to_engine_server_id(server_id), channel_id, password)
        .await?)
}

/// The stored channel passwords of a server, in order, with the channels they were entered
/// for; the passwords themselves are never handed out.
#[tauri::command]
pub async fn channel_passwords(
    engine: State<'_, Engine>,
    server_id: ServerId,
) -> ApiResult<Vec<SavedChannelPassword>> {
    Ok(engine
        .channel_passwords(to_engine_server_id(server_id))
        .await?
        .into_iter()
        .map(Into::into)
        .collect())
}

/// Names a stored channel password by its position; an empty label goes back to the default.
#[tauri::command]
pub async fn channel_password_rename(
    engine: State<'_, Engine>,
    server_id: ServerId,
    index: u32,
    label: String,
) -> ApiResult<()> {
    Ok(engine
        .channel_password_rename(to_engine_server_id(server_id), index, label)
        .await?)
}

/// Removes stored channel passwords by their position in the list.
#[tauri::command]
pub async fn channel_passwords_remove(
    engine: State<'_, Engine>,
    server_id: ServerId,
    indices: Vec<u32>,
) -> ApiResult<()> {
    Ok(engine
        .channel_passwords_remove(to_engine_server_id(server_id), indices)
        .await?)
}

/// Whether an access token is already stored for the server (issue #870); the stored tokens
/// themselves are never handed out.
#[tauri::command]
pub async fn access_token_known(
    engine: State<'_, Engine>,
    server_id: ServerId,
    token: String,
) -> ApiResult<bool> {
    Ok(engine
        .access_token_known(to_engine_server_id(server_id), token)
        .await?)
}

/// Adds an access token to the server, with an optional local-only label; a connected server
/// gets it at once (issue #870).
#[tauri::command]
pub async fn access_token_add(
    engine: State<'_, Engine>,
    server_id: ServerId,
    token: String,
    label: Option<String>,
) -> ApiResult<()> {
    Ok(engine
        .access_token_add(to_engine_server_id(server_id), token, label)
        .await?)
}

/// Fetches a description the server announced only by its hash (FR-1.48b). The text arrives
/// as `ChannelUpserted`; repeated calls for the same description send nothing.
#[tauri::command]
pub fn channel_description_request(
    engine: State<'_, Engine>,
    server_id: ServerId,
    channel_id: ChannelId,
) -> ApiResult<()> {
    Ok(engine.channel_description_request(to_engine_server_id(server_id), channel_id)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::servers::{PasswordUpdate, ServerInput, server_add};
    use crate::commands::types::ErrorCode;
    use crate::test_support::{TestApp, random_password};

    #[test]
    fn access_tokens_are_kept_per_saved_server() {
        let t = TestApp::new();
        let server = t
            .block_on(server_add(
                t.engine(),
                ServerInput {
                    label: "Home".into(),
                    address: "voice.example.org".into(),
                    port: 64738,
                    username: "Anna".into(),
                    password: PasswordUpdate::Keep,
                },
            ))
            .expect("add server");
        let id = server.id;
        assert!(
            !t.block_on(access_token_known(t.engine(), id, "raid".into()))
                .expect("known")
        );
        t.block_on(access_token_add(t.engine(), id, "raid\n".into(), None))
            .expect("add");
        t.block_on(access_token_add(
            t.engine(),
            id,
            "guild".into(),
            Some("Guild".into()),
        ))
        .expect("add");
        assert!(
            t.block_on(access_token_known(t.engine(), id, "raid".into()))
                .expect("known")
        );
        let empty = t.block_on(access_token_add(t.engine(), id, "  ".into(), None));
        assert_eq!(empty.err().map(|e| e.code), Some(ErrorCode::InvalidInput));

        let saved = t.block_on(channel_passwords(t.engine(), id)).expect("list");
        let labels: Vec<Option<String>> = saved.iter().map(|p| p.label.clone()).collect();
        assert_eq!(labels, [None, Some("Guild".into())]);
        assert!(saved.iter().all(|p| p.channels.is_empty()));

        t.block_on(channel_password_rename(t.engine(), id, 0, "Raid".into()))
            .expect("rename");
        t.block_on(channel_passwords_remove(t.engine(), id, vec![1]))
            .expect("remove");
        let saved = t.block_on(channel_passwords(t.engine(), id)).expect("list");
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].label.as_deref(), Some("Raid"));
    }

    #[test]
    fn joining_needs_a_connection() {
        let t = TestApp::new();
        let not_connected = Some(ErrorCode::NotConnected);
        assert_eq!(
            channel_join(t.engine(), 9, 1).err().map(|e| e.code),
            not_connected
        );
        assert_eq!(
            t.block_on(channel_join_with_password(
                t.engine(),
                9,
                1,
                random_password()
            ))
            .err()
            .map(|e| e.code),
            not_connected
        );
        assert_eq!(
            channel_description_request(t.engine(), 9, 1)
                .err()
                .map(|e| e.code),
            not_connected
        );
        // Leaving voice without being in a channel is harmless.
        assert_eq!(voice_leave(t.engine()), Ok(()));
    }

    #[test]
    fn password_views_and_steps_reach_the_ui() {
        assert_eq!(
            ChannelPasswordStep::from(ChannelPasswordState::Required),
            ChannelPasswordStep::Required
        );
        assert_eq!(
            ChannelPasswordStep::from(ChannelPasswordState::Wrong),
            ChannelPasswordStep::Wrong
        );
        assert_eq!(
            ChannelPasswordStep::from(ChannelPasswordState::Ended),
            ChannelPasswordStep::Ended
        );
        let saved = SavedChannelPassword::from(ChannelPasswordView {
            label: Some("Raid".into()),
            channels: vec![mumcord_engine::ChannelPasswordChannel {
                channel_id: 4,
                path: vec!["Games".into(), "Raid".into()],
                found: Some(true),
            }],
            last_used_at: Some(0),
        });
        assert_eq!(
            saved,
            SavedChannelPassword {
                label: Some("Raid".into()),
                channels: vec![SavedPasswordChannel {
                    channel_id: 4,
                    path: vec!["Games".into(), "Raid".into()],
                    found: Some(true),
                }],
                last_used_at: Some(rfc3339(0)),
            }
        );
    }

    #[test]
    fn a_channel_view_keeps_every_right() {
        let permissions = mumcord_engine::ChannelPermissions {
            enter: true,
            text_message: false,
            listen: true,
            register_self: false,
            speak: true,
            whisper: false,
            write: true,
            move_users: false,
            ban: true,
            kick: false,
            mute_deafen: true,
            make_channel: false,
            make_temp_channel: true,
            link_channel: false,
            register: true,
            reset_user_content: false,
        };
        let info = ChannelInfo::from(ChannelView {
            id: 3,
            parent_id: Some(0),
            name: "Raid".into(),
            position: -1,
            permissions,
            description: None,
            has_description: true,
            max_users: Some(5),
            temporary: true,
            links: vec![1, 2],
            enter_restricted: true,
        });
        assert_eq!(
            info,
            ChannelInfo {
                id: 3,
                parent_id: Some(0),
                name: "Raid".into(),
                position: -1,
                permissions: ChannelPermissions {
                    enter: true,
                    text_message: false,
                    listen: true,
                    register_self: false,
                    speak: true,
                    whisper: false,
                    write: true,
                    move_users: false,
                    ban: true,
                    kick: false,
                    mute_deafen: true,
                    make_channel: false,
                    make_temp_channel: true,
                    link_channel: false,
                    register: true,
                    reset_user_content: false,
                },
                description: None,
                has_description: true,
                max_users: Some(5),
                temporary: true,
                links: vec![1, 2],
                enter_restricted: true,
            }
        );
    }
}
