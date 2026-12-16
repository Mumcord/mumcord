//! Global hotkeys beyond push-to-talk (issue #64, FR-3.72, FR-3.73); see [`crate::hotkeys`].

use mumcord_engine::{Engine, store};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use super::types::{
    ApiError, ApiResult, ErrorCode, ServerId, to_api_server_id, to_engine_server_id,
};
use crate::ptt::{Backend, current_backend};

/// What a global hotkey does.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HotkeyAction {
    ToggleMute,
    ToggleDeafen,
    ToggleDnd,
    /// Leaves voice, or joins voice again on the shown server.
    JoinLeaveVoice,
    /// Moves voice to the next connected server.
    SwitchVoiceServer,
    /// Moves voice to the channel at `path` (names below the root) on `serverId`.
    SwitchChannel {
        #[serde(rename = "serverId")]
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
    /// Stops reading aloud and empties its queue (spec 22 section 5.6).
    StopReading,
}

impl From<store::HotkeyAction> for HotkeyAction {
    fn from(action: store::HotkeyAction) -> Self {
        use store::HotkeyAction as S;
        match action {
            S::ToggleMute => Self::ToggleMute,
            S::ToggleDeafen => Self::ToggleDeafen,
            S::ToggleDnd => Self::ToggleDnd,
            S::JoinLeaveVoice => Self::JoinLeaveVoice,
            S::SwitchVoiceServer => Self::SwitchVoiceServer,
            S::SwitchChannel { server_id, path } => Self::SwitchChannel {
                server_id: to_api_server_id(server_id),
                path,
            },
            S::PreviousChannel => Self::PreviousChannel,
            S::ToggleMemberColumn => Self::ToggleMemberColumn,
            S::TogglePositional => Self::TogglePositional,
            S::OpenPositionalViewer => Self::OpenPositionalViewer,
            S::OpenQuickSettings => Self::OpenQuickSettings,
            S::OpenMumcord => Self::OpenMumcord,
            S::ToggleRecording => Self::ToggleRecording,
            S::StopReading => Self::StopReading,
        }
    }
}

impl From<HotkeyAction> for store::HotkeyAction {
    fn from(action: HotkeyAction) -> Self {
        use HotkeyAction as A;
        match action {
            A::ToggleMute => Self::ToggleMute,
            A::ToggleDeafen => Self::ToggleDeafen,
            A::ToggleDnd => Self::ToggleDnd,
            A::JoinLeaveVoice => Self::JoinLeaveVoice,
            A::SwitchVoiceServer => Self::SwitchVoiceServer,
            A::SwitchChannel { server_id, path } => Self::SwitchChannel {
                server_id: to_engine_server_id(server_id),
                path,
            },
            A::PreviousChannel => Self::PreviousChannel,
            A::ToggleMemberColumn => Self::ToggleMemberColumn,
            A::TogglePositional => Self::TogglePositional,
            A::OpenPositionalViewer => Self::OpenPositionalViewer,
            A::OpenQuickSettings => Self::OpenQuickSettings,
            A::OpenMumcord => Self::OpenMumcord,
            A::ToggleRecording => Self::ToggleRecording,
            A::StopReading => Self::StopReading,
        }
    }
}

/// A global hotkey: the key as returned by `hotkey_check` and its action.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct Hotkey {
    pub key: String,
    pub action: HotkeyAction,
}

impl From<store::Hotkey> for Hotkey {
    fn from(hotkey: store::Hotkey) -> Self {
        Self {
            key: hotkey.key,
            action: hotkey.action.into(),
        }
    }
}

impl From<Hotkey> for store::Hotkey {
    fn from(hotkey: Hotkey) -> Self {
        Self {
            key: hotkey.key,
            action: hotkey.action.into(),
        }
    }
}

/// The key being set: push-to-talk, an existing hotkey (index into `hotkeys`), a whisper
/// target's key (#67), the camera hotkey (FR-8.20), or a new hotkey.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HotkeySlot {
    PushToTalk,
    Hotkey {
        index: u32,
    },
    #[serde(rename_all = "camelCase")]
    Whisper {
        target_id: String,
    },
    Camera,
    New,
}

/// Mumcord's own window shortcuts, which a global hotkey would swallow.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum InAppShortcut {
    /// Ctrl+Shift+U: show or hide the member column.
    MemberColumn,
    /// Ctrl+Shift+N: the notification centre.
    NotificationCentre,
    /// Ctrl+K, Ctrl+F: search.
    Search,
    /// Ctrl+W: close a separate window.
    CloseWindow,
}

