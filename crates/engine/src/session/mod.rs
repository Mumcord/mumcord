//! The engine object and the connection lifecycle (FR-1.10, 1.13, 1.14, 1.19, 1.22,
//! 1.24–1.26, FR-2.1–2.3, 2.6–2.9).
//!
//! Several servers are connected at a time, each in its own slot. A supervisor task per
//! connect runs the slot's state machine of spec §7: connect → sync → event pump → (on loss)
//! reconnect with backoff. Each start of a slot takes a new generation number; tasks of an
//! older generation can no longer change state, so cancelling is race-free without waiting
//! for tasks to end. Voice runs on at most one server, the voice server; the others are
//! read-only.
//!
//! Lock order: `core` before `store`. Neither lock is held across an `.await`.

pub(crate) mod batch;
mod channel_audio;
mod channel_password;
#[cfg(test)]
mod channel_password_tests;
mod connect;
#[cfg(test)]
mod connect_tests;
mod connection;
#[cfg(test)]
mod connection_tests;
pub mod convert;
mod description;
mod diagnostics;
#[cfg(test)]
mod diagnostics_tests;
mod dispatch;
#[cfg(test)]
mod dispatch_tests;
#[cfg(test)]
mod engine_tests;
pub mod extension;
mod handles;
#[cfg(all(test, feature = "mumble-plugins"))]
mod handles_tests;
mod local;
mod machine;
#[cfg(feature = "mumble-import")]
mod mumble_import;
mod person;
#[cfg(test)]
mod person_tests;
mod recording;
#[cfg(test)]
mod recording_tests;
mod snapshot;
mod sound_packs;
mod supervisor;
#[cfg(test)]
mod supervisor_tests;
mod telemetry;
#[cfg(test)]
mod telemetry_tests;
#[cfg(test)]
pub(crate) mod test_support;
mod types;
mod voice;
#[cfg(test)]
mod voice_tests;
mod web;
#[cfg(test)]
mod web_tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use mumble_client_protocol::{Handle, ServerCert, ServerState, VoiceTransport};
use mumcord_audio::dsp::{DspControls, MicTest};
use mumcord_audio::io::ExternalAudio;
use mumcord_audio::mixer::PacketSender;
use mumcord_store::{SecretStore, ServerId, Store};
use tokio::runtime::Handle as Runtime;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

pub use channel_audio::{ActiveAudioProfile, ChannelAudioView};
pub use channel_password::{ChannelPasswordChannel, ChannelPasswordState, ChannelPasswordView};
pub(crate) use connect::limit_error;
pub use machine::MAX_RECONNECT_ATTEMPTS;
#[cfg(feature = "mumble-import")]
pub use mumble_import::{
    ImportDevice, ImportFavouriteView, ImportIdentityView, MumbleImportChoice, MumbleImportPreview,
    MumbleImportResult,
};
pub use types::*;

use crate::friends::FriendHub;
use crate::noise_backend;
use crate::people::People;
use crate::sounds::SoundHub;
use crate::voice::{Audio, Meter, VoicePipeline, VoiceShared};
use convert::{channel_path, resolve_path, split_path};
use machine::{Machine, ReconnectNow, SelfVoice};

/// An engine event with the server it belongs to (`None` for app-wide events).
pub type TaggedEvent = (Option<ServerId>, EngineEvent);

/// The engine's event stream, returned by [`Engine::new`].
pub struct EventReceiver(mpsc::UnboundedReceiver<TaggedEvent>);

impl EventReceiver {
    /// The next event without its server.
    pub async fn recv(&mut self) -> Option<EngineEvent> {
        self.0.recv().await.map(|(_, event)| event)
    }

    /// The next event with the server it belongs to.
    pub async fn recv_tagged(&mut self) -> Option<TaggedEvent> {
        self.0.recv().await
    }

