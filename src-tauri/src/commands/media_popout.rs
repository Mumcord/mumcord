//! The watch party, screen share, plugin stage and camera room pop-outs (issue #164, FR-9.48,
//! FR-8.68): each view can
//! move into a window of its own. Which kind is popped out, for which party or share, and whether it stays on top live
//! here, in one place, so the main window and the pop-out never disagree; every change goes to
//! all windows as `mediaPopoutChanged`. Closing a pop-out by any means docks the view again.
//! Always on top is remembered per kind on this device.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime, State, Window, WindowEvent};
use tauri_specta::Event;

use super::types::{ApiError, ApiResult, ErrorCode, ServerId, SessionId};
use crate::aux_window::{CAMERA_POPOUT, SHARE_POPOUT, STAGE_POPOUT, Spec, WATCH_POPOUT};

/// File in the data folder that keeps always on top per kind.
const ON_TOP_FILE: &str = "media-popout.json";

/// The view a pop-out shows.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum MediaPopoutKind {
    /// The watch party player.
    Watch,
    /// A watched screen share.
    Share,
    /// A plugin activity on the stage.
    Stage,
    /// The camera room of the own voice channel.
    Camera,
}

impl MediaPopoutKind {
    const ALL: [Self; 4] = [Self::Watch, Self::Share, Self::Stage, Self::Camera];

    fn spec(self) -> &'static Spec {
        match self {
            Self::Watch => &WATCH_POPOUT,
            Self::Share => &SHARE_POPOUT,
            Self::Stage => &STAGE_POPOUT,
            Self::Camera => &CAMERA_POPOUT,
        }
    }

    fn of_label(label: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.spec().label == label)
    }
}

/// What a pop-out shows: the party of `serverId`, the share of `session` on `serverId`, the
/// activity of `plugin` in the user's channel on `serverId`, or the camera room of `serverId`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MediaPopoutTarget {
    pub server_id: ServerId,
    /// The sharer; `null` for the other kinds.
    pub session: Option<SessionId>,
    /// The plugin whose activity the stage pop-out shows; `null` for the other kinds.
    pub plugin: Option<String>,
}

/// One kind of pop-out.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MediaPopoutSlot {
    /// What the open pop-out shows; `null` while the view is docked in the main window.
    pub target: Option<MediaPopoutTarget>,
    /// Whether the pop-out stays above other windows; remembered while docked.
    pub on_top: bool,
}

/// All pop-outs.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MediaPopoutState {
    pub watch: MediaPopoutSlot,
    pub share: MediaPopoutSlot,
    pub stage: MediaPopoutSlot,
    pub camera: MediaPopoutSlot,
}

impl MediaPopoutState {
    fn slot(&mut self, kind: MediaPopoutKind) -> &mut MediaPopoutSlot {
        match kind {
            MediaPopoutKind::Watch => &mut self.watch,
            MediaPopoutKind::Share => &mut self.share,
            MediaPopoutKind::Stage => &mut self.stage,
            MediaPopoutKind::Camera => &mut self.camera,
        }
    }

    /// The pop-out of `kind` shows `target`; `on_top` replaces the remembered flag when given.
    fn opened(
        &mut self,
        kind: MediaPopoutKind,
        target: MediaPopoutTarget,
        on_top: Option<bool>,
    ) -> bool {
        let slot = self.slot(kind);
        let before = slot.clone();
        slot.target = Some(target);
        if let Some(on_top) = on_top {
            slot.on_top = on_top;
        }
        *slot != before
    }

    /// The pop-out of `kind` is gone; its view is docked again.
    fn closed(&mut self, kind: MediaPopoutKind) -> bool {
        self.slot(kind).target.take().is_some()
    }

    fn set_on_top(&mut self, kind: MediaPopoutKind, on: bool) -> bool {
        let slot = self.slot(kind);
        let changed = slot.on_top != on;
        slot.on_top = on;
        changed
    }

    fn on_top(&self) -> OnTop {
        OnTop {
            watch: self.watch.on_top,
            share: self.share.on_top,
            stage: self.stage.on_top,
            camera: self.camera.on_top,
        }
    }
}

/// Always on top per kind, as stored on this device. Files from before the stage or the camera
/// pop-out lack that kind, which then starts off.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(default)]
struct OnTop {
    watch: bool,
    share: bool,
    stage: bool,
    camera: bool,
}

/// The pop-out state, managed by the app.
#[derive(Default)]
pub struct MediaPopouts(Mutex<MediaPopoutState>);

