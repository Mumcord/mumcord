//! Camera settings support (spec 08): the background image library with thumbnails for the
//! preview dialog and Settings → Camera (FR-8.11, FR-8.14, FR-8.15), and camera hot-plug
//! updates for their device pickers (FR-8.27). The camera settings themselves are fields of the
//! settings record (`settings_get` / `settings_update`).

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use image::ImageFormat;
use image::codecs::jpeg::JpegEncoder;
use mumcord_engine::Engine;
use mumcord_engine::store;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Runtime, State};
use tauri_specta::Event;

use super::camera::{CameraBackground, CameraDevice, CameraEffectQuality};
use super::types::{ApiError, ApiResult, ErrorCode};

/// Thumbnails fit into this box (the library tiles are about 120 × 68 CSS px; 2× for HiDPI).
const THUMB_WIDTH: u32 = 320;
const THUMB_HEIGHT: u32 = 180;
const THUMB_JPEG_QUALITY: u8 = 80;
/// Rescan interval when the OS gives no hot-plug notification: within the 2 s of FR-8.27.
const DEVICE_POLL: Duration = Duration::from_secs(1);

impl From<store::CameraBackground> for CameraBackground {
    fn from(b: store::CameraBackground) -> Self {
        match b {
            store::CameraBackground::None => Self::None,
            store::CameraBackground::Blur => Self::Blur,
            store::CameraBackground::Builtin(id) => Self::Builtin { id },
            store::CameraBackground::Own(id) => Self::Own { id },
        }
    }
}

impl From<store::CameraEffectQuality> for CameraEffectQuality {
    fn from(q: store::CameraEffectQuality) -> Self {
        match q {
            store::CameraEffectQuality::Auto => Self::Auto,
            store::CameraEffectQuality::Best => Self::Best,
            store::CameraEffectQuality::Light => Self::Light,
        }
    }
}

/// One background image of the library. The id goes into
/// `CameraBackground { kind: "builtin" | "own", id }`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct CameraBackgroundImage {
    pub id: String,
    /// `data:image/jpeg;base64,…`, at most 320 × 180 px; `None` when the file can't be read.
    pub thumbnail: Option<String>,
}

/// The library: the six built-in images (sorted by id; the UI names them) and the user's own
/// images, oldest first ("Yours").
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct CameraBackgroundLibrary {
    pub builtin: Vec<CameraBackgroundImage>,
    pub own: Vec<CameraBackgroundImage>,
}

/// The cameras changed (plugged in, removed, renamed or a new default); sent only while a
/// device watch runs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct CameraDevicesChanged {
    pub devices: Vec<CameraDevice>,
}

/// Thumbnails of the built-in images, made once per app run: decoding all of them took about a
/// second in release builds (several in debug builds), and the picker showed empty tiles that long
/// on every open. The shipped files never change while the app runs; own images are few and
/// can be replaced, so they are not cached.
static BUILTIN_THUMBNAILS: LazyLock<ThumbnailCache> = LazyLock::new(ThumbnailCache::default);

#[derive(Default)]
struct ThumbnailCache(Mutex<HashMap<PathBuf, String>>);

impl ThumbnailCache {
    /// The cached thumbnail of `path`, else the one `make` returns. A failure is not cached, so a
    /// later open tries again.
    fn get_or_make(
        &self,
        path: &Path,
        make: impl FnOnce(&Path) -> Option<String>,
    ) -> Option<String> {
        if let Some(hit) = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(path)
        {
            return Some(hit.clone());
        }
        // Decoded without the lock, so parallel opens don't wait on each other's decoding.
        let made = make(path)?;
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path.to_path_buf(), made.clone());
        Some(made)
    }
}

fn thumbnail(path: &Path) -> Option<String> {
    let picture = image::open(path)
        .inspect_err(|e| tracing::warn!(error = %e, "a camera background thumbnail failed"))
        .ok()?;
    let small = picture.thumbnail(THUMB_WIDTH, THUMB_HEIGHT).to_rgb8();
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(Cursor::new(&mut jpeg), THUMB_JPEG_QUALITY)
        .encode_image(&small)
        .inspect_err(|e| tracing::warn!(error = %e, "encoding a background thumbnail failed"))
        .ok()?;
    Some(format!(
        "data:{};base64,{}",
        ImageFormat::Jpeg.to_mime_type(),
        base64::engine::general_purpose::STANDARD.encode(jpeg)
    ))
}

fn library_image(id: String, path: &Path) -> CameraBackgroundImage {
    CameraBackgroundImage {
        id,
        thumbnail: thumbnail(path),
    }
}

