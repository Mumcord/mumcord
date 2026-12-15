//! Server-defined menu entries (spec 24): the server's entries for the person, channel and server
//! menus, and the click sent back. The server's identifiers never reach the UI; it only sees
//! Mumcord's key per entry and cleaned plain-text labels.

use mumcord_engine::{ContextActionView, ContextTarget, Engine, TriggerOutcome};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use super::types::{ApiResult, ChannelId, ServerId, SessionId, to_engine_server_id};

/// One entry of the server, in the server's order.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct ContextAction {
    /// Mumcord's number for the entry within the connection; pass it to
    /// `trigger_context_action`. A replaced entry gets a new key.
    pub key: u32,
    /// Untrusted plain text from the server (control and direction characters removed, at most
    /// 100 characters). Render as text, never as HTML, and never translate it.
    pub label: String,
    /// Belongs in the server menu.
    pub server: bool,
    /// Belongs in every channel menu of the server.
    pub channel: bool,
    /// Belongs in every person menu of the server.
    pub user: bool,
}

impl From<ContextActionView> for ContextAction {
    fn from(v: ContextActionView) -> Self {
        Self {
            key: v.key,
            label: v.label,
            server: v.server,
            channel: v.channel,
            user: v.user,
        }
    }
}

/// The server's entries changed (at most 4 times per second per server). An empty list after a
/// disconnect: the connection's entries are gone.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ContextActionsChanged {
    pub server_id: ServerId,
    pub actions: Vec<ContextAction>,
}

/// What a click is aimed at.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ContextActionTarget {
    Server,
    #[serde(rename_all = "camelCase")]
    Channel {
        channel_id: ChannelId,
    },
    Person {
        session: SessionId,
    },
}

/// What became of a click; the UI turns it into a toast.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum ContextActionResult {
    Sent,
    /// The entry, its place or the target no longer exists; nothing was sent.
    Gone,
    /// More than 5 clicks within 10 seconds on this server; nothing was sent.
    TooFast,
    NotConnected,
}

/// Sends a click on entry `key` of the server for `target`. Only the server's identifier for the
/// entry and the one target are sent.
#[tauri::command]
pub fn trigger_context_action(
    engine: State<'_, Engine>,
    server_id: ServerId,
    key: u32,
    target: ContextActionTarget,
) -> ApiResult<ContextActionResult> {
    Ok(engine
        .trigger_context_action(to_engine_server_id(server_id), key, target.into())?
        .into())
}

impl From<ContextActionTarget> for ContextTarget {
    fn from(target: ContextActionTarget) -> Self {
        match target {
            ContextActionTarget::Server => Self::Server,
            ContextActionTarget::Channel { channel_id } => Self::Channel(channel_id),
            ContextActionTarget::Person { session } => Self::Person(session),
        }
    }
}

impl From<TriggerOutcome> for ContextActionResult {
    fn from(outcome: TriggerOutcome) -> Self {
        match outcome {
            TriggerOutcome::Sent => Self::Sent,
            TriggerOutcome::Gone => Self::Gone,
            TriggerOutcome::TooFast => Self::TooFast,
            TriggerOutcome::NotConnected => Self::NotConnected,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestApp;

    #[test]
    fn targets_and_outcomes_map_one_to_one() {
        assert_eq!(
            ContextTarget::from(ContextActionTarget::Server),
            ContextTarget::Server
        );
        assert_eq!(
            ContextTarget::from(ContextActionTarget::Channel { channel_id: 3 }),
            ContextTarget::Channel(3)
        );
        assert_eq!(
            ContextTarget::from(ContextActionTarget::Person { session: 4 }),
            ContextTarget::Person(4)
        );
        for (engine, result) in [
            (TriggerOutcome::Sent, ContextActionResult::Sent),
            (TriggerOutcome::Gone, ContextActionResult::Gone),
            (TriggerOutcome::TooFast, ContextActionResult::TooFast),
            (
                TriggerOutcome::NotConnected,
                ContextActionResult::NotConnected,
            ),
        ] {
            assert_eq!(ContextActionResult::from(engine), result);
        }
        let action = ContextAction::from(ContextActionView {
            key: 2,
            label: "Poke".into(),
            server: false,
            channel: true,
            user: true,
        });
        assert_eq!(
            action,
            ContextAction {
                key: 2,
                label: "Poke".into(),
                server: false,
                channel: true,
                user: true,
            }
        );
    }

    #[test]
    fn an_action_on_an_unknown_server_is_not_sent() {
        let t = TestApp::new();
        let result = trigger_context_action(t.engine(), 9, 1, ContextActionTarget::Server);
        assert_ne!(result, Ok(ContextActionResult::Sent));
    }
}
