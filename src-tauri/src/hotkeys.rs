//! Global hotkeys beyond push-to-talk (issue #64, FR-3.72, FR-3.73).
//!
//! Same backends as push-to-talk ([`crate::ptt`]): `tauri-plugin-global-shortcut` on X11,
//! Windows, macOS and in the Wayland compatibility mode; on native Wayland one session of the
//! XDG `GlobalShortcuts` portal for all hotkeys, so the desktop asks for consent once per set.
//! Without the portal, or with "Work while Mumcord is in the background" off, the UI handles
//! the keys itself while its window has the focus.
//!
//! Nothing is bound by default (Q1.7); the defaults of the settings screen (issue #584) work in
//! the window only and are handled by the UI, never registered here. A key press runs
//! [`trigger`]: "Open Mumcord" brings the window to the front here, every other action goes to
//! the UI as [`HotkeyPressed`], which already knows the voice server, the channels and the
//! layout. The camera hotkey (`camera_hotkey`, FR-8.20) is bound with the actions and runs
//! [`toggle_camera`] here.
//!
//! Other features bind their keys through [`bind_group`] as well (whisper targets, #67): each
//! [`Group`] is replaced as a whole and never touches the keys of another group.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use mumcord_engine::camera::{CameraState, CameraView};
use mumcord_engine::store::{self, Hotkey, HotkeyAction};
use mumcord_engine::{Engine, ServerId};
use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use crate::commands::hotkeys::{HotkeyConflict, HotkeyPressed, HotkeySlot, InAppShortcut};
use crate::ptt::{Backend, KeyError, current_backend, normalize_key};

/// Receives `true` when a key goes down and `false` when it comes up again.
pub type Sink = Arc<dyn Fn(bool) + Send + Sync>;

/// One key of a [`Group`].
pub struct Binding {
    /// Stable within the group; the portal files the shortcut under it.
    pub id: String,
    /// What the desktop's shortcut settings show (Wayland).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub description: String,
    /// Canonical key, see [`normalize_key`].
    pub key: String,
    pub sink: Sink,
}

/// Owners of global keys besides push-to-talk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Actions,
    /// Hold-to-talk keys of whisper targets (#67), see [`crate::ptt::whisper`].
    Whisper,
}

impl Group {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn prefix(self) -> &'static str {
        match self {
            Self::Actions => "hotkey",
            Self::Whisper => "whisper",
        }
    }
}

#[derive(Default)]
struct GroupState {
    /// Keys registered with the global-shortcut plugin.
    registered: Vec<String>,
    #[cfg(target_os = "linux")]
    portal: Option<crate::ptt::portal::Binding>,
}

#[derive(Default)]
struct State {
    groups: HashMap<Group, GroupState>,
    /// Ids of action hotkeys that could not be bound, for the settings.
    failed: Vec<String>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// Serialises rebinding so two settings changes cannot interleave.
static OPERATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut guard: MutexGuard<'_, Option<State>> =
        STATE.lock().unwrap_or_else(PoisonError::into_inner);
    f(guard.get_or_insert_with(State::default))
}

// ---------------------------------------------------------------------------------------------
// Conflicts
// ---------------------------------------------------------------------------------------------

/// Window-wide shortcuts of Mumcord itself (Ctrl, or Cmd on macOS). A global hotkey on one of
/// them would swallow it, so they are refused.
const IN_APP: [(&str, InAppShortcut); 10] = [
    ("Ctrl+Shift+U", InAppShortcut::MemberColumn),
    ("Shift+Super+U", InAppShortcut::MemberColumn),
    ("Ctrl+Shift+N", InAppShortcut::NotificationCentre),
    ("Shift+Super+N", InAppShortcut::NotificationCentre),
    ("Ctrl+K", InAppShortcut::Search),
    ("Super+K", InAppShortcut::Search),
    ("Ctrl+F", InAppShortcut::Search),
    ("Super+F", InAppShortcut::Search),
    ("Ctrl+W", InAppShortcut::CloseWindow),
    ("Super+W", InAppShortcut::CloseWindow),
];

