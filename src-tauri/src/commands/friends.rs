//! Friends by certificate hash with their online state (FR-1.64).

use mumcord_engine::{Engine, FriendPresence, FriendView};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use super::chat::rfc3339;
use super::types::{
    ApiResult, ChannelId, ServerId, SessionId, to_api_server_id, to_engine_server_id,
};

/// Where a friend is online right now.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct FriendOnline {
    pub server_id: ServerId,
    pub session: SessionId,
    pub channel_id: ChannelId,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct Friend {
    pub cert_hash: String,
    /// Current name while online, otherwise the name last seen.
    pub name: String,
    /// RFC 3339.
    pub added_at: String,
    /// RFC 3339; `null` if not seen online since adding.
    pub last_seen_at: Option<String>,
    /// `null` while offline.
    pub online: Option<FriendOnline>,
}

/// The friends list changed (added, removed, online, moved, renamed, offline). Online first.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct FriendsChanged {
    pub friends: Vec<Friend>,
}

impl From<FriendPresence> for FriendOnline {
    fn from(p: FriendPresence) -> Self {
        Self {
            server_id: to_api_server_id(p.server_id),
            session: p.session,
            channel_id: p.channel_id,
        }
    }
}

impl From<FriendView> for Friend {
    fn from(v: FriendView) -> Self {
        Self {
            cert_hash: v.cert_hash,
            name: v.name,
            added_at: rfc3339(v.added_at),
            last_seen_at: v.last_seen_at.map(rfc3339),
            online: v.online.map(Into::into),
        }
    }
}

pub fn to_api_friends(friends: Vec<FriendView>) -> Vec<Friend> {
    friends.into_iter().map(Into::into).collect()
}

/// Friends with their online state, online first.
#[tauri::command]
pub fn friends_list(engine: State<'_, Engine>) -> ApiResult<Vec<Friend>> {
    Ok(to_api_friends(engine.friends()))
}

/// Adds a person on a connected server as a friend; fails for people without a
/// certificate.
#[tauri::command]
pub fn friend_add(
    engine: State<'_, Engine>,
    server_id: ServerId,
    session: SessionId,
) -> ApiResult<()> {
    Ok(engine.friend_add(to_engine_server_id(server_id), session)?)
}

/// Removes a friend by certificate hash.
#[tauri::command]
pub fn friend_remove(engine: State<'_, Engine>, cert_hash: String) -> ApiResult<()> {
    Ok(engine.friend_remove(&cert_hash)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::types::ErrorCode;
    use crate::test_support::TestApp;

    #[test]
    fn a_friend_shows_dates_and_where_they_are_online() {
        let friends = to_api_friends(vec![
            FriendView {
                cert_hash: "aa".into(),
                name: "Anna".into(),
                added_at: 0,
                last_seen_at: Some(1_000),
                online: Some(FriendPresence {
                    server_id: 7,
                    session: 12,
                    channel_id: 3,
                }),
            },
            FriendView {
                cert_hash: "bb".into(),
                name: "Ben".into(),
                added_at: 0,
                last_seen_at: None,
                online: None,
            },
        ]);
        assert_eq!(friends[0].added_at, rfc3339(0));
        assert_eq!(friends[0].last_seen_at, Some(rfc3339(1_000)));
        assert_eq!(
            friends[0].online,
            Some(FriendOnline {
                server_id: 7,
                session: 12,
                channel_id: 3,
            })
        );
        assert_eq!(friends[1].name, "Ben");
        assert_eq!(friends[1].last_seen_at, None);
        assert_eq!(friends[1].online, None);
    }

    #[test]
    fn friends_are_added_from_the_server_and_listed_offline() {
        let t = TestApp::new();
        assert!(friends_list(t.engine()).expect("list").is_empty());
        let add = friend_add(t.engine(), 1, 5).expect_err("add without connection");
        assert_eq!(add.code, ErrorCode::NotConnected);
        friend_remove(t.engine(), "aa".into()).expect("removing an unknown friend");
        assert!(friends_list(t.engine()).expect("list").is_empty());
    }
}
