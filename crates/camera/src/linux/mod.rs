//! Linux camera backend (FR-8.25): the xdg-desktop-portal Camera with PipeWire, or V4L2
//! directly when there is no camera portal.
//!
//! The path is chosen once per process, on first use: the portal when it reports a camera (or
//! always inside Flatpak, where `/dev/video*` is not reachable), otherwise V4L2. Both deliver
//! through the same mode choice, crop and conversion as the other backends ([`crate::mode`],
//! [`crate::convert`], [`crate::pump`]).

mod colorimetry;
mod portal;
mod ranges;
mod v4l2;

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use crate::{
    CameraBackend, CameraDevice, CameraError, CaptureRequest, CaptureSession, DeviceId, FrameSink,
    HotplugCallback, HotplugWatch,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    Portal,
    V4l2,
}

enum PortalState {
    /// Access not asked yet, or the last connection ended.
    Idle,
    /// The user refused. Listing does not ask again; opening does ("Try again").
    Denied,
    Connected(portal::Connection),
}

/// The Linux [`CameraBackend`].
pub struct LinuxCamera {
    route: OnceLock<Route>,
    portal: Mutex<PortalState>,
    v4l2: v4l2::V4l2,
    hotplug: portal::HotplugSlot,
}

impl Default for LinuxCamera {
    fn default() -> Self {
        Self::new()
    }
}

impl LinuxCamera {
    pub fn new() -> Self {
        Self {
            route: OnceLock::new(),
            portal: Mutex::new(PortalState::Idle),
            v4l2: v4l2::V4l2::default(),
            hotplug: Arc::new(Mutex::new(None)),
        }
    }

    fn route(&self) -> Route {
        *self.route.get_or_init(|| {
            let in_flatpak = Path::new("/.flatpak-info").exists();
            let route = choose_route(portal::probe(), in_flatpak);
            tracing::info!(?route, in_flatpak, "camera backend");
            route
        })
    }

    fn portal(&self) -> MutexGuard<'_, PortalState> {
        self.portal.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Connects through the portal; this asks for access (the portal may show its dialog).
    fn connect(&self, state: &mut PortalState) -> Result<(), CameraError> {
        let (next, result) = settle(portal::Connection::open(Arc::clone(&self.hotplug)));
        *state = next;
        result
    }

    fn portal_devices(&self) -> Result<Vec<CameraDevice>, CameraError> {
        let mut state = self.portal();
        match &*state {
            PortalState::Connected(connection) if connection.alive() => {
                return Ok(connection.devices());
            }
            PortalState::Denied => return Err(CameraError::PermissionDenied),
            PortalState::Connected(_) | PortalState::Idle => {}
        }
        // No dialog just to show an empty list.
        if portal::probe() != Some(true) {
            *state = PortalState::Idle;
            return Ok(Vec::new());
        }
        self.connect(&mut state)?;
        match &*state {
            PortalState::Connected(connection) => Ok(connection.devices()),
            PortalState::Idle | PortalState::Denied => Ok(Vec::new()),
        }
    }

    fn portal_open(
        &self,
        device: &DeviceId,
        request: CaptureRequest,
        sink: Box<dyn FrameSink>,
    ) -> Result<Box<dyn CaptureSession>, CameraError> {
        let mut state = self.portal();
        let connected = matches!(&*state, PortalState::Connected(connection) if connection.alive());
        if !connected {
            self.connect(&mut state)?;
        }
        match &*state {
            PortalState::Connected(connection) => connection.capture(device, request, sink),
            PortalState::Idle | PortalState::Denied => Err(CameraError::NoCamera),
        }
    }
}

/// The portal when it answers, or when the app is sandboxed (there it is the only way to a
/// camera); V4L2 otherwise. `portal_answers` is the probe result: `None` when the portal could
/// not be asked.
fn choose_route(portal_answers: Option<bool>, in_flatpak: bool) -> Route {
    match portal_answers {
        Some(true) => Route::Portal,
        _ if in_flatpak => Route::Portal,
        _ => Route::V4l2,
    }
}