/// What already uses a key.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HotkeyConflict {
    /// The hotkey at `index` in `hotkeys`.
    Hotkey {
        index: u32,
    },
    PushToTalk,
    /// The camera hotkey (FR-8.20).
    Camera,
    /// The hold-to-talk key of a whisper target (#67), named by the user.
    #[serde(rename_all = "camelCase")]
    Whisper {
        target_id: String,
        name: String,
    },
    /// One of Mumcord's own shortcuts; cannot be cleared.
    InApp {
        shortcut: InAppShortcut,
    },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyCheck {
    /// The key in the stored form, e.g. `"Ctrl+Shift+D"`.
    pub key: String,
    pub conflict: Option<HotkeyConflict>,
}

/// How hotkeys reach Mumcord in this session.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum HotkeysMode {
    /// X11, Windows, macOS, Wayland compatibility mode.
    Global,
    /// Native Wayland: the desktop asks once to allow the shortcuts.
    Portal,
    /// Native Wayland without the global-shortcuts portal: only while Mumcord has the focus.
    Unavailable,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct HotkeysStatus {
    pub mode: HotkeysMode,
    /// Indices into `hotkeys` whose key could not be registered (taken by another app, or the
    /// desktop assigned none).
    pub failed: Vec<u32>,
    /// The camera hotkey (FR-8.20) could not be registered.
    pub camera_failed: bool,
}

/// A global hotkey was pressed; the UI runs its action. "Open Mumcord" never arrives here.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyPressed {
    pub action: HotkeyAction,
}

/// Checks a captured key for `slot`: returns it in the stored form and what already uses it.
/// `invalidInput` for keys that cannot be a global shortcut (modifiers only, mouse buttons).
#[tauri::command]
pub fn hotkey_check(
    engine: State<'_, Engine>,
    key: String,
    slot: HotkeySlot,
) -> ApiResult<HotkeyCheck> {
    let settings = engine.settings()?;
    let own_target = match &slot {
        HotkeySlot::Whisper { target_id } => Some(target_id.clone()),
        _ => None,
    };
    let slot_kind = slot.clone();
    let (key, conflict) =
        crate::hotkeys::check(&key, slot, &settings.hotkeys, settings.ptt_key.as_deref())
            .map(|(key, conflict)| {
                let conflict = conflict
                    .or_else(|| {
                        crate::hotkeys::camera_conflict(
                            &key,
                            &slot_kind,
                            settings.camera_hotkey.as_deref(),
                        )
                    })
                    .or_else(|| {
                        crate::hotkeys::whisper_conflict(&key, &settings, own_target.as_deref())
                    });
                (key, conflict)
            })
            .map_err(|err| ApiError::new(ErrorCode::InvalidInput, err.to_string()))?;
    Ok(HotkeyCheck { key, conflict })
}

/// How hotkeys work in this session and which of them could not be registered.
#[tauri::command]
pub async fn hotkeys_status(engine: State<'_, Engine>) -> ApiResult<HotkeysStatus> {
    let hotkeys = engine.settings()?.hotkeys;
    Ok(HotkeysStatus {
        mode: mode(current_backend(), crate::ptt::portal_reachable()).await,
        failed: crate::hotkeys::failed(&hotkeys),
        camera_failed: crate::hotkeys::camera_failed(),
    })
}

/// How hotkeys work with `backend`; `portal_reachable` is only awaited on the portal path.
async fn mode(
    backend: Backend,
    portal_reachable: impl std::future::Future<Output = bool>,
) -> HotkeysMode {
    match backend {
        Backend::GlobalShortcut => HotkeysMode::Global,
        Backend::Portal if portal_reachable.await => HotkeysMode::Portal,
        Backend::Portal => HotkeysMode::Unavailable,
    }
}

