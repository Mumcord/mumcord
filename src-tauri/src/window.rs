//! Main window behaviour: what closing the window does (FR-1.38) and clean shutdown.

use std::sync::Mutex;
use std::time::Duration;

use mumcord_engine::{ConnState, Engine, store::CloseBehaviour};
use tauri::{AppHandle, Manager, Runtime, Window, WindowEvent};
use tauri_specta::Event;

use crate::commands::app::CloseRequested;

/// Label of the main window (tauri.conf.json).
pub const MAIN: &str = "main";

/// Least time between a quit request and the exit, so the reply to the command that asked for it
/// still reaches the window, even when the connections close at once.
const QUIT_GRACE: Duration = Duration::from_millis(300);

/// What a close request of the main window leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseAction {
    Quit,
    MinimizeToTray,
    Ask,
}

/// Closing quits right away unless at least one server session is active (or being set up),
/// in which case the stored close behaviour decides.
pub fn decide_close(connected_servers: usize, behaviour: CloseBehaviour) -> CloseAction {
    if connected_servers == 0 {
        return CloseAction::Quit;
    }
    match behaviour {
        CloseBehaviour::Ask => CloseAction::Ask,
        CloseBehaviour::MinimizeToTray => CloseAction::MinimizeToTray,
        CloseBehaviour::Quit => CloseAction::Quit,
    }
}

/// Number of servers that are connected or being (re)connected.
fn connected_servers(engine: &Engine) -> usize {
    engine
        .connections()
        .iter()
        .filter(|c| !matches!(c, ConnState::Disconnected { .. }))
        .count()
}

/// What closing the main window does now, and the number of active servers it depends on.
fn close_action(engine: &Engine) -> (CloseAction, usize) {
    let behaviour = engine.settings().map_or_else(
        |e| {
            tracing::warn!(error = %e, "reading the close behaviour failed; asking");
            CloseBehaviour::Ask
        },
        |s| s.close_behaviour,
    );
    let connected = connected_servers(engine);
    (decide_close(connected, behaviour), connected)
}

/// Window event hook registered on the Tauri builder.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != MAIN {
        return;
    }
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    // Closing never destroys the window directly; quitting goes through `quit` so the
    // connection ends cleanly.
    api.prevent_close();
    let app = window.app_handle();
    let (action, connected) = close_action(&app.state::<Engine>());
    match action {
        CloseAction::Quit => quit(app),
        CloseAction::MinimizeToTray => minimize_to_tray(app),
        CloseAction::Ask => {
            if let Err(e) = (CloseRequested {
                connected_servers: u32::try_from(connected).unwrap_or(u32::MAX),
            })
            .emit(app)
            {
                tracing::warn!(error = %e, "asking the UI about closing failed; minimizing");
                minimize_to_tray(app);
            }
        }
    }
}

/// The main window itself. On macOS not `get_webview_window`: that finds nothing while a plugin
/// frame's child web view sits in the window, and the window could not be shown or hidden then.
/// Elsewhere plugin frames are no child web views, and the direct window lookup is not compiled
/// in (Tauri's `unstable` feature is macOS only).
pub fn find_main_window<R: Runtime>(app: &AppHandle<R>) -> Option<Window<R>> {
    #[cfg(target_os = "macos")]
    return app.get_window(MAIN);
    #[cfg(not(target_os = "macos"))]
    return app
        .get_webview_window(MAIN)
        .map(|window| window.as_ref().window());
}

fn main_window<R: Runtime>(app: &AppHandle<R>) -> Option<Window<R>> {
    let window = find_main_window(app);
    if window.is_none() {
        tracing::warn!("main window not found");
    }
    window
}

/// Brings the main window back from the tray, the taskbar or behind other windows.
pub fn show(app: &AppHandle) {
    let Some(window) = main_window(app) else {
        return;
    };
    let result = window
        .show()
        .and_then(|()| window.unminimize())
        .and_then(|()| window.set_focus());
    if let Err(e) = result {
        tracing::warn!(error = %e, "showing the main window failed");
    }
}

