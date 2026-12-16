//! Notification sounds (FR-1.27): short, soft tones for people joining or leaving your channel,
//! your own mute/deafen changes, new messages, your own join of a channel for voice (QA.23) and
//! hanging up (QA.19). No speech.
//!
//! Every sound comes in two themes (#325), chosen in the settings: Classic (short synthesized
//! tones) and Rich (ElevenLabs sounds). A sound one theme lacks plays from the other.
//!
//! The [`SoundHub`] observes the engine's own event flow ([`crate::session::Events::emit`]),
//! tracks who is in your channel, maps events to a [`Sound`] and, if the per-event toggle in
//! the settings allows it, writes the embedded 48 kHz mono samples into the mixer's mix-in
//! port. Sounds only play while audio is open (a voice pipeline attached its port) and not
//! while you are deafened, except the undeafen sound itself.
//!
//! Self mute/deafen sounds follow the server's echo of your own user state, so they match
//! what the server (and everyone else) sees. New-message sounds are requested by the chat
//! code through [`SoundHub::play`] with [`Sound::Message`], or [`Sound::Mention`] when the
//! message mentions the user (the UI owns the matching rules and reports the result).
//!
//! The own join and hang-up sounds follow the user's action: the session code calls
//! [`SoundHub::voice_join`] for an explicit join and [`SoundHub::hang_up`] before it tears
//! down voice for a user-initiated disconnect. A join that moves to another channel sounds only
//! once the server confirms the move, so a refused join (e.g. a missing channel password) stays
//! silent. Switching to another channel while already in voice there plays the channel-switch
//! sound in place of the join sound ([`SoundHub::channel_switch`], #325). Automatic arrivals
//! (read-only landing, reconnect restore) and quitting never call them.
//!
//! Quitting while in a voice channel has its own sound (#325): the engine's shutdown asks
//! [`SoundHub::quit`] for it and waits at most [`QUIT_WAIT_MAX`] (see [`quit_wait`]) before the
//! app exits.
//!
//! Being kicked or banned (#205) has its own sounds: the session code calls
//! [`SoundHub::removed`] when the server removes the own session, before voice is torn down.
//! A plain disconnect or a server shutdown removes nobody and stays silent.
//!
//! Since #1115 sounds and notifications share one list of events ([`NotifyEvent`]): each sound
//! belongs to an event whose choice (Off / Notification / Sound / Both) decides whether it
//! plays. For the events only the hub sees (people in your channel, your own voice, cameras,
//! party and share viewers, kicks and bans) it also hands an [`EventNotice`] to the engine's
//! event flow when the choice includes a notification; the UI shows it. Messages, started
//! shares and parties, the server-wide presence and plugin activity are notified by the UI's
//! own paths. The notification volume scales every sound; previews (▶ in the settings) go
//! through the plugin-sound worker so that a new preview stops the previous one.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use mumcord_store::{EventSettings, NotifyEvent, SoundSettings, SoundTheme, Store};

use crate::camera::session::CameraState;

use crate::plugin_sounds::PluginSounds;
use crate::session::EngineEvent;
use crate::sound_packs::SoundLibrary;

/// Mix-in gain of the sounds on top of their already low level.
pub const SOUND_GAIN: f32 = 1.0;

/// A notification sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sound {
    UserJoined,
    UserLeft,
    Mute,
    Unmute,
    Deafen,
    Undeafen,
    /// New message in a followed channel or private chat.
    Message,
    /// A message mentions you; plays in place of [`Sound::Message`] (QA.41).
    Mention,
    /// You join a channel for voice yourself.
    VoiceJoin,
    /// You disconnect from a server yourself.
    HangUp,
    /// You quit Mumcord while in a voice channel (#325).
    Quit,
    /// You switch to another channel while in voice (#325); plays in place of
    /// [`Sound::VoiceJoin`].
    ChannelSwitch,
    /// Someone starts a watch party in your channel (FR-2.77).
    PartyStarted,
    PartyJoined,
    PartyLeft,
    /// Someone starts a screen share in your channel (FR-2.77).
    ShareStarted,
    ShareStopped,
    /// Someone starts watching your screen share (FR-2.77).
    ViewerStarted,
    ViewerStopped,
    /// The server kicks you (#205).
    Kicked,
    /// The server bans you (#205).
    Banned,
    /// Someone turns their camera on in your channel (#1115).
    CameraStarted,
    CameraStopped,
    /// You start sharing your own camera (#1115).
    OwnCameraStarted,
    OwnCameraStopped,
    /// Someone connects to the server or moves between other channels (#1115); played for the
    /// UI's activity notifications.
    ServerJoined,
    /// Someone leaves the server (#1115).
    ServerLeft,
    /// Someone starts a plugin activity (#1115).
    PluginActivity,
    /// A plugin pushed an event (#1115).
    PluginEvent,
}

/// What the hub reads from the settings: the theme and volume, and each event's choice.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SoundPrefs {
    pub sounds: SoundSettings,
    pub events: EventSettings,
}

/// An event the hub saw whose choice includes a notification (#1115). `session` is the person
/// it is about, if it is about someone else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventNotice {
    pub sound: Sound,
    pub session: Option<u32>,
}

/// Where the hub's notices go: the engine's event flow.
pub type NoticeSink = Box<dyn Fn(EventNotice) + Send + Sync>;

/// Longest the quit waits for its sound (#325), so quitting never feels stuck.
pub const QUIT_WAIT_MAX: Duration = Duration::from_millis(1500);

/// Extra time after the quit sound's last sample, so the device plays out its buffer.
const QUIT_WAIT_MARGIN: Duration = Duration::from_millis(150);

/// How long the quit waits for a quit sound of `samples` 48 kHz samples: the sound plus a short
/// margin for the device buffer, never more than [`QUIT_WAIT_MAX`]. No sound, no wait.
pub fn quit_wait(samples: usize) -> Duration {
    if samples == 0 {
        return Duration::ZERO;
    }
    let sound = Duration::from_secs_f64(samples as f64 / 48_000.0);
    (sound + QUIT_WAIT_MARGIN).min(QUIT_WAIT_MAX)
}

/// At most one joining or leaving activity sound per this span (FR-2.77).
const ACTIVITY_GAP: Duration = Duration::from_secs(1);

/// Embeds the named files of one theme's folder in `assets/sounds/`.
macro_rules! sound_set {
    ($dir:literal: $($name:literal),+ $(,)?) => {
        &[$(($name, include_bytes!(concat!("../../../assets/sounds/", $dir, "/", $name, ".wav")))),+]
    };
}

type SoundSet = &'static [(&'static str, &'static [u8])];

/// The synthesized tones of `assets/sounds/classic/generate.py` (plus the kick and ban effects).
const CLASSIC: SoundSet = sound_set!("classic":
    "user_joined", "user_left", "mute", "unmute", "deafen", "undeafen", "message", "mention",
    "voice_join", "hang_up", "quit", "channel_switch", "kicked", "banned", "party_started",
    "party_joined", "party_left", "share_started", "share_stopped", "viewer_started",
    "viewer_stopped", "camera_started", "camera_stopped", "own_camera_started",
    "own_camera_stopped", "server_joined", "server_left", "plugin_activity", "plugin_event",
);

/// The ElevenLabs sounds of `assets/sounds/rich/`.
const RICH: SoundSet = sound_set!("rich":
    "user_joined", "user_left", "mute", "unmute", "deafen", "undeafen", "message", "mention",
    "voice_join", "hang_up", "quit", "channel_switch", "kicked", "banned", "party_started",
    "party_joined", "party_left", "share_started", "share_stopped", "viewer_started",
    "viewer_stopped", "camera_started", "camera_stopped", "own_camera_started",
    "own_camera_stopped", "server_joined", "server_left", "plugin_activity", "plugin_event",
);

/// The bundled variant of the sound file `name` in `theme`, if that theme has one.
fn bundled(theme: SoundTheme, name: &str) -> Option<&'static [u8]> {
    let set = match theme {
        SoundTheme::Classic => CLASSIC,
        SoundTheme::Rich => RICH,
    };
    set.iter().find(|(n, _)| *n == name).map(|(_, wav)| *wav)
}

/// The variant of `name` in `theme`; a sound the theme lacks falls back to the other theme, and
/// one neither has is empty (silent).
fn resolve(
    name: &str,
    theme: SoundTheme,
    lookup: impl Fn(SoundTheme, &str) -> Option<&'static [u8]>,
) -> &'static [u8] {
    let other = match theme {
        SoundTheme::Classic => SoundTheme::Rich,
        SoundTheme::Rich => SoundTheme::Classic,
    };
    lookup(theme, name)
        .or_else(|| lookup(other, name))
        .unwrap_or_default()
}

impl Sound {
    /// Every sound.
    pub const ALL: [Self; 29] = [
        Self::UserJoined,
        Self::UserLeft,
        Self::Mute,
        Self::Unmute,
        Self::Deafen,
        Self::Undeafen,
        Self::Message,
        Self::Mention,
        Self::VoiceJoin,
        Self::HangUp,
        Self::Quit,
        Self::ChannelSwitch,
        Self::PartyStarted,
        Self::PartyJoined,
        Self::PartyLeft,
        Self::ShareStarted,
        Self::ShareStopped,
        Self::ViewerStarted,
        Self::ViewerStopped,
        Self::Kicked,
        Self::Banned,
        Self::CameraStarted,
        Self::CameraStopped,
        Self::OwnCameraStarted,
        Self::OwnCameraStopped,
        Self::ServerJoined,
        Self::ServerLeft,
        Self::PluginActivity,
        Self::PluginEvent,
    ];

