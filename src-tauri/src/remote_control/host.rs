//! The app side of remote control: the engine, the main window and the UI events.

use mumcord_engine::store::ServerId;
use mumcord_engine::{ConnState, Engine, OwnMuteState};
use tauri::{AppHandle, Manager, Url};
use tauri_specta::Event;

use super::rules::VoiceChange;
use super::{Host, WindowAction};
use crate::commands::remote_control::{RemoteControlNotice, RemoteControlState};
use crate::window;

pub struct AppHost(pub AppHandle);

impl Host for AppHost {
    fn own_mute_state(&self) -> OwnMuteState {
        self.0.state::<Engine>().own_mute_state()
    }

    fn voice_server(&self) -> Option<ServerId> {
        self.0.state::<Engine>().voice_server()
    }

    fn connected(&self) -> bool {
        connected(&self.0.state::<Engine>())
    }

    fn talking(&self) -> bool {
        talking(&self.0.state::<Engine>())
    }

    fn change_voice(&self, change: VoiceChange) -> Result<(), String> {
        change_voice(&self.0.state::<Engine>(), change)
    }

    fn window(&self, action: WindowAction) {
        let app = &self.0;
        let shown = || {
            window::find_main_window(app).is_some_and(|w| {
                w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false)
            })
        };
        if hides(action, shown) {
            // Without a tray this only minimizes, so the window can never get lost (FR-23.25).
            window::minimize_to_tray(app);
        } else {
            window::show(app);
        }
    }

    fn open_link(&self, link: Url) {
        crate::deeplink::open_link(&self.0, link);
    }

    fn state_changed(&self, state: RemoteControlState) {
        if let Err(e) = state.emit(&self.0) {
            tracing::warn!(error = %e, "remote control: updating the window failed");
        }
    }

    fn notice(&self, notice: RemoteControlNotice) {
        if let Err(e) = notice.emit(&self.0) {
            tracing::warn!(error = %e, "remote control: showing a notice failed");
        }
    }
}

fn connected(engine: &Engine) -> bool {
    engine
        .connections()
        .iter()
        .any(|c| matches!(c, ConnState::Connected { .. }))
}

fn talking(engine: &Engine) -> bool {
    let own = engine.own_mute_state();
    // The same rule the engine uses for the own talking indicator: the send gate is open
    // and the user is not muted, on a server that carries voice.
    engine.voice_server().is_some()
        && !own.muted
        && !own.deafened
        && engine.dsp_controls().transmitting()
}

fn change_voice(engine: &Engine, change: VoiceChange) -> Result<(), String> {
    match change {
        VoiceChange::Mute(mute) => engine.set_self_mute_in_voice(mute),
        VoiceChange::Deaf(deaf) => engine.set_self_deaf_in_voice(deaf),
    }
    .map_err(|e| e.to_string())
}

/// Whether the window action hides the window; `shown` tells whether it is on screen now.
fn hides(action: WindowAction, shown: impl FnOnce() -> bool) -> bool {
    match action {
        WindowAction::Show => false,
        WindowAction::Hide => true,
        WindowAction::Toggle => shown(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_hides_only_a_window_on_screen() {
        assert!(!hides(WindowAction::Show, || true));
        assert!(hides(WindowAction::Hide, || false));
        assert!(hides(WindowAction::Toggle, || true));
        assert!(!hides(WindowAction::Toggle, || false));
    }

    #[test]
    fn voice_changes_without_a_connection_are_remembered() {
        let t = crate::test_support::TestApp::new();
        let engine = t.engine();
        assert!(!connected(&engine));
        assert!(!talking(&engine), "no server carries voice");

        change_voice(&engine, VoiceChange::Mute(true)).expect("mute");
        assert!(engine.own_mute_state().muted);
        change_voice(&engine, VoiceChange::Deaf(true)).expect("deafen");
        assert!(engine.own_mute_state().deafened);
        change_voice(&engine, VoiceChange::Deaf(false)).expect("undeafen");
        change_voice(&engine, VoiceChange::Mute(false)).expect("unmute");
        let own = engine.own_mute_state();
        assert!(!own.muted && !own.deafened);
    }
}
