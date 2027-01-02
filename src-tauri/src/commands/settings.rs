//! The single settings record (§7, FR-1.23, FR-1.27, FR-1.35, FR-1.36, FR-1.38).

use std::collections::BTreeMap;

use mumcord_engine::{Engine, diag, store};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, State};

use super::camera::{CameraBackground, CameraEffectQuality};
use super::types::{
    ApiError, ApiResult, ErrorCode, ServerId, to_api_server_id, to_engine_server_id,
};
use crate::updater::effective_update_channel;

/// Answer to a question asked once (direct connections, update check, AppImage menu entry).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum Consent {
    /// Not asked yet.
    Unset,
    Yes,
    No,
}

/// Which releases the updater offers (issue #741): final releases only, or release candidates
/// as well.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum UpdateChannel {
    Stable,
    ReleaseCandidates,
}

impl From<store::UpdateChannel> for UpdateChannel {
    fn from(channel: store::UpdateChannel) -> Self {
        match channel {
            store::UpdateChannel::Stable => Self::Stable,
            store::UpdateChannel::ReleaseCandidates => Self::ReleaseCandidates,
        }
    }
}

impl From<UpdateChannel> for store::UpdateChannel {
    fn from(channel: UpdateChannel) -> Self {
        match channel {
            UpdateChannel::Stable => Self::Stable,
            UpdateChannel::ReleaseCandidates => Self::ReleaseCandidates,
        }
    }
}

/// How peer-to-peer features reach another Mumcord user (spec 04, FR-4.1). Also the value of
/// a server's override (FR-4.2), where `null` means "Use global setting".
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum P2pMode {
    /// "Direct + relay (direct first)"; the default.
    DirectRelay,
    /// "Direct + relay (always relay, hides my IP)".
    RelayFirst,
    DirectOnly,
    RelayOnly,
    Off,
}

impl From<store::P2pMode> for P2pMode {
    fn from(mode: store::P2pMode) -> Self {
        match mode {
            store::P2pMode::DirectRelay => Self::DirectRelay,
            store::P2pMode::RelayFirst => Self::RelayFirst,
            store::P2pMode::DirectOnly => Self::DirectOnly,
            store::P2pMode::RelayOnly => Self::RelayOnly,
            store::P2pMode::Off => Self::Off,
        }
    }
}

impl From<P2pMode> for store::P2pMode {
    fn from(mode: P2pMode) -> Self {
        match mode {
            P2pMode::DirectRelay => Self::DirectRelay,
            P2pMode::RelayFirst => Self::RelayFirst,
            P2pMode::DirectOnly => Self::DirectOnly,
            P2pMode::RelayOnly => Self::RelayOnly,
            P2pMode::Off => Self::Off,
        }
    }
}

/// The setup style chosen in the setup wizard (issue #159): one of the three presets or Custom.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum SetupPreset {
    EverythingOn,
    /// "Balanced (Recommended)".
    Balanced,
    MaximumPrivacy,
    Custom,
}

impl From<store::SetupPreset> for SetupPreset {
    fn from(preset: store::SetupPreset) -> Self {
        match preset {
            store::SetupPreset::EverythingOn => Self::EverythingOn,
            store::SetupPreset::Balanced => Self::Balanced,
            store::SetupPreset::MaximumPrivacy => Self::MaximumPrivacy,
            store::SetupPreset::Custom => Self::Custom,
        }
    }
}

impl From<SetupPreset> for store::SetupPreset {
    fn from(preset: SetupPreset) -> Self {
        match preset {
            SetupPreset::EverythingOn => Self::EverythingOn,
            SetupPreset::Balanced => Self::Balanced,
            SetupPreset::MaximumPrivacy => Self::MaximumPrivacy,
            SetupPreset::Custom => Self::Custom,
        }
    }
}

/// A custom or imported colour theme (FR-2.14 – FR-2.16) with a dark and a light version. Each
/// colour map holds the key colours (background, surface, text, accent, talking, warning, error)
/// as `#rrggbb`; values that are not such a colour are dropped on save. Built-in presets live in
/// the UI.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct ThemeRecord {
    pub id: String,
    pub name: String,
    /// Single colour set of a theme saved before themes had two versions; the UI turns it into
    /// both versions and sends it back empty.
    pub colors: BTreeMap<String, String>,
    pub colors_dark: BTreeMap<String, String>,
    pub colors_light: BTreeMap<String, String>,
    /// True while that version was generated from the other one and not edited by hand.
    pub light_generated: bool,
    pub dark_generated: bool,
}

/// How plugin updates are handled.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PluginUpdates {
    Auto,
    Notify,
    Off,
}

impl From<store::PluginUpdates> for PluginUpdates {
    fn from(value: store::PluginUpdates) -> Self {
        match value {
            store::PluginUpdates::Auto => Self::Auto,
            store::PluginUpdates::Notify => Self::Notify,
            store::PluginUpdates::Off => Self::Off,
        }
    }
}

impl From<PluginUpdates> for store::PluginUpdates {
    fn from(value: PluginUpdates) -> Self {
        match value {
            PluginUpdates::Auto => Self::Auto,
            PluginUpdates::Notify => Self::Notify,
            PluginUpdates::Off => Self::Off,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    System,
    Dark,
    Light,
}

/// UI languages: the 24 official EU languages (FR-1.36) plus Bosnian, Simplified Chinese,
/// Traditional Chinese (Hong Kong and Taiwan), Hindi, Icelandic, Japanese, Korean, Norwegian
/// Bokmål, Serbian, Turkish, Ukrainian and Klingon, serialised as ISO 639-1 codes, or ISO 639-2/3
/// where a language has none (Klingon `tlh`), with a region where one language has several
/// written standards (`zh-HK`, `zh-TW`).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum Language {
    Bg,
    Bs,
    Cs,
    Da,
    De,
    El,
    En,
    Es,
    Et,
    Fi,
    Fr,
    Ga,
    Hi,
    Hr,
    Hu,
    Is,
    It,
    Ja,
    Ko,
    Lt,
    Lv,
    Mt,
    Nb,
    Nl,
    Pl,
    Pt,
    Ro,
    Sk,
    Sl,
    Sr,
    Sv,
    Tlh,
    Tr,
    Uk,
    Zh,
    #[serde(rename = "zh-HK")]
    ZhHk,
    #[serde(rename = "zh-TW")]
    ZhTw,
}

impl Language {
    const ALL: [Language; 37] = [
        Language::Bg,
        Language::Bs,
        Language::Cs,
        Language::Da,
        Language::De,
        Language::El,
        Language::En,
        Language::Es,
        Language::Et,
        Language::Fi,
        Language::Fr,
        Language::Ga,
        Language::Hi,
        Language::Hr,
        Language::Hu,
        Language::Is,
        Language::It,
        Language::Ja,
        Language::Ko,
        Language::Lt,
        Language::Lv,
        Language::Mt,
        Language::Nb,
        Language::Nl,
        Language::Pl,
        Language::Pt,
        Language::Ro,
        Language::Sk,
        Language::Sl,
        Language::Sr,
        Language::Sv,
        Language::Tlh,
        Language::Tr,
        Language::Uk,
        Language::Zh,
        Language::ZhHk,
        Language::ZhTw,
    ];

    /// Language code as stored in the settings file.
    fn code(self) -> &'static str {
        match self {
            Language::Bg => "bg",
            Language::Bs => "bs",
            Language::Cs => "cs",
            Language::Da => "da",
            Language::De => "de",
            Language::El => "el",
            Language::En => "en",
            Language::Es => "es",
            Language::Et => "et",
            Language::Fi => "fi",
            Language::Fr => "fr",
            Language::Ga => "ga",
            Language::Hi => "hi",
            Language::Hr => "hr",
            Language::Hu => "hu",
            Language::Is => "is",
            Language::It => "it",
            Language::Ja => "ja",
            Language::Ko => "ko",
            Language::Lt => "lt",
            Language::Lv => "lv",
            Language::Mt => "mt",
            Language::Nb => "nb",
            Language::Nl => "nl",
            Language::Pl => "pl",
            Language::Pt => "pt",
            Language::Ro => "ro",
            Language::Sk => "sk",
            Language::Sl => "sl",
            Language::Sr => "sr",
            Language::Sv => "sv",
            Language::Tlh => "tlh",
            Language::Tr => "tr",
            Language::Uk => "uk",
            Language::Zh => "zh",
            Language::ZhHk => "zh-HK",
            Language::ZhTw => "zh-TW",
        }
    }