    /// The bundled file this sound plays; every sound has its own (#1116). Sound packs use the
    /// same names (#1113).
    pub fn file(self) -> &'static str {
        match self {
            Self::UserJoined => "user_joined",
            Self::UserLeft => "user_left",
            Self::Mute => "mute",
            Self::Unmute => "unmute",
            Self::Deafen => "deafen",
            Self::Undeafen => "undeafen",
            Self::Message => "message",
            Self::Mention => "mention",
            Self::VoiceJoin => "voice_join",
            Self::HangUp => "hang_up",
            Self::Quit => "quit",
            Self::ChannelSwitch => "channel_switch",
            Self::PartyStarted => "party_started",
            Self::PartyJoined => "party_joined",
            Self::PartyLeft => "party_left",
            Self::ShareStarted => "share_started",
            Self::ShareStopped => "share_stopped",
            Self::ViewerStarted => "viewer_started",
            Self::ViewerStopped => "viewer_stopped",
            Self::Kicked => "kicked",
            Self::Banned => "banned",
            Self::CameraStarted => "camera_started",
            Self::CameraStopped => "camera_stopped",
            Self::OwnCameraStarted => "own_camera_started",
            Self::OwnCameraStopped => "own_camera_stopped",
            Self::ServerJoined => "server_joined",
            Self::ServerLeft => "server_left",
            Self::PluginActivity => "plugin_activity",
            Self::PluginEvent => "plugin_event",
        }
    }

    /// The WAV bytes of this sound in `theme`, or in the other theme if `theme` has no variant.
    fn wav(self, theme: SoundTheme) -> &'static [u8] {
        resolve(self.file(), theme, bundled)
    }

    /// The event of the settings list this sound belongs to (#1115).
    pub fn event(self) -> NotifyEvent {
        match self {
            Self::UserJoined | Self::UserLeft => NotifyEvent::ChannelJoins,
            Self::ServerJoined | Self::ServerLeft => NotifyEvent::ServerPresence,
            Self::Mute | Self::Unmute => NotifyEvent::SelfMute,
            Self::Deafen | Self::Undeafen => NotifyEvent::SelfDeafen,
            Self::Message => NotifyEvent::Message,
            Self::Mention => NotifyEvent::Mention,
            Self::VoiceJoin => NotifyEvent::VoiceJoin,
            Self::HangUp => NotifyEvent::HangUp,
            Self::Quit => NotifyEvent::Quit,
            Self::ChannelSwitch => NotifyEvent::ChannelSwitch,
            Self::PartyStarted => NotifyEvent::PartyStarted,
            Self::PartyJoined => NotifyEvent::PartyJoined,
            Self::PartyLeft => NotifyEvent::PartyLeft,
            Self::ShareStarted => NotifyEvent::ShareStarted,
            Self::ShareStopped => NotifyEvent::ShareStopped,
            Self::ViewerStarted => NotifyEvent::ViewerStarted,
            Self::ViewerStopped => NotifyEvent::ViewerStopped,
            Self::Kicked => NotifyEvent::Kicked,
            Self::Banned => NotifyEvent::Banned,
            Self::CameraStarted => NotifyEvent::CameraStarted,
            Self::CameraStopped => NotifyEvent::CameraStopped,
            Self::OwnCameraStarted => NotifyEvent::OwnCameraStarted,
            Self::OwnCameraStopped => NotifyEvent::OwnCameraStopped,
            Self::PluginActivity => NotifyEvent::PluginActivity,
            Self::PluginEvent => NotifyEvent::PluginEvent,
        }
    }

    /// The sound the ▶ preview of `event` plays: the first of its sounds.
    pub fn of_event(event: NotifyEvent) -> Self {
        match event {
            NotifyEvent::Message => Self::Message,
            NotifyEvent::Mention => Self::Mention,
            NotifyEvent::ChannelJoins => Self::UserJoined,
            NotifyEvent::ServerPresence => Self::ServerJoined,
            NotifyEvent::VoiceJoin => Self::VoiceJoin,
            NotifyEvent::ChannelSwitch => Self::ChannelSwitch,
            NotifyEvent::SelfMute => Self::Mute,
            NotifyEvent::SelfDeafen => Self::Deafen,
            NotifyEvent::HangUp => Self::HangUp,
            NotifyEvent::Quit => Self::Quit,
            NotifyEvent::PartyStarted => Self::PartyStarted,
            NotifyEvent::PartyJoined => Self::PartyJoined,
            NotifyEvent::PartyLeft => Self::PartyLeft,
            NotifyEvent::ShareStarted => Self::ShareStarted,
            NotifyEvent::ShareStopped => Self::ShareStopped,
            NotifyEvent::ViewerStarted => Self::ViewerStarted,
            NotifyEvent::ViewerStopped => Self::ViewerStopped,
            NotifyEvent::CameraStarted => Self::CameraStarted,
            NotifyEvent::CameraStopped => Self::CameraStopped,
            NotifyEvent::OwnCameraStarted => Self::OwnCameraStarted,
            NotifyEvent::OwnCameraStopped => Self::OwnCameraStopped,
            NotifyEvent::PluginActivity => Self::PluginActivity,
            NotifyEvent::PluginEvent => Self::PluginEvent,
            NotifyEvent::Kicked => Self::Kicked,
            NotifyEvent::Banned => Self::Banned,
        }
    }

    /// Whether the event's choice includes the sound.
    pub fn enabled(self, prefs: &SoundPrefs) -> bool {
        prefs.events.get(self.event()).sound()
    }

    /// Whether the hub notifies about this sound's event itself. Messages, mentions, started
    /// shares and parties, the server-wide presence and plugin activity are notified by the
    /// UI; the own mute, deafen and quit never notify.
    fn hub_notice(self) -> bool {
        matches!(
            self,
            Self::UserJoined
                | Self::UserLeft
                | Self::VoiceJoin
                | Self::ChannelSwitch
                | Self::HangUp
                | Self::PartyJoined
                | Self::PartyLeft
                | Self::ShareStopped
                | Self::ViewerStarted
                | Self::ViewerStopped
                | Self::CameraStarted
                | Self::CameraStopped
                | Self::OwnCameraStarted
                | Self::OwnCameraStopped
                | Self::Kicked
                | Self::Banned
        )
    }

    /// The sound for the server removing the own session: a ban, or a kick by someone.
    /// A removal without an actor and without a ban is no kick and stays silent.
    pub fn for_removal(actor: Option<u32>, ban: bool) -> Option<Self> {
        if ban {
            Some(Self::Banned)
        } else {
            actor.map(|_| Self::Kicked)
        }
    }

    /// Whether a burst of people coming and going may only sound once per [`ACTIVITY_GAP`].
    fn rate_limited(self) -> bool {
        matches!(
            self,
            Self::PartyJoined | Self::PartyLeft | Self::ViewerStarted | Self::ViewerStopped
        )
    }

    /// 48 kHz mono samples of the sound in `theme`.
    pub fn samples(self, theme: SoundTheme) -> Vec<f32> {
        decode_wav(self.wav(theme))
    }

    /// A notification about messages or activity, which Do Not Disturb silences (FR-3.111).
    /// Voice presence (people joining or leaving) and feedback for the user's own actions
    /// keep playing: voice keeps working during Do Not Disturb.
    fn notification(self) -> bool {
        matches!(
            self,
            Self::Message
                | Self::Mention
                | Self::PartyStarted
                | Self::PartyJoined
                | Self::PartyLeft
                | Self::ShareStarted
                | Self::ShareStopped
                | Self::ViewerStarted
                | Self::ViewerStopped
                | Self::CameraStarted
                | Self::CameraStopped
                | Self::ServerJoined
                | Self::ServerLeft
                | Self::PluginActivity
                | Self::PluginEvent
        )
    }

    /// Feedback for the user's own action, so it plays even while deafened.
    fn own_action(self) -> bool {
        matches!(
            self,
            Self::Undeafen | Self::VoiceJoin | Self::ChannelSwitch | Self::HangUp
        )
    }
}

/// `samples` with the mix-in gain and the notification volume (percent) applied.
fn with_volume(samples: &[f32], volume_percent: u8) -> Vec<f32> {
    let gain = SOUND_GAIN * f32::from(volume_percent.min(100)) / 100.0;
    samples.iter().map(|s| s * gain).collect()
}

/// Decodes the embedded 16-bit mono WAV files (RIFF chunks as written by ffmpeg or
/// `generate.py`); anything unexpected yields silence-free empty output.
fn decode_wav(bytes: &[u8]) -> Vec<f32> {
    let mut pos = 12;
    while pos + 8 <= bytes.len() {
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let body = pos + 8;
        if &bytes[pos..pos + 4] == b"data" {
            let end = (body + size).min(bytes.len());
            return bytes[body..end]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| f32::from(i16::from_le_bytes(*c)) / 32768.0)
                .collect();
        }
        pos = body + size + (size & 1);
    }
    Vec::new()
}

#[derive(Clone, Copy, Default)]
struct Known {
    channel: u32,
    mute: bool,
    deaf: bool,
}

/// The own mute/deafen state an explicit join is heading for. The server echoes the join's
/// voice change in up to two steps (undeafen, then unmute); their cues are replaced by the
/// join sound.
#[derive(Clone, Copy)]
struct Joining {
    mute: bool,
    deaf: bool,
    echoes_left: u8,
}

/// Follows users and the own state to turn events into sounds.
#[derive(Default)]
struct Tracker {
    own: Option<u32>,
    users: HashMap<u32, Known>,
    joining: Option<Joining>,
    /// The watch party in the own channel: who takes part.
    party: Option<BTreeSet<u32>>,
    /// The screen shares in the own channel: sharer -> viewers.
    shares: HashMap<u32, BTreeSet<u32>>,
    /// Who has their camera on in the own channel; `None` until the first room view after
    /// connecting or moving, which is the baseline and makes no sound.
    cameras: Option<BTreeSet<u32>>,
    /// The own camera is on air.
    own_camera: bool,
}

impl Tracker {
    fn own_channel(&self) -> Option<u32> {
        self.own.and_then(|s| self.users.get(&s)).map(|k| k.channel)
    }

    fn own_known(&self) -> Option<Known> {
        self.own.and_then(|s| self.users.get(&s)).copied()
    }

    fn own_deaf(&self) -> bool {
        self.own_known().is_some_and(|k| k.deaf)
    }

    /// An explicit join to `mute`/`deaf` was requested: the echoes of that change stay silent.
    fn expect_join(&mut self, mute: bool, deaf: bool) {
        let unchanged = self
            .own_known()
            .is_some_and(|k| k.mute == mute && k.deaf == deaf);
        self.joining = (!unchanged).then_some(Joining {
            mute,
            deaf,
            echoes_left: 2,
        });
    }

    /// Whether an own voice change to `mute`/`deaf` is an echo of the pending join.
    fn join_echo(&mut self, mute: bool, deaf: bool) -> bool {
        let Some(mut joining) = self.joining.take() else {
            return false;
        };
        joining.echoes_left -= 1;
        let reached = joining.mute == mute && joining.deaf == deaf;
        if !reached && joining.echoes_left > 0 {
            self.joining = Some(joining);
        }
        true
    }

