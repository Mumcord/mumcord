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
        self.0
            .state::<Engine>()
            .connections()
            .iter()
            .any(|c| matches!(c, ConnState::Connected { .. }))
    }

    fn talking(&self) -> bool {
        let engine = self.0.state::<Engine>();
        let own = engine.own_mute_state();
        // The same rule the engine uses for the own talking indicator: the send gate is open
        // and the user is not muted, on a server that carries voice.
        engine.voice_server().is_some()
            && !own.muted
            && !own.deafened
            && engine.dsp_controls().transmitting()
    }

    fn change_voice(&self, change: VoiceChange) -> Result<(), String> {
        let engine = self.0.state::<Engine>();
        match change {
            VoiceChange::Mute(mute) => engine.set_self_mute_in_voice(mute),
            VoiceChange::Deaf(deaf) => engine.set_self_deaf_in_voice(deaf),
        }
        .map_err(|e| e.to_string())
    }

    fn window(&self, action: WindowAction) {
        let app = &self.0;
        let hide = match action {
            WindowAction::Show => false,
            WindowAction::Hide => true,
            WindowAction::Toggle => window::find_main_window(app).is_some_and(|w| {
                w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false)
            }),
        };
        if hide {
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
