//! The single app settings record. Every field has a serde default so settings saved
//! by an older version load cleanly and new fields need no database migration.

use std::collections::BTreeMap;

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSql, ToSqlOutput, ValueRef};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::db::Store;
use crate::error::Result;
use crate::notify_events::{EventSettings, NotifyEvent};
use crate::servers::ServerId;
use crate::settings_compat;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreference {
    /// Follow the OS setting (FR-1.35).
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TalkMode {
    #[default]
    VoiceActivation,
    PushToTalk,
    /// Always transmit (Mumble's "Continuous"); self-mute still stops sending.
    Continuous,
}

/// How voice activation decides to open the mic (FR-1.57, QA.39).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceActivation {
    /// Speech detection (default).
    #[default]
    Automatic,
    /// Opens when the input level reaches `voice_threshold_dbfs`.
    Manual,
}

/// Which noise suppression runs while `Settings::noise_suppression` is on (Settings → Voice,
/// FR-3.65). The names are the product names, not the libraries behind them; the aliases read rows
/// written by development builds of PR #126, which stored the library names.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoiseBackend {
    /// "Light": `sonora-ns`, WebRTC's classical suppressor at one fixed strength, lowest CPU.
    #[serde(alias = "sonora")]
    Light,
    /// "Standard": `nnnoiseless`, the 2018 RNNoise model (default).
    #[default]
    #[serde(alias = "nnnoiseless")]
    Standard,
    /// "Advanced (AI)", Beta: `rnnoise-rs`, the 2024 RNNoise model, more CPU (issue #176).
    #[serde(alias = "rnnoise")]
    Advanced,
}

/// Default manual threshold in dBFS.
pub const DEFAULT_VOICE_THRESHOLD_DBFS: i32 = -40;
/// Largest file the user accepts from others (Settings → Files, spec 07 §7.1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilesMaxSize {
    #[serde(rename = "100M")]
    M100,
    #[serde(rename = "500M")]
    M500,
    #[default]
    #[serde(rename = "1G")]
    G1,
    #[serde(rename = "2G")]
    G2,
}

impl FilesMaxSize {
    /// The limit in bytes.
    pub const fn bytes(self) -> u64 {
        match self {
            Self::M100 => 100 * 1024 * 1024,
            Self::M500 => 500 * 1024 * 1024,
            Self::G1 => 1024 * 1024 * 1024,
            Self::G2 => 2 * 1024 * 1024 * 1024,
        }
    }
}

/// Screen share resolution (Settings → Screen sharing). The 4K option is hidden for now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScreenResolution {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "720")]
    P720,
    #[serde(rename = "1080")]
    P1080,
    #[serde(rename = "1440")]
    P1440,
}

/// Screen share frame rate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScreenFps {
    #[serde(rename = "15")]
    Fps15,
    #[default]
    #[serde(rename = "30")]
    Fps30,
    #[serde(rename = "60")]
    Fps60,
}

/// What the screen share encoder favours.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenOptimize {
    #[default]
    Balanced,
    Text,
    Motion,
}

/// Screen share video codec; `Auto` picks the best one this machine can encode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenCodec {
    #[default]
    Auto,
    Av1,
    Vp9,
}

/// Own upload limit for screen sharing in Mbit/s; `Auto` measures it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScreenUploadLimit {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "2")]
    Mbit2,
    #[serde(rename = "5")]
    Mbit5,
    #[serde(rename = "10")]
    Mbit10,
    #[serde(rename = "20")]
    Mbit20,
}

/// Default for `Settings::preview_cache_days` (QA.42).
pub const DEFAULT_PREVIEW_CACHE_DAYS: u32 = 7;

/// What closing the main window does while connected (FR-1.38).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseBehaviour {
    #[default]
    Ask,
    MinimizeToTray,
    Quit,
}

/// Who may send the user private messages (issue #141). The filter is local: the server still
/// delivers every message.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PmRule {
    #[default]
    Everyone,
    FriendsOnly,
    Nobody,
}

/// "Private messages from" with its per-server override and exceptions (issue #141).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivateMessageSettings {
    /// The rule of every server without an override.
    pub rule: PmRule,
    /// Servers with their own rule; a missing server uses `rule`.
    pub server_rules: BTreeMap<ServerId, PmRule>,
    /// People in the own current channel may always send private messages.
    pub allow_current_channel: bool,
    /// People with an accepted conversation may keep sending private messages ("Friends only").
    pub allow_accepted: bool,
    /// Filtered messages from standard clients are kept as message requests; off drops them.
    pub keep_requests: bool,
}

impl Default for PrivateMessageSettings {
    fn default() -> Self {
        Self {
            rule: PmRule::Everyone,
            server_rules: BTreeMap::new(),
            allow_current_channel: true,
            allow_accepted: true,
            keep_requests: true,
        }
    }
}

impl PrivateMessageSettings {
    /// The rule that applies on `server`.
    pub fn rule_for(&self, server: ServerId) -> PmRule {
        self.server_rules.get(&server).copied().unwrap_or(self.rule)
    }
}

/// How channel messages of blocked users are shown (issue #140, FR-3.98). They are still
/// received; only the display changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockedMessages {
    /// A collapsed line the user can open.
    #[default]
    Collapse,
    Hide,
}

/// How chat messages are laid out (FR-1.48a, QA.25).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatDisplay {
    /// Avatar per message group, name and time above the indented text.
    #[default]
    Cozy,
    /// No avatars; time, name and text on one line.
    Compact,
}

/// Detail of the local log files (FR-1.40).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
}

/// Which message notifications are shown (FR-1.48c, QA.16).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationMode {
    /// In-app toasts only, while the window has focus. The default for new profiles (#660).
    #[default]
    InApp,
    /// System notifications only, also while the window has focus.
    Desktop,
    /// Toasts while the window has focus, system notifications otherwise.
    Both,
    Off,
}

/// Which set of notification sounds plays (#325). A sound missing from the chosen set plays from
/// the other one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundTheme {
    /// The short synthesized tones Mumcord started with.
    #[default]
    Classic,
    /// Fuller sounds made with ElevenLabs.
    Rich,
}

/// Read aloud (spec 22, section 7): speaks new messages with the system's voices. Off by
/// default; the other fields keep their values while it is off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadAloudSettings {
    /// The main switch (FR-22.1).
    pub enabled: bool,
    /// New messages in the own channel (FR-22.4).
    pub channel_chat: bool,
    /// New private messages (FR-22.5).
    pub private_messages: bool,
    /// Only messages that mention the user; overrides the two above without changing them
    /// (FR-22.6).
    pub mentions_only: bool,
    /// Messages that mention the user, as a switch of its own next to the two above
    /// (specs/05, FR-5.164). Only the phones have it, see [`ReadAloudSettings::reads`].
    pub mentions: bool,
    /// Someone joins or leaves the own channel (FR-22.11).
    pub joins: bool,
    /// A screen share or watch party starts in the own channel (FR-22.12).
    pub shares: bool,
    /// Server and system messages (FR-22.13).
    pub system_messages: bool,
    /// The system's identifier of the voice; `None` is the system default. Kept when the
    /// voice is missing, in case it comes back (FR-22.26).
    pub voice: Option<String>,
    /// 50–200 (0.5× to 2.0×), step 10. Clamped on load.
    pub speed_percent: u16,
    /// 0–100, step 5. Clamped on load.
    pub volume_percent: u8,
    /// Say the sender's name first (FR-22.20).
    pub sender_name: bool,
    /// Cut long messages at 300 characters instead of 1,000 (FR-22.19).
    pub shorten_long: bool,
}

/// Where a new chat message arrived, for [`ReadAloudSettings::reads`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadAloudSource {
    Private,
    /// The channel the user's voice is in.
    OwnChannel,
    /// A channel the user only follows or listens to.
    OtherChannel,
}

/// Slowest and fastest read-aloud speed in percent (FR-22.27).
pub const MIN_READ_ALOUD_SPEED_PERCENT: u16 = 50;
pub const MAX_READ_ALOUD_SPEED_PERCENT: u16 = 200;

impl Default for ReadAloudSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            channel_chat: true,
            private_messages: true,
            mentions_only: false,
            mentions: true,
            joins: true,
            shares: false,
            system_messages: false,
            voice: None,
            speed_percent: 100,
            volume_percent: 70,
            sender_name: true,
            shorten_long: true,
        }
    }
}

impl ReadAloudSettings {
    /// Whether the switches of the phones want this message read (specs/05, FR-5.164): one that
    /// matches it is enough. What is never read (FR-22.8 to FR-22.10) is the caller's to leave
    /// out. `mentions_only` belongs to the desktop and is ignored.
    pub fn reads(&self, source: ReadAloudSource, mentions_user: bool) -> bool {
        let by_source = match source {
            ReadAloudSource::Private => self.private_messages,
            ReadAloudSource::OwnChannel => self.channel_chat,
            ReadAloudSource::OtherChannel => false,
        };
        self.enabled && (by_source || (self.mentions && mentions_user))
    }

    fn clamp(&mut self) {
        self.speed_percent = self
            .speed_percent
            .clamp(MIN_READ_ALOUD_SPEED_PERCENT, MAX_READ_ALOUD_SPEED_PERCENT);
        self.volume_percent = self.volume_percent.min(100);
    }
}

/// The sound theme and the notification volume (FR-1.27). Which event plays a sound is in
/// [`EventSettings`] (#1115).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundSettings {
    /// Which set of sounds plays (#325); with a [`pack`](Self::pack) the theme the pack's
    /// missing sounds come from (#1113). A stored record without it had the old default,
    /// Classic.
    #[serde(default)]
    pub theme: SoundTheme,
    /// "Notification volume" (#1115): loudness of the notification sounds in percent, 0–100,
    /// separate from voices. Clamped on load.
    pub volume_percent: u8,
    /// The id of the chosen sound pack (#1113, FR-1.27b); `None` plays the theme alone. An id
    /// whose pack is gone also plays the theme. New profiles start with [`DEFAULT_SOUND_PACK`];
    /// a stored record without it predates packs and keeps playing its theme.
    #[serde(default)]
    pub pack: Option<String>,
    /// The id of the pack that brings the sounds the chosen [`pack`](Self::pack) does not have;
    /// `None` takes them from the theme, as does a sound this pack does not have either.
    #[serde(default)]
    pub fallback_pack: Option<String>,
    /// Own sound files replacing the sounds of single events (#1113), at most one per event.
    pub custom: Vec<CustomSound>,
}

/// The sound pack of new profiles (#1113): the bundled Lo-fi pack, with Rich as its fallback.
pub const DEFAULT_SOUND_PACK: &str = "lo-fi";

impl Default for SoundSettings {
    /// The sounds of a new profile. Stored records fill missing fields from the field defaults
    /// instead (Classic, no pack), so existing profiles keep what they had.
    fn default() -> Self {
        Self {
            theme: SoundTheme::Rich,
            volume_percent: 100,
            pack: Some(DEFAULT_SOUND_PACK.to_owned()),
            fallback_pack: None,
            custom: Vec::new(),
        }
    }
}

/// Quietest and loudest volume trim of an own sound in dB (#1113).
pub const MIN_CUSTOM_SOUND_TRIM_DB: i8 = -12;
pub const MAX_CUSTOM_SOUND_TRIM_DB: i8 = 6;

/// Longest file name of an own sound kept for display, in characters.
const MAX_CUSTOM_SOUND_NAME: usize = 120;

/// An own file that replaces every sound of one event (#1113, FR-1.27b). The engine keeps the
/// decoded copy; the settings remember what to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomSound {
    pub event: NotifyEvent,
    /// Name of the file the user picked, shown in the event's row.
    pub file_name: String,
    /// Volume trim in dB, [`MIN_CUSTOM_SOUND_TRIM_DB`]–[`MAX_CUSTOM_SOUND_TRIM_DB`].
    pub trim_db: i8,
}

impl SoundSettings {
    /// The own sound of `event`, if the user replaced it.
    pub fn custom(&self, event: NotifyEvent) -> Option<&CustomSound> {
        self.custom.iter().find(|c| c.event == event)
    }

    /// Keeps stored values in range: volume and trims clamped, one own sound per event, file
    /// names cut to a sane length.
    fn normalize(&mut self) {
        self.volume_percent = self.volume_percent.min(100);
        let mut seen = Vec::new();
        self.custom.retain(|c| {
            let first = !seen.contains(&c.event);
            seen.push(c.event);
            first
        });
        for custom in &mut self.custom {
            custom.trim_db = custom
                .trim_db
                .clamp(MIN_CUSTOM_SOUND_TRIM_DB, MAX_CUSTOM_SOUND_TRIM_DB);
            if let Some((cut, _)) = custom.file_name.char_indices().nth(MAX_CUSTOM_SOUND_NAME) {
                custom.file_name.truncate(cut);
            }
        }
    }
}

/// Screen corner the in-game overlay sits in (FR-1.46b).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayCorner {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Global switch of the in-game overlay (FR-1.46b, QA.55).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InGameOverlayMode {
    /// Never active: the Linux layer is not registered, nothing is loaded into games.
    #[default]
    Off,
    /// Active in every game unless switched off for that game (or the game is on the bundled
    /// blocklist and was not explicitly confirmed).
    On,
}