    /// Watch party, screen share and camera changes of other people (FR-2.77, #1115) as
    /// sounds, with the person each is about. The user's own party and share actions stay
    /// silent, and so does leaving for another channel; the own camera has its own sounds.
    fn activity(&mut self, event: &EngineEvent) -> Vec<(Sound, Option<u32>)> {
        let own = self.own;
        let mut sounds = Vec::new();
        match event {
            EngineEvent::ServerSynced(_) => {
                self.party = None;
                self.shares.clear();
                self.cameras = None;
            }
            EngineEvent::UserUpserted(u) if Some(u.session) == own => {
                let moved = self
                    .users
                    .get(&u.session)
                    .is_some_and(|k| k.channel != u.channel_id);
                if moved {
                    self.party = None;
                    self.shares.clear();
                    self.cameras = None;
                }
            }
            EngineEvent::WatchPartyChanged(view) => {
                let next = view
                    .as_ref()
                    .map(|v| v.participants.iter().copied().collect::<BTreeSet<_>>());
                let prev = std::mem::replace(&mut self.party, next.clone());
                match (prev, next, view) {
                    (None, Some(now), Some(v)) => {
                        if !v.joined && own.is_none_or(|o| !now.contains(&o)) {
                            sounds.push((Sound::PartyStarted, None));
                        }
                    }
                    (Some(before), Some(now), _) => {
                        let others = |set: &BTreeSet<u32>, other: &BTreeSet<u32>| {
                            set.difference(other)
                                .filter(|s| Some(**s) != own)
                                .copied()
                                .collect::<Vec<_>>()
                        };
                        let joined = others(&now, &before);
                        let left = others(&before, &now);
                        sounds.extend(joined.into_iter().map(|s| (Sound::PartyJoined, Some(s))));
                        sounds.extend(left.into_iter().map(|s| (Sound::PartyLeft, Some(s))));
                    }
                    _ => {}
                }
            }
            EngineEvent::ScreenSharesChanged(views) => {
                let next: HashMap<u32, BTreeSet<u32>> = views
                    .iter()
                    .map(|v| (v.session, v.viewers.iter().copied().collect()))
                    .collect();
                let prev = std::mem::replace(&mut self.shares, next.clone());
                for sharer in next.keys().filter(|s| Some(**s) != own) {
                    if !prev.contains_key(sharer) {
                        sounds.push((Sound::ShareStarted, Some(*sharer)));
                    }
                }
                for sharer in prev.keys().filter(|s| Some(**s) != own) {
                    if !next.contains_key(sharer) {
                        sounds.push((Sound::ShareStopped, Some(*sharer)));
                    }
                }
                if let Some(o) = own
                    && let (Some(before), Some(now)) = (prev.get(&o), next.get(&o))
                {
                    sounds.extend(
                        now.difference(before)
                            .map(|v| (Sound::ViewerStarted, Some(*v))),
                    );
                    sounds.extend(
                        before
                            .difference(now)
                            .map(|v| (Sound::ViewerStopped, Some(*v))),
                    );
                }
            }
            EngineEvent::CameraRoomChanged(room) => {
                let next: BTreeSet<u32> = room
                    .tiles
                    .iter()
                    .map(|t| t.sharer)
                    .filter(|s| Some(*s) != own)
                    .collect();
                if let Some(prev) = self.cameras.replace(next.clone()) {
                    sounds.extend(
                        next.difference(&prev)
                            .map(|s| (Sound::CameraStarted, Some(*s))),
                    );
                    sounds.extend(
                        prev.difference(&next)
                            .map(|s| (Sound::CameraStopped, Some(*s))),
                    );
                }
            }
            EngineEvent::CameraChanged(view) => {
                let on = view.state == CameraState::OnAir;
                if on != std::mem::replace(&mut self.own_camera, on) {
                    let sound = if on {
                        Sound::OwnCameraStarted
                    } else {
                        Sound::OwnCameraStopped
                    };
                    sounds.push((sound, None));
                }
            }
            _ => {}
        }
        sounds
    }

    /// Updates the state from `event`; returns the sound it calls for, whether the own user was
    /// deafened before it and the other person it is about.
    fn observe(&mut self, event: &EngineEvent) -> Option<(Sound, bool, Option<u32>)> {
        match event {
            EngineEvent::ServerSynced(snapshot) => {
                self.own = Some(snapshot.self_session);
                self.joining = None;
                self.users = snapshot
                    .users
                    .iter()
                    .map(|u| {
                        let known = Known {
                            channel: u.channel_id,
                            mute: u.self_mute,
                            deaf: u.self_deaf,
                        };
                        (u.session, known)
                    })
                    .collect();
                None
            }
            EngineEvent::UserUpserted(u) => {
                let was_deaf = self.own_deaf();
                let own_channel = self.own_channel();
                let before = self.users.insert(
                    u.session,
                    Known {
                        channel: u.channel_id,
                        mute: u.self_mute,
                        deaf: u.self_deaf,
                    },
                );
                if Some(u.session) == self.own {
                    let before = before?;
                    let sound = if before.deaf != u.self_deaf {
                        if u.self_deaf {
                            Sound::Deafen
                        } else {
                            Sound::Undeafen
                        }
                    } else if before.mute != u.self_mute {
                        if u.self_mute {
                            Sound::Mute
                        } else {
                            Sound::Unmute
                        }
                    } else {
                        return None;
                    };
                    if self.join_echo(u.self_mute, u.self_deaf) {
                        return None;
                    }
                    return Some((sound, was_deaf, None));
                }
                let own_channel = own_channel?;
                let was_here = before.is_some_and(|k| k.channel == own_channel);
                let is_here = u.channel_id == own_channel;
                match (was_here, is_here) {
                    (false, true) => Some((Sound::UserJoined, was_deaf, Some(u.session))),
                    (true, false) => Some((Sound::UserLeft, was_deaf, Some(u.session))),
                    _ => None,
                }
            }
            EngineEvent::UserRemoved { session, .. } => {
                let was_deaf = self.own_deaf();
                let own_channel = self.own_channel();
                let removed = self.users.remove(session)?;
                (Some(*session) != self.own && Some(removed.channel) == own_channel).then_some((
                    Sound::UserLeft,
                    was_deaf,
                    Some(*session),
                ))
            }
            _ => None,
        }
    }
}

/// Where samples go: the mixer's mix-in port. Returns `false` if there was no room.
pub type SampleSink = Box<dyn FnMut(&[f32]) -> bool + Send>;

struct State {
    tracker: Tracker,
    out: Option<SampleSink>,
    /// The own join sound, waiting for audio that is still starting (link join on connect).
    pending_join: bool,
    /// The channel an explicit join or switch moves to, with the sound that waits for the
    /// server's confirmation.
    awaiting_move: Option<(u32, Sound)>,
    /// When the last rate-limited activity sound was due.
    last_burst: Option<Instant>,
}

/// Maps engine events to sounds and plays them. Cheap to share.
pub struct SoundHub {
    settings: Box<dyn Fn() -> SoundPrefs + Send + Sync>,
    /// Where notices of the hub's own events go (#1115); unset in tests and until the engine
    /// connects it.
    notices: std::sync::OnceLock<NoticeSink>,
    state: Mutex<State>,
    /// Do Not Disturb is in effect (manual switch or the followed system state).
    do_not_disturb: AtomicBool,
    /// Plugin sound effects (spec 09), mixed into this hub's output.
    plugins: PluginSounds,
    /// Sound packs and own sounds (#1113): where each sound's samples come from.
    library: Arc<SoundLibrary>,
}

impl SoundHub {
    /// `settings` returns the current theme, volume and per-event choices.
    /// The hub plays the built-in themes and packs only; see [`with_library`](Self::with_library).
    pub fn new(settings: impl Fn() -> SoundPrefs + Send + Sync + 'static) -> Arc<Self> {
        Self::with_library(settings, SoundLibrary::built_in_only())
    }

    /// A hub whose sounds come from `library` (#1113).
    pub fn with_library(
        settings: impl Fn() -> SoundPrefs + Send + Sync + 'static,
        library: Arc<SoundLibrary>,
    ) -> Arc<Self> {
        Arc::new_cyclic(|hub: &std::sync::Weak<Self>| {
            let hub = hub.clone();
            Self::with_plugin_sounds(
                settings,
                PluginSounds::new(Box::new(move |samples| {
                    hub.upgrade().is_some_and(|hub| hub.push_out(samples))
                })),
                library,
            )
        })
    }

    fn with_plugin_sounds(
        settings: impl Fn() -> SoundPrefs + Send + Sync + 'static,
        plugins: PluginSounds,
        library: Arc<SoundLibrary>,
    ) -> Self {
        Self {
            library,
            settings: Box::new(settings),
            notices: std::sync::OnceLock::new(),
            state: Mutex::new(State {
                tracker: Tracker::default(),
                out: None,
                pending_join: false,
                awaiting_move: None,
                last_burst: None,
            }),
            do_not_disturb: AtomicBool::new(false),
            plugins,
        }
    }

    /// A hub reading the toggles from the store. Emitting can happen while the store is
    /// locked on the same thread; then the last read value is used instead of blocking.
    pub fn from_store(store: Arc<Mutex<Store>>, library: Arc<SoundLibrary>) -> Arc<Self> {
        // Seeds the plugin-sound volume and mute; the app updates them when the settings change.
        let plugin_settings = store
            .try_lock()
            .ok()
            .map(|s| s.settings().map(|s| s.plugins));
        let cache = Mutex::new(SoundPrefs::default());
        let hub = Self::with_library(
            move || {
                let mut cached = cache.lock().unwrap_or_else(PoisonError::into_inner);
                if let Ok(store) = store.try_lock()
                    && let Ok(settings) = store.settings()
                {
                    *cached = SoundPrefs {
                        sounds: settings.sounds,
                        events: settings.events,
                    };
                }
                cached.clone()
            },
            library,
        );
        match plugin_settings {
            Some(Ok(p)) => {
                hub.plugins.set_volume(p.sound_volume);
                hub.plugins.set_muted(p.sound_muted);
            }
            Some(Err(error)) => {
                tracing::error!(%error, "reading the plugin-sound settings failed");
            }
            None => tracing::warn!("plugin-sound settings not read: the store is busy"),
        }
        hub
    }

    /// Sends the notices of the hub's own events (#1115) to `sink`. Only the first call counts.
    pub fn set_notices(&self, sink: NoticeSink) {
        if self.notices.set(sink).is_err() {
            tracing::warn!("sound hub notices are already connected");
        }
    }

    /// The notice for `sound` if the hub notifies about it and its event's choice includes a
    /// notification.
    fn notice_of(prefs: &SoundPrefs, sound: Sound, session: Option<u32>) -> Option<EventNotice> {
        (sound.hub_notice() && prefs.events.get(sound.event()).notification())
            .then_some(EventNotice { sound, session })
    }

    /// Hands the notice for `sound` to the sink now, for events of the user's own actions.
    fn notice(&self, prefs: &SoundPrefs, sound: Sound, session: Option<u32>) {
        if let Some(notice) = Self::notice_of(prefs, sound, session)
            && let Some(sink) = self.notices.get()
        {
            sink(notice);
        }
    }

