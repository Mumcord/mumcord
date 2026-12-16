//! Where the caches live on this system (the categories of the "Clear cache" action). The
//! web engine's own directories differ per platform; its `localStorage` and `IndexedDB`
//! (the UI settings) are never listed here.

use std::path::{Path, PathBuf};

use mumcord_engine::cache::{CacheLocations, apply_pending_web_clear};
use tauri::{AppHandle, Runtime};

use crate::portable;

/// The directories Tauri derives from the app identifier, or the portable ones.
pub struct AppDirs {
    pub data: PathBuf,
    pub local_data: PathBuf,
    pub cache: PathBuf,
}

/// The cache locations while the app runs.
pub fn locations<R: Runtime>(app: &AppHandle<R>) -> Result<CacheLocations, tauri::Error> {
    Ok(locations_in(&AppDirs {
        data: portable::data_dir(app)?,
        local_data: portable::local_data_dir(app)?,
        cache: portable::cache_dir(app)?,
    }))
}

/// Deletes a web cache that the last "Clear cache" scheduled. Called before Tauri starts, so
/// no web view has the files open.
pub fn apply_pending(identifier: &str) {
    if let Some(dirs) = before_start(identifier) {
        apply_pending_web_clear(&locations_in(&dirs));
    }
}

/// The app's directories before Tauri starts (portable or Tauri's usual ones), or `None` if
/// the system does not say where they are.
pub fn before_start(identifier: &str) -> Option<AppDirs> {
    match portable::dirs() {
        Some(p) => Some(AppDirs {
            data: p.data.clone(),
            local_data: p.local_data.clone(),
            cache: p.cache.clone(),
        }),
        None => startup_dirs(identifier),
    }
}

fn locations_in(dirs: &AppDirs) -> CacheLocations {
    // Windows keeps the app cache dir and the web view data in one directory, which also
    // holds `localStorage`: it is no "temp files" category there.
    let temp =
        (dirs.cache != dirs.data && dirs.cache != dirs.local_data).then(|| dirs.cache.clone());
    CacheLocations {
        previews: dirs.data.join("link-previews"),
        web: web_dirs(dirs),
        temp,
        web_marker: dirs.data.join("clear-web-cache.pending"),
    }
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn web_dirs(dirs: &AppDirs) -> Vec<PathBuf> {
    vec![
        dirs.local_data.join("WebKitCache"),
        dirs.local_data.join("CacheStorage"),
    ]
}

#[cfg(target_os = "windows")]
fn web_dirs(dirs: &AppDirs) -> Vec<PathBuf> {
    let profile = dirs.local_data.join("EBWebView");
    vec![
        profile.join("Default").join("Cache"),
        profile.join("Default").join("Code Cache"),
        profile.join("Default").join("GPUCache"),
    ]
}

#[cfg(target_os = "macos")]
fn web_dirs(dirs: &AppDirs) -> Vec<PathBuf> {
    vec![dirs.cache.join("WebKit"), dirs.cache.join("fsCachedData")]
}

/// The directories before the app exists, from the same rules Tauri uses.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn startup_dirs(identifier: &str) -> Option<AppDirs> {
    let base = |var: &str, fallback: &str| -> Option<PathBuf> {
        match std::env::var_os(var).map(PathBuf::from) {
            Some(dir) if dir.is_absolute() => Some(dir),
            _ => Some(Path::new(&std::env::var_os("HOME")?).join(fallback)),
        }
    };
    let data = base("XDG_DATA_HOME", ".local/share")?.join(identifier);
    Some(AppDirs {
        local_data: data.clone(),
        data,
        cache: base("XDG_CACHE_HOME", ".cache")?.join(identifier),
    })
}

#[cfg(target_os = "windows")]
fn startup_dirs(identifier: &str) -> Option<AppDirs> {
    let local = Path::new(&std::env::var_os("LOCALAPPDATA")?).join(identifier);
    Some(AppDirs {
        data: Path::new(&std::env::var_os("APPDATA")?).join(identifier),
        local_data: local.clone(),
        cache: local,
    })
}

#[cfg(target_os = "macos")]
fn startup_dirs(identifier: &str) -> Option<AppDirs> {
    let library = Path::new(&std::env::var_os("HOME")?).join("Library");
    let data = library.join("Application Support").join(identifier);
    Some(AppDirs {
        local_data: data.clone(),
        data,
        cache: library.join("Caches").join(identifier),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs(data: &str, local: &str, cache: &str) -> AppDirs {
        AppDirs {
            data: data.into(),
            local_data: local.into(),
            cache: cache.into(),
        }
    }

    #[test]
    fn separate_cache_dir_is_the_temp_category() {
        let l = locations_in(&dirs("/d", "/d", "/c"));
        assert_eq!(l.temp, Some(PathBuf::from("/c")));
        assert_eq!(l.previews, PathBuf::from("/d/link-previews"));
    }

    #[test]
    fn cache_dir_shared_with_web_view_data_is_no_temp_category() {
        assert_eq!(
            locations_in(&dirs("/roaming", "/local", "/local")).temp,
            None
        );
    }

    /// The directories found before Tauri starts must be the ones Tauri uses later, or a
    /// scheduled web cache clear would miss the files.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    #[test]
    fn the_directories_before_the_start_match_tauris() {
        let app = tauri::test::mock_app();
        let identifier = app.config().identifier.clone();
        let Some(before) = before_start(&identifier) else {
            // No HOME: Tauri cannot name the folders either.
            assert!(locations(app.handle()).is_err());
            return;
        };
        let while_running = locations(app.handle()).expect("Tauri's folders");
        let expected = locations_in(&before);
        assert_eq!(while_running.previews, expected.previews);
        assert_eq!(while_running.web, expected.web);
        assert_eq!(while_running.temp, expected.temp);
        assert_eq!(while_running.web_marker, expected.web_marker);
    }
}
