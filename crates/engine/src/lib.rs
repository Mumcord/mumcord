//! Mumcord engine: app state, the server connection, voice and diagnostics. The app shell
//! (`src-tauri`) talks only to [`Engine`] and converts its types into command/event types.

pub mod acl_eval;
pub mod admin;
pub mod audio_rating;
pub mod banlist;
mod blocking;
pub mod cache;
pub mod camera;
pub mod channel_acl;
pub mod channel_admin;
pub mod chat;
mod companion;
pub mod context_actions;
pub mod crash;
pub mod diag;
pub mod echo_reference;
pub mod files;
pub mod follow;
pub mod friends;
pub mod full_image;
#[cfg(feature = "mumble-plugins")]
pub mod game_plugins;
pub mod history_sync;
pub mod ingame_overlay;
pub mod inspector;
pub mod latency;
mod maintenance;
pub mod msgedit;
#[cfg(feature = "mumble-import")]
pub mod mumble_import;
#[cfg(feature = "mumble-plugins")]
pub mod mumble_plugins;
pub mod mumcord;
pub mod noise_backend;
pub mod now_gaming;
pub mod now_playing;
pub mod other_apps;
pub mod p2p;
pub mod peer;
pub mod people;
pub mod plain_text;
pub mod plugin_relay;
pub mod plugin_sounds;
pub mod plugins;
pub mod pm_overview;
pub mod pm_rules;
#[cfg(feature = "positional")]
pub mod positional;
pub mod profile;
pub mod public_servers;
pub mod react;
pub mod read_aloud;
pub mod recording;
pub mod registered;
pub mod screen_share;
pub mod server_query;
pub mod session;
pub mod sound_packs;
pub mod sounds;
pub mod srv;
pub mod stats;
pub mod sysinfo;
pub mod telemetry;
pub mod test_hooks;
#[cfg(any(test, feature = "test-util"))]
pub mod test_server;
pub mod voice;
pub mod watch_party;
pub mod web;
pub mod whisper;

pub use admin::{
    ActionOutcome, BanOutcome, BanRequest, MassMoveOutcome, ModerateAction, PersonView,
};
pub use banlist::{BanChange, BanSaveOutcome, BanView};
pub use channel_acl::{AclGroup, AclRule, AclSaveOutcome, ChannelAcl, PasswordState, password_of};
pub use channel_admin::{ChannelChange, ChannelCreate, ChannelOutcome};
pub use chat::{
    ChatMessageView, HistoryScope, MessageChange, PendingChangeKind, PendingChangeState,
    PendingChangeView, QuoteRef,
};
pub use context_actions::{ContextActionView, ContextTarget, TriggerOutcome};
pub use follow::FollowAllSummary;
pub use friends::{FriendPresence, FriendView};
pub use ingame_overlay::{
    BlockedGame, Blocklist, OverlayDecision, blocklist, decide as decide_overlay,
};
pub use latency::LatencyEstimateView;
/// Position sources (Mumble Link, plugin host) as the engine uses them.
#[cfg(feature = "positional")]
pub use mumcord_positional as positional_sources;
/// Stored types (settings record etc.) as the engine hands them out.
pub use mumcord_store as store;
pub use mumcord_store::{IdentityId, SecretStore, ServerId, Settings};
pub use now_gaming::{GameSource, LocalGame, NowGamingView};
pub use now_playing::{LocalTrack, NowPlayingView};
pub use pm_overview::PrivateConversationView;
pub use pm_rules::{MessageRequestView, PmRequestsView, SentChatRequestView};
#[cfg(feature = "positional")]
pub use positional::PositionalStatus;
pub use registered::{RegisteredOutcome, RegisteredView};
pub use server_query::{QueryOutcome, ServerQueries, ServerQuery};
pub use session::Engine;
pub use session::{
    ActiveAudioProfile, AudioDeviceList, AudioDeviceView, AudioHealthView, CertQuestion,
    CertificateState, ChannelAudioView, ChannelPasswordChannel, ChannelPasswordState,
    ChannelPasswordView, ChannelPermissions, ChannelView, ConnState, ConnectionStatsView,
    ConversationRef, EchoCancellationMode, EngineError, EngineEvent, EngineResult, ErrorKind,
    EventReceiver, Events, HistoryImageState, HistorySyncEnd, IdentityView, ListenedChannelView,
    MAX_RECONNECT_ATTEMPTS, MicTestDevices, MicTestPhase, OwnMuteState, PasswordChange,
    ProfileView, ServerFields, ServerInfoView, ServerTestInput, ServerView, SessionCtx, Snapshot,
    TaggedEvent, TestConnectionView, UnreadView, UserView, VoiceTransportKind,
};
pub use session::{DenialKind, Right};
#[cfg(feature = "mumble-import")]
pub use session::{MumbleImportChoice, MumbleImportPreview, MumbleImportResult};
pub use stats::{RollingStatsView, UserStatsView};
pub use watch_party::{
    HISTORY_MAX, HistoryItem, PLAYLIST_MAX, PlaylistEntry, WatchAction, WatchCommand,
    WatchPartyView,
};
pub use web::{
    AudioFile, AudioFormat, AudioInfo, InlineImage, LinkPreview, MusicEmbed, MusicKind,
    MusicService, VideoEmbed, VideoProvider,
};