    /// Unknown codes (e.g. from a newer version) fall back to following the OS language.
    fn from_code(code: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|language| language.code() == code)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum TalkMode {
    VoiceActivation,
    PushToTalk,
    Continuous,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum VoiceActivation {
    Automatic,
    Manual,
}

/// Mirrors of the store's file and screen share option enums, with the UI's wire names.
macro_rules! mirror_enum {
    ($(#[$m:meta])* $name:ident => $store:ident { $($(#[$vm:meta])* $v:ident),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
        pub enum $name { $($(#[$vm])* $v),+ }

        impl From<store::$store> for $name {
            fn from(v: store::$store) -> Self {
                match v { $(store::$store::$v => Self::$v),+ }
            }
        }

        impl From<$name> for store::$store {
            fn from(v: $name) -> Self {
                match v { $($name::$v => Self::$v),+ }
            }
        }
    };
}

mirror_enum! {
    /// Largest accepted file (Settings → Files).
    FilesMaxSize => FilesMaxSize {
        #[serde(rename = "100M")] M100,
        #[serde(rename = "500M")] M500,
        #[serde(rename = "1G")] G1,
        #[serde(rename = "2G")] G2,
    }
}
mirror_enum! {
    ScreenResolution => ScreenResolution {
        #[serde(rename = "auto")] Auto,
        #[serde(rename = "720")] P720,
        #[serde(rename = "1080")] P1080,
        #[serde(rename = "1440")] P1440,
    }
}
mirror_enum! {
    ScreenFps => ScreenFps {
        #[serde(rename = "15")] Fps15,
        #[serde(rename = "30")] Fps30,
        #[serde(rename = "60")] Fps60,
    }
}
mirror_enum! {
    ScreenOptimize => ScreenOptimize {
        #[serde(rename = "balanced")] Balanced,
        #[serde(rename = "text")] Text,
        #[serde(rename = "motion")] Motion,
    }
}
mirror_enum! {
    ScreenCodec => ScreenCodec {
        #[serde(rename = "auto")] Auto,
        #[serde(rename = "av1")] Av1,
        #[serde(rename = "vp9")] Vp9,
    }
}
mirror_enum! {
    /// Own upload limit in Mbit/s.
    ScreenUploadLimit => ScreenUploadLimit {
        #[serde(rename = "auto")] Auto,
        #[serde(rename = "2")] Mbit2,
        #[serde(rename = "5")] Mbit5,
        #[serde(rename = "10")] Mbit10,
        #[serde(rename = "20")] Mbit20,
    }
}

mirror_enum! {
    /// Own camera send quality (FR-8.45).
    CameraSendQuality => CameraSendQuality {
        #[serde(rename = "auto")] Auto,
        #[serde(rename = "720p15")] P720F15,
        #[serde(rename = "360p30")] P360F30,
    }
}
mirror_enum! {
    /// When other people's cameras are shown (FR-8.75).
    CameraShow => CameraShow {
        #[serde(rename = "always")] Always,
        #[serde(rename = "onOpen")] OnOpen,
        #[serde(rename = "never")] Never,
    }
}
mirror_enum! {
    /// "Reduce motion" for the speaking frame; `system` follows the operating system.
    CameraReduceMotion => CameraReduceMotion {
        #[serde(rename = "system")] System,
        #[serde(rename = "on")] On,
        #[serde(rename = "off")] Off,
    }
}
mirror_enum! {
    /// Where the camera strip sits while something is shared (FR-8.72).
    CameraStripPosition => CameraStripPosition {
        #[serde(rename = "beside")] Beside,
        #[serde(rename = "above")] Above,
        #[serde(rename = "hidden")] Hidden,
    }
}
mirror_enum! {
    /// What a call recording writes (spec 26).
    RecordingMode => RecordingMode {
        #[serde(rename = "mixed")] Mixed,
        #[serde(rename = "perPerson")] PerPerson,
    }
}
mirror_enum! {
    /// File format of call recordings (spec 26).
    RecordingFormat => RecordingFormat {
        #[serde(rename = "opus")] Opus,
        #[serde(rename = "wav")] Wav,
    }
}

/// Which noise suppression runs while it is on (Settings → Voice, FR-3.65).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum NoiseBackend {
    /// "Light".
    Light,
    /// "Standard", the default.
    Standard,
    /// "Advanced (AI)", Beta.
    Advanced,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum CloseBehaviour {
    Ask,
    MinimizeToTray,
    Quit,
}

/// "Message display: Cozy / Compact" (default cozy, FR-1.48a, QA.25).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum ChatDisplay {
    Cozy,
    Compact,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
}

/// An own sound file replacing the sounds of one event (#1113).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct CustomSoundView {
    pub event: super::events::NotifyEvent,
    /// The name of the file the user picked.
    pub file_name: String,
    pub trim_db: i8,
}

impl From<&store::CustomSound> for CustomSoundView {
    fn from(custom: &store::CustomSound) -> Self {
        Self {
            event: custom.event.into(),
            file_name: custom.file_name.clone(),
            trim_db: custom.trim_db,
        }
    }
}

/// Which set of notification sounds plays (#325).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum SoundTheme {
    /// The short synthesized tones.
    Classic,
    /// Fuller sounds made with ElevenLabs (default).
    Rich,
}

impl From<store::SoundTheme> for SoundTheme {
    fn from(theme: store::SoundTheme) -> Self {
        match theme {
            store::SoundTheme::Classic => Self::Classic,
            store::SoundTheme::Rich => Self::Rich,
        }
    }
}

impl From<SoundTheme> for store::SoundTheme {
    fn from(theme: SoundTheme) -> Self {
        match theme {
            SoundTheme::Classic => Self::Classic,
            SoundTheme::Rich => Self::Rich,
        }
    }
}

/// Positional audio (FR-1.41): voices of people in the same game placed in 3D.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PositionalSettings {
    /// Default off.
    pub enabled: bool,
    /// Metres (default 1): voices are at full volume up to this distance.
    pub min_distance: f32,
    /// Metres (default 15): voices are silent beyond this distance. Kept above `minDistance`
    /// on save.
    pub max_distance: f32,
    /// How the viewer turns its map (FR-25.9); default `facingUp`.
    pub viewer_orientation: ViewerOrientation,
}

/// Map orientation of the positional audio viewer (FR-25.9).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum ViewerOrientation {
    /// The map turns with the view: ahead is always up.
    FacingUp,
    /// The game's forward axis is up; the view cone turns.
    NorthUp,
}

impl From<store::ViewerOrientation> for ViewerOrientation {
    fn from(o: store::ViewerOrientation) -> Self {
        match o {
            store::ViewerOrientation::FacingUp => Self::FacingUp,
            store::ViewerOrientation::NorthUp => Self::NorthUp,
        }
    }
}

impl From<ViewerOrientation> for store::ViewerOrientation {
    fn from(o: ViewerOrientation) -> Self {
        match o {
            ViewerOrientation::FacingUp => Self::FacingUp,
            ViewerOrientation::NorthUp => Self::NorthUp,
        }
    }
}

/// Channel messages of blocked users (issue #140).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum BlockedMessages {
    Collapse,
    Hide,
}

impl From<store::BlockedMessages> for BlockedMessages {
    fn from(b: store::BlockedMessages) -> Self {
        match b {
            store::BlockedMessages::Collapse => Self::Collapse,
            store::BlockedMessages::Hide => Self::Hide,
        }
    }
}

impl From<BlockedMessages> for store::BlockedMessages {
    fn from(b: BlockedMessages) -> Self {
        match b {
            BlockedMessages::Collapse => Self::Collapse,
            BlockedMessages::Hide => Self::Hide,
        }
    }
}

/// "Private messages from" (issue #141).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PmRule {
    Everyone,
    FriendsOnly,
    Nobody,
}

impl From<store::PmRule> for PmRule {
    fn from(rule: store::PmRule) -> Self {
        match rule {
            store::PmRule::Everyone => Self::Everyone,
            store::PmRule::FriendsOnly => Self::FriendsOnly,
            store::PmRule::Nobody => Self::Nobody,
        }
    }
}

impl From<PmRule> for store::PmRule {
    fn from(rule: PmRule) -> Self {
        match rule {
            PmRule::Everyone => Self::Everyone,
            PmRule::FriendsOnly => Self::FriendsOnly,
            PmRule::Nobody => Self::Nobody,
        }
    }
}

/// A server with its own "Private messages from" rule.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct ServerPmRule {
    pub server_id: ServerId,
    pub rule: PmRule,
}

/// Private message rule, per-server overrides and exceptions (issue #141).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PrivateMessageSettings {
    /// Default everyone.
    pub rule: PmRule,
    /// Servers that do not use `rule`.
    pub server_rules: Vec<ServerPmRule>,
    /// "People in my current channel" (default on).
    pub allow_current_channel: bool,
    /// "Conversations I already accepted" (default on).
    pub allow_accepted: bool,
    /// Keep filtered messages from standard clients as message requests (default on); off
    /// drops them.
    pub keep_requests: bool,
}

impl From<&store::PrivateMessageSettings> for PrivateMessageSettings {
    fn from(p: &store::PrivateMessageSettings) -> Self {
        Self {
            rule: p.rule.into(),
            server_rules: p
                .server_rules
                .iter()
                .map(|(id, rule)| ServerPmRule {
                    server_id: to_api_server_id(*id),
                    rule: (*rule).into(),
                })
                .collect(),
            allow_current_channel: p.allow_current_channel,
            allow_accepted: p.allow_accepted,
            keep_requests: p.keep_requests,
        }
    }
}

impl From<&PrivateMessageSettings> for store::PrivateMessageSettings {
    fn from(p: &PrivateMessageSettings) -> Self {
        Self {
            rule: p.rule.into(),
            server_rules: p
                .server_rules
                .iter()
                .map(|r| (to_engine_server_id(r.server_id), r.rule.into()))
                .collect(),
            allow_current_channel: p.allow_current_channel,
            allow_accepted: p.allow_accepted,
            keep_requests: p.keep_requests,
        }
    }
}