    /// Sound packs and own sounds (#1113).
    pub fn library(&self) -> &Arc<SoundLibrary> {
        &self.library
    }

    /// The samples of `sound` with `sounds` (source and volume) applied.
    fn mixed(&self, sound: Sound, sounds: &SoundSettings) -> Vec<f32> {
        with_volume(&self.library.samples(sound, sounds), sounds.volume_percent)
    }

    /// [`mixed`](Self::mixed) with the settings of `prefs`.
    fn mixed_for(&self, sound: Sound, prefs: &SoundPrefs) -> Vec<f32> {
        self.mixed(sound, &prefs.sounds)
    }

    /// Plays `samples` (already from a source, without the volume) as a settings preview.
    pub fn preview_samples(&self, samples: &[f32]) {
        if self.state().out.is_none() {
            return;
        }
        let volume = (self.settings)().sounds.volume_percent;
        self.plugins.preview(with_volume(samples, volume));
    }

    /// Plugin sound effects (spec 09): play requests from the plugin host, the plugin-sound
    /// volume and mute, and the debug meter.
    pub fn plugin_sounds(&self) -> &PluginSounds {
        &self.plugins
    }

    /// Writes mixed plugin-sound chunks into the output; `false` without output or room.
    fn push_out(&self, samples: &[f32]) -> bool {
        self.state().out.as_mut().is_some_and(|out| out(samples))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the user is deafened on the server with the voice pipeline.
    pub fn deafened(&self) -> bool {
        self.state().tracker.own_deaf()
    }

    /// Do Not Disturb turned on or off: notification sounds stay silent while it is on.
    pub fn set_do_not_disturb(&self, on: bool) {
        self.do_not_disturb.store(on, Ordering::Relaxed);
    }

    fn silenced(&self, sound: Sound) -> bool {
        sound.notification() && self.do_not_disturb.load(Ordering::Relaxed)
    }

    /// Audio is open: sounds go to `out` from now on.
    pub fn attach(&self, out: SampleSink) {
        let mut state = self.state();
        state.out = Some(out);
        if std::mem::take(&mut state.pending_join) {
            self.play_locked(&mut state, Sound::VoiceJoin, false);
        }
    }

    /// Audio closed: no sounds until the next [`attach`](Self::attach).
    pub fn detach(&self) {
        self.state().out = None;
        self.plugins.reset();
    }

    /// Feeds one engine event (called for every emitted event). Returns the notices it calls
    /// for about other people; the caller sends them after the event itself, so the UI already
    /// knows the person who just joined.
    pub fn observe(&self, event: &EngineEvent) -> Vec<EventNotice> {
        let mut notices = Vec::new();
        let mut state = self.state();
        if matches!(event, EngineEvent::ServerSynced(_)) {
            state.pending_join = false;
            state.awaiting_move = None;
        }
        // The activity diff runs first: it must see the user's own channel before the
        // channel tracking below moves on.
        let activity = state.tracker.activity(event);
        if let Some((sound, was_deaf, session)) = state.tracker.observe(event) {
            notices.extend(Self::notice_of(&(self.settings)(), sound, session));
            self.play_locked(&mut state, sound, was_deaf);
        }
        if let Some((target, sound)) = state.awaiting_move
            && state.tracker.own_channel() == Some(target)
        {
            state.awaiting_move = None;
            self.arrival_sound(&mut state, sound);
        }
        let deaf = state.tracker.own_deaf();
        self.plugins.set_deafened(deaf);
        self.plugins.observe(event);
        if !activity.is_empty() {
            let prefs = (self.settings)();
            for &(sound, session) in &activity {
                notices.extend(Self::notice_of(&prefs, sound, session));
            }
        }
        for (sound, _) in activity {
            if sound.rate_limited() && !self.burst_allowed(&mut state, sound) {
                continue;
            }
            self.play_locked(&mut state, sound, deaf);
        }
        notices
    }

    /// Plays `sound` now (for events the hub cannot see, such as [`Sound::Message`]),
    /// subject to the toggles and to deafness.
    pub fn play(&self, sound: Sound) {
        let mut state = self.state();
        let deaf = state.tracker.own_deaf();
        self.play_locked(&mut state, sound, deaf);
    }

    /// The sound theme the settings choose.
    pub fn theme(&self) -> SoundTheme {
        (self.settings)().sounds.theme
    }

    /// The ▶ preview of `event` in `theme` at the notification volume (#1114, #1115), whatever
    /// the event's choice and the deaf state say. It goes through the plugin-sound worker,
    /// which drops the previous preview, so a new preview stops the one still playing. Only
    /// audible while voice audio runs.
    pub fn preview(&self, event: NotifyEvent, sounds: &SoundSettings) {
        if self.state().out.is_none() {
            return;
        }
        let sound = Sound::of_event(event);
        self.plugins.preview(self.mixed(sound, sounds));
    }

    /// The saved sound settings.
    pub fn sound_settings(&self) -> SoundSettings {
        (self.settings)().sounds
    }

    /// Plays `sound` now whatever the toggles and the deaf state say: the "Test sound" button
    /// of the output popover must be audible so the user can judge the chosen device and volume.
    /// `theme` is the one to hear, which may not be saved yet (the sound theme preview).
    pub fn play_test(&self, sound: Sound, sounds: &SoundSettings) {
        let samples = self.mixed(sound, sounds);
        let mut state = self.state();
        if let Some(out) = state.out.as_mut()
            && !out(&samples)
        {
            tracing::debug!("test sound skipped: mixer input is full");
        }
    }

    /// The user joins a channel for voice themselves (QA.23); `mute`/`deaf` is the own state
    /// the join turns on. Plays the join sound in place of the mute/deafen cues the server's
    /// echo of that change would cause. With a `target` channel to move to, the sound waits
    /// until the server put the user there; if audio is still starting, it plays once it is up.
    pub fn voice_join(&self, target: Option<u32>, mute: bool, deaf: bool) {
        self.arrive(Sound::VoiceJoin, target, mute, deaf);
    }

    /// The user, already in voice on this server, switches to the channel `target` themselves
    /// (#325). Like [`voice_join`](Self::voice_join), but the channel-switch sound plays once
    /// the server confirms the move.
    pub fn channel_switch(&self, target: u32, mute: bool, deaf: bool) {
        self.arrive(Sound::ChannelSwitch, Some(target), mute, deaf);
    }

    fn arrive(&self, sound: Sound, target: Option<u32>, mute: bool, deaf: bool) {
        let mut state = self.state();
        state.tracker.expect_join(mute, deaf);
        state.awaiting_move = target
            .filter(|t| state.tracker.own_channel() != Some(*t))
            .map(|t| (t, sound));
        if state.awaiting_move.is_none() {
            self.arrival_sound(&mut state, sound);
        }
    }

    /// Plays the join or switch sound; a join waits for audio that is still starting.
    fn arrival_sound(&self, state: &mut State, sound: Sound) {
        self.notice(&(self.settings)(), sound, None);
        if state.out.is_some() {
            self.play_locked(state, sound, false);
        } else if sound == Sound::VoiceJoin {
            state.pending_join = true;
        }
    }

    /// The user is about to end the connection themselves (QA.19). Returns the hang-up samples
    /// (gain applied) if voice is on and the toggle allows it. The caller plays them on a path
    /// that outlives the voice pipeline, which is torn down right after.
    pub fn hang_up(&self) -> Option<Vec<f32>> {
        let mut state = self.state();
        state.pending_join = false;
        state.awaiting_move = None;
        state.tracker.joining = None;
        let prefs = (self.settings)();
        self.notice(&prefs, Sound::HangUp, None);
        (state.out.is_some() && Sound::HangUp.enabled(&prefs))
            .then(|| self.mixed_for(Sound::HangUp, &prefs))
    }

    /// The user quits Mumcord (#325). Returns the quit samples (gain applied) if `in_voice` (a
    /// server carries voice, not just read-only), audio is open, the user is not deafened and
    /// the toggle allows it. Muting does not matter: it only concerns the microphone. Like
    /// [`hang_up`](Self::hang_up), the caller plays them on a path that outlives the voice
    /// pipeline.
    pub fn quit(&self, in_voice: bool) -> Option<Vec<f32>> {
        let state = self.state();
        let prefs = (self.settings)();
        (in_voice
            && state.out.is_some()
            && !state.tracker.own_deaf()
            && Sound::Quit.enabled(&prefs))
        .then(|| self.mixed_for(Sound::Quit, &prefs))
    }

    /// The server removed the own session (#205). Returns the kick or ban samples (gain
    /// applied) if voice is on, the user is not deafened and the toggle allows it. Like
    /// [`hang_up`](Self::hang_up), the caller plays them on a path that outlives the voice
    /// pipeline.
    pub fn removed(&self, actor: Option<u32>, ban: bool) -> Option<Vec<f32>> {
        let mut state = self.state();
        state.pending_join = false;
        state.awaiting_move = None;
        state.tracker.joining = None;
        let sound = Sound::for_removal(actor, ban)?;
        let prefs = (self.settings)();
        self.notice(&prefs, sound, None);
        (state.out.is_some() && !state.tracker.own_deaf() && sound.enabled(&prefs))
            .then(|| self.mixed_for(sound, &prefs))
    }

    /// Whether a rate-limited `sound` is not too close to the last one. A sound that would
    /// stay silent anyway does not use up the gap.
    fn burst_allowed(&self, state: &mut State, sound: Sound) -> bool {
        if !sound.enabled(&(self.settings)()) || state.tracker.own_deaf() || self.silenced(sound) {
            return true;
        }
        let now = Instant::now();
        if state
            .last_burst
            .is_some_and(|last| now.duration_since(last) < ACTIVITY_GAP)
        {
            return false;
        }
        state.last_burst = Some(now);
        true
    }

    fn play_locked(&self, state: &mut State, sound: Sound, was_deaf: bool) {
        if was_deaf && !sound.own_action() {
            return;
        }
        let prefs = (self.settings)();
        if !sound.enabled(&prefs) || self.silenced(sound) {
            return;
        }
        if self.plugins.mixing() {
            // Plugin sounds play: the plugin-sound worker sums this in (spec 09).
            self.plugins.notification(&self.mixed_for(sound, &prefs));
        } else if let Some(out) = state.out.as_mut()
            && !out(&self.mixed_for(sound, &prefs))
        {
            tracing::debug!("notification sound skipped: mixer input is full");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::session::{Snapshot, UserView};
    use mumcord_audio::mixer::{Playback, PlaybackConfig, PlaybackSink};
    use mumcord_audio::{FRAME_SAMPLES, Frame};

    const ALL: [Sound; 29] = Sound::ALL;

    fn user(session: u32, channel_id: u32, mute: bool, deaf: bool) -> UserView {
        UserView {
            session,
            channel_id,
            name: format!("u{session}"),
            cert_hash: None,
            registered: false,
            self_mute: mute,
            self_deaf: deaf,
            server_mute: false,
            server_deaf: false,
            suppressed: false,
            priority_speaker: false,
            recording: false,
            listening_channel_ids: Vec::new(),
            has_avatar: false,
            avatar_hash: None,
            has_comment: false,
            comment_hash: None,
            volume: 100,
            local_mute: false,
            share_volume: 100,
            mumcord_features: None,
            mumcord_bot: None,
        }
    }

    fn synced(users: Vec<UserView>) -> EngineEvent {
        EngineEvent::ServerSynced(Box::new(Snapshot {
            server_id: 0,
            self_session: 1,
            info: crate::session::ServerInfoView {
                version: String::new(),
                release: None,
                os: None,
                follow_supported: true,
                welcome_text: None,
                default_channel_id: None,
                max_message_length: 5000,
                max_image_message_length: 0,
                allow_html: false,
                max_bandwidth: None,
                max_users: None,
                recording_allowed: None,
                server_label: None,
                server_address: None,
                server_port: None,
                tls_fingerprint: None,
                users_online: 0,
                session_id: None,
                registered: false,
                current_channel_permissions: None,
                mumcord_users: 0,
                tls_trusted: true,
                tls_issuer: None,
                tls_valid_from: None,
                tls_valid_until: None,
                tls_certificate_pem: None,
            },
            channels: Vec::new(),
            users,
            followed_channel_ids: Vec::new(),
            listened_channels: Vec::new(),
            unread: Vec::new(),
            read_only: false,
            rejoin_channel_id: None,
        }))
    }

    fn tracker() -> Tracker {
        let mut t = Tracker::default();
        t.observe(&synced(vec![
            user(1, 10, false, false),
            user(2, 10, false, false),
        ]));
        t
    }

    fn sound(t: &mut Tracker, e: EngineEvent) -> Option<Sound> {
        t.observe(&e).map(|(s, _, _)| s)
    }

    #[test]
    fn event_to_sound_mapping() {
        let mut t = tracker();
        let up = EngineEvent::UserUpserted;
        assert_eq!(
            sound(&mut t, up(user(3, 10, false, false))),
            Some(Sound::UserJoined)
        );
        assert_eq!(sound(&mut t, up(user(3, 10, true, false))), None);
        assert_eq!(
            sound(&mut t, up(user(3, 11, false, false))),
            Some(Sound::UserLeft)
        );
        assert_eq!(sound(&mut t, up(user(4, 11, false, false))), None);
        assert_eq!(
            sound(
                &mut t,
                EngineEvent::UserRemoved {
                    session: 4,
                    actor: None,
                    reason: None,
                    ban: false
                }
            ),
            None
        );
        assert_eq!(
            sound(
                &mut t,
                EngineEvent::UserRemoved {
                    session: 2,
                    actor: None,
                    reason: None,
                    ban: false
                }
            ),
            Some(Sound::UserLeft)
        );
        assert_eq!(
            sound(&mut t, up(user(1, 10, true, false))),
            Some(Sound::Mute)
        );
        assert_eq!(
            sound(&mut t, up(user(1, 10, false, false))),
            Some(Sound::Unmute)
        );
        assert_eq!(
            sound(&mut t, up(user(1, 10, true, true))),
            Some(Sound::Deafen)
        );
        assert_eq!(
            sound(&mut t, up(user(1, 10, true, false))),
            Some(Sound::Undeafen)
        );
        // Own channel change: no sound, and the new channel is what others are compared to.
        assert_eq!(sound(&mut t, up(user(1, 12, true, false))), None);
        assert_eq!(
            sound(&mut t, up(user(5, 12, false, false))),
            Some(Sound::UserJoined)
        );
    }

    /// The default choices with the sound of `events` switched off.
    fn without(events: &[NotifyEvent]) -> SoundPrefs {
        let mut prefs = SoundPrefs::default();
        for event in events {
            prefs.events.get_mut(*event).with = mumcord_store::NotifyWith::Off;
        }
        prefs
    }

    #[test]
    fn every_sound_belongs_to_one_event_and_its_choice_gates_it() {
        let off = without(&NotifyEvent::ALL);
        for s in ALL {
            assert!(
                s.enabled(&SoundPrefs::default()) || s.event().sound_only(),
                "{s:?}"
            );
            assert!(!s.enabled(&off), "{s:?}");
        }
        let only_mute = without(&[NotifyEvent::SelfDeafen]);
        assert!(Sound::Mute.enabled(&only_mute) && Sound::Unmute.enabled(&only_mute));
        assert!(!Sound::Deafen.enabled(&only_mute) && !Sound::Undeafen.enabled(&only_mute));
        let mut notification = SoundPrefs::default();
        notification.events.message.with = mumcord_store::NotifyWith::Notification;
        assert!(!Sound::Message.enabled(&notification));
        for event in NotifyEvent::ALL {
            assert_eq!(Sound::of_event(event).event(), event, "{event:?}");
        }
    }

    fn hub_with_log(settings: SoundPrefs) -> (Arc<SoundHub>, Arc<Mutex<Vec<usize>>>) {
        let hub = SoundHub::new(move || settings.clone());
        let log = Arc::new(Mutex::new(Vec::new()));
        let l = log.clone();
        hub.attach(Box::new(move |s| {
            l.lock().unwrap().push(s.len());
            true
        }));
        (hub, log)
    }

    #[test]
    fn test_sound_plays_even_when_deafened_and_toggles_are_off() {
        let (hub, log) = hub_with_log(without(&[NotifyEvent::Message]));
        hub.observe(&synced(vec![user(1, 10, true, true)]));
        hub.play(Sound::Message);
        assert!(log.lock().unwrap().is_empty());
        hub.play_test(Sound::Message, &SoundSettings::default());
        assert_eq!(log.lock().unwrap().len(), 1);
    }

    #[test]
    fn deafened_suppresses_all_but_undeafen() {
        let (hub, log) = hub_with_log(SoundPrefs::default());
        hub.observe(&synced(vec![
            user(1, 10, false, false),
            user(2, 10, false, false),
        ]));
        hub.observe(&EngineEvent::UserUpserted(user(1, 10, true, true)));
        assert_eq!(log.lock().unwrap().len(), 1, "deafen cue itself plays");
        hub.observe(&EngineEvent::UserUpserted(user(3, 10, false, false)));
        hub.observe(&EngineEvent::UserRemoved {
            session: 2,
            actor: None,
            reason: None,
            ban: false,
        });
        hub.play(Sound::Message);
        assert_eq!(log.lock().unwrap().len(), 1, "nothing while deafened");
        hub.observe(&EngineEvent::UserUpserted(user(1, 10, true, false)));
        assert_eq!(log.lock().unwrap().len(), 2, "undeafen plays");
        hub.play(Sound::Message);
        assert_eq!(log.lock().unwrap().len(), 3);
    }

    #[test]
    fn do_not_disturb_silences_notifications_but_not_voice_or_own_actions() {
        let (hub, log) = hub_with_log(SoundPrefs::default());
        hub.set_do_not_disturb(true);
        for sound in ALL {
            log.lock().unwrap().clear();
            hub.play(sound);
            let played = !log.lock().unwrap().is_empty();
            assert_eq!(played, !sound.notification(), "{sound:?}");
        }
        assert!(!Sound::UserJoined.notification() && !Sound::Mute.notification());
        assert!(Sound::Mention.notification() && Sound::ShareStarted.notification());
        log.lock().unwrap().clear();
        hub.set_do_not_disturb(false);
        hub.play(Sound::Mention);
        assert_eq!(log.lock().unwrap().len(), 1, "plays again once it is off");
    }

    #[test]
    fn nothing_without_audio_or_with_toggle_off() {
        let (hub, log) = hub_with_log(without(&[NotifyEvent::SelfMute]));
        hub.observe(&synced(vec![user(1, 10, false, false)]));
        hub.observe(&EngineEvent::UserUpserted(user(1, 10, true, false)));
        assert!(log.lock().unwrap().is_empty());
        hub.detach();
        hub.observe(&EngineEvent::UserUpserted(user(2, 10, false, false)));
        assert!(log.lock().unwrap().is_empty());
    }

    fn peak_dbfs(samples: &[f32]) -> f32 {
        let peak = samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
        20.0 * peak.log10()
    }

    #[test]
    fn wavs_decode_short_and_quiet() {
        for theme in [SoundTheme::Classic, SoundTheme::Rich] {
            for s in ALL {
                let wav = s.wav(theme);
                assert_eq!(&wav[..4], b"RIFF");
                // 1 channel, 48 kHz, 16 bit.
                assert_eq!(u16::from_le_bytes([wav[22], wav[23]]), 1);
                assert_eq!(
                    u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]),
                    48_000
                );
                assert_eq!(u16::from_le_bytes([wav[34], wav[35]]), 16);
                let samples = s.samples(theme);
                assert!(samples.len() > 48_00, "{theme:?} {s:?} too short");
                let max_ms = max_ms(theme, s);
                assert!(
                    samples.len() <= 48_000 * max_ms / 1000,
                    "{theme:?} {s:?} longer than {max_ms} ms"
                );
                assert!(peak_dbfs(&samples) <= -12.0, "{theme:?} {s:?} too loud");
                assert!(peak_dbfs(&samples) > -40.0, "{theme:?} {s:?} inaudible");
            }
        }
    }

    /// The longest `s` may be in `theme`. Classic cues stay short except the two-part ban
    /// effect. Rich: the kick, ban, quit and new-message sounds take at most 1 s, the connect
    /// chime 1.2 s, the hang up 0.9 s, people joining and leaving and the activity sounds of
    /// others (party, share, viewer, camera, server, plugin) 0.8 s, the mention 0.7 s; the
    /// short cues of your own actions (mute, deafen, own camera, channel switch) stay short.
    fn max_ms(theme: SoundTheme, s: Sound) -> usize {
        match (theme, s) {
            (_, Sound::Banned) => 1000,
            (SoundTheme::Classic, _) => 500,
            (SoundTheme::Rich, Sound::Kicked | Sound::Quit | Sound::Message) => 1000,
            (SoundTheme::Rich, Sound::VoiceJoin) => 1200,
            (SoundTheme::Rich, Sound::HangUp) => 900,
            (
                SoundTheme::Rich,
                Sound::UserJoined
                | Sound::UserLeft
                | Sound::PartyStarted
                | Sound::PartyJoined
                | Sound::PartyLeft
                | Sound::ShareStarted
                | Sound::ShareStopped
                | Sound::ViewerStarted
                | Sound::ViewerStopped
                | Sound::CameraStarted
                | Sound::CameraStopped
                | Sound::ServerJoined
                | Sound::ServerLeft
                | Sound::PluginActivity
                | Sound::PluginEvent,
            ) => 800,
            (SoundTheme::Rich, Sound::Mention) => 700,
            (SoundTheme::Rich, _) => 400,
        }
    }

    #[test]
    fn every_sound_has_a_file_of_its_own() {
        let mut files: Vec<&str> = ALL.iter().map(|s| s.file()).collect();
        files.sort_unstable();
        files.dedup();
        assert_eq!(files.len(), ALL.len(), "two sounds share a file");
        // Every bundled file belongs to a sound, so none is shipped unused.
        for set in [CLASSIC, RICH] {
            assert_eq!(set.len(), ALL.len());
            assert!(set.iter().all(|(name, _)| files.contains(name)));
        }
    }

    #[test]
    fn every_sound_has_a_classic_and_a_rich_variant() {
        for s in ALL {
            let classic = bundled(SoundTheme::Classic, s.file()).expect("classic variant");
            let rich = bundled(SoundTheme::Rich, s.file()).expect("rich variant");
            assert_ne!(classic, rich, "{s:?} sounds the same in both themes");
            assert_eq!(s.wav(SoundTheme::Classic), classic);
            assert_eq!(s.wav(SoundTheme::Rich), rich);
        }
    }

    #[test]
    fn a_missing_variant_falls_back_to_the_other_theme() {
        const CLASSIC_ONLY: &[u8] = b"classic";
        const RICH_ONLY: &[u8] = b"rich";
        let lookup = |theme: SoundTheme, name: &str| match (theme, name) {
            (SoundTheme::Classic, "old") => Some(CLASSIC_ONLY),
            (SoundTheme::Rich, "new") => Some(RICH_ONLY),
            _ => None,
        };
        assert_eq!(resolve("old", SoundTheme::Rich, lookup), CLASSIC_ONLY);
        assert_eq!(resolve("old", SoundTheme::Classic, lookup), CLASSIC_ONLY);
        assert_eq!(resolve("new", SoundTheme::Classic, lookup), RICH_ONLY);
        assert!(
            resolve("none", SoundTheme::Rich, lookup).is_empty(),
            "silent"
        );
    }

    #[test]
    fn the_theme_setting_picks_the_played_variant() {
        for theme in [SoundTheme::Classic, SoundTheme::Rich] {
            let (hub, log) = hub_with_log(SoundPrefs {
                sounds: SoundSettings {
                    theme,
                    ..SoundSettings::default()
                },
                ..SoundPrefs::default()
            });
            hub.observe(&synced(vec![user(1, 10, false, false)]));
            hub.play(Sound::Message);
            let quit = hub.quit(true).expect("quit sound");
            assert_eq!(
                played(&log),
                vec![Sound::Message.samples(theme).len()],
                "{theme:?}"
            );
            assert_eq!(quit.len(), Sound::Quit.samples(theme).len(), "{theme:?}");
            assert_eq!(hub.theme(), theme);
        }
        assert_eq!(SoundSettings::default().theme, SoundTheme::Classic);
    }

    #[test]
    fn the_test_sound_plays_the_previewed_theme() {
        let (hub, log) = hub_with_log(SoundPrefs::default());
        let classic = SoundSettings {
            theme: SoundTheme::Classic,
            ..SoundSettings::default()
        };
        hub.play_test(Sound::VoiceJoin, &classic);
        assert_eq!(
            played(&log),
            vec![Sound::VoiceJoin.samples(SoundTheme::Classic).len()]
        );
    }

    /// Lengths of the played sounds; compared with [`lens`] of the expected ones. Paired
    /// sounds (mute/unmute …) share a length, the join and hang-up sounds have their own.
    fn played(log: &Mutex<Vec<usize>>) -> Vec<usize> {
        log.lock().unwrap().clone()
    }

    fn lens(sounds: &[Sound]) -> Vec<usize> {
        sounds.iter().map(|s| len(*s)).collect()
    }

    /// Sample count of `s` in the default theme, which the hubs in these tests play.
    fn len(s: Sound) -> usize {
        s.samples(SoundTheme::default()).len()
    }

    #[test]
    fn own_and_join_sounds_are_distinct() {
        for s in [
            Sound::UserJoined,
            Sound::Mute,
            Sound::Deafen,
            Sound::Message,
            Sound::HangUp,
        ] {
            assert_ne!(len(s), len(Sound::VoiceJoin), "{s:?}");
        }
        for s in [
            Sound::UserJoined,
            Sound::Mute,
            Sound::Deafen,
            Sound::Message,
        ] {
            assert_ne!(len(s), len(Sound::HangUp), "{s:?}");
        }
    }

    /// Joining from the read-only landing: the join sound plays although still deafened, and
    /// replaces the undeafen and unmute cues of the server's two-step echo.
    #[test]
    fn join_from_read_only_plays_join_instead_of_echo_cues() {
        let (hub, log) = hub_with_log(SoundPrefs::default());
        hub.observe(&synced(vec![
            user(1, 10, true, true),
            user(2, 11, false, false),
        ]));
        hub.voice_join(Some(11), false, false);
        assert!(played(&log).is_empty());
        hub.observe(&EngineEvent::UserUpserted(user(1, 11, true, true)));
        assert_eq!(played(&log), lens(&[Sound::VoiceJoin]));
        hub.observe(&EngineEvent::UserUpserted(user(1, 11, true, false)));
        hub.observe(&EngineEvent::UserUpserted(user(1, 11, false, false)));
        assert_eq!(
            played(&log),
            lens(&[Sound::VoiceJoin]),
            "echo cues replaced"
        );
        hub.observe(&EngineEvent::UserUpserted(user(1, 11, true, false)));
        assert_eq!(
            played(&log),
            lens(&[Sound::VoiceJoin, Sound::Mute]),
            "later own changes sound again"
        );
    }

    /// The join sound follows the server's confirmation of the move: a refused join (e.g. a
    /// channel password is missing, FR-2.78) stays silent, a confirmed one plays it once.
    /// Switching channels while in voice plays the switch sound, not the join sound, once the
    /// server confirms the move; a refused switch stays silent (#325).
    #[test]
    fn channel_switch_sound_waits_for_the_confirmed_move() {
        let (hub, log) = hub_with_log(SoundPrefs::default());
        hub.observe(&synced(vec![user(1, 10, false, false)]));
        hub.channel_switch(12, false, false);
        assert!(played(&log).is_empty(), "not before the server confirms");
        hub.observe(&EngineEvent::UserUpserted(user(1, 10, false, false)));
        assert!(played(&log).is_empty(), "refused: still outside");

        hub.channel_switch(12, false, false);
        hub.observe(&EngineEvent::UserUpserted(user(1, 12, false, false)));
        hub.observe(&EngineEvent::UserUpserted(user(1, 12, false, false)));
        assert_eq!(
            played(&log),
            lens(&[Sound::ChannelSwitch]),
            "once on arrival"
        );
        assert_ne!(len(Sound::ChannelSwitch), len(Sound::VoiceJoin));
    }

    /// The switch is the user's own action: it plays while deafened, but its toggle silences it.
    #[test]
    fn channel_switch_follows_its_toggle_not_deafness() {
        let (hub, log) = hub_with_log(SoundPrefs::default());
        hub.observe(&synced(vec![user(1, 10, true, true)]));
        hub.channel_switch(12, true, true);
        hub.observe(&EngineEvent::UserUpserted(user(1, 12, true, true)));
        assert_eq!(played(&log), lens(&[Sound::ChannelSwitch]), "deafened");

        let (off, log) = hub_with_log(without(&[NotifyEvent::ChannelSwitch]));
        off.observe(&synced(vec![user(1, 10, false, false)]));
        off.channel_switch(12, false, false);
        off.observe(&EngineEvent::UserUpserted(user(1, 12, false, false)));
        assert!(played(&log).is_empty(), "toggle off");
        assert!(Sound::ChannelSwitch.enabled(&SoundPrefs::default()));
    }

    #[test]
    fn join_sound_waits_for_the_confirmed_move() {
        let (hub, log) = hub_with_log(SoundPrefs::default());
        hub.observe(&synced(vec![user(1, 10, false, false)]));
        hub.voice_join(Some(12), false, false);
        assert!(played(&log).is_empty(), "not before the server confirms");
        hub.observe(&EngineEvent::UserUpserted(user(1, 10, false, false)));
        assert!(played(&log).is_empty(), "refused: still outside");

        hub.voice_join(Some(12), false, false);
        hub.observe(&EngineEvent::UserUpserted(user(1, 12, false, false)));
        hub.observe(&EngineEvent::UserUpserted(user(1, 12, false, false)));
        assert_eq!(played(&log), lens(&[Sound::VoiceJoin]), "once on arrival");
    }

    #[test]
    fn a_new_connection_drops_an_unconfirmed_join() {
        let (hub, log) = hub_with_log(SoundPrefs::default());
        hub.observe(&synced(vec![user(1, 10, false, false)]));
        hub.voice_join(Some(12), false, false);
        hub.observe(&synced(vec![user(1, 10, false, false)]));
        hub.observe(&EngineEvent::UserUpserted(user(1, 12, false, false)));
        assert!(played(&log).is_empty());
    }

    #[test]
    fn join_without_voice_change_keeps_later_cues() {
        let (hub, log) = hub_with_log(SoundPrefs::default());
        hub.observe(&synced(vec![user(1, 10, false, false)]));
        hub.voice_join(Some(12), false, false);
        hub.observe(&EngineEvent::UserUpserted(user(1, 12, false, false)));
        hub.observe(&EngineEvent::UserUpserted(user(1, 12, true, false)));
        assert_eq!(played(&log), lens(&[Sound::VoiceJoin, Sound::Mute]));
    }

    #[test]
    fn unreached_join_stops_swallowing_after_two_echoes() {
        let (hub, log) = hub_with_log(SoundPrefs::default());
        hub.observe(&synced(vec![user(1, 10, true, true)]));
        hub.voice_join(None, false, false);
        hub.observe(&EngineEvent::UserUpserted(user(1, 10, true, false)));
        hub.observe(&EngineEvent::UserUpserted(user(1, 10, true, true)));
        hub.observe(&EngineEvent::UserUpserted(user(1, 10, true, false)));
        assert_eq!(played(&log), lens(&[Sound::VoiceJoin, Sound::Undeafen]));
    }

    /// Arrivals the user did not ask for never play the join sound: the read-only landing of a
    /// fresh connect and the restore of channel and mute state after a reconnect.
    #[test]
    fn no_join_sound_for_read_only_landing_or_reconnect_restore() {
        let (hub, log) = hub_with_log(SoundPrefs::default());
        hub.observe(&synced(vec![user(1, 10, false, false)]));
        hub.observe(&EngineEvent::UserUpserted(user(1, 10, true, true)));
        hub.observe(&synced(vec![user(1, 10, false, false)]));
        hub.observe(&EngineEvent::UserUpserted(user(1, 14, false, false)));
        hub.observe(&EngineEvent::UserUpserted(user(1, 14, true, false)));
        assert!(!played(&log).contains(&Sound::VoiceJoin.samples(SoundTheme::default()).len()));
    }

    #[test]
    fn join_sound_waits_for_starting_audio() {
        let hub = SoundHub::new(SoundPrefs::default);
        let log = Arc::new(Mutex::new(Vec::new()));
        let attach = |hub: &SoundHub| {
            let l = log.clone();
            hub.attach(Box::new(move |s| {
                l.lock().unwrap().push(s.len());
                true
            }));
        };
        hub.observe(&synced(vec![user(1, 10, false, false)]));
        hub.voice_join(None, true, false);
        attach(&hub);
        assert_eq!(
            played(&log),
            lens(&[Sound::VoiceJoin]),
            "plays once audio is up"
        );
        hub.detach();
        attach(&hub);
        assert_eq!(played(&log), lens(&[Sound::VoiceJoin]), "only once");

        hub.detach();
        hub.voice_join(None, false, false);
        hub.observe(&synced(vec![user(1, 10, false, false)]));
        attach(&hub);
        assert_eq!(
            played(&log),
            lens(&[Sound::VoiceJoin]),
            "a new connection drops a stale join"
        );
    }

    #[test]
    fn join_sound_toggle() {
        let (hub, log) = hub_with_log(without(&[NotifyEvent::VoiceJoin]));
        hub.observe(&synced(vec![user(1, 10, true, true)]));
        hub.voice_join(None, false, false);
        hub.observe(&EngineEvent::UserUpserted(user(1, 10, true, false)));
        assert!(
            played(&log).is_empty(),
            "off: no join sound, echo still replaced"
        );
    }

    #[test]
    fn hang_up_needs_voice_and_toggle() {
        let (hub, _log) = hub_with_log(SoundPrefs::default());
        hub.observe(&synced(vec![user(1, 10, true, true)]));
        let samples = hub.hang_up().expect("voice on, toggle on, also read-only");
        assert_eq!(
            samples.len(),
            Sound::HangUp.samples(SoundTheme::default()).len()
        );

        let (off, _log) = hub_with_log(without(&[NotifyEvent::HangUp]));
        assert!(off.hang_up().is_none(), "toggle off");

        hub.detach();
        assert!(hub.hang_up().is_none(), "no voice, nothing to hang up");
    }

    #[test]
    fn quit_sound_is_distinct() {
        for s in [Sound::HangUp, Sound::UserLeft, Sound::Kicked, Sound::Banned] {
            assert_ne!(len(s), len(Sound::Quit), "{s:?}");
        }
    }

    /// Muting does not silence the quit sound (it only concerns the microphone); deafening
    /// does, like the other sounds that are not the user's own deafen action.
    #[test]
    fn quit_needs_voice_toggle_and_hearing() {
        let (hub, _log) = hub_with_log(SoundPrefs::default());
        hub.observe(&synced(vec![user(1, 10, true, false)]));
        let samples = hub.quit(true).expect("in voice, toggle on, muted");
        assert_eq!(
            samples.len(),
            Sound::Quit.samples(SoundTheme::default()).len()
        );
        assert!(hub.quit(false).is_none(), "read-only, not in voice");

        let (off, _log) = hub_with_log(without(&[NotifyEvent::Quit]));
        off.observe(&synced(vec![user(1, 10, false, false)]));
        assert!(off.quit(true).is_none(), "toggle off");

        hub.observe(&synced(vec![user(1, 10, true, true)]));
        assert!(hub.quit(true).is_none(), "deafened");

        hub.observe(&synced(vec![user(1, 10, false, false)]));
        hub.detach();
        assert!(hub.quit(true).is_none(), "no audio open");
    }

    #[test]
    fn quit_waits_for_the_sound_but_never_long() {
        assert_eq!(quit_wait(0), Duration::ZERO, "no sound, no wait");
        let quit = Sound::Quit.samples(SoundTheme::default()).len();
        let wait = quit_wait(quit);
        assert!(
            wait > Duration::from_secs_f64(quit as f64 / 48_000.0),
            "{wait:?}"
        );
        assert!(wait <= QUIT_WAIT_MAX);
        assert_eq!(quit_wait(48_000 * 10), QUIT_WAIT_MAX, "capped");
    }

    #[test]
    fn removal_maps_to_kick_or_ban() {
        assert_eq!(Sound::for_removal(Some(2), false), Some(Sound::Kicked));
        assert_eq!(Sound::for_removal(Some(2), true), Some(Sound::Banned));
        assert_eq!(
            Sound::for_removal(None, true),
            Some(Sound::Banned),
            "a ban sounds even without an actor"
        );
        assert_eq!(
            Sound::for_removal(None, false),
            None,
            "a removal by nobody is no kick"
        );
    }

    #[test]
    fn removed_needs_voice_toggle_and_hearing() {
        let (hub, _log) = hub_with_log(SoundPrefs::default());
        hub.observe(&synced(vec![user(1, 10, false, false)]));
        let kicked = hub.removed(Some(2), false).expect("kicked");
        assert_eq!(
            kicked.len(),
            Sound::Kicked.samples(SoundTheme::default()).len()
        );
        let banned = hub.removed(Some(2), true).expect("banned");
        assert_eq!(
            banned.len(),
            Sound::Banned.samples(SoundTheme::default()).len()
        );
        assert!(hub.removed(None, false).is_none(), "no kick, no sound");

        let (off, _log) = hub_with_log(without(&[NotifyEvent::Kicked]));
        assert!(off.removed(Some(2), false).is_none(), "kick toggle off");
        assert!(off.removed(Some(2), true).is_some(), "ban toggle stays on");

        let (deaf, _log) = hub_with_log(SoundPrefs::default());
        deaf.observe(&synced(vec![user(1, 10, true, true)]));
        assert!(deaf.removed(Some(2), true).is_none(), "deafened");

        hub.detach();
        assert!(hub.removed(Some(2), true).is_none(), "no voice");
    }

    #[test]
    fn hang_up_drops_a_pending_join() {
        let hub = SoundHub::new(SoundPrefs::default);
        hub.voice_join(None, false, false);
        assert!(hub.hang_up().is_none());
        let log = Arc::new(Mutex::new(Vec::new()));
        let l = log.clone();
        hub.attach(Box::new(move |s| {
            l.lock().unwrap().push(s.len());
            true
        }));
        assert!(log.lock().unwrap().is_empty());
    }

    struct Capture(Arc<Mutex<Vec<f32>>>);
    impl PlaybackSink for Capture {
        fn write_frame(&mut self, frame: &Frame) -> bool {
            self.0.lock().unwrap().extend_from_slice(frame);
            true
        }
        fn queued_samples(&mut self) -> usize {
            0
        }
    }

    /// The hub's output reaches the mixer's output: a mute toggle makes a sound appear.
    #[test]
    fn mute_toggle_is_audible_in_mixer_output() {
        let out = Arc::new(Mutex::new(Vec::new()));
        let (_playback, ports) =
            Playback::start(Capture(out.clone()), PlaybackConfig::default()).expect("playback");
        let mut mix_in = ports.mix_in;
        let hub = SoundHub::new(SoundPrefs::default);
        hub.attach(Box::new(move |samples| {
            if mix_in.slots() < samples.len() {
                return false;
            }
            samples.iter().for_each(|&s| {
                let _ = mix_in.push(s);
            });
            true
        }));
        hub.observe(&synced(vec![user(1, 10, false, false)]));
        std::thread::sleep(std::time::Duration::from_millis(300));
        let silent_peak = out
            .lock()
            .unwrap()
            .iter()
            .fold(0.0_f32, |m, s| m.max(s.abs()));
        assert!(silent_peak < 1e-4, "no sound before the toggle");

        hub.observe(&EngineEvent::UserUpserted(user(1, 10, true, false)));
        std::thread::sleep(std::time::Duration::from_millis(600));
        let samples = out.lock().unwrap().clone();
        assert!(samples.len() >= FRAME_SAMPLES);
        let peak = samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.05, "mute sound missing in output (peak {peak})");
        assert!(peak_dbfs(&samples) <= -12.0);
    }
    fn party(participants: &[u32], joined: bool) -> EngineEvent {
        EngineEvent::WatchPartyChanged(Some(crate::watch_party::WatchPartyView {
            channel_id: 10,
            video_id: "v".into(),
            playing: true,
            position_ms: 0,
            participants: participants.to_vec(),
            last_action: None,
            joined,
            current_entry: 0,
            playlist: Vec::new(),
            skipped_by: None,
            positions: Vec::new(),
            host: 1,
            history: Vec::new(),
        }))
    }