impl MediaPopouts {
    /// Starts docked, with always on top as remembered.
    pub fn load<R: Runtime>(app: &AppHandle<R>) -> Self {
        Self::with_on_top(on_top_path(app).and_then(|path| read_on_top(&path)))
    }

    fn with_on_top(on_top: Option<OnTop>) -> Self {
        let mut state = MediaPopoutState::default();
        if let Some(on_top) = on_top {
            state.watch.on_top = on_top.watch;
            state.share.on_top = on_top.share;
            state.stage.on_top = on_top.stage;
            state.camera.on_top = on_top.camera;
        }
        Self(Mutex::new(state))
    }

    fn lock(&self) -> MutexGuard<'_, MediaPopoutState> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Which views are popped out changed; sent to every window.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct MediaPopoutChanged {
    pub state: MediaPopoutState,
}

/// Pops the view of `kind` out into its own window showing `target`, or brings the open one to
/// the front (and switches it to `target`). `title` is the localised window title; `onTop`
/// replaces the remembered always-on-top flag when given (picture-in-picture opens with `true`).
#[tauri::command]
pub async fn media_popout_open(
    app: AppHandle,
    popouts: State<'_, MediaPopouts>,
    kind: MediaPopoutKind,
    target: MediaPopoutTarget,
    title: String,
    on_top: Option<bool>,
) -> ApiResult<()> {
    // Updated before the window exists, so the new page reads its target at once.
    let (changed, on_top_changed, on_top_now) = {
        let mut state = popouts.lock();
        let before = state.on_top();
        let changed = state.opened(kind, target, on_top);
        (changed, before != state.on_top(), state.slot(kind).on_top)
    };
    // Async: creating a window from a synchronous command deadlocks on Windows.
    let opened = crate::aux_window::open_with(&app, kind.spec(), Some(&title), on_top_now);
    if let Err(e) = opened {
        tracing::warn!(error = %e, window = kind.spec().label, "opening a pop-out failed");
        if popouts.lock().closed(kind) {
            emit_state(&app, &popouts);
        }
        return Err(ApiError::new(
            ErrorCode::Io,
            format!("opening the pop-out window failed: {e}"),
        ));
    }
    if on_top_changed {
        save_on_top(&app, &popouts);
    }
    if changed {
        emit_state(&app, &popouts);
    }
    Ok(())
}

/// Closes the pop-out of `kind` ("Pop back in", Ctrl+W); the view docks once the window is gone
/// and `mediaPopoutChanged` follows. Nothing happens when it is not open.
#[tauri::command]
pub fn media_popout_close(app: AppHandle, kind: MediaPopoutKind) -> ApiResult<()> {
    crate::aux_window::close(&app, kind.spec());
    Ok(())
}

/// Turns always on top of the pop-out of `kind` on or off, applied at once when it is open and
/// remembered for the next time.
#[tauri::command]
pub fn media_popout_set_on_top(
    app: AppHandle,
    popouts: State<'_, MediaPopouts>,
    kind: MediaPopoutKind,
    on: bool,
) -> ApiResult<()> {
    if let Some(window) = app.get_webview_window(kind.spec().label) {
        window.set_always_on_top(on).map_err(|e| {
            tracing::warn!(error = %e, "setting always on top failed");
            ApiError::new(ErrorCode::Io, format!("setting always on top failed: {e}"))
        })?;
    }
    if popouts.lock().set_on_top(kind, on) {
        save_on_top(&app, &popouts);
        emit_state(&app, &popouts);
    }
    Ok(())
}

/// Renames the open pop-out of `kind`, e.g. when the video or the channel changes.
#[tauri::command]
pub fn media_popout_set_title(
    app: AppHandle,
    kind: MediaPopoutKind,
    title: String,
) -> ApiResult<()> {
    let Some(window) = app.get_webview_window(kind.spec().label) else {
        return Ok(());
    };
    window.set_title(&title).map_err(|e| {
        tracing::warn!(error = %e, "setting the pop-out title failed");
        ApiError::new(ErrorCode::Io, format!("setting the title failed: {e}"))
    })
}

/// Which views are popped out right now, for a window that opens later.
#[tauri::command]
pub fn media_popout_state(popouts: State<'_, MediaPopouts>) -> ApiResult<MediaPopoutState> {
    Ok(popouts.lock().clone())
}

