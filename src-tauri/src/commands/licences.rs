//! The third-party licences window (issue #138): About opens it, and the main window shares its
//! look (theme, effects, language) with it, since that window has no access to the settings.
//! The licence list itself is a static file of the UI (third-party-notices.json).

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use super::types::{ApiError, ApiResult, ErrorCode};
use crate::aux_window::{FOLLOW_LOOK, LICENCES};

/// The look of the main window's root element, for a window of its own to copy.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct WindowLook {
    /// `data-*` attributes of the main window's root element (theme, visual effects, hints).
    pub attributes: BTreeMap<String, String>,
    /// CSS custom properties set on the main window's root element (theme colours).
    pub properties: BTreeMap<String, String>,
    pub language: String,
}

/// The main window's look changed; sent to the licences and "What's new" windows only.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct WindowLookChanged {
    pub look: WindowLook,
}

/// The look the main window shared last, for a window that opens later.
#[derive(Default)]
pub struct SharedLook(Mutex<Option<WindowLook>>);

impl SharedLook {
    fn set(&self, look: WindowLook) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(look);
    }
}

/// Opens the third-party licences window, or brings it to the front if it is already open.
#[tauri::command]
pub async fn licences_open(app: AppHandle) -> ApiResult<()> {
    // Async: creating a window from a synchronous command deadlocks on Windows.
    crate::aux_window::open(&app, &LICENCES).map_err(|e| {
        tracing::warn!(error = %e, "opening the licences window failed");
        ApiError::new(
            ErrorCode::Io,
            format!("opening the licences window failed: {e}"),
        )
    })
}

/// Closes the licences window (Ctrl+W in that window).
#[tauri::command]
pub fn licences_close(app: AppHandle) -> ApiResult<()> {
    crate::aux_window::close(&app, &LICENCES);
    Ok(())
}

/// Called by the main window whenever its theme or language change.
#[tauri::command]
pub fn window_look_share(
    app: AppHandle,
    shared: State<'_, SharedLook>,
    look: WindowLook,
) -> ApiResult<()> {
    shared.set(look.clone());
    for spec in FOLLOW_LOOK {
        if let Err(e) = (WindowLookChanged { look: look.clone() }).emit_to(&app, spec.label) {
            tracing::warn!(error = %e, window = spec.label, "updating a window's look failed");
        }
    }
    Ok(())
}

/// The look the main window shared last; `null` before it shared one.
#[tauri::command]
pub fn window_look(shared: State<'_, SharedLook>) -> ApiResult<Option<WindowLook>> {
    Ok(shared
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone())
}

// Opening, closing and updating the licences window need the real app; the tests cover the
// shared look the window reads when it opens.
#[cfg(test)]
mod tests {
    use super::*;
    use tauri::Manager;
    use tauri::test::mock_app;

    #[test]
    fn the_licences_window_reads_the_look_the_main_window_shared() {
        let app = mock_app();
        app.manage(SharedLook::default());
        let shared = || app.state::<SharedLook>();
        assert_eq!(window_look(shared()).expect("look"), None);
        let look = WindowLook {
            attributes: BTreeMap::from([("data-theme".into(), "light".into())]),
            properties: BTreeMap::from([("--accent".into(), "#5865f2".into())]),
            language: "en".into(),
        };
        shared().set(look.clone());
        assert_eq!(window_look(shared()).expect("look"), Some(look));
    }
}