    pub fn try_recv(&mut self) -> Result<EngineEvent, mpsc::error::TryRecvError> {
        self.0.try_recv().map(|(_, event)| event)
    }
}

/// Which servers the hubs follow. Saved server ids start at 1, so 0 means none.
#[derive(Default)]
struct Routing {
    /// The server the voice pipeline is bound to (see `Core::audio_server`).
    audio: AtomicI64,
}

fn load_server(slot: &AtomicI64) -> Option<ServerId> {
    Some(slot.load(Ordering::Relaxed)).filter(|id| *id != 0)
}

/// Event output of the engine; cheap to clone. Extensions (B14) emit through it too. The
/// output of a session ([`SessionCtx::events`]) tags its events with that session's server.
#[derive(Clone)]
pub struct Events {
    tx: mpsc::UnboundedSender<TaggedEvent>,
    sounds: Arc<SoundHub>,
    /// Read aloud (spec 22).
    read_aloud: Arc<crate::read_aloud::ReadAloud>,
    friends: Arc<FriendHub>,
    plugins: Arc<crate::plugins::PluginHub>,
    /// The connected servers as installed Mumble plugins see them (spec 19).
    #[cfg(feature = "mumble-plugins")]
    mumble: Arc<crate::mumble_plugins::Sessions>,
    routing: Arc<Routing>,
    server: Option<ServerId>,
}

impl Events {
    /// Notification sounds (B26); also reachable for `Sound::Message` from chat code.
    pub fn sounds(&self) -> &Arc<SoundHub> {
        &self.sounds
    }

    /// The read-aloud reader (spec 22).
    pub fn read_aloud(&self) -> &Arc<crate::read_aloud::ReadAloud> {
        &self.read_aloud
    }

    /// Friends and their online state (FR-1.64).
    pub fn friends(&self) -> &Arc<FriendHub> {
        &self.friends
    }

    /// The plugin bridge (spec 06).
    pub(crate) fn plugins(&self) -> &Arc<crate::plugins::PluginHub> {
        &self.plugins
    }

    #[cfg(feature = "mumble-plugins")]
    pub(crate) fn mumble(&self) -> &Arc<crate::mumble_plugins::Sessions> {
        &self.mumble
    }

    /// The same output, tagging its events with `server_id`.
    pub(crate) fn for_server(&self, server_id: ServerId) -> Self {
        Self {
            server: Some(server_id),
            ..self.clone()
        }
    }

    pub fn emit(&self, event: EngineEvent) {
        let server = self.server;
        // The sound hub follows the server with the voice pipeline: sounds are about voice.
        let mut notices = Vec::new();
        if server.is_none() || server == load_server(&self.routing.audio) {
            notices = self.sounds.observe(&event);
            // Deafened means quiet, for read aloud as for the sounds (FR-22.40).
            self.read_aloud.set_deafened(self.sounds.deafened());
        }
        if let (Some(server), EngineEvent::StateChanged(ConnState::Disconnected { .. })) =
            (server, &event)
        {
            self.read_aloud.forget_server(server);
        }
        let friends = self.friends.observe(server, &event);
        self.plugins.observe(server, &event);
        #[cfg(feature = "mumble-plugins")]
        self.mumble.observe(server, &event);
        // A closed receiver means the app is shutting down; nobody is left to inform.
        let _ = self.tx.send((server, event));
        for notice in notices {
            let _ = self.tx.send((server, EngineEvent::EventNotice(notice)));
        }
        if let Some(friends) = friends {
            let _ = self.tx.send((None, EngineEvent::FriendsChanged(friends)));
        }
    }
}

/// What a connected session offers to extensions (chat, follow, history, profile – B14).
#[derive(Clone)]
pub struct SessionCtx {
    pub server_id: ServerId,
    pub handle: Handle,
    pub store: Arc<Mutex<Store>>,
    pub events: Events,
}