/// How a game is recognised: its Steam app id when Steam started it, else its executable name
/// (compared without regard to case).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum GameKey {
    Steam(u32),
    Exe(String),
}

impl GameKey {
    /// Whether this key names the same game, executable names compared ignoring case.
    pub fn matches(&self, other: &GameKey) -> bool {
        match (self, other) {
            (GameKey::Steam(a), GameKey::Steam(b)) => a == b,
            (GameKey::Exe(a), GameKey::Exe(b)) => a.eq_ignore_ascii_case(b),
            _ => false,
        }
    }
}

/// Default in-game overlay size and opacity in percent.
pub const DEFAULT_INGAME_SIZE_PERCENT: u8 = 100;
pub const DEFAULT_INGAME_OPACITY_PERCENT: u8 = 90;

/// Options of the in-game overlay for one game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameOverlayEntry {
    pub key: GameKey,
    /// Display name (from the game list or the process); plain text.
    pub name: String,
    /// `None` follows the global mode, `Some` overrides it for this game.
    pub enabled: Option<bool>,
    /// The user confirmed the stronger warning for a game on the blocklist; without it a
    /// blocklisted game stays off even when `enabled` is `Some(true)` (QA.56).
    pub risk_confirmed: bool,
    pub corner: OverlayCorner,
    /// Percent of the default size, 50–200.
    pub size_percent: u8,
    /// Percent, 20–100.
    pub opacity_percent: u8,
    pub show_whole_channel: bool,
    pub show_channel_name: bool,
}

impl Default for GameOverlayEntry {
    fn default() -> Self {
        Self {
            key: GameKey::Exe(String::new()),
            name: String::new(),
            enabled: None,
            risk_confirmed: false,
            corner: OverlayCorner::TopLeft,
            size_percent: DEFAULT_INGAME_SIZE_PERCENT,
            opacity_percent: DEFAULT_INGAME_OPACITY_PERCENT,
            show_whole_channel: false,
            show_channel_name: true,
        }
    }
}

/// In-game overlay options (FR-1.46b).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InGameOverlaySettings {
    pub mode: InGameOverlayMode,
    /// Games with their own options; at most one entry per game.
    pub games: Vec<GameOverlayEntry>,
}

impl InGameOverlaySettings {
    /// The entry for `key`, if the game has one.
    pub fn entry(&self, key: &GameKey) -> Option<&GameOverlayEntry> {
        self.games.iter().find(|g| g.key.matches(key))
    }
}

/// Positional audio options (FR-1.41).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PositionalSettings {
    pub enabled: bool,
    /// Metres; voices are at full volume up to this distance.
    pub min_distance: f32,
    /// Metres; voices are fully attenuated beyond this distance.
    pub max_distance: f32,
    /// How the positional audio viewer turns its map (FR-25.9).
    pub viewer_orientation: ViewerOrientation,
}

/// Map orientation of the positional audio viewer (FR-25.9).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewerOrientation {
    /// The map turns with the view: ahead is always up.
    #[default]
    FacingUp,
    /// The game's forward axis is up; the view cone turns.
    NorthUp,
}

impl Default for PositionalSettings {
    // Same defaults as the official Mumble client.
    fn default() -> Self {
        Self {
            enabled: false,
            min_distance: 1.0,
            max_distance: 15.0,
            viewer_orientation: ViewerOrientation::FacingUp,
        }
    }
}

/// Answer to a question asked once; `Unset` means the user was not asked yet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Consent {
    #[default]
    Unset,
    Yes,
    No,
}

/// Which releases the updater offers: only final releases, or release candidates as well.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    Stable,
    ReleaseCandidates,
}

/// How peer-to-peer features (screen share, full-size images) reach another Mumcord user
/// (spec 04, FR-4.1): directly, through the server's mumpeer relay, or not at all.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum P2pMode {
    /// Direct first, relay when direct fails.
    DirectRelay,
    /// Always the relay when one is announced, so the other person never sees this IP address.
    /// The default for new installs (#590).
    #[default]
    RelayFirst,
    DirectOnly,
    RelayOnly,
    Off,
}

/// The setup style chosen in the setup wizard (issue #159). Settings shows it as "Balanced" or
/// "Balanced, customised" and counts the differences from the preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupPreset {
    EverythingOn,
    Balanced,
    MaximumPrivacy,
    Custom,
}

impl P2pMode {
    /// The snake_case name, as in the settings JSON; stored for per-server overrides.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DirectRelay => "direct_relay",
            Self::RelayFirst => "relay_first",
            Self::DirectOnly => "direct_only",
            Self::RelayOnly => "relay_only",
            Self::Off => "off",
        }
    }
}

impl ToSql for P2pMode {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(self.as_str().into())
    }
}

impl FromSql for P2pMode {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "direct_relay" => Ok(Self::DirectRelay),
            "relay_first" => Ok(Self::RelayFirst),
            "direct_only" => Ok(Self::DirectOnly),
            "relay_only" => Ok(Self::RelayOnly),
            "off" => Ok(Self::Off),
            other => Err(FromSqlError::Other(
                format!("unknown p2p mode {other:?}").into(),
            )),
        }
    }
}

/// A custom colour theme (FR-2.14, FR-2.15) with a dark and a light version. Each colour map
/// holds the seven keys background, surface, text, accent, talking, warning and error as
/// lowercase `#rrggbb`; the UI validates them and generates a missing version, so the store only
/// keeps what it is given. Built-in presets live in the UI and are not stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Theme {
    pub id: String,
    pub name: String,
    /// The single colour set of themes saved before themes had two versions. The UI reads it as
    /// the version matching its brightness; saving the theme again writes the two sets instead.
    #[serde(default, alias = "colours", skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, String>,
    #[serde(default, rename = "colours_dark", alias = "colors_dark")]
    pub colors_dark: BTreeMap<String, String>,
    #[serde(default, rename = "colours_light", alias = "colors_light")]
    pub colors_light: BTreeMap<String, String>,
    /// True while that version was generated from the other one and not edited by hand.
    #[serde(default)]
    pub light_generated: bool,
    #[serde(default)]
    pub dark_generated: bool,
}

/// Id of the built-in theme used until the user picks another one.
pub const DEFAULT_APP_THEME_ID: &str = "mumcord-dark";
/// Default and bounds of the number of simultaneously connected servers (FR-2.1).
pub const DEFAULT_MAX_CONNECTED_SERVERS: u8 = 5;
pub const MIN_MAX_CONNECTED_SERVERS: u8 = 1;
pub const MAX_MAX_CONNECTED_SERVERS: u8 = 15;
/// Range and default of the lowered video level while people talk, in percent (FR-2.76).
pub const MIN_VIDEO_DUCKING_PERCENT: u8 = 10;
pub const MAX_VIDEO_DUCKING_PERCENT: u8 = 80;
pub const DEFAULT_VIDEO_DUCKING_PERCENT: u8 = 30;
/// Level listened channels drop to while the own channel talks, in percent of their own
/// volume (spec 17, FR-17.26). The range is the one of the video ducking.
pub const DEFAULT_LISTEN_DUCKING_PERCENT: u8 = 30;

/// Most applications on the "Never lower these apps" list (FR-28.1).
pub const MAX_APP_EXCLUSIONS: usize = 100;
/// Longest application name on that list, in characters.
pub const MAX_APP_EXCLUSION_CHARS: usize = 100;

/// The "Never lower these apps" list as stored (FR-28.1): names trimmed, empty ones and
/// duplicates (ignoring case) dropped, each cut to [`MAX_APP_EXCLUSION_CHARS`] and the list to
/// [`MAX_APP_EXCLUSIONS`] entries. The first spelling of a name wins.
pub fn normalize_app_exclusions(names: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    names
        .into_iter()
        .map(|name| {
            name.trim()
                .chars()
                .take(MAX_APP_EXCLUSION_CHARS)
                .collect::<String>()
        })
        .filter(|name| !name.is_empty() && seen.insert(name.to_lowercase()))
        .take(MAX_APP_EXCLUSIONS)
        .collect()
}

/// A saved whisper or shout target (issue #67). Targets and their hotkeys are global: they
/// name people and channels, which are looked up on the server the user talks on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhisperTarget {
    /// Stable id the UI and the hotkeys refer to.
    pub id: String,
    pub name: String,
    pub receivers: WhisperReceivers,
    /// Hold-to-talk key in the push-to-talk key format; none by default (Q1.7).
    #[serde(default)]
    pub hotkey: Option<String>,
}

/// Who hears a whisper target: what Mumble's `VoiceTarget` message can name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WhisperReceivers {
    /// People by name (whisper).
    People { names: Vec<String> },
    /// Everyone in a channel, found by its name path below the root (shout).
    Channel {
        path: Vec<String>,
        #[serde(default)]
        children: bool,
        #[serde(default)]
        links: bool,
        /// Only members of this ACL group, e.g. `admin`.
        #[serde(default)]
        group: Option<String>,
    },
}

/// A global hotkey (issue #64): a key in the push-to-talk key format and what it does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hotkey {
    pub key: String,
    pub action: HotkeyAction,
}

/// What a global hotkey does. Hotkeys are global for all servers (Q1.7); only "switch to
/// channel" names a server, because a channel only exists there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HotkeyAction {
    ToggleMute,
    ToggleDeafen,
    ToggleDnd,
    /// Leaves voice, or joins voice again on the shown server.
    JoinLeaveVoice,
    /// Moves voice to the next connected server.
    SwitchVoiceServer,
    /// Moves voice to `path` (channel names below the root) on `server_id`.
    SwitchChannel {
        server_id: ServerId,
        path: Vec<String>,
    },
    PreviousChannel,
    ToggleMemberColumn,
    /// Switches positional audio on or off (FR-25.20).
    TogglePositional,
    /// Opens the positional audio viewer, or closes it when open (FR-25.22).
    OpenPositionalViewer,
    OpenQuickSettings,
    OpenMumcord,
    /// Starts a call recording with the saved defaults, or stops it (FR-26.37).
    ToggleRecording,
    /// Stops reading aloud and empties its queue, like "Stop all" (spec 22 section 5.6).
    StopReading,
}

