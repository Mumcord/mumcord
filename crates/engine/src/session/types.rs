//! Engine-level data types handed to the app shell. The shell converts them into its own
//! command/event types (`src-tauri/src/commands`), so the engine stays free of UI framework code.

use std::fmt;

use crate::audio_rating::HealthTotals;
use mumcord_store::{IdentityId, P2pMode, ServerId, UnixMillis};

/// Error category; mirrors the command contract's `ErrorCode` (docs/engine-api.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    NotConnected,
    ServerUnreachable,
    /// macOS reported no route to the server. Since macOS 15 that is also how a missing Local
    /// Network permission shows up, so the user is pointed to that setting.
    LocalNetworkBlocked,
    WrongPassword,
    NameInUse,
    CertificateRejected,
    CertificateChanged,
    ServerTooOld,
    /// The server takes no new connections at the moment, e.g. while its database is read-only
    /// (Mumble 1.6 and newer).
    NoNewConnections,
    /// The server banned the user while connected; `message` is the reason the server gave
    /// (untrusted text, may be empty). Only reported when the server says so: a stock server
    /// tells a banned client nothing at connect time, where a ban shows up as
    /// `ServerUnreachable` and cannot be told apart from other causes.
    Banned,
    PermissionDenied,
    ListenerLimitReached,
    /// As many servers are connected (or marked "Always connect at start") as the limit in
    /// the settings allows (FR-2.1, FR-2.7).
    ServerLimitReached,
    MessageTooLarge,
    InvalidInput,
    /// An identity with this certificate hash is already in the list (issue #148, AC-3.3).
    DuplicateIdentity,
    NotFound,
    /// The screen share already has the maximum of viewers (FR-2.43).
    ShareFull,
    /// The share or camera needs a newer Mumcord.
    NeedsUpdate,
    /// Watching needs a direct connection and none can be made (FR-2.46); `message` is the
    /// reason, a [`crate::screen_share::WatchBlock::code`].
    DirectUnavailable,
    SecureStorageUnavailable,
    Io,
    Internal,
}

/// A failed engine call. `message` is technical detail or a server's denial text and never
/// contains secrets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineError {
    pub kind: ErrorKind,
    pub message: String,
}

impl EngineError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn not_connected() -> Self {
        Self::new(ErrorKind::NotConnected, "not connected")
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::InvalidInput, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Internal, message)
    }
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for EngineError {}

pub type EngineResult<T> = Result<T, EngineError>;

/// Who cancels the echo of the speakers in the microphone signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EchoCancellationMode {
    /// The engine's own echo canceller, switched by the `echo_cancellation` setting.
    Engine,
    /// The system's voice processing does it (audio supplied by the app, Epic 5 FR-5.25): the
    /// engine's canceller stays off and the `echo_cancellation` setting has no effect.
    System,
}

/// Connection state machine of spec §7.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnState {
    /// `error` explains why the last connection ended unless it ended on request.
    Disconnected {
        error: Option<EngineError>,
    },
    Connecting {
        server_id: ServerId,
    },
    Connected {
        server_id: ServerId,
    },
    Reconnecting {
        server_id: ServerId,
        attempt: u32,
        max_attempts: u32,
        next_retry_secs: u32,
    },
}