/// (Re)binds the hotkeys in the background after a settings change or at start-up.
pub fn configure(app: &tauri::AppHandle, settings: &store::Settings) {
    let (app, settings) = (app.clone(), settings.clone());
    tauri::async_runtime::spawn(async move {
        crate::hotkeys::configure(&app, &settings).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positional_actions_round_trip_through_the_store() {
        for action in [
            HotkeyAction::TogglePositional,
            HotkeyAction::OpenPositionalViewer,
        ] {
            let stored: store::HotkeyAction = action.clone().into();
            assert_eq!(HotkeyAction::from(stored), action);
        }
        let json = serde_json::to_value(HotkeyAction::OpenPositionalViewer).expect("serialise");
        assert_eq!(json, serde_json::json!({ "kind": "openPositionalViewer" }));
        let stored =
            serde_json::to_value(store::HotkeyAction::TogglePositional).expect("serialise");
        assert_eq!(stored, serde_json::json!({ "kind": "toggle_positional" }));
    }

    #[test]
    fn actions_round_trip_through_the_store() {
        let action = HotkeyAction::SwitchChannel {
            server_id: 4,
            path: vec!["Night Owls".into()],
        };
        let stored: store::HotkeyAction = action.clone().into();
        assert_eq!(HotkeyAction::from(stored), action);
        let json = serde_json::to_value(&action).expect("serialise");
        assert_eq!(
            json,
            serde_json::json!({"kind": "switchChannel", "serverId": 4, "path": ["Night Owls"]})
        );
        let json = serde_json::to_value(HotkeyAction::ToggleDnd).expect("serialise");
        assert_eq!(json, serde_json::json!({"kind": "toggleDnd"}));
    }

    #[test]
    fn every_action_round_trips_through_the_store() {
        let actions = [
            HotkeyAction::ToggleMute,
            HotkeyAction::ToggleDeafen,
            HotkeyAction::ToggleDnd,
            HotkeyAction::JoinLeaveVoice,
            HotkeyAction::SwitchVoiceServer,
            HotkeyAction::SwitchChannel {
                server_id: 2,
                path: vec!["A".into(), "B".into()],
            },
            HotkeyAction::PreviousChannel,
            HotkeyAction::ToggleMemberColumn,
            HotkeyAction::TogglePositional,
            HotkeyAction::OpenPositionalViewer,
            HotkeyAction::OpenQuickSettings,
            HotkeyAction::OpenMumcord,
            HotkeyAction::ToggleRecording,
            HotkeyAction::StopReading,
        ];
        for action in actions {
            let hotkey = Hotkey {
                key: "F9".into(),
                action: action.clone(),
            };
            let stored: store::Hotkey = hotkey.clone().into();
            assert_eq!(Hotkey::from(stored), hotkey);
        }
    }

    #[test]
    fn a_checked_key_names_what_already_uses_it() {
        let t = crate::test_support::TestApp::new();
        let mut settings = t.engine().settings().expect("settings");
        settings.hotkeys = vec![store::Hotkey {
            key: "F9".into(),
            action: store::HotkeyAction::ToggleMute,
        }];
        settings.ptt_key = Some("F13".into());
        settings.camera_hotkey = Some("F10".into());
        t.block_on(t.engine().update_settings(settings))
            .expect("save");
        let check = |key: &str, slot: HotkeySlot| hotkey_check(t.engine(), key.into(), slot);

        let taken = check("F9", HotkeySlot::New).expect("valid");
        assert_eq!(taken.key, "F9");
        assert_eq!(taken.conflict, Some(HotkeyConflict::Hotkey { index: 0 }));
        let own = check("F9", HotkeySlot::Hotkey { index: 0 }).expect("valid");
        assert_eq!(own.conflict, None);
        assert_eq!(
            check("F13", HotkeySlot::New).expect("valid").conflict,
            Some(HotkeyConflict::PushToTalk)
        );
        assert_eq!(
            check(
                "F10",
                HotkeySlot::Whisper {
                    target_id: "t1".into()
                }
            )
            .expect("valid")
            .conflict,
            Some(HotkeyConflict::Camera)
        );
        assert_eq!(
            check("F10", HotkeySlot::Camera).expect("valid").conflict,
            None
        );
        assert_eq!(
            check("Ctrl+Shift+U", HotkeySlot::New)
                .expect("valid")
                .conflict,
            Some(HotkeyConflict::InApp {
                shortcut: InAppShortcut::MemberColumn
            })
        );
        let refused = check("Shift", HotkeySlot::New).expect_err("modifier only");
        assert_eq!(refused.code, ErrorCode::InvalidInput);
    }

    #[test]
    fn mode_follows_the_backend_and_the_portal() {
        async fn never() -> bool {
            panic!("the portal is not asked for the global-shortcut path")
        }
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        assert_eq!(
            rt.block_on(mode(Backend::GlobalShortcut, never())),
            HotkeysMode::Global
        );
        assert_eq!(
            rt.block_on(mode(Backend::Portal, async { true })),
            HotkeysMode::Portal
        );
        assert_eq!(
            rt.block_on(mode(Backend::Portal, async { false })),
            HotkeysMode::Unavailable
        );
    }
}
