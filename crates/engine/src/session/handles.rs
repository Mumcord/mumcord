//! The engine's handles to its shared state, for the other modules of the crate.

use std::path::Path;
use std::sync::{Arc, Mutex};

use mumcord_audio::dsp::DspControls;
use mumcord_store::{Identity, ServerId, Store};
use tokio::runtime::Handle as Runtime;

use super::{Engine, EngineResult, Events, SessionCtx, WeakEngine, lock};
use crate::voice::VoiceShared;

impl Engine {
    /// Shared DSP switches; push-to-talk key state goes to `set_ptt_pressed`.
    pub(crate) fn active_whisper(&self) -> &Mutex<Option<crate::whisper::ActiveWhisper>> {
        &self.inner.active_whisper
    }

    pub fn dsp_controls(&self) -> Arc<DspControls> {
        self.inner.controls.clone()
    }

    /// Context of the connected session of `server_id`.
    pub fn session_ctx_for(&self, server_id: ServerId) -> EngineResult<SessionCtx> {
        let core = lock(&self.inner.core);
        core.session(server_id).map(|s| self.inner.ctx(s))
    }

    /// Contexts of every connected session, for the features shared on all servers.
    pub(crate) fn session_ctxs(&self) -> Vec<SessionCtx> {
        let core = lock(&self.inner.core);
        core.slots
            .values()
            .filter_map(|slot| slot.session.as_ref())
            .map(|s| self.inner.ctx(s))
            .collect()
    }

    /// Context of the session the voice pipeline is bound to (positional audio, FR-2.2).
    #[cfg(feature = "positional")]
    pub(crate) fn voice_ctx(&self) -> Option<SessionCtx> {
        let core = lock(&self.inner.core);
        let server_id = core.audio_server?;
        core.session(server_id).ok().map(|s| self.inner.ctx(s))
    }

    /// The app data directory given to `Engine::new`.
    pub(crate) fn data_dir(&self) -> &Path {
        &self.inner.data_dir
    }

    /// Lowering other applications while people talk (spec 28).
    pub(crate) fn other_apps(&self) -> &crate::other_apps::OtherApps {
        &self.inner.other_apps
    }

    /// Background task runtime.
    pub(crate) fn runtime(&self) -> &Runtime {
        &self.inner.rt
    }

    /// The guarded web fetcher and preview cache (also used for now-playing covers).
    pub(crate) fn link_previews(&self) -> &crate::web::LinkPreviews {
        &self.inner.previews
    }

    pub(crate) fn link_previews_arc(&self) -> Arc<crate::web::LinkPreviews> {
        self.inner.previews.clone()
    }

    pub(crate) fn full_image_transfers(&self) -> &crate::full_image::ServerTransfers {
        &self.inner.full_images
    }

    pub(crate) fn now_playing_state(&self) -> &Mutex<crate::now_playing::NowPlaying> {
        &self.inner.now_playing
    }

    pub(crate) fn files(&self) -> &crate::files::FileSharing {
        &self.inner.files
    }

    pub(crate) fn direct(&self) -> &crate::p2p::Direct {
        &self.inner.direct
    }

    pub(crate) fn relays(&self) -> &crate::peer::Relays {
        &self.inner.relays
    }

    /// The default identity from secure storage; `None` before the wizard created one.
    /// Direct (peer-to-peer) connections always use it, whatever the servers use.
    pub(crate) async fn stored_identity(&self) -> EngineResult<Option<Identity>> {
        let Some(id) = self.inner.default_identity_id().await? else {
            return Ok(None);
        };
        self.inner.identity_by_id(id).await
    }

    pub(crate) fn mumcord_state(&self) -> &crate::mumcord::ServerPeers {
        &self.inner.mumcord
    }

    pub(crate) fn pm_requests_state(&self) -> &crate::pm_rules::ServerRequests {
        &self.inner.pm_requests
    }

    pub(crate) fn message_changes(&self) -> &crate::msgedit::Changes {
        &self.inner.message_changes
    }

    pub(crate) fn reactions(&self) -> &crate::react::Reactions {
        &self.inner.reactions
    }

    pub(crate) fn blocked_state(&self) -> &crate::blocking::BlockList {
        &self.inner.blocked
    }

    pub(crate) fn watch_party_state(&self) -> &crate::watch_party::ServerParties {
        &self.inner.watch_parties
    }

    pub(crate) fn screen_share_state(&self) -> &crate::screen_share::ServerShares {
        &self.inner.screen_shares
    }

    pub(crate) fn camera_state(&self) -> &crate::camera::session::ServerCameras {
        &self.inner.cameras
    }

    pub(crate) fn screen_encoders(&self) -> &crate::screen_share::encoder::Encoders {
        &self.inner.screen_encoders
    }

    pub(crate) fn voice_shared(&self) -> &Arc<VoiceShared> {
        &self.inner.voice
    }

    pub(crate) fn now_gaming_state(&self) -> &Mutex<crate::now_gaming::NowGaming> {
        &self.inner.now_gaming
    }

    pub(crate) fn user_stats_state(&self) -> &Mutex<crate::stats::UserStatsHub> {
        &self.inner.user_stats
    }

    pub(crate) fn ban_lists_state(&self) -> &Mutex<crate::banlist::BanLists> {
        &self.inner.ban_lists
    }

    pub(crate) fn context_actions_state(&self) -> &Mutex<crate::context_actions::ContextActions> {
        &self.inner.context_actions
    }

    /// What the open kick and ban dialogs hold (issue #253).
    pub(crate) fn channel_acl_state(&self) -> &Mutex<crate::channel_acl::ChannelAcls> {
        &self.inner.channel_acls
    }