impl SessionCtx {
    pub fn store(&self) -> MutexGuard<'_, Store> {
        lock(&self.store)
    }

    /// Ids of the stored followed channels that exist on the server (empty on servers that
    /// cannot listen).
    pub fn followed_channel_ids(&self) -> Vec<u32> {
        let store = self.store();
        self.handle
            .with_state(|s| followed_ids(&store, self.server_id, s))
    }

    /// Channel path below the root, e.g. `["Raid", "Team 1"]` (store key of follows/history).
    pub fn channel_path(&self, channel_id: u32) -> Option<Vec<String>> {
        self.handle.with_state(|s| channel_path(s, channel_id))
    }

    /// Channel id of a path below the root on this server.
    pub fn resolve_channel_path(&self, path: &[String]) -> Option<u32> {
        self.handle.with_state(|s| resolve_path(s, path))
    }
}

/// Followed channels of `server_id` that exist in `state`.
fn followed_ids(store: &Store, server_id: ServerId, state: &ServerState) -> Vec<u32> {
    if !state.server.supports_listening() {
        return Vec::new();
    }
    store
        .followed_channels(server_id)
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "reading followed channels failed");
            Vec::new()
        })
        .iter()
        .filter_map(|f| resolve_path(state, &split_path(&f.channel_path)))
        .collect()
}

/// The engine: owns store, identity, the connection and the audio pipeline. Cheap to clone.
#[derive(Clone)]
pub struct Engine {
    inner: Arc<Inner>,
}