/// Longest wait for the page to paint its start screen before the window is shown anyway, so a
/// slow or broken page can never keep the window hidden.
const PAINT_FALLBACK: Duration = Duration::from_secs(1);

/// Coordinates the first reveal of the main window: it waits until the page holds its start
/// screen (so the first frame shown is that screen, not an empty white window) and the start
/// decided the window should be shown (not a start at login into the tray). Either can happen
/// first; the window is shown once.
#[derive(Default)]
pub struct StartReveal(Mutex<RevealState>);

#[derive(Default)]
struct RevealState {
    painted: bool,
    wanted: bool,
    shown: bool,
}

impl StartReveal {
    fn lock(&self) -> std::sync::MutexGuard<'_, RevealState> {
        // The state is three flags; a panic elsewhere can't leave them inconsistent.
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The page painted its first frame. True when the window should be shown now.
    pub fn painted(&self) -> bool {
        let mut state = self.lock();
        state.painted = true;
        let ready = state.wanted;
        Self::reveal_if(&mut state, ready)
    }

    /// The start wants the window visible. True when the page has already painted.
    fn wanted(&self) -> bool {
        let mut state = self.lock();
        state.wanted = true;
        let ready = state.painted;
        Self::reveal_if(&mut state, ready)
    }

    /// The paint wait timed out. True when the window is still waiting to be shown.
    fn timed_out(&self) -> bool {
        let mut state = self.lock();
        let ready = state.wanted;
        Self::reveal_if(&mut state, ready)
    }

    fn reveal_if(state: &mut RevealState, ready: bool) -> bool {
        if !ready || state.shown {
            return false;
        }
        state.shown = true;
        true
    }
}

/// The page holds its start screen, ready for the first frame (see `ui/index.html`); shows the
/// window if the start wants it visible.
pub fn on_start_painted(app: &AppHandle) {
    if app.state::<StartReveal>().painted() {
        show(app);
    }
}

/// The window starts invisible (tauri.conf.json) so a start at login can stay in the tray
/// without flashing up first, and so it first appears with the painted start screen. Without a
/// visible tray it goes to the taskbar instead, so it can never get lost.
pub fn reveal_at_start(app: &AppHandle, start_hidden: bool) {
    if !start_hidden {
        if app.state::<StartReveal>().wanted() {
            show(app);
            return;
        }
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(PAINT_FALLBACK).await;
            if app.state::<StartReveal>().timed_out() {
                tracing::warn!("the start screen did not paint in time; showing the window");
                show(&app);
            }
        });
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if crate::tray::is_visible(&app).await {
            tracing::info!("started hidden; staying in the tray");
            return;
        }
        let Some(window) = main_window(&app) else {
            return;
        };
        tracing::warn!("no system tray available; starting minimized to the taskbar instead");
        if let Err(e) = window.show().and_then(|()| window.minimize()) {
            tracing::warn!(error = %e, "minimizing the main window failed");
        }
    });
}

/// Hides the window while staying connected. Without a tray to bring it back, the window is
/// only minimized to the taskbar so it can never get lost.
pub fn minimize_to_tray(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Some(window) = main_window(&app) else {
            return;
        };
        let result = if crate::tray::is_visible(&app).await {
            // The pop-outs only show what the main window runs; they go with it.
            crate::commands::media_popout::close_all(&app);
            window.hide()
        } else {
            tracing::warn!("no system tray available; minimizing to the taskbar instead");
            window.minimize()
        };
        if let Err(e) = result {
            tracing::warn!(error = %e, "minimizing the main window failed");
        }
    });
}

/// Disconnects cleanly and exits the app.
pub fn quit(app: &AppHandle) {
    after_disconnect(app, |app| app.exit(0));
}

/// Disconnects cleanly and restarts the app. `request_restart` exits through the event loop,
/// so the single-instance lock is released before the new process starts.
pub fn restart(app: &AppHandle) {
    after_disconnect(app, AppHandle::request_restart);
}

