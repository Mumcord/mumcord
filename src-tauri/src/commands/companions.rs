//! Update notice for the companions Mumbot and Mumpeer (spec 18). Everything here is only ever
//! filled for servers the user administers (FR-18.4); for every other server the list is empty.

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;

use super::types::{ApiResult, ServerId, to_engine_server_id};
use crate::companion::CompanionUpdates;

/// A companion service of a server. The product names are not translated.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum CompanionKind {
    Mumbot,
    Mumpeer,
}

/// How the running version of a companion compares to the latest stable release.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum CompanionState {
    /// Equal to or newer than the latest stable release (FR-18.9).
    UpToDate,
    /// A higher stable release exists.
    Outdated,
    /// The companion is there but reports no readable version (FR-18.12).
    Unknown,
}

/// What an admin is told about one companion of a server.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct CompanionUpdate {
    pub companion: CompanionKind,
    pub state: CompanionState,
    /// The running version that was compared (the oldest of several Mumbots); `null` when
    /// unknown. Untrusted text from the server, validated as a version number.
    pub running: Option<String>,
    /// The latest stable version; `null` for a relay without a version, which needs none.
    pub latest: Option<String>,
    /// A stable release newer than the running one is marked as a security update (FR-18.20).
    pub security: bool,
    /// The release page of the latest version, built by Mumcord (FR-18.22); open it with
    /// `open_link`.
    pub release_url: Option<String>,
    /// `unknown` only: the row explains what to do. `false` for a relay whose Mumbot is already
    /// shown as outdated, where the row only says "Unknown" (FR-18.12).
    pub hint: bool,
    /// Whether the notice lists this companion: outdated and not dismissed for this latest
    /// version (FR-18.13, FR-18.14).
    pub notice: bool,
}

/// The companion state of a server changed. `companions` is empty when there is nothing to
/// tell: no admin rights, no companion, update checks off, or the latest version is not known.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct CompanionUpdatesChanged {
    pub server_id: ServerId,
    pub companions: Vec<CompanionUpdate>,
}

/// The companion state of a server as last evaluated; changes arrive as
/// `CompanionUpdatesChanged`. Reading it contacts nobody.
#[tauri::command]
#[specta::specta]
pub fn companion_updates(
    companions: State<'_, CompanionUpdates>,
    server_id: ServerId,
) -> Vec<CompanionUpdate> {
    companions.current(to_engine_server_id(server_id))
}

/// "Dismiss" on the notice: remembers the listed latest version of every outdated companion of
/// this server, so the notice only returns for a newer release (FR-18.14).
#[tauri::command]
#[specta::specta]
pub async fn companion_updates_dismiss(
    companions: State<'_, CompanionUpdates>,
    server_id: ServerId,
) -> ApiResult<()> {
    Ok(companions.dismiss(to_engine_server_id(server_id)).await?)
}