/// Window event hook: a pop-out that is gone, however it was closed, docks its view again.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if !matches!(event, WindowEvent::Destroyed) {
        return;
    }
    let Some(kind) = MediaPopoutKind::of_label(window.label()) else {
        return;
    };
    let app = window.app_handle();
    let popouts = app.state::<MediaPopouts>();
    if popouts.lock().closed(kind) {
        emit_state(app, &popouts);
    }
}

/// Closes every pop-out; they only show what the main window runs.
pub fn close_all(app: &AppHandle) {
    for kind in MediaPopoutKind::ALL {
        crate::aux_window::close(app, kind.spec());
    }
}

fn emit_state(app: &AppHandle, popouts: &MediaPopouts) {
    let state = popouts.lock().clone();
    if let Err(e) = (MediaPopoutChanged { state }).emit(app) {
        tracing::warn!(error = %e, "announcing the pop-out state failed");
    }
}

fn on_top_path<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    match crate::portable::data_dir(app) {
        Ok(dir) => Some(dir.join(ON_TOP_FILE)),
        Err(e) => {
            tracing::warn!(error = %e, "no data folder for the pop-out settings");
            None
        }
    }
}

fn read_on_top(path: &std::path::Path) -> Option<OnTop> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            tracing::warn!(error = %e, "reading the pop-out settings failed");
            return None;
        }
    };
    serde_json::from_str(&text)
        .inspect_err(|e| tracing::warn!(error = %e, "the stored pop-out settings are invalid"))
        .ok()
}

fn save_on_top(app: &AppHandle, popouts: &MediaPopouts) {
    let Some(path) = on_top_path(app) else {
        return;
    };
    let on_top = popouts.lock().on_top();
    if let Err(e) = write_on_top(&path, on_top) {
        tracing::warn!(error = %e, "saving the pop-out settings failed");
    }
}