    fn shares(list: &[(u32, &[u32])]) -> EngineEvent {
        EngineEvent::ScreenSharesChanged(
            list.iter()
                .map(|(session, viewers)| crate::screen_share::ScreenShareView {
                    session: *session,
                    paused: false,
                    sound: false,
                    sound_status: Default::default(),
                    viewers: viewers.to_vec(),
                    blocked: None,
                    kind: None,
                    title: None,
                    elapsed_ms: 0,
                })
                .collect(),
        )
    }

    fn activity_hub(settings: SoundPrefs) -> (Arc<SoundHub>, Arc<Mutex<Vec<usize>>>) {
        let (hub, log) = hub_with_log(settings);
        hub.observe(&synced(vec![
            user(1, 10, false, false),
            user(2, 10, false, false),
            user(3, 10, false, false),
        ]));
        (hub, log)
    }

    /// Lets the rate limit pass without waiting.
    fn open_gap(hub: &SoundHub) {
        hub.state().last_burst = None;
    }

    #[test]
    fn party_events_of_others_play_sounds() {
        let (hub, log) = activity_hub(SoundPrefs::default());
        hub.observe(&party(&[2], false));
        assert_eq!(played(&log), lens(&[Sound::PartyStarted]));
        log.lock().unwrap().clear();
        hub.observe(&party(&[2, 3], false));
        assert_eq!(played(&log), lens(&[Sound::PartyJoined]));
        open_gap(&hub);
        log.lock().unwrap().clear();
        hub.observe(&party(&[2], false));
        assert_eq!(played(&log), lens(&[Sound::PartyLeft]));
    }

