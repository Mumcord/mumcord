//! The event list of Settings → Notifications (#1115): per event Off, Notification, Sound or
//! Both, plus the "System notification" checkbox.

use mumcord_engine::sounds::Sound;
use mumcord_engine::store;
use serde::{Deserialize, Serialize};
use specta::Type;

/// What one event does.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum NotifyWith {
    Off,
    /// An in-app notification.
    Notification,
    Sound,
    Both,
}

impl From<store::NotifyWith> for NotifyWith {
    fn from(with: store::NotifyWith) -> Self {
        match with {
            store::NotifyWith::Off => Self::Off,
            store::NotifyWith::Notification => Self::Notification,
            store::NotifyWith::Sound => Self::Sound,
            store::NotifyWith::Both => Self::Both,
        }
    }
}

impl From<NotifyWith> for store::NotifyWith {
    fn from(with: NotifyWith) -> Self {
        match with {
            NotifyWith::Off => Self::Off,
            NotifyWith::Notification => Self::Notification,
            NotifyWith::Sound => Self::Sound,
            NotifyWith::Both => Self::Both,
        }
    }
}

/// The choice for one event.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct EventNotify {
    pub with: NotifyWith,
    /// "System notification": also shown by the operating system while Mumcord is in the
    /// background. Only used while `with` includes a notification.
    pub system: bool,
}

impl From<store::EventNotify> for EventNotify {
    fn from(e: store::EventNotify) -> Self {
        Self {
            with: e.with.into(),
            system: e.system,
        }
    }
}

impl From<EventNotify> for store::EventNotify {
    fn from(e: EventNotify) -> Self {
        Self {
            with: e.with.into(),
            system: e.system,
        }
    }
}