fn write_on_top(path: &std::path::Path, on_top: OnTop) -> std::io::Result<()> {
    let text = serde_json::to_string(&on_top).map_err(std::io::Error::other)?;
    std::fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARTY: MediaPopoutTarget = MediaPopoutTarget {
        server_id: 1,
        session: None,
        plugin: None,
    };
    const SHARE: MediaPopoutTarget = MediaPopoutTarget {
        server_id: 1,
        session: Some(7),
        plugin: None,
    };

    #[test]
    fn opening_pops_out_only_that_kind() {
        let mut state = MediaPopoutState::default();
        assert!(state.opened(MediaPopoutKind::Share, SHARE, None));
        assert_eq!(state.share.target, Some(SHARE));
        assert_eq!(state.watch, MediaPopoutSlot::default());
        assert!(!state.share.on_top);
    }

    #[test]
    fn opening_again_changes_nothing_unless_the_target_or_flag_differs() {
        let mut state = MediaPopoutState::default();
        assert!(state.opened(MediaPopoutKind::Watch, PARTY, None));
        assert!(!state.opened(MediaPopoutKind::Watch, PARTY, None));
        assert!(!state.opened(MediaPopoutKind::Watch, PARTY, Some(false)));
        assert!(state.opened(MediaPopoutKind::Watch, PARTY, Some(true)));
        let other_server = MediaPopoutTarget {
            server_id: 2,
            session: None,
            plugin: None,
        };
        assert!(state.opened(MediaPopoutKind::Watch, other_server.clone(), None));
        assert_eq!(state.watch.target, Some(other_server));
    }

    #[test]
    fn picture_in_picture_turns_on_top_on_and_it_stays_remembered() {
        let mut state = MediaPopoutState::default();
        state.opened(MediaPopoutKind::Watch, PARTY, Some(true));
        assert!(state.watch.on_top);
        assert!(state.closed(MediaPopoutKind::Watch));
        assert_eq!(state.watch.target, None);
        assert!(state.watch.on_top, "on top survives docking");
        state.opened(MediaPopoutKind::Watch, PARTY, None);
        assert!(
            state.watch.on_top,
            "a plain pop-out keeps the remembered flag"
        );
    }

    #[test]
    fn closing_docks_once() {
        let mut state = MediaPopoutState::default();
        state.opened(MediaPopoutKind::Share, SHARE, None);
        state.opened(MediaPopoutKind::Watch, PARTY, None);
        assert!(state.closed(MediaPopoutKind::Share));
        assert!(!state.closed(MediaPopoutKind::Share));
        assert_eq!(state.watch.target, Some(PARTY), "the other kind stays out");
    }

    #[test]
    fn on_top_is_kept_per_kind() {
        let mut state = MediaPopoutState::default();
        assert!(state.set_on_top(MediaPopoutKind::Share, true));
        assert!(!state.set_on_top(MediaPopoutKind::Share, true));
        assert_eq!(
            state.on_top(),
            OnTop {
                watch: false,
                share: true,
                stage: false,
                camera: false,
            }
        );
    }

    #[test]
    fn the_labels_map_to_their_kind() {
        assert_eq!(
            MediaPopoutKind::of_label(WATCH_POPOUT.label),
            Some(MediaPopoutKind::Watch)
        );
        assert_eq!(
            MediaPopoutKind::of_label(SHARE_POPOUT.label),
            Some(MediaPopoutKind::Share)
        );
        assert_eq!(
            MediaPopoutKind::of_label(STAGE_POPOUT.label),
            Some(MediaPopoutKind::Stage)
        );
        assert_eq!(
            MediaPopoutKind::of_label(CAMERA_POPOUT.label),
            Some(MediaPopoutKind::Camera)
        );
        assert_eq!(MediaPopoutKind::of_label("main"), None);
    }

    #[test]
    fn the_state_serializes_for_the_ui() {
        let mut state = MediaPopoutState::default();
        state.opened(MediaPopoutKind::Share, SHARE, Some(true));
        let json = serde_json::to_value(state).expect("serializes");
        assert_eq!(
            json,
            serde_json::json!({
                "watch": { "target": null, "onTop": false },
                "share": { "target": { "serverId": 1, "session": 7, "plugin": null }, "onTop": true },
                "stage": { "target": null, "onTop": false },
                "camera": { "target": null, "onTop": false },
            })
        );
    }

    #[test]
    fn the_stage_pop_out_follows_its_plugin() {
        let mut state = MediaPopoutState::default();
        let board = MediaPopoutTarget {
            server_id: 1,
            session: None,
            plugin: Some("board-brawl".into()),
        };
        assert!(state.opened(MediaPopoutKind::Stage, board.clone(), None));
        assert!(!state.opened(MediaPopoutKind::Stage, board.clone(), None));
        let dice = MediaPopoutTarget {
            plugin: Some("dice".into()),
            ..board
        };
        assert!(
            state.opened(MediaPopoutKind::Stage, dice.clone(), None),
            "another plugin's activity replaces it"
        );
        assert_eq!(state.stage.target, Some(dice));
        assert_eq!(state.watch, MediaPopoutSlot::default());
        assert_eq!(state.share, MediaPopoutSlot::default());
    }

    #[test]
    fn on_top_files_from_before_the_stage_still_load() {
        let on_top: OnTop =
            serde_json::from_str(r#"{"watch":true,"share":false}"#).expect("old file parses");
        assert_eq!(
            on_top,
            OnTop {
                watch: true,
                share: false,
                stage: false,
                camera: false,
            }
        );
    }

    #[test]
    fn on_top_is_remembered_in_a_file_per_kind() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join(ON_TOP_FILE);
        assert_eq!(read_on_top(&path), None, "no file yet");
        let on_top = OnTop {
            watch: false,
            share: true,
            stage: false,
            camera: true,
        };
        write_on_top(&path, on_top).expect("write");
        assert_eq!(read_on_top(&path), Some(on_top));

        let popouts = MediaPopouts::with_on_top(read_on_top(&path));
        let state = popouts.lock().clone();
        assert!(state.share.on_top && state.camera.on_top);
        assert!(!state.watch.on_top && !state.stage.on_top);
        assert_eq!(state.share.target, None, "everything starts docked");

        std::fs::write(&path, "not json").expect("write");
        assert_eq!(read_on_top(&path), None, "an invalid file is ignored");
        assert_eq!(read_on_top(dir.path()), None, "a folder cannot be read");
        assert_eq!(
            MediaPopouts::with_on_top(None).lock().clone(),
            MediaPopoutState::default()
        );
    }

    #[test]
    fn a_window_that_opens_later_reads_the_current_state() {
        let app = tauri::test::mock_app();
        app.manage(MediaPopouts::default());
        let popouts = app.state::<MediaPopouts>();
        popouts
            .lock()
            .opened(MediaPopoutKind::Camera, SHARE, Some(true));
        let state = media_popout_state(app.state::<MediaPopouts>()).expect("state");
        assert_eq!(state.camera.target, Some(SHARE));
        assert!(state.camera.on_top);
        assert_eq!(state.watch, MediaPopoutSlot::default());
    }
}