/// How plugin updates are handled (FR-6.66).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginUpdates {
    #[default]
    Auto,
    Notify,
    Off,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The first-start wizard was finished (FR-1.1).
    pub wizard_completed: bool,
    pub theme: ThemePreference,
    /// UI language as ISO 639-1 code, or ISO 639-2/3 where a language has none (Klingon `tlh`),
    /// with a region where one language has several written standards (`zh-HK`, `zh-TW`);
    /// `None` follows the OS language. Kept as a plain string so unknown codes never break loading the settings file.
    pub language: Option<String>,
    pub talk_mode: TalkMode,
    pub voice_activation: VoiceActivation,
    /// Manual voice-activation threshold in dBFS, -60 to 0 (FR-1.57). Used in manual mode only.
    pub voice_threshold_dbfs: i32,
    pub ptt_key: Option<String>,
    /// Linux Wayland: read mouse buttons for push-to-talk from input devices (needs the
    /// `input` group; opt-in, FR-1.39, QA.4).
    pub allow_mouse_buttons: bool,
    /// Linux Wayland: start through XWayland and use the X11 push-to-talk path
    /// (FR-1.48, QA.5). Read before the window system starts; applies on restart.
    pub ptt_compatibility_mode: bool,
    /// Whisper and shout targets (issue #67), in the user's order.
    pub whisper_targets: Vec<WhisperTarget>,
    /// Global hotkeys work while Mumcord is in the background; off, they only work while its
    /// window has the focus (issue #64).
    pub global_hotkeys: bool,
    /// Global hotkeys in the user's order; none by default (Q1.7).
    pub hotkeys: Vec<Hotkey>,
    /// Device names; `None` uses the system default device.
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    pub noise_suppression: bool,
    /// Noise suppression backend (Settings → Voice); only the selected one processes the mic.
    pub noise_suppression_backend: NoiseBackend,
    pub echo_cancellation: bool,
    /// Lets the echo canceller also remove the sound of other applications, by using the sound
    /// of the whole output device as its reference (specs/20, FR-20.1). Needs
    /// `echo_cancellation`; never changed by the app itself.
    pub system_echo_reference: bool,
    pub auto_gain: bool,
    /// Manual microphone gain in percent, 0–200 (100 = unchanged); the voice-bar popover slider.
    pub input_gain_percent: u16,
    /// Master volume of everything played, in percent, 0–100 (100 = unchanged).
    pub output_volume_percent: u16,
    /// "Music quality" (Settings → Audio, FR-1.24, QA.37): the bitrate cap rises from 96 kbit/s to
    /// the server limit (at most 510 kbit/s), the encoder is tuned for music and noise
    /// suppression and automatic gain are bypassed. Off by default.
    pub music_quality: bool,
    /// "Low-latency mode" (Settings → Audio, issue #156) for playing music together: 10 ms
    /// low-delay Opus packets, a minimal jitter buffer, small device buffers, and echo
    /// cancellation, noise suppression and automatic gain bypassed. Off by default.
    pub low_latency: bool,
    /// "Mute my microphone while others talk" on the phones (specs/05, FR-5.169): nothing is sent
    /// while someone is heard, without touching the mute state. Off by default; the desktop app
    /// has no switch for it.
    pub half_duplex: bool,
    /// Own bitrate cap in kbit/s (Settings → Audio, FR-2.64), independent of `music_quality`;
    /// `None` is "Max": the highest bitrate the server and the packet size allow. Defaults to
    /// 96 kbit/s (lower if the server allows less). Automatic lowering on packet loss works below it.
    pub bitrate_kbps: Option<u32>,
    /// "Lower video sound while people talk" (Settings → Audio, FR-2.76): the watch-party video
    /// and watched screen-share sound drop to `video_ducking_percent` while someone in the own
    /// voice channel talks. On by default.
    pub video_ducking: bool,
    /// The lowered level in percent of the normal volume, 10–80 (default 30). Clamped on load.
    pub video_ducking_percent: u8,
    /// Level of auto-lowered listened channels in percent of their own volume, 10–80
    /// (default 30, FR-17.26). Clamped on load.
    pub listen_ducking_percent: u8,
    /// "Lower other apps while people talk" (Settings → Voice & Audio, spec 28): other
    /// applications' volume drops to `other_apps_ducking_percent` while someone in the own voice
    /// channel talks. Off by default (FR-28.1).
    pub other_apps_ducking: bool,
    /// The level other applications drop to, in percent of their own volume, 10–80 (default
    /// 30). Clamped on load.
    pub other_apps_ducking_percent: u8,
    /// "Also lower them while I talk" (FR-28.4). Off by default.
    pub other_apps_ducking_self: bool,
    /// Applications that are never lowered, by shown or program name (FR-28.10). Normalised on
    /// load by [`normalize_app_exclusions`].
    pub other_apps_ducking_exclusions: Vec<String>,
    pub sounds: SoundSettings,
    /// Read aloud (spec 22).
    pub read_aloud: ReadAloudSettings,
    /// How each event notifies: sound, notification, both or nothing (#1115). Records from
    /// before it are migrated from `sounds`, `notifications` and `activity_notifications`.
    pub events: EventSettings,
    /// "Keep activity history after a restart" (#661): the activity feed is saved on this
    /// device. Off by default; the "Everything on" setup preset turns it on.
    pub keep_activity_history: bool,
    /// The Mumcord "Do Not Disturb" switch (FR-3.111): no notification sounds and no toasts or
    /// system notifications on any server. Badges still count. Off by default.
    pub do_not_disturb: bool,
    /// "Follow system Do Not Disturb" (FR-3.112): the desktop's Do Not Disturb or Focus mode
    /// also turns Do Not Disturb on. On by default.
    pub follow_system_dnd: bool,
    pub close_behaviour: CloseBehaviour,
    pub chat_display: ChatDisplay,
    pub log_level: LogLevel,
    /// Write the log to disk (spec 12, FR-12.2). Off: the log stays in memory only for the
    /// session; nothing is written to the log file. On by default.
    pub log_to_disk: bool,
    /// Wait for disk on every database save (`PRAGMA synchronous = NORMAL`, spec 12 FR-12.8).
    /// Off: `synchronous = OFF`, fewer writes; a power cut can lose the last few seconds of
    /// history and settings, but the database file cannot be corrupted (WAL). On by default.
    pub durable_saves: bool,
    /// In-game overlay drawn inside games (FR-1.46b).
    pub ingame_overlay: InGameOverlaySettings,
    pub positional: PositionalSettings,
    /// Identifiers of individually enabled game plugins (FR-1.42).
    pub enabled_plugins: Vec<String>,
    /// The one-time information line about Game plugins in helper processes was closed, or
    /// never applies (spec 19, FR-19.103). The app sets it to `false` when it carries over
    /// Game plugins that were turned on before phase D.
    pub game_plugins_notice_seen: bool,
    /// Send the default avatar to servers connected to for the first time (FR-1.47).
    pub send_default_avatar: bool,
    /// Start Mumcord when the user logs in (FR-1.48d, QA.17). The OS entry follows this value.
    pub autostart: bool,
    /// When started at login, go straight to the tray instead of showing the window.
    pub start_minimized: bool,
    /// "Allow remote control" (spec 23, FR-23.6): other programs of this user on this computer
    /// may send commands. Off by default; while off nothing listens.
    pub remote_control: bool,
    /// "Allow remote commands to open the microphone" (FR-23.8). Off by default; kept when the
    /// main switch is turned off and on again.
    pub remote_control_microphone: bool,
    /// Safety limit of a remote push-to-talk hold in seconds: 30, 60, 120, 300 or 600
    /// (FR-23.29). Other values count as 120.
    pub remote_talk_limit_secs: u32,
    /// "Show a notice when a remote command opens the microphone" (FR-23.37). On by default.
    pub remote_control_notice: bool,
    /// A fresh connect lands read-only (muted and deafened) until the user joins a channel.
    /// Off: it applies the last own mute/deafen choice right away (FR-1.14, QA.22).
    pub connect_muted: bool,
    /// Show link previews and video player cards in chat; Mumcord then fetches linked pages
    /// itself (FR-1.49, QA.34). Off: plain links only and no requests.
    pub link_previews: bool,
    /// Cached previews, thumbnails and images are deleted after this many days; `None` keeps
    /// them (QA.42).
    pub preview_cache_days: Option<u32>,
    /// Keep link previews on disk (spec 12, FR-12.10). Off: previews live in memory only for
    /// the session and are re-fetched after a restart. On by default.
    pub link_previews_on_disk: bool,
    /// Local chat history older than this many days is deleted; `None` keeps it (QA.42).
    pub history_max_age_days: Option<u32>,
    /// Share the track playing in the system's media player with others on the server
    /// (FR-1.58). Opt-in: nothing is read from the system while off.
    pub now_playing: bool,
    /// Share the game being played with others on the server (FR-1.59). Opt-in: no programs
    /// or Steam files are read while off.
    pub now_gaming: bool,
    /// Answer history sync requests of other Mumcord users with the stored channel messages
    /// (FR-1.60). On by default; private chats are never shared.
    pub history_sharing: bool,
    /// Show keyboard hints next to controls (FR-1.69). On by default.
    pub keyboard_hints: bool,
    /// Announce events to screen readers through live regions (FR-1.69). On by default.
    pub announcements: bool,
    /// Offer "skip to" links for keyboard users (FR-1.69). On by default.
    pub skip_links: bool,
    /// Offer the full-size version of own pictures to other Mumcord users (FR-1.74). On by
    /// default. Off: only the thumbnail is sent, no original is kept and none is served.
    pub offer_full_images: bool,
    /// Load the full-size version of pictures from other Mumcord users (FR-1.74). On by
    /// default. Off: only thumbnails are shown and originals are never requested.
    pub load_full_images: bool,
    /// Most servers connected at once, 1–15 (FR-2.1). Clamped on load.
    pub max_connected_servers: u8,
    /// Plugin update behaviour (spec 06 section 7.1).
    pub plugins_updates: PluginUpdates,
    /// "Turn off all plugins": no plugin runs until it is turned on again.
    pub plugins_all_off: bool,
    /// The plugin whose badge is shown next to names; `None` for none.
    pub plugins_badge_plugin: Option<String>,
    /// Optional mirror of the official plugin repository.
    pub plugins_mirror_url: Option<String>,
    /// Keep the offline copy of the plugin registry on disk (spec 12, FR-12.11). Off: the
    /// registry is always fetched fresh and no offline copy is written. On by default.
    pub plugin_registry_cache: bool,
    /// Developer mode: dev folders, local HTTP repositories.
    pub developer_mode: bool,
    /// Third-party Mumble plugins may be installed and run (spec 19, FR-19.1). Off by default:
    /// while it is off no helper process starts and no Mumble plugin is loaded.
    pub mumble_plugins_allowed: bool,
    /// Highest sequence number seen from the official repository (rollback protection).
    pub plugins_last_official_sequence: i64,
    /// When revocations were last checked, in milliseconds since the Unix epoch.
    pub plugins_revoked_checked_at: Option<i64>,
    /// Plugin id → optional permissions an update added that the user has not answered yet.
    /// They are never granted by the update itself; Plugins → Updates offers them.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub plugins_offered_permissions: BTreeMap<String, Vec<String>>,
    /// Id of the theme for the whole app: a built-in preset or one of `custom_themes`.
    pub app_theme_id: String,
    /// Imported and user-made themes; built-in presets are not stored (FR-2.15).
    pub custom_themes: Vec<Theme>,
    /// Blur and translucency; ignored when the OS asks for reduced transparency or motion.
    pub visual_effects: bool,
    pub hide_empty_channels: bool,
    pub talking_first: bool,
    pub show_weak_connection_icon: bool,
    /// Direct connections to other Mumcord users (FR-2.36); `Unset` asks on first use. Stays the
    /// answer to the consent question before the first direct connection (FR-4.5).
    pub allow_direct_connections: Consent,
    /// Global P2P mode (FR-4.1); a server entry may override it (FR-4.2).
    pub p2p_mode: P2pMode,
    /// Check for new versions (FR-2.56, FR-3.146); `Unset` asks, `No` is "Off": nothing is
    /// contacted.
    pub update_check: Consent,
    /// "Download automatically" instead of "Notify only" (FR-3.146); only used while
    /// `update_check` is `Yes`. A restart is always asked for.
    pub update_auto_download: bool,
    /// Hours between two update checks (FR-3.144). Clamped on load.
    pub update_interval_hours: u32,
    /// The update channel the user picked; `None` follows the installed version (a release
    /// candidate gets release candidates, a final version stays on stable) until they choose.
    pub update_channel: Option<UpdateChannel>,
    /// "Skip this version": this version is never offered again (FR-3.144).
    pub update_skipped: Option<String>,
    /// When the last update check ran, in milliseconds since the Unix epoch.
    pub last_update_check: Option<i64>,
    /// AppImage only: the user's answer to "Add Mumcord to the app menu" (FR-2.55). The menu
    /// entry is written only on `Yes`.
    pub appimage_menu_entry: Consent,
    /// The one-time notice about the removed window overlay was shown (FR-2.33).
    pub window_overlay_notice_shown: bool,
    /// A device choice saved from the old ALSA device list could not be matched to one of the
    /// sound server's devices and was reset to the system default (issue #183); the user has
    /// not been told yet.
    pub audio_device_notice: bool,
    /// Open the "What's new" window once after an update (issue #145). On by default.
    pub whats_new_auto: bool,
    /// The version whose "What's new" the user has seen; `None` before the first start that
    /// knew about it.
    pub whats_new_seen: Option<String>,
    /// The setup style chosen in the wizard (issue #159); `None` until the wizard stored one.
    pub setup_preset: Option<SetupPreset>,
    /// The user had Epic 1's window overlay enabled before it was removed (FR-2.33). Derived once
    /// from the old record on first load, then persisted.
    pub legacy_window_overlay_enabled: bool,
    /// "Private messages from" (issue #141).
    pub private_messages: PrivateMessageSettings,
    /// Channel messages of blocked users: collapsed or hidden (issue #140).
    pub blocked_messages: BlockedMessages,
    /// "Forget local mutes when Mumcord starts" (issue #872, FR-15.1): app start resets every
    /// stored local mute on all servers before the first connect. Off by default.
    pub forget_local_mutes_on_start: bool,
    /// Accept files offered by others (spec 07, default on).
    pub files_receive: bool,
    /// Largest file accepted from others.
    pub files_max_size: FilesMaxSize,
    /// Where received files are saved; `None` is the system Downloads folder, looked up when
    /// needed so a moved Downloads folder is followed.
    pub files_save_folder: Option<String>,
    pub screen_resolution: ScreenResolution,
    pub screen_fps: ScreenFps,
    pub screen_optimize: ScreenOptimize,
    pub screen_codec: ScreenCodec,
    pub screen_upload_limit: ScreenUploadLimit,
    /// Open the share start dialog before every share; off starts with the saved defaults.
    pub screen_ask_each_time: bool,
    /// Share the shared app's sound along with the picture.
    pub screen_sound: bool,
    /// Allow hardware encoders; off forces the software encoder.
    pub screen_use_gpu: bool,
    /// Plugin platform 1.1 settings (spec 09).
    pub plugins: PluginSettings,
    /// Stable id of the last used camera; `None` uses the system default (FR-8.27).
    pub camera_device_id: Option<String>,
    pub camera_send_quality: CameraSendQuality,
    /// Mirror the own self-view (FR-8.11).
    pub camera_mirror_self: bool,
    pub camera_default_background: CameraBackground,
    /// Blur strength 0–100 (Light … Strong). Clamped on load.
    pub camera_blur_strength: u8,
    pub camera_effect_quality: CameraEffectQuality,
    /// Turn the camera off when the screen locks (FR-8.75).
    pub camera_off_on_lock: bool,
    pub camera_show: CameraShow,
    /// Data saver: up to 15 fps for everyone (FR-8.75).
    pub camera_data_saver: bool,
    pub camera_reduce_motion: CameraReduceMotion,
    pub camera_strip_position: CameraStripPosition,
    /// Global hotkey that opens the preview or turns the camera off (FR-8.20); unset by default.
    pub camera_hotkey: Option<String>,
    /// Settings of the phone apps (Epic 5). The desktop app keeps them untouched.
    pub mobile: MobileSettings,
    /// One mixed file or one file per person (FR-26.13, FR-26.14).
    pub recording_mode: RecordingMode,
    /// File format of call recordings (FR-26.17, FR-26.18).
    pub recording_format: RecordingFormat,
    /// Folder for call recordings; `None` is the default folder (FR-26.19).
    pub recording_folder: Option<String>,
    /// The record button and menu entry open the start dialog first (FR-26.32).
    pub recording_ask_before_start: bool,
    /// The one-time consent notice was confirmed with "I understand" (FR-26.33).
    pub recording_notice_confirmed: bool,
    /// Skin tone applied to emoji that support one: 0 none, 1 … 5 the Fitzpatrick tones
    /// (spec 27 FR-27.11). Never sent anywhere.
    pub emoji_skin_tone: u8,
    /// "Install and update reports" of "Help improve Mumcord" (issue #908). Off by default:
    /// nothing is sent unless the user turns it on.
    pub telemetry_install: bool,
    /// "Usage measurements" of "Help improve Mumcord" (issue #908): one report per ended
    /// connection. Off by default.
    pub telemetry_metrics: bool,
    /// The setup step or the one-time prompt answered "Help improve Mumcord" (issue #908).
    /// Profiles from before the question load with `false` and get the prompt once.
    pub telemetry_asked: bool,
    /// The numeric version that ran last, for telling an update from a fresh install.
    pub last_run_version: Option<String>,
    /// The install or update not reported yet; sent once while "Install and update reports" is
    /// on, then cleared. A newer event replaces an older one.
    pub telemetry_install_pending: Option<TelemetryInstallEvent>,
}

