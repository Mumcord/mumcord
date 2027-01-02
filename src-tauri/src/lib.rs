//! Tauri shell: registers plugins and exposes the engine to the UI via typed commands.

mod autostart;
mod aux_window;
mod browser;
mod cache_dirs;
mod commands;
mod deeplink;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod desktop_entry;
mod display;
mod dnd;
#[cfg(target_os = "linux")]
mod freeze;
mod fullscreen;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod glib_log;
#[cfg(target_os = "linux")]
mod gst_plugins;
mod hotkeys;
mod ingame_overlay;
mod kde;
#[cfg(target_os = "linux")]
mod kde_x11;
mod newer_profile;
mod notifications;
mod now_gaming;
mod now_playing;
mod plugins;
mod portable;
#[cfg(unix)]
use mumcord_rpc::private_dir;
mod ptt;
mod remote_control;
mod screen_frames;
// The single-instance handover the plugin covers on the other platforms (FR-13.12).
#[cfg(target_os = "freebsd")]
mod single_instance;
mod tray;
// Which release channel the settings show; the same rule everywhere, see the module.
mod update_channel;
// The companion update notice (spec 18) sits beside the updater but runs on every platform,
// FreeBSD included, so it and the release-list reading it shares are declared here.
#[path = "updater/companion.rs"]
mod companion;
#[path = "updater/listed.rs"]
mod listed;
// FreeBSD has no in-app updater: `pkg` owns the install (see updater_freebsd.rs).
#[cfg(test)]
mod test_support;
#[cfg(not(target_os = "freebsd"))]
mod updater;
#[cfg(target_os = "freebsd")]
#[path = "updater_freebsd.rs"]
mod updater;
mod version;
mod watch_player;
#[cfg(target_os = "linux")]
mod webkit_compositing;
#[cfg(target_os = "windows")]
mod webview2;
mod window;

use mumcord_engine::{Engine, EngineEvent, SecretStore, diag};
use tauri::{AppHandle, Manager};
use tauri_specta::{Builder, Event, collect_commands, collect_events};

use commands::{
    admin, app, audio, blocking, channel_admin, channel_audio, channels, chat, diagnostics,
    dropped, follow, friends, history, identity, links, mumble_import, notifications as notify,
    people, phone_transfer, pm_overview, pm_rules, profile, servers, session, settings,
};

/// Path of the generated TypeScript bindings, relative to this crate.
// Only debug builds and tests regenerate the bindings.
#[cfg(any(debug_assertions, test))]
const BINDINGS_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../ui/src/bindings/commands.ts"
);