/// Validates `key` for `slot` and returns its canonical form with the first thing already
/// using it: Mumcord's own shortcuts, push-to-talk, or another hotkey.
pub fn check(
    key: &str,
    slot: HotkeySlot,
    hotkeys: &[Hotkey],
    ptt_key: Option<&str>,
) -> Result<(String, Option<HotkeyConflict>), KeyError> {
    let key = normalize_key(key)?;
    let same = |other: &str| normalize_key(other).is_ok_and(|o| o == key);
    let conflict = if let Some((_, shortcut)) = IN_APP.iter().find(|(k, _)| *k == key) {
        Some(HotkeyConflict::InApp {
            shortcut: *shortcut,
        })
    } else if slot != HotkeySlot::PushToTalk && ptt_key.is_some_and(same) {
        Some(HotkeyConflict::PushToTalk)
    } else {
        hotkeys
            .iter()
            .enumerate()
            .find(|(i, h)| {
                slot != HotkeySlot::Hotkey {
                    index: index_of(*i),
                } && same(&h.key)
            })
            .map(|(i, _)| HotkeyConflict::Hotkey { index: index_of(i) })
    };
    Ok((key, conflict))
}

/// [`HotkeyConflict::Camera`] when `key` (canonical) is the camera hotkey and `slot` is not.
pub fn camera_conflict(
    key: &str,
    slot: &HotkeySlot,
    camera_key: Option<&str>,
) -> Option<HotkeyConflict> {
    let taken = camera_key.is_some_and(|k| normalize_key(k).is_ok_and(|k| k == key));
    (taken && *slot != HotkeySlot::Camera).then_some(HotkeyConflict::Camera)
}

/// The whisper target (#67) other than `except` whose hold-to-talk key is `key` (canonical).
pub fn whisper_conflict(
    key: &str,
    settings: &store::Settings,
    except: Option<&str>,
) -> Option<HotkeyConflict> {
    settings
        .whisper_targets
        .iter()
        .filter(|t| Some(t.id.as_str()) != except)
        .find(|t| {
            t.hotkey
                .as_deref()
                .is_some_and(|k| normalize_key(k).is_ok_and(|k| k == key))
        })
        .map(|t| HotkeyConflict::Whisper {
            target_id: t.id.clone(),
            name: t.name.clone(),
        })
}

fn index_of(i: usize) -> u32 {
    u32::try_from(i).unwrap_or(u32::MAX)
}

// ---------------------------------------------------------------------------------------------
// Actions
// ---------------------------------------------------------------------------------------------

/// Binds the action hotkeys of `settings`: all of them while "Work while Mumcord is in the
/// background" is on, none while it is off.
pub async fn configure(app: &AppHandle, settings: &store::Settings) {
    let bindings = if settings.global_hotkeys {
        let mut bindings = action_bindings(app, &settings.hotkeys);
        bindings.extend(camera_binding(app, settings.camera_hotkey.as_deref()));
        bindings
    } else {
        Vec::new()
    };
    let failed = bind_group(app, Group::Actions, bindings).await;
    with_state(|state| state.failed = failed);
}

/// Indices into `hotkeys` whose key could not be bound in the last [`configure`].
pub fn failed(hotkeys: &[Hotkey]) -> Vec<u32> {
    let failed = with_state(|state| state.failed.clone());
    hotkeys
        .iter()
        .enumerate()
        .filter(|(_, h)| failed.contains(&action_id(&h.action)))
        .map(|(i, _)| index_of(i))
        .collect()
}

/// Whether the camera hotkey could not be bound in the last [`configure`].
pub fn camera_failed() -> bool {
    with_state(|state| state.failed.iter().any(|id| id == CAMERA_ID))
}

fn action_bindings(app: &AppHandle, hotkeys: &[Hotkey]) -> Vec<Binding> {
    hotkeys
        .iter()
        .map(|hotkey| {
            let (app, action) = (app.clone(), hotkey.action.clone());
            Binding {
                id: action_id(&hotkey.action),
                description: action_description(&hotkey.action),
                key: hotkey.key.clone(),
                sink: Arc::new(move |pressed| {
                    if pressed {
                        trigger(&app, &action);
                    }
                }),
            }
        })
        .collect()
}