/// An install or update for the install report (issue #908).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelemetryInstallEvent {
    pub kind: TelemetryInstallKind,
    /// The version updated from; only for an update.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TelemetryInstallKind {
    Install,
    Update,
}

/// What a call recording writes (spec 26).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingMode {
    /// Everyone in one file (FR-26.13).
    #[default]
    Mixed,
    /// One file per person, all of the same length (FR-26.14).
    PerPerson,
}

/// File format of call recordings (spec 26).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingFormat {
    /// Ogg Opus, 64 kbit/s: small (FR-26.17).
    #[default]
    Opus,
    /// 16-bit PCM: lossless and large (FR-26.18).
    Wav,
}

/// Where voice plays on a phone when nothing else (a headset) is connected (FR-5.100).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefaultOutput {
    /// Not chosen yet: the app asks once and stores the answer.
    #[default]
    Ask,
    Speaker,
    Earpiece,
}

/// Settings only the phone apps use (Epic 5, spec section 7). They are stored with the other
/// settings so one record holds everything; the engine attaches no behaviour to them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MobileSettings {
    /// The user picked [`Settings::talk_mode`] on the first-start choice screen (FR-5.20).
    /// While false the phone app treats the talk mode as not chosen and preselects nothing.
    pub talk_mode_chosen: bool,
    pub default_output: DefaultOutput,
    /// On mobile data, streams start by themselves instead of showing a tap-to-watch tile
    /// (FR-5.41).
    pub mobile_data_autoplay_streams: bool,
    /// On mobile data, images and GIFs are loaded (FR-5.41).
    pub mobile_data_load_media: bool,
    /// On mobile data, voice uses a reduced quality (FR-5.41).
    pub mobile_data_reduced_voice: bool,
    /// Disconnect after 30 minutes alone in a channel (FR-5.42).
    pub idle_disconnect: bool,
    /// Notifications show the sender without the message text (FR-5.55).
    pub notify_sender_only: bool,
    /// Android: look for a newer version once a day (FR-5.101).
    pub update_check: bool,
}

impl Default for MobileSettings {
    fn default() -> Self {
        Self {
            talk_mode_chosen: false,
            default_output: DefaultOutput::default(),
            mobile_data_autoplay_streams: false,
            mobile_data_load_media: true,
            mobile_data_reduced_voice: false,
            idle_disconnect: false,
            notify_sender_only: false,
            update_check: true,
        }
    }
}

/// Default and bounds of the camera blur strength.
pub const DEFAULT_CAMERA_BLUR_STRENGTH: u8 = 50;
pub const MAX_CAMERA_BLUR_STRENGTH: u8 = 100;

/// Send quality of the own camera (FR-8.45).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraSendQuality {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "720p15")]
    P720F15,
    #[serde(rename = "360p30")]
    P360F30,
}

/// Background behind the person (FR-8.11). Stored as `none`, `blur`, `builtin:{id}` or `own:{id}`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CameraBackground {
    None,
    #[default]
    Blur,
    Builtin(String),
    Own(String),
}

impl CameraBackground {
    fn as_stored(&self) -> String {
        match self {
            Self::None => "none".to_owned(),
            Self::Blur => "blur".to_owned(),
            Self::Builtin(id) => format!("builtin:{id}"),
            Self::Own(id) => format!("own:{id}"),
        }
    }

    fn from_stored(value: &str) -> Option<Self> {
        match value {
            "none" => Some(Self::None),
            "blur" => Some(Self::Blur),
            _ => match value.split_once(':')? {
                ("builtin", id) if !id.is_empty() => Some(Self::Builtin(id.to_owned())),
                ("own", id) if !id.is_empty() => Some(Self::Own(id.to_owned())),
                _ => None,
            },
        }
    }
}

impl Serialize for CameraBackground {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.as_stored())
    }
}

impl<'de> Deserialize<'de> for CameraBackground {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        // An unknown value (for example from a newer version) must not break loading the
        // settings file, so it falls back to the default.
        Ok(Self::from_stored(&value).unwrap_or_default())
    }
}

/// Quality level of the background effects (FR-8.35).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraEffectQuality {
    #[default]
    Auto,
    Best,
    Light,
}

/// When other people's cameras are shown (FR-8.75).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraShow {
    #[default]
    Always,
    OnOpen,
    Never,
}

/// "Reduce motion" for the speaking frame; `System` follows the operating system.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraReduceMotion {
    #[default]
    System,
    On,
    Off,
}

/// Where the camera strip sits while something is shared (FR-8.72).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraStripPosition {
    #[default]
    Beside,
    Above,
    Hidden,
}

/// Default hours between two update checks (FR-3.144).
pub const DEFAULT_UPDATE_INTERVAL_HOURS: u32 = 12;
/// Bounds of the update check interval: hourly up to weekly.
pub const MIN_UPDATE_INTERVAL_HOURS: u32 = 1;
pub const MAX_UPDATE_INTERVAL_HOURS: u32 = 168;

/// Default own bitrate cap in kbit/s: today's speech cap (FR-2.64).
pub const DEFAULT_BITRATE_KBPS: u32 = 96;

impl Default for Settings {
    fn default() -> Self {
        Self {
            wizard_completed: false,
            theme: ThemePreference::default(),
            language: None,
            talk_mode: TalkMode::default(),
            voice_activation: VoiceActivation::default(),
            voice_threshold_dbfs: DEFAULT_VOICE_THRESHOLD_DBFS,
            ptt_key: None,
            allow_mouse_buttons: false,
            ptt_compatibility_mode: false,
            whisper_targets: Vec::new(),
            global_hotkeys: true,
            hotkeys: Vec::new(),
            input_device: None,
            output_device: None,
            noise_suppression: true,
            noise_suppression_backend: NoiseBackend::default(),
            echo_cancellation: true,
            system_echo_reference: false,
            auto_gain: true,
            input_gain_percent: 100,
            output_volume_percent: 100,
            music_quality: false,
            low_latency: false,
            half_duplex: false,
            bitrate_kbps: Some(DEFAULT_BITRATE_KBPS),
            video_ducking: true,
            video_ducking_percent: DEFAULT_VIDEO_DUCKING_PERCENT,
            listen_ducking_percent: DEFAULT_LISTEN_DUCKING_PERCENT,
            other_apps_ducking: false,
            other_apps_ducking_percent: DEFAULT_VIDEO_DUCKING_PERCENT,
            other_apps_ducking_self: false,
            other_apps_ducking_exclusions: Vec::new(),
            sounds: SoundSettings::default(),
            read_aloud: ReadAloudSettings::default(),
            events: EventSettings::default(),
            keep_activity_history: false,
            do_not_disturb: false,
            follow_system_dnd: true,
            close_behaviour: CloseBehaviour::default(),
            chat_display: ChatDisplay::default(),
            log_level: LogLevel::default(),
            log_to_disk: true,
            durable_saves: true,
            ingame_overlay: InGameOverlaySettings::default(),
            positional: PositionalSettings::default(),
            enabled_plugins: Vec::new(),
            game_plugins_notice_seen: true,
            send_default_avatar: true,
            autostart: false,
            start_minimized: true,
            remote_control: false,
            remote_control_microphone: false,
            remote_talk_limit_secs: 120,
            remote_control_notice: true,
            connect_muted: true,
            link_previews: true,
            preview_cache_days: Some(DEFAULT_PREVIEW_CACHE_DAYS),
            link_previews_on_disk: true,
            history_max_age_days: None,
            now_playing: false,
            now_gaming: false,
            history_sharing: true,
            keyboard_hints: true,
            announcements: true,
            skip_links: true,
            offer_full_images: true,
            load_full_images: true,
            max_connected_servers: DEFAULT_MAX_CONNECTED_SERVERS,
            plugins_updates: PluginUpdates::default(),
            plugins_all_off: false,
            plugins_badge_plugin: None,
            plugins_mirror_url: None,
            plugin_registry_cache: true,
            developer_mode: false,
            mumble_plugins_allowed: false,
            plugins_last_official_sequence: 0,
            plugins_revoked_checked_at: None,
            plugins_offered_permissions: BTreeMap::new(),
            app_theme_id: DEFAULT_APP_THEME_ID.to_owned(),
            custom_themes: Vec::new(),
            visual_effects: true,
            hide_empty_channels: false,
            talking_first: false,
            show_weak_connection_icon: true,
            allow_direct_connections: Consent::Unset,
            p2p_mode: P2pMode::default(),
            update_check: Consent::Unset,
            update_auto_download: false,
            update_interval_hours: DEFAULT_UPDATE_INTERVAL_HOURS,
            update_channel: None,
            update_skipped: None,
            last_update_check: None,
            appimage_menu_entry: Consent::Unset,
            window_overlay_notice_shown: false,
            audio_device_notice: false,
            whats_new_auto: true,
            whats_new_seen: None,
            setup_preset: None,
            legacy_window_overlay_enabled: false,
            private_messages: PrivateMessageSettings::default(),
            blocked_messages: BlockedMessages::default(),
            forget_local_mutes_on_start: false,
            files_receive: true,
            files_max_size: FilesMaxSize::default(),
            files_save_folder: None,
            screen_resolution: ScreenResolution::default(),
            screen_fps: ScreenFps::default(),
            screen_optimize: ScreenOptimize::default(),
            screen_codec: ScreenCodec::default(),
            screen_upload_limit: ScreenUploadLimit::default(),
            screen_ask_each_time: true,
            screen_sound: true,
            screen_use_gpu: true,
            plugins: PluginSettings::default(),
            camera_device_id: None,
            camera_send_quality: CameraSendQuality::default(),
            camera_mirror_self: true,
            camera_default_background: CameraBackground::default(),
            camera_blur_strength: DEFAULT_CAMERA_BLUR_STRENGTH,
            camera_effect_quality: CameraEffectQuality::default(),
            camera_off_on_lock: true,
            camera_show: CameraShow::default(),
            camera_data_saver: false,
            camera_reduce_motion: CameraReduceMotion::default(),
            camera_strip_position: CameraStripPosition::default(),
            camera_hotkey: None,
            mobile: MobileSettings::default(),
            recording_mode: RecordingMode::default(),
            recording_format: RecordingFormat::default(),
            recording_folder: None,
            recording_ask_before_start: true,
            recording_notice_confirmed: false,
            emoji_skin_tone: 0,
            telemetry_install: false,
            telemetry_metrics: false,
            telemetry_asked: false,
            last_run_version: None,
            telemetry_install_pending: None,
        }
    }
}

/// Side panel width limits in rem (FR-9.39).
pub const MIN_SIDE_PANEL_WIDTH_REM: f32 = 18.0;
pub const MAX_SIDE_PANEL_WIDTH_REM: f32 = 32.0;

/// Settings of the plugin platform (spec 09).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginSettings {
    /// Plugins may send and receive data through the relay. On by default.
    pub relay_data_enabled: bool,
    /// Block plugins rated high risk from being installed. Off by default.
    pub block_high_risk: bool,
    /// Plugin sound volume in percent, 0–100.
    pub sound_volume: u8,
    pub sound_muted: bool,
    /// Last side panel width per plugin id, in rem. Clamped on load.
    pub side_panel_width: BTreeMap<String, f32>,
}