/// Largest accepted distance in metres.
const MAX_DISTANCE_M: f32 = 1000.0;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// False until the first-start wizard was finished.
    pub wizard_completed: bool,
    pub theme: Theme,
    /// `null` follows the OS language (English if unsupported).
    pub language: Option<Language>,
    pub talk_mode: TalkMode,
    /// Voice activation: speech detection or a manual level threshold (FR-1.57).
    pub voice_activation: VoiceActivation,
    /// Manual threshold in dBFS, -60 to 0 (FR-1.57); clamped on save.
    pub voice_threshold_dbfs: i32,
    /// Shortcut as returned by `ptt_capture_key`; `null` if none bound.
    pub ptt_key: Option<String>,
    /// Linux Wayland: "Allow mouse buttons (requires input group)" (default off, FR-1.39).
    pub allow_mouse_buttons: bool,
    /// Linux Wayland: "Compatibility mode (X11)", runs through XWayland with the X11
    /// push-to-talk path (default off, FR-1.48). Takes effect after `app_restart`.
    pub ptt_compatibility_mode: bool,
    /// Global hotkeys also work while Mumcord is in the background (issue #64); off, only
    /// while its window has the focus.
    pub global_hotkeys: bool,
    /// Global hotkeys; none by default (Q1.7).
    pub hotkeys: Vec<super::hotkeys::Hotkey>,
    /// Device ids from `audio_devices`; `null` uses the OS default.
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    pub noise_suppression: bool,
    /// Selected noise suppression (default Standard).
    pub noise_suppression_backend: NoiseBackend,
    pub echo_cancellation: bool,
    /// Also remove the sound of other applications from the microphone (specs/20; default
    /// off). Needs `echoCancellation`; see `systemEchoReferenceStatus` for whether it works.
    pub system_echo_reference: bool,
    pub auto_gain: bool,
    /// Manual microphone gain in percent, 0–200 (default 100).
    pub input_gain_percent: u16,
    /// Master volume of everything played, 0–100 (default 100).
    pub output_volume_percent: u16,
    /// "Music quality" (default off; FR-1.24, QA.37): bitrate cap up to the server limit (max
    /// 510 kbit/s), music-tuned encoder, noise suppression and automatic volume bypassed.
    pub music_quality: bool,
    /// "Low-latency mode" (default off; issue #156): 10 ms low-delay Opus packets, a minimal
    /// jitter buffer, small device buffers and echo cancellation, noise suppression and automatic
    /// volume bypassed, for playing music together. Applies live.
    pub low_latency: bool,
    /// Own bitrate cap in kbit/s (FR-2.64); `null` is "Max". Range 16 to the maximum from
    /// `bitrate_max`.
    pub bitrate_kbps: Option<u32>,
    /// "Lower video sound while people talk" (default on, FR-2.76).
    pub video_ducking: bool,
    /// The lowered level while people talk, 10–80 % (default 30).
    pub video_ducking_percent: u8,
    /// Level listened channels drop to while the own channel talks, 10–80 % of their own
    /// volume (default 30, spec 17).
    pub listen_ducking_percent: u8,
    /// "Lower other apps while people talk" (default off, spec 28).
    pub other_apps_ducking: bool,
    /// The level other apps drop to, 10–80 % of their own volume (default 30).
    pub other_apps_ducking_percent: u8,
    /// "Also lower them while I talk" (default off).
    pub other_apps_ducking_self: bool,
    /// "Never lower these apps": shown or program names.
    pub other_apps_ducking_exclusions: Vec<String>,
    /// "Sound theme: Classic / Rich" (#339); new profiles start with Rich as the fallback of
    /// the Lo-fi pack (#1113).
    pub sound_theme: SoundTheme,
    /// "Notification volume" in percent, 0–100 (default 100, #1115).
    pub notification_volume: u8,
    /// The chosen sound pack's id (#1113); `null` plays the sound theme alone, which is then
    /// also the fallback of a pack.
    pub sound_pack: Option<String>,
    /// The pack that brings the sounds the chosen pack does not have; `null` takes them from the
    /// sound theme.
    pub sound_fallback_pack: Option<String>,
    /// The own sounds (#1113). Read-only here: the `custom_sound_*` commands change them.
    pub custom_sounds: Vec<CustomSoundView>,
    /// Read aloud (spec 22).
    pub read_aloud: super::read_aloud::ReadAloudSettings,
    /// How each event notifies: Off, Notification, Sound or Both, and whether as a system
    /// notification too (Settings → Notifications, #1115).
    pub events: super::events::EventSettings,
    /// "Keep activity history after a restart" (#661); off by default.
    pub keep_activity_history: bool,
    pub close_behaviour: CloseBehaviour,
    pub chat_display: ChatDisplay,
    pub log_level: LogLevel,
    /// Write logs to disk (default on; spec 12). Off: memory-only log.
    pub log_to_disk: bool,
    /// Wait for disk on every save (default on; spec 12). Off: synchronous = OFF.
    pub durable_saves: bool,
    /// Send the default avatar to servers connected to for the first time (FR-1.47).
    pub send_default_avatar: bool,
    /// "Start Mumcord when I log in" (default off, FR-1.48d). Changing it adds or removes the
    /// OS autostart entry; the update fails without saving if that is not possible.
    pub autostart: bool,
    /// "Start minimized": a start at login goes straight to the tray (default on).
    pub start_minimized: bool,
    /// "Allow remote control" (default off, spec 23): other programs of this user on this
    /// computer may send commands; while off nothing listens.
    pub remote_control: bool,
    /// "Allow remote commands to open the microphone" (default off, FR-23.8).
    pub remote_control_microphone: bool,
    /// "Stop remote push-to-talk after": 30, 60, 120, 300 or 600 seconds (default 120).
    pub remote_talk_limit_secs: u32,
    /// "Show a notice when a remote command opens the microphone" (default on).
    pub remote_control_notice: bool,
    /// "Connect muted until I join a channel" (default on; QA.22).
    pub connect_muted: bool,
    /// "Show link previews and embeds" (default on; FR-1.49, QA.34). Off: plain links only
    /// and `link_preview` fetches nothing.
    pub link_previews: bool,
    /// Keep link previews on disk (default on; spec 12). Off: memory only for the session.
    pub link_previews_on_disk: bool,
    /// "Delete cached previews after X days" (default 7; `null` never; QA.42). Previews,
    /// thumbnails and images are pruned at start, periodically and when this changes.
    pub preview_cache_days: Option<u32>,
    /// "Delete chat history older than X days" (default `null` = keep; QA.42). Local history
    /// only; pruned at start, daily and when this changes.
    pub history_max_age_days: Option<u32>,
    /// "Share what I'm listening to" (default off; FR-1.58). Off: the media player is not read.
    pub now_playing: bool,
    /// "Share the game I'm playing" (default off; FR-1.59). Off: no programs or Steam files
    /// are read.
    pub now_gaming: bool,
    /// "Share my channel history" (default on; FR-1.60): answer history sync requests of
    /// other Mumcord users with the stored channel messages (never private chats).
    pub history_sharing: bool,
    /// Accessibility: "Show keyboard hints" (default on; FR-1.69).
    pub keyboard_hints: bool,
    /// Accessibility: "Screen reader announcements" (default on; FR-1.69).
    pub announcements: bool,
    /// Accessibility: "Skip links" (default on; FR-1.69).
    pub skip_links: bool,
    /// "Offer my full-size images" (default on; FR-1.74): off sends thumbnails only, keeps no
    /// original and serves none.
    pub offer_full_images: bool,
    /// "Load full-size images from others" (default on; FR-1.74): off shows thumbnails only
    /// and never requests an original.
    pub load_full_images: bool,
    /// Positional audio (FR-1.41). Off: no game positions are read.
    pub positional: PositionalSettings,
    /// How many servers may be connected at once, 1 – 15 (default 5; FR-2.1).
    pub max_connected_servers: u8,
    /// Plugin update behaviour (default `auto`).
    pub plugins_updates: PluginUpdates,
    /// "Turn off all plugins".
    pub plugins_all_off: bool,
    /// The plugin whose badge is shown next to names; `null` for none.
    pub plugins_badge_plugin: Option<String>,
    /// Optional mirror of the official plugin repository.
    pub plugins_mirror_url: Option<String>,
    /// Keep the plugin registry copy on disk (default on; spec 12). Off: always fetch fresh.
    pub plugin_registry_cache: bool,
    /// Developer mode (dev folders, local HTTP repositories).
    pub developer_mode: bool,
    /// Third-party Mumble plugins may be installed and run (spec 19, FR-19.1). Default off.
    pub mumble_plugins_allowed: bool,
    /// Id of the app theme: a built-in preset or one of `customThemes` (FR-2.14).
    pub app_theme_id: String,
    pub custom_themes: Vec<ThemeRecord>,
    /// Frosted glass and film grain (default on; FR-2.19).
    pub visual_effects: bool,
    /// Default off (FR-2.23).
    pub hide_empty_channels: bool,
    /// "Show talking people first" (default off; FR-2.23).
    pub talking_first: bool,
    /// Default on (FR-2.26).
    pub show_weak_connection_icon: bool,
    /// "Allow direct connections to other Mumcord users" (FR-2.36); the answer to the consent
    /// question before the first direct connection (FR-4.5).
    pub allow_direct_connections: Consent,
    /// Global P2P mode (FR-4.1).
    pub p2p_mode: P2pMode,
    /// "Check for new versions" (FR-2.56); `no` is the updater's "Off" (FR-3.146).
    pub update_check: Consent,
    /// "Download automatically" instead of "Notify only" (FR-3.146).
    pub update_auto_download: bool,
    /// Hours between two update checks, 1–168 (FR-3.144).
    pub update_interval_hours: u32,
    /// The effective update channel (issue #741): the user's choice, else the one that fits the
    /// installed version. Saving stores it as the choice.
    pub update_channel: UpdateChannel,
    /// The version the user skipped; `null` when none is (FR-3.144).
    pub update_skipped: Option<String>,
    /// AppImage only: the one-time "Add Mumcord to the app menu" offer (FR-2.55).
    pub appimage_menu_entry: Consent,
    /// The one-time "window overlay removed" notice was shown (FR-2.33).
    pub window_overlay_notice_shown: bool,
    /// "Show automatically after updates" for the "What's new" window (default on; issue #145).
    pub whats_new_auto: bool,
    /// The version whose "What's new" was shown or skipped last; `null` before the first start
    /// that knew about it.
    pub whats_new_seen: Option<String>,
    /// "Help improve Mumcord" → "Install and update reports" (issue #908; default off).
    pub telemetry_install: bool,
    /// "Help improve Mumcord" → "Usage measurements" (issue #908; default off).
    pub telemetry_metrics: bool,
    /// The setup step or the one-time prompt answered "Help improve Mumcord"; the prompt shows
    /// only while the wizard is done and this is false.
    pub telemetry_asked: bool,
    /// The setup style chosen in the wizard (issue #159); `null` until the wizard stored one.
    /// Settings compares it with the current values ("Balanced, customised").
    pub setup_preset: Option<SetupPreset>,
    /// "Private messages from" (issue #141).
    pub private_messages: PrivateMessageSettings,
    /// Channel messages of blocked users: collapsed (default) or hidden (issue #140).
    pub blocked_messages: BlockedMessages,
    /// "Forget local mutes when Mumcord starts" (default off; FR-15.1). Takes effect from
    /// the next app start; turning it on clears nothing immediately (FR-15.5).
    pub forget_local_mutes_on_start: bool,
    /// Accept files offered by others (Settings → Files).
    pub files_receive: bool,
    pub files_max_size: FilesMaxSize,
    /// Save folder for received files; `None` is `Mumcord` inside the system Downloads folder.
    pub files_save_folder: Option<String>,
    pub screen_resolution: ScreenResolution,
    pub screen_fps: ScreenFps,
    pub screen_optimize: ScreenOptimize,
    pub screen_codec: ScreenCodec,
    pub screen_upload_limit: ScreenUploadLimit,
    pub screen_ask_each_time: bool,
    pub screen_sound: bool,
    pub screen_use_gpu: bool,
    /// Last used camera (`CameraDevice.id`); `None` uses the system default (FR-8.27).
    pub camera_device_id: Option<String>,
    pub camera_send_quality: CameraSendQuality,
    /// "Mirror my self-view".
    pub camera_mirror_self: bool,
    /// Default background of the next preview; "Use this background next time" writes it
    /// (FR-8.11, FR-8.75).
    pub camera_default_background: CameraBackground,
    /// Blur strength 0 (Light) … 100 (Strong); clamped when stored.
    pub camera_blur_strength: u8,
    pub camera_effect_quality: CameraEffectQuality,
    /// "Turn my camera off when my screen locks".
    pub camera_off_on_lock: bool,
    pub camera_show: CameraShow,
    /// "Data saver: up to 15 fps for everyone".
    pub camera_data_saver: bool,
    pub camera_reduce_motion: CameraReduceMotion,
    pub camera_strip_position: CameraStripPosition,
    /// Global camera hotkey (FR-8.20); `None` is unset.
    pub camera_hotkey: Option<String>,
    /// One mixed file or one file per person (FR-26.13, FR-26.14).
    pub recording_mode: RecordingMode,
    pub recording_format: RecordingFormat,
    /// Folder for call recordings; `None` is the default folder (FR-26.19). Read-only here:
    /// only `recording_folder_choose` changes it, so a script in the page cannot point
    /// recordings somewhere else.
    pub recording_folder: Option<String>,
    /// "Ask before each recording" (FR-26.32).
    pub recording_ask_before_start: bool,
    /// The one-time consent notice was confirmed (FR-26.33).
    pub recording_notice_confirmed: bool,
    /// Emoji skin tone, 0 none or 1 … 5 (spec 27 FR-27.11).
    pub emoji_skin_tone: u8,
}

