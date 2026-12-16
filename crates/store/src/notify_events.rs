//! How each event notifies (#1115, FR-1.27): one merged list of events for sounds and
//! notifications. Every event has a choice of Off, Notification (in-app), Sound or Both, plus a
//! "System notification" checkbox that also shows the notification from the operating system
//! while Mumcord is in the background. The user's own mute, deafen and quit offer only Off or
//! Sound.
//!
//! Before #1115 the sounds were switches (`sounds.user_joined` …), messages had one notification
//! mode (`notifications`) and five activity kinds had their own (`activity_notifications`).
//! [`EventSettings::migrate`] turns such a record into the new list without losing a choice; the
//! old keys stay in the record (settings_compat keeps unknown keys), so an older Mumcord still
//! finds them.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::settings::NotificationMode;

/// What one event does: nothing, an in-app notification, a sound or both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotifyWith {
    Off,
    Notification,
    Sound,
    #[default]
    Both,
}

impl NotifyWith {
    /// The choice that shows a notification if `notification` and plays a sound if `sound`.
    pub fn of(notification: bool, sound: bool) -> Self {
        match (notification, sound) {
            (true, true) => Self::Both,
            (true, false) => Self::Notification,
            (false, true) => Self::Sound,
            (false, false) => Self::Off,
        }
    }

    pub fn notification(self) -> bool {
        matches!(self, Self::Notification | Self::Both)
    }

    pub fn sound(self) -> bool {
        matches!(self, Self::Sound | Self::Both)
    }
}

/// The choice for one event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EventNotify {
    pub with: NotifyWith,
    /// "System notification": also shown by the operating system while Mumcord is in the
    /// background. Only used while `with` includes a notification; kept otherwise.
    pub system: bool,
}

impl EventNotify {
    const fn new(with: NotifyWith, system: bool) -> Self {
        Self { with, system }
    }

    /// Plays the event's sound.
    pub fn sound(self) -> bool {
        self.with.sound()
    }

    /// Shows the event's notification inside Mumcord.
    pub fn notification(self) -> bool {
        self.with.notification()
    }

    /// How the notification shows, as the message notifications decide it: nothing, the in-app
    /// toast only, or the toast in front and a system notification in the background.
    pub fn mode(self) -> NotificationMode {
        match (self.notification(), self.system) {
            (false, _) => NotificationMode::Off,
            (true, false) => NotificationMode::InApp,
            (true, true) => NotificationMode::Both,
        }
    }
}

/// One event of the list, in the order of Settings → Notifications. Stored by its snake_case
/// name, like the fields of [`EventSettings`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotifyEvent {
    Message,
    Mention,
    ChannelJoins,
    ServerPresence,
    VoiceJoin,
    ChannelSwitch,
    SelfMute,
    SelfDeafen,
    HangUp,
    Quit,
    PartyStarted,
    PartyJoined,
    PartyLeft,
    ShareStarted,
    ShareStopped,
    ViewerStarted,
    ViewerStopped,
    CameraStarted,
    CameraStopped,
    OwnCameraStarted,
    OwnCameraStopped,
    PluginActivity,
    PluginEvent,
    Kicked,
    Banned,
}

impl NotifyEvent {
    /// Every event, in the order of the settings page.
    pub const ALL: [Self; 25] = [
        Self::Message,
        Self::Mention,
        Self::ChannelJoins,
        Self::ServerPresence,
        Self::VoiceJoin,
        Self::ChannelSwitch,
        Self::SelfMute,
        Self::SelfDeafen,
        Self::HangUp,
        Self::Quit,
        Self::PartyStarted,
        Self::PartyJoined,
        Self::PartyLeft,
        Self::ShareStarted,
        Self::ShareStopped,
        Self::ViewerStarted,
        Self::ViewerStopped,
        Self::CameraStarted,
        Self::CameraStopped,
        Self::OwnCameraStarted,
        Self::OwnCameraStopped,
        Self::PluginActivity,
        Self::PluginEvent,
        Self::Kicked,
        Self::Banned,
    ];

    /// The user's own mute, deafen and quit: feedback for something they just did, so only a
    /// sound or nothing (decision on #1115).
    pub fn sound_only(self) -> bool {
        matches!(self, Self::SelfMute | Self::SelfDeafen | Self::Quit)
    }