impl Default for PluginSettings {
    fn default() -> Self {
        Self {
            relay_data_enabled: true,
            block_high_risk: false,
            sound_volume: 70,
            sound_muted: false,
            side_panel_width: BTreeMap::new(),
        }
    }
}

impl PluginSettings {
    fn clamp(&mut self) {
        self.sound_volume = self.sound_volume.min(100);
        for width in self.side_panel_width.values_mut() {
            *width = if width.is_finite() {
                width.clamp(MIN_SIDE_PANEL_WIDTH_REM, MAX_SIDE_PANEL_WIDTH_REM)
            } else {
                MIN_SIDE_PANEL_WIDTH_REM
            };
        }
    }
}

/// The user's last own mute/deafen choice while joined for voice (QA.7). `mute` is the mute
/// choice underneath a deafen, so undeafening after a restore brings it back.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OwnVoice {
    pub mute: bool,
    pub deaf: bool,
}

fn has_key(json: &str, key: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(json).is_ok_and(|v| v.get(key).is_some())
}

/// Whether an Epic 1 record (still carrying the removed `overlay` key) had the window overlay on.
/// A record already saved in the Epic 2 format carries the flag itself, so it is not re-derived.
fn legacy_window_overlay_enabled(json: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return false;
    };
    value.get("legacy_window_overlay_enabled").is_none()
        && value
            .pointer("/overlay/enabled")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
}

impl Store {
    /// The saved settings, or defaults if none were saved yet.
    pub fn settings(&self) -> Result<Settings> {
        let json: Option<String> = self
            .conn
            .query_row("SELECT data FROM settings WHERE id = 1", [], |row| {
                row.get(0)
            })
            .optional()?;
        match json {
            Some(json) => {
                let mut settings: Settings = settings_compat::decode(&json)?;
                settings.legacy_window_overlay_enabled |= legacy_window_overlay_enabled(&json);
                if !has_key(&json, "p2p_mode") {
                    // FR-4.6: whoever refused direct connections before the relay existed keeps
                    // their IP address hidden. Everyone else keeps "direct first", the default
                    // when they installed; only new installs start with "relay first" (#590).
                    settings.p2p_mode = if settings.allow_direct_connections == Consent::No {
                        P2pMode::RelayOnly
                    } else {
                        P2pMode::DirectRelay
                    };
                }
                if !has_key(&json, "events")
                    && let Ok(old) = serde_json::from_str::<serde_json::Value>(&json)
                {
                    // #1115: sounds and notifications became one list of events.
                    settings.events = EventSettings::migrate(&old);
                }
                if !has_key(&json, "sounds") {
                    // A profile from before the sound settings kept the old default sounds;
                    // only new profiles start with the Lo-fi pack (#1113).
                    settings.sounds = SoundSettings {
                        theme: SoundTheme::Classic,
                        pack: None,
                        ..SoundSettings::default()
                    };
                }
                settings.events.normalize();
                settings.sounds.normalize();
                if settings.music_quality && !has_key(&json, "bitrate_kbps") {
                    // Music quality used to lift the cap; keep those users at "Max".
                    settings.bitrate_kbps = None;
                }
                settings.max_connected_servers = settings
                    .max_connected_servers
                    .clamp(MIN_MAX_CONNECTED_SERVERS, MAX_MAX_CONNECTED_SERVERS);
                settings.video_ducking_percent = settings
                    .video_ducking_percent
                    .clamp(MIN_VIDEO_DUCKING_PERCENT, MAX_VIDEO_DUCKING_PERCENT);
                settings.listen_ducking_percent = settings
                    .listen_ducking_percent
                    .clamp(MIN_VIDEO_DUCKING_PERCENT, MAX_VIDEO_DUCKING_PERCENT);
                settings.other_apps_ducking_percent = settings
                    .other_apps_ducking_percent
                    .clamp(MIN_VIDEO_DUCKING_PERCENT, MAX_VIDEO_DUCKING_PERCENT);
                settings.other_apps_ducking_exclusions = normalize_app_exclusions(std::mem::take(
                    &mut settings.other_apps_ducking_exclusions,
                ));
                settings.update_interval_hours = settings
                    .update_interval_hours
                    .clamp(MIN_UPDATE_INTERVAL_HOURS, MAX_UPDATE_INTERVAL_HOURS);
                settings.input_gain_percent = settings.input_gain_percent.min(200);
                settings.plugins.clamp();
                settings.read_aloud.clamp();
                settings.camera_blur_strength =
                    settings.camera_blur_strength.min(MAX_CAMERA_BLUR_STRENGTH);
                settings.output_volume_percent = settings.output_volume_percent.min(100);
                Ok(settings)
            }
            None => Ok(Settings::default()),
        }
    }