/// Runs a pressed action hotkey.
fn trigger(app: &AppHandle, action: &HotkeyAction) {
    match action {
        HotkeyAction::OpenMumcord => {
            crate::window::show(app);
            return;
        }
        // The menu and the viewer open in the window, which must be in front to be seen.
        HotkeyAction::OpenQuickSettings | HotkeyAction::OpenPositionalViewer => {
            crate::window::show(app);
        }
        // The first recording shows the consent notice instead, which must be seen (FR-26.33).
        HotkeyAction::ToggleRecording => {
            let engine = app.state::<mumcord_engine::Engine>();
            let notice_pending = engine
                .settings()
                .is_ok_and(|s| !s.recording_notice_confirmed);
            if notice_pending && engine.recording_status().is_none() {
                crate::window::show(app);
            }
        }
        _ => {}
    }
    let event = HotkeyPressed {
        action: action.clone().into(),
    };
    if let Err(e) = event.emit(app) {
        tracing::warn!(error = %e, "telling the UI about a hotkey failed");
    }
}

/// Id of the camera hotkey; it is not an action of the hotkeys list.
const CAMERA_ID: &str = "camera";

fn camera_binding(app: &AppHandle, key: Option<&str>) -> Option<Binding> {
    let app = app.clone();
    Some(Binding {
        id: CAMERA_ID.to_owned(),
        description: "Turn camera on / off".to_owned(),
        key: key?.to_owned(),
        sink: Arc::new(move |pressed| {
            if pressed {
                toggle_camera(&app);
            }
        }),
    })
}

/// What the camera hotkey does (FR-8.20).
#[derive(Debug, PartialEq, Eq)]
enum CameraStep {
    /// The camera is on (or being turned on): off at once, without asking (FR-8.19).
    TurnOff(ServerId),
    /// The camera is off: the window comes to the front and the preview opens (FR-8.10).
    OpenPreview(ServerId),
    /// The preview is already open, or there is no voice server to use the camera on: only
    /// the window comes to the front.
    Show,
}

fn camera_step(view: Option<&CameraView>, voice: Option<ServerId>) -> CameraStep {
    match view {
        Some(view) if matches!(view.state, CameraState::Requesting | CameraState::OnAir) => {
            CameraStep::TurnOff(view.server_id)
        }
        Some(view) if view.state == CameraState::Preview => CameraStep::Show,
        _ => voice.map_or(CameraStep::Show, CameraStep::OpenPreview),
    }
}

/// Runs the camera hotkey on the voice server, where the camera is used.
fn toggle_camera(app: &AppHandle) {
    let engine = app.state::<Engine>();
    match camera_step(engine.camera_view().as_ref(), engine.voice_server()) {
        CameraStep::TurnOff(server_id) => engine.camera_turn_off(server_id),
        CameraStep::OpenPreview(server_id) => {
            crate::window::show(app);
            // The preview reports its state (and the dialog opens) through `cameraChanged`.
            if let Err(e) = engine.camera_preview_start(server_id) {
                tracing::warn!(
                    error = e.code(),
                    "opening the camera preview from the hotkey failed"
                );
            }
        }
        CameraStep::Show => crate::window::show(app),
    }
}

/// A stable id per action; "switch to channel" also names its channel, so the desktop keeps
/// one entry per channel.
fn action_id(action: &HotkeyAction) -> String {
    let name = match action {
        HotkeyAction::ToggleMute => "mute",
        HotkeyAction::ToggleDeafen => "deafen",
        HotkeyAction::ToggleDnd => "dnd",
        HotkeyAction::JoinLeaveVoice => "join-leave-voice",
        HotkeyAction::SwitchVoiceServer => "switch-voice-server",
        HotkeyAction::SwitchChannel { server_id, path } => {
            return format!("channel-{server_id}-{}", path.join("/"));
        }
        HotkeyAction::PreviousChannel => "previous-channel",
        HotkeyAction::ToggleMemberColumn => "member-column",
        HotkeyAction::TogglePositional => "positional",
        HotkeyAction::OpenPositionalViewer => "positional-viewer",
        HotkeyAction::OpenQuickSettings => "quick-settings",
        HotkeyAction::OpenMumcord => "open",
        HotkeyAction::ToggleRecording => "recording",
        HotkeyAction::StopReading => "stop-reading",
    };
    name.to_owned()
}