/// The background library with thumbnails.
#[tauri::command]
pub async fn camera_backgrounds(engine: State<'_, Engine>) -> ApiResult<CameraBackgroundLibrary> {
    let engine = engine.inner().clone();
    blocking(move || {
        let builtin = engine
            .camera_builtin_backgrounds()
            .into_iter()
            .map(|b| CameraBackgroundImage {
                thumbnail: BUILTIN_THUMBNAILS.get_or_make(&b.path, thumbnail),
                id: b.id,
            })
            .collect();
        let own = engine
            .camera_own_backgrounds()?
            .into_iter()
            .map(|b| library_image(b.id, &b.path))
            .collect();
        Ok(CameraBackgroundLibrary { builtin, own })
    })
    .await
}

/// Adds an own image from the file the user picked (PNG, JPEG or WebP up to 10 MB). Only a
/// scaled, re-encoded copy without metadata is kept; `path` is not stored (FR-8.14). Error
/// `invalidInput` → "This image can't be used. Use a PNG, JPEG or WebP file up to 10 MB."
#[tauri::command]
pub async fn camera_own_background_add(
    engine: State<'_, Engine>,
    path: String,
) -> ApiResult<CameraBackgroundImage> {
    let engine = engine.inner().clone();
    blocking(move || {
        let added = engine.camera_own_background_add(&PathBuf::from(path))?;
        Ok(library_image(added.id, &added.path))
    })
    .await
}

/// Deletes an own image. When it was the default background, the stored default becomes Blur
/// (FR-8.15); the UI reloads the settings afterwards. Error `notFound` for an unknown id.
#[tauri::command]
pub fn camera_own_background_remove(engine: State<'_, Engine>, id: String) -> ApiResult<()> {
    Ok(engine.camera_own_background_remove(&id)?)
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> ApiResult<T> + Send + 'static,
) -> ApiResult<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
}

/// Signals for the device watch thread.
enum WatchSignal {
    /// The OS reported a change.
    Changed,
    Stop,
}

/// The device watch shared by the preview dialog and Settings → Camera: it runs while at least
/// one of them is open, so no camera is enumerated when nobody looks at a picker.
#[derive(Default)]
pub struct CameraDeviceWatch {
    state: Mutex<WatchState>,
}

#[derive(Default)]
struct WatchState {
    users: u32,
    thread: Option<Sender<WatchSignal>>,
}

impl CameraDeviceWatch {
    fn start<R: Runtime>(&self, app: AppHandle<R>, engine: Engine) {
        self.join(move |notify, received| {
            std::thread::Builder::new()
                .name("camera-devices".into())
                .spawn(move || watch_devices(&app, &engine, notify, &received))
                .map(drop)
        });
    }

    /// Counts one more user and starts the watch thread through `spawn` when none runs.
    fn join(
        &self,
        spawn: impl FnOnce(Sender<WatchSignal>, mpsc::Receiver<WatchSignal>) -> std::io::Result<()>,
    ) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.users += 1;
        if state.thread.is_none() {
            let (signals, received) = mpsc::channel();
            match spawn(signals.clone(), received) {
                Ok(()) => state.thread = Some(signals),
                Err(e) => tracing::warn!(error = %e, "the camera device watch did not start"),
            }
        }
    }

    fn stop(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.users = state.users.saturating_sub(1);
        if state.users == 0
            && let Some(thread) = state.thread.take()
        {
            // The thread may already have ended (no camera API); nothing is left to stop then.
            let _ = thread.send(WatchSignal::Stop);
        }
    }
}

fn device_list(engine: &Engine) -> Option<Vec<CameraDevice>> {
    let devices = engine
        .camera_devices()
        .inspect_err(|_| tracing::debug!("listing cameras for the device watch failed"))
        .ok()?;
    Some(devices.into_iter().map(Into::into).collect())
}

/// Uses the OS hot-plug notification where the camera API has one (Windows, macOS, Linux
/// PipeWire portal once connected) and otherwise rescans every second (Linux V4L2).
fn watch_devices<R: Runtime>(
    app: &AppHandle<R>,
    engine: &Engine,
    notify: Sender<WatchSignal>,
    signals: &mpsc::Receiver<WatchSignal>,
) {
    let callback = Arc::new(move || {
        let _ = notify.send(WatchSignal::Changed);
    });
    let os_watch = match engine.camera_watch_devices(callback) {
        Ok(watch) => watch,
        Err(_) => {
            tracing::debug!("no camera API; the device watch ends");
            return;
        }
    };
    watch_loop(
        signals,
        os_watch.is_none(),
        || device_list(engine),
        |devices| {
            if let Err(e) = (CameraDevicesChanged { devices }).emit(app) {
                tracing::warn!(error = %e, "sending cameraDevicesChanged failed");
            }
        },
    );
    drop(os_watch);
}