    /// Events that start on "Sound" rather than "Both" (#1144): the user's own actions and
    /// people coming and going near them, which used to only play a sound.
    pub fn quiet_by_default(self) -> bool {
        matches!(
            self,
            Self::VoiceJoin
                | Self::ChannelSwitch
                | Self::SelfMute
                | Self::SelfDeafen
                | Self::HangUp
                | Self::Quit
                | Self::OwnCameraStarted
                | Self::OwnCameraStopped
                | Self::ChannelJoins
                | Self::PartyJoined
                | Self::PartyLeft
                | Self::ViewerStarted
                | Self::ViewerStopped
                | Self::CameraStarted
                | Self::CameraStopped
        )
    }
}

/// The choice for every event (#1115). New events and new profiles start with Both, the own
/// actions and people coming and going with Sound (#1144); the system notification starts
/// unticked, as the in-app default of #660.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EventSettings {
    pub message: EventNotify,
    pub mention: EventNotify,
    /// Someone joins or leaves the own channel.
    pub channel_joins: EventNotify,
    /// Someone connects to or leaves the server, or moves between other channels.
    pub server_presence: EventNotify,
    pub voice_join: EventNotify,
    pub channel_switch: EventNotify,
    pub self_mute: EventNotify,
    pub self_deafen: EventNotify,
    pub hang_up: EventNotify,
    pub quit: EventNotify,
    pub party_started: EventNotify,
    pub party_joined: EventNotify,
    pub party_left: EventNotify,
    pub share_started: EventNotify,
    pub share_stopped: EventNotify,
    pub viewer_started: EventNotify,
    pub viewer_stopped: EventNotify,
    /// Someone turns their camera on in the own channel.
    pub camera_started: EventNotify,
    pub camera_stopped: EventNotify,
    /// The user starts sharing their own camera.
    pub own_camera_started: EventNotify,
    pub own_camera_stopped: EventNotify,
    pub plugin_activity: EventNotify,
    pub plugin_event: EventNotify,
    pub kicked: EventNotify,
    pub banned: EventNotify,
}

impl Default for EventSettings {
    fn default() -> Self {
        let mut settings = Self::uniform(EventNotify::new(NotifyWith::Both, false));
        for event in NotifyEvent::ALL
            .into_iter()
            .filter(|e| e.quiet_by_default())
        {
            *settings.get_mut(event) = EventNotify::new(NotifyWith::Sound, false);
        }
        settings
    }
}

impl EventSettings {
    fn uniform(value: EventNotify) -> Self {
        Self {
            message: value,
            mention: value,
            channel_joins: value,
            server_presence: value,
            voice_join: value,
            channel_switch: value,
            self_mute: value,
            self_deafen: value,
            hang_up: value,
            quit: value,
            party_started: value,
            party_joined: value,
            party_left: value,
            share_started: value,
            share_stopped: value,
            viewer_started: value,
            viewer_stopped: value,
            camera_started: value,
            camera_stopped: value,
            own_camera_started: value,
            own_camera_stopped: value,
            plugin_activity: value,
            plugin_event: value,
            kicked: value,
            banned: value,
        }
    }

    /// The choice for `event`.
    pub fn get(&self, event: NotifyEvent) -> EventNotify {
        let mut copy = *self;
        *copy.get_mut(event)
    }

    pub fn get_mut(&mut self, event: NotifyEvent) -> &mut EventNotify {
        match event {
            NotifyEvent::Message => &mut self.message,
            NotifyEvent::Mention => &mut self.mention,
            NotifyEvent::ChannelJoins => &mut self.channel_joins,
            NotifyEvent::ServerPresence => &mut self.server_presence,
            NotifyEvent::VoiceJoin => &mut self.voice_join,
            NotifyEvent::ChannelSwitch => &mut self.channel_switch,
            NotifyEvent::SelfMute => &mut self.self_mute,
            NotifyEvent::SelfDeafen => &mut self.self_deafen,
            NotifyEvent::HangUp => &mut self.hang_up,
            NotifyEvent::Quit => &mut self.quit,
            NotifyEvent::PartyStarted => &mut self.party_started,
            NotifyEvent::PartyJoined => &mut self.party_joined,
            NotifyEvent::PartyLeft => &mut self.party_left,
            NotifyEvent::ShareStarted => &mut self.share_started,
            NotifyEvent::ShareStopped => &mut self.share_stopped,
            NotifyEvent::ViewerStarted => &mut self.viewer_started,
            NotifyEvent::ViewerStopped => &mut self.viewer_stopped,
            NotifyEvent::CameraStarted => &mut self.camera_started,
            NotifyEvent::CameraStopped => &mut self.camera_stopped,
            NotifyEvent::OwnCameraStarted => &mut self.own_camera_started,
            NotifyEvent::OwnCameraStopped => &mut self.own_camera_stopped,
            NotifyEvent::PluginActivity => &mut self.plugin_activity,
            NotifyEvent::PluginEvent => &mut self.plugin_event,
            NotifyEvent::Kicked => &mut self.kicked,
            NotifyEvent::Banned => &mut self.banned,
        }
    }

