//! Message notifications: toast or system notification per new message (FR-1.48c, QA.16).

use mumcord_engine::Engine;
use mumcord_engine::sounds::Sound;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use super::events::NotifyEvent;
use super::types::{ApiResult, ChannelId, Conversation, ServerId, to_engine_server_id};
use crate::notifications;

/// One new message as the UI would announce it. Texts are translated and plain (no HTML).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MessageNotice {
    pub server_id: ServerId,
    pub conversation: Conversation,
    /// The message announced; a click on the system notification scrolls to it. `null` for
    /// notices that are not about one message (activity events).
    pub message_id: Option<String>,
    /// The UI currently shows this chat (selected, not covered by settings).
    pub on_screen: bool,
    /// Notification title, e.g. "#Raid" or "5 new messages in #Raid".
    pub summary: String,
    /// E.g. "Alice: see you at eight".
    pub body: String,
    /// Label of the click action, e.g. "Open chat" (some desktops show it as a button).
    pub action_label: String,
    /// The message mentions the user: plays the mention ping instead of the message sound.
    pub mention: bool,
}

/// What became of a new message.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum NotifyOutcome {
    /// Nothing to show (chat on screen, setting, or window in the background with "In-app").
    None,
    /// The UI shows its in-app toast.
    Toast,
    /// A system notification was shown.
    Desktop,
}

/// The user clicked a system notification; the window is already in front. Show the server
/// and open this chat at this message. A chat or message that is gone by now opens the closest
/// place that is still there (the UI's part).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct NotificationActivated {
    /// The server the chat belongs to; the UI brings it into view first.
    pub server_id: ServerId,
    pub conversation: Conversation,
    /// The message to scroll to and highlight, if the notification announced one.
    pub message_id: Option<String>,
}

impl From<&MessageNotice> for NotificationActivated {
    fn from(notice: &MessageNotice) -> Self {
        Self {
            server_id: notice.server_id,
            conversation: notice.conversation.clone(),
            message_id: notice.message_id.clone(),
        }
    }
}

/// Decides by window focus and the notification setting; shows the system notification itself.
#[tauri::command]
pub async fn notify_message(
    app: AppHandle,
    engine: State<'_, Engine>,
    notice: MessageNotice,
) -> ApiResult<NotifyOutcome> {
    // Do Not Disturb (FR-3.111): no sound, toast or system notification; the badges count on.
    if crate::dnd::active(&app) || notifications::server_muted(&app, notice.server_id).await {
        return Ok(NotifyOutcome::None);
    }
    // A mention whose own choice has no notification notifies like any message (#1115).
    let events = engine.settings()?.events;
    let mode = if notice.mention && events.mention.notification() {
        events.mention
    } else {
        events.message
    }
    .mode();
    // The sound follows its own part of the choice; no session just means no sound.
    if let Err(e) = engine.message_sound(
        to_engine_server_id(notice.server_id),
        &notice.conversation.clone().into(),
        notice.mention,
    ) {
        tracing::debug!(error = %e, "message sound skipped");
    }
    Ok(notifications::notify(&app, mode, notice).await)
}

/// One new activity-feed event as the UI would announce it (#597). Texts are translated and plain.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct ActivityNotice {
    /// The event whose choice decides (#1115); `null` for other notices (the relay warning),
    /// which follow the message choice.
    pub event: Option<NotifyEvent>,
    /// The server presence event is someone leaving (its sound differs from joining).
    pub left: bool,
    pub server_id: ServerId,
    /// The channel the event happened in; clicking the notification opens its chat, where the
    /// share, party or activity is shown.
    pub channel_id: ChannelId,
    /// E.g. "Night Owls".
    pub summary: String,
    /// E.g. "Ben started a screen share in #Lobby".
    pub body: String,
    pub action_label: String,
}