/// English description for the desktop's shortcut list; the desktop shows it as it is.
fn action_description(action: &HotkeyAction) -> String {
    match action {
        HotkeyAction::ToggleMute => "Mute / unmute microphone".to_owned(),
        HotkeyAction::ToggleDeafen => "Deafen / undeafen".to_owned(),
        HotkeyAction::ToggleDnd => "Toggle Do Not Disturb".to_owned(),
        HotkeyAction::JoinLeaveVoice => "Join / leave voice".to_owned(),
        HotkeyAction::SwitchVoiceServer => "Switch voice server".to_owned(),
        HotkeyAction::SwitchChannel { path, .. } => {
            format!("Switch to channel {}", path.join(" / "))
        }
        HotkeyAction::PreviousChannel => "Back to previous channel".to_owned(),
        HotkeyAction::ToggleMemberColumn => "Show / hide member column".to_owned(),
        HotkeyAction::TogglePositional => "Toggle positional audio".to_owned(),
        HotkeyAction::OpenPositionalViewer => "Open positional audio viewer".to_owned(),
        HotkeyAction::OpenQuickSettings => "Open quick settings".to_owned(),
        HotkeyAction::OpenMumcord => "Open Mumcord".to_owned(),
        HotkeyAction::ToggleRecording => "Start / stop recording".to_owned(),
        HotkeyAction::StopReading => "Stop reading aloud".to_owned(),
    }
}

// ---------------------------------------------------------------------------------------------
// Groups
// ---------------------------------------------------------------------------------------------

/// Replaces the keys of `group` with `bindings`. Returns the ids that could not be bound,
/// e.g. because another app holds the key or the desktop assigned none.
pub async fn bind_group(app: &AppHandle, group: Group, bindings: Vec<Binding>) -> Vec<String> {
    let _guard = OPERATION.lock().await;
    unbind(app, group);
    if bindings.is_empty() {
        return Vec::new();
    }
    match current_backend() {
        Backend::GlobalShortcut => register_all(app, group, bindings),
        Backend::Portal => bind_portal(group, bindings).await,
    }
}

fn unbind(app: &AppHandle, group: Group) {
    let old = with_state(|state| state.groups.remove(&group)).unwrap_or_default();
    #[cfg(target_os = "linux")]
    if let Some(binding) = old.portal {
        binding.close();
    }
    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "windows",
        target_os = "macos"
    ))]
    {
        use tauri_plugin_global_shortcut::GlobalShortcutExt;

        for key in old.registered {
            if let Err(err) = app.global_shortcut().unregister(key.as_str()) {
                tracing::warn!("unregistering a hotkey failed: {err}");
            }
        }
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "windows",
        target_os = "macos"
    )))]
    let _ = (app, old);
}

#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "windows",
    target_os = "macos"
))]
fn register_all(app: &AppHandle, group: Group, bindings: Vec<Binding>) -> Vec<String> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

    let mut registered = Vec::new();
    let mut failed = Vec::new();
    for binding in bindings {
        let key = match normalize_key(&binding.key) {
            Ok(key) => key,
            Err(err) => {
                tracing::warn!("hotkey rejected: {err}");
                failed.push(binding.id);
                continue;
            }
        };
        // Key repeat sends further presses while the key is held; only the first one counts.
        let held = AtomicBool::new(false);
        let sink = binding.sink;
        let result =
            app.global_shortcut()
                .on_shortcut(key.as_str(), move |_app, _shortcut, event| {
                    let pressed = event.state == ShortcutState::Pressed;
                    if held.swap(pressed, Ordering::Relaxed) != pressed {
                        sink(pressed);
                    }
                });
        match result {
            Ok(()) => registered.push(key),
            Err(err) => {
                tracing::warn!("registering a hotkey failed: {err}");
                failed.push(binding.id);
            }
        }
    }
    with_state(|state| state.groups.entry(group).or_default().registered = registered);
    failed
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "windows",
    target_os = "macos"
)))]
fn register_all(_app: &AppHandle, _group: Group, bindings: Vec<Binding>) -> Vec<String> {
    bindings.into_iter().map(|b| b.id).collect()
}