/// Saves the windows, stops the plugins, disconnects cleanly (keeping what the next start
/// rejoins), then runs `then`.
pub fn after_disconnect(app: &AppHandle, then: impl FnOnce(&AppHandle) + Send + 'static) {
    crate::aux_window::save_before_exit(app);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // Before the disconnect, so a plugin can still send from its `stop` (#704).
        crate::plugins::stop_all(&app).await;
        if connected_servers(&app.state::<Engine>()) > 0 {
            // Keeps the voice channel so the next start can offer to rejoin it (QA.9). Waits
            // (bounded) until the connections have sent what is still queued and their TLS
            // close, and for the quit sound (#325). A second quit request finds no connection
            // left and skips this wait, so it never blocks a forced quit.
            let closed = app.state::<Engine>().shutdown();
            tokio::join!(closed, tokio::time::sleep(QUIT_GRACE));
        } else {
            // The engine's shutdown ends the helper processes of Mumble plugins; without a
            // connection it is skipped, and they must still not outlive Mumcord.
            crate::commands::mumble_plugins::stop(&app).await;
        }
        then(&app);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Issue #705: on macOS a plugin frame is a child web view in the main window. The window
    /// must still be found then, or the tray can neither show nor hide it.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_main_window_is_found_while_a_plugin_frame_is_open() {
        use tauri::{
            LogicalPosition, LogicalSize, WebviewBuilder, WebviewUrl, WebviewWindowBuilder,
        };

        let app = tauri::test::mock_app();
        let handle = app.handle();
        WebviewWindowBuilder::new(handle, MAIN, WebviewUrl::default())
            .build()
            .expect("main window");
        assert!(main_window(handle).is_some());

        handle
            .get_window(MAIN)
            .expect("main window")
            .add_child(
                WebviewBuilder::new("plugin-frame-0123456789abcdef", WebviewUrl::default()),
                LogicalPosition::new(0, 0),
                LogicalSize::new(100, 100),
            )
            .expect("frame web view");
        assert!(
            handle.get_webview_window(MAIN).is_none(),
            "the lookup this replaced"
        );
        let main = main_window(handle).expect("found with a frame open");
        assert_eq!(main.label(), MAIN);
    }

    #[test]
    fn the_window_waits_for_the_first_paint() {
        let reveal = StartReveal::default();
        assert!(!reveal.wanted());
        assert!(reveal.painted());
        assert!(
            !reveal.timed_out(),
            "the fallback must not show it a second time"
        );
    }

    #[test]
    fn a_paint_before_the_start_decision_shows_the_window_on_the_decision() {
        let reveal = StartReveal::default();
        assert!(!reveal.painted());
        assert!(reveal.wanted());
        assert!(!reveal.painted());
    }

    #[test]
    fn the_fallback_shows_the_window_when_the_page_never_paints() {
        let reveal = StartReveal::default();
        assert!(!reveal.wanted());
        assert!(reveal.timed_out());
        assert!(!reveal.painted(), "a late paint must not show it again");
    }

    #[test]
    fn a_start_into_the_tray_ignores_the_paint() {
        let reveal = StartReveal::default();
        assert!(!reveal.painted());
        assert!(!reveal.timed_out());
    }

    #[test]
    fn closing_without_a_session_quits_whatever_the_setting() {
        let t = crate::test_support::TestApp::new();
        let mut settings = t.engine().settings().expect("settings");
        settings.close_behaviour = CloseBehaviour::MinimizeToTray;
        t.block_on(t.engine().update_settings(settings))
            .expect("saved");
        assert_eq!(close_action(&t.engine()), (CloseAction::Quit, 0));
    }

    #[test]
    fn closing_without_a_connection_always_quits() {
        for behaviour in [
            CloseBehaviour::Ask,
            CloseBehaviour::MinimizeToTray,
            CloseBehaviour::Quit,
        ] {
            assert_eq!(decide_close(0, behaviour), CloseAction::Quit);
        }
    }

    #[test]
    fn closing_while_connected_follows_the_setting() {
        for count in [1, 3] {
            assert_eq!(decide_close(count, CloseBehaviour::Ask), CloseAction::Ask);
            assert_eq!(
                decide_close(count, CloseBehaviour::MinimizeToTray),
                CloseAction::MinimizeToTray
            );
            assert_eq!(decide_close(count, CloseBehaviour::Quit), CloseAction::Quit);
        }
    }
}
