//! "Help improve Mumcord" (issue #908). The two switches live in the settings record; this is
//! the preview of what would be sent.

use mumcord_engine::Engine;
use mumcord_engine::telemetry::TelemetryPreview;
use tauri::State;

use super::types::{ApiError, ApiResult, ErrorCode};

/// The install and usage reports as they would be sent now, built by the code that sends them.
#[tauri::command]
pub async fn telemetry_preview(engine: State<'_, Engine>) -> ApiResult<TelemetryPreview> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.telemetry_preview())
        .await
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_is_what_the_sender_would_build() {
        let t = crate::test_support::TestApp::new();
        let preview = t.block_on(telemetry_preview(t.engine())).expect("preview");
        assert_eq!(preview, t.engine().telemetry_preview());
    }
}