/// Collects all typed commands and events shared with the UI (contract: docs/engine-api.md).
fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        // Preserve the UI's tagged-result contract; newer Specta releases default to throwing.
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
        // One TS type per Rust type: `Option` fields stay required `T | null` instead of
        // splitting every type into `_Serialize`/`_Deserialize` variants.
        .disable_serde_phases()
        // No command names it: it travels as the `message` of a `mumblePlugin` error.
        .typ::<commands::mumble_plugins::MumblePluginFailure>()
        .commands(collect_commands![
            identity::identity_get,
            identity::identity_list,
            identity::identity_create,
            identity::identity_import,
            identity::identity_rename,
            identity::identity_export,
            identity::identity_delete,
            identity::identity_set_default,
            identity::server_set_identity,
            phone_transfer::phone_transfer_start,
            phone_transfer::phone_transfer_cancel,
            mumble_import::mumble_import_scan,
            mumble_import::mumble_import_apply,
            mumble_import::mumble_import_undo,
            servers::servers_list,
            servers::server_add,
            servers::server_test_connection,
            servers::server_update,
            servers::server_remove,
            servers::servers_reorder,
            servers::server_set_always_connect,
            servers::server_set_notifications_muted,
            servers::server_set_group_mentions_muted,
            servers::server_set_p2p_mode_override,
            servers::server_set_theme,
            servers::parse_mumble_link,
            session::connect,
            session::disconnect,
            session::reconnect_cancel,
            session::connections_list,
            session::voice_server_get,
            session::session_snapshot,
            session::connection_stats,
            session::latency_estimate,
            session::cert_trust_pending,
            session::cert_trust_decide,
            session::set_self_mute,
            session::set_self_deaf,
            channels::channel_join,
            channels::voice_leave,
            channels::channel_join_with_password,
            channels::channel_passwords,
            channels::channel_password_rename,
            channels::channel_passwords_remove,
            channels::access_token_known,
            channels::access_token_add,
            channels::channel_description_request,
            people::person_move,
            people::person_set_volume,
            people::person_set_share_volume,
            people::person_set_local_mute,
            people::person_set_note,
            people::person_profile,
            admin::ban_list_open,
            admin::ban_list_save,
            admin::ban_list_close,
            admin::person_target,
            admin::person_kick,
            admin::person_ban,
            admin::person_action_close,
            admin::person_moderate,
            admin::registered_users_open,
            admin::registered_user_rename,
            admin::registered_user_unregister,
            admin::registered_user_groups,
            admin::registered_users_close,
            channel_admin::channel_create,
            channel_admin::channel_edit,
            channel_admin::channel_remove,
            channel_admin::channel_acl_read,
            channel_admin::channel_acl_save,
            channel_admin::channel_password_save,
            channel_admin::channel_acl_evaluate,
            channel_admin::channel_acl_lockout,
            admin::person_set_server_mute,
            admin::person_set_server_deafen,
            admin::person_set_priority_speaker,
            admin::person_register,
            admin::person_move_all,
            friends::friends_list,
            friends::friend_add,
            friends::friend_remove,
            pm_rules::pm_requests,
            pm_rules::pm_request_accept,
            pm_rules::pm_request_decline,
            pm_rules::chat_request_send,
            pm_rules::accepted_conversations,
            pm_rules::accepted_conversation_revoke,
            blocking::blocked_users,
            blocking::block_user,
            blocking::block_cert,
            blocking::unblock,
            pm_overview::private_conversations,
            pm_overview::pm_conversation_prefs,
            pm_overview::pm_conversation_set_pinned,
            pm_overview::pm_conversation_mute,
            pm_overview::pm_conversation_unmute,
            chat::send_channel_message,
            chat::send_private_message,
            chat::edit_message,
            chat::message_react,
            chat::delete_message,
            chat::message_change_retry,
            chat::message_change_discard,
            chat::message_show_reported,
            chat::quote_keys,
            chat::save_image,
            chat::copy_image,
            chat::save_text,
            chat::copy_text,
            dropped::read_dropped_image,
            dropped::clipboard_files,
            dropped::clipboard_image,
            commands::full_image::full_image_keep,
            commands::full_image::full_image_fetch,
            commands::full_image::full_image_cancel,
            commands::files::files_availability,
            commands::files::files_chip_add,
            commands::files::files_pick,
            commands::files::files_chip_remove,
            commands::files::files_send,
            commands::files::files_stop,
            commands::files::files_card,
            commands::files::files_download,
            commands::files::files_cancel,
            commands::files::files_save_folder,
            commands::files::files_save_folder_choose,
            commands::recording::recording_folder,
            commands::recording::recording_folder_choose,
            commands::recording::recording_folder_reset,
            commands::recording::recording_start,
            commands::recording::recording_stop,
            commands::recording::recording_status,
            commands::recording::recording_repair,
            commands::recording::recording_open_folder,
            commands::files::files_open,
            commands::files::files_open_folder,
            links::link_preview,
            links::open_link,
            links::mumble_link_stats,
            links::mumble_link_join,
            commands::public_servers::public_servers_list,
            commands::public_servers::public_server_ping,
            links::inline_image,
            links::audio_info,
            links::audio_file,
            links::audio_save,
            links::preview_dismiss,
            links::embed_player_open,
            links::embed_player_close,
            links::emoji_usage,
            links::emoji_use,
            links::gif_favorites,
            links::gif_favorite_add,
            links::gif_favorite_remove,
            links::gif_favorite_use,
            links::preview_cache_clear,
            commands::cache::cache_sizes,
            commands::cache::cache_clear,
            follow::channel_follow,
            follow::channel_unfollow,
            follow::channel_follow_all,
            follow::channel_unfollow_all,
            commands::listen::channel_listen,
            commands::listen::channel_unlisten,
            commands::listen::channel_set_listen_volume,
            commands::listen::channel_set_listen_lowering,
            commands::listen::listen_set_lowered_level,
            commands::other_apps::other_apps_availability,
            commands::other_apps::other_apps_running,
            commands::other_apps::other_apps_set_talking,
            follow::conversation_mark_read,
            follow::conversation_shown,
            history::history_load,
            history::history_clear,
            history::history_cleared_at,
            history::history_set_saving,
            history::history_sync_request,
            history::history_search_local,
            history::history_search_holders,
            history::history_search_remote,
            history::history_search_context,
            history::history_image_load,
            profile::set_own_avatar,
            profile::default_avatar_get,
            profile::default_avatar_set,
            profile::set_own_comment,
            profile::register_self,
            settings::settings_get,
            settings::settings_update,
            settings::settings_default,
            settings::window_overlay_notice_pending,
            settings::window_overlay_notice_dismiss,
            settings::audio_device_notice_pending,
            settings::audio_device_notice_dismiss,
            audio::audio_devices,
            audio::bitrate_max,
            audio::system_echo_reference_status,
            audio::system_echo_reference_request_permission,
            audio::system_echo_reference_open_permission_settings,
            channel_audio::channel_audio_profiles,
            channel_audio::channel_audio_profile_set,
            channel_audio::active_audio_profile,
            audio::mic_test_start,
            audio::audio_test_sound,
            audio::audio_preview_sound_theme,
            audio::audio_preview_event_sound,
            commands::sound_packs::sound_packs_list,
            commands::sound_packs::sound_pack_pick,
            commands::sound_packs::sound_pack_preview_pending,
            commands::sound_packs::sound_pack_install,
            commands::sound_packs::sound_pack_remove,
            commands::sound_packs::sound_pack_preview,
            commands::sound_packs::custom_sound_pick,
            commands::sound_packs::custom_sound_preview,
            commands::sound_packs::custom_sound_save,
            commands::sound_packs::custom_sound_reset,
            audio::mic_test_stop,
            commands::whisper::whisper_setup,
            commands::whisper::whisper_targets_save,
            commands::whisper::whisper_key_check,
            commands::whisper::whisper_start,
            commands::whisper::whisper_stop,
            commands::hotkeys::hotkey_check,
            commands::hotkeys::hotkeys_status,
            commands::ptt::ptt_availability,
            commands::ptt::ptt_capture_key,
            commands::ptt::ptt_capture_cancel,
            commands::ptt::ptt_mouse_status,
            commands::ptt::ptt_session,
            commands::ptt::ptt_open_kde_x11_settings,
            commands::ptt::ptt_kde_x11_access,
            commands::ptt::ptt_kde_x11_allow_mouse,
            commands::ptt::ptt_kde_x11_undo,
            commands::remote_control::remote_control_state,
            app::close_choice,
            app::app_restart,
            app::app_start_painted,
            app::link_handler_status,
            app::link_handler_register,
            app::deep_link_take_pending,
            app::plugins_take_pending_link,
            commands::plugins::plugins_list,
            commands::plugins::plugins_shared_supported,
            commands::plugins::plugins_index,
            commands::plugins::plugin_install,
            commands::plugins::plugin_install_prepare,
            commands::plugins::plugin_index_image,
            commands::plugins::plugin_set_enabled,
            commands::plugins::plugin_set_permissions,
            commands::plugins::plugin_set_visibility,
            commands::plugins::plugin_set_notifications,
            commands::plugins::plugin_set_pinned,
            commands::plugins::plugin_remove,
            commands::plugins::plugin_updates,
            commands::plugins::plugin_update_review_prepare,
            commands::plugins::plugin_apply_update,
            commands::plugins::plugin_score,
            commands::plugins::plugin_confirm_update_high_risk,
            commands::plugins::plugin_skip_update_version,
            commands::plugins::plugin_websites,
            commands::plugins::plugin_platform_settings,
            commands::plugins::plugin_sound_meter,
            commands::plugins::plugin_set_platform_settings,
            commands::plugins::plugin_side_panel_width,
            commands::plugins::plugin_set_side_panel_width,
            commands::plugins::plugin_relay_availability,
            commands::plugins::plugin_relay_usage,
            commands::plugins::plugin_check_now,
            commands::plugins::plugin_export_data,
            commands::plugins::plugin_reset_data,
            commands::plugins::plugin_dev_load,
            commands::plugins::plugin_dev_reload,
            commands::plugins::plugin_dev_unload,
            commands::plugins::plugins_set_all_off,
            commands::plugins::plugin_set_badge,
            commands::plugins::plugin_diagnostics,
            commands::plugins::plugin_reenable_web,
            commands::plugins::plugin_frames_mute,
            commands::plugins::plugin_frames_mute_state,
            plugins::child_webview::plugin_frame_open,
            plugins::child_webview::plugin_frame_bounds,
            plugins::child_webview::plugin_frame_post,
            plugins::child_webview::plugin_frame_focus,
            plugins::child_webview::plugin_frame_close,
            commands::plugins::stage_activities,
            commands::plugins::stage_join,
            commands::plugins::stage_leave,
            commands::plugins::stage_visibility,
            commands::plugins::app_menu,
            commands::plugins::app_menu_activate,
            commands::plugins::plugin_asset,
            commands::plugins::plugins_ui_trees,
            commands::plugins::plugins_set_appearance,
            commands::plugins::plugins_set_page_theme,
            commands::plugins::plugin_ui_action,
            commands::plugins::plugin_ui_event,
            commands::plugins::plugins_mentioned,
            commands::plugins::plugins_replay_chat,
            commands::plugin_repos::plugin_repos_list,
            commands::plugin_repos::plugin_repo_preview,
            commands::plugin_repos::plugin_repo_add,
            commands::plugin_repos::plugin_repo_set_enabled,
            commands::plugin_repos::plugin_repo_remove,
            commands::plugin_repos::plugin_repo_review_key,
            commands::plugin_repos::plugin_repo_accept_key,
            commands::plugins::plugin_commands,
            commands::plugins::plugin_run_command,
            plugins::suggestions::plugin_suggestion_not_now,
            plugins::suggestions::plugin_suggestion_installed,
            plugins::suggestions::plugin_suggestions_dismiss_server,
            diagnostics::diagnostics_save,
            commands::crash::crash_list,
            commands::telemetry::telemetry_preview,
            commands::crash::crash_take_unseen,
            commands::crash::crash_read,
            commands::crash::crash_delete,
            commands::crash::crash_delete_all,
            commands::crash::crash_export,
            commands::crash::crash_upload,
            commands::crash::crash_upload_preview,
            commands::crash::crash_open_folder,
            commands::crash::log_open_folder,
            commands::crash::log_text,
            diagnostics::app_info,
            commands::inspector::packet_capture_set,
            commands::inspector::packet_capture_background,
            commands::inspector::packet_capture_poll,
            commands::inspector::packet_capture_clear,
            commands::inspector::packet_capture_export,
            commands::inspector::packet_inspector_open,
            commands::inspector::packet_inspector_close,
            commands::inspector::packet_inspector_share,
            commands::inspector::packet_inspector_view,
            commands::licences::licences_open,
            commands::licences::licences_close,
            commands::licences::window_look_share,
            commands::licences::window_look,
            commands::changelog::changelog_open,
            commands::changelog::changelog_close,
            commands::changelog::whats_new_mark_seen,
            notify::notify_message,
            notify::notify_activity,
            commands::dnd::dnd_state,
            commands::dnd::dnd_set,
            commands::read_aloud::read_aloud_say,
            commands::read_aloud::read_aloud_test,
            commands::read_aloud::read_aloud_skip,
            commands::read_aloud::read_aloud_stop_all,
            commands::read_aloud::read_aloud_check,
            commands::read_aloud::read_aloud_status,
            commands::dnd::dnd_set_follow_system,
            notify::notification_dismiss,
            commands::tray::tray_attention_set,
            commands::tray::plugin_details_open,
            commands::now_playing::now_playing_status,
            commands::now_playing::now_playing_cover,
            commands::now_gaming::now_gaming_status,
            commands::now_gaming::now_gaming_icon,
            commands::now_gaming::now_gaming_join,
            commands::positional::positional_status,
            commands::positional::positional_viewer_open,
            commands::positional::positional_viewer_close,
            commands::positional::game_plugins_list,
            commands::positional::game_plugin_set_enabled,
            commands::positional::game_plugin_consent,
            commands::positional::game_plugin_consent_cancel,
            commands::positional::game_plugin_approve,
            commands::positional::game_plugins_notice_dismiss,
            commands::mumble_plugins::mumble_plugins_list,
            commands::mumble_plugins::mumble_plugins_pick,
            commands::mumble_plugins::mumble_plugins_inspect,
            commands::mumble_plugins::mumble_plugins_approve_changed,
            commands::mumble_plugins::mumble_plugins_install,
            commands::mumble_plugins::mumble_plugins_cancel,
            commands::mumble_plugins::mumble_plugins_remove,
            commands::mumble_plugins::mumble_plugins_set_enabled,
            commands::mumble_plugins::mumble_plugins_set_permission,
            commands::mumble_plugins::mumble_plugins_set_sandbox,
            commands::mumble_plugins::mumble_plugins_key_event,
            commands::mumble_plugins::mumble_plugins_select_server,
            commands::ingame_overlay::ingame_overlay_state,
            commands::ingame_overlay::ingame_overlay_set_mode,
            commands::ingame_overlay::ingame_overlay_set_game,
            commands::ingame_overlay::ingame_overlay_remove_game,
            commands::user_stats::user_stats_watch,
            commands::context_actions::trigger_context_action,
            commands::p2p::p2p_consent_decide,
            commands::p2p::relay_info,
            commands::p2p::camera_unavailable,
            commands::p2p::lock_screen,
            commands::camera::camera_devices,
            commands::camera::camera_view,
            commands::camera::camera_preview_start,
            commands::camera::camera_turn_on,
            commands::camera::camera_turn_off,
            commands::camera::camera_local_preview_start,
            commands::camera::camera_local_preview_stop,
            commands::camera::camera_set_device,
            commands::camera::camera_set_background,
            commands::camera::camera_set_effect_quality,
            commands::camera::camera_effects,
            commands::camera::camera_preview_attach,
            commands::camera::camera_preview_detach,
            commands::camera::camera_room,
            commands::camera::camera_room_set_open,
            commands::camera::camera_room_set_videos_hidden,
            commands::camera::camera_tile_set_hidden,
            commands::camera::camera_tile_set_quality,
            commands::camera::camera_tile_set_height,
            commands::camera::camera_request_keyframe,
            commands::camera::camera_frames_attach,
            commands::camera::camera_frames_detach,
            commands::camera::camera_set_decode_codecs,
            commands::camera_settings::camera_backgrounds,
            commands::camera_settings::camera_own_background_add,
            commands::camera_settings::camera_own_background_remove,
            commands::camera_settings::camera_devices_watch_start,
            commands::camera_settings::camera_devices_watch_stop,
            commands::p2p::p2p_link,
            commands::p2p::relay_trust_new,
            commands::p2p::relay_keep_blocked,
            commands::p2p::relay_forget,
            commands::watch_party::watch_party_start,
            commands::watch_party::watch_party_command,
            commands::watch_party::watch_party_report,
            commands::watch_party::watch_party_join,
            commands::watch_party::watch_party_get,
            commands::watch_party::watch_party_leave,
            commands::watch_party::watch_party_add,
            commands::watch_party::watch_party_remove,
            commands::watch_party::watch_party_move,
            commands::watch_party::watch_party_previous,
            commands::watch_party::watch_party_next,
            commands::watch_party::watch_party_player_url,
            commands::screen_share::screen_share_start,
            commands::screen_share::screen_share_stop,
            commands::screen_share::screen_share_set_paused,
            commands::screen_share::screen_share_set_sound,
            commands::screen_share::screen_share_set_sound_level,
            commands::screen_share::screen_share_sound_support,
            commands::screen_share::screen_share_sound_apps,
            commands::screen_share::screen_share_choose_sound,
            commands::screen_share::screen_share_watch,
            commands::screen_share::screen_share_unwatch,
            commands::screen_share::screen_share_set_decode_codecs,
            commands::screen_share::screen_share_set_viewer_fps,
            commands::screen_share::screen_share_request_keyframe,
            commands::screen_share::screen_share_list,
            commands::screen_share::screen_share_set_quality,
            commands::screen_share::screen_share_undo_encoder_switch,
            commands::screen_share::screen_encoder_status,
            commands::screen_share::screen_encoder_check_again,
            commands::screen_share::screen_encoder_prepare,
            commands::screen_share::screen_share_block,
            commands::screen_share::screen_share_quality,
            commands::screen_share::screen_frame_ack,
            commands::screen_share::screen_share_preview,
            commands::screen_share::screen_share_thumbnail,
            commands::screen_share::screen_share_watch_stats,
            commands::screen_share::screen_share_frames_attach,
            commands::media_popout::media_popout_open,
            commands::media_popout::media_popout_close,
            commands::media_popout::media_popout_set_on_top,
            commands::media_popout::media_popout_set_title,
            commands::media_popout::media_popout_state,
            commands::updates::update_status,
            commands::updates::update_check_now,
            commands::updates::update_download,
            commands::updates::update_cancel,
            commands::updates::update_restart,
            commands::updates::appimage_menu_entry_add,
            commands::companions::companion_updates,
            commands::companions::companion_updates_dismiss,
        ])
        .events(collect_events![
            servers::DeepLinkOpened,
            session::ConnectionStateChanged,
            session::CertTrustRequired,
            session::ServerSynced,
            session::SyncProgress,
            session::TransportChanged,
            session::ServerDenied,
            channels::ChannelPasswordPrompt,
            channels::ChannelUpserted,
            channels::ChannelsUpserted,
            channels::ChannelRemoved,
            people::UserUpserted,
            people::UserRemoved,
            people::MovedByOther,
            people::TalkStateChanged,
            friends::FriendsChanged,
            pm_rules::PmRequestsChanged,
            pm_rules::AcceptedConversationsChanged,
            blocking::BlockedUsersChanged,
            pm_overview::PmConversationPrefsChanged,
            chat::MessageReceived,
            chat::MessageChanged,
            chat::ReactionsChanged,
            history::HistorySynced,
            history::HistorySyncStatus,
            history::HistoryImageStatus,
            commands::full_image::FullImageProgress,
            commands::files::FileChipChanged,
            commands::files::FileCardChanged,
            follow::FollowedChannelsChanged,
            commands::listen::ListenedChannelsChanged,
            commands::listen::ListenEnded,
            commands::listen::ListenRestoreFailed,
            follow::UnreadChanged,
            audio::AudioDevicesChanged,
            audio::AudioDeviceFallback,
            audio::NoiseSuppressionFallback,
            audio::BitrateMaxChanged,
            commands::recording::RecordingChanged,
            commands::recording::RecordingSaved,
            audio::SystemEchoReferenceChanged,
            channel_audio::ChannelAudioProfilesChanged,
            channel_audio::ActiveAudioProfileChanged,
            audio::MicLevel,
            audio::MicTestPhaseChanged,
            app::CloseRequested,
            profile::DefaultAvatarSkipped,
            identity::ServerIdentityMissing,
            notify::NotificationActivated,
            commands::events::EventNoticed,
            commands::dnd::DndChanged,
            commands::read_aloud::ReadAloudChanged,
            commands::now_playing::NowPlayingChanged,
            commands::now_gaming::NowGamingChanged,
            commands::positional::PositionalStatusChanged,
            commands::positional::PositionalSendingChanged,
            commands::positional::PositionalViewerUpdated,
            commands::positional::GamePluginsChanged,
            commands::mumble_plugins::MumblePluginsChanged,
            commands::mumble_plugins::MumblePluginsSettingsChanged,
            commands::whisper::WhisperStateChanged,
            commands::whisper::IncomingWhisperChanged,
            commands::ingame_overlay::InGameOverlayChanged,
            session::VoiceServerChanged,
            commands::remote_control::RemoteControlState,
            commands::remote_control::RemoteControlNotice,
            commands::user_stats::UserStatsChanged,
            commands::context_actions::ContextActionsChanged,
            commands::p2p::DirectConsentRequired,
            commands::p2p::RelayChanged,
            commands::companions::CompanionUpdatesChanged,
            commands::p2p::CameraAvailabilityChanged,
            commands::camera::CameraChanged,
            commands::camera::CameraRoomChanged,
            commands::camera_settings::CameraDevicesChanged,
            commands::p2p::P2pLinkChanged,
            commands::watch_party::WatchPartyChanged,
            commands::screen_share::ScreenSharesChanged,
            commands::screen_share::ScreenEncoderStatusChanged,
            commands::updates::UpdateStatusChanged,
            commands::inspector::InspectorViewChanged,
            commands::licences::WindowLookChanged,
            commands::media_popout::MediaPopoutChanged,
            commands::tray::TraySettingsRequested,
            commands::tray::PluginDetailsRequested,
            commands::hotkeys::HotkeyPressed,
            plugins::PluginsChanged,
            plugins::AppMenuChanged,
            plugins::StageChanged,
            plugins::StageRefused,
            plugins::PluginsSharedState,
            plugins::PluginRelayAvailabilityChanged,
            deeplink::PluginsOpenDetails,
            plugins::PluginInstallProgress,
            plugins::ui::PluginUi,
            plugins::ui::PluginFrameMute,
            plugins::child_webview::PluginFrameEvent,
            plugins::PluginNotification,
            plugins::PluginSupersede,
            plugins::PluginActivityEvent,
            plugins::suggestions::PluginSuggestion,
        ])
}