    /// Own actions never notify: a stored notification for them (hand-edited or from a newer
    /// Mumcord) is read as its sound part.
    pub(crate) fn normalize(&mut self) {
        for event in NotifyEvent::ALL.into_iter().filter(|e| e.sound_only()) {
            let choice = self.get_mut(event);
            choice.with = NotifyWith::of(false, choice.sound());
        }
    }

    /// The choices of a record saved before #1115 (`old` is its JSON). Every event keeps what it
    /// did: a sound switched off becomes "Notification" (or "Off" if the event did not notify
    /// either), an event that only had a sound becomes "Sound", and "System only" as well as
    /// "Both" become a notification with "System notification" ticked. Events that are new in
    /// #1115 (the cameras) get their defaults.
    pub(crate) fn migrate(old: &Value) -> Self {
        let sound = |key: &str| {
            old.pointer(&format!("/sounds/{key}"))
                .and_then(Value::as_bool)
                .unwrap_or(true)
        };
        let messages = message_mode(old);
        let activity = activity_modes(old, messages);
        let choice = |notification: NotificationMode, sound: bool| {
            let shows = notification != NotificationMode::Off;
            EventNotify::new(
                NotifyWith::of(shows, sound),
                matches!(
                    notification,
                    NotificationMode::Desktop | NotificationMode::Both
                ),
            )
        };
        let sound_only = |sound: bool| EventNotify::new(NotifyWith::of(false, sound), false);
        // A mention that did not notify as such ("Notify when mentioned" off) still notified as
        // a message; the message row keeps doing that (see the mention fallback in the UI).
        let mention_notify = old
            .pointer("/sounds/mention_notify")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let mention = if mention_notify {
            messages
        } else {
            NotificationMode::Off
        };
        Self {
            message: choice(messages, sound("new_message")),
            mention: EventNotify {
                system: matches!(messages, NotificationMode::Desktop | NotificationMode::Both),
                ..choice(mention, sound("mention"))
            },
            // The activity "joins" kind notified for every join, leave and move, the own channel
            // included; its sound was the channel's join and leave sounds.
            channel_joins: choice(activity.joins, sound("user_joined") || sound("user_left")),
            server_presence: choice(activity.joins, false),
            voice_join: sound_only(sound("voice_join")),
            channel_switch: sound_only(sound("channel_switch")),
            self_mute: sound_only(sound("self_mute")),
            self_deafen: sound_only(sound("self_deafen")),
            hang_up: sound_only(sound("hang_up")),
            quit: sound_only(sound("quit")),
            party_started: choice(activity.watch_party, sound("party_started")),
            party_joined: sound_only(sound("party_joined")),
            party_left: sound_only(sound("party_left")),
            share_started: choice(activity.screen_share, sound("share_started")),
            share_stopped: sound_only(sound("share_stopped")),
            viewer_started: sound_only(sound("viewer_started")),
            viewer_stopped: sound_only(sound("viewer_stopped")),
            plugin_activity: choice(activity.plugin_activity, false),
            plugin_event: choice(activity.plugin_event, false),
            kicked: sound_only(sound("kicked")),
            banned: sound_only(sound("banned")),
            ..Self::default()
        }
    }
}

/// The message notification mode of an old record. Records from before #660 have none and
/// showed "Both", the default back then.
fn message_mode(old: &Value) -> NotificationMode {
    match old.get("notifications") {
        None => NotificationMode::Both,
        Some(value) => serde_json::from_value(value.clone()).unwrap_or_default(),
    }
}

/// The five activity kinds' modes of an old record (#597, #660).
struct ActivityModes {
    joins: NotificationMode,
    screen_share: NotificationMode,
    watch_party: NotificationMode,
    plugin_activity: NotificationMode,
    plugin_event: NotificationMode,
}