impl Settings {
    /// UI view of the stored record (1b fields such as overlay stay in the store only).
    pub fn from_store(s: &store::Settings) -> Self {
        Self {
            wizard_completed: s.wizard_completed,
            theme: match s.theme {
                store::ThemePreference::System => Theme::System,
                store::ThemePreference::Dark => Theme::Dark,
                store::ThemePreference::Light => Theme::Light,
            },
            language: s.language.as_deref().and_then(Language::from_code),
            talk_mode: match s.talk_mode {
                store::TalkMode::VoiceActivation => TalkMode::VoiceActivation,
                store::TalkMode::PushToTalk => TalkMode::PushToTalk,
                store::TalkMode::Continuous => TalkMode::Continuous,
            },
            voice_activation: match s.voice_activation {
                store::VoiceActivation::Automatic => VoiceActivation::Automatic,
                store::VoiceActivation::Manual => VoiceActivation::Manual,
            },
            voice_threshold_dbfs: s.voice_threshold_dbfs,
            ptt_key: s.ptt_key.clone(),
            allow_mouse_buttons: s.allow_mouse_buttons,
            ptt_compatibility_mode: s.ptt_compatibility_mode,
            global_hotkeys: s.global_hotkeys,
            hotkeys: s.hotkeys.iter().cloned().map(Into::into).collect(),
            input_device: s.input_device.clone(),
            output_device: s.output_device.clone(),
            noise_suppression: s.noise_suppression,
            noise_suppression_backend: match s.noise_suppression_backend {
                store::NoiseBackend::Light => NoiseBackend::Light,
                store::NoiseBackend::Standard => NoiseBackend::Standard,
                store::NoiseBackend::Advanced => NoiseBackend::Advanced,
            },
            echo_cancellation: s.echo_cancellation,
            system_echo_reference: s.system_echo_reference,
            auto_gain: s.auto_gain,
            input_gain_percent: s.input_gain_percent,
            output_volume_percent: s.output_volume_percent,
            music_quality: s.music_quality,
            low_latency: s.low_latency,
            bitrate_kbps: s.bitrate_kbps,
            video_ducking: s.video_ducking,
            video_ducking_percent: s.video_ducking_percent,
            listen_ducking_percent: s.listen_ducking_percent,
            other_apps_ducking: s.other_apps_ducking,
            other_apps_ducking_percent: s.other_apps_ducking_percent,
            other_apps_ducking_self: s.other_apps_ducking_self,
            other_apps_ducking_exclusions: s.other_apps_ducking_exclusions.clone(),
            read_aloud: (&s.read_aloud).into(),
            sound_theme: s.sounds.theme.into(),
            notification_volume: s.sounds.volume_percent,
            sound_pack: s.sounds.pack.clone(),
            sound_fallback_pack: s.sounds.fallback_pack.clone(),
            custom_sounds: s.sounds.custom.iter().map(Into::into).collect(),
            events: (&s.events).into(),
            keep_activity_history: s.keep_activity_history,
            close_behaviour: match s.close_behaviour {
                store::CloseBehaviour::Ask => CloseBehaviour::Ask,
                store::CloseBehaviour::MinimizeToTray => CloseBehaviour::MinimizeToTray,
                store::CloseBehaviour::Quit => CloseBehaviour::Quit,
            },
            chat_display: match s.chat_display {
                store::ChatDisplay::Cozy => ChatDisplay::Cozy,
                store::ChatDisplay::Compact => ChatDisplay::Compact,
            },
            log_level: match s.log_level {
                store::LogLevel::Error => LogLevel::Error,
                store::LogLevel::Warn => LogLevel::Warn,
                store::LogLevel::Info => LogLevel::Info,
                store::LogLevel::Debug => LogLevel::Debug,
            },
            log_to_disk: s.log_to_disk,
            durable_saves: s.durable_saves,
            send_default_avatar: s.send_default_avatar,
            autostart: s.autostart,
            start_minimized: s.start_minimized,
            remote_control: s.remote_control,
            remote_control_microphone: s.remote_control_microphone,
            remote_talk_limit_secs: s.remote_talk_limit_secs,
            remote_control_notice: s.remote_control_notice,
            connect_muted: s.connect_muted,
            link_previews: s.link_previews,
            link_previews_on_disk: s.link_previews_on_disk,
            preview_cache_days: s.preview_cache_days,
            history_max_age_days: s.history_max_age_days,
            now_playing: s.now_playing,
            now_gaming: s.now_gaming,
            history_sharing: s.history_sharing,
            keyboard_hints: s.keyboard_hints,
            announcements: s.announcements,
            skip_links: s.skip_links,
            offer_full_images: s.offer_full_images,
            load_full_images: s.load_full_images,
            positional: PositionalSettings {
                enabled: s.positional.enabled,
                min_distance: s.positional.min_distance,
                max_distance: s.positional.max_distance,
                viewer_orientation: s.positional.viewer_orientation.into(),
            },
            max_connected_servers: s.max_connected_servers,
            plugins_updates: s.plugins_updates.into(),
            plugins_all_off: s.plugins_all_off,
            plugins_badge_plugin: s.plugins_badge_plugin.clone(),
            plugins_mirror_url: s.plugins_mirror_url.clone(),
            plugin_registry_cache: s.plugin_registry_cache,
            developer_mode: s.developer_mode,
            mumble_plugins_allowed: s.mumble_plugins_allowed,
            app_theme_id: s.app_theme_id.clone(),
            custom_themes: s
                .custom_themes
                .iter()
                .map(|t| ThemeRecord {
                    id: t.id.clone(),
                    name: t.name.clone(),
                    colors: t.colors.clone(),
                    colors_dark: t.colors_dark.clone(),
                    colors_light: t.colors_light.clone(),
                    light_generated: t.light_generated,
                    dark_generated: t.dark_generated,
                })
                .collect(),
            visual_effects: s.visual_effects,
            hide_empty_channels: s.hide_empty_channels,
            talking_first: s.talking_first,
            show_weak_connection_icon: s.show_weak_connection_icon,
            allow_direct_connections: s.allow_direct_connections.into(),
            p2p_mode: s.p2p_mode.into(),
            update_check: s.update_check.into(),
            update_auto_download: s.update_auto_download,
            update_interval_hours: s.update_interval_hours,
            update_channel: effective_update_channel(s.update_channel, crate::version::DISPLAY),
            update_skipped: s.update_skipped.clone(),
            appimage_menu_entry: s.appimage_menu_entry.into(),
            window_overlay_notice_shown: s.window_overlay_notice_shown,
            whats_new_auto: s.whats_new_auto,
            whats_new_seen: s.whats_new_seen.clone(),
            telemetry_install: s.telemetry_install,
            telemetry_metrics: s.telemetry_metrics,
            telemetry_asked: s.telemetry_asked,
            setup_preset: s.setup_preset.map(Into::into),
            private_messages: (&s.private_messages).into(),
            blocked_messages: s.blocked_messages.into(),
            forget_local_mutes_on_start: s.forget_local_mutes_on_start,
            files_receive: s.files_receive,
            files_max_size: s.files_max_size.into(),
            files_save_folder: s.files_save_folder.clone(),
            screen_resolution: s.screen_resolution.into(),
            screen_fps: s.screen_fps.into(),
            screen_optimize: s.screen_optimize.into(),
            screen_codec: s.screen_codec.into(),
            screen_upload_limit: s.screen_upload_limit.into(),
            screen_ask_each_time: s.screen_ask_each_time,
            screen_sound: s.screen_sound,
            screen_use_gpu: s.screen_use_gpu,
            camera_device_id: s.camera_device_id.clone(),
            camera_send_quality: s.camera_send_quality.into(),
            camera_mirror_self: s.camera_mirror_self,
            camera_default_background: s.camera_default_background.clone().into(),
            camera_blur_strength: s.camera_blur_strength,
            camera_effect_quality: s.camera_effect_quality.into(),
            camera_off_on_lock: s.camera_off_on_lock,
            camera_show: s.camera_show.into(),
            camera_data_saver: s.camera_data_saver,
            camera_reduce_motion: s.camera_reduce_motion.into(),
            camera_strip_position: s.camera_strip_position.into(),
            camera_hotkey: s.camera_hotkey.clone(),
            recording_mode: s.recording_mode.into(),
            recording_format: s.recording_format.into(),
            recording_folder: s.recording_folder.clone(),
            recording_ask_before_start: s.recording_ask_before_start,
            recording_notice_confirmed: s.recording_notice_confirmed,
            emoji_skin_tone: s.emoji_skin_tone,
        }
    }