#[cfg(any(debug_assertions, test))]
fn export_bindings(builder: &Builder<tauri::Wry>) -> Result<(), Box<dyn std::error::Error>> {
    builder.export(specta_typescript::Typescript::default(), BINDINGS_PATH)?;
    let ts = std::fs::read_to_string(BINDINGS_PATH)?;
    std::fs::write(BINDINGS_PATH, require_nullable_fields(&ts))?;
    Ok(())
}

/// Types whose `None` fields Rust leaves out (`skip_serializing_if`), so their `field?: T | null`
/// is true and stays: the data donation reports, sent to the API and shown in "Show what's sent".
#[cfg(any(debug_assertions, test))]
const OMITS_NONE_FIELDS: &[&str] = &[
    "ConnectionReport",
    "InstallReport",
    "MetricsReport",
    "ShareReport",
    "SystemReport",
    "VoiceReport",
];

/// Turns `field?: T | null` back into `field: T | null`. Specta's unified serde mode marks every
/// `Option` field optional because serde accepts a missing key when deserializing, but Rust always
/// sends `None` as `null`, and the UI relies on such fields being present. The types in
/// [`OMITS_NONE_FIELDS`] keep their optional fields.
#[cfg(any(debug_assertions, test))]
fn require_nullable_fields(ts: &str) -> String {
    const START: &str = "\nexport type ";
    let mut parts = ts.split(START);
    let mut out = require_nullable_fields_in(parts.next().unwrap_or_default());
    for part in parts {
        out.push_str(START);
        let name = part.split([' ', '<']).next().unwrap_or_default();
        let body_end = part.find("\n};").map_or(part.len(), |i| i + 3);
        if OMITS_NONE_FIELDS.contains(&name) {
            out.push_str(&part[..body_end]);
            out.push_str(&require_nullable_fields_in(&part[body_end..]));
        } else {
            out.push_str(&require_nullable_fields_in(part));
        }
    }
    out
}

#[cfg(any(debug_assertions, test))]
fn require_nullable_fields_in(ts: &str) -> String {
    let mut out = String::with_capacity(ts.len());
    let mut rest = ts;
    while let Some(i) = rest.find("?: ") {
        let after = &rest[i + 3..];
        let end = after
            .find([',', ';', '}', ')', '\n'])
            .unwrap_or(after.len());
        let nullable = after[..end].trim_end().ends_with("| null");
        out.push_str(&rest[..i]);
        out.push_str(if nullable { ": " } else { "?: " });
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Handles `mumcord rpc …`, `--help` and `--version` before anything of the app starts
/// (FR-23.13). `Some(code)`: exit with it; `None`: go on with [`run`].
pub fn run_command_line() -> Option<i32> {
    mumcord_rpc::cli::run(
        std::env::args_os().skip(1).collect(),
        version::DISPLAY,
        remote_control::app_socket_folder().as_deref(),
    )
}

/// Starts the desktop app.
pub fn run() {
    #[cfg(target_os = "windows")]
    if !webview2::ensure_available() {
        std::process::exit(1);
    }
    // The updater takes the process-wide TLS library and would otherwise install ring. An error
    // only means that one is installed already.
    #[cfg(not(target_os = "freebsd"))]
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let context = tauri::generate_context!();
    // Before anything opens the database: a profile from a newer Mumcord must stay untouched.
    newer_profile::stop_if_newer(&context.config().identifier);
    // Before anything else starts a thread or GTK: it may switch to XWayland (FR-1.48).
    display::prepare(&context.config().identifier);
    // Before any web view holds the web cache files open.
    cache_dirs::apply_pending(&context.config().identifier);
    #[cfg(target_os = "linux")]
    {
        // Before WebKit starts its web process, which inherits the GStreamer environment.
        gst_plugins::prepare(&context.config().identifier);
        // WebKit reads this when its web process starts (flicker workaround).
        webkit_compositing::prepare();
        // The Wayland app ID comes from the program name; it must match the desktop entry
        // (`desktop_entry`) for the taskbar icon. Set before GTK starts.
        gdk::glib::set_prgname(Some(context.config().identifier.as_str()));
        // GTK, GDK and WebKit warnings into Mumcord's log, before they start (issue #625).
        glib_log::install();
        ptt::set_host_app_id(&context.config().identifier);
    }
    #[cfg(target_os = "freebsd")]
    {
        // GTK and WebKit warnings into Mumcord's log, before they start (issue #625).
        glib_log::install();
        // The Wayland app ID comes from the program name; it must match the desktop entry
        // (`desktop_entry`) for the taskbar icon. Set before GTK starts.
        gtk::glib::set_prgname(Some(context.config().identifier.as_str()));
    }

    let builder = specta_builder();
    let invoke = builder.invoke_handler();

    // Keep the TypeScript bindings in sync during development.
    // E2E runs set MUMCORD_SKIP_BINDINGS_EXPORT so they never rewrite the tracked file.
    #[cfg(debug_assertions)]
    if std::env::var_os("MUMCORD_SKIP_BINDINGS_EXPORT").is_none()
        && let Err(err) = export_bindings(&builder)
    {
        eprintln!("failed to export TypeScript bindings: {err}");
    }

    // A second launch hands its arguments to the running Mumcord and exits (FR-13.12).
    #[cfg(target_os = "freebsd")]
    if !single_instance::claim() {
        return;
    }

    let tauri_builder = tauri::Builder::default();
    // Must be registered first so a second launch hands over to the running instance. The plugin
    // has no FreeBSD implementation; there `single_instance` above does the same.
    #[cfg(not(target_os = "freebsd"))]
    let tauri_builder =
        tauri_builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            // A login or hidden start while Mumcord already runs must not pop the window up.
            if !autostart::launched_at_login(&argv) && !autostart::launched_hidden(&argv) {
                window::show(app);
            }
        }));
    // Replaces the app with a downloaded bundle. A FreeBSD package is updated by `pkg upgrade`,
    // so the plugin is not built there at all (see updater_freebsd.rs).
    #[cfg(not(target_os = "freebsd"))]
    let tauri_builder = tauri_builder.plugin(tauri_plugin_updater::Builder::new().build());

    let app = tauri_builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .register_asynchronous_uri_scheme_protocol(
            mumcord_plugins::api::webview::SCHEME,
            plugins::webview::handle,
        )
        .invoke_handler(move |call| {
            let label = call.message.webview_ref().label().to_owned();
            // Plugin frame web views (macOS) get no command at all, whatever their page tries.
            if !aux_window::command_allowed(&label, call.message.command())
                || !plugins::child_webview::command_allowed(&label)
            {
                call.resolver.reject(commands::types::ApiError::new(
                    commands::types::ErrorCode::PermissionDenied,
                    "this command is not available in this window",
                ));
                return true;
            }
            invoke(call)
        })
        .manage(window::StartReveal::default())
        .manage(dropped::DroppedFiles::default())
        .manage(aux_window::OpenLock::default())
        .manage(plugins::ui::FrameMuteStore::default())
        .manage(plugins::child_webview::Frames::default())
        .manage(commands::inspector::SharedView::default())
        .manage(commands::phone_transfer::PhoneTransferState::default())
        .manage(commands::inspector::CaptureMode::default())
        .manage(commands::licences::SharedLook::default())
        .manage(watch_player::PlayerServer::default())
        .on_window_event(|window, event| {
            dropped::on_window_event(window, event);
            window::on_window_event(window, event);
            aux_window::on_window_event(window, event);
            commands::inspector::on_window_event(window, event);
            commands::media_popout::on_window_event(window, event);
        })
        .setup(move |app| {
            builder.mount_events(app)?;
            app.manage(commands::media_popout::MediaPopouts::load(app.handle()));
            // Before the engine: its event hook uses the notifier.
            notifications::init(app.handle());
            create_main_window(app.handle())?;
            start_engine(app.handle())?;
            // WebKitGTK makes threads of this process real-time, where they fall under the
            // time limit of the audio threads and can get the app killed (#844). After the
            // window, whose web view brings those threads, and after the engine start, which
            // sets up the log.
            #[cfg(target_os = "linux")]
            mumcord_engine::voice::guard_foreign_threads();
            // Logout, shutdown, `kill` and Ctrl+C quit like "Quit" does, so the plugins get
            // their `stop` and the connections close cleanly (#748).
            let quitting = app.handle().clone();
            mumcord_engine::crash::on_quit_signal(move || window::quit(&quitting));
            // After the engine start, which sets up the crash reports a freeze is written to.
            #[cfg(target_os = "linux")]
            freeze::start(app.handle());
            start_window_and_autostart(app.handle());
            tray::init(app.handle());
            dnd::init(app.handle());
            ingame_overlay_init(app.handle());
            deeplink::init(app.handle());
            #[cfg(target_os = "freebsd")]
            single_instance::forward_launches(app.handle().clone());
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            {
                desktop_entry::ensure(app.handle());
            }
            Ok(())
        })
        .build(context);

    match app {
        Ok(app) => app.run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                #[cfg(target_os = "freebsd")]
                single_instance::remove_socket();
                remote_control::shut_down(app);
                mumcord_engine::crash::clean_exit();
                // For exits that did not come through `window::quit` (the system ending
                // the app); after a normal quit the plugins are stopped already (#704).
                tauri::async_runtime::block_on(plugins::stop_all(app));
                // Helper processes of Mumble plugins never outlive Mumcord (spec 19).
                tauri::async_runtime::block_on(commands::mumble_plugins::stop(app));
                mumcord_engine::diag::flush_log();
                if let Some(engine) = app.try_state::<Engine>() {
                    engine.flush_chat_pending();
                    // Exits that skipped the engine's shutdown never leave other apps quiet
                    // (FR-28.16); after a normal quit this returns at once.
                    engine.other_apps_quit();
                    // An encoder probe still running would crash the exit (#1125).
                    engine.stop_screen_encoder_checks();
                }
            }
            plugins::watchdog::on_run_event(app, event);
        }),
        Err(err) => {
            eprintln!("error while running Mumcord: {err}");
            std::process::exit(1);
        }
    }
}