impl ConnState {
    /// The server being connected to, if any.
    pub fn server_id(&self) -> Option<ServerId> {
        match self {
            Self::Disconnected { .. } => None,
            Self::Connecting { server_id }
            | Self::Connected { server_id }
            | Self::Reconnecting { server_id, .. } => Some(*server_id),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelPermissions {
    pub enter: bool,
    pub text_message: bool,
    pub listen: bool,
    pub register_self: bool,
    pub speak: bool,
    pub whisper: bool,
    /// Edit the channel's ACL; only true once the server confirmed it.
    pub write: bool,
    /// Move other people out of this channel; only true once the server confirmed it.
    pub move_users: bool,
    /// Ban right (issue #254). The server grants it on the root channel, and ACLs inherit it
    /// downwards, so this is what decides whether the Ban list entry shows (FR-10.2).
    pub ban: bool,
    /// Kick right (issue #253), granted on the root channel; decides whether "Kick…" shows in a
    /// person's menu (FR-10.1, FR-10.11).
    pub kick: bool,
    /// Server-mute, deafen or un-suppress people here; only true once the server confirmed it (#248).
    pub mute_deafen: bool,
    /// Create channels below this one (#248).
    pub make_channel: bool,
    /// Create temporary channels below this one (#248).
    pub make_temp_channel: bool,
    /// Link and unlink this channel (#248).
    pub link_channel: bool,
    /// Register other people (root channel, #248).
    pub register: bool,
    /// Reset other people's comment and avatar (root channel, #248).
    pub reset_user_content: bool,
}

/// Why the server refused something (`PermissionDenied`), in the words the UI uses (#248).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DenialKind {
    /// The server's own text.
    Text,
    /// A right was missing (see `Right`).
    Permission,
    /// Only the SuperUser account may do this.
    SuperUser,
    /// The channel name is not allowed.
    ChannelName,
    /// The text is longer than the server allows.
    TextTooLong,
    /// Not allowed in a temporary channel.
    TemporaryChannel,
    /// It needs a client certificate.
    MissingCertificate,
    /// The user name is not allowed or taken.
    UserName,
    /// The channel is full.
    ChannelFull,
    /// Channels may not be nested this deep.
    NestingLimit,
    /// The server has as many channels as it allows.
    ChannelCountLimit,
    /// Too many listeners in the channel or for the user.
    ListenerLimit,
    /// A reason this version doesn't know.
    Unknown,
}

/// A Mumble permission, as named in refusals (#248).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Right {
    Write,
    Traverse,
    Enter,
    Speak,
    MuteDeafen,
    Move,
    MakeChannel,
    LinkChannel,
    Whisper,
    TextMessage,
    MakeTempChannel,
    Listen,
    Kick,
    Ban,
    Register,
    SelfRegister,
    ResetUserContent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelView {
    pub id: u32,
    pub parent_id: Option<u32>,
    pub name: String,
    pub position: i32,
    pub permissions: ChannelPermissions,
    /// Sanitized description HTML; `None` when there is none or only its hash is known yet.
    pub description: Option<String>,
    /// True when the channel has a description, even if its text still has to be requested
    /// (`Engine::channel_description_request`, FR-1.48b).
    pub has_description: bool,
    /// User limit; `None` when the channel has none (the server's limit still applies).
    pub max_users: Option<u32>,
    pub temporary: bool,
    /// Channels linked to this one, sorted by id.
    pub links: Vec<u32>,
    /// Entering needs a password (access token) or group membership.
    pub enter_restricted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserView {
    pub session: u32,
    pub channel_id: u32,
    pub name: String,
    pub cert_hash: Option<String>,
    pub registered: bool,
    pub self_mute: bool,
    pub self_deaf: bool,
    /// Muted by the server/an admin.
    pub server_mute: bool,
    pub server_deaf: bool,
    /// May not speak in the current channel (no Speak permission or suppressed by an admin).
    pub suppressed: bool,
    /// Heard over everyone else in the channel, set by an admin (issue #257).
    pub priority_speaker: bool,
    /// Records the conversation, as their client announced to the server (FR-26.39).
    pub recording: bool,
    pub listening_channel_ids: Vec<u32>,
    pub has_avatar: bool,
    /// Hex of the avatar texture hash, when the server sent one; changes when the avatar is replaced.
    pub avatar_hash: Option<String>,
    pub has_comment: bool,
    /// Hex SHA-1 of the comment, as Mumble hashes it: the server's hash when it sent only that,
    /// computed from the text when it sent the comment itself. Changes whenever the comment
    /// changes; `None` without a comment.
    pub comment_hash: Option<String>,
    /// Local voice volume in percent (0–200).
    pub volume: u16,
    pub local_mute: bool,
    /// Local volume of the person's screen share sound in percent (0–200), separate from
    /// their voice (issue #333).
    pub share_volume: u16,
    /// Features announced by another Mumcord client (FR-1.61); `None` for everyone else.
    pub mumcord_features: Option<Vec<String>>,
    /// Set when that client's hello says it is a bot (issues #458, #459).
    pub mumcord_bot: Option<crate::mumcord::Bot>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerInfoView {
    pub version: String,
    pub release: Option<String>,
    pub os: Option<String>,
    pub follow_supported: bool,
    /// Sanitized HTML.
    pub welcome_text: Option<String>,
    /// The channel the server put the user in when connecting (its default channel, or the
    /// remembered one for registered users); the welcome text is pinned there too (FR-1.48b).
    pub default_channel_id: Option<u32>,
    pub max_message_length: u32,
    pub max_image_message_length: u32,
    pub allow_html: bool,
    pub max_bandwidth: Option<u32>,
    pub max_users: Option<u32>,
    /// What the server said about recording; `None` (older servers) means allowed, as in the
    /// official client (FR-26.4).
    pub recording_allowed: Option<bool>,
    pub server_label: Option<String>,
    pub server_address: Option<String>,
    pub server_port: Option<u16>,
    pub tls_fingerprint: Option<String>,
    pub users_online: u32,
    pub session_id: Option<u32>,
    pub registered: bool,
    pub current_channel_permissions: Option<u32>,
    pub mumcord_users: u32,
    pub tls_trusted: bool,
    pub tls_issuer: Option<String>,
    pub tls_valid_from: Option<String>,
    pub tls_valid_until: Option<String>,
    pub tls_certificate_pem: Option<String>,
}

/// A conversation as the UI addresses it (channel ids are per connection).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ConversationRef {
    Channel { channel_id: u32 },
    Private { cert_hash: String },
    PrivateSession { session: u32 },
}

/// A channel whose voices are played through listening, and its level (spec 17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListenedChannelView {
    pub channel_id: u32,
    /// 0–150; 0 keeps the channel listened but silent (FR-17.20).
    pub volume_percent: u8,
    /// The channel gets quieter while someone in the own channel talks (FR-17.24).
    pub lower_while_talking: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadView {
    pub conversation: ConversationRef,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub server_id: ServerId,
    pub self_session: u32,
    pub info: ServerInfoView,
    pub channels: Vec<ChannelView>,
    pub users: Vec<UserView>,
    pub followed_channel_ids: Vec<u32>,
    /// Channels whose voices are played through listening (spec 17); the server confirmed them.
    pub listened_channels: Vec<ListenedChannelView>,
    pub unread: Vec<UnreadView>,
    /// Self-muted and deafened by a fresh connect, until an explicit join or undeafen (QA.2).
    pub read_only: bool,
    /// Channel the user was joined to for voice when the app last quit, offered for
    /// rejoining on the first fresh connect after app start (QA.9).
    pub rejoin_channel_id: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceTransportKind {
    Udp,
    Tcp,
}

/// Live figures of the current connection for the connection info panel (AC-1.23) and the
/// diagnostic file. Counters start at zero with every (re)connection.
#[derive(Debug, Clone, PartialEq)]
pub struct ConnectionStatsView {
    /// `None` when the voice transport could not be started (no voice at all).
    pub transport: Option<VoiceTransportKind>,
    /// Smoothed UDP ping; `None` until measured and while tunnelling over TCP.
    pub rtt_ms: Option<f32>,
    /// Recent packet loss, 0–100.
    pub loss_percent: f32,
    /// Current encoder target set by the bitrate controller (FR-1.24).
    pub send_bitrate_bps: u32,
    /// The server's per-user bandwidth limit, if it announced one.
    pub server_max_bandwidth_bps: Option<u32>,
    pub packets_sent: u64,
    pub packets_received: u64,
    /// Health of the local audio path; `None` on a server without the voice pipeline.
    pub audio: Option<AudioHealthView>,
    /// Estimated mouth-to-ear latency (issue #156); `None` on a server without the voice
    /// pipeline.
    pub latency: Option<crate::latency::LatencyEstimateView>,
}

/// Glitch counters of the local audio path since the voice pipeline started (issue #123). A
/// rising count says where crackles or dropouts come from: the device, the threads feeding it
/// (scheduled too late), or the network (concealment).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct AudioHealthView {
    /// Under- or overruns the audio host reported for the devices.
    pub device_xruns: u64,
    /// Device streams reopened after an error.
    pub stream_restarts: u64,
    /// Captured audio dropped because the capture thread did not keep up.
    pub capture_overruns: u64,
    /// Playback buffers that ran dry part-way.
    pub playback_underruns: u64,
    /// Frames the capture thread processed with a backlog (it was scheduled late).
    pub capture_late_frames: u64,
    /// Times the playback thread woke up to a nearly empty device queue.
    pub playback_late_wakeups: u64,
    /// Received 10 ms frames rebuilt by FEC or concealment (late or lost packets).
    pub concealed_frames: u64,
    pub late_packets: u64,
    /// Jitter-buffer delay of the speakers playing (or of the last stream between bursts), in ms.
    pub jitter_delay_ms: u64,
    /// Average and worst capture processing time per 10 ms frame (DSP, Opus, send), in µs.
    pub capture_time_avg_us: u64,
    pub capture_time_max_us: u64,
    /// Average and worst mixing time per 10 ms frame (decode, concealment), in µs.
    pub mix_time_avg_us: u64,
    pub mix_time_max_us: u64,
    /// Frames whose capture processing or mixing took longer than the 10 ms they last.
    pub slow_frames: u64,
    /// Voice threads (of capture and playback) that got real-time scheduling.
    pub realtime_threads: u32,
    /// 10 ms frames decoded from received voice (the base of the concealed share).
    pub received_frames: u64,
    /// Overall rating over the recent window (issue #152).
    pub rating: crate::audio_rating::AudioRatingView,
}

impl AudioHealthView {
    /// The counters the rating looks at, grouped by cause.
    pub fn totals(&self) -> HealthTotals {
        HealthTotals {
            dropouts: self.device_xruns
                + self.stream_restarts
                + self.capture_overruns
                + self.playback_underruns,
            late_frames: self.capture_late_frames + self.playback_late_wakeups,
            slow_frames: self.slow_frames,
            concealed_frames: self.concealed_frames,
            received_frames: self.received_frames,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDeviceView {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AudioDeviceList {
    pub inputs: Vec<AudioDeviceView>,
    pub outputs: Vec<AudioDeviceView>,
}

/// Public view of one identity; the certificate and its key stay in the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityView {
    pub id: IdentityId,
    /// Local label the user chose; the certificate is not changed by it.
    pub label: String,
    /// Common name inside the certificate (the default user name on servers).
    pub name: String,
    pub cert_hash: String,
    /// When the identity was added to Mumcord.
    pub added_at: UnixMillis,
    pub is_default: bool,
    /// Servers that use this identity directly (not through the default).
    pub server_ids: Vec<ServerId>,
}

/// A saved server as the UI sees it (the password itself never leaves the engine).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerView {
    pub id: ServerId,
    pub label: String,
    pub address: String,
    pub port: u16,
    pub username: String,
    pub has_password: bool,
    pub save_history: bool,
    /// Connect this server when the app starts (FR-2.7).
    pub always_connect_at_start: bool,
    /// This was the voice server when the app was quit (FR-2.3).
    pub was_voice_server_at_quit: bool,
    /// No notifications from this server (FR-2.10).
    pub notifications_muted: bool,
    /// `@all` and `@channel` do not count as mentions on this server (issue #70).
    pub group_mentions_muted: bool,
    /// Theme for this server; `None` uses the app theme (FR-2.17).
    pub theme_id: Option<String>,
    /// Identity to connect with; `None` uses the default identity (issue #148).
    pub identity_id: Option<IdentityId>,
    /// P2P mode for this server; `None` uses the global setting (spec 04, FR-4.2).
    pub p2p_mode_override: Option<P2pMode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordChange {
    Keep,
    Clear,
    Set(String),
}

/// What the add/edit dialog sends for a "Test connection" (issue #151): the values as they are
/// in the form, so nothing has to be saved first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerTestInput {
    pub address: String,
    pub port: u16,
    pub username: String,
    /// `Keep` uses the saved password of `server_id`; `Set` uses the typed one.
    pub password: PasswordChange,
    /// Saved server the test belongs to; gives the saved password and the certificate decision.
    pub server_id: Option<ServerId>,
    /// Identity to try; `None` uses the default identity.
    pub identity_id: Option<IdentityId>,
}

/// Result of a test connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestConnectionView {
    /// Round trip of a Mumble ping over the control connection.
    pub ping_ms: u32,
    /// Version string the server reported, e.g. "1.5.0".
    pub version: String,
    /// SHA-256 fingerprint of the server certificate, as shown to users.
    pub fingerprint: String,
    /// How that certificate relates to the saved trust decision.
    pub certificate: CertificateState,
}

/// Trust state of a server certificate during a test connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertificateState {
    /// Matches the saved decision of the server.
    Trusted,
    /// No decision yet (also every new server).
    Unknown,
    /// Differs from the saved decision.
    Changed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerFields {
    pub label: String,
    pub address: String,
    pub port: u16,
    pub username: String,
    pub password: PasswordChange,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileView {
    /// Sanitized HTML.
    pub comment: Option<String>,
    /// `data:` URL.
    pub avatar: Option<String>,
    /// The user's private note about this person; empty when there is none (FR-1.63).
    pub note: String,
}

/// The own mute and deafen state (deafened implies muted), see [`Engine::own_mute_state`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OwnMuteState {
    pub muted: bool,
    pub deafened: bool,
}

/// A server certificate waiting for the user's decision (FR-1.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertQuestion {
    pub server_id: ServerId,
    pub fingerprint: String,
    /// Set when the server presented a different certificate than the one trusted before.
    pub previous_fingerprint: Option<String>,
}

/// Everything the engine reports to the UI.
#[derive(Debug, Clone, PartialEq)]
pub enum EngineEvent {
    StateChanged(ConnState),
    /// Voice moved to this server, or to none (FR-2.2).
    VoiceServerChanged(Option<ServerId>),
    CertTrustRequired {
        server_id: ServerId,
        fingerprint: String,
        previous_fingerprint: Option<String>,
    },
    ServerSynced(Box<Snapshot>),
    /// Channels received so far while the server is still syncing (FR-2.24).
    SyncProgress {
        channels: u32,
    },
    TransportChanged(VoiceTransportKind),
    ServerDenied {
        error: EngineError,
        channel_id: Option<u32>,
        /// What kind of refusal it is, so the UI words it (#248).
        kind: DenialKind,
        /// The right that was missing, for a permission refusal.
        permission: Option<Right>,
        /// A dialog that asked shows it already (kick, ban, ban list, channel password).
        handled: bool,
    },
    /// The channel-password dialog for a refused join changes (FR-2.78).
    ChannelPassword {
        channel_id: u32,
        state: super::ChannelPasswordState,
    },
    ChannelUpserted(ChannelView),
    /// Several channels changed at once, e.g. a burst of permission answers after a sync.
    ChannelsUpserted(Vec<ChannelView>),
    ChannelRemoved(u32),
    UserUpserted(UserView),
    /// A person left the server, from the standard `UserRemove` message.
    UserRemoved {
        session: u32,
        /// Who kicked or banned them; `None` when they left on their own or the server removed
        /// them without naming anyone.
        actor: Option<u32>,
        /// The reason the kicker gave (untrusted plain text from the server).
        reason: Option<String>,
        /// A ban rather than a kick.
        ban: bool,
    },
    /// Someone else moved the own user, from the `actor` of the standard `UserState` message.
    MovedByOther {
        actor: u32,
        channel_id: u32,
    },
    TalkStateChanged {
        session: u32,
        talking: bool,
    },
    /// Half duplex (`Settings::half_duplex`) started or stopped holding the microphone back
    /// because others talk. The own mute state is not touched. Never `true` while muted, with
    /// push-to-talk or during a whisper; `false` also when voice ends.
    HalfDuplexPaused(bool),
    FollowedChannelsChanged(Vec<u32>),
    /// The channels heard through listening changed (spec 17).
    ListenedChannelsChanged(Vec<ListenedChannelView>),
    /// Listening to a channel ended without the user's doing: the permission or the channel is
    /// gone (FR-17.12). The name is untrusted plain text from the server.
    ListenEnded {
        channel_id: u32,
        channel_name: String,
    },
    /// After a connect the server did not take back this many listened channels (FR-17.16).
    ListenRestoreFailed {
        count: u32,
    },
    AudioDevicesChanged(AudioDeviceList),
    /// The chosen device is gone and the system default plays in its place (`input` is the
    /// microphone, otherwise the output). Sent once per switch, not on every poll.
    AudioDeviceFallback {
        input: bool,
    },
    /// The selected noise suppression cannot keep up with the microphone and the standard one
    /// stands in for now (issue #753). Sent at most once every ten minutes.
    NoiseSuppressionFallback,
    /// The system echo reference started, stopped working or recovered (specs/20, FR-20.13).
    SystemEchoReferenceChanged(crate::echo_reference::SystemEchoReferenceStatus),
    /// The highest bitrate the bitrate slider can reach changed (FR-2.64); `None` without a
    /// voice server.
    BitrateMaxChanged(Option<u32>),
    /// The call recording started, changed or ended (`None`); sent once per second while it
    /// runs (spec 26).
    RecordingChanged(Option<crate::recording::RecordingStatus>),
    /// A recording ended and was saved (FR-26.35).
    RecordingSaved(Box<crate::recording::RecordingSaved>),
    /// The channel audio profile in effect changed (issue #171); `None` runs on the global
    /// settings.
    ActiveAudioProfileChanged(Option<super::ActiveAudioProfile>),
    /// The audio profiles of the server's channels changed (issue #171).
    ChannelAudioProfilesChanged(Vec<super::ChannelAudioView>),
    /// Microphone level 0.0–1.0.
    MicLevel(f32),
    /// Read aloud became available or not, or silent for a reason (spec 22).
    ReadAloudChanged(crate::read_aloud::ReadAloudStatus),
    /// The mic test moved to a new phase (FR-1.4).
    MicTestPhaseChanged(MicTestPhase),
    /// Incoming channel, followed-channel or private message (own messages are only
    /// returned by the send call).
    MessageReceived(Box<crate::chat::ChatMessageView>),
    /// A stored message was edited or deleted, or its pending change moved on (spec 21): by
    /// the user, or by its author on another device. Patch the message with that id in place.
    MessageChanged {
        server_id: ServerId,
        change: crate::chat::MessageChange,
    },
    /// The reactions on a stored message changed (spec 27): replace its chips. Never notify
    /// for it (FR-27.59).
    ReactionsChanged {
        server_id: ServerId,
        message_id: String,
        reactions: Vec<crate::react::ReactionView>,
    },
    UnreadChanged(UnreadView),
    /// The default avatar could not be sent to this server because it cannot fit the
    /// server's image limit (FR-1.47).
    DefaultAvatarSkipped {
        server_id: ServerId,
    },
    /// A person (or the user, with the own session) started, changed or stopped sharing what they
    /// listen to (FR-1.58).
    NowPlayingChanged {
        session: u32,
        track: Option<crate::now_playing::NowPlayingView>,
    },
    /// A person (or the user, with the own session) started, changed or stopped sharing the
    /// game they play (FR-1.59).
    NowGamingChanged {
        session: u32,
        game: Option<crate::now_gaming::NowGamingView>,
    },
    /// Messages from another Mumcord user's history were added to a channel (FR-1.60), in
    /// send-time order; insert them by `sent_at` (ties by order here).
    HistorySynced {
        channel_id: u32,
        messages: Vec<crate::chat::ChatMessageView>,
    },
    /// A history sync of a channel is running (with `added` messages so far, and the largest
    /// holder asked once known) or ended with `added` new messages and `end`. An end with
    /// [`HistorySyncEnd::More`] also arrives without a sync when someone new connected who may
    /// hold older messages.
    HistorySyncStatus {
        channel_id: u32,
        running: bool,
        added: u32,
        holder: Option<String>,
        /// The named holder is asked over a peer-to-peer link (spec 16, section 5.1); the
        /// slow path through the server otherwise.
        fast: bool,
        end: Option<HistorySyncEnd>,
    },
    /// The placeholder of a referenced image in synced messages (FR-1.60f) needs a hint:
    /// the image could not be loaded, or waits for a manual load. A loaded image arrives as an
    /// updated message in `HistorySynced` instead.
    HistoryImageStatus {
        /// The placeholder's reference (`data-mumcord-image`).
        reference: String,
        state: HistoryImageState,
    },
    /// A direct connection would be used while `allow_direct_connections` is still unset: ask
    /// the user once and answer with `Engine::p2p_consent_decide` (FR-2.36).
    DirectConsentRequired,
    /// Progress of a full-size image being fetched for the viewer (FR-1.60c): `received` of
    /// `total` bytes of the image with this reference.
    FullImageProgress {
        reference: String,
        received: u32,
        total: u32,
    },
    /// A chip in the composer's file tray changed (spec 07, FR-7.11 – FR-7.14). Not tied to a
    /// server: chips exist before they are sent.
    FileChipChanged(crate::files::sender::ChipView),
    /// A file card changed: a received offer's state or progress, or an own share's details
    /// (spec 07, FR-7.16, FR-7.20). Cards are identified by their share id.
    FileCardChanged(Box<crate::files::card::FileCardView>),
    /// The friends list changed: a friend was added or removed, came online, moved, was
    /// renamed or went offline (FR-1.64). Online friends first.
    FriendsChanged(Vec<crate::friends::FriendView>),
    /// Held chat and message requests or sent chat requests of the server changed (issue #141).
    PmRequestsChanged(crate::pm_rules::PmRequestsView),
    /// The accepted private conversations of any own identity changed (issue #141).
    AcceptedConversationsChanged(Vec<mumcord_store::AcceptedConversation>),
    /// The blocked users of any own identity changed (issue #140).
    BlockedUsersChanged(Vec<mumcord_store::BlockedUser>),
    /// Pinned or muted private conversations changed (issue #173).
    PmConversationPrefsChanged(Vec<mumcord_store::PmConversationPrefs>),
    /// Positional audio was switched, or the game delivering positions changed (FR-1.43).
    #[cfg(feature = "positional")]
    PositionalStatusChanged(crate::positional::PositionalStatus),
    /// A person (or the user, with the own session) started or stopped sending positions
    /// (the "3D" icon, FR-1.72).
    /// The open positional audio viewer's snapshot changed (spec 25); at most 10 per second,
    /// only while the viewer is open.
    #[cfg(feature = "positional")]
    PositionalViewerUpdated(crate::positional::viewer::ViewerSnapshot),
    #[cfg(feature = "positional")]
    PositionalSendingChanged {
        session: u32,
        sending: bool,
    },
    /// A person started or stopped whispering (`Whisper`) or shouting (`Shout`) to us
    /// (issue #67); `None` ends the mark.
    IncomingWhisperChanged {
        session: u32,
        kind: Option<mumble_client_protocol::WhisperKind>,
    },
    /// The own whisper or shout ended without [`crate::Engine::whisper_stop`]: everyone it
    /// was bound to left, or the server no longer carries the user's voice.
    WhisperEnded,
    /// New UserStats of a person on the server (FR-2.25).
    UserStatsChanged(crate::stats::UserStatsView),
    /// The watch party in the user's channel started, changed or ended (`None`) (FR-2.39).
    WatchPartyChanged(Option<crate::watch_party::WatchPartyView>),
    /// The screen shares in the user's channel changed; the full list (FR-2.42 – FR-2.46).
    ScreenSharesChanged(Vec<crate::screen_share::ScreenShareView>),
    /// An event of the settings' event list that only the sound hub sees, whose choice includes
    /// a notification (#1115); the UI shows it like an activity notification.
    EventNotice(crate::sounds::EventNotice),
    /// The own camera changed state, viewers or error (spec 08, section 6.4); `Off` once it
    /// is off.
    CameraChanged(crate::camera::CameraView),
    /// Other people's cameras in the user's channel changed: tiles, their states, the fps
    /// badges or whether the room is open (spec 08, section 7.2).
    CameraRoomChanged(crate::camera::CameraRoomView),
    /// The screen share encoder status changed: a probe or self-test started or finished
    /// (Settings → Screen sharing, FR-7.60).
    ScreenEncoderStatusChanged(crate::screen_share::EncoderStatus),
    /// What the server info panel shows about the server's relay changed (FR-4.20).
    RelayChanged(crate::peer::RelayInfo),
    /// The server's menu entries changed (spec 24); at most 4 times per second per server.
    ContextActionsChanged(Vec<crate::context_actions::ContextActionView>),
    /// Camera sharing became available (`None`) or unavailable, with the reason (FR-8.2, FR-8.4).
    CameraAvailabilityChanged(Option<crate::camera::avail::CameraUnavailable>),
    /// A plugin message from `session` through the relay (spec 09 FR-9.62): new, in order per
    /// sender. `api` is the sender plugin's API major.minor; `data` stays opaque (FR-9.94).
    PluginRelayData {
        session: u32,
        plugin: String,
        api: (u8, u8),
        data: crate::plugin_relay::Opaque,
    },
    /// The receivers in the own plugin-data broadcast changed (spec 09 FR-9.59, FR-9.61): the
    /// plugin service sends fallback-sized channel messages through Mumble plugin data to the
    /// members that are not in `joined`.
    PluginRelayJoined {
        joined: Vec<u32>,
    },
    /// The own plugin-data broadcast went live, could not start or was lost, or ended (spec 09
    /// FR-9.60): the plugin service tells a plugin whose channel message cannot arrive instead
    /// of reporting it sent.
    PluginRelayBroadcast(crate::plugin_relay::PluginBroadcastState),
    /// A P2P connection to `session` opened (`Some`, with how it travels) or closed (`None`)
    /// (FR-4.19).
    P2pLinkChanged {
        session: u32,
        link: Option<crate::p2p::P2pLink>,
    },
    /// The identity chosen for this server is gone, so the connect uses the default one
    /// (issue #148).
    ServerIdentityMissing {
        server_id: ServerId,
    },
}

/// How a history sync of a channel ended, for the "Load earlier messages" control (spec 16,
/// section 5.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistorySyncEnd {
    /// Holders have older messages still: the next page can be asked for.
    More,
    /// Nobody who is connected offers anything older.
    Exhausted,
    /// The automatic history deletion of this device keeps nothing older than `days` days.
    OwnLimit { days: u32 },
    /// The history bot `holder` shares nothing older with this user (its read-back limit,
    /// spec 16 FR-16.40) and nobody else has more.
    HolderLimit { holder: String },
    /// Every holder refused or dropped out, or the page stayed incomplete.
    Failed,
}

/// Why a referenced image of a synced message is still a placeholder (FR-1.60f).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryImageState {
    /// Not available from the holder (gone, refused or broken); retried on the next sync.
    Unavailable,
    /// "Load full-size images from others" is off: the user can load it by hand.
    Manual,
}

/// Phase of the mic test: record, play back, finished or failed to start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MicTestPhase {
    Recording,
    Playing,
    Done,
    Failed,
}