    pub(crate) fn listened_state(&self) -> &crate::follow::Listened {
        &self.inner.listened
    }

    pub(crate) fn channel_admin_state(&self) -> &Mutex<crate::channel_admin::ChannelAdmin> {
        &self.inner.channel_admin
    }

    pub(crate) fn admin_state(&self) -> &Mutex<crate::admin::Admin> {
        &self.inner.admin
    }

    /// What the open Registered users tab holds (issue #256).
    pub(crate) fn registered_state(&self) -> &Mutex<crate::registered::Registered> {
        &self.inner.registered
    }

    pub(crate) fn history_sync_state(&self) -> &Mutex<crate::history_sync::HistorySync> {
        &self.inner.history_sync
    }

    pub(crate) fn history_sync_arc(&self) -> Arc<Mutex<crate::history_sync::HistorySync>> {
        self.inner.history_sync.clone()
    }

    pub(crate) fn history_images(&self) -> &crate::history_sync::HistoryImages {
        &self.inner.history_images
    }

    #[cfg(feature = "positional")]
    pub(crate) fn positional(&self) -> &crate::positional::Positional {
        &self.inner.positional
    }

    /// Opens the installed Mumble plugins (spec 19) and starts those the user has switched
    /// on. `no_mumble_plugins` keeps all of them stopped for this run (FR-19.4). The app
    /// calls this once at its start; later calls return the same manager.
    #[cfg(feature = "mumble-plugins")]
    pub async fn open_mumble_plugins(
        &self,
        no_mumble_plugins: bool,
    ) -> crate::mumble_plugins::MumblePluginResult<crate::mumble_plugins::MumblePluginManager> {
        use crate::mumble_plugins::{MumblePluginManager, MumblePluginsConfig, SessionApi};
        if let Some(manager) = self.inner.mumble_plugins.get() {
            return Ok(manager.clone());
        }
        let config = MumblePluginsConfig {
            // The audio threads of every connection look for plugins with audio access here.
            audio: self.inner.voice.plugin_audio.clone(),
            ..MumblePluginsConfig::new(&self.inner.data_dir, no_mumble_plugins)
        };
        let manager = MumblePluginManager::new(
            self.inner.store.clone(),
            self.inner.rt.clone(),
            config,
            Arc::new(SessionApi {
                sessions: self.inner.events.mumble().clone(),
                controls: self.inner.controls.clone(),
                voice: self.inner.voice.clone(),
                actions: crate::mumble_plugins::Actions {
                    engine: self.downgrade(),
                    rt: self.inner.rt.clone(),
                    controls: self.inner.controls.clone(),
                },
            }),
        )?;
        let manager = self.inner.mumble_plugins.get_or_init(|| manager).clone();
        manager.follow(self.inner.events.mumble());
        manager.start().await;
        Ok(manager)
    }

    /// Opens the Game plugins (spec 19 section 16): carries over the plugins that were
    /// turned on before approvals existed, once, and starts the enabled ones while positional
    /// audio is on. `plugin_dir` is Mumcord's own Game plugin folder, `managed` the ids of the
    /// installed Mumble plugins. The app calls this once at its start; later calls return the
    /// same manager.
    #[cfg(feature = "mumble-plugins")]
    pub async fn open_game_plugins(
        &self,
        config: crate::game_plugins::GamePluginsConfig,
        managed: &[String],
    ) -> crate::game_plugins::GamePluginResult<crate::game_plugins::GamePluginManager> {
        use crate::game_plugins::GamePluginManager;
        if let Some(manager) = self.inner.game_plugins.get() {
            return Ok(manager.clone());
        }
        let manager =
            GamePluginManager::new(self.inner.store.clone(), self.inner.rt.clone(), config);
        let manager = self.inner.game_plugins.get_or_init(|| manager).clone();
        manager.open(managed, self.positional().enabled()).await?;
        Ok(manager)
    }

    /// The Game plugins; `None` until [`open_game_plugins`](Self::open_game_plugins) ran.
    #[cfg(feature = "mumble-plugins")]
    pub fn game_plugins(&self) -> Option<&crate::game_plugins::GamePluginManager> {
        self.inner.game_plugins.get()
    }

    /// The installed Mumble plugins; `None` until
    /// [`open_mumble_plugins`](Self::open_mumble_plugins) ran.
    #[cfg(feature = "mumble-plugins")]
    pub fn mumble_plugins(&self) -> Option<&crate::mumble_plugins::MumblePluginManager> {
        self.inner.mumble_plugins.get()
    }

    /// Changes whenever a Mumble plugin changed Mumcord's settings (FR-19.48), so the app can
    /// show the new values.
    #[cfg(feature = "mumble-plugins")]
    pub fn mumble_plugins_settings_changes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.inner.events.mumble().settings_changes()
    }

    /// Tells the Mumble plugins which server the window shows: it is the "active server
    /// connection" of the Mumble API (FR-19.34). Until the app says so, and while that server
    /// is not connected, the server connected for the longest time stands in.
    #[cfg(feature = "mumble-plugins")]
    pub fn mumble_plugins_select_server(&self, server_id: Option<ServerId>) {
        self.inner.events.mumble().select(server_id);
    }

    pub(crate) fn events(&self) -> &Events {
        &self.inner.events
    }

    /// A handle for background tasks that must not keep the engine alive.
    pub(crate) fn downgrade(&self) -> WeakEngine {
        WeakEngine(Arc::downgrade(&self.inner))
    }

    /// The store, also while disconnected (history commands, B14; the plugin service).
    pub fn store_handle(&self) -> Arc<Mutex<Store>> {
        self.inner.store.clone()
    }
}