fn activity_modes(old: &Value, messages: NotificationMode) -> ActivityModes {
    match old.get("activity_notifications") {
        Some(modes) => {
            let mode = |key: &str| {
                modes
                    .get(key)
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default()
            };
            ActivityModes {
                joins: mode("joins"),
                screen_share: mode("screen_share"),
                watch_party: mode("watch_party"),
                plugin_activity: mode("plugin_activity"),
                plugin_event: mode("plugin_event"),
            }
        }
        // Before #660 one switch per kind showed it like messages. A switch missing from the
        // record had its old default: joins off, everything else on.
        None => {
            let switches = old.get("activity_notify");
            let mode = |key: &str, default: bool| {
                let on = switches
                    .and_then(|s| s.get(key))
                    .and_then(Value::as_bool)
                    .unwrap_or(default);
                if on { messages } else { NotificationMode::Off }
            };
            ActivityModes {
                joins: mode("joins", false),
                screen_share: mode("screen_share", true),
                watch_party: mode("watch_party", true),
                plugin_activity: mode("plugin_activity", true),
                plugin_event: mode("plugin_event", true),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn migrate(json: &str) -> EventSettings {
        EventSettings::migrate(&serde_json::from_str(json).expect("json"))
    }

    fn on(with: NotifyWith, system: bool) -> EventNotify {
        EventNotify::new(with, system)
    }

    #[test]
    fn the_four_choices_split_into_notification_and_sound() {
        for (with, notification, sound) in [
            (NotifyWith::Off, false, false),
            (NotifyWith::Notification, true, false),
            (NotifyWith::Sound, false, true),
            (NotifyWith::Both, true, true),
        ] {
            assert_eq!(with.notification(), notification, "{with:?}");
            assert_eq!(with.sound(), sound, "{with:?}");
            assert_eq!(NotifyWith::of(notification, sound), with);
        }
    }

    #[test]
    fn the_system_checkbox_only_counts_with_a_notification() {
        assert_eq!(on(NotifyWith::Both, true).mode(), NotificationMode::Both);
        assert_eq!(
            on(NotifyWith::Notification, false).mode(),
            NotificationMode::InApp
        );
        assert_eq!(on(NotifyWith::Sound, true).mode(), NotificationMode::Off);
        assert_eq!(on(NotifyWith::Off, true).mode(), NotificationMode::Off);
    }

    #[test]
    fn defaults_are_sound_for_own_actions_and_comings_and_goings() {
        let defaults = EventSettings::default();
        for event in NotifyEvent::ALL {
            let expected = if event.quiet_by_default() {
                NotifyWith::Sound
            } else {
                NotifyWith::Both
            };
            assert_eq!(defaults.get(event), on(expected, false), "{event:?}");
            // Events limited to a sound always start quiet.
            assert!(!event.sound_only() || event.quiet_by_default(), "{event:?}");
        }
        let both: Vec<_> = NotifyEvent::ALL
            .into_iter()
            .filter(|e| !e.quiet_by_default())
            .collect();
        assert_eq!(
            both,
            [
                NotifyEvent::Message,
                NotifyEvent::Mention,
                NotifyEvent::ServerPresence,
                NotifyEvent::PartyStarted,
                NotifyEvent::ShareStarted,
                NotifyEvent::ShareStopped,
                NotifyEvent::PluginActivity,
                NotifyEvent::PluginEvent,
                NotifyEvent::Kicked,
                NotifyEvent::Banned,
            ]
        );
    }

    #[test]
    fn events_that_only_had_a_sound_stay_sound_only_after_migration() {
        // A profile from 0.13 with the default sound switches and message pop-ups: nothing that
        // only played a sound starts to show a pop-up (#1144), the new cameras included.
        let events = migrate(r#"{"notifications":"in_app","sounds":{}}"#);
        for event in NotifyEvent::ALL
            .into_iter()
            .filter(|e| e.quiet_by_default())
        {
            assert_eq!(events.get(event), on(NotifyWith::Sound, false), "{event:?}");
        }
    }

    #[test]
    fn every_event_has_its_own_field() {
        let mut settings = EventSettings::uniform(on(NotifyWith::Off, false));
        for (i, event) in NotifyEvent::ALL.into_iter().enumerate() {
            settings.get_mut(event).system = true;
            let ticked = NotifyEvent::ALL
                .into_iter()
                .filter(|e| settings.get(*e).system)
                .count();
            assert_eq!(ticked, i + 1, "{event:?}");
        }
    }

    #[test]
    fn normalize_drops_notifications_of_own_actions() {
        let mut settings = EventSettings {
            self_mute: on(NotifyWith::Both, true),
            quit: on(NotifyWith::Notification, false),
            message: on(NotifyWith::Notification, true),
            ..EventSettings::default()
        };
        settings.normalize();
        assert_eq!(settings.self_mute, on(NotifyWith::Sound, true));
        assert_eq!(settings.quit, on(NotifyWith::Off, false));
        assert_eq!(settings.message, on(NotifyWith::Notification, true));
    }

    #[test]
    fn a_profile_from_before_660_keeps_both_and_its_switches() {
        let events = migrate(r#"{"theme":"dark"}"#);
        assert_eq!(events.message, on(NotifyWith::Both, true));
        assert_eq!(events.mention, on(NotifyWith::Both, true));
        // Joins were off by default before #660.
        assert_eq!(events.channel_joins, on(NotifyWith::Sound, false));
        assert_eq!(events.server_presence, on(NotifyWith::Off, false));
        assert_eq!(events.share_started, on(NotifyWith::Both, true));
        assert_eq!(events.plugin_event, on(NotifyWith::Notification, true));
        assert_eq!(events.voice_join, on(NotifyWith::Sound, false));
        assert_eq!(
            events.camera_started,
            EventSettings::default().camera_started
        );
    }

    #[test]
    fn sound_off_becomes_notification_or_off() {
        let events = migrate(
            r#"{"notifications":"in_app",
                "activity_notifications":{"joins":"off","screen_share":"desktop","watch_party":"off"},
                "sounds":{"new_message":false,"user_joined":false,"user_left":false,
                          "share_started":false,"party_started":false,"hang_up":false,
                          "self_mute":false,"quit":false,"kicked":false}}"#,
        );
        assert_eq!(events.message, on(NotifyWith::Notification, false));
        assert_eq!(events.channel_joins, on(NotifyWith::Off, false));
        // "System only" becomes a notification with the system checkbox ticked.
        assert_eq!(events.share_started, on(NotifyWith::Notification, true));
        assert_eq!(events.party_started, on(NotifyWith::Off, false));
        assert_eq!(events.hang_up, on(NotifyWith::Off, false));
        assert_eq!(events.self_mute, on(NotifyWith::Off, false));
        assert_eq!(events.quit, on(NotifyWith::Off, false));
        assert_eq!(events.kicked, on(NotifyWith::Off, false));
        assert_eq!(events.banned, on(NotifyWith::Sound, false));
        assert_eq!(events.plugin_activity, on(NotifyWith::Notification, false));
    }

    #[test]
    fn sound_only_events_keep_their_switch_and_notification_only_events_their_mode() {
        let events = migrate(
            r#"{"notifications":"both",
                "activity_notifications":{"joins":"both","plugin_activity":"off","plugin_event":"in_app"},
                "sounds":{"party_joined":false,"viewer_stopped":false,"channel_switch":false}}"#,
        );
        assert_eq!(events.party_joined, on(NotifyWith::Off, false));
        assert_eq!(events.party_left, on(NotifyWith::Sound, false));
        assert_eq!(events.viewer_stopped, on(NotifyWith::Off, false));
        assert_eq!(events.channel_switch, on(NotifyWith::Off, false));
        assert_eq!(events.channel_joins, on(NotifyWith::Both, true));
        assert_eq!(events.server_presence, on(NotifyWith::Notification, true));
        assert_eq!(events.plugin_activity, on(NotifyWith::Off, false));
        assert_eq!(events.plugin_event, on(NotifyWith::Notification, false));
    }

    #[test]
    fn mention_follows_its_ping_and_the_notify_switch() {
        let quiet = migrate(r#"{"notifications":"desktop","sounds":{"mention":false}}"#);
        assert_eq!(quiet.mention, on(NotifyWith::Notification, true));
        let plain = migrate(r#"{"notifications":"both","sounds":{"mention_notify":false}}"#);
        assert_eq!(plain.mention, on(NotifyWith::Sound, true));
        let off = migrate(r#"{"notifications":"off"}"#);
        assert_eq!(off.message, on(NotifyWith::Sound, false));
        assert_eq!(off.mention, on(NotifyWith::Sound, false));
    }

    #[test]
    fn switches_from_before_660_follow_the_message_mode() {
        let events = migrate(
            r#"{"notifications":"desktop","activity_notify":{"joins":true,"watch_party":false}}"#,
        );
        assert_eq!(events.server_presence, on(NotifyWith::Notification, true));
        assert_eq!(events.party_started, on(NotifyWith::Sound, false));
        assert_eq!(events.share_started, on(NotifyWith::Both, true));
    }

    #[test]
    fn unreadable_old_values_take_their_defaults() {
        let events = migrate(
            r#"{"notifications":"loud","activity_notifications":{"joins":7},"sounds":{"mention":"x"}}"#,
        );
        assert_eq!(events.message, on(NotifyWith::Both, false));
        assert_eq!(events.server_presence, on(NotifyWith::Notification, false));
        assert_eq!(events.mention, on(NotifyWith::Both, false));
    }
}