    #[test]
    fn own_party_actions_are_silent() {
        let (hub, log) = activity_hub(SoundPrefs::default());
        hub.observe(&party(&[1], true));
        hub.observe(&party(&[1, 2], true));
        assert_eq!(
            played(&log),
            lens(&[Sound::PartyJoined]),
            "only the other joining"
        );
        log.lock().unwrap().clear();
        open_gap(&hub);
        hub.observe(&party(&[2], false));
        assert!(played(&log).is_empty(), "own leave is silent");
        hub.observe(&party(&[1, 2], true));
        assert!(played(&log).is_empty(), "own join is silent");
    }

    #[test]
    fn share_events_play_sounds() {
        let (hub, log) = activity_hub(SoundPrefs::default());
        hub.observe(&shares(&[(2, &[])]));
        assert_eq!(played(&log), lens(&[Sound::ShareStarted]));
        log.lock().unwrap().clear();
        hub.observe(&shares(&[]));
        assert_eq!(played(&log), lens(&[Sound::ShareStopped]));
    }

    #[test]
    fn own_share_and_its_viewers() {
        let (hub, log) = activity_hub(SoundPrefs::default());
        hub.observe(&shares(&[(1, &[])]));
        assert!(played(&log).is_empty(), "own share start is silent");
        hub.observe(&shares(&[(1, &[2])]));
        assert_eq!(played(&log), lens(&[Sound::ViewerStarted]));
        open_gap(&hub);
        log.lock().unwrap().clear();
        hub.observe(&shares(&[(1, &[])]));
        assert_eq!(played(&log), lens(&[Sound::ViewerStopped]));
        log.lock().unwrap().clear();
        hub.observe(&shares(&[]));
        assert!(played(&log).is_empty(), "own share stop is silent");
    }

