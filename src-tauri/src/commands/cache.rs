//! Settings > Privacy: the size of the caches and the "Clear cache" action.

use mumcord_engine::Engine;
use mumcord_engine::cache::{self, CacheKind, CacheLocations};
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, State};

use super::types::{ApiError, ApiResult, ErrorCode};
use crate::cache_dirs;

/// Space used per category in KiB (capped at about 4 TB).
#[derive(Debug, Clone, Copy, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CacheSizes {
    pub previews_kib: u32,
    pub web_kib: u32,
    pub temp_kib: u32,
}

/// Result of "Clear cache".
#[derive(Debug, Clone, Copy, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CacheCleared {
    /// Space freed, including the web cache that the next start deletes.
    pub freed_kib: u32,
    pub web_pending: bool,
}

fn kib(bytes: u64) -> u32 {
    u32::try_from(bytes.div_ceil(1024)).unwrap_or(u32::MAX)
}

fn internal(message: impl ToString) -> ApiError {
    ApiError::new(ErrorCode::Internal, message.to_string())
}

/// Measures the caches off the UI thread.
#[tauri::command]
pub async fn cache_sizes(app: AppHandle) -> ApiResult<CacheSizes> {
    sizes_at(cache_dirs::locations(&app).map_err(internal)?).await
}

async fn sizes_at(locations: CacheLocations) -> ApiResult<CacheSizes> {
    let sizes = tauri::async_runtime::spawn_blocking(move || cache::sizes(&locations))
        .await
        .map_err(internal)?;
    Ok(CacheSizes {
        previews_kib: kib(sizes.previews),
        web_kib: kib(sizes.web),
        temp_kib: kib(sizes.temp),
    })
}

/// Deletes the selected caches, and only caches (never history, settings, servers,
/// certificates, friends or notes).
#[tauri::command]
pub async fn cache_clear(
    app: AppHandle,
    engine: State<'_, Engine>,
    kinds: Vec<CacheKind>,
) -> ApiResult<CacheCleared> {
    clear_at(
        &engine,
        cache_dirs::locations(&app).map_err(internal)?,
        kinds,
    )
    .await
}

async fn clear_at(
    engine: &Engine,
    locations: CacheLocations,
    kinds: Vec<CacheKind>,
) -> ApiResult<CacheCleared> {
    let mut freed = 0;
    if kinds.contains(&CacheKind::Previews) {
        // Also empties the in-memory cache, which would otherwise serve deleted entries.
        freed += engine.preview_cache_clear().await?;
    }
    let cleared =
        tauri::async_runtime::spawn_blocking(move || cache::clear_files(&locations, &kinds))
            .await
            .map_err(internal)?;
    Ok(CacheCleared {
        freed_kib: kib(freed + cleared.freed),
        web_pending: cleared.web_pending,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestApp;
    use std::path::Path;

    fn file(path: &Path, bytes: usize) {
        std::fs::create_dir_all(path.parent().expect("test setup")).expect("test setup");
        std::fs::write(path, vec![0u8; bytes]).expect("test setup");
    }

    #[test]
    fn sizes_are_rounded_up_to_whole_kib() {
        assert_eq!(kib(0), 0);
        assert_eq!(kib(1), 1);
        assert_eq!(kib(2048), 2);
        assert_eq!(kib(u64::MAX), u32::MAX);
    }

    #[test]
    fn temporary_files_are_measured_and_cleared() {
        let t = TestApp::new();
        let root = tempfile::tempdir().expect("test setup");
        let locations = CacheLocations {
            previews: root.path().join("previews"),
            web: vec![root.path().join("cache/web")],
            temp: Some(root.path().join("cache")),
            web_marker: root.path().join("clear-web-cache"),
        };
        file(&root.path().join("cache/tmp/a.bin"), 3000);
        file(&root.path().join("cache/web/b.bin"), 1024);

        let sizes = t.block_on(sizes_at(locations.clone())).expect("sizes");
        assert_eq!((sizes.previews_kib, sizes.web_kib), (0, 1));
        assert!(sizes.temp_kib >= 3);

        let cleared = t
            .block_on(clear_at(
                &t.engine(),
                locations.clone(),
                vec![CacheKind::Temp],
            ))
            .expect("clear");
        assert!(cleared.freed_kib >= 3);
        assert!(!cleared.web_pending);
        assert!(!root.path().join("cache/tmp/a.bin").exists());
        assert!(
            root.path().join("cache/web/b.bin").exists(),
            "the web cache stays"
        );

        let cleared = t
            .block_on(clear_at(
                &t.engine(),
                locations,
                vec![CacheKind::Previews, CacheKind::WebEngine],
            ))
            .expect("clear");
        assert!(cleared.web_pending);
        assert!(root.path().join("clear-web-cache").exists());
    }
}