/// Creates the main window from its entry in tauri.conf.json (`create: false` there), so that
/// portable mode can point the web view's data at the portable folder.
pub(crate) fn create_main_window(app: &AppHandle) -> tauri::Result<()> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == "main")
        .ok_or(tauri::Error::WindowNotFound)?
        .clone();
    let mut builder = plugins::webview::harden_builder(
        app,
        crate::browser::deny_new_windows(tauri::WebviewWindowBuilder::from_config(app, &config)?),
    );
    if let Some(dir) = portable::webview_data_dir() {
        builder = builder.data_directory(dir);
    }
    let window = builder.build()?;
    plugins::webview::harden_window(&window);
    // The chat cards run their players in this window (issue #419).
    fullscreen::allow(&window);
    Ok(())
}

#[cfg(target_os = "linux")]
fn linux_appimage() -> bool {
    desktop_entry::is_appimage()
}

#[cfg(not(target_os = "linux"))]
fn linux_appimage() -> bool {
    false
}

/// The folder with the files bundled beside the app (the camera backgrounds). Tauri resolves it
/// on Linux, macOS and Windows only; FreeBSD follows the same `../lib/mumcord` rule the Linux
/// packages use and falls back to the package prefix, where `packaging/freebsd` installs them.
fn resource_dir(app: &AppHandle) -> Option<std::path::PathBuf> {
    match app.path().resource_dir() {
        Ok(dir) => return Some(dir),
        Err(e) => tracing::info!(error = %e, "Tauri knows no resource folder; using the package's"),
    }
    #[cfg(target_os = "freebsd")]
    {
        let exe = std::env::current_exe().ok()?;
        let beside = exe.parent()?.join("../lib/mumcord");
        if let Ok(dir) = beside.canonicalize() {
            return Some(dir);
        }
        let packaged = std::path::PathBuf::from("/usr/local/lib/mumcord");
        if packaged.is_dir() {
            return Some(packaged);
        }
    }
    None
}

/// Built-in camera backgrounds. A packaged app has them in `camera-backgrounds` inside Tauri's
/// resource folder. An unpackaged debug build (what the end-to-end tests launch) has no bundle,
/// so `MUMCORD_CAMERA_BACKGROUNDS` names that folder of `{id}.webp` files directly.
fn camera_backgrounds_dir(app: &AppHandle) -> Option<std::path::PathBuf> {
    camera_backgrounds_in(resource_dir(app), || {
        std::env::var_os("MUMCORD_CAMERA_BACKGROUNDS")
    })
}

/// The bundled folder inside `resource` when it exists, else the folder `named` returns.
fn camera_backgrounds_in(
    resource: Option<std::path::PathBuf>,
    named: impl FnOnce() -> Option<std::ffi::OsString>,
) -> Option<std::path::PathBuf> {
    if let Some(dir) = resource {
        let bundled = dir.join("camera-backgrounds");
        if bundled.is_dir() {
            return Some(bundled);
        }
    }
    let path = std::path::PathBuf::from(named()?);
    path.is_dir().then_some(path)
}

/// How Mumcord runs and on which screens, for crash reports (#568).
fn set_crash_context(app: &AppHandle) {
    // AppImage and Flatpak exist only on Linux.
    let appimage = cfg!(target_os = "linux") && linux_appimage();
    let install = install_label(portable::is_active(), appimage, || {
        cfg!(target_os = "linux") && std::path::Path::new("/.flatpak-info").exists()
    });
    mumcord_engine::crash::set_context("install", install);
    if let Ok(monitors) = app.available_monitors() {
        let screens = screens_label(
            monitors
                .iter()
                .map(|m| (m.size().width, m.size().height, m.scale_factor())),
        );
        mumcord_engine::crash::set_context("screens", screens);
    }
}

/// How Mumcord was installed, as the crash report names it; a portable copy wins.
fn install_label(portable: bool, appimage: bool, flatpak: impl FnOnce() -> bool) -> &'static str {
    if portable {
        "portable"
    } else if appimage {
        "AppImage"
    } else if flatpak() {
        "Flatpak"
    } else {
        "installed package or build"
    }
}

/// The screens as `width`x`height` @`scale`x, for the crash report.
fn screens_label(screens: impl Iterator<Item = (u32, u32, f64)>) -> String {
    screens
        .map(|(width, height, scale)| format!("{width}x{height} @{scale}x"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The version the diagnostic info shows; a portable copy says so.
fn diag_version(portable: bool) -> String {
    if portable {
        format!("{} (portable)", version::DISPLAY)
    } else {
        version::DISPLAY.to_owned()
    }
}

/// Opens the engine, starts logging and wires engine events, diagnostics and push-to-talk.
fn start_engine(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = portable::data_dir(app)?;
    let logs_dir = portable::log_dir(app)?;
    std::fs::create_dir_all(&data_dir)?;
    // Before anything else, so a crash while the engine opens leaves a report too (#568).
    commands::crash::install(&logs_dir, version::DISPLAY);

    // Engine start-up already logs (e.g. the encoder probe), but the log level lives in the
    // profile and a too-new profile must be rejected before anything is written: keep lines in
    // memory until the profile is open.
    if let Err(e) = diag::init_early() {
        eprintln!("early logging unavailable: {e}");
    }
    let runtime = tauri::async_runtime::handle().inner().clone();
    let (engine, mut events) =
        Engine::new(&data_dir, SecretStore::os_with_profile(&data_dir), runtime)?;
    let stored = engine.settings()?;
    if stored.log_to_disk {
        if let Err(e) = diag::attach_file(&logs_dir, settings::diag_level(stored.log_level), 7) {
            eprintln!("file logging unavailable: {e}");
        }
    } else if let Err(e) = diag::set_log_level(settings::diag_level(stored.log_level)) {
        // No file (spec 12 FR-12.2); the level still filters the in-memory log.
        eprintln!("setting the log level failed: {e}");
    }
    tracing::info!(
        version = version::DISPLAY,
        portable = portable::is_active(),
        "Mumcord starting"
    );
    #[cfg(target_os = "linux")]
    gst_plugins::log_h264_status(&app.config().identifier);
    set_crash_context(app);
    mumble_client_protocol::set_client_release(version::client_release());
    // The data donation (issue #908) needs the numeric version: the API takes no `dev~…`.
    engine.telemetry_start(version::PACKAGE);

    let info_engine = engine.clone();
    let diag_version = diag_version(portable::is_active());
    diag::set_info_provider(move || info_engine.diagnostic_info(&diag_version));

    let controls = engine.dsp_controls();
    // The real key and a remote hold share the one push-to-talk switch (FR-23.26).
    let ptt_switch = std::sync::Arc::new(remote_control::PttSwitch::new(move |pressed| {
        controls.set_ptt_pressed(pressed);
    }));
    let key = ptt_switch.clone();
    ptt::set_handler(move |pressed| key.set_key(pressed));
    ptt::set_evdev_mouse_allowed(stored.allow_mouse_buttons);
    settings::configure_ptt(app, settings::active_ptt_key(&stored));
    commands::whisper::install_key_handler(app);
    commands::whisper::configure_keys(app, &stored);
    commands::hotkeys::configure(app, &stored);

    let screen_frames = std::sync::Arc::new(screen_frames::ScreenFrames::default());
    engine.set_screen_frame_sink(screen_frames.clone());
    app.manage(screen_frames);
    app.manage(std::sync::Arc::new(
        commands::camera::CameraPreview::default(),
    ));
    let camera_frames = commands::camera::CameraFrames::default();
    engine.camera_set_frame_sink(camera_frames.0.clone());
    app.manage(camera_frames);
    app.manage(commands::camera_settings::CameraDeviceWatch::default());
    match camera_backgrounds_dir(app) {
        Some(dir) => engine.camera_set_builtin_backgrounds(dir),
        None => tracing::warn!("no resource folder for the camera backgrounds"),
    }
    now_playing::start(engine.clone());
    now_gaming::start(engine.clone());
    let no_mumble_plugins = commands::mumble_plugins::no_mumble_plugins(std::env::args_os());
    commands::positional::start(app, &engine, data_dir.join("plugins"), no_mumble_plugins);
    commands::mumble_plugins::start(app, &engine, no_mumble_plugins);
    plugins::start(app, &engine);
    app.manage(engine.clone());
    remote_control::init(app, ptt_switch, &stored);
    let at_start = engine.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = at_start.connect_at_start().await {
            tracing::warn!(error = %e, "connecting the servers at start failed");
        }
    });
    let companions = companion::CompanionUpdates::new(app.clone(), engine.clone());
    app.manage(companions.clone());
    companions.start();
    let updater = updater::Updater::new(app.clone(), engine);
    app.manage(updater.clone());
    updater.start();

    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        // App-wide events carry no server; their UI events ignore it.
        while let Some((server_id, event)) = events.recv_tagged().await {
            let server_id = server_id.map_or(0, commands::types::to_api_server_id);
            if let Err(e) = emit_engine_event(&handle, server_id, event) {
                tracing::warn!(error = %e, "forwarding an engine event to the UI failed");
            }
        }
    });
    Ok(())
}

