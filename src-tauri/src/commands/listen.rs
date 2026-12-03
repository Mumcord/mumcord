//! Listening to channels without joining them (spec 17).

use mumcord_engine::Engine;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use super::types::{ApiResult, ChannelId, ServerId, to_engine_server_id};

/// A channel whose voices are played through listening, and its level.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct ListenedChannel {
    pub channel_id: ChannelId,
    /// 0–150 in steps of 5; 0 keeps the channel listened but silent.
    pub volume_percent: u8,
    /// "Lower while my channel talks" is on for this channel.
    pub lower_while_talking: bool,
}

impl From<mumcord_engine::ListenedChannelView> for ListenedChannel {
    fn from(view: mumcord_engine::ListenedChannelView) -> Self {
        Self {
            channel_id: view.channel_id,
            volume_percent: view.volume_percent,
            lower_while_talking: view.lower_while_talking,
        }
    }
}

/// The channels whose voices are played through listening, sorted by id; the server
/// confirmed each. Also sent when one's volume changed.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ListenedChannelsChanged {
    pub server_id: ServerId,
    pub channels: Vec<ListenedChannel>,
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

/// Sets the volume of a listened channel in percent, 0–150 (0 = muted). It multiplies with
/// each person's own volume. `save` remembers it for the channel, also after listening stops;
/// pass `false` while a slider is dragged and `true` when the drag ends.
/// Fails with `invalidInput` above 150.
#[tauri::command]
#[specta::specta]
pub fn channel_set_listen_volume(
    engine: State<'_, Engine>,
    server_id: ServerId,
    channel_id: ChannelId,
    percent: u8,
    save: bool,
) -> ApiResult<()> {
    Ok(engine.channel_set_listen_volume(
        to_engine_server_id(server_id),
        channel_id,
        percent,
        save,
    )?)
}

/// Switches "Lower while my channel talks" for a channel: while on, the channel drops to the
/// `listenDuckingPercent` setting whenever someone in the own channel talks. Remembered per
/// server and channel like the volume.
#[tauri::command]
#[specta::specta]
pub fn channel_set_listen_lowering(
    engine: State<'_, Engine>,
    server_id: ServerId,
    channel_id: ChannelId,
    lower: bool,
) -> ApiResult<()> {
    Ok(engine.channel_set_listen_lowering(to_engine_server_id(server_id), channel_id, lower)?)
}

/// Level of auto-lowered listened channels, 0.0–1.0 as a share of each channel's own volume:
/// the lowered level while someone in the own channel talks, 1 otherwise. Sent by the same
/// ducking logic as `screen_share_set_sound_level`; the mixer does the fades.
#[tauri::command]
#[specta::specta]
pub fn listen_set_lowered_level(engine: State<'_, Engine>, level: f32) -> ApiResult<()> {
    engine.listen_set_lowered_level(level);
    Ok(())
}