    #[test]
    fn toggle_off_silences_that_event_only() {
        let (hub, log) = activity_hub(without(&[NotifyEvent::ShareStarted]));
        hub.observe(&shares(&[(2, &[])]));
        assert!(played(&log).is_empty());
        hub.observe(&shares(&[]));
        assert_eq!(played(&log), lens(&[Sound::ShareStopped]));
    }

    #[test]
    fn deafened_user_hears_no_activity() {
        let (hub, log) = activity_hub(SoundPrefs::default());
        hub.observe(&EngineEvent::UserUpserted(user(1, 10, true, true)));
        log.lock().unwrap().clear();
        hub.observe(&party(&[2], false));
        hub.observe(&shares(&[(2, &[])]));
        assert!(played(&log).is_empty());
    }

    #[test]
    fn joins_and_leaves_are_rate_limited_to_one_per_second() {
        let (hub, log) = activity_hub(SoundPrefs::default());
        hub.observe(&party(&[1], true));
        hub.observe(&party(&[1, 2, 3], true));
        assert_eq!(
            log.lock().unwrap().len(),
            1,
            "burst of two joins sounds once"
        );
        hub.observe(&party(&[1], true));
        assert_eq!(
            log.lock().unwrap().len(),
            1,
            "leaves inside the gap are skipped"
        );
        open_gap(&hub);
        hub.observe(&party(&[1, 2], true));
        assert_eq!(
            log.lock().unwrap().len(),
            2,
            "after the gap it sounds again"
        );
    }