struct Inner {
    rt: Runtime,
    data_dir: PathBuf,
    store: Arc<Mutex<Store>>,
    secrets: Arc<SecretStore>,
    /// Held while the audio devices start, so concurrent first uses open the microphone once
    /// (every open can show the OS microphone prompt).
    audio_start: tokio::sync::Mutex<()>,
    /// Saved device choices were checked against the current device list (issue #183).
    audio_devices_migrated: std::sync::Once,
    /// Audio supplied by the embedding app instead of audio devices (phones, Epic 5).
    external_audio: Option<ExternalAudio>,
    /// Bitrate limit in kbit/s set at runtime by the app; 0 is none (FR-5.26).
    bitrate_limit_kbps: AtomicU32,
    events: Events,
    controls: Arc<DspControls>,
    meter: Arc<Meter>,
    voice: Arc<VoiceShared>,
    reconnects: AtomicU32,
    /// The own whisper or shout going on, bound to the sessions it was started for.
    active_whisper: Mutex<Option<crate::whisper::ActiveWhisper>>,
    /// Voice channels the user was joined to when the app last quit, per server. Each is
    /// offered for rejoining once, on the first fresh connect to its server (QA.9).
    rejoin_offers: Mutex<HashMap<ServerId, String>>,
    /// One-off passwords typed in the wrong-password dialog (FR-2.59), used instead of the
    /// saved one until the server's connection ends. Never logged.
    password_overrides: Mutex<HashMap<ServerId, String>>,
    /// Joins retried with a channel password, until the server answers (FR-2.78).
    password_attempts: Mutex<channel_password::Attempts>,
    core: Mutex<Core>,
    /// Link previews and video cards for chat links (FR-1.49, FR-1.50); also the image cache
    /// of full-size chat images.
    previews: Arc<crate::web::LinkPreviews>,
    /// Answers of the public server query behind the `mumble://` link card (issue #175).
    queries: Arc<crate::server_query::ServerQueries>,
    /// The public server browser's list source and ping pacing (issue #68).
    public_servers: crate::public_servers::PublicServers,
    /// Full-size image transfers with other Mumcord clients (FR-1.60c).
    full_images: crate::full_image::ServerTransfers,
    /// Direct connections to other Mumcord users (FR-2.35).
    direct: crate::p2p::Direct,
    /// Relays announced on the servers (spec 04).
    relays: crate::peer::Relays,
    /// "Help improve Mumcord" (issue #908).
    telemetry: crate::telemetry::TelemetryState,
    /// Shared "now playing" status (FR-1.58).
    now_playing: Mutex<crate::now_playing::NowPlaying>,
    /// Shared "now gaming" status (FR-1.59).
    now_gaming: Mutex<crate::now_gaming::NowGaming>,
    /// Lowering other applications while people talk (spec 28).
    other_apps: crate::other_apps::OtherApps,
    user_stats: Mutex<crate::stats::UserStatsHub>,
    /// Ban lists held in memory while the Server administration window is open (issue #254).
    ban_lists: Mutex<crate::banlist::BanLists>,
    /// Menu entries the servers announced for their connection (spec 24).
    context_actions: Mutex<crate::context_actions::ContextActions>,
    /// What the open kick and ban dialogs hold per connection (issue #253).
    admin: Mutex<crate::admin::Admin>,
    channel_admin: Mutex<crate::channel_admin::ChannelAdmin>,
    /// Channels heard through listening, per connected server (spec 17).
    listened: crate::follow::Listened,
    channel_acls: Mutex<crate::channel_acl::ChannelAcls>,
    /// The registered users held in memory while the Registered users tab is open (issue #256).
    registered: Mutex<crate::registered::Registered>,
    /// Other Mumcord users on each server (FR-1.61).
    mumcord: crate::mumcord::ServerPeers,
    /// Chat and message requests per server (issue #141).
    pm_requests: crate::pm_rules::ServerRequests,
    /// Edits and deletions of chat messages on each server (spec 21).
    message_changes: crate::msgedit::Changes,
    reactions: crate::react::Reactions,
    /// Blocked users of every own identity (issue #140).
    blocked: crate::blocking::BlockList,
    /// History sync with other Mumcord users (FR-1.60).
    history_sync: Arc<Mutex<crate::history_sync::HistorySync>>,
    /// Images of synced messages still being fetched (FR-1.60f).
    history_images: crate::history_sync::HistoryImages,
    /// What the last import from the official Mumble client added, for its undo (issue #66).
    #[cfg(feature = "mumble-import")]
    mumble_import: Mutex<Option<mumble_import::LastImport>>,
    /// Positional audio (FR-1.41).
    #[cfg(feature = "positional")]
    positional: crate::positional::Positional,
    /// The installed Mumble plugins (spec 19), once the app has opened them.
    #[cfg(feature = "mumble-plugins")]
    mumble_plugins: std::sync::OnceLock<crate::mumble_plugins::MumblePluginManager>,
    /// The Game plugins (spec 19 section 16), once the app has opened them.
    #[cfg(feature = "mumble-plugins")]
    game_plugins: std::sync::OnceLock<crate::game_plugins::GamePluginManager>,
    /// Watch parties in the user's channels (FR-2.39).
    watch_parties: crate::watch_party::ServerParties,
    /// Screen shares in the user's channels (FR-2.42).
    screen_shares: crate::screen_share::ServerShares,
    cameras: crate::camera::session::ServerCameras,
    camera_signals: crate::camera::signal::CameraSignals,
    /// Screen share encoder probe and self-tests (FR-7.55, FR-7.56).
    screen_encoders: Arc<crate::screen_share::encoder::Encoders>,
    /// Packet inspector capture, shared by every connection (issue #60).
    inspector: Arc<crate::inspector::Inspector>,
    /// File sharing: own shares and the cards of received offers (spec 07).
    files: crate::files::FileSharing,
}