/// Sets up the in-game overlay (FR-1.46b): starts its IPC server, installs the Vulkan layer
/// manifest if the overlay is on, and manages the runtime so commands and events can reach it.
fn ingame_overlay_init(app: &AppHandle) {
    let ingame = match app.state::<Engine>().settings() {
        Ok(stored) => stored.ingame_overlay,
        Err(e) => {
            tracing::warn!(error = %e, "reading the in-game overlay settings failed");
            return;
        }
    };
    let shared = std::sync::Arc::new(ingame_overlay::Shared::default());
    let runtime = ingame_overlay::init(shared, ingame);
    runtime.shared.rebuild(&app.state::<Engine>());
    app.manage(runtime);
}

/// Shows the window (or keeps it in the tray after a start at login) and brings the OS
/// autostart entry in line with the stored setting (FR-1.48d).
fn start_window_and_autostart(app: &AppHandle) {
    match app.state::<Engine>().settings() {
        Ok(stored) => {
            let at_login = autostart::launched_at_login(std::env::args_os());
            let hidden = autostart::launched_hidden(std::env::args_os());
            window::reveal_at_start(app, hidden || autostart::start_hidden(at_login, &stored));
            autostart::sync(app, stored.autostart);
        }
        Err(e) => {
            tracing::warn!(error = %e, "reading the start-up settings failed; showing the window");
            window::reveal_at_start(app, false);
        }
    }
}

/// Converts an engine event into its UI event and emits it; `server_id` is the server the
/// session events belong to.
fn emit_engine_event(
    app: &AppHandle,
    server_id: commands::types::ServerId,
    event: EngineEvent,
) -> tauri::Result<()> {
    tray::on_engine_event(app, server_id, &event);
    remote_control::on_engine_event(app);
    notifications::on_engine_event(app, server_id, &event);
    plugins::on_engine_event(app, server_id, &event);
    companion::on_engine_event(app, commands::types::to_engine_server_id(server_id), &event);
    if let (Some(runtime), Some(engine)) = (
        app.try_state::<ingame_overlay::Runtime>(),
        app.try_state::<Engine>(),
    ) {
        ingame_overlay::on_engine_event(&runtime, &engine, &event);
    }
    emit_ui_event(app, server_id, event)
}