    /// Applies this UI record onto `base`, keeping the fields the UI does not edit.
    pub fn to_store(&self, base: &store::Settings) -> store::Settings {
        let mut s = base.clone();
        s.wizard_completed = self.wizard_completed;
        s.theme = match self.theme {
            Theme::System => store::ThemePreference::System,
            Theme::Dark => store::ThemePreference::Dark,
            Theme::Light => store::ThemePreference::Light,
        };
        s.language = self.language.map(|l| l.code().to_owned());
        s.talk_mode = match self.talk_mode {
            TalkMode::VoiceActivation => store::TalkMode::VoiceActivation,
            TalkMode::PushToTalk => store::TalkMode::PushToTalk,
            TalkMode::Continuous => store::TalkMode::Continuous,
        };
        s.voice_activation = match self.voice_activation {
            VoiceActivation::Automatic => store::VoiceActivation::Automatic,
            VoiceActivation::Manual => store::VoiceActivation::Manual,
        };
        s.voice_threshold_dbfs = self.voice_threshold_dbfs.clamp(-60, 0);
        s.ptt_key = self.ptt_key.clone().filter(|k| !k.is_empty());
        s.allow_mouse_buttons = self.allow_mouse_buttons;
        s.ptt_compatibility_mode = self.ptt_compatibility_mode;
        s.global_hotkeys = self.global_hotkeys;
        s.hotkeys = self.hotkeys.iter().cloned().map(Into::into).collect();
        s.input_device = self.input_device.clone().filter(|d| !d.is_empty());
        s.output_device = self.output_device.clone().filter(|d| !d.is_empty());
        s.noise_suppression = self.noise_suppression;
        s.noise_suppression_backend = match self.noise_suppression_backend {
            NoiseBackend::Light => store::NoiseBackend::Light,
            NoiseBackend::Standard => store::NoiseBackend::Standard,
            NoiseBackend::Advanced => store::NoiseBackend::Advanced,
        };
        s.echo_cancellation = self.echo_cancellation;
        s.system_echo_reference = self.system_echo_reference;
        s.auto_gain = self.auto_gain;
        s.input_gain_percent = self.input_gain_percent.min(200);
        s.output_volume_percent = self.output_volume_percent.min(100);
        s.music_quality = self.music_quality;
        s.low_latency = self.low_latency;
        s.bitrate_kbps = self.bitrate_kbps;
        s.video_ducking = self.video_ducking;
        s.video_ducking_percent = self.video_ducking_percent.clamp(
            store::MIN_VIDEO_DUCKING_PERCENT,
            store::MAX_VIDEO_DUCKING_PERCENT,
        );
        s.listen_ducking_percent = self.listen_ducking_percent.clamp(
            store::MIN_VIDEO_DUCKING_PERCENT,
            store::MAX_VIDEO_DUCKING_PERCENT,
        );
        s.other_apps_ducking = self.other_apps_ducking;
        s.other_apps_ducking_percent = self.other_apps_ducking_percent.clamp(
            store::MIN_VIDEO_DUCKING_PERCENT,
            store::MAX_VIDEO_DUCKING_PERCENT,
        );
        s.other_apps_ducking_self = self.other_apps_ducking_self;
        s.other_apps_ducking_exclusions =
            store::normalize_app_exclusions(self.other_apps_ducking_exclusions.clone());
        s.read_aloud = self.read_aloud.to_store(&s.read_aloud);
        s.sounds.theme = self.sound_theme.into();
        s.sounds.volume_percent = self.notification_volume.min(100);
        s.sounds.pack.clone_from(&self.sound_pack);
        s.sounds.fallback_pack.clone_from(&self.sound_fallback_pack);
        s.events = self.events.into();
        s.keep_activity_history = self.keep_activity_history;
        s.close_behaviour = match self.close_behaviour {
            CloseBehaviour::Ask => store::CloseBehaviour::Ask,
            CloseBehaviour::MinimizeToTray => store::CloseBehaviour::MinimizeToTray,
            CloseBehaviour::Quit => store::CloseBehaviour::Quit,
        };
        s.chat_display = match self.chat_display {
            ChatDisplay::Cozy => store::ChatDisplay::Cozy,
            ChatDisplay::Compact => store::ChatDisplay::Compact,
        };
        s.log_level = match self.log_level {
            LogLevel::Error => store::LogLevel::Error,
            LogLevel::Warn => store::LogLevel::Warn,
            LogLevel::Info => store::LogLevel::Info,
            LogLevel::Debug => store::LogLevel::Debug,
        };
        s.log_to_disk = self.log_to_disk;
        s.durable_saves = self.durable_saves;
        s.send_default_avatar = self.send_default_avatar;
        s.autostart = self.autostart;
        s.start_minimized = self.start_minimized;
        s.remote_control = self.remote_control;
        s.remote_control_microphone = self.remote_control_microphone;
        // Only the offered choices; there is no "never" (FR-23.29).
        s.remote_talk_limit_secs =
            if crate::remote_control::TALK_LIMITS_SECS.contains(&self.remote_talk_limit_secs) {
                self.remote_talk_limit_secs
            } else {
                crate::remote_control::DEFAULT_TALK_LIMIT_SECS
            };
        s.remote_control_notice = self.remote_control_notice;
        s.connect_muted = self.connect_muted;
        s.link_previews = self.link_previews;
        s.link_previews_on_disk = self.link_previews_on_disk;
        // 0 days would make every entry expire at once; treat it as 1.
        s.preview_cache_days = self.preview_cache_days.map(|d| d.max(1));
        s.history_max_age_days = self.history_max_age_days.map(|d| d.max(1));
        s.now_playing = self.now_playing;
        s.now_gaming = self.now_gaming;
        s.history_sharing = self.history_sharing;
        s.keyboard_hints = self.keyboard_hints;
        s.announcements = self.announcements;
        s.skip_links = self.skip_links;
        s.offer_full_images = self.offer_full_images;
        s.load_full_images = self.load_full_images;
        s.positional = positional_to_store(&self.positional);
        s.max_connected_servers = self.max_connected_servers.clamp(
            store::MIN_MAX_CONNECTED_SERVERS,
            store::MAX_MAX_CONNECTED_SERVERS,
        );
        s.app_theme_id = if self.app_theme_id.trim().is_empty() {
            store::DEFAULT_APP_THEME_ID.to_owned()
        } else {
            self.app_theme_id.clone()
        };
        s.custom_themes = self.custom_themes.iter().map(theme_to_store).collect();
        s.visual_effects = self.visual_effects;
        s.hide_empty_channels = self.hide_empty_channels;
        s.talking_first = self.talking_first;
        s.show_weak_connection_icon = self.show_weak_connection_icon;
        s.allow_direct_connections = self.allow_direct_connections.into();
        s.p2p_mode = self.p2p_mode.into();
        s.update_check = self.update_check.into();
        s.update_auto_download = self.update_auto_download;
        s.update_interval_hours = self.update_interval_hours.clamp(
            store::MIN_UPDATE_INTERVAL_HOURS,
            store::MAX_UPDATE_INTERVAL_HOURS,
        );
        // Only a real change pins the channel: saving any other setting must leave it
        // following the installed version.
        if self.update_channel
            != effective_update_channel(s.update_channel, crate::version::DISPLAY)
        {
            s.update_channel = Some(self.update_channel.into());
        }
        s.update_skipped.clone_from(&self.update_skipped);
        s.plugins_updates = self.plugins_updates.into();
        s.plugins_all_off = self.plugins_all_off;
        s.plugins_badge_plugin
            .clone_from(&self.plugins_badge_plugin);
        s.plugins_mirror_url.clone_from(&self.plugins_mirror_url);
        s.plugin_registry_cache = self.plugin_registry_cache;
        s.developer_mode = self.developer_mode;
        s.mumble_plugins_allowed = self.mumble_plugins_allowed;
        s.appimage_menu_entry = self.appimage_menu_entry.into();
        s.window_overlay_notice_shown = self.window_overlay_notice_shown;
        s.whats_new_auto = self.whats_new_auto;
        s.whats_new_seen.clone_from(&self.whats_new_seen);
        s.telemetry_install = self.telemetry_install;
        s.telemetry_metrics = self.telemetry_metrics;
        s.telemetry_asked = self.telemetry_asked;
        s.setup_preset = self.setup_preset.map(Into::into);
        s.private_messages = (&self.private_messages).into();
        s.blocked_messages = self.blocked_messages.into();
        s.forget_local_mutes_on_start = self.forget_local_mutes_on_start;
        s.files_receive = self.files_receive;
        s.files_max_size = self.files_max_size.into();
        // `files_save_folder` keeps the stored value: only `files_save_folder_choose` (a Rust-side
        // folder dialog) changes it, so a script in the page cannot redirect downloads.
        s.screen_resolution = self.screen_resolution.into();
        s.screen_fps = self.screen_fps.into();
        s.screen_optimize = self.screen_optimize.into();
        s.screen_codec = self.screen_codec.into();
        s.screen_upload_limit = self.screen_upload_limit.into();
        s.screen_ask_each_time = self.screen_ask_each_time;
        s.screen_sound = self.screen_sound;
        s.screen_use_gpu = self.screen_use_gpu;
        s.camera_device_id = self.camera_device_id.clone().filter(|id| !id.is_empty());
        s.camera_send_quality = self.camera_send_quality.into();
        s.camera_mirror_self = self.camera_mirror_self;
        s.camera_default_background = self.camera_default_background.clone().into();
        s.camera_blur_strength = self
            .camera_blur_strength
            .min(store::MAX_CAMERA_BLUR_STRENGTH);
        s.camera_effect_quality = self.camera_effect_quality.into();
        s.camera_off_on_lock = self.camera_off_on_lock;
        s.camera_show = self.camera_show.into();
        s.camera_data_saver = self.camera_data_saver;
        s.camera_reduce_motion = self.camera_reduce_motion.into();
        s.camera_strip_position = self.camera_strip_position.into();
        s.camera_hotkey = self.camera_hotkey.clone().filter(|key| !key.is_empty());
        s.recording_mode = self.recording_mode.into();
        s.recording_format = self.recording_format.into();
        s.recording_ask_before_start = self.recording_ask_before_start;
        s.recording_notice_confirmed = self.recording_notice_confirmed;
        s.emoji_skin_tone = self.emoji_skin_tone.min(5);
        s
    }
}

impl From<store::Consent> for Consent {
    fn from(c: store::Consent) -> Self {
        match c {
            store::Consent::Unset => Self::Unset,
            store::Consent::Yes => Self::Yes,
            store::Consent::No => Self::No,
        }
    }
}

impl From<Consent> for store::Consent {
    fn from(c: Consent) -> Self {
        match c {
            Consent::Unset => Self::Unset,
            Consent::Yes => Self::Yes,
            Consent::No => Self::No,
        }
    }
}

/// Keeps only real colour values: themes come from chat messages too (FR-2.16).
fn theme_to_store(t: &ThemeRecord) -> store::Theme {
    let is_hex_colour = |v: &str| {
        v.len() == 7 && v.starts_with('#') && v[1..].bytes().all(|b| b.is_ascii_hexdigit())
    };
    let only_colours = |colours: &BTreeMap<String, String>| {
        colours
            .iter()
            .filter(|(_, v)| is_hex_colour(v))
            .map(|(k, v)| (k.clone(), v.to_ascii_lowercase()))
            .collect()
    };
    store::Theme {
        id: t.id.clone(),
        name: t.name.clone(),
        colors: only_colours(&t.colors),
        colors_dark: only_colours(&t.colors_dark),
        colors_light: only_colours(&t.colors_light),
        light_generated: t.light_generated,
        dark_generated: t.dark_generated,
    }
}

/// Validated distances: finite, `0 ≤ min < max ≤ 1000` m.
fn positional_to_store(p: &PositionalSettings) -> store::PositionalSettings {
    let defaults = store::PositionalSettings::default();
    let finite = |v: f32, default: f32| if v.is_finite() { v } else { default };
    let min = finite(p.min_distance, defaults.min_distance).clamp(0.0, MAX_DISTANCE_M - 1.0);
    let max = finite(p.max_distance, defaults.max_distance).clamp(min + 1.0, MAX_DISTANCE_M);
    store::PositionalSettings {
        enabled: p.enabled,
        min_distance: min,
        max_distance: max,
        viewer_orientation: p.viewer_orientation.into(),
    }
}

/// Log file detail for a stored setting.
pub fn diag_level(level: store::LogLevel) -> diag::LogLevel {
    match level {
        store::LogLevel::Error => diag::LogLevel::Error,
        store::LogLevel::Warn => diag::LogLevel::Warn,
        store::LogLevel::Info => diag::LogLevel::Info,
        store::LogLevel::Debug => diag::LogLevel::Debug,
    }
}

/// The push-to-talk key to register: only in push-to-talk mode.
pub fn active_ptt_key(s: &store::Settings) -> Option<String> {
    match s.talk_mode {
        store::TalkMode::PushToTalk => s.ptt_key.clone(),
        store::TalkMode::VoiceActivation | store::TalkMode::Continuous => None,
    }
}

/// What the app shell has to update after a settings change; the engine applies the rest.
#[derive(Debug, Default, PartialEq, Eq)]
struct ShellChanges {
    update_check: bool,
    logging: bool,
    mouse_buttons: bool,
    /// The push-to-talk key to register changed, or the mouse buttons it may use.
    ptt: bool,
    hotkeys: bool,
    language: bool,
    p2p_mode: bool,
    developer_mode: bool,
}