#[derive(Default)]
struct Core {
    /// Every server that is connecting, connected, reconnecting or waiting for a trust
    /// decision. A server leaves its slot when it is disconnected.
    slots: HashMap<ServerId, Slot>,
    /// Last generation handed out; never reused, so tasks of a removed slot stay stale.
    generations: u64,
    /// The server that carries voice (FR-2.2); `None` while every server is read-only.
    voice_server: Option<ServerId>,
    /// The server the voice pipeline is bound to: the voice server, else the earliest
    /// connected server (read-only there, as with a single server).
    audio_server: Option<ServerId>,
    audio: Option<Audio>,
    pipeline: Option<VoicePipeline>,
    mic_test: Option<MicTest>,
    /// The channel audio profile in effect (issue #171); `None` runs on the global settings.
    channel_audio: Option<ActiveAudioProfile>,
    /// Devices to switch back to once the running mic test ends, when it ran on devices the
    /// caller did not save (wizard rerun, #149).
    mic_test_restore: Option<(Option<String>, Option<String>)>,
    /// The call recording running on the voice server (spec 26).
    recording: Option<recording::ActiveRecording>,
}

/// Devices a microphone test runs on instead of the stored ones (wizard rerun, #149).
/// They are never saved; the test switches to them and back to the stored ones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MicTestDevices {
    pub input: Option<String>,
    pub output: Option<String>,
}

/// One server's connection.
struct Slot {
    machine: Machine,
    generation: u64,
    /// [`Engine::reconnect_now`] for this connection's supervisor.
    wake: Arc<ReconnectNow>,
    supervisor: Option<JoinHandle<()>>,
    session: Option<Session>,
    pending_trust: Option<PendingTrust>,
    self_voice: SelfVoice,
    people: People,
    /// What the usage report of this connection gathers (issue #908).
    telemetry: crate::telemetry::ConnectionTrack,
}

impl Core {
    fn session(&self, server_id: ServerId) -> EngineResult<&Session> {
        self.slots
            .get(&server_id)
            .and_then(|slot| slot.session.as_ref())
            .ok_or_else(EngineError::not_connected)
    }

    /// The connected server that was started first (lowest generation).
    fn earliest_connected(&self) -> Option<ServerId> {
        self.slots
            .iter()
            .filter(|(_, slot)| slot.session.is_some())
            .min_by_key(|(_, slot)| slot.generation)
            .map(|(id, _)| *id)
    }
}

/// See [`Engine::downgrade`].
#[derive(Clone)]
pub(crate) struct WeakEngine(std::sync::Weak<Inner>);

impl WeakEngine {
    pub fn upgrade(&self) -> Option<Engine> {
        self.0.upgrade().map(|inner| Engine { inner })
    }

    /// Whether this points at `engine`.
    pub fn is(&self, engine: &Engine) -> bool {
        std::ptr::eq(self.0.as_ptr(), Arc::as_ptr(&engine.inner))
    }
}

/// A live connection.
struct Session {
    server_id: ServerId,
    handle: Handle,
    transport: Option<Arc<VoiceTransport>>,
    pump: mpsc::UnboundedSender<PumpCmd>,
    /// Channel offered for rejoining until the user turns voice on (QA.9).
    rejoin_offer: Option<u32>,
    /// Where the server put the user on connect, before any rejoin (FR-1.48b).
    default_channel_id: Option<u32>,
    description_requests: description::DescriptionRequests,
    /// TLS certificate details of this connection for the server info panel (FR-1.10).
    tls: Option<ServerCert>,
}

/// Commands to the session task.
enum PumpCmd {
    /// New packet input of the mixer (`None` while the mic test borrows the devices).
    Packets(Option<PacketSender>),
}

