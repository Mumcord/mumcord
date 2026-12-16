//! The camera turns off and releases the device as soon as the connection ends: on a kick, a
//! ban and a lost connection, not only once a reconnect syncs (FR-8.21, issue #1124). Each test
//! has its own fake server and its own test camera, so they run in parallel.

use std::sync::Arc;

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::proto;
use mumcord_camera::{
    CameraBackend, CameraDevice, CameraError, CaptureRequest, CaptureSession, DeviceId, FrameSink,
    TestCamera, TestCameraMode,
};
use tokio::sync::mpsc;

use crate::camera::CameraState;
use crate::session::{Engine, EngineEvent, EventReceiver};
use crate::test_server::{Connected, OWN_SESSION, WAIT, Welcome, connected, wait_event};
use mumcord_store::ServerId;

/// The test camera, reporting when its capture session closes (the device is released).
struct Watched {
    camera: TestCamera,
    closed: mpsc::UnboundedSender<()>,
}

struct WatchedSession {
    inner: Option<Box<dyn CaptureSession>>,
    closed: mpsc::UnboundedSender<()>,
}

impl CaptureSession for WatchedSession {}

impl Drop for WatchedSession {
    fn drop(&mut self) {
        drop(self.inner.take());
        // The test may have ended already; nobody is left to tell then.
        let _ = self.closed.send(());
    }
}

impl CameraBackend for Watched {
    fn devices(&self) -> Result<Vec<CameraDevice>, CameraError> {
        self.camera.devices()
    }

    fn open(
        &self,
        device: &DeviceId,
        request: CaptureRequest,
        sink: Box<dyn FrameSink>,
    ) -> Result<Box<dyn CaptureSession>, CameraError> {
        let inner = self.camera.open(device, request, sink)?;
        Ok(Box::new(WatchedSession {
            inner: Some(inner),
            closed: self.closed.clone(),
        }))
    }
}

/// Connects to a fake server with an admin in the root and opens the camera preview: the
/// device is open from here on.
async fn camera_on() -> (Connected, mpsc::UnboundedReceiver<()>) {
    let c = connected(Welcome::default().user(2, "Admin", 0, None), "Me").await;
    let (closed, released) = mpsc::unbounded_channel();
    c.engine.camera_set_backend(Arc::new(Watched {
        camera: TestCamera::new(TestCameraMode::Present),
        closed,
    }));
    c.engine
        .camera_preview_start(c.server_id)
        .expect("preview opens");
    assert_eq!(
        c.engine.camera_view().map(|v| v.state),
        Some(CameraState::Preview)
    );
    (c, released)
}

/// The camera reports off, is off, and has released the device.
async fn turns_off(
    engine: &Engine,
    events: &mut EventReceiver,
    server_id: ServerId,
    released: &mut mpsc::UnboundedReceiver<()>,
) {
    wait_event(events, |event| match event {
        EngineEvent::CameraChanged(view)
            if view.server_id == server_id && view.state == CameraState::Off =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    assert_eq!(engine.camera_view(), None);
    tokio::time::timeout(WAIT, released.recv())
        .await
        .expect("the device is released")
        .expect("the camera reports its release");
}

/// The server removes the own user: a kick, or a ban with `ban`.
async fn removed_by_the_server(ban: bool) {
    let (mut c, mut released) = camera_on().await;
    c.server.send(
        MessageType::UserRemove,
        &proto::UserRemove {
            session: OWN_SESSION,
            actor: Some(2),
            reason: Some("test".into()),
            ban: Some(ban),
            ..Default::default()
        },
    );
    turns_off(&c.engine, &mut c.events, c.server_id, &mut released).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kick_turns_the_camera_off_and_releases_the_device() {
    removed_by_the_server(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_ban_turns_the_camera_off_and_releases_the_device() {
    removed_by_the_server(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_connection_turns_the_camera_off_before_any_reconnect() {
    let (c, mut released) = camera_on().await;
    let Connected {
        engine,
        mut events,
        server_id,
        server,
        dir: _dir,
    } = c;
    // The server goes away and takes its listener along: reconnecting fails, so only the end
    // of the connection itself can turn the camera off.
    drop(server);
    turns_off(&engine, &mut events, server_id, &mut released).await;
}