    /// Saves the settings. Keys and values from a newer Mumcord that this app could not use
    /// are kept as they were (issue #521).
    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let stored: Option<String> = tx
            .query_row("SELECT data FROM settings WHERE id = 1", [], |row| {
                row.get(0)
            })
            .optional()?;
        tx.execute(
            "INSERT INTO settings (id, data) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET data = excluded.data",
            params![settings_compat::encode(settings, stored.as_deref())?],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The remembered own mute/deafen choice; neither muted nor deafened if none was saved yet.
    pub fn own_voice(&self) -> Result<OwnVoice> {
        Ok(self
            .conn
            .query_row("SELECT mute, deaf FROM own_voice WHERE id = 1", [], |row| {
                Ok(OwnVoice {
                    mute: row.get(0)?,
                    deaf: row.get(1)?,
                })
            })
            .optional()?
            .unwrap_or_default())
    }

    pub fn save_own_voice(&self, voice: OwnVoice) -> Result<()> {
        self.conn.execute(
            "INSERT INTO own_voice (id, mute, deaf) VALUES (1, ?1, ?2)
             ON CONFLICT (id) DO UPDATE SET mute = excluded.mute, deaf = excluded.deaf",
            params![voice.mute, voice.deaf],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_store;

    #[test]
    fn viewer_orientation_defaults_to_facing_up_and_is_kept() {
        let old: PositionalSettings =
            serde_json::from_str(r#"{"enabled":true,"min_distance":2.0,"max_distance":20.0}"#)
                .expect("settings without the field");
        assert_eq!(old.viewer_orientation, ViewerOrientation::FacingUp);
        assert!(old.enabled);

        let (_dir, store) = temp_store();
        let mut changed = store.settings().expect("defaults");
        changed.positional.viewer_orientation = ViewerOrientation::NorthUp;
        store.save_settings(&changed).expect("save");
        assert_eq!(
            store
                .settings()
                .expect("load")
                .positional
                .viewer_orientation,
            ViewerOrientation::NorthUp
        );
    }

    #[test]
    fn hotkeys_round_trip() {
        let (_dir, store) = temp_store();
        let mut changed = store.settings().expect("defaults");
        changed.global_hotkeys = false;
        changed.hotkeys = vec![
            Hotkey {
                key: "Ctrl+Shift+F7".into(),
                action: HotkeyAction::ToggleMute,
            },
            Hotkey {
                key: "Alt+F8".into(),
                action: HotkeyAction::SwitchChannel {
                    server_id: 3,
                    path: vec!["Night Owls".into(), "Lobby".into()],
                },
            },
        ];
        store.save_settings(&changed).expect("save");
        let loaded = store.settings().expect("load");
        assert_eq!(loaded.hotkeys, changed.hotkeys);
        assert!(!loaded.global_hotkeys);
    }

    #[test]
    fn defaults_then_round_trip() {
        let (_dir, store) = temp_store();
        let defaults = store.settings().expect("load");
        assert_eq!(defaults, Settings::default());
        assert!(defaults.noise_suppression && defaults.echo_cancellation && defaults.auto_gain);
        assert!(!defaults.system_echo_reference);
        assert_eq!(defaults.noise_suppression_backend, NoiseBackend::Standard);
        assert_eq!(defaults.talk_mode, TalkMode::VoiceActivation);
        assert_eq!(defaults.voice_activation, VoiceActivation::Automatic);
        assert_eq!(defaults.voice_threshold_dbfs, -40);

        let mut changed = defaults;
        changed.theme = ThemePreference::Light;
        changed.talk_mode = TalkMode::PushToTalk;
        changed.ptt_key = Some("F13".into());
        changed.voice_activation = VoiceActivation::Manual;
        changed.voice_threshold_dbfs = -25;
        changed.events.channel_joins.with = crate::NotifyWith::Notification;
        changed.events.voice_join.with = crate::NotifyWith::Off;
        changed.events.hang_up.system = true;
        changed.sounds.volume_percent = 40;
        changed.max_connected_servers = 9;
        changed.app_theme_id = "custom-1".into();
        changed.custom_themes = vec![Theme {
            id: "custom-1".into(),
            name: "Mine".into(),
            colors: BTreeMap::new(),
            colors_dark: BTreeMap::from([("accent".to_owned(), "#112233".to_owned())]),
            colors_light: BTreeMap::from([("accent".to_owned(), "#445566".to_owned())]),
            light_generated: true,
            dark_generated: false,
        }];
        changed.visual_effects = false;
        changed.hide_empty_channels = true;
        changed.talking_first = true;
        changed.show_weak_connection_icon = false;
        changed.allow_direct_connections = Consent::No;
        changed.update_check = Consent::Yes;
        changed.last_update_check = Some(1_700_000_000_000);
        changed.appimage_menu_entry = Consent::Yes;
        changed.window_overlay_notice_shown = true;
        changed.audio_device_notice = true;
        changed.whats_new_auto = false;
        changed.whats_new_seen = Some("0.4.4".into());
        changed.telemetry_install = true;
        changed.telemetry_metrics = true;
        changed.telemetry_asked = true;
        changed.last_run_version = Some("0.14.0".into());
        changed.telemetry_install_pending = Some(TelemetryInstallEvent {
            kind: TelemetryInstallKind::Update,
            from_version: Some("0.13.0".into()),
        });
        changed.setup_preset = Some(SetupPreset::MaximumPrivacy);
        changed.enabled_plugins = vec!["gtav".into()];
        changed.wizard_completed = true;
        changed.log_level = LogLevel::Debug;
        changed.ptt_compatibility_mode = true;
        changed.noise_suppression_backend = NoiseBackend::Advanced;
        changed.connect_muted = false;
        store.save_settings(&changed).expect("save");
        store.save_settings(&changed).expect("save twice");
        assert_eq!(store.settings().expect("reload"), changed);
    }

    #[test]
    fn data_donation_is_off_and_unasked_for_new_and_old_profiles() {
        // Issue #908: nothing is sent unless switched on; old profiles get the prompt once.
        for settings in [
            Settings::default(),
            load_raw(r#"{"wizard_completed":true,"whats_new_seen":"0.13.0"}"#),
        ] {
            assert!(!settings.telemetry_install);
            assert!(!settings.telemetry_metrics);
            assert!(!settings.telemetry_asked);
            assert_eq!(settings.last_run_version, None);
            assert_eq!(settings.telemetry_install_pending, None);
        }
    }

    #[test]
    fn forget_local_mutes_on_start_defaults_off_and_round_trips() {
        // FR-15.1: off by default, also for a record written before the key existed.
        let (_dir, store) = temp_store();
        assert!(!store.settings().expect("load").forget_local_mutes_on_start);
        assert!(!Settings::default().forget_local_mutes_on_start);
        let old = load_raw(r#"{"wizard_completed":true,"talk_mode":"push_to_talk"}"#);
        assert!(old.wizard_completed);
        assert!(!old.forget_local_mutes_on_start);

        let changed = Settings {
            forget_local_mutes_on_start: true,
            ..Settings::default()
        };
        store.save_settings(&changed).expect("save");
        assert_eq!(store.settings().expect("load"), changed);
    }

    #[test]
    fn own_voice_defaults_then_survives_reopen_and_settings_saves() {
        let dir = tempfile::tempdir().expect("tempdir");
        {
            let store = Store::open(dir.path()).expect("open");
            assert_eq!(store.own_voice().expect("load"), OwnVoice::default());
            store
                .save_own_voice(OwnVoice {
                    mute: true,
                    deaf: false,
                })
                .expect("save");
            store
                .save_settings(&Settings::default())
                .expect("save settings");
        }
        let store = Store::open(dir.path()).expect("reopen");
        let muted = OwnVoice {
            mute: true,
            deaf: false,
        };
        assert_eq!(store.own_voice().expect("reload"), muted);
        let both = OwnVoice {
            mute: true,
            deaf: true,
        };
        store.save_own_voice(both).expect("overwrite");
        assert_eq!(store.own_voice().expect("reload"), both);
    }

    #[test]
    fn private_message_rule_with_server_override_round_trips() {
        let (_dir, store) = temp_store();
        let mut changed = store.settings().expect("defaults");
        assert_eq!(changed.private_messages.rule, PmRule::Everyone);
        assert!(changed.private_messages.allow_current_channel);
        changed.private_messages.rule = PmRule::FriendsOnly;
        changed
            .private_messages
            .server_rules
            .insert(7, PmRule::Nobody);
        store.save_settings(&changed).expect("save");
        let loaded = store.settings().expect("load").private_messages;
        assert_eq!(loaded.rule_for(7), PmRule::Nobody);
        assert_eq!(loaded.rule_for(8), PmRule::FriendsOnly);
    }

    #[test]
    fn whisper_targets_round_trip() {
        let (_dir, store) = temp_store();
        let mut changed = store.settings().expect("defaults");
        changed.whisper_targets = vec![
            WhisperTarget {
                id: "a".into(),
                name: "Raid Night + sub-channels".into(),
                receivers: WhisperReceivers::Channel {
                    path: vec!["Raid Night".into()],
                    children: true,
                    links: false,
                    group: Some("admin".into()),
                },
                hotkey: Some("F9".into()),
            },
            WhisperTarget {
                id: "b".into(),
                name: "Maya and Priya".into(),
                receivers: WhisperReceivers::People {
                    names: vec!["Maya".into(), "Priya".into()],
                },
                hotkey: None,
            },
        ];
        store.save_settings(&changed).expect("save");
        assert_eq!(
            store.settings().expect("load").whisper_targets,
            changed.whisper_targets
        );
    }

    #[test]
    fn ingame_overlay_options_round_trip_and_default_off() {
        let (_dir, store) = temp_store();
        assert_eq!(
            store.settings().expect("load").ingame_overlay.mode,
            InGameOverlayMode::Off
        );
        let mut settings = Settings::default();
        settings.ingame_overlay.mode = InGameOverlayMode::On;
        settings.ingame_overlay.games.push(GameOverlayEntry {
            key: GameKey::Steam(730),
            name: "Counter-Strike 2".into(),
            enabled: Some(false),
            corner: OverlayCorner::BottomRight,
            opacity_percent: 40,
            ..GameOverlayEntry::default()
        });
        settings.ingame_overlay.games.push(GameOverlayEntry {
            key: GameKey::Exe("Game.exe".into()),
            ..GameOverlayEntry::default()
        });
        store.save_settings(&settings).expect("save");
        let loaded = store.settings().expect("load").ingame_overlay;
        assert_eq!(loaded, settings.ingame_overlay);
        assert!(loaded.entry(&GameKey::Exe("game.EXE".into())).is_some());
        assert!(loaded.entry(&GameKey::Steam(731)).is_none());
    }

    #[test]
    fn epic_1_record_with_window_overlay_loads_with_epic_2_defaults() {
        let (_dir, store) = temp_store();
        // Written by Epic 1: still has the removed window-overlay options.
        store
            .conn
            .execute(
                "INSERT INTO settings (id, data) VALUES (1, ?1)",
                params![
                    r#"{"wizard_completed":true,"autostart":true,"overlay":{"enabled":true,"opacity":0.5,"corner":"top_left"}}"#
                ],
            )
            .expect("insert");
        let loaded = store.settings().expect("load");
        assert!(loaded.wizard_completed && loaded.autostart);
        assert_eq!(loaded.max_connected_servers, 5);
        assert_eq!(loaded.app_theme_id, DEFAULT_APP_THEME_ID);
        assert!(loaded.custom_themes.is_empty());
        assert!(loaded.visual_effects && loaded.show_weak_connection_icon);
        assert!(!loaded.hide_empty_channels && !loaded.talking_first);
        assert_eq!(loaded.allow_direct_connections, Consent::Unset);
        assert_eq!(loaded.update_check, Consent::Unset);
        assert_eq!(loaded.appimage_menu_entry, Consent::Unset);
        assert_eq!(loaded.last_update_check, None);
        assert!(!loaded.update_auto_download);
        assert_eq!(loaded.update_interval_hours, DEFAULT_UPDATE_INTERVAL_HOURS);
        assert_eq!(loaded.update_channel, None);
        assert_eq!(loaded.update_skipped, None);
        assert!(!loaded.window_overlay_notice_shown);
        assert!(loaded.whats_new_auto);
        assert_eq!(loaded.whats_new_seen, None);
        assert_eq!(loaded.setup_preset, None);
        assert!(loaded.legacy_window_overlay_enabled);
    }

    #[test]
    fn p2p_mode_defaults_to_relay_first_and_round_trips() {
        // A new install has no saved settings yet (#590).
        let (_dir, store) = temp_store();
        assert_eq!(
            store.settings().expect("load").p2p_mode,
            P2pMode::RelayFirst
        );
        for mode in [
            P2pMode::DirectRelay,
            P2pMode::RelayFirst,
            P2pMode::DirectOnly,
            P2pMode::RelayOnly,
            P2pMode::Off,
        ] {
            let settings = Settings {
                p2p_mode: mode,
                ..Settings::default()
            };
            store.save_settings(&settings).expect("save");
            assert_eq!(store.settings().expect("load").p2p_mode, mode);
            // The database column of the per-server override uses the same names.
            assert_eq!(
                serde_json::to_string(&mode).expect("serialise"),
                format!("\"{}\"", mode.as_str())
            );
        }
        assert_eq!(
            serde_json::to_string(&P2pMode::RelayFirst).expect("serialise"),
            r#""relay_first""#
        );
    }

    #[test]
    fn continuous_talk_mode_round_trips() {
        let (_dir, store) = temp_store();
        let changed = Settings {
            talk_mode: TalkMode::Continuous,
            ..Settings::default()
        };
        store.save_settings(&changed).expect("save");
        assert_eq!(store.settings().expect("load"), changed);
        assert_eq!(
            load_raw(r#"{"talk_mode":"continuous"}"#).talk_mode,
            TalkMode::Continuous
        );
    }

    fn load_raw(json: &str) -> Settings {
        let (_dir, store) = temp_store();
        store
            .conn
            .execute(
                "INSERT INTO settings (id, data) VALUES (1, ?1)",
                params![json],
            )
            .expect("insert");
        store.settings().expect("load")
    }

    #[test]
    fn mobile_settings_default_for_old_profiles_and_round_trip() {
        // Spec 05 section 7: the defaults, also for a profile written before they existed.
        let expected = MobileSettings {
            talk_mode_chosen: false,
            default_output: DefaultOutput::Ask,
            mobile_data_autoplay_streams: false,
            mobile_data_load_media: true,
            mobile_data_reduced_voice: false,
            idle_disconnect: false,
            notify_sender_only: false,
            update_check: true,
        };
        assert_eq!(Settings::default().mobile, expected);
        let old = load_raw(r#"{"talk_mode":"push_to_talk","update_check":"yes"}"#);
        assert_eq!(old.mobile, expected);
        // A desktop profile keeps its talk mode and its own update setting.
        assert_eq!(old.talk_mode, TalkMode::PushToTalk);
        assert_eq!(old.update_check, Consent::Yes);

        let partial = load_raw(r#"{"mobile":{"default_output":"earpiece"}}"#);
        assert_eq!(partial.mobile.default_output, DefaultOutput::Earpiece);
        assert!(partial.mobile.mobile_data_load_media);

        let changed = Settings {
            mobile: MobileSettings {
                talk_mode_chosen: true,
                default_output: DefaultOutput::Speaker,
                mobile_data_autoplay_streams: true,
                mobile_data_load_media: false,
                mobile_data_reduced_voice: true,
                idle_disconnect: true,
                notify_sender_only: true,
                update_check: false,
            },
            ..Settings::default()
        };
        let (_dir, store) = temp_store();
        store.save_settings(&changed).expect("save");
        assert_eq!(store.settings().expect("load").mobile, changed.mobile);
    }

    #[test]
    fn disk_settings_default_on_and_round_trip() {
        // FR-12.13: all four default to on, so old profiles behave as today.
        let defaults = Settings::default();
        assert!(defaults.log_to_disk);
        assert!(defaults.durable_saves);
        assert!(defaults.link_previews_on_disk);
        assert!(defaults.plugin_registry_cache);

        let loaded = load_raw(r#"{"log_level":"info"}"#);
        assert!(loaded.log_to_disk);
        assert!(loaded.durable_saves);
        assert!(loaded.link_previews_on_disk);
        assert!(loaded.plugin_registry_cache);

        let mut changed = loaded;
        changed.log_to_disk = false;
        changed.durable_saves = false;
        changed.link_previews_on_disk = false;
        changed.plugin_registry_cache = false;
        let (_dir, store) = temp_store();
        store.save_settings(&changed).expect("save");
        let reloaded = store.settings().expect("load");
        assert!(!reloaded.log_to_disk);
        assert!(!reloaded.durable_saves);
        assert!(!reloaded.link_previews_on_disk);
        assert!(!reloaded.plugin_registry_cache);
    }

    #[test]
    fn refused_direct_connections_open_as_relay_only() {
        // AC-4.24
        let loaded = load_raw(r#"{"allow_direct_connections":"no"}"#);
        assert_eq!(loaded.p2p_mode, P2pMode::RelayOnly);
        assert_eq!(loaded.allow_direct_connections, Consent::No);
    }

    #[test]
    fn allowed_or_unasked_direct_connections_open_as_direct_relay() {
        let yes = load_raw(r#"{"allow_direct_connections":"yes"}"#);
        assert_eq!(yes.p2p_mode, P2pMode::DirectRelay);
        let unset = load_raw(r#"{"allow_direct_connections":"unset"}"#);
        assert_eq!(unset.p2p_mode, P2pMode::DirectRelay);
        assert_eq!(unset.allow_direct_connections, Consent::Unset);
        assert_eq!(load_raw("{}").p2p_mode, P2pMode::DirectRelay);
    }

    #[test]
    fn new_installs_start_with_relay_first() {
        // #590
        assert_eq!(Settings::default().p2p_mode, P2pMode::RelayFirst);
    }

    #[test]
    fn explicit_p2p_mode_is_not_migrated() {
        let loaded = load_raw(r#"{"allow_direct_connections":"no","p2p_mode":"direct_only"}"#);
        assert_eq!(loaded.p2p_mode, P2pMode::DirectOnly);
        let loaded = load_raw(r#"{"allow_direct_connections":"no","p2p_mode":"direct_relay"}"#);
        assert_eq!(loaded.p2p_mode, P2pMode::DirectRelay);
    }

    #[test]
    fn legacy_window_overlay_flag_follows_epic_1_record_and_round_trips() {
        for (json, expected) in [
            (r#"{"overlay":{"enabled":true}}"#, true),
            (r#"{"overlay":{"enabled":false}}"#, false),
            (r#"{"autostart":true}"#, false),
        ] {
            let (_dir, store) = temp_store();
            store
                .conn
                .execute(
                    "INSERT INTO settings (id, data) VALUES (1, ?1)",
                    params![json],
                )
                .expect("insert");
            let loaded = store.settings().expect("load");
            assert_eq!(loaded.legacy_window_overlay_enabled, expected);
            store.save_settings(&loaded).expect("save");
            assert_eq!(
                store
                    .settings()
                    .expect("reload")
                    .legacy_window_overlay_enabled,
                expected
            );
        }
    }

    #[test]
    fn mumble_plugins_are_off_until_allowed() {
        let (_dir, store) = temp_store();
        let mut settings = store.settings().expect("load");
        assert!(!settings.mumble_plugins_allowed);
        settings.mumble_plugins_allowed = true;
        store.save_settings(&settings).expect("save");
        assert!(store.settings().expect("load").mumble_plugins_allowed);
    }

    #[test]
    fn plugin_settings_default_and_round_trip() {
        let (_dir, store) = temp_store();
        let loaded = store.settings().expect("load");
        assert_eq!(loaded.plugins_updates, PluginUpdates::Auto);
        assert!(!loaded.plugins_all_off && !loaded.developer_mode);
        assert_eq!(loaded.plugins_badge_plugin, None);
        let mut changed = loaded;
        changed.plugins_updates = PluginUpdates::Notify;
        changed.plugins_all_off = true;
        changed.plugins_badge_plugin = Some("echolings".into());
        changed.plugins_last_official_sequence = 7;
        store.save_settings(&changed).expect("save");
        assert_eq!(store.settings().expect("load"), changed);
    }

    #[test]
    fn update_interval_is_clamped_on_load() {
        let (_dir, store) = temp_store();
        for (stored, expected) in [(0, 1), (12, 12), (10_000, 168)] {
            store
                .conn
                .execute(
                    "INSERT INTO settings (id, data) VALUES (1, ?1)
                     ON CONFLICT (id) DO UPDATE SET data = excluded.data",
                    params![format!(r#"{{"update_interval_hours":{stored}}}"#)],
                )
                .expect("write");
            assert_eq!(
                store.settings().expect("load").update_interval_hours,
                expected
            );
        }
    }

    #[test]
    fn plugin_settings_have_defaults_and_are_clamped_on_load() {
        let (_dir, store) = temp_store();
        let defaults = store.settings().expect("load").plugins;
        assert!(defaults.relay_data_enabled);
        assert!(!defaults.block_high_risk);
        assert_eq!(defaults.sound_volume, 70);
        assert!(!defaults.sound_muted);
        assert!(defaults.side_panel_width.is_empty());
        store
            .conn
            .execute(
                "INSERT INTO settings (id, data) VALUES (1, ?1)
                 ON CONFLICT (id) DO UPDATE SET data = excluded.data",
                params![r#"{"plugins":{"sound_volume":250,"side_panel_width":{"a":5.0,"b":24.0,"c":99.0}}}"#],
            )
            .expect("insert");
        let loaded = store.settings().expect("load").plugins;
        assert_eq!(loaded.sound_volume, 100);
        assert_eq!(loaded.side_panel_width["a"], 18.0);
        assert_eq!(loaded.side_panel_width["b"], 24.0);
        assert_eq!(loaded.side_panel_width["c"], 32.0);
        assert!(loaded.relay_data_enabled);
    }

    #[test]
    fn read_aloud_is_off_with_the_spec_defaults_and_clamped_on_load() {
        let (_dir, store) = temp_store();
        let loaded = store.settings().expect("load").read_aloud;
        assert_eq!(loaded, ReadAloudSettings::default());
        assert!(!loaded.enabled);
        assert!(loaded.channel_chat && loaded.private_messages && loaded.joins);
        assert!(!loaded.mentions_only && !loaded.shares && !loaded.system_messages);
        assert_eq!((loaded.speed_percent, loaded.volume_percent), (100, 70));
        // Settings from before the feature, and out-of-range values.
        store
            .conn
            .execute(
                "INSERT INTO settings (id, data) VALUES (1, ?1)
                 ON CONFLICT (id) DO UPDATE SET data = excluded.data",
                params![
                    r#"{"read_aloud":{"enabled":true,"speed_percent":900,"volume_percent":250}}"#
                ],
            )
            .expect("insert");
        let loaded = store.settings().expect("load").read_aloud;
        assert!(loaded.enabled);
        assert!(
            loaded.sender_name && loaded.mentions,
            "missing fields fall back to their defaults"
        );
        assert_eq!((loaded.speed_percent, loaded.volume_percent), (200, 100));
    }

    #[test]
    fn read_aloud_on_the_phones_needs_one_matching_switch() {
        use ReadAloudSource::{OtherChannel, OwnChannel, Private};
        let off = ReadAloudSettings::default();
        assert!(!off.reads(Private, true));
        let all = ReadAloudSettings {
            enabled: true,
            ..off
        };
        assert!(all.reads(Private, false) && all.reads(OwnChannel, false));
        assert!(all.reads(OtherChannel, true) && !all.reads(OtherChannel, false));
        let mentions = ReadAloudSettings {
            private_messages: false,
            channel_chat: false,
            ..all.clone()
        };
        for source in [Private, OwnChannel, OtherChannel] {
            assert!(mentions.reads(source, true));
            assert!(!mentions.reads(source, false));
        }
        let no_mentions = ReadAloudSettings {
            mentions: false,
            ..all
        };
        assert!(no_mentions.reads(OwnChannel, true));
        assert!(!no_mentions.reads(OtherChannel, true));
    }

    #[test]
    fn max_connected_servers_is_clamped_on_load() {
        let (_dir, store) = temp_store();
        for (stored, expected) in [(0, 1), (7, 7), (200, 15)] {
            store
                .conn
                .execute(
                    "INSERT INTO settings (id, data) VALUES (1, ?1)
                     ON CONFLICT (id) DO UPDATE SET data = excluded.data",
                    params![format!(r#"{{"max_connected_servers":{stored}}}"#)],
                )
                .expect("insert");
            assert_eq!(
                store.settings().expect("load").max_connected_servers,
                expected
            );
        }
    }

    #[test]
    fn the_listen_ducking_level_is_30_percent_and_clamped_on_load() {
        let (_dir, store) = temp_store();
        assert_eq!(store.settings().expect("load").listen_ducking_percent, 30);
        for (stored, expected) in [(0, 10), (60, 60), (95, 80)] {
            store
                .conn
                .execute(
                    "INSERT INTO settings (id, data) VALUES (1, ?1)
                     ON CONFLICT (id) DO UPDATE SET data = excluded.data",
                    params![format!(r#"{{"listen_ducking_percent":{stored}}}"#)],
                )
                .expect("write");
            assert_eq!(
                store.settings().expect("load").listen_ducking_percent,
                expected
            );
        }
    }

    #[test]
    fn other_apps_ducking_is_off_at_30_percent_and_normalised_on_load() {
        let (_dir, store) = temp_store();
        let defaults = store.settings().expect("load");
        assert!(!defaults.other_apps_ducking && !defaults.other_apps_ducking_self);
        assert_eq!(defaults.other_apps_ducking_percent, 30);
        assert!(defaults.other_apps_ducking_exclusions.is_empty());
        store
            .conn
            .execute(
                "INSERT INTO settings (id, data) VALUES (1, ?1)
                 ON CONFLICT (id) DO UPDATE SET data = excluded.data",
                params![
                    r#"{"other_apps_ducking":true,"other_apps_ducking_percent":95,"other_apps_ducking_exclusions":[" Spotify ","spotify","","OBS"]}"#
                ],
            )
            .expect("insert");
        let loaded = store.settings().expect("load");
        assert!(loaded.other_apps_ducking);
        assert_eq!(loaded.other_apps_ducking_percent, 80);
        assert_eq!(loaded.other_apps_ducking_exclusions, ["Spotify", "OBS"]);
    }

    #[test]
    fn app_exclusions_are_limited_in_count_and_length() {
        let names = (0..150).map(|i| format!("app{i}")).collect();
        assert_eq!(normalize_app_exclusions(names).len(), MAX_APP_EXCLUSIONS);
        let long = normalize_app_exclusions(vec!["x".repeat(300)]);
        assert_eq!(long[0].chars().count(), MAX_APP_EXCLUSION_CHARS);
    }

    #[test]
    fn video_ducking_is_on_at_30_percent_and_clamped_on_load() {
        let (_dir, store) = temp_store();
        let defaults = store.settings().expect("load");
        assert!(defaults.video_ducking);
        assert_eq!(defaults.video_ducking_percent, 30);
        for (stored, expected) in [(0, 10), (60, 60), (95, 80)] {
            store
                .conn
                .execute(
                    "INSERT INTO settings (id, data) VALUES (1, ?1)
                     ON CONFLICT (id) DO UPDATE SET data = excluded.data",
                    params![format!(
                        r#"{{"video_ducking":false,"video_ducking_percent":{stored}}}"#
                    )],
                )
                .expect("insert");
            let loaded = store.settings().expect("load");
            assert!(!loaded.video_ducking);
            assert_eq!(loaded.video_ducking_percent, expected);
        }
    }

    #[test]
    fn camera_settings_default_and_round_trip() {
        let (_dir, store) = temp_store();
        let defaults = store.settings().expect("load");
        assert_eq!(defaults.camera_device_id, None);
        assert_eq!(defaults.camera_send_quality, CameraSendQuality::Auto);
        assert!(defaults.camera_mirror_self);
        assert_eq!(defaults.camera_default_background, CameraBackground::Blur);
        assert_eq!(defaults.camera_blur_strength, 50);
        assert_eq!(defaults.camera_effect_quality, CameraEffectQuality::Auto);
        assert!(defaults.camera_off_on_lock);
        assert_eq!(defaults.camera_show, CameraShow::Always);
        assert!(!defaults.camera_data_saver);
        assert_eq!(defaults.camera_reduce_motion, CameraReduceMotion::System);
        assert_eq!(defaults.camera_strip_position, CameraStripPosition::Beside);
        assert_eq!(defaults.camera_hotkey, None);

        let changed = Settings {
            camera_device_id: Some("cam-1".to_owned()),
            camera_send_quality: CameraSendQuality::P360F30,
            camera_mirror_self: false,
            camera_default_background: CameraBackground::Own("abc".to_owned()),
            camera_blur_strength: 80,
            camera_effect_quality: CameraEffectQuality::Light,
            camera_off_on_lock: false,
            camera_show: CameraShow::OnOpen,
            camera_data_saver: true,
            camera_reduce_motion: CameraReduceMotion::On,
            camera_strip_position: CameraStripPosition::Hidden,
            camera_hotkey: Some("Ctrl+Shift+V".to_owned()),
            ..Settings::default()
        };
        store.save_settings(&changed).expect("save");
        assert_eq!(store.settings().expect("reload"), changed);
    }

    #[test]
    fn camera_wire_values_and_old_files() {
        let loaded = load_raw(
            r#"{"camera_send_quality":"720p15","camera_default_background":"builtin:sunrise","camera_blur_strength":250}"#,
        );
        assert_eq!(loaded.camera_send_quality, CameraSendQuality::P720F15);
        assert_eq!(
            loaded.camera_default_background,
            CameraBackground::Builtin("sunrise".to_owned())
        );
        assert_eq!(loaded.camera_blur_strength, 100);
        // Unknown background values fall back to the default instead of failing the load.
        let unknown = load_raw(r#"{"camera_default_background":"hologram:1"}"#);
        assert_eq!(unknown.camera_default_background, CameraBackground::Blur);
        // A file from before the camera existed loads with the camera defaults.
        let old = load_raw(r#"{"wizard_completed":true}"#);
        assert!(old.camera_mirror_self && old.camera_off_on_lock);
    }

    #[test]
    fn low_latency_is_off_by_default_and_persists() {
        let (_dir, store) = temp_store();
        assert!(!store.settings().expect("load").low_latency);
        let settings = Settings {
            low_latency: true,
            ..Settings::default()
        };
        store.save_settings(&settings).expect("save");
        assert!(store.settings().expect("reload").low_latency);
    }

    #[test]
    fn half_duplex_is_off_by_default_and_for_older_records_and_persists() {
        let (_dir, store) = temp_store();
        assert!(!store.settings().expect("load").half_duplex);
        store
            .conn
            .execute(
                "INSERT INTO settings (id, data) VALUES (1, '{\"low_latency\":true}')",
                [],
            )
            .expect("insert");
        assert!(!store.settings().expect("older record").half_duplex);
        let settings = Settings {
            half_duplex: true,
            ..Settings::default()
        };
        store.save_settings(&settings).expect("save");
        assert!(store.settings().expect("reload").half_duplex);
    }

    #[test]
    fn gain_and_volume_default_to_unchanged_and_are_clamped_on_load() {
        let (_dir, store) = temp_store();
        let defaults = store.settings().expect("load");
        assert_eq!(defaults.input_gain_percent, 100);
        assert_eq!(defaults.output_volume_percent, 100);
        store
            .conn
            .execute(
                "INSERT INTO settings (id, data) VALUES (1, ?1)
                 ON CONFLICT (id) DO UPDATE SET data = excluded.data",
                params![r#"{"input_gain_percent":900,"output_volume_percent":250}"#],
            )
            .expect("insert");
        let loaded = store.settings().expect("load");
        assert_eq!(loaded.input_gain_percent, 200);
        assert_eq!(loaded.output_volume_percent, 100);
    }

    #[test]
    fn music_quality_is_off_by_default_and_persists() {
        let (_dir, store) = temp_store();
        assert!(!store.settings().expect("load").music_quality);
        let settings = Settings {
            music_quality: true,
            ..Settings::default()
        };
        store.save_settings(&settings).expect("save");
        assert!(store.settings().expect("reload").music_quality);
    }

    #[test]
    fn do_not_disturb_is_off_and_follows_the_system_by_default_and_persists() {
        let (_dir, store) = temp_store();
        let loaded = store.settings().expect("load");
        assert!(!loaded.do_not_disturb);
        assert!(loaded.follow_system_dnd);
        let settings = Settings {
            do_not_disturb: true,
            follow_system_dnd: false,
            ..Settings::default()
        };
        store.save_settings(&settings).expect("save");
        let reloaded = store.settings().expect("reload");
        assert!(reloaded.do_not_disturb);
        assert!(!reloaded.follow_system_dnd);
    }

    #[test]
    fn bitrate_cap_persists() {
        let (_dir, store) = temp_store();
        let settings = Settings {
            bitrate_kbps: Some(32),
            ..Settings::default()
        };
        store.save_settings(&settings).expect("save");
        assert_eq!(store.settings().expect("reload").bitrate_kbps, Some(32));
    }

    #[test]
    fn now_playing_switch_persists_on_records_saved_before_it_existed() {
        let (_dir, store) = temp_store();
        // A record written by a build without the switch (as found on a real install).
        let old = r#"{"wizard_completed":true,"input_device":"alsa:sysdefault:CARD=II","link_previews":true}"#;
        let parsed: Settings = serde_json::from_str(old).expect("parse");
        assert!(!parsed.now_playing, "off until the user turns it on");
        assert!(!parsed.now_gaming, "off until the user turns it on");
        assert!(parsed.history_sharing, "history sharing is on by default");
        assert!(
            parsed.keyboard_hints && parsed.announcements && parsed.skip_links,
            "accessibility switches are on for old records"
        );
        assert!(
            parsed.offer_full_images && parsed.load_full_images,
            "full-size image switches are on for old records"
        );
        store
            .save_settings(&Settings {
                now_playing: true,
                now_gaming: true,
                ..parsed
            })
            .expect("save");
        let reloaded = store.settings().expect("reload");
        assert!(reloaded.now_playing);
        assert!(reloaded.now_gaming);
        assert_eq!(
            reloaded.input_device.as_deref(),
            Some("alsa:sysdefault:CARD=II")
        );
    }

    #[test]
    fn bitrate_cap_defaults_to_96_and_music_users_start_at_max() {
        let (_dir, store) = temp_store();
        let save_raw = |json: &str| {
            store
                .conn
                .execute(
                    "INSERT INTO settings (id, data) VALUES (1, ?1)
                     ON CONFLICT (id) DO UPDATE SET data = excluded.data",
                    params![json],
                )
                .expect("write");
        };
        assert_eq!(store.settings().expect("fresh").bitrate_kbps, Some(96));
        save_raw(r#"{"theme":"dark"}"#);
        assert_eq!(store.settings().expect("old").bitrate_kbps, Some(96));
        save_raw(r#"{"music_quality":true}"#);
        assert_eq!(store.settings().expect("music").bitrate_kbps, None);
        save_raw(r#"{"music_quality":true,"bitrate_kbps":64}"#);
        assert_eq!(store.settings().expect("chosen").bitrate_kbps, Some(64));
        save_raw(r#"{"music_quality":false,"bitrate_kbps":null}"#);
        assert_eq!(store.settings().expect("max").bitrate_kbps, None);
    }

    /// Development builds of PR #126 stored the library names; those rows load as the choice
    /// that runs the same library, and the extra fields they carried are ignored.
    #[test]
    fn library_names_of_old_rows_load_as_choices() {
        for (stored, choice) in [
            ("sonora", NoiseBackend::Light),
            ("nnnoiseless", NoiseBackend::Standard),
            ("rnnoise", NoiseBackend::Advanced),
            ("light", NoiseBackend::Light),
            ("advanced", NoiseBackend::Advanced),
        ] {
            let json = format!(
                r#"{{"noise_suppression_backend":"{stored}","noise_suppression_level":"very_high","noise_suppression_rnnoise_consent":"yes"}}"#
            );
            let parsed: Settings = serde_json::from_str(&json).expect("parse");
            assert_eq!(parsed.noise_suppression_backend, choice, "{stored}");
        }
    }

    #[test]
    fn new_profiles_start_with_lo_fi_and_old_ones_keep_their_sounds() {
        let (_dir, store) = temp_store();
        let fresh = store.settings().expect("load").sounds;
        assert_eq!(fresh.pack.as_deref(), Some(DEFAULT_SOUND_PACK));
        assert_eq!(fresh.theme, SoundTheme::Rich);

        for (stored, theme) in [
            (
                r#"{"sounds":{"theme":"rich","volume_percent":80}}"#,
                SoundTheme::Rich,
            ),
            (r#"{"sounds":{"volume_percent":80}}"#, SoundTheme::Classic),
            (r#"{"keep_activity_history":true}"#, SoundTheme::Classic),
        ] {
            store
                .conn
                .execute(
                    "INSERT OR REPLACE INTO settings (id, data) VALUES (1, ?1)",
                    params![stored],
                )
                .expect("store");
            let loaded = store.settings().expect("load").sounds;
            assert_eq!(loaded.pack, None, "{stored}");
            assert_eq!(loaded.theme, theme, "{stored}");
        }
    }

    #[test]
    fn sound_packs_need_no_migration_and_load_normalized() {
        let old: Settings =
            serde_json::from_str(r#"{"sounds":{"theme":"rich","volume_percent":60}}"#)
                .expect("parse");
        assert_eq!(old.sounds.pack, None);
        assert_eq!(old.sounds.fallback_pack, None);
        assert!(old.sounds.custom.is_empty());
        assert_eq!(old.sounds.theme, SoundTheme::Rich);

        let mut stored: SoundSettings = serde_json::from_str(&format!(
            r#"{{"pack":"calm","custom":[
                {{"event":"channel_joins","file_name":"{}","trim_db":40}},
                {{"event":"channel_joins","file_name":"second.ogg","trim_db":0}},
                {{"event":"message","file_name":"pling.wav","trim_db":-90}}]}}"#,
            "a".repeat(300)
        ))
        .expect("parse");
        stored.normalize();
        assert_eq!(stored.pack.as_deref(), Some("calm"));
        assert_eq!(stored.custom.len(), 2);
        let joins = stored.custom(NotifyEvent::ChannelJoins).expect("joins");
        assert_eq!(joins.trim_db, MAX_CUSTOM_SOUND_TRIM_DB);
        assert_eq!(joins.file_name.chars().count(), MAX_CUSTOM_SOUND_NAME);
        let message = stored.custom(NotifyEvent::Message).expect("message");
        assert_eq!(message.trim_db, MIN_CUSTOM_SOUND_TRIM_DB);
        assert!(stored.custom(NotifyEvent::Mention).is_none());
    }

    #[test]
    fn stored_rich_sound_theme_is_kept() {
        let parsed: Settings =
            serde_json::from_str(r#"{"sounds":{"theme":"rich"}}"#).expect("parse");
        assert_eq!(parsed.sounds.theme, SoundTheme::Rich);
        assert_eq!(Settings::default().sounds.theme, SoundTheme::Rich);
    }

    #[test]
    fn files_and_screen_settings_default_and_persist() {
        let (_dir, store) = temp_store();
        let s = store.settings().expect("load");
        assert!(s.files_receive && s.screen_sound && s.screen_use_gpu && s.screen_ask_each_time);
        assert_eq!(s.files_max_size, FilesMaxSize::G1);
        assert_eq!(s.files_max_size.bytes(), 1 << 30);
        assert_eq!(s.files_save_folder, None);
        assert_eq!(s.screen_fps, ScreenFps::Fps30);
        assert_eq!(s.screen_resolution, ScreenResolution::Auto);
        assert_eq!(s.screen_upload_limit, ScreenUploadLimit::Auto);
        store
            .save_settings(&Settings {
                files_max_size: FilesMaxSize::M500,
                screen_resolution: ScreenResolution::P1440,
                screen_fps: ScreenFps::Fps60,
                screen_codec: ScreenCodec::Vp9,
                screen_upload_limit: ScreenUploadLimit::Mbit10,
                files_save_folder: Some("/tmp/x".into()),
                ..Settings::default()
            })
            .expect("save");
        let s = store.settings().expect("reload");
        assert_eq!(s.files_max_size, FilesMaxSize::M500);
        assert_eq!(s.screen_resolution, ScreenResolution::P1440);
        assert_eq!(s.screen_fps, ScreenFps::Fps60);
        assert_eq!(s.screen_codec, ScreenCodec::Vp9);
        assert_eq!(s.screen_upload_limit, ScreenUploadLimit::Mbit10);
        assert_eq!(s.files_save_folder.as_deref(), Some("/tmp/x"));
    }

    #[test]
    fn old_sounds_and_notifications_become_events_once() {
        use crate::{EventNotify, NotifyWith};
        let old = load_raw(
            r#"{"notifications":"desktop","activity_notify":{"joins":true,"watch_party":false},
                "sounds":{"theme":"rich","new_message":false,"user_joined":false,"user_left":false}}"#,
        );
        let on = |with, system| EventNotify { with, system };
        assert_eq!(old.events.message, on(NotifyWith::Notification, true));
        assert_eq!(old.events.channel_joins, on(NotifyWith::Notification, true));
        assert_eq!(old.events.party_started, on(NotifyWith::Sound, false));
        assert_eq!(old.sounds.theme, SoundTheme::Rich);
        assert_eq!(old.sounds.volume_percent, 100);
        assert!(!old.keep_activity_history);

        let older = load_raw(r#"{"theme":"dark"}"#);
        assert_eq!(older.events.message, on(NotifyWith::Both, true));
        assert_eq!(older.events.server_presence, on(NotifyWith::Off, false));

        // Saved in the new format: the events are read as stored, the old keys are ignored.
        let new = load_raw(
            r#"{"notifications":"off","events":{"message":{"with":"sound","system":true},"self_mute":{"with":"both"}},
                "sounds":{"volume_percent":250},"keep_activity_history":true}"#,
        );
        assert_eq!(new.events.message, on(NotifyWith::Sound, true));
        assert_eq!(new.events.mention, on(NotifyWith::Both, false));
        assert_eq!(
            new.events.self_mute,
            on(NotifyWith::Sound, false),
            "own actions only sound"
        );
        assert_eq!(new.sounds.volume_percent, 100);
        assert!(new.keep_activity_history);
    }

    #[test]
    fn migrated_events_survive_a_save_and_the_old_keys_stay_for_older_versions() {
        let (_dir, store) = temp_store();
        store
            .conn
            .execute(
                "INSERT INTO settings (id, data) VALUES (1, ?1)",
                params![r#"{"notifications":"off","sounds":{"mention":false}}"#],
            )
            .expect("insert");
        let mut settings = store.settings().expect("load");
        settings.events.mention.system = true;
        store.save_settings(&settings).expect("save");
        let reloaded = store.settings().expect("reload");
        assert_eq!(reloaded.events, settings.events);
        let raw: String = store
            .conn
            .query_row("SELECT data FROM settings WHERE id = 1", [], |row| {
                row.get(0)
            })
            .expect("raw");
        let raw: serde_json::Value = serde_json::from_str(&raw).expect("json");
        assert_eq!(raw["notifications"], "off");
        assert_eq!(raw["sounds"]["mention"], false);
    }

    #[test]
    fn partial_json_falls_back_to_defaults() {
        let parsed: Settings =
            serde_json::from_str(r#"{"theme":"dark","sounds":{"user_joined":false}}"#)
                .expect("parse");
        assert_eq!(parsed.theme, ThemePreference::Dark);
        assert_eq!(parsed.chat_display, ChatDisplay::Cozy);
        assert_eq!(
            parsed.sounds.theme,
            SoundTheme::Classic,
            "profiles without a stored sound theme get the classic sounds"
        );
        assert!(parsed.noise_suppression);
        assert!(
            !parsed.music_quality,
            "music quality is off for old records"
        );
        assert!(!parsed.wizard_completed);
        assert_eq!(parsed.log_level, LogLevel::Info);
        assert!(parsed.link_previews, "link previews are on for old records");
        assert_eq!(parsed.preview_cache_days, Some(7), "7 days for old records");
        assert_eq!(
            parsed.history_max_age_days, None,
            "history is kept by default"
        );
        assert!(
            parsed.send_default_avatar,
            "on by default, also for old records"
        );
        assert!(
            !parsed.allow_mouse_buttons,
            "reading input devices stays off unless the user opts in"
        );
        assert!(
            !parsed.ptt_compatibility_mode,
            "the modern Wayland path stays the default"
        );
        assert!(!parsed.autostart, "starting at login is opt-in");
        assert!(
            parsed.whisper_targets.is_empty(),
            "no whisper targets or hotkeys by default"
        );
        assert!(parsed.hotkeys.is_empty(), "no global hotkeys by default");
        assert!(parsed.global_hotkeys);
        assert!(parsed.start_minimized);
        assert!(parsed.connect_muted, "read-only connect stays the default");
        assert!(
            !parsed.remote_control && !parsed.remote_control_microphone,
            "an update never turns remote control on (spec 23)"
        );
        assert_eq!(parsed.remote_talk_limit_secs, 120);
        assert!(parsed.remote_control_notice);
    }

    #[test]
    fn theme_saved_with_one_colour_set_still_loads() {
        let theme: Theme =
            serde_json::from_str(r##"{"id":"a","name":"A","colors":{"accent":"#112233"}}"##)
                .expect("parse theme");
        assert_eq!(theme.colors["accent"], "#112233");
        assert!(theme.colors_dark.is_empty() && theme.colors_light.is_empty());
        assert!(!theme.light_generated && !theme.dark_generated);
    }

    #[test]
    fn theme_versions_use_the_spec_field_names() {
        let theme: Theme = serde_json::from_str(
            r##"{"id":"a","name":"A","colors_dark":{"text":"#ffffff"},"colours_light":{"text":"#000000"},"light_generated":true}"##,
        )
        .expect("parse theme");
        assert_eq!(theme.colors_dark["text"], "#ffffff");
        assert_eq!(theme.colors_light["text"], "#000000");
        let json = serde_json::to_string(&theme).expect("serialise");
        assert!(json.contains("\"colours_dark\"") && json.contains("\"colours_light\""));
        assert!(
            !json.contains("\"colors\""),
            "an empty legacy set is not written"
        );
    }

    #[test]
    fn theme_accepts_the_british_spelling_on_load() {
        let theme: Theme =
            serde_json::from_str(r##"{"id":"a","name":"A","colours":{"accent":"#112233"}}"##)
                .expect("parse theme");
        assert_eq!(theme.colors["accent"], "#112233");
        assert!(
            serde_json::to_string(&theme)
                .expect("serialise")
                .contains("\"colors\"")
        );
    }
}