struct PendingTrust {
    fingerprint: String,
    /// The certificate trusted before, if the server now presents a different one.
    previous: Option<String>,
    channel_path: Option<Vec<String>>,
    rejoin: Option<String>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Maps store errors to engine errors.
pub(crate) fn store_error(err: mumcord_store::Error) -> EngineError {
    use mumcord_store::Error as E;
    let kind = match &err {
        E::SecureStorage(_) | E::CorruptStoredIdentity | E::SecretUnavailable => {
            ErrorKind::SecureStorageUnavailable
        }
        E::Pkcs12WrongPassword => ErrorKind::WrongPassword,
        E::Pkcs12(_) | E::Pkcs12NoIdentity | E::EmptyIdentityName => ErrorKind::InvalidInput,
        E::InvalidVolume(_) | E::InvalidPort => ErrorKind::InvalidInput,
        E::InvalidIdentityLabel { .. } | E::LastIdentity => ErrorKind::InvalidInput,
        E::DuplicateIdentity => ErrorKind::DuplicateIdentity,
        E::InvalidBackgroundImage => ErrorKind::InvalidInput,
        E::UnknownServer(_) | E::UnknownIdentity(_) | E::UnknownBackgroundImage(_) => {
            ErrorKind::NotFound
        }
        _ => ErrorKind::Internal,
    };
    EngineError::new(kind, err.to_string())
}

impl Engine {
    /// Opens the store in `data_dir` and applies the saved settings. Background tasks run on
    /// `rt`. Returns the engine and its event stream.
    pub fn new(
        data_dir: &Path,
        secrets: SecretStore,
        rt: Runtime,
    ) -> EngineResult<(Self, EventReceiver)> {
        Self::open(data_dir, secrets, rt, None, true)
    }

    /// Like [`new`](Self::new), but without the background probe of the screen share encoders:
    /// for tests in other crates that build many engines and must not exit the process while a
    /// native encoder library runs on the probe thread.
    #[cfg(feature = "test-util")]
    pub fn without_encoder_probe(
        data_dir: &Path,
        secrets: SecretStore,
        rt: Runtime,
    ) -> EngineResult<(Self, EventReceiver)> {
        Self::open(data_dir, secrets, rt, None, false)
    }

    /// Like [`new`](Self::new), but the embedding app captures and plays the audio itself and
    /// moves it through the endpoints of [`mumcord_audio::io::external`] (phones, Epic 5: only
    /// the system's voice-communication session gives echo cancellation and call routing).
    /// The engine's own echo canceller stays off, see
    /// [`echo_cancellation_mode`](Self::echo_cancellation_mode).
    pub fn with_external_audio(
        data_dir: &Path,
        secrets: SecretStore,
        rt: Runtime,
        audio: ExternalAudio,
    ) -> EngineResult<(Self, EventReceiver)> {
        Self::open(data_dir, secrets, rt, Some(audio), true)
    }