/// Like `notify_message`: Do Not Disturb, a muted server, the window focus and the event's
/// choice decide between nothing, the in-app toast and a system notification. The server-wide
/// presence and plugin activity also play their sound here; every other event's sound comes
/// from the engine's sound hub, which saw the event itself.
#[tauri::command]
pub async fn notify_activity(
    app: AppHandle,
    engine: State<'_, Engine>,
    notice: ActivityNotice,
) -> ApiResult<NotifyOutcome> {
    if crate::dnd::active(&app) || notifications::server_muted(&app, notice.server_id).await {
        return Ok(NotifyOutcome::None);
    }
    let events = engine.settings()?.events;
    let choice = match notice.event {
        None => events.message,
        Some(event) => events.get(event.into()),
    };
    if choice.sound()
        && let Some(sound) = notice.event.and_then(|e| ui_sound(e, notice.left))
    {
        engine.play_event_sound(sound);
    }
    Ok(notifications::notify(&app, choice.mode(), notice.into()).await)
}

/// Activity is shown like a message in its channel, never as a mention.
impl From<ActivityNotice> for MessageNotice {
    fn from(notice: ActivityNotice) -> Self {
        Self {
            server_id: notice.server_id,
            conversation: Conversation::Channel {
                channel_id: notice.channel_id,
            },
            message_id: None,
            on_screen: false,
            summary: notice.summary,
            body: notice.body,
            action_label: notice.action_label,
            mention: false,
        }
    }
}

/// The sound of an event only the UI notices (#1115); `None` for events whose sound the hub
/// plays itself.
fn ui_sound(event: NotifyEvent, left: bool) -> Option<Sound> {
    match event {
        NotifyEvent::ServerPresence if left => Some(Sound::ServerLeft),
        NotifyEvent::ServerPresence => Some(Sound::ServerJoined),
        NotifyEvent::PluginActivity => Some(Sound::PluginActivity),
        NotifyEvent::PluginEvent => Some(Sound::PluginEvent),
        _ => None,
    }
}

/// The user opened this chat: its system notification is outdated.
#[tauri::command]
pub async fn notification_dismiss(
    app: AppHandle,
    server_id: ServerId,
    conversation: Conversation,
) -> ApiResult<()> {
    notifications::dismiss(&app, server_id, &conversation).await;
    Ok(())
}

// Showing a notice needs the real app (focus, Do Not Disturb, system notifications); the tests
// cover which sound plays here and what the notice says.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ui_noticed_events_play_their_sound_here() {
        assert_eq!(
            ui_sound(NotifyEvent::ServerPresence, false),
            Some(Sound::ServerJoined)
        );
        assert_eq!(
            ui_sound(NotifyEvent::ServerPresence, true),
            Some(Sound::ServerLeft)
        );
        assert_eq!(
            ui_sound(NotifyEvent::PluginActivity, false),
            Some(Sound::PluginActivity)
        );
        assert_eq!(
            ui_sound(NotifyEvent::PluginEvent, false),
            Some(Sound::PluginEvent)
        );
        for event in [
            NotifyEvent::ShareStarted,
            NotifyEvent::PartyStarted,
            NotifyEvent::ChannelJoins,
            NotifyEvent::Message,
        ] {
            assert_eq!(ui_sound(event, false), None, "{event:?}");
        }
    }

    #[test]
    fn activity_is_noticed_in_its_channel_and_activates_there() {
        let notice = MessageNotice::from(ActivityNotice {
            event: Some(NotifyEvent::ChannelJoins),
            left: false,
            server_id: 2,
            channel_id: 9,
            summary: "Anna joined".into(),
            body: "Lobby".into(),
            action_label: "Show".into(),
        });
        assert_eq!(notice.conversation, Conversation::Channel { channel_id: 9 });
        assert_eq!(notice.message_id, None);
        assert!(!notice.on_screen && !notice.mention);
        assert_eq!(notice.summary, "Anna joined");
        let activated = NotificationActivated::from(&notice);
        assert_eq!(
            activated,
            NotificationActivated {
                server_id: 2,
                conversation: Conversation::Channel { channel_id: 9 },
                message_id: None,
            }
        );
    }
}