/// Lists the cameras after every OS notification (and every [`DEVICE_POLL`] when `polling`)
/// and passes a list to `changed` only when it differs from the last one; a failed listing
/// keeps the last one, so a passing error does not empty the picker.
fn watch_loop(
    signals: &mpsc::Receiver<WatchSignal>,
    polling: bool,
    list: impl Fn() -> Option<Vec<CameraDevice>>,
    mut changed: impl FnMut(Vec<CameraDevice>),
) {
    let mut known = list();
    loop {
        match signals.recv_timeout(DEVICE_POLL) {
            Ok(WatchSignal::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) if !polling => continue,
            Ok(WatchSignal::Changed) | Err(RecvTimeoutError::Timeout) => {}
        }
        let now = list();
        if let Some(devices) = &now
            && now != known
        {
            changed(devices.clone());
            known = now;
        }
    }
}

/// Starts sending `cameraDevicesChanged` while the preview dialog or Settings → Camera is open.
/// Every call needs a matching [`camera_devices_watch_stop`].
#[tauri::command]
pub fn camera_devices_watch_start(
    app: AppHandle,
    engine: State<'_, Engine>,
    watch: State<'_, CameraDeviceWatch>,
) {
    watch.start(app, engine.inner().clone());
}

/// Ends one [`camera_devices_watch_start`]; the watch stops when no caller is left.
#[tauri::command]
pub fn camera_devices_watch_stop(watch: State<'_, CameraDeviceWatch>) {
    watch.stop();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestApp;

    #[test]
    fn stored_backgrounds_convert_to_the_ui_shape_and_back() {
        for stored in [
            store::CameraBackground::None,
            store::CameraBackground::Blur,
            store::CameraBackground::Builtin("beach".into()),
            store::CameraBackground::Own("abc".into()),
        ] {
            let ui: CameraBackground = stored.clone().into();
            assert_eq!(store::CameraBackground::from(ui), stored);
        }
    }

    #[test]
    fn thumbnails_are_small_jpeg_data_urls() {
        let dir = tempfile::tempdir().expect("test setup");
        let path = dir.path().join("wide.png");
        image::RgbImage::new(1280, 720)
            .save(&path)
            .expect("test setup");
        let url = thumbnail(&path).expect("test setup");
        let data = url
            .strip_prefix("data:image/jpeg;base64,")
            .expect("test setup");
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .expect("test setup");
        let small = image::load_from_memory(&bytes).expect("test setup");
        assert_eq!((small.width(), small.height()), (320, 180));
    }

    #[test]
    fn every_built_in_background_has_a_thumbnail() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets/backgrounds");
        let mut count = 0;
        for entry in std::fs::read_dir(&dir).expect("test setup") {
            let path = entry.expect("test setup").path();
            assert!(
                thumbnail(&path).is_some(),
                "no thumbnail for {}",
                path.display()
            );
            count += 1;
        }
        assert_eq!(count, 18);
    }

    #[test]
    fn a_cached_thumbnail_is_made_only_once() {
        let cache = ThumbnailCache::default();
        let path = Path::new("beach.webp");
        let mut made = 0;
        for _ in 0..3 {
            let url = cache.get_or_make(path, |_| {
                made += 1;
                Some("data:image/jpeg;base64,AA==".to_owned())
            });
            assert_eq!(url.as_deref(), Some("data:image/jpeg;base64,AA=="));
        }
        assert_eq!(made, 1);
    }

    #[test]
    fn a_failed_thumbnail_is_tried_again() {
        let cache = ThumbnailCache::default();
        let path = Path::new("broken.webp");
        assert_eq!(cache.get_or_make(path, |_| None), None);
        let url = cache.get_or_make(path, |_| Some("data:image/jpeg;base64,AA==".to_owned()));
        assert_eq!(url.as_deref(), Some("data:image/jpeg;base64,AA=="));
    }

    #[test]
    fn an_unreadable_file_has_no_thumbnail() {
        let dir = tempfile::tempdir().expect("test setup");
        let path = dir.path().join("broken.jpg");
        std::fs::write(&path, b"not a picture").expect("test setup");
        assert_eq!(thumbnail(&path), None);
    }

    #[test]
    fn stored_effect_qualities_convert_to_the_ui_shape() {
        for (stored, ui) in [
            (store::CameraEffectQuality::Auto, CameraEffectQuality::Auto),
            (store::CameraEffectQuality::Best, CameraEffectQuality::Best),
            (
                store::CameraEffectQuality::Light,
                CameraEffectQuality::Light,
            ),
        ] {
            assert_eq!(CameraEffectQuality::from(stored), ui);
        }
    }

    #[test]
    fn own_backgrounds_are_added_listed_and_removed() {
        let t = TestApp::new();
        let dir = tempfile::tempdir().expect("test setup");
        let path = dir.path().join("desk.png");
        image::RgbImage::new(640, 360)
            .save(&path)
            .expect("test setup");

        let added = t
            .block_on(camera_own_background_add(
                t.engine(),
                path.display().to_string(),
            ))
            .expect("add");
        assert!(
            added
                .thumbnail
                .as_deref()
                .is_some_and(|url| url.starts_with("data:image/jpeg;base64,"))
        );
        let library = t.block_on(camera_backgrounds(t.engine())).expect("library");
        let own: Vec<&str> = library.own.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(own, [added.id.as_str()]);

        camera_own_background_remove(t.engine(), added.id).expect("remove");
        let library = t.block_on(camera_backgrounds(t.engine())).expect("library");
        assert!(library.own.is_empty());
    }

    #[test]
    fn a_file_that_is_no_picture_is_not_added() {
        let t = TestApp::new();
        let dir = tempfile::tempdir().expect("test setup");
        let path = dir.path().join("notes.png");
        std::fs::write(&path, b"not a picture").expect("test setup");
        let refused = t.block_on(camera_own_background_add(
            t.engine(),
            path.display().to_string(),
        ));
        assert!(refused.is_err());
    }

    fn camera(id: &str) -> CameraDevice {
        CameraDevice {
            id: id.into(),
            name: format!("Camera {id}"),
            is_default: false,
        }
    }

    /// Runs the watch loop over queued signals with `lists` as the successive camera listings.
    fn run_watch_loop(
        signals: Vec<WatchSignal>,
        lists: Vec<Option<Vec<CameraDevice>>>,
    ) -> Vec<Vec<CameraDevice>> {
        let (send, received) = mpsc::channel();
        for signal in signals {
            send.send(signal).expect("test setup");
        }
        drop(send);
        let lists = std::cell::RefCell::new(lists.into_iter());
        let mut sent = Vec::new();
        watch_loop(
            &received,
            false,
            || lists.borrow_mut().next().expect("one listing per signal"),
            |devices| sent.push(devices),
        );
        sent
    }

    #[test]
    fn the_watch_sends_only_changed_camera_lists() {
        let sent = run_watch_loop(
            vec![
                WatchSignal::Changed,
                WatchSignal::Changed,
                WatchSignal::Changed,
                WatchSignal::Changed,
                WatchSignal::Stop,
                WatchSignal::Changed,
            ],
            vec![
                Some(vec![camera("a")]),
                // Unchanged: nothing is sent.
                Some(vec![camera("a")]),
                // A failed listing keeps the last list instead of emptying the picker.
                None,
                Some(vec![camera("a"), camera("b")]),
                Some(vec![]),
            ],
        );
        assert_eq!(sent, vec![vec![camera("a"), camera("b")], vec![]]);
    }

    #[test]
    fn the_watch_ends_when_its_owner_is_gone() {
        let sent = run_watch_loop(
            vec![WatchSignal::Changed],
            vec![None, Some(vec![camera("a")])],
        );
        assert_eq!(sent, vec![vec![camera("a")]]);
    }

    #[test]
    fn the_device_watch_runs_while_anyone_uses_it() {
        let watch = CameraDeviceWatch::default();
        let receivers = std::cell::RefCell::new(Vec::new());
        let spawn = |_: Sender<WatchSignal>, received| {
            receivers.borrow_mut().push(received);
            Ok(())
        };
        watch.join(spawn);
        watch.join(spawn);
        assert_eq!(receivers.borrow().len(), 1, "one thread for both users");

        watch.stop();
        let receivers = receivers.into_inner();
        assert!(receivers[0].try_recv().is_err(), "still one user left");
        watch.stop();
        assert!(matches!(receivers[0].try_recv(), Ok(WatchSignal::Stop)));

        // An extra stop does nothing; the next user starts a new thread.
        watch.stop();
        let mut started = 0;
        watch.join(|_, _| {
            started += 1;
            Ok(())
        });
        assert_eq!(started, 1);
    }

    #[test]
    fn a_watch_that_did_not_start_is_tried_again() {
        let watch = CameraDeviceWatch::default();
        watch.join(|_, _| Err(std::io::Error::other("no threads")));
        let mut started = 0;
        watch.join(|_, _| {
            started += 1;
            Ok(())
        });
        assert_eq!(started, 1);
    }
}