    fn open(
        data_dir: &Path,
        secrets: SecretStore,
        rt: Runtime,
        external_audio: Option<ExternalAudio>,
        probe_encoders: bool,
    ) -> EngineResult<(Self, EventReceiver)> {
        std::fs::create_dir_all(data_dir).map_err(|e| {
            EngineError::new(
                ErrorKind::Io,
                format!("creating the data folder failed: {e}"),
            )
        })?;
        let store = Store::open(data_dir).map_err(store_error)?;
        // Before anything writes a message: every channel message stored from here on gets
        // its reference key (spec 16 FR-16.24).
        store.set_ref_key_fn(crate::history_sync::v2::refkeys::store_ref_key);
        // Likewise every message stored from here on is in the search index (FR-16.32).
        store.set_search_text_fn(crate::history_sync::v2::searchindex::store_search_text);
        local::bootstrap_identities(&store, &secrets);
        crate::profile::backfill_server_avatars(&store, data_dir);
        let settings = store.settings().map_err(store_error)?;
        let rejoin_offers = store
            .voice_channels()
            .unwrap_or_else(|e| {
                tracing::warn!(error = %e, "reading the voice channels to rejoin failed");
                Vec::new()
            })
            .into_iter()
            .collect();
        let store = Arc::new(Mutex::new(store));
        let (tx, rx) = mpsc::unbounded_channel();
        let read_aloud = {
            let tx = tx.clone();
            crate::read_aloud::ReadAloud::new(
                &rt,
                mumcord_speech::Speech::new(&rt),
                settings.read_aloud.clone(),
                move |status| {
                    let _ = tx.send((None, EngineEvent::ReadAloudChanged(status)));
                },
            )
        };
        let events = Events {
            tx,
            sounds: SoundHub::from_store(
                store.clone(),
                crate::sound_packs::SoundLibrary::new(data_dir),
            ),
            read_aloud,
            friends: FriendHub::new(store.clone(), rt.clone()),
            plugins: Arc::default(),
            #[cfg(feature = "mumble-plugins")]
            mumble: Arc::default(),
            routing: Arc::default(),
            server: None,
        };
        {
            // Notices of the hub's own events (#1115) belong to the server with the voice
            // pipeline, like its sounds.
            let tx = events.tx.clone();
            let routing = events.routing.clone();
            events.sounds.set_notices(Box::new(move |notice| {
                let server = load_server(&routing.audio);
                let _ = tx.send((server, EngineEvent::EventNotice(notice)));
            }));
        }
        let controls = Arc::new(DspControls::default());
        // `mumcord-codec` cannot carry the rnnoise-rs git dependency, so the engine supplies the
        // implementation for that backend.
        noise_backend::register(&controls);
        let echo = if external_audio.is_some() {
            EchoCancellationMode::System
        } else {
            EchoCancellationMode::Engine
        };
        local::apply_dsp(&controls, &settings, echo);
        let meter = Arc::new(Meter::default());
        crate::voice::spawn_meter(&rt, controls.clone(), meter.clone(), events.clone());
        let voice = Arc::new(VoiceShared::default());
        let blocked = crate::blocking::load(&lock(&store));
        let queries = Arc::new(crate::server_query::ServerQueries::default());
        let inner = Arc::new(Inner {
            rt,
            data_dir: data_dir.to_path_buf(),
            store,
            secrets: Arc::new(secrets),
            audio_start: tokio::sync::Mutex::new(()),
            audio_devices_migrated: std::sync::Once::new(),
            external_audio,
            bitrate_limit_kbps: AtomicU32::new(0),
            events,
            controls,
            meter,
            voice: voice.clone(),
            reconnects: AtomicU32::new(0),
            active_whisper: Mutex::new(None),
            rejoin_offers: Mutex::new(rejoin_offers),
            password_overrides: Mutex::new(HashMap::new()),
            password_attempts: Mutex::default(),
            previews: Arc::new(crate::web::LinkPreviews::new(
                settings
                    .link_previews_on_disk
                    .then(|| data_dir.join("link-previews")),
                crate::web::LinkPreviews::app_policy(),
                crate::web::fetch::Timeouts::default(),
            )),
            queries: queries.clone(),
            public_servers: crate::public_servers::PublicServers::new(queries),
            full_images: crate::full_image::ServerTransfers::default(),
            files: crate::files::FileSharing::default(),
            direct: crate::p2p::Direct::default(),
            relays: crate::peer::Relays::default(),
            telemetry: crate::telemetry::TelemetryState::default(),
            core: Mutex::new(Core::default()),
            now_playing: Mutex::new(crate::now_playing::NowPlaying::new(settings.now_playing)),
            other_apps: crate::other_apps::OtherApps::start(data_dir, &settings),
            now_gaming: Mutex::new(crate::now_gaming::NowGaming::new(settings.now_gaming)),
            user_stats: Mutex::default(),
            ban_lists: Mutex::default(),
            context_actions: Mutex::default(),
            admin: Mutex::default(),
            channel_admin: Mutex::default(),
            listened: Mutex::default(),
            channel_acls: Mutex::default(),
            registered: Mutex::default(),
            mumcord: Mutex::default(),
            pm_requests: Mutex::default(),
            message_changes: crate::msgedit::Changes::default(),
            reactions: crate::react::Reactions::default(),
            blocked: Mutex::new(blocked),
            history_sync: Arc::default(),
            history_images: crate::history_sync::HistoryImages::default(),
            #[cfg(feature = "mumble-import")]
            mumble_import: Mutex::default(),
            watch_parties: Mutex::default(),
            screen_shares: Mutex::default(),
            cameras: Mutex::default(),
            camera_signals: crate::camera::signal::CameraSignals::default(),
            screen_encoders: Arc::default(),
            inspector: Arc::default(),
            #[cfg(feature = "positional")]
            positional: crate::positional::Positional::new(
                voice.positional.clone(),
                &settings.positional,
            ),
            #[cfg(feature = "mumble-plugins")]
            mumble_plugins: std::sync::OnceLock::new(),
            #[cfg(feature = "mumble-plugins")]
            game_plugins: std::sync::OnceLock::new(),
        });
        let engine = Self { inner };
        engine.inner.direct.bind(engine.downgrade());
        engine.inner.relays.bind(engine.downgrade());
        engine.inner.files.bind(&engine);
        engine.inner.history_images.bind(&engine);
        engine.inner.message_changes.bind(&engine);
        engine.inner.reactions.bind(&engine);
        lock(&engine.inner.screen_shares).engine = Some(engine.downgrade());
        lock(&engine.inner.cameras).engine = Some(engine.downgrade());
        #[cfg(feature = "positional")]
        engine.positional_poll_restart();
        engine
            .link_previews()
            .set_max_age_days(settings.preview_cache_days);
        engine.start_maintenance();
        engine.start_chat_flush();
        engine.start_ref_key_fill();
        engine.start_search_index_fill();
        // Unit tests build many engines; none of them needs the encoder probe.
        if probe_encoders && !cfg!(test) {
            engine
                .inner
                .screen_encoders
                .start(engine.store_handle(), engine.events().clone());
        }
        Ok((engine, EventReceiver(rx)))
    }