impl ShellChanges {
    fn between(previous: &store::Settings, stored: &store::Settings) -> Self {
        let mouse_buttons = stored.allow_mouse_buttons != previous.allow_mouse_buttons;
        Self {
            update_check: stored.update_check != previous.update_check,
            logging: stored.log_level != previous.log_level
                || stored.log_to_disk != previous.log_to_disk,
            mouse_buttons,
            ptt: mouse_buttons || active_ptt_key(stored) != active_ptt_key(previous),
            hotkeys: stored.hotkeys != previous.hotkeys
                || stored.global_hotkeys != previous.global_hotkeys
                || stored.camera_hotkey != previous.camera_hotkey,
            language: stored.language != previous.language,
            p2p_mode: stored.p2p_mode != previous.p2p_mode,
            developer_mode: stored.developer_mode != previous.developer_mode,
        }
    }
}

/// (Re)binds the global push-to-talk key in the background (FR-1.21).
pub fn configure_ptt(app: &AppHandle, key: Option<String>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(reason) = crate::ptt::configure(&app, key.as_deref()).await {
            tracing::warn!(?reason, "push-to-talk key could not be registered");
        }
    });
}

#[tauri::command]
pub fn settings_get(engine: State<'_, Engine>) -> ApiResult<Settings> {
    Ok(Settings::from_store(&engine.settings()?))
}

/// The values a fresh install starts with. Settings marks what differs from them as changed and
/// "Reset section" goes back to them (#161).
#[tauri::command]
pub fn settings_default() -> Settings {
    Settings::from_store(&store::Settings::default())
}

/// The one-time "window overlay is gone" notice is due for users who had it switched on.
fn window_overlay_notice_due(settings: &store::Settings) -> bool {
    settings.legacy_window_overlay_enabled && !settings.window_overlay_notice_shown
}

/// Whether the one-time notice about the removed window overlay still has to be shown.
#[tauri::command]
pub fn window_overlay_notice_pending(engine: State<'_, Engine>) -> ApiResult<bool> {
    Ok(window_overlay_notice_due(&engine.settings()?))
}

/// Marks the notice as shown so it never comes back.
#[tauri::command]
pub async fn window_overlay_notice_dismiss(engine: State<'_, Engine>) -> ApiResult<()> {
    let mut settings = engine.settings()?;
    settings.window_overlay_notice_shown = true;
    engine.update_settings(settings).await?;
    Ok(())
}

/// Whether the user still has to be told that their saved audio device was reset to the system
/// default because it could not be matched to the new device list (issue #183).
#[tauri::command]
pub fn audio_device_notice_pending(engine: State<'_, Engine>) -> ApiResult<bool> {
    Ok(engine.settings()?.audio_device_notice)
}

/// Marks the audio device notice as shown so it never comes back.
#[tauri::command]
pub async fn audio_device_notice_dismiss(engine: State<'_, Engine>) -> ApiResult<()> {
    let mut settings = engine.settings()?;
    settings.audio_device_notice = false;
    engine.update_settings(settings).await?;
    Ok(())
}