/// The portal state after a connection attempt: a refusal is remembered so the dialog is not
/// shown again on every device poll; any other failure may be retried.
fn settle(
    result: Result<portal::Connection, CameraError>,
) -> (PortalState, Result<(), CameraError>) {
    match result {
        Ok(connection) => (PortalState::Connected(connection), Ok(())),
        Err(CameraError::PermissionDenied) => {
            (PortalState::Denied, Err(CameraError::PermissionDenied))
        }
        Err(err) => (PortalState::Idle, Err(err)),
    }
}

/// Clears the hot-plug slot when the watcher goes away.
struct Watch(portal::HotplugSlot);

impl Drop for Watch {
    fn drop(&mut self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

impl CameraBackend for LinuxCamera {
    fn devices(&self) -> Result<Vec<CameraDevice>, CameraError> {
        match self.route() {
            Route::Portal => self.portal_devices(),
            Route::V4l2 => Ok(self.v4l2.devices()),
        }
    }

    /// PipeWire reports added and removed camera nodes, so the portal path notifies once it is
    /// connected. Before that, and on the V4L2 path, the caller polls.
    fn watch(&self, changed: HotplugCallback) -> Result<Option<HotplugWatch>, CameraError> {
        if self.route() != Route::Portal {
            return Ok(None);
        }
        let connected = matches!(
            &*self.portal(),
            PortalState::Connected(connection) if connection.alive()
        );
        if !connected {
            return Ok(None);
        }
        *self.hotplug.lock().unwrap_or_else(PoisonError::into_inner) = Some(changed);
        Ok(Some(Box::new(Watch(Arc::clone(&self.hotplug)))))
    }

    fn open(
        &self,
        device: &DeviceId,
        request: CaptureRequest,
        sink: Box<dyn FrameSink>,
    ) -> Result<Box<dyn CaptureSession>, CameraError> {
        match self.route() {
            Route::Portal => self.portal_open(device, request, sink),
            Route::V4l2 => self.v4l2.open(device, request, sink),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_portal_wins_when_it_answers_or_the_app_is_sandboxed() {
        assert_eq!(choose_route(Some(true), false), Route::Portal);
        assert_eq!(choose_route(Some(false), true), Route::Portal);
        assert_eq!(choose_route(None, true), Route::Portal);
        assert_eq!(choose_route(Some(false), false), Route::V4l2);
        assert_eq!(choose_route(None, false), Route::V4l2);
    }

    #[test]
    fn a_refused_connection_is_remembered_and_other_failures_can_be_retried() {
        let (state, result) = settle(Err(CameraError::PermissionDenied));
        assert!(matches!(state, PortalState::Denied));
        assert_eq!(result, Err(CameraError::PermissionDenied));
        let (state, result) = settle(Err(CameraError::NoCamera));
        assert!(matches!(state, PortalState::Idle));
        assert_eq!(result, Err(CameraError::NoCamera));
    }

    fn camera_on(route: Route) -> LinuxCamera {
        let camera = LinuxCamera::new();
        camera.route.set(route).unwrap();
        camera
    }

    #[test]
    fn after_a_refusal_the_portal_lists_no_cameras_but_the_refusal() {
        let camera = camera_on(Route::Portal);
        *camera.portal() = PortalState::Denied;
        assert_eq!(camera.devices().unwrap_err(), CameraError::PermissionDenied);
    }

    #[test]
    fn nothing_is_watched_without_a_connected_portal() {
        let changed: HotplugCallback = Arc::new(|| {});
        assert!(
            camera_on(Route::V4l2)
                .watch(Arc::clone(&changed))
                .unwrap()
                .is_none()
        );
        let portal = camera_on(Route::Portal);
        assert!(portal.watch(changed).unwrap().is_none());
        assert!(portal.hotplug.lock().unwrap().is_none());
    }

    #[test]
    fn dropping_the_watch_clears_the_hot_plug_slot() {
        let changed: HotplugCallback = Arc::new(|| {});
        let slot: portal::HotplugSlot = Arc::new(Mutex::new(Some(changed)));
        drop(Watch(Arc::clone(&slot)));
        assert!(slot.lock().unwrap().is_none());
    }
}
