//! The own camera without a server (spec 08, FR-8.11, FR-8.14, FR-8.15, FR-8.27 – FR-8.30,
//! FR-8.40): the device list, the Settings preview and its pictures, switching the camera, the
//! background choices and the background image library, all with the test camera.

mod fake;

use std::sync::Arc;

use fake::client::Client;
use mumcord_camera::{TEST_CAMERA_NAME, TestCamera, TestCameraMode};
use mumcord_engine::camera::{Background, CameraError, PreviewPicture};
use mumcord_engine::camera::{CameraFailure, DeviceId};
use mumcord_engine::store::CameraBackground;

/// A client whose camera is the test camera in `mode`.
async fn with_camera(name: &str, mode: TestCameraMode) -> Client {
    let client = Client::new(name).await;
    client
        .engine
        .camera_set_backend(Arc::new(TestCamera::new(mode)));
    client
}

/// A small valid PNG at `path`.
fn png(path: &std::path::Path, colour: [u8; 4]) {
    image::RgbaImage::from_pixel(64, 36, image::Rgba(colour))
        .save(path)
        .expect("png written");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_settings_preview_shows_the_test_camera_without_a_server() {
    let client = with_camera("alice", TestCameraMode::Present).await;
    let engine = &client.engine;

    let devices = engine.camera_devices().expect("devices");
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].name, TEST_CAMERA_NAME);
    assert_eq!(devices[0].id, TestCamera::device_id());
    // Nothing runs yet: no effect load line.
    assert!(engine.camera_effect_stats().is_none());

    let (tx, mut pictures) = tokio::sync::mpsc::unbounded_channel();
    engine.camera_set_preview_sink(Some(Box::new(move |p: PreviewPicture<'_>| {
        let _ = tx.send((p.width, p.height, p.rgba.len()));
    })));
    engine.camera_local_preview_start().expect("preview runs");
    // Starting it again keeps the running one.
    engine.camera_local_preview_start().expect("still running");
    let (width, height, len) = tokio::time::timeout(fake::client::WAIT, pictures.recv())
        .await
        .expect("a preview picture")
        .expect("sink open");
    assert!(width > 0 && height > 0);
    assert_eq!(len, (width * height * 4) as usize, "RGBA pixels");

    // The effects run on the preview and follow the choices.
    assert!(engine.camera_effect_stats().is_some());
    engine.camera_set_background(Background::None);
    engine.camera_set_effect_quality(mumcord_engine::store::CameraEffectQuality::Light);
    assert!(engine.camera_effect_stats().is_some());

    // Switching to the same camera reopens it; the pictures keep coming.
    engine
        .camera_set_device(TestCamera::device_id())
        .expect("switched");
    while pictures.try_recv().is_ok() {}
    tokio::time::timeout(fake::client::WAIT, pictures.recv())
        .await
        .expect("a picture after the switch")
        .expect("sink open");

    engine.camera_local_preview_stop();
    assert!(engine.camera_effect_stats().is_none(), "the camera is off");
    engine.camera_set_preview_sink(None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_camera_that_cannot_open_keeps_the_old_one_running() {
    let client = with_camera("alice", TestCameraMode::Present).await;
    let engine = &client.engine;
    // Nothing runs: switching the device is a no-op.
    engine
        .camera_set_device(DeviceId::from_stored("elsewhere".to_owned()))
        .expect("nothing to switch");
    assert!(engine.camera_effect_stats().is_none());

    engine.camera_local_preview_start().expect("preview runs");
    // An unknown device falls back to the only camera there is.
    engine
        .camera_set_device(DeviceId::from_stored("elsewhere".to_owned()))
        .expect("falls back to the test camera");
    assert!(engine.camera_effect_stats().is_some());
    engine.camera_local_preview_stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_missing_or_refused_camera_is_reported() {
    let absent = with_camera("alice", TestCameraMode::Absent).await;
    assert_eq!(absent.engine.camera_devices(), Ok(Vec::new()));
    assert_eq!(
        absent.engine.camera_local_preview_start(),
        Err(CameraFailure::Camera(CameraError::NoCamera))
    );
    assert!(absent.engine.camera_effect_stats().is_none());

    let denied = with_camera("bob", TestCameraMode::Denied).await;
    assert_eq!(
        denied.engine.camera_local_preview_start(),
        Err(CameraFailure::Camera(CameraError::PermissionDenied))
    );
    let failure = CameraFailure::Camera(CameraError::PermissionDenied);
    assert_eq!(failure.code(), "permission-denied");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_test_camera_has_no_hotplug_notifications_so_the_app_polls() {
    let client = with_camera("alice", TestCameraMode::Present).await;
    let watch = client
        .engine
        .camera_watch_devices(Arc::new(|| {}))
        .expect("watch");
    assert!(watch.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_camera_needs_a_server_before_the_preview_dialog_opens() {
    let client = with_camera("alice", TestCameraMode::Present).await;
    assert_eq!(
        client.engine.camera_preview_start(1),
        Err(CameraFailure::NotConnected)
    );
    assert_eq!(client.engine.camera_view(), None);
    // Nothing runs, so turning it off or locking the screen changes nothing.
    client.engine.camera_turn_off(1);
    client.engine.camera_screen_locked();
    assert_eq!(client.engine.camera_view(), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn built_in_and_own_backgrounds_are_listed_resolved_and_removed() {
    let client = with_camera("alice", TestCameraMode::Present).await;
    let engine = &client.engine;
    assert!(
        engine.camera_builtin_backgrounds().is_empty(),
        "no folder yet"
    );

    let builtin = tempfile::tempdir().expect("dir");
    png(&builtin.path().join("beach.png"), [0, 120, 200, 255]);
    std::fs::write(builtin.path().join("notes.txt"), "not an image").expect("txt");
    engine.camera_set_builtin_backgrounds(builtin.path().to_owned());
    let listed = engine.camera_builtin_backgrounds();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "beach");
    assert!(matches!(
        engine.camera_resolve_background(&CameraBackground::Builtin("beach".into()), 40),
        Ok(Background::Image(_))
    ));
    assert!(matches!(
        engine.camera_resolve_background(&CameraBackground::Blur, 140),
        Ok(Background::Blur { strength: 100 })
    ));

    assert!(engine.camera_own_backgrounds().expect("list").is_empty());
    let source = tempfile::tempdir().expect("dir");
    let path = source.path().join("mine.png");
    png(&path, [200, 30, 30, 255]);
    let own = engine.camera_own_background_add(&path).expect("added");
    assert_eq!(
        engine.camera_own_backgrounds().expect("list"),
        vec![own.clone()]
    );
    assert!(matches!(
        engine.camera_resolve_background(&CameraBackground::Own(own.id.clone()), 40),
        Ok(Background::Image(_))
    ));

    // The own image is the default; the preview starts with it.
    let mut settings = engine.settings().expect("settings");
    settings.camera_default_background = CameraBackground::Own(own.id.clone());
    engine.update_settings(settings).await.expect("saved");
    engine
        .camera_local_preview_start()
        .expect("preview with the own image");
    engine.camera_local_preview_stop();

    engine
        .camera_own_background_remove(&own.id)
        .expect("removed");
    assert!(engine.camera_own_backgrounds().expect("list").is_empty());
    assert_eq!(
        engine
            .settings()
            .expect("settings")
            .camera_default_background,
        CameraBackground::Blur,
        "a deleted default becomes Blur"
    );
    assert!(
        engine
            .camera_resolve_background(&CameraBackground::Own(own.id.clone()), 40)
            .is_err()
    );
    // A default that can't be used any more falls back to Blur; the preview still starts.
    let mut settings = engine.settings().expect("settings");
    settings.camera_default_background = CameraBackground::Own(own.id.clone());
    engine.update_settings(settings).await.expect("saved");
    engine
        .camera_local_preview_start()
        .expect("preview with Blur");
    engine.camera_local_preview_stop();
    assert!(
        engine
            .camera_own_background_add(&source.path().join("missing.png"))
            .is_err()
    );
}