/// The UI half of [`emit_engine_event`]: emits the UI event and keeps the frame and player
/// state in step. Generic over the runtime so tests can run it on the mock app.
fn emit_ui_event<R: tauri::Runtime>(
    app: &AppHandle<R>,
    server_id: commands::types::ServerId,
    event: EngineEvent,
) -> tauri::Result<()> {
    match event {
        EngineEvent::StateChanged(state) => session::ConnectionStateChanged {
            server_id,
            state: state.into(),
        }
        .emit(app),
        EngineEvent::VoiceServerChanged(voice) => session::VoiceServerChanged {
            server_id: voice.map(commands::types::to_api_server_id),
        }
        .emit(app),
        EngineEvent::CertTrustRequired {
            server_id,
            fingerprint,
            previous_fingerprint,
        } => session::CertTrustRequired {
            server_id: commands::types::to_api_server_id(server_id),
            fingerprint,
            previous_fingerprint,
        }
        .emit(app),
        EngineEvent::ServerSynced(snapshot) => session::ServerSynced {
            snapshot: (*snapshot).into(),
        }
        .emit(app),
        EngineEvent::SyncProgress { channels } => session::SyncProgress {
            server_id,
            channels,
        }
        .emit(app),
        EngineEvent::TransportChanged(transport) => session::TransportChanged {
            server_id,
            transport: transport.into(),
        }
        .emit(app),
        EngineEvent::ServerDenied {
            error,
            channel_id,
            kind,
            permission,
            handled,
        } => session::ServerDenied {
            server_id,
            error: error.into(),
            channel_id,
            kind: kind.into(),
            permission: permission.map(Into::into),
            handled,
        }
        .emit(app),
        EngineEvent::ChannelPassword { channel_id, state } => channels::ChannelPasswordPrompt {
            server_id,
            channel_id,
            step: state.into(),
        }
        .emit(app),
        EngineEvent::ChannelUpserted(channel) => channels::ChannelUpserted {
            server_id,
            channel: channel.into(),
        }
        .emit(app),
        EngineEvent::ChannelsUpserted(channels) => channels::ChannelsUpserted {
            server_id,
            channels: channels.into_iter().map(Into::into).collect(),
        }
        .emit(app),
        EngineEvent::ChannelRemoved(channel_id) => channels::ChannelRemoved {
            server_id,
            channel_id,
        }
        .emit(app),
        EngineEvent::UserUpserted(user) => people::UserUpserted {
            server_id,
            user: user.into(),
        }
        .emit(app),
        EngineEvent::UserRemoved {
            session,
            actor,
            reason,
            ban,
        } => people::UserRemoved {
            server_id,
            session,
            actor,
            reason,
            ban,
        }
        .emit(app),
        EngineEvent::MovedByOther { actor, channel_id } => people::MovedByOther {
            server_id,
            actor,
            channel_id,
        }
        .emit(app),
        EngineEvent::TalkStateChanged { session, talking } => people::TalkStateChanged {
            server_id,
            session,
            talking,
        }
        .emit(app),
        EngineEvent::FollowedChannelsChanged(channel_ids) => follow::FollowedChannelsChanged {
            server_id,
            channel_ids,
        }
        .emit(app),
        EngineEvent::ListenedChannelsChanged(channels) => {
            commands::listen::ListenedChannelsChanged {
                server_id,
                channels: channels.into_iter().map(Into::into).collect(),
            }
            .emit(app)
        }
        EngineEvent::ListenEnded {
            channel_id,
            channel_name,
        } => commands::listen::ListenEnded {
            server_id,
            channel_id,
            channel_name,
        }
        .emit(app),
        EngineEvent::ListenRestoreFailed { count } => {
            commands::listen::ListenRestoreFailed { server_id, count }.emit(app)
        }
        EngineEvent::AudioDevicesChanged(devices) => audio::AudioDevicesChanged {
            devices: devices.into(),
        }
        .emit(app),
        EngineEvent::AudioDeviceFallback { input } => {
            audio::AudioDeviceFallback { input }.emit(app)
        }
        EngineEvent::NoiseSuppressionFallback => audio::NoiseSuppressionFallback.emit(app),
        EngineEvent::SystemEchoReferenceChanged(status) => audio::SystemEchoReferenceChanged {
            status: status.into(),
        }
        .emit(app),
        EngineEvent::RecordingChanged(status) => commands::recording::RecordingChanged {
            status: status.map(Into::into),
        }
        .emit(app),
        EngineEvent::RecordingSaved(saved) => {
            commands::recording::RecordingSaved::from(*saved).emit(app)
        }
        EngineEvent::BitrateMaxChanged(max_bps) => audio::BitrateMaxChanged {
            kbps: max_bps.map(|b| b / 1000),
        }
        .emit(app),
        EngineEvent::ChannelAudioProfilesChanged(profiles) => {
            channel_audio::ChannelAudioProfilesChanged {
                server_id,
                profiles: profiles.into_iter().map(Into::into).collect(),
            }
            .emit(app)
        }
        EngineEvent::ActiveAudioProfileChanged(active) => {
            channel_audio::ActiveAudioProfileChanged {
                active: active.map(Into::into),
            }
            .emit(app)
        }
        // Half duplex is a setting of the phone apps; the desktop has no switch for it.
        EngineEvent::HalfDuplexPaused(_) => Ok(()),
        EngineEvent::MicLevel(level) => audio::MicLevel { level }.emit(app),
        EngineEvent::ReadAloudChanged(status) => commands::read_aloud::ReadAloudChanged {
            status: status.into(),
        }
        .emit(app),
        EngineEvent::MicTestPhaseChanged(phase) => audio::MicTestPhaseChanged {
            phase: phase.into(),
        }
        .emit(app),
        EngineEvent::MessageReceived(message) => chat::MessageReceived {
            server_id,
            message: (*message).into(),
        }
        .emit(app),
        EngineEvent::MessageChanged { server_id, change } => chat::MessageChanged {
            server_id: commands::types::to_api_server_id(server_id),
            change: change.into(),
        }
        .emit(app),
        EngineEvent::ReactionsChanged {
            server_id,
            message_id,
            reactions,
        } => chat::ReactionsChanged {
            server_id: commands::types::to_api_server_id(server_id),
            message_id,
            reactions: reactions.into_iter().map(Into::into).collect(),
        }
        .emit(app),
        EngineEvent::UnreadChanged(unread) => follow::UnreadChanged {
            server_id,
            conversation: unread.conversation.into(),
            count: unread.count,
        }
        .emit(app),
        EngineEvent::DefaultAvatarSkipped { server_id } => profile::DefaultAvatarSkipped {
            server_id: commands::types::to_api_server_id(server_id),
        }
        .emit(app),
        EngineEvent::ServerIdentityMissing { server_id } => identity::ServerIdentityMissing {
            server_id: commands::types::to_api_server_id(server_id),
        }
        .emit(app),
        EngineEvent::NowPlayingChanged { session, track } => {
            commands::now_playing::NowPlayingChanged {
                server_id,
                session,
                track: track.map(Into::into),
            }
            .emit(app)
        }
        EngineEvent::NowGamingChanged { session, game } => commands::now_gaming::NowGamingChanged {
            server_id,
            session,
            game: game.map(Into::into),
        }
        .emit(app),
        EngineEvent::HistorySynced {
            channel_id,
            messages,
        } => history::HistorySynced {
            server_id,
            channel_id,
            messages: messages.into_iter().map(Into::into).collect(),
        }
        .emit(app),
        EngineEvent::HistorySyncStatus {
            channel_id,
            running,
            added,
            holder,
            fast,
            end,
        } => history::HistorySyncStatus {
            server_id,
            channel_id,
            running,
            added,
            holder,
            fast,
            limit_days: match end {
                Some(mumcord_engine::HistorySyncEnd::OwnLimit { days }) => Some(days),
                _ => None,
            },
            end: end.as_ref().map(Into::into),
            limit_holder: match end {
                Some(mumcord_engine::HistorySyncEnd::HolderLimit { holder }) => Some(holder),
                _ => None,
            },
        }
        .emit(app),
        EngineEvent::HistoryImageStatus { reference, state } => history::HistoryImageStatus {
            server_id,
            reference,
            state: state.into(),
        }
        .emit(app),
        EngineEvent::FriendsChanged(list) => friends::FriendsChanged {
            friends: friends::to_api_friends(list),
        }
        .emit(app),
        EngineEvent::PmRequestsChanged(requests) => pm_rules::PmRequestsChanged {
            server_id,
            requests: requests.into(),
        }
        .emit(app),
        EngineEvent::AcceptedConversationsChanged(list) => pm_rules::AcceptedConversationsChanged {
            conversations: pm_rules::to_api_accepted(list),
        }
        .emit(app),
        EngineEvent::BlockedUsersChanged(list) => blocking::BlockedUsersChanged {
            users: blocking::to_api_blocked(list),
        }
        .emit(app),
        EngineEvent::PmConversationPrefsChanged(list) => pm_overview::PmConversationPrefsChanged {
            prefs: pm_overview::to_api_prefs(list),
        }
        .emit(app),
        EngineEvent::DirectConsentRequired => {
            commands::p2p::DirectConsentRequired { server_id }.emit(app)
        }
        EngineEvent::FullImageProgress {
            reference,
            received,
            total,
        } => commands::full_image::FullImageProgress {
            server_id,
            reference,
            received,
            total,
        }
        .emit(app),
        EngineEvent::FileChipChanged(chip) => {
            commands::files::FileChipChanged { chip: chip.into() }.emit(app)
        }
        EngineEvent::FileCardChanged(card) => commands::files::FileCardChanged {
            server_id,
            card: (*card).into(),
        }
        .emit(app),
        EngineEvent::PositionalStatusChanged(status) => {
            commands::positional::PositionalStatusChanged {
                status: status.into(),
            }
            .emit(app)
        }
        EngineEvent::PositionalViewerUpdated(viewer) => {
            commands::positional::PositionalViewerUpdated {
                viewer: viewer.into(),
            }
            .emit(app)
        }
        EngineEvent::PositionalSendingChanged { session, sending } => {
            commands::positional::PositionalSendingChanged {
                server_id,
                session,
                sending,
            }
            .emit(app)
        }
        EngineEvent::IncomingWhisperChanged { session, kind } => {
            commands::whisper::IncomingWhisperChanged {
                server_id,
                session,
                kind: kind.map(Into::into),
            }
            .emit(app)
        }
        EngineEvent::WhisperEnded => commands::whisper::on_engine_ended(app),
        EngineEvent::UserStatsChanged(stats) => commands::user_stats::UserStatsChanged {
            server_id,
            session: stats.session,
            stats: stats.into(),
        }
        .emit(app),
        EngineEvent::WatchPartyChanged(party) => {
            let joined = party.as_ref().is_some_and(|p| p.joined);
            app.state::<watch_player::PlayerServer>()
                .party_changed(server_id, joined);
            commands::watch_party::WatchPartyChanged {
                server_id,
                party: party.map(Into::into),
            }
            .emit(app)
        }
        EngineEvent::ScreenEncoderStatusChanged(status) => {
            commands::screen_share::ScreenEncoderStatusChanged {
                status: status.into(),
            }
            .emit(app)
        }
        // The plugin service takes it (`plugins::on_engine_event`); the UI never sees payloads.
        EngineEvent::PluginRelayData { .. }
        | EngineEvent::PluginRelayJoined { .. }
        | EngineEvent::PluginRelayBroadcast(_) => Ok(()),
        EngineEvent::ContextActionsChanged(actions) => {
            commands::context_actions::ContextActionsChanged {
                server_id,
                actions: actions.into_iter().map(Into::into).collect(),
            }
            .emit(app)
        }
        EngineEvent::RelayChanged(info) => commands::p2p::RelayChanged {
            server_id,
            info: info.into(),
        }
        .emit(app),
        EngineEvent::CameraAvailabilityChanged(reason) => {
            commands::p2p::CameraAvailabilityChanged {
                server_id,
                reason: reason.map(Into::into),
            }
            .emit(app)
        }
        EngineEvent::P2pLinkChanged { session, link } => commands::p2p::P2pLinkChanged {
            server_id,
            session,
            link: link.map(Into::into),
        }
        .emit(app),
        EngineEvent::ScreenSharesChanged(shares) => {
            let sharers: Vec<u32> = shares.iter().map(|s| s.session).collect();
            app.state::<std::sync::Arc<screen_frames::ScreenFrames>>()
                .retain(commands::types::to_engine_server_id(server_id), &sharers);
            commands::screen_share::ScreenSharesChanged {
                server_id,
                shares: shares.into_iter().map(Into::into).collect(),
            }
            .emit(app)
        }
        EngineEvent::EventNotice(notice) => match commands::events::NoticeKind::of(notice.sound) {
            Some(kind) => commands::events::EventNoticed {
                server_id,
                kind,
                session: notice.session,
            }
            .emit(app),
            None => Ok(()),
        },
        EngineEvent::CameraChanged(view) => {
            commands::camera::CameraChanged { view: view.into() }.emit(app)
        }
        EngineEvent::CameraRoomChanged(view) => {
            let sharers: Vec<u32> = view.tiles.iter().map(|t| t.sharer).collect();
            app.state::<commands::camera::CameraFrames>()
                .0
                .retain(view.server_id, &sharers);
            commands::camera::CameraRoomChanged { view: view.into() }.emit(app)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_typescript_bindings() {
        export_bindings(&specta_builder()).expect("bindings export failed");
    }

    #[test]
    fn report_types_keep_their_optional_fields() {
        let ts = "export type A = {\n\tx?: number | null,\n};\n\
                  export type ShareReport = {\n\tfps?: number | null,\n};\n\
                  export type B = { y?: string | null };\n";
        assert_eq!(
            require_nullable_fields(ts),
            "export type A = {\n\tx: number | null,\n};\n\
             export type ShareReport = {\n\tfps?: number | null,\n};\n\
             export type B = { y: string | null };\n"
        );
    }

    #[test]
    fn nullable_fields_stay_required_and_other_optionals_stay() {
        let ts = "type A = {\n\tname?: string | null,\n\tkind?: Kind,\n};\n\
                  type B = { reason?: string | null; ok?: never };\n\
                  f: (options?: InvokeOptions) => typedError<A | null, E>,\n";
        assert_eq!(
            require_nullable_fields(ts),
            "type A = {\n\tname: string | null,\n\tkind?: Kind,\n};\n\
             type B = { reason: string | null; ok?: never };\n\
             f: (options?: InvokeOptions) => typedError<A | null, E>,\n"
        );
    }

    use mumcord_engine::{
        ChannelPermissions, ChannelView, ConnState, ConversationRef, DenialKind, EngineError,
        ErrorKind, HistoryImageState, HistorySyncEnd, ListenedChannelView, MessageChange,
        MicTestPhase, NowGamingView, NowPlayingView, UnreadView, VoiceTransportKind,
    };
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};
    use tauri::Listener;
    use tauri::test::{MockRuntime, mock_app};

    /// A mock app on which every UI event of type `E` ends up, as JSON, in the returned list.
    /// Only `E` is registered, so emitting any other UI event fails the test.
    fn app_capturing<E>() -> (tauri::App<MockRuntime>, Arc<Mutex<Vec<Value>>>)
    where
        E: Event + specta::Type + Send + 'static,
    {
        let app = mock_app();
        Builder::<MockRuntime>::new()
            .events(collect_events![E])
            .mount_events(&app)
            .expect("events mount");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        app.listen_any(E::NAME, move |event| {
            let payload = serde_json::from_str(event.payload()).expect("JSON payload");
            sink.lock().expect("events").push(payload);
        });
        (app, seen)
    }

    /// The payload of the one `E` that `event` of server `server_id` turns into.
    fn emitted<E>(server_id: commands::types::ServerId, event: EngineEvent) -> Value
    where
        E: Event + specta::Type + Send + 'static,
    {
        let (app, seen) = app_capturing::<E>();
        emit_ui_event(app.handle(), server_id, event).expect("emit");
        let mut seen = std::mem::take(&mut *seen.lock().expect("events"));
        assert_eq!(seen.len(), 1, "one {} event", E::NAME);
        seen.remove(0)
    }

    fn channel(id: u32, name: &str) -> ChannelView {
        ChannelView {
            id,
            parent_id: Some(0),
            name: name.into(),
            position: 0,
            permissions: ChannelPermissions {
                enter: true,
                text_message: true,
                listen: true,
                register_self: false,
                speak: true,
                whisper: true,
                write: false,
                move_users: false,
                ban: false,
                kick: false,
                mute_deafen: false,
                make_channel: false,
                make_temp_channel: false,
                link_channel: false,
                register: false,
                reset_user_content: false,
            },
            description: None,
            has_description: false,
            max_users: None,
            temporary: false,
            links: Vec::new(),
            enter_restricted: false,
        }
    }

    #[test]
    fn connection_events_reach_the_ui_with_their_server() {
        let state = emitted::<session::ConnectionStateChanged>(
            3,
            EngineEvent::StateChanged(ConnState::Connected { server_id: 3 }),
        );
        assert_eq!(state["serverId"], 3);
        assert_eq!(state["state"]["state"], "connected");

        let voice =
            emitted::<session::VoiceServerChanged>(0, EngineEvent::VoiceServerChanged(Some(5)));
        assert_eq!(voice, json!({ "serverId": 5 }));

        // The certificate prompt names its own server, not the one the event was tagged with.
        let trust = emitted::<session::CertTrustRequired>(
            0,
            EngineEvent::CertTrustRequired {
                server_id: 7,
                fingerprint: "aa:bb".into(),
                previous_fingerprint: None,
            },
        );
        assert_eq!(trust["serverId"], 7);
        assert_eq!(trust["fingerprint"], "aa:bb");

        let progress =
            emitted::<session::SyncProgress>(3, EngineEvent::SyncProgress { channels: 12 });
        assert_eq!(progress, json!({ "serverId": 3, "channels": 12 }));

        let transport = emitted::<session::TransportChanged>(
            3,
            EngineEvent::TransportChanged(VoiceTransportKind::Tcp),
        );
        assert_eq!(transport["serverId"], 3);
        assert_eq!(transport["transport"], "tcp");

        let denied = emitted::<session::ServerDenied>(
            3,
            EngineEvent::ServerDenied {
                error: EngineError::new(ErrorKind::PermissionDenied, "no"),
                channel_id: Some(9),
                kind: DenialKind::Permission,
                permission: None,
                handled: true,
            },
        );
        assert_eq!(denied["serverId"], 3);
        assert_eq!(denied["channelId"], 9);
        assert_eq!(denied["handled"], true);
        assert_eq!(denied["permission"], Value::Null);
    }

    #[test]
    fn channel_and_people_events_carry_the_server_they_belong_to() {
        let prompt = emitted::<channels::ChannelPasswordPrompt>(
            2,
            EngineEvent::ChannelPassword {
                channel_id: 4,
                state: mumcord_engine::ChannelPasswordState::Wrong,
            },
        );
        assert_eq!(prompt["serverId"], 2);
        assert_eq!(prompt["channelId"], 4);

        let one = emitted::<channels::ChannelUpserted>(
            2,
            EngineEvent::ChannelUpserted(channel(4, "Lobby")),
        );
        assert_eq!(one["serverId"], 2);
        assert_eq!(one["channel"]["id"], 4);
        assert_eq!(one["channel"]["name"], "Lobby");

        let many = emitted::<channels::ChannelsUpserted>(
            2,
            EngineEvent::ChannelsUpserted(vec![channel(4, "Lobby"), channel(5, "Games")]),
        );
        let names: Vec<&Value> = many["channels"]
            .as_array()
            .expect("channels")
            .iter()
            .map(|c| &c["name"])
            .collect();
        assert_eq!(names, [&json!("Lobby"), &json!("Games")]);

        let removed = emitted::<channels::ChannelRemoved>(2, EngineEvent::ChannelRemoved(4));
        assert_eq!(removed, json!({ "serverId": 2, "channelId": 4 }));

        let gone = emitted::<people::UserRemoved>(
            2,
            EngineEvent::UserRemoved {
                session: 11,
                actor: Some(1),
                reason: Some("spam".into()),
                ban: true,
            },
        );
        assert_eq!(gone["serverId"], 2);
        assert_eq!(gone["session"], 11);
        assert_eq!(gone["actor"], 1);
        assert_eq!(gone["reason"], "spam");
        assert_eq!(gone["ban"], true);

        let moved = emitted::<people::MovedByOther>(
            2,
            EngineEvent::MovedByOther {
                actor: 1,
                channel_id: 5,
            },
        );
        assert_eq!(moved, json!({ "serverId": 2, "actor": 1, "channelId": 5 }));

        let talk = emitted::<people::TalkStateChanged>(
            2,
            EngineEvent::TalkStateChanged {
                session: 11,
                talking: true,
            },
        );
        assert_eq!(
            talk,
            json!({ "serverId": 2, "session": 11, "talking": true })
        );

        let user = emitted::<people::UserUpserted>(
            2,
            EngineEvent::UserUpserted(mumcord_engine::UserView {
                session: 11,
                channel_id: 4,
                name: "Ann".into(),
                cert_hash: None,
                registered: true,
                self_mute: true,
                self_deaf: false,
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
            }),
        );
        assert_eq!(user["serverId"], 2);
        assert_eq!(user["user"]["session"], 11);
        assert_eq!(user["user"]["name"], "Ann");

        let followed = emitted::<follow::FollowedChannelsChanged>(
            2,
            EngineEvent::FollowedChannelsChanged(vec![4, 5]),
        );
        assert_eq!(followed, json!({ "serverId": 2, "channelIds": [4, 5] }));

        let listened = emitted::<commands::listen::ListenedChannelsChanged>(
            2,
            EngineEvent::ListenedChannelsChanged(vec![ListenedChannelView {
                channel_id: 5,
                volume_percent: 80,
                lower_while_talking: true,
            }]),
        );
        assert_eq!(listened["serverId"], 2);
        assert_eq!(listened["channels"][0]["channelId"], 5);

        let ended = emitted::<commands::listen::ListenEnded>(
            2,
            EngineEvent::ListenEnded {
                channel_id: 5,
                channel_name: "Games".into(),
            },
        );
        assert_eq!(
            ended,
            json!({ "serverId": 2, "channelId": 5, "channelName": "Games" })
        );

        let failed = emitted::<commands::listen::ListenRestoreFailed>(
            2,
            EngineEvent::ListenRestoreFailed { count: 3 },
        );
        assert_eq!(failed, json!({ "serverId": 2, "count": 3 }));

        let unread = emitted::<follow::UnreadChanged>(
            2,
            EngineEvent::UnreadChanged(UnreadView {
                conversation: ConversationRef::Channel { channel_id: 4 },
                count: 6,
            }),
        );
        assert_eq!(unread["serverId"], 2);
        assert_eq!(unread["count"], 6);
    }

    #[test]
    fn audio_events_reach_the_ui() {
        let fallback = emitted::<audio::AudioDeviceFallback>(
            0,
            EngineEvent::AudioDeviceFallback { input: true },
        );
        assert_eq!(fallback, json!({ "input": true }));

        assert_eq!(
            emitted::<audio::NoiseSuppressionFallback>(0, EngineEvent::NoiseSuppressionFallback),
            Value::Null
        );

        // The engine counts bits per second, the UI shows kbit/s.
        let bitrate =
            emitted::<audio::BitrateMaxChanged>(0, EngineEvent::BitrateMaxChanged(Some(96_000)));
        assert_eq!(bitrate, json!({ "kbps": 96 }));
        let unlimited =
            emitted::<audio::BitrateMaxChanged>(0, EngineEvent::BitrateMaxChanged(None));
        assert_eq!(unlimited, json!({ "kbps": null }));

        let level = emitted::<audio::MicLevel>(0, EngineEvent::MicLevel(0.5));
        assert_eq!(level, json!({ "level": 0.5 }));

        let phase = emitted::<audio::MicTestPhaseChanged>(
            0,
            EngineEvent::MicTestPhaseChanged(MicTestPhase::Playing),
        );
        assert_eq!(phase["phase"], "playing");

        let devices = emitted::<audio::AudioDevicesChanged>(
            0,
            EngineEvent::AudioDevicesChanged(Default::default()),
        );
        assert!(devices["devices"].is_object());

        let echo = emitted::<audio::SystemEchoReferenceChanged>(
            0,
            EngineEvent::SystemEchoReferenceChanged(
                mumcord_engine::echo_reference::SystemEchoReferenceStatus::Active,
            ),
        );
        assert!(!echo["status"].is_null());

        let stopped = emitted::<commands::recording::RecordingChanged>(
            0,
            EngineEvent::RecordingChanged(None),
        );
        assert_eq!(stopped, json!({ "status": null }));
        let running = emitted::<commands::recording::RecordingChanged>(
            0,
            EngineEvent::RecordingChanged(Some(mumcord_engine::recording::RecordingStatus {
                elapsed_ms: 1500,
                bytes: 2048,
                slow_disk: false,
                reconnecting: false,
                too_many_people: false,
            })),
        );
        assert!(running["status"].is_object());

        let profiles = emitted::<channel_audio::ChannelAudioProfilesChanged>(
            4,
            EngineEvent::ChannelAudioProfilesChanged(Vec::new()),
        );
        assert_eq!(profiles, json!({ "serverId": 4, "profiles": [] }));

        let active = emitted::<channel_audio::ActiveAudioProfileChanged>(
            4,
            EngineEvent::ActiveAudioProfileChanged(None),
        );
        assert_eq!(active, json!({ "active": null }));

        let read_aloud = emitted::<commands::read_aloud::ReadAloudChanged>(
            0,
            EngineEvent::ReadAloudChanged(Default::default()),
        );
        assert!(read_aloud["status"].is_object());
    }

    #[test]
    fn chat_and_history_events_reach_the_ui() {
        // Message edits and reactions name their own server.
        let change = emitted::<chat::MessageChanged>(
            0,
            EngineEvent::MessageChanged {
                server_id: 8,
                change: MessageChange {
                    message_id: "m1".into(),
                    body: "edited".into(),
                    edited_at: Some(1),
                    deleted_at: None,
                    quote_keys: Vec::new(),
                    pending: None,
                    reported: None,
                },
            },
        );
        assert_eq!(change["serverId"], 8);
        assert_eq!(change["change"]["messageId"], "m1");
        assert_eq!(change["change"]["body"], "edited");

        let reactions = emitted::<chat::ReactionsChanged>(
            0,
            EngineEvent::ReactionsChanged {
                server_id: 8,
                message_id: "m1".into(),
                reactions: Vec::new(),
            },
        );
        assert_eq!(
            reactions,
            json!({ "serverId": 8, "messageId": "m1", "reactions": [] })
        );

        let avatar = emitted::<profile::DefaultAvatarSkipped>(
            0,
            EngineEvent::DefaultAvatarSkipped { server_id: 8 },
        );
        assert_eq!(avatar, json!({ "serverId": 8 }));

        let identity = emitted::<identity::ServerIdentityMissing>(
            0,
            EngineEvent::ServerIdentityMissing { server_id: 8 },
        );
        assert_eq!(identity, json!({ "serverId": 8 }));

        let synced = emitted::<history::HistorySynced>(
            2,
            EngineEvent::HistorySynced {
                channel_id: 4,
                messages: Vec::new(),
            },
        );
        assert_eq!(
            synced,
            json!({ "serverId": 2, "channelId": 4, "messages": [] })
        );

        let image = emitted::<history::HistoryImageStatus>(
            2,
            EngineEvent::HistoryImageStatus {
                reference: "img".into(),
                state: HistoryImageState::Manual,
            },
        );
        assert_eq!(image["serverId"], 2);
        assert_eq!(image["reference"], "img");

        let progress = emitted::<commands::full_image::FullImageProgress>(
            2,
            EngineEvent::FullImageProgress {
                reference: "img".into(),
                received: 10,
                total: 40,
            },
        );
        assert_eq!(
            progress,
            json!({ "serverId": 2, "reference": "img", "received": 10, "total": 40 })
        );
    }

    fn sync_status(end: Option<HistorySyncEnd>) -> Value {
        emitted::<history::HistorySyncStatus>(
            2,
            EngineEvent::HistorySyncStatus {
                channel_id: 4,
                running: false,
                added: 3,
                holder: Some("Ann".into()),
                fast: true,
                end,
            },
        )
    }

    #[test]
    fn history_sync_limits_are_split_out_for_the_ui() {
        let own = sync_status(Some(HistorySyncEnd::OwnLimit { days: 30 }));
        assert_eq!(own["serverId"], 2);
        assert_eq!(own["channelId"], 4);
        assert_eq!(own["added"], 3);
        assert_eq!(own["holder"], "Ann");
        assert_eq!(own["fast"], true);
        assert_eq!(own["limitDays"], 30);
        assert_eq!(own["limitHolder"], Value::Null);

        let holder = sync_status(Some(HistorySyncEnd::HolderLimit {
            holder: "Bob".into(),
        }));
        assert_eq!(holder["limitDays"], Value::Null);
        assert_eq!(holder["limitHolder"], "Bob");

        let running = sync_status(None);
        assert_eq!(running["end"], Value::Null);
        assert_eq!(running["limitDays"], Value::Null);
        assert_eq!(running["limitHolder"], Value::Null);
    }

    #[test]
    fn contact_and_privacy_lists_reach_the_ui() {
        assert_eq!(
            emitted::<friends::FriendsChanged>(0, EngineEvent::FriendsChanged(Vec::new())),
            json!({ "friends": [] })
        );
        let requests = emitted::<pm_rules::PmRequestsChanged>(
            6,
            EngineEvent::PmRequestsChanged(Default::default()),
        );
        assert_eq!(requests["serverId"], 6);
        assert_eq!(
            emitted::<pm_rules::AcceptedConversationsChanged>(
                0,
                EngineEvent::AcceptedConversationsChanged(Vec::new())
            ),
            json!({ "conversations": [] })
        );
        assert_eq!(
            emitted::<blocking::BlockedUsersChanged>(
                0,
                EngineEvent::BlockedUsersChanged(Vec::new())
            ),
            json!({ "users": [] })
        );
        assert_eq!(
            emitted::<pm_overview::PmConversationPrefsChanged>(
                0,
                EngineEvent::PmConversationPrefsChanged(Vec::new())
            ),
            json!({ "prefs": [] })
        );
        assert_eq!(
            emitted::<commands::p2p::DirectConsentRequired>(6, EngineEvent::DirectConsentRequired),
            json!({ "serverId": 6 })
        );
    }

    #[test]
    fn presence_events_reach_the_ui() {
        let playing = emitted::<commands::now_playing::NowPlayingChanged>(
            2,
            EngineEvent::NowPlayingChanged {
                session: 11,
                track: Some(NowPlayingView {
                    title: "Song".into(),
                    artist: "Band".into(),
                    album: None,
                    has_cover: false,
                    position_ms: 0,
                    duration_ms: None,
                    playing: true,
                }),
            },
        );
        assert_eq!(playing["serverId"], 2);
        assert_eq!(playing["session"], 11);
        assert_eq!(playing["track"]["title"], "Song");

        let gaming = emitted::<commands::now_gaming::NowGamingChanged>(
            2,
            EngineEvent::NowGamingChanged {
                session: 11,
                game: Some(NowGamingView {
                    name: "Chess".into(),
                    has_icon: false,
                    played_ms: 0,
                    can_join: false,
                }),
            },
        );
        assert_eq!(gaming["serverId"], 2);
        assert_eq!(gaming["game"]["name"], "Chess");

        let quiet = emitted::<commands::whisper::IncomingWhisperChanged>(
            2,
            EngineEvent::IncomingWhisperChanged {
                session: 11,
                kind: None,
            },
        );
        assert_eq!(quiet, json!({ "serverId": 2, "session": 11, "kind": null }));
        let whisper = emitted::<commands::whisper::IncomingWhisperChanged>(
            2,
            EngineEvent::IncomingWhisperChanged {
                session: 11,
                kind: Some(mumcord_engine::whisper::WhisperKind::Whisper),
            },
        );
        assert!(!whisper["kind"].is_null());

        let stats = emitted::<commands::user_stats::UserStatsChanged>(
            2,
            EngineEvent::UserStatsChanged(mumcord_engine::UserStatsView {
                session: 11,
                ..Default::default()
            }),
        );
        assert_eq!(stats["serverId"], 2);
        assert_eq!(stats["session"], 11);

        let sending = emitted::<commands::positional::PositionalSendingChanged>(
            2,
            EngineEvent::PositionalSendingChanged {
                session: 11,
                sending: true,
            },
        );
        assert_eq!(
            sending,
            json!({ "serverId": 2, "session": 11, "sending": true })
        );

        let positional = emitted::<commands::positional::PositionalStatusChanged>(
            0,
            EngineEvent::PositionalStatusChanged(Default::default()),
        );
        assert!(positional["status"].is_object());
        let viewer = emitted::<commands::positional::PositionalViewerUpdated>(
            0,
            EngineEvent::PositionalViewerUpdated(Default::default()),
        );
        assert!(viewer["viewer"].is_object());
    }

    #[test]
    fn connection_extras_reach_the_ui() {
        let actions = emitted::<commands::context_actions::ContextActionsChanged>(
            2,
            EngineEvent::ContextActionsChanged(Vec::new()),
        );
        assert_eq!(actions, json!({ "serverId": 2, "actions": [] }));

        let relay = emitted::<commands::p2p::RelayChanged>(
            2,
            EngineEvent::RelayChanged(Default::default()),
        );
        assert_eq!(relay["serverId"], 2);

        let camera = emitted::<commands::p2p::CameraAvailabilityChanged>(
            2,
            EngineEvent::CameraAvailabilityChanged(Some(
                mumcord_engine::camera::avail::CameraUnavailable::NoRelay,
            )),
        );
        assert_eq!(camera["serverId"], 2);
        assert!(!camera["reason"].is_null());

        let link = emitted::<commands::p2p::P2pLinkChanged>(
            2,
            EngineEvent::P2pLinkChanged {
                session: 11,
                link: None,
            },
        );
        assert_eq!(link, json!({ "serverId": 2, "session": 11, "link": null }));
    }

    #[test]
    fn plugin_relay_data_and_a_quiet_whisper_end_emit_nothing() {
        // Nothing is registered, so any UI event would fail the emit.
        let app = mock_app();
        Builder::<MockRuntime>::new()
            .mount_events(&app)
            .expect("events mount");
        for event in [
            EngineEvent::PluginRelayJoined { joined: vec![11] },
            EngineEvent::WhisperEnded,
        ] {
            emit_ui_event(app.handle(), 2, event).expect("nothing to emit");
        }
    }

    /// A frame channel that reports whether it is still held by someone.
    fn watched_channel() -> (screen_frames::FrameChannel, Arc<()>) {
        let alive = Arc::new(());
        let held = Arc::clone(&alive);
        let channel = tauri::ipc::Channel::new(move |_| {
            let _ = &held;
            Ok(())
        });
        (channel, alive)
    }

    #[test]
    fn ended_screen_shares_and_cameras_drop_their_frame_channels() {
        let (app, seen) = app_capturing::<commands::screen_share::ScreenSharesChanged>();
        let screens = Arc::new(screen_frames::ScreenFrames::default());
        app.manage(Arc::clone(&screens));
        let (ended, ended_alive) = watched_channel();
        let (other_server, other_alive) = watched_channel();
        screens.attach(2, 7, ended);
        screens.attach(3, 7, other_server);

        emit_ui_event(
            app.handle(),
            2,
            EngineEvent::ScreenSharesChanged(Vec::new()),
        )
        .expect("emit");

        assert_eq!(
            Arc::strong_count(&ended_alive),
            1,
            "share 7 on server 2 ended"
        );
        assert_eq!(Arc::strong_count(&other_alive), 2, "server 3 is untouched");
        assert_eq!(
            *seen.lock().expect("events"),
            [json!({ "serverId": 2, "shares": [] })]
        );

        let (app, seen) = app_capturing::<commands::camera::CameraRoomChanged>();
        let cameras = commands::camera::CameraFrames(Default::default());
        let (camera, camera_alive) = watched_channel();
        cameras.0.attach(2, 7, camera);
        app.manage(cameras);

        let room = mumcord_engine::camera::CameraRoomView {
            server_id: 2,
            open: true,
            videos_hidden: false,
            tiles: Vec::new(),
        };
        emit_ui_event(app.handle(), 2, EngineEvent::CameraRoomChanged(room)).expect("emit");

        assert_eq!(Arc::strong_count(&camera_alive), 1, "camera 7 went off");
        let seen = seen.lock().expect("events");
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0]["view"]["open"], true);
    }

    #[test]
    fn watch_party_changes_reach_the_ui() {
        let (app, seen) = app_capturing::<commands::watch_party::WatchPartyChanged>();
        app.manage(watch_player::PlayerServer::default());
        emit_ui_event(app.handle(), 2, EngineEvent::WatchPartyChanged(None)).expect("emit");
        assert_eq!(
            *seen.lock().expect("events"),
            [json!({ "serverId": 2, "party": null })]
        );
    }

    #[test]
    fn recordings_and_file_transfers_reach_the_ui() {
        let saved = emitted::<commands::recording::RecordingSaved>(
            0,
            EngineEvent::RecordingSaved(Box::new(mumcord_engine::recording::RecordingSaved {
                end: mumcord_engine::recording::RecordingEnd::Stopped,
                file: "/rec/talk.ogg".into(),
                mode: mumcord_engine::recording::RecordingMode::Mixed,
                files: 1,
                channel: "Lobby".into(),
                duration_ms: 1500,
                bytes: 2048,
                lost_audio: false,
            })),
        );
        assert_eq!(saved["channel"], "Lobby");
        assert_eq!(saved["files"], 1);

        let chip = emitted::<commands::files::FileChipChanged>(
            0,
            EngineEvent::FileChipChanged(mumcord_engine::files::sender::ChipView {
                id: 7,
                name: "notes.txt".into(),
                size: Some(12),
                state: mumcord_engine::files::sender::ChipState::Ready,
            }),
        );
        assert_eq!(chip["chip"]["id"], 7);
        assert_eq!(chip["chip"]["name"], "notes.txt");

        let card = emitted::<commands::files::FileCardChanged>(
            4,
            EngineEvent::FileCardChanged(Box::new(mumcord_engine::files::card::FileCardView {
                share_id: "s1".into(),
                name: "notes.txt".into(),
                size: 12,
                mime: "text/plain".into(),
                sha256: "ab".into(),
                expires: 0,
                sender_name: "Alice".into(),
                own: false,
                risky: false,
                state: mumcord_engine::files::card::CardState::Available,
                download_block: None,
                share: None,
            })),
        );
        assert_eq!(card["serverId"], 4);
        assert_eq!(card["card"]["shareId"], "s1");

        use mumcord_engine::screen_share as share;
        let encoder = emitted::<commands::screen_share::ScreenEncoderStatusChanged>(
            0,
            EngineEvent::ScreenEncoderStatusChanged(share::EncoderStatus {
                checking: true,
                av1_hardware: None,
                vp9_hardware: None,
                av1_software_limit: None,
                active: share::ActiveEncoder {
                    codec: share::wire::Codec::Vp9,
                    gpu: None,
                },
                av1_skipped: None,
                software_warning: false,
            }),
        );
        assert_eq!(encoder["status"]["checking"], true);
    }

    #[test]
    fn crash_reports_name_the_install_and_the_screens() {
        assert_eq!(install_label(true, true, || true), "portable");
        assert_eq!(install_label(false, true, || true), "AppImage");
        assert_eq!(install_label(false, false, || true), "Flatpak");
        assert_eq!(
            install_label(false, false, || false),
            "installed package or build"
        );
        assert_eq!(
            screens_label([(1920, 1080, 1.0), (2560, 1440, 1.5)].into_iter()),
            "1920x1080 @1x, 2560x1440 @1.5x"
        );
        assert_eq!(screens_label(std::iter::empty()), "");
        assert_eq!(diag_version(false), version::DISPLAY);
        assert_eq!(
            diag_version(true),
            format!("{} (portable)", version::DISPLAY)
        );
    }

    #[test]
    fn camera_backgrounds_come_from_the_bundle_or_the_named_folder() {
        let resource = tempfile::tempdir().expect("temp dir");
        let named = tempfile::tempdir().expect("temp dir");
        let named_os = || Some(named.path().as_os_str().to_owned());
        // A resource folder without the backgrounds falls back to the named folder.
        assert_eq!(
            camera_backgrounds_in(Some(resource.path().to_owned()), named_os),
            Some(named.path().to_owned())
        );
        let bundled = resource.path().join("camera-backgrounds");
        std::fs::create_dir(&bundled).expect("bundled folder");
        assert_eq!(
            camera_backgrounds_in(Some(resource.path().to_owned()), named_os),
            Some(bundled)
        );
        assert_eq!(camera_backgrounds_in(None, || None), None);
        let missing = named.path().join("missing");
        assert_eq!(
            camera_backgrounds_in(None, || Some(missing.into_os_string())),
            None
        );
    }

    #[test]
    fn camera_changes_reach_the_ui() {
        let view = emitted::<commands::camera::CameraChanged>(
            0,
            EngineEvent::CameraChanged(mumcord_engine::camera::CameraView {
                server_id: 2,
                state: mumcord_engine::camera::CameraState::Preview,
                error: None,
                broadcast: None,
                viewers: Vec::new(),
                paused: false,
            }),
        );
        assert_eq!(view["view"]["serverId"], 2);
    }
}