    #[test]
    fn changing_channel_ends_activity_silently() {
        let (hub, log) = activity_hub(SoundPrefs::default());
        hub.observe(&shares(&[(2, &[])]));
        log.lock().unwrap().clear();
        hub.observe(&EngineEvent::UserUpserted(user(1, 11, false, false)));
        hub.observe(&shares(&[]));
        assert!(played(&log).is_empty());
    }

    fn room(sharers: &[u32]) -> EngineEvent {
        EngineEvent::CameraRoomChanged(crate::camera::CameraRoomView {
            server_id: 0,
            open: true,
            videos_hidden: false,
            tiles: sharers
                .iter()
                .map(|s| crate::camera::CameraTile {
                    sharer: *s,
                    state: crate::camera::TileState::Playing,
                    hidden: false,
                    quality: crate::camera::TileQuality::Auto,
                    data_saver: false,
                    fps_badge: None,
                    paused: false,
                })
                .collect(),
        })
    }

    fn own_camera(state: CameraState) -> EngineEvent {
        EngineEvent::CameraChanged(crate::camera::CameraView {
            state,
            ..crate::camera::CameraView::off(0)
        })
    }

    /// A hub whose notices, returned or sent to the sink, are collected.
    fn noticing(prefs: SoundPrefs) -> (impl Fn(&EngineEvent), Arc<Mutex<Vec<EventNotice>>>) {
        let (hub, _log) = activity_hub(prefs);
        let notices = Arc::new(Mutex::new(Vec::new()));
        let n = notices.clone();
        hub.set_notices(Box::new(move |notice| n.lock().unwrap().push(notice)));
        let n = notices.clone();
        let observe = move |event: &EngineEvent| n.lock().unwrap().extend(hub.observe(event));
        (observe, notices)
    }

    #[test]
    fn cameras_of_others_sound_after_the_baseline() {
        let (hub, log) = activity_hub(SoundPrefs::default());
        hub.observe(&room(&[2]));
        assert!(
            played(&log).is_empty(),
            "the first room view is the baseline"
        );
        hub.observe(&room(&[2, 3, 1]));
        assert_eq!(played(&log), lens(&[Sound::CameraStarted]));
        log.lock().unwrap().clear();
        hub.observe(&room(&[3]));
        assert_eq!(played(&log), lens(&[Sound::CameraStopped]));
        log.lock().unwrap().clear();
        hub.observe(&EngineEvent::UserUpserted(user(1, 11, false, false)));
        hub.observe(&room(&[4]));
        assert!(played(&log).is_empty(), "moving takes a new baseline");
    }

    #[test]
    fn the_own_camera_sounds_on_air_and_off() {
        let (hub, log) = activity_hub(SoundPrefs::default());
        hub.observe(&own_camera(CameraState::Preview));
        hub.observe(&own_camera(CameraState::Requesting));
        assert!(played(&log).is_empty());
        hub.observe(&own_camera(CameraState::OnAir));
        assert_eq!(played(&log), lens(&[Sound::OwnCameraStarted]));
        hub.observe(&own_camera(CameraState::OnAir));
        log.lock().unwrap().clear();
        hub.observe(&own_camera(CameraState::Off));
        assert_eq!(played(&log), lens(&[Sound::OwnCameraStopped]));
    }

    #[test]
    fn notices_follow_the_notification_part_of_the_choice() {
        // People coming and going start on Sound only (#1144); these two notify here.
        let mut prefs = SoundPrefs::default();
        prefs.events.channel_joins.with = mumcord_store::NotifyWith::Both;
        prefs.events.camera_started.with = mumcord_store::NotifyWith::Both;
        let (observe, notices) = noticing(prefs);
        observe(&EngineEvent::UserUpserted(user(4, 10, false, false)));
        observe(&room(&[]));
        observe(&room(&[2]));
        observe(&shares(&[(3, &[])]));
        observe(&shares(&[]));
        observe(&EngineEvent::UserUpserted(user(1, 10, true, false)));
        let got: Vec<_> = notices.lock().unwrap().clone();
        assert_eq!(
            got,
            [
                EventNotice {
                    sound: Sound::UserJoined,
                    session: Some(4)
                },
                EventNotice {
                    sound: Sound::CameraStarted,
                    session: Some(2)
                },
                // The started share is notified by the UI's activity path.
                EventNotice {
                    sound: Sound::ShareStopped,
                    session: Some(3)
                },
            ],
            "own mute never notifies"
        );

        let mut sound_only = SoundPrefs::default();
        sound_only.events.channel_joins.with = mumcord_store::NotifyWith::Sound;
        let (observe, notices) = noticing(sound_only);
        observe(&EngineEvent::UserUpserted(user(4, 10, false, false)));
        assert!(notices.lock().unwrap().is_empty());
    }

    #[test]
    fn a_notification_only_event_notifies_without_a_sound() {
        let mut prefs = SoundPrefs::default();
        prefs.events.channel_joins.with = mumcord_store::NotifyWith::Notification;
        prefs.events.hang_up.with = mumcord_store::NotifyWith::Both;
        let (hub, log) = activity_hub(prefs.clone());
        let notices = Arc::new(Mutex::new(Vec::new()));
        let n = notices.clone();
        hub.set_notices(Box::new(move |notice| n.lock().unwrap().push(notice)));
        hub.set_notices(Box::new(|_| panic!("only the first sink counts")));
        let left = hub.observe(&EngineEvent::UserRemoved {
            session: 2,
            actor: None,
            reason: None,
            ban: false,
        });
        notices.lock().unwrap().extend(left);
        assert!(played(&log).is_empty());
        assert_eq!(notices.lock().unwrap().len(), 1);
        assert!(hub.hang_up().is_some());
        assert!(hub.removed(Some(7), true).is_some());
        let kinds: Vec<_> = notices.lock().unwrap().iter().map(|n| n.sound).collect();
        assert_eq!(kinds, [Sound::UserLeft, Sound::HangUp, Sound::Banned]);
    }

    #[test]
    fn the_notification_volume_scales_every_sound() {
        let rich = Sound::Message.samples(SoundTheme::Rich);
        let full = with_volume(&rich, 100);
        let half = with_volume(&rich, 50);
        assert_eq!(full.len(), half.len());
        for (f, h) in full.iter().zip(&half) {
            assert!((f * 0.5 - h).abs() < 1e-6);
        }
        assert!(with_volume(&rich, 0).iter().all(|s| *s == 0.0));
        assert_eq!(with_volume(&rich, 250), full);
    }

    #[test]
    fn the_hub_plays_the_chosen_pack_and_previews_its_samples() {
        let prefs = SoundPrefs {
            sounds: SoundSettings {
                pack: Some("calm".into()),
                ..SoundSettings::default()
            },
            ..SoundPrefs::default()
        };
        let (hub, log) = hub_with_log(prefs.clone());
        let calm = hub.library().samples(Sound::Message, &prefs.sounds);
        assert_ne!(
            &*calm,
            Sound::Message.samples(SoundTheme::Classic).as_slice()
        );
        hub.play(Sound::Message);
        assert_eq!(played(&log), vec![calm.len()]);
        assert_eq!(hub.sound_settings().pack.as_deref(), Some("calm"));
        hub.preview_samples(&calm);
        hub.preview(NotifyEvent::Message, &prefs.sounds);
    }
}