#[cfg(target_os = "linux")]
async fn bind_portal(group: Group, bindings: Vec<Binding>) -> Vec<String> {
    use crate::ptt::portal;

    // Portal ids are shared by all sessions of the app, so each group gets its own prefix.
    let portal_id = |id: &str| format!("{}-{id}", group.prefix());
    let triggers: Vec<Option<String>> = bindings
        .iter()
        .map(|b| {
            normalize_key(&b.key)
                .ok()
                .and_then(|k| crate::ptt::portal_trigger(&k))
        })
        .collect();
    let ids: Vec<String> = bindings.iter().map(|b| portal_id(&b.id)).collect();
    let requests: Vec<portal::Request<'_>> = bindings
        .iter()
        .zip(&ids)
        .zip(&triggers)
        .map(|((b, id), trigger)| portal::Request {
            id,
            description: &b.description,
            preferred_trigger: trigger.as_deref(),
        })
        .collect();
    let sinks: HashMap<String, Sink> = ids
        .iter()
        .cloned()
        .zip(bindings.iter().map(|b| b.sink.clone()))
        .collect();
    let sink: portal::Sink = Arc::new(move |id, pressed| {
        if let Some(sink) = sinks.get(id) {
            sink(pressed);
        }
    });
    match portal::bind(&requests, sink).await {
        Ok((binding, shortcuts)) => {
            with_state(|state| state.groups.entry(group).or_default().portal = Some(binding));
            bindings
                .iter()
                .zip(&ids)
                .filter(|(_, id)| portal::trigger_of(&shortcuts, id).is_none())
                .map(|(b, _)| b.id.clone())
                .collect()
        }
        Err(err) => {
            tracing::warn!("binding hotkeys via the portal failed: {err}");
            bindings.into_iter().map(|b| b.id).collect()
        }
    }
}