/// Replaces the whole record and applies changes immediately; returns the stored record.
#[tauri::command]
pub async fn settings_update(
    app: AppHandle,
    engine: State<'_, Engine>,
    settings: Settings,
) -> ApiResult<Settings> {
    let previous = engine.settings()?;
    // The OS entry first: if it cannot be changed, the stored choice must not claim otherwise.
    if settings.autostart != previous.autostart
        && let Err(e) = crate::autostart::apply(&app, settings.autostart)
    {
        tracing::warn!(error = %e, "changing the autostart entry failed");
        return Err(ApiError::new(ErrorCode::Internal, e.to_string()));
    }
    let stored = engine.update_settings(settings.to_store(&previous)).await?;
    let changed = ShellChanges::between(&previous, &stored);
    if changed.update_check
        && let Some(companions) = app.try_state::<crate::companion::CompanionUpdates>()
    {
        // Off: companion checks stop at once and their hints disappear (FR-18.25).
        let companions = companions.inner().clone();
        let consent = stored.update_check;
        tauri::async_runtime::spawn(async move {
            companions.consent_changed(consent).await;
        });
    }
    if changed.logging {
        let logs_dir = crate::portable::log_dir(&app)
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        if let Err(e) = diag::set_disk_logging(
            stored.log_to_disk,
            &logs_dir,
            diag_level(stored.log_level),
            7,
        ) {
            tracing::warn!(error = %e, "changing the log settings failed");
        }
    }
    if changed.mouse_buttons {
        crate::ptt::set_evdev_mouse_allowed(stored.allow_mouse_buttons);
    }
    if changed.ptt {
        configure_ptt(&app, active_ptt_key(&stored));
    }
    if changed.hotkeys {
        super::hotkeys::configure(&app, &stored);
    }
    if changed.language {
        crate::tray::language_changed(&app);
    }
    if changed.p2p_mode {
        crate::plugins::refresh_all_relay_availability(&app);
    }
    if changed.developer_mode {
        crate::plugins::developer_mode_changed(&app, stored.developer_mode);
    }
    crate::remote_control::settings_changed(&app, &stored);
    Ok(Settings::from_store(&stored))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_updates_only_what_a_settings_change_touches() {
        let previous = store::Settings {
            talk_mode: store::TalkMode::VoiceActivation,
            ptt_key: Some("F5".into()),
            ..store::Settings::default()
        };
        let changes = |edit: fn(&mut store::Settings)| {
            let mut stored = previous.clone();
            edit(&mut stored);
            ShellChanges::between(&previous, &stored)
        };
        assert_eq!(changes(|_| {}), ShellChanges::default());
        // The key only counts in push-to-talk mode.
        assert_eq!(
            changes(|s| s.ptt_key = Some("F6".into())),
            ShellChanges::default()
        );
        assert_eq!(
            changes(|s| s.talk_mode = store::TalkMode::PushToTalk),
            ShellChanges {
                ptt: true,
                ..Default::default()
            }
        );
        assert_eq!(
            changes(|s| s.allow_mouse_buttons = !s.allow_mouse_buttons),
            ShellChanges {
                mouse_buttons: true,
                ptt: true,
                ..Default::default()
            }
        );
        for edit in [
            (|s: &mut store::Settings| s.global_hotkeys = !s.global_hotkeys) as fn(&mut _),
            |s| s.hotkeys.clear(),
            |s| s.camera_hotkey = Some("Ctrl+K".into()),
        ] {
            let mut stored = previous.clone();
            stored.hotkeys = vec![store::Hotkey {
                key: "F8".into(),
                action: store::HotkeyAction::ToggleMute,
            }];
            let mut before = previous.clone();
            before.hotkeys = stored.hotkeys.clone();
            edit(&mut stored);
            assert_eq!(
                ShellChanges::between(&before, &stored),
                ShellChanges {
                    hotkeys: true,
                    ..Default::default()
                }
            );
        }
        assert_eq!(
            changes(|s| s.log_to_disk = !s.log_to_disk),
            ShellChanges {
                logging: true,
                ..Default::default()
            }
        );
        assert_eq!(
            changes(|s| s.log_level = store::LogLevel::Debug).logging,
            previous.log_level != store::LogLevel::Debug
        );
        let all = changes(|s| {
            s.update_check = store::Consent::No;
            s.language = Some("de".into());
            s.p2p_mode = store::P2pMode::DirectOnly;
            s.developer_mode = !s.developer_mode;
        });
        assert_eq!(
            all,
            ShellChanges {
                update_check: true,
                language: true,
                p2p_mode: true,
                developer_mode: true,
                ..Default::default()
            }
        );
    }

    #[test]
    fn the_remote_talk_limit_only_takes_the_offered_choices() {
        let base = store::Settings::default();
        let mut ui = Settings::from_store(&base);
        assert!(!ui.remote_control && !ui.remote_control_microphone);
        ui.remote_talk_limit_secs = 300;
        assert_eq!(ui.to_store(&base).remote_talk_limit_secs, 300);
        ui.remote_talk_limit_secs = 0;
        assert_eq!(
            ui.to_store(&base).remote_talk_limit_secs,
            120,
            "no \"never\""
        );
    }

    #[test]
    fn default_settings_match_a_fresh_store() {
        let defaults = settings_default();
        assert!(!defaults.wizard_completed);
        assert_eq!(defaults.setup_preset, None);
        assert!(defaults.link_previews);
    }

    #[test]
    fn every_language_code_round_trips_through_the_store() {
        let base = store::Settings::default();
        for language in Language::ALL {
            let stored = Settings {
                language: Some(language),
                ..Settings::from_store(&base)
            }
            .to_store(&base);
            assert_eq!(stored.language.as_deref(), Some(language.code()));
            assert_eq!(Settings::from_store(&stored).language, Some(language));
            let json = serde_json::to_string(&language).expect("serialise language");
            assert_eq!(json, format!("\"{}\"", language.code()));
        }
    }

    #[test]
    fn round_trip_keeps_stage_1b_fields() {
        let base = store::Settings {
            enabled_plugins: vec!["gtav".into()],
            language: Some("de".into()),
            ..Default::default()
        };

        let mut ui = Settings::from_store(&base);
        assert_eq!(ui.language, Some(Language::De));
        assert!(!ui.wizard_completed);
        assert_eq!(ui.log_level, LogLevel::Info);
        assert!(ui.send_default_avatar);
        assert_eq!(
            ui.events.message.with,
            super::super::events::NotifyWith::Both
        );
        assert!(!ui.events.message.system);
        assert_eq!(
            ui.events.self_mute.with,
            super::super::events::NotifyWith::Sound
        );
        assert_eq!(ui.notification_volume, 100);
        assert!(!ui.keep_activity_history);
        assert_eq!(ui.sound_theme, SoundTheme::Rich);

        ui.wizard_completed = true;
        ui.talk_mode = TalkMode::PushToTalk;
        ui.ptt_key = Some("Ctrl+A".into());
        ui.voice_activation = VoiceActivation::Manual;
        ui.voice_threshold_dbfs = -25;
        ui.events.channel_joins.with = super::super::events::NotifyWith::Notification;
        ui.events.hang_up.with = super::super::events::NotifyWith::Off;
        ui.events.quit.system = true;
        assert_eq!(ui.sound_pack.as_deref(), Some(store::DEFAULT_SOUND_PACK));
        assert!(ui.custom_sounds.is_empty());
        ui.notification_volume = 140;
        ui.sound_theme = SoundTheme::Classic;
        ui.sound_pack = Some("calm".into());
        ui.sound_fallback_pack = Some("lo-fi".into());
        ui.log_level = LogLevel::Debug;
        assert!(ui.log_to_disk && ui.durable_saves);
        assert!(ui.link_previews_on_disk && ui.plugin_registry_cache);
        ui.log_to_disk = false;
        ui.durable_saves = false;
        ui.link_previews_on_disk = false;
        ui.plugin_registry_cache = false;
        ui.input_device = Some(String::new());
        ui.send_default_avatar = false;
        ui.ptt_compatibility_mode = true;
        ui.autostart = true;
        ui.start_minimized = false;
        ui.connect_muted = false;
        ui.link_previews = false;
        assert_eq!(ui.preview_cache_days, Some(7));
        assert_eq!(ui.history_max_age_days, None);
        ui.preview_cache_days = Some(14);
        ui.history_max_age_days = Some(30);
        ui.now_playing = true;
        ui.now_gaming = true;
        assert!(ui.history_sharing, "history sharing is on by default");
        ui.history_sharing = false;
        assert!(ui.keyboard_hints && ui.announcements && ui.skip_links);
        ui.skip_links = false;
        assert!(ui.offer_full_images && ui.load_full_images);
        ui.offer_full_images = false;
        ui.load_full_images = false;
        ui.chat_display = ChatDisplay::Compact;
        let stored = ui.to_store(&base);
        assert_eq!(stored.chat_display, store::ChatDisplay::Compact);
        assert!(!stored.send_default_avatar);
        assert!(stored.ptt_compatibility_mode);
        assert!(stored.autostart && !stored.start_minimized);
        assert!(!stored.connect_muted);
        assert!(!stored.link_previews);
        assert!(!stored.log_to_disk && !stored.durable_saves);
        assert!(!stored.link_previews_on_disk && !stored.plugin_registry_cache);
        assert_eq!(stored.preview_cache_days, Some(14));
        assert_eq!(stored.history_max_age_days, Some(30));
        assert!(stored.now_playing);
        assert!(stored.now_gaming);
        assert!(!stored.history_sharing);
        assert!(stored.keyboard_hints && stored.announcements && !stored.skip_links);
        assert!(!stored.offer_full_images && !stored.load_full_images);
        assert_eq!(stored.voice_activation, store::VoiceActivation::Manual);
        assert_eq!(stored.voice_threshold_dbfs, -25);
        let too_loud = Settings {
            voice_threshold_dbfs: 12,
            ..ui.clone()
        };
        assert_eq!(too_loud.to_store(&base).voice_threshold_dbfs, 0);
        assert_eq!(stored.enabled_plugins, ["gtav"]);
        assert!(stored.wizard_completed);
        assert_eq!(
            stored.events.channel_joins.with,
            store::NotifyWith::Notification
        );
        assert_eq!(stored.events.hang_up.with, store::NotifyWith::Off);
        assert!(stored.events.quit.system && !stored.events.kicked.system);
        assert_eq!(stored.sounds.theme, store::SoundTheme::Classic);
        assert_eq!(stored.sounds.volume_percent, 100, "clamped");
        assert_eq!(stored.sounds.pack.as_deref(), Some("calm"));
        assert_eq!(stored.sounds.fallback_pack.as_deref(), Some("lo-fi"));
        assert_eq!(stored.log_level, store::LogLevel::Debug);
        assert_eq!(
            stored.input_device, None,
            "empty device id means OS default"
        );
        assert_eq!(active_ptt_key(&stored).as_deref(), Some("Ctrl+A"));

        let mut back = Settings::from_store(&stored);
        back.input_device = Some(String::new());
        ui.notification_volume = 100;
        assert_eq!(back, ui);
    }

    #[test]
    fn ptt_key_only_active_in_push_to_talk() {
        let mut s = store::Settings {
            ptt_key: Some("F13".into()),
            ..store::Settings::default()
        };
        assert_eq!(active_ptt_key(&s), None);
        s.talk_mode = store::TalkMode::PushToTalk;
        assert_eq!(active_ptt_key(&s).as_deref(), Some("F13"));
        s.talk_mode = store::TalkMode::Continuous;
        assert_eq!(active_ptt_key(&s), None);
    }

    #[test]
    fn continuous_talk_mode_round_trips() {
        let base = store::Settings::default();
        let mut ui = Settings::from_store(&base);
        ui.talk_mode = TalkMode::Continuous;
        let stored = ui.to_store(&base);
        assert_eq!(stored.talk_mode, store::TalkMode::Continuous);
        assert_eq!(
            Settings::from_store(&stored).talk_mode,
            TalkMode::Continuous
        );
    }

    #[test]
    fn unknown_language_follows_os() {
        let s = store::Settings {
            language: Some("th".into()),
            ..store::Settings::default()
        };
        assert_eq!(Settings::from_store(&s).language, None);
    }

    #[test]
    fn positional_distances_are_kept_valid() {
        let base = store::Settings::default();
        let mut ui = Settings::from_store(&base);
        assert!(!ui.positional.enabled);
        assert_eq!(
            (ui.positional.min_distance, ui.positional.max_distance),
            (1.0, 15.0)
        );
        ui.positional = PositionalSettings {
            enabled: true,
            min_distance: 5.0,
            max_distance: 2.0,
            viewer_orientation: ViewerOrientation::NorthUp,
        };
        let stored = ui.to_store(&base).positional;
        assert!(stored.enabled);
        assert_eq!((stored.min_distance, stored.max_distance), (5.0, 6.0));
        assert_eq!(stored.viewer_orientation, store::ViewerOrientation::NorthUp);
        ui.positional.min_distance = f32::NAN;
        ui.positional.max_distance = 1e9;
        let stored = ui.to_store(&base).positional;
        assert_eq!(
            (stored.min_distance, stored.max_distance),
            (1.0, MAX_DISTANCE_M)
        );
    }

    #[test]
    fn zero_day_limits_are_raised_to_one_day() {
        let base = store::Settings::default();
        let mut ui = Settings::from_store(&base);
        ui.preview_cache_days = Some(0);
        ui.history_max_age_days = Some(0);
        let stored = ui.to_store(&base);
        assert_eq!(stored.preview_cache_days, Some(1));
        assert_eq!(stored.history_max_age_days, Some(1));
    }

    #[test]
    fn window_overlay_notice_is_due_only_for_legacy_users_who_have_not_seen_it() {
        for (legacy, shown, due) in [
            (false, false, false),
            (false, true, false),
            (true, false, true),
            (true, true, false),
        ] {
            let settings = store::Settings {
                legacy_window_overlay_enabled: legacy,
                window_overlay_notice_shown: shown,
                ..store::Settings::default()
            };
            assert_eq!(window_overlay_notice_due(&settings), due);
        }
    }

    #[test]
    fn update_channel_is_derived_until_the_user_chooses() {
        let base = store::Settings::default();
        assert_eq!(base.update_channel, None);
        assert_eq!(
            Settings::from_store(&base).update_channel,
            effective_update_channel(None, crate::version::DISPLAY)
        );

        let unchanged = Settings::from_store(&base).to_store(&base);
        assert_eq!(unchanged.update_channel, None);

        let derived = Settings::from_store(&base).update_channel;
        let other = match derived {
            UpdateChannel::Stable => UpdateChannel::ReleaseCandidates,
            UpdateChannel::ReleaseCandidates => UpdateChannel::Stable,
        };
        let mut ui = Settings::from_store(&base);
        ui.update_channel = other;
        let stored = ui.to_store(&base);
        assert_eq!(stored.update_channel, Some(other.into()));
        assert_eq!(Settings::from_store(&stored).update_channel, other);
    }

    #[test]
    fn epic_2_fields_round_trip_with_limits() {
        let base = store::Settings::default();
        let mut ui = Settings::from_store(&base);
        assert_eq!(ui.max_connected_servers, 5);
        assert_eq!(ui.app_theme_id, "mumcord-dark");
        assert!(ui.visual_effects && ui.show_weak_connection_icon);
        assert!(!ui.hide_empty_channels && !ui.talking_first);
        assert_eq!(ui.allow_direct_connections, Consent::Unset);
        assert_eq!(ui.p2p_mode, P2pMode::RelayFirst);
        assert_eq!(ui.update_check, Consent::Unset);

        ui.max_connected_servers = 40;
        ui.app_theme_id = " ".into();
        ui.custom_themes = vec![ThemeRecord {
            id: "custom-1".into(),
            name: "Mine".into(),
            colors: BTreeMap::new(),
            colors_dark: BTreeMap::from([
                ("accent".into(), "#FF8800".into()),
                ("text".into(), "url(evil)".into()),
            ]),
            colors_light: BTreeMap::from([("text".into(), "red; x".into())]),
            light_generated: true,
            dark_generated: false,
        }];
        ui.talking_first = true;
        ui.allow_direct_connections = Consent::No;
        ui.p2p_mode = P2pMode::RelayFirst;
        ui.update_check = Consent::Yes;
        ui.window_overlay_notice_shown = true;
        assert!(ui.whats_new_auto);
        assert_eq!(ui.whats_new_seen, None);
        assert_eq!(ui.setup_preset, None);
        assert!(!ui.telemetry_install && !ui.telemetry_metrics && !ui.telemetry_asked);
        ui.whats_new_auto = false;
        ui.whats_new_seen = Some("0.4.4".into());
        ui.telemetry_install = true;
        ui.telemetry_metrics = true;
        ui.telemetry_asked = true;
        ui.setup_preset = Some(SetupPreset::Balanced);
        let stored = ui.to_store(&base);
        assert_eq!(stored.max_connected_servers, 15);
        assert_eq!(stored.app_theme_id, "mumcord-dark");
        assert_eq!(
            stored.custom_themes[0].colors_dark,
            BTreeMap::from([("accent".into(), "#ff8800".into())])
        );
        assert!(stored.custom_themes[0].colors_light.is_empty());
        assert!(stored.custom_themes[0].light_generated);

        let back = Settings::from_store(&stored);
        assert!(back.talking_first && back.window_overlay_notice_shown);
        assert!(!back.whats_new_auto);
        assert_eq!(back.whats_new_seen.as_deref(), Some("0.4.4"));
        assert!(stored.telemetry_install && stored.telemetry_metrics && stored.telemetry_asked);
        assert!(back.telemetry_install && back.telemetry_metrics && back.telemetry_asked);
        assert_eq!(stored.setup_preset, Some(store::SetupPreset::Balanced));
        assert_eq!(back.setup_preset, Some(SetupPreset::Balanced));
        assert_eq!(back.allow_direct_connections, Consent::No);
        assert_eq!(stored.p2p_mode, store::P2pMode::RelayFirst);
        assert_eq!(back.p2p_mode, P2pMode::RelayFirst);
        assert_eq!(back.update_check, Consent::Yes);
        assert_eq!(back.custom_themes[0].name, "Mine");

        ui.max_connected_servers = 0;
        assert_eq!(ui.to_store(&base).max_connected_servers, 1);
    }

    #[test]
    fn camera_settings_round_trip_with_limits() {
        let base = store::Settings::default();
        let mut ui = Settings::from_store(&base);
        assert_eq!(ui.camera_device_id, None);
        assert_eq!(ui.camera_send_quality, CameraSendQuality::Auto);
        assert!(ui.camera_mirror_self && ui.camera_off_on_lock);
        assert_eq!(ui.camera_default_background, CameraBackground::Blur);
        assert_eq!(ui.camera_blur_strength, 50);
        assert_eq!(ui.camera_effect_quality, CameraEffectQuality::Auto);
        assert_eq!(ui.camera_show, CameraShow::Always);
        assert_eq!(ui.camera_reduce_motion, CameraReduceMotion::System);
        assert_eq!(ui.camera_strip_position, CameraStripPosition::Beside);

        ui.camera_device_id = Some("cam-1".into());
        ui.camera_send_quality = CameraSendQuality::P360F30;
        ui.camera_mirror_self = false;
        ui.camera_default_background = CameraBackground::Builtin { id: "beach".into() };
        ui.camera_blur_strength = 250;
        ui.camera_effect_quality = CameraEffectQuality::Light;
        ui.camera_off_on_lock = false;
        ui.camera_show = CameraShow::OnOpen;
        ui.camera_data_saver = true;
        ui.camera_reduce_motion = CameraReduceMotion::On;
        ui.camera_strip_position = CameraStripPosition::Hidden;
        ui.camera_hotkey = Some("Ctrl+Shift+V".into());
        let stored = ui.to_store(&base);
        assert_eq!(stored.camera_blur_strength, 100);
        assert_eq!(
            stored.camera_default_background,
            store::CameraBackground::Builtin("beach".into())
        );
        assert_eq!(
            stored.camera_send_quality,
            store::CameraSendQuality::P360F30
        );
        assert_eq!(stored.camera_show, store::CameraShow::OnOpen);

        let back = Settings::from_store(&stored);
        assert_eq!(back.camera_device_id.as_deref(), Some("cam-1"));
        assert_eq!(back.camera_default_background, ui.camera_default_background);
        assert_eq!(back.camera_effect_quality, CameraEffectQuality::Light);
        assert!(!back.camera_mirror_self && !back.camera_off_on_lock && back.camera_data_saver);
        assert_eq!(back.camera_reduce_motion, CameraReduceMotion::On);
        assert_eq!(back.camera_strip_position, CameraStripPosition::Hidden);
        assert_eq!(back.camera_hotkey.as_deref(), Some("Ctrl+Shift+V"));

        let json = serde_json::to_value(&back).expect("settings serialize");
        assert_eq!(json["cameraSendQuality"], "360p30");
        assert_eq!(json["cameraShow"], "onOpen");
        assert_eq!(
            json["cameraDefaultBackground"],
            serde_json::json!({ "kind": "builtin", "id": "beach" })
        );

        ui.camera_device_id = Some(String::new());
        ui.camera_hotkey = Some(String::new());
        let cleared = ui.to_store(&base);
        assert_eq!(cleared.camera_device_id, None);
        assert_eq!(cleared.camera_hotkey, None);
    }

    #[test]
    fn the_listen_ducking_level_round_trips_within_its_range() {
        let base = store::Settings::default();
        let mut ui = Settings::from_store(&base);
        assert_eq!(ui.listen_ducking_percent, 30);
        ui.listen_ducking_percent = 60;
        assert_eq!(ui.to_store(&base).listen_ducking_percent, 60);
        ui.listen_ducking_percent = 5;
        assert_eq!(ui.to_store(&base).listen_ducking_percent, 10);
        ui.listen_ducking_percent = 90;
        assert_eq!(ui.to_store(&base).listen_ducking_percent, 80);
    }

    #[test]
    fn other_apps_ducking_round_trips_clamped_and_normalised() {
        let base = store::Settings::default();
        let mut ui = Settings::from_store(&base);
        assert!(!ui.other_apps_ducking && !ui.other_apps_ducking_self);
        assert_eq!(ui.other_apps_ducking_percent, 30);
        ui.other_apps_ducking = true;
        ui.other_apps_ducking_self = true;
        ui.other_apps_ducking_percent = 95;
        ui.other_apps_ducking_exclusions = vec![" Spotify".into(), "spotify".into(), "OBS".into()];
        let stored = ui.to_store(&base);
        assert!(stored.other_apps_ducking && stored.other_apps_ducking_self);
        assert_eq!(stored.other_apps_ducking_percent, 80);
        assert_eq!(stored.other_apps_ducking_exclusions, ["Spotify", "OBS"]);
    }

    #[test]
    fn video_ducking_round_trips_within_its_range() {
        let base = store::Settings::default();
        let mut ui = Settings::from_store(&base);
        assert!(ui.video_ducking);
        assert_eq!(ui.video_ducking_percent, 30);
        ui.video_ducking = false;
        ui.video_ducking_percent = 60;
        let stored = ui.to_store(&base);
        assert!(!stored.video_ducking);
        assert_eq!(stored.video_ducking_percent, 60);
        ui.video_ducking_percent = 5;
        assert_eq!(ui.to_store(&base).video_ducking_percent, 10);
        ui.video_ducking_percent = 90;
        assert_eq!(ui.to_store(&base).video_ducking_percent, 80);
    }

    /// Every variant of the enums the window edits must survive a trip through the UI record.
    #[test]
    fn every_choice_round_trips_through_the_ui_record() {
        let round_trips = |s: store::Settings| {
            assert_eq!(
                Settings::from_store(&s).to_store(&store::Settings::default()),
                s
            );
        };
        for theme in [
            store::ThemePreference::System,
            store::ThemePreference::Dark,
            store::ThemePreference::Light,
        ] {
            round_trips(store::Settings {
                theme,
                ..Default::default()
            });
        }
        for voice_activation in [
            store::VoiceActivation::Automatic,
            store::VoiceActivation::Manual,
        ] {
            round_trips(store::Settings {
                voice_activation,
                ..Default::default()
            });
        }
        for noise_suppression_backend in [
            store::NoiseBackend::Light,
            store::NoiseBackend::Standard,
            store::NoiseBackend::Advanced,
        ] {
            round_trips(store::Settings {
                noise_suppression_backend,
                ..Default::default()
            });
        }
        for close_behaviour in [
            store::CloseBehaviour::Ask,
            store::CloseBehaviour::MinimizeToTray,
            store::CloseBehaviour::Quit,
        ] {
            round_trips(store::Settings {
                close_behaviour,
                ..Default::default()
            });
        }
        for chat_display in [store::ChatDisplay::Cozy, store::ChatDisplay::Compact] {
            round_trips(store::Settings {
                chat_display,
                ..Default::default()
            });
        }
        for log_level in [
            store::LogLevel::Error,
            store::LogLevel::Warn,
            store::LogLevel::Info,
            store::LogLevel::Debug,
        ] {
            round_trips(store::Settings {
                log_level,
                ..Default::default()
            });
        }
        for theme in [store::SoundTheme::Classic, store::SoundTheme::Rich] {
            round_trips(store::Settings {
                sounds: store::SoundSettings {
                    theme,
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        for viewer_orientation in [
            store::ViewerOrientation::FacingUp,
            store::ViewerOrientation::NorthUp,
        ] {
            round_trips(store::Settings {
                positional: store::PositionalSettings {
                    viewer_orientation,
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        for blocked_messages in [
            store::BlockedMessages::Collapse,
            store::BlockedMessages::Hide,
        ] {
            round_trips(store::Settings {
                blocked_messages,
                ..Default::default()
            });
        }
        for p2p_mode in [
            store::P2pMode::DirectRelay,
            store::P2pMode::RelayFirst,
            store::P2pMode::DirectOnly,
            store::P2pMode::RelayOnly,
            store::P2pMode::Off,
        ] {
            round_trips(store::Settings {
                p2p_mode,
                ..Default::default()
            });
        }
        for preset in [
            store::SetupPreset::EverythingOn,
            store::SetupPreset::Balanced,
            store::SetupPreset::MaximumPrivacy,
            store::SetupPreset::Custom,
        ] {
            round_trips(store::Settings {
                setup_preset: Some(preset),
                ..Default::default()
            });
        }
        for plugins_updates in [
            store::PluginUpdates::Auto,
            store::PluginUpdates::Notify,
            store::PluginUpdates::Off,
        ] {
            round_trips(store::Settings {
                plugins_updates,
                ..Default::default()
            });
        }
        for rule in [
            store::PmRule::Everyone,
            store::PmRule::FriendsOnly,
            store::PmRule::Nobody,
        ] {
            round_trips(store::Settings {
                private_messages: store::PrivateMessageSettings {
                    rule,
                    server_rules: BTreeMap::from([(3, rule)]),
                    ..Default::default()
                },
                ..Default::default()
            });
        }
    }

    #[test]
    fn choosing_stable_over_release_candidates_is_stored() {
        let base = store::Settings {
            update_channel: Some(store::UpdateChannel::ReleaseCandidates),
            ..Default::default()
        };
        let mut ui = Settings::from_store(&base);
        assert_eq!(ui.update_channel, UpdateChannel::ReleaseCandidates);
        ui.update_channel = UpdateChannel::Stable;
        assert_eq!(
            ui.to_store(&base).update_channel,
            Some(store::UpdateChannel::Stable)
        );
    }

    #[test]
    fn every_stored_log_level_maps_to_its_log_file_level() {
        assert_eq!(diag_level(store::LogLevel::Error), diag::LogLevel::Error);
        assert_eq!(diag_level(store::LogLevel::Warn), diag::LogLevel::Warn);
        assert_eq!(diag_level(store::LogLevel::Info), diag::LogLevel::Info);
        assert_eq!(diag_level(store::LogLevel::Debug), diag::LogLevel::Debug);
    }

    #[test]
    fn one_time_notices_stay_dismissed() {
        let t = crate::test_support::TestApp::new();
        assert_eq!(
            settings_get(t.engine()).expect("settings"),
            settings_default()
        );
        assert!(!window_overlay_notice_pending(t.engine()).expect("pending"));
        assert!(!audio_device_notice_pending(t.engine()).expect("pending"));

        let mut stored = t.engine().settings().expect("settings");
        stored.legacy_window_overlay_enabled = true;
        stored.audio_device_notice = true;
        t.block_on(t.engine().update_settings(stored))
            .expect("store");
        assert!(window_overlay_notice_pending(t.engine()).expect("pending"));
        assert!(audio_device_notice_pending(t.engine()).expect("pending"));

        t.block_on(window_overlay_notice_dismiss(t.engine()))
            .expect("dismiss overlay notice");
        t.block_on(audio_device_notice_dismiss(t.engine()))
            .expect("dismiss device notice");
        assert!(!window_overlay_notice_pending(t.engine()).expect("pending"));
        assert!(!audio_device_notice_pending(t.engine()).expect("pending"));
        let stored = t.engine().settings().expect("settings");
        assert!(stored.window_overlay_notice_shown);
        assert!(stored.legacy_window_overlay_enabled, "only the notice goes");
    }
}
