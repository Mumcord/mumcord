//! Remote control as the window sees it (spec 23): whether the command line and D-Bus are ready,
//! whether push-to-talk is held by a remote command, and the passive notices. The window never
//! talks to the control channel or the D-Bus service itself.

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};
use tauri_specta::Event;

use super::types::ApiResult;
use crate::remote_control::RemoteControl;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct RemoteControlState {
    /// "Command line: ready": the control channel is open. False while remote control is off
    /// or the channel could not be created.
    pub command_line_ready: bool,
    /// "D-Bus: ready": the D-Bus name is owned. `None` where there is no D-Bus (Windows, macOS),
    /// so the window leaves that part out.
    pub dbus_ready: Option<bool>,
    /// Push-to-talk is held by a remote command right now (the "Remote" marker, FR-23.37).
    pub talk_held: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum RemoteNoticeKind {
    /// "Microphone unmuted by a remote command".
    Unmuted,
    /// "Undeafened by a remote command".
    Undeafened,
    /// "Remote push-to-talk was stopped after {duration}".
    TalkLimit,
}

/// A passive notice about something a remote command did (FR-23.37, FR-23.29).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct RemoteControlNotice {
    pub kind: RemoteNoticeKind,
    /// The safety limit that ended the hold, in milliseconds (`talkLimit` only).
    pub limit_ms: Option<u32>,
}

#[tauri::command]
pub fn remote_control_state(app: AppHandle) -> ApiResult<RemoteControlState> {
    Ok(state_of(&app))
}

fn state_of<R: Runtime>(app: &AppHandle<R>) -> RemoteControlState {
    app.try_state::<std::sync::Arc<RemoteControl>>()
        .map_or_else(RemoteControlState::default, |remote| remote.ui_state())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_ready_before_remote_control_starts() {
        let app = tauri::test::mock_app();
        assert_eq!(
            state_of(app.handle()),
            RemoteControlState {
                command_line_ready: false,
                dbus_ready: None,
                talk_held: false,
            }
        );
    }
}