#[cfg(not(target_os = "linux"))]
async fn bind_portal(_group: Group, bindings: Vec<Binding>) -> Vec<String> {
    bindings.into_iter().map(|b| b.id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hotkey(key: &str, action: HotkeyAction) -> Hotkey {
        Hotkey {
            key: key.into(),
            action,
        }
    }

    fn camera(server_id: ServerId, state: CameraState) -> CameraView {
        let mut view = CameraView::off(server_id);
        view.state = state;
        view
    }

    #[test]
    fn camera_hotkey_opens_the_preview_when_off_and_turns_off_when_on() {
        assert_eq!(camera_step(None, Some(3)), CameraStep::OpenPreview(3));
        assert_eq!(
            camera_step(Some(&camera(3, CameraState::Off)), Some(3)),
            CameraStep::OpenPreview(3)
        );
        assert_eq!(camera_step(None, None), CameraStep::Show);
        assert_eq!(
            camera_step(Some(&camera(3, CameraState::Preview)), Some(3)),
            CameraStep::Show
        );
        // The camera's own server counts, even when voice moved meanwhile.
        for state in [CameraState::Requesting, CameraState::OnAir] {
            assert_eq!(
                camera_step(Some(&camera(2, state)), Some(3)),
                CameraStep::TurnOff(2)
            );
        }
    }

    #[test]
    fn check_normalises_and_finds_no_conflict() {
        let hotkeys = [hotkey("Ctrl+Shift+F7", HotkeyAction::ToggleMute)];
        let (key, conflict) =
            check("control+shift+KeyD", HotkeySlot::New, &hotkeys, Some("F13")).expect("valid");
        assert_eq!(key, "Ctrl+Shift+D");
        assert_eq!(conflict, None);
    }

    #[test]
    fn check_reports_another_hotkey() {
        let hotkeys = [
            hotkey("Ctrl+Shift+F7", HotkeyAction::ToggleMute),
            hotkey("Alt+F8", HotkeyAction::ToggleDeafen),
        ];
        let (_, conflict) =
            check("shift+control+F7", HotkeySlot::New, &hotkeys, None).expect("valid");
        assert_eq!(conflict, Some(HotkeyConflict::Hotkey { index: 0 }));
        // Assigning a key again to the same action is no conflict.
        let (_, conflict) =
            check("Alt+F8", HotkeySlot::Hotkey { index: 1 }, &hotkeys, None).expect("valid");
        assert_eq!(conflict, None);
    }

    #[test]
    fn check_reports_push_to_talk_except_for_itself() {
        let hotkeys = [hotkey("F9", HotkeyAction::ToggleDnd)];
        let (_, conflict) = check("F13", HotkeySlot::New, &[], Some("F13")).expect("valid");
        assert_eq!(conflict, Some(HotkeyConflict::PushToTalk));
        let (_, conflict) = check("F13", HotkeySlot::PushToTalk, &[], Some("F13")).expect("valid");
        assert_eq!(conflict, None);
        let (_, conflict) = check("F9", HotkeySlot::PushToTalk, &hotkeys, None).expect("valid");
        assert_eq!(conflict, Some(HotkeyConflict::Hotkey { index: 0 }));
        // A mouse button for push-to-talk never clashes with a keyboard key.
        let (_, conflict) = check("F9", HotkeySlot::New, &[], Some("Mouse4")).expect("valid");
        assert_eq!(conflict, None);
    }

    #[test]
    fn camera_conflict_reports_the_camera_key_except_for_itself() {
        let camera = Some("control+shift+KeyV");
        assert_eq!(
            camera_conflict("Ctrl+Shift+V", &HotkeySlot::New, camera),
            Some(HotkeyConflict::Camera)
        );
        assert_eq!(
            camera_conflict("Ctrl+Shift+V", &HotkeySlot::PushToTalk, camera),
            Some(HotkeyConflict::Camera)
        );
        assert_eq!(
            camera_conflict("Ctrl+Shift+V", &HotkeySlot::Camera, camera),
            None
        );
        assert_eq!(
            camera_conflict("Ctrl+Shift+B", &HotkeySlot::New, camera),
            None
        );
        assert_eq!(
            camera_conflict("Ctrl+Shift+V", &HotkeySlot::New, None),
            None
        );
    }

    #[test]
    fn check_refuses_mumcords_own_shortcuts() {
        for (key, shortcut) in [
            ("control+shift+KeyU", InAppShortcut::MemberColumn),
            ("Super+Shift+KeyU", InAppShortcut::MemberColumn),
            ("Ctrl+Shift+N", InAppShortcut::NotificationCentre),
            ("Ctrl+KeyK", InAppShortcut::Search),
            ("Meta+KeyF", InAppShortcut::Search),
            ("Ctrl+W", InAppShortcut::CloseWindow),
        ] {
            let (_, conflict) = check(key, HotkeySlot::New, &[], None).expect("valid");
            assert_eq!(conflict, Some(HotkeyConflict::InApp { shortcut }), "{key}");
        }
        // Without Shift, U is free; with Shift, Ctrl+Shift+M is: it is the mute default (#584).
        let (_, conflict) = check("Ctrl+U", HotkeySlot::New, &[], None).expect("valid");
        assert_eq!(conflict, None);
        let (_, conflict) = check("Ctrl+Shift+M", HotkeySlot::New, &[], None).expect("valid");
        assert_eq!(conflict, None);
    }

    #[test]
    fn in_app_shortcuts_are_canonical() {
        for (key, _) in IN_APP {
            assert_eq!(normalize_key(key).as_deref(), Ok(key));
        }
    }

    #[test]
    fn check_rejects_invalid_keys() {
        assert_eq!(
            check("Shift", HotkeySlot::New, &[], None),
            Err(KeyError::ModifierOnly)
        );
        assert!(check("Mouse4", HotkeySlot::New, &[], None).is_err());
        assert_eq!(check("", HotkeySlot::New, &[], None), Err(KeyError::Empty));
    }

    #[test]
    fn whisper_keys_conflict_with_hotkeys() {
        let settings = store::Settings {
            whisper_targets: vec![store::WhisperTarget {
                id: "t1".into(),
                name: "Raid leads".into(),
                receivers: store::WhisperReceivers::People {
                    names: vec!["Maya".into()],
                },
                hotkey: Some("control+KeyQ".into()),
            }],
            ..Default::default()
        };
        assert_eq!(
            whisper_conflict("Ctrl+Q", &settings, None),
            Some(HotkeyConflict::Whisper {
                target_id: "t1".into(),
                name: "Raid leads".into()
            })
        );
        assert_eq!(whisper_conflict("Ctrl+R", &settings, None), None);
        assert_eq!(
            whisper_conflict("Ctrl+Q", &settings, Some("t1")),
            None,
            "a target's own key is no conflict"
        );
    }

    #[test]
    fn action_ids_are_unique_per_channel() {
        let a = HotkeyAction::SwitchChannel {
            server_id: 1,
            path: vec!["Lobby".into()],
        };
        let b = HotkeyAction::SwitchChannel {
            server_id: 2,
            path: vec!["Lobby".into()],
        };
        assert_ne!(action_id(&a), action_id(&b));
        assert_eq!(action_id(&HotkeyAction::ToggleMute), "mute");
        assert_eq!(action_description(&a), "Switch to channel Lobby");
    }

    #[test]
    fn positional_actions_have_their_own_ids() {
        assert_eq!(action_id(&HotkeyAction::TogglePositional), "positional");
        assert_eq!(
            action_id(&HotkeyAction::OpenPositionalViewer),
            "positional-viewer"
        );
        assert_eq!(
            action_description(&HotkeyAction::TogglePositional),
            "Toggle positional audio"
        );
    }

    const ALL_SIMPLE: [HotkeyAction; 13] = [
        HotkeyAction::ToggleMute,
        HotkeyAction::ToggleDeafen,
        HotkeyAction::ToggleDnd,
        HotkeyAction::JoinLeaveVoice,
        HotkeyAction::SwitchVoiceServer,
        HotkeyAction::PreviousChannel,
        HotkeyAction::ToggleMemberColumn,
        HotkeyAction::TogglePositional,
        HotkeyAction::OpenPositionalViewer,
        HotkeyAction::OpenQuickSettings,
        HotkeyAction::OpenMumcord,
        HotkeyAction::ToggleRecording,
        HotkeyAction::StopReading,
    ];

    #[test]
    fn every_action_has_its_own_id_and_description() {
        let ids: std::collections::HashSet<_> = ALL_SIMPLE.iter().map(action_id).collect();
        let descriptions: std::collections::HashSet<_> =
            ALL_SIMPLE.iter().map(action_description).collect();
        assert_eq!(ids.len(), ALL_SIMPLE.len());
        assert_eq!(descriptions.len(), ALL_SIMPLE.len());
        assert!(
            !ids.contains(CAMERA_ID),
            "the camera key has an id of its own"
        );
        assert_eq!(
            action_description(&HotkeyAction::ToggleRecording),
            "Start / stop recording"
        );
    }

    #[test]
    fn failed_keys_are_reported_by_their_place_in_the_list() {
        let hotkeys = vec![
            hotkey("Ctrl+1", HotkeyAction::ToggleMute),
            hotkey("Ctrl+2", HotkeyAction::ToggleDeafen),
            hotkey("Ctrl+3", HotkeyAction::OpenMumcord),
        ];
        with_state(|state| state.failed = vec!["deafen".into(), "open".into()]);
        assert_eq!(failed(&hotkeys), vec![1, 2]);
        assert!(!camera_failed());
        with_state(|state| state.failed = vec![CAMERA_ID.into()]);
        assert_eq!(failed(&hotkeys), Vec::<u32>::new());
        assert!(camera_failed());
        with_state(|state| state.failed.clear());
    }
}
