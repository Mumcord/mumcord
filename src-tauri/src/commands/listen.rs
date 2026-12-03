//! Listening to channels without joining them (spec 17).

use mumcord_engine::Engine;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use super::types::{ApiResult, ChannelId, ServerId, to_engine_server_id};

/// The channels whose voices are played through listening; the server confirmed each.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ListenedChannelsChanged {
    pub server_id: ServerId,
    pub channel_ids: Vec<ChannelId>,
}

/// Listening to a channel ended without the user's doing: the permission or the channel is
/// gone. `channel_name` is untrusted plain text from the server.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ListenEnded {
    pub server_id: ServerId,
    pub channel_id: ChannelId,
    pub channel_name: String,
}

/// After a connect the server did not take back `count` listened channels. They stay
/// remembered and are tried again on the next connect.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ListenRestoreFailed {
    pub server_id: ServerId,
    pub count: u32,
}

/// Starts playing the channel's voices while the user stays in their own channel. Returns
/// once the server confirmed.
/// Fails with `serverTooOld`, `permissionDenied` or `listenerLimitReached`.
#[tauri::command]
#[specta::specta]
pub async fn channel_listen(
    engine: State<'_, Engine>,
    server_id: ServerId,
    channel_id: ChannelId,
) -> ApiResult<()> {
    Ok(engine
        .channel_listen(to_engine_server_id(server_id), channel_id)
        .await?)
}

/// Stops playing the channel's voices; following it, if switched on, goes on.
#[tauri::command]
#[specta::specta]
pub fn channel_unlisten(
    engine: State<'_, Engine>,
    server_id: ServerId,
    channel_id: ChannelId,
) -> ApiResult<()> {
    Ok(engine.channel_unlisten(to_engine_server_id(server_id), channel_id)?)
}