/// Declares the event list once: the key enum, the settings struct and their conversions.
macro_rules! events {
    ($($(#[$doc:meta])* $field:ident => $variant:ident),+ $(,)?) => {
        /// One event of the list, in the order of the settings page.
        #[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
        #[serde(rename_all = "camelCase")]
        pub enum NotifyEvent {
            $($(#[$doc])* $variant),+
        }

        impl From<NotifyEvent> for store::NotifyEvent {
            fn from(event: NotifyEvent) -> Self {
                match event {
                    $(NotifyEvent::$variant => Self::$variant),+
                }
            }
        }

        impl From<store::NotifyEvent> for NotifyEvent {
            fn from(event: store::NotifyEvent) -> Self {
                match event {
                    $(store::NotifyEvent::$variant => Self::$variant),+
                }
            }
        }

        /// The choice for every event (default: Both; the own mute, deafen and quit: Sound).
        #[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
        #[serde(rename_all = "camelCase")]
        pub struct EventSettings {
            $($(#[$doc])* pub $field: EventNotify),+
        }

        impl From<&store::EventSettings> for EventSettings {
            fn from(s: &store::EventSettings) -> Self {
                Self { $($field: s.$field.into()),+ }
            }
        }

        impl From<EventSettings> for store::EventSettings {
            fn from(s: EventSettings) -> Self {
                Self { $($field: s.$field.into()),+ }
            }
        }
    };
}

events! {
    /// New message in your channel, a followed channel or a private chat.
    message => Message,
    /// Someone mentions you.
    mention => Mention,
    /// Someone joins or leaves your channel.
    channel_joins => ChannelJoins,
    /// Someone connects to or leaves the server, or moves channel.
    server_presence => ServerPresence,
    voice_join => VoiceJoin,
    channel_switch => ChannelSwitch,
    /// Off or Sound only.
    self_mute => SelfMute,
    /// Off or Sound only.
    self_deafen => SelfDeafen,
    hang_up => HangUp,
    /// Off or Sound only.
    quit => Quit,
    party_started => PartyStarted,
    party_joined => PartyJoined,
    party_left => PartyLeft,
    share_started => ShareStarted,
    share_stopped => ShareStopped,
    viewer_started => ViewerStarted,
    viewer_stopped => ViewerStopped,
    camera_started => CameraStarted,
    camera_stopped => CameraStopped,
    own_camera_started => OwnCameraStarted,
    own_camera_stopped => OwnCameraStopped,
    plugin_activity => PluginActivity,
    plugin_event => PluginEvent,
    kicked => Kicked,
    banned => Banned,
}

/// What an [`EventNoticed`] is about; finer than [`NotifyEvent`] where one event has two
/// texts (someone joins or leaves your channel).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum NoticeKind {
    UserJoined,
    UserLeft,
    VoiceJoin,
    ChannelSwitch,
    HangUp,
    PartyJoined,
    PartyLeft,
    ShareStopped,
    ViewerStarted,
    ViewerStopped,
    CameraStarted,
    CameraStopped,
    OwnCameraStarted,
    OwnCameraStopped,
    Kicked,
    Banned,
}

impl NoticeKind {
    /// The kind of a sound the hub notices; `None` for sounds it never notices.
    pub fn of(sound: Sound) -> Option<Self> {
        Some(match sound {
            Sound::UserJoined => Self::UserJoined,
            Sound::UserLeft => Self::UserLeft,
            Sound::VoiceJoin => Self::VoiceJoin,
            Sound::ChannelSwitch => Self::ChannelSwitch,
            Sound::HangUp => Self::HangUp,
            Sound::PartyJoined => Self::PartyJoined,
            Sound::PartyLeft => Self::PartyLeft,
            Sound::ShareStopped => Self::ShareStopped,
            Sound::ViewerStarted => Self::ViewerStarted,
            Sound::ViewerStopped => Self::ViewerStopped,
            Sound::CameraStarted => Self::CameraStarted,
            Sound::CameraStopped => Self::CameraStopped,
            Sound::OwnCameraStarted => Self::OwnCameraStarted,
            Sound::OwnCameraStopped => Self::OwnCameraStopped,
            Sound::Kicked => Self::Kicked,
            Sound::Banned => Self::Banned,
            _ => return None,
        })
    }
}

/// An event only the engine sees happened on the server with voice and its choice includes a
/// notification (#1115). The UI writes the text and asks `notify_activity` how to show it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct EventNoticed {
    pub server_id: super::types::ServerId,
    pub kind: NoticeKind,
    /// The person it is about, if someone else.
    pub session: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_event_converts_both_ways() {
        let mut settings = store::EventSettings::default();
        for (i, event) in store::NotifyEvent::ALL.into_iter().enumerate() {
            assert_eq!(store::NotifyEvent::from(NotifyEvent::from(event)), event);
            settings.get_mut(event).system = i % 2 == 0;
            settings.get_mut(event).with = [
                store::NotifyWith::Off,
                store::NotifyWith::Notification,
                store::NotifyWith::Sound,
                store::NotifyWith::Both,
            ][i % 4];
        }
        let ui = EventSettings::from(&settings);
        assert_eq!(store::EventSettings::from(ui), settings);
    }

    #[test]
    fn the_hubs_notices_have_a_kind() {
        for sound in [
            Sound::UserJoined,
            Sound::UserLeft,
            Sound::VoiceJoin,
            Sound::ChannelSwitch,
            Sound::HangUp,
            Sound::PartyJoined,
            Sound::PartyLeft,
            Sound::ShareStopped,
            Sound::ViewerStarted,
            Sound::ViewerStopped,
            Sound::CameraStarted,
            Sound::CameraStopped,
            Sound::OwnCameraStarted,
            Sound::OwnCameraStopped,
            Sound::Kicked,
            Sound::Banned,
        ] {
            assert!(NoticeKind::of(sound).is_some(), "{sound:?}");
        }
        assert_eq!(NoticeKind::of(Sound::Message), None);
        assert_eq!(NoticeKind::of(Sound::Mute), None);
    }
}
