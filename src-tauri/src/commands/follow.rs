//! Following channels and unread counts (FR-1.31).

use mumcord_engine::{Engine, FollowAllSummary as EngineSummary};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use super::types::{ApiResult, ChannelId, Conversation, ServerId, to_engine_server_id};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct FollowedChannelsChanged {
    pub server_id: ServerId,
    pub channel_ids: Vec<ChannelId>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct UnreadChanged {
    pub server_id: ServerId,
    pub conversation: Conversation,
    pub count: u32,
}

/// Starts listening to the channel with its audio muted locally.
/// Fails with `serverTooOld`, `permissionDenied` or `listenerLimitReached`.
#[tauri::command]
pub async fn channel_follow(
    engine: State<'_, Engine>,
    server_id: ServerId,
    channel_id: ChannelId,
) -> ApiResult<()> {
    Ok(engine
        .channel_follow(to_engine_server_id(server_id), channel_id)
        .await?)
}

#[tauri::command]
pub fn channel_unfollow(
    engine: State<'_, Engine>,
    server_id: ServerId,
    channel_id: ChannelId,
) -> ApiResult<()> {
    Ok(engine.channel_unfollow(to_engine_server_id(server_id), channel_id)?)
}

/// Outcome of "Follow all channels" (QA.13); already followed channels are not counted.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct FollowAllSummary {
    pub followed: u32,
    /// Skipped because the server's listener limit was reached.
    pub limit_reached: u32,
    /// Skipped because the user may not listen to them.
    pub not_allowed: u32,
    /// Skipped because the server did not answer in time.
    pub no_answer: u32,
}

impl From<EngineSummary> for FollowAllSummary {
    fn from(s: EngineSummary) -> Self {
        Self {
            followed: s.followed,
            limit_reached: s.limit_reached,
            not_allowed: s.not_allowed,
            no_answer: s.no_answer,
        }
    }
}

/// Follows every channel the user may listen to, except the own voice channel; stops at the
/// server's listener limit. Fails with `serverTooOld`.
#[tauri::command]
pub async fn channel_follow_all(
    engine: State<'_, Engine>,
    server_id: ServerId,
) -> ApiResult<FollowAllSummary> {
    Ok(engine
        .channel_follow_all(to_engine_server_id(server_id))
        .await?
        .into())
}

#[tauri::command]
pub fn channel_unfollow_all(engine: State<'_, Engine>, server_id: ServerId) -> ApiResult<()> {
    Ok(engine.channel_unfollow_all(to_engine_server_id(server_id))?)
}

/// Tells the backend which conversation is open in the chat column (`shown`) or that it
/// closed. Messages from the server itself that name no channel are placed there (spec 24
/// FR-24.22).
#[tauri::command]
pub fn conversation_shown(
    engine: State<'_, Engine>,
    server_id: ServerId,
    conversation: Conversation,
    shown: bool,
) {
    engine.conversation_shown(to_engine_server_id(server_id), conversation.into(), shown);
}

/// Resets the unread count of a conversation.
#[tauri::command]
pub fn conversation_mark_read(
    engine: State<'_, Engine>,
    server_id: ServerId,
    conversation: Conversation,
) -> ApiResult<()> {
    Ok(engine.conversation_mark_read(to_engine_server_id(server_id), conversation.into())?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::types::ErrorCode;
    use crate::test_support::TestApp;

    #[test]
    fn following_needs_a_connection_to_the_server() {
        let t = TestApp::new();
        let channel = Conversation::Channel { channel_id: 3 };
        let follow = t
            .block_on(channel_follow(t.engine(), 1, 3))
            .expect_err("follow");
        assert_eq!(follow.code, ErrorCode::NotConnected);
        let all = t
            .block_on(channel_follow_all(t.engine(), 1))
            .expect_err("follow all");
        assert_eq!(all.code, ErrorCode::NotConnected);
        assert_eq!(
            channel_unfollow(t.engine(), 1, 3)
                .expect_err("unfollow")
                .code,
            ErrorCode::NotConnected
        );
        assert_eq!(
            channel_unfollow_all(t.engine(), 1)
                .expect_err("unfollow all")
                .code,
            ErrorCode::NotConnected
        );
        assert_eq!(
            conversation_mark_read(t.engine(), 1, channel.clone())
                .expect_err("mark read")
                .code,
            ErrorCode::NotConnected
        );
        // Showing a conversation of a server that is not connected is simply ignored.
        conversation_shown(t.engine(), 1, channel, true);
    }

    #[test]
    fn the_follow_all_summary_keeps_every_count() {
        let summary = FollowAllSummary::from(EngineSummary {
            followed: 4,
            limit_reached: 3,
            not_allowed: 2,
            no_answer: 1,
        });
        assert_eq!(
            summary,
            FollowAllSummary {
                followed: 4,
                limit_reached: 3,
                not_allowed: 2,
                no_answer: 1,
            }
        );
    }
}