    /// The notification-sound hub; the client reaches the plugin-sound mixer through it.
    pub fn sound_hub(&self) -> Arc<SoundHub> {
        Arc::clone(self.inner.events.sounds())
    }

    /// Plays a short sound on the output device, for the "Test sound" button. Only audible
    /// while voice audio runs (the popover is only reachable then).
    pub fn audio_test_sound(&self) {
        let sounds = self.inner.events.sounds();
        sounds.play_test(crate::sounds::Sound::Message, &sounds.sound_settings());
    }

    /// Plays the connect sound of `theme` for the sound theme preview (#325), whether or not
    /// that theme is saved yet. Like the test sound, only audible while voice audio runs.
    pub fn preview_sound_theme(&self, theme: mumcord_store::SoundTheme) {
        let sounds = self.inner.events.sounds();
        let theme_only = mumcord_store::SoundSettings {
            theme,
            pack: None,
            custom: Vec::new(),
            ..sounds.sound_settings()
        };
        sounds.preview(mumcord_store::NotifyEvent::VoiceJoin, &theme_only);
    }

    /// The ▶ preview of one event's sound in the saved theme (#1114, #1115). A new preview stops
    /// the previous one; only audible while voice audio runs.
    pub fn preview_event_sound(&self, event: mumcord_store::NotifyEvent) {
        let sounds = self.inner.events.sounds();
        sounds.preview(event, &sounds.sound_settings());
    }

    /// Plays the sound of an event the UI notifies about (#1115: the server-wide presence and
    /// plugin activity), subject to its choice, deafness and Do Not Disturb like every sound.
    pub fn play_event_sound(&self, sound: crate::sounds::Sound) {
        self.inner.events.sounds().play(sound);
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        // No encoder probe may outlive the engine: a native encoder library still running at
        // process exit crashes the exit.
        self.screen_encoders.shut_down();
    }
}

impl Inner {
    fn ctx(&self, session: &Session) -> SessionCtx {
        SessionCtx {
            server_id: session.server_id,
            handle: session.handle.clone(),
            store: self.store.clone(),
            events: self.events.for_server(session.server_id),
        }
    }
}
