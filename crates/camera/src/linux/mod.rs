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
        self.route_with(portal::probe, Path::new("/.flatpak-info").exists())
    }

    /// The route, chosen on first use with `probe` asking the portal.
    fn route_with(&self, probe: impl FnOnce() -> Option<bool>, in_flatpak: bool) -> Route {
        *self.route.get_or_init(|| {
            let route = choose_route(probe(), in_flatpak);
            tracing::info!(?route, in_flatpak, "camera backend");
            route
        })
    }

    fn portal(&self) -> MutexGuard<'_, PortalState> {
        self.portal.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Connects through the portal; this asks for access (the portal may show its dialog).
    fn connect(
        &self,
        state: &mut PortalState,
        open: impl FnOnce(portal::HotplugSlot) -> Result<portal::Connection, CameraError>,
    ) -> Result<(), CameraError> {
        let (next, result) = settle(open(Arc::clone(&self.hotplug)));
        *state = next;
        result
    }

    fn portal_devices(&self) -> Result<Vec<CameraDevice>, CameraError> {
        self.portal_devices_with(portal::probe, portal::Connection::open)
    }

    /// Lists through the portal; `probe` and `open` are the portal's presence check and the
    /// connection attempt.
    fn portal_devices_with(
        &self,
        probe: impl FnOnce() -> Option<bool>,
        open: impl FnOnce(portal::HotplugSlot) -> Result<portal::Connection, CameraError>,
    ) -> Result<Vec<CameraDevice>, CameraError> {
        let mut state = self.portal();
        match &*state {
            PortalState::Connected(connection) if connection.alive() => {
                return Ok(connection.devices());
            }
            PortalState::Denied => return Err(CameraError::PermissionDenied),
            PortalState::Connected(_) | PortalState::Idle => {}
        }
        // No dialog just to show an empty list.
        if probe() != Some(true) {
            *state = PortalState::Idle;
            return Ok(Vec::new());
        }
        self.connect(&mut state, open)?;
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
        self.portal_open_with(device, request, sink, portal::Connection::open)
    }

    fn portal_open_with(
        &self,
        device: &DeviceId,
        request: CaptureRequest,
        sink: Box<dyn FrameSink>,
        open: impl FnOnce(portal::HotplugSlot) -> Result<portal::Connection, CameraError>,
    ) -> Result<Box<dyn CaptureSession>, CameraError> {
        let mut state = self.portal();
        let connected = matches!(&*state, PortalState::Connected(connection) if connection.alive());
        if !connected {
            self.connect(&mut state, open)?;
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

    fn connected(route: Route, cameras: &[(&str, &str)]) -> LinuxCamera {
        let camera = camera_on(route);
        let slot = Arc::clone(&camera.hotplug);
        *camera.portal() = PortalState::Connected(portal::Connection::detached(cameras, slot));
        camera
    }

    #[test]
    fn a_connected_portal_lists_its_cameras() {
        let camera = connected(Route::Portal, &[("a", "First"), ("b", "Second")]);
        let devices = camera.devices().unwrap();
        assert_eq!(
            devices.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(),
            ["First", "Second"]
        );
        assert!(devices[0].is_default && !devices[1].is_default);
    }

    #[test]
    fn opening_an_unlisted_camera_through_a_connected_portal_fails() {
        let camera = connected(Route::Portal, &[("a", "First")]);
        let missing = DeviceId::from_os_key("portal", "missing");
        assert_eq!(
            camera
                .open(&missing, CaptureRequest::default(), Box::new(Quiet))
                .err(),
            Some(CameraError::NoCamera)
        );
    }

    #[test]
    fn a_connected_portal_notifies_its_watcher_until_the_watch_is_dropped() {
        let camera = connected(Route::Portal, &[]);
        let changed: HotplugCallback = Arc::new(|| {});
        let watch = camera.watch(changed).unwrap();
        assert!(watch.is_some());
        assert!(camera.hotplug.lock().unwrap().is_some());
        drop(watch);
        assert!(camera.hotplug.lock().unwrap().is_none());
    }

    struct Quiet;
    impl FrameSink for Quiet {
        fn frame(&mut self, _: crate::CameraFrame) {}
        fn ended(&mut self, _: CameraError) {}
    }

    fn no_connection(_: portal::HotplugSlot) -> Result<portal::Connection, CameraError> {
        panic!("no connection expected");
    }

    #[test]
    fn the_route_is_chosen_once_from_the_first_probe() {
        let camera = LinuxCamera::new();
        assert_eq!(camera.route_with(|| Some(true), false), Route::Portal);
        assert_eq!(
            camera.route_with(|| panic!("asked twice"), false),
            Route::Portal
        );
        assert_eq!(
            LinuxCamera::new().route_with(|| Some(false), false),
            Route::V4l2
        );
    }

    #[test]
    fn a_portal_without_a_camera_lists_nothing_and_asks_for_no_access() {
        let camera = camera_on(Route::Portal);
        for answer in [Some(false), None] {
            assert!(
                camera
                    .portal_devices_with(|| answer, no_connection)
                    .unwrap()
                    .is_empty()
            );
            assert!(matches!(*camera.portal(), PortalState::Idle));
        }
    }

    #[test]
    fn a_portal_with_a_camera_connects_and_lists_it() {
        let camera = camera_on(Route::Portal);
        let devices = camera
            .portal_devices_with(
                || Some(true),
                |hotplug| Ok(portal::Connection::detached(&[("a", "First")], hotplug)),
            )
            .unwrap();
        assert_eq!(devices.len(), 1);
        assert!(matches!(*camera.portal(), PortalState::Connected(_)));
        // Connected: no second probe or connection.
        assert_eq!(
            camera
                .portal_devices_with(|| panic!("probed again"), no_connection)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn a_refusal_while_listing_is_remembered_and_listing_fails_without_asking_again() {
        let camera = camera_on(Route::Portal);
        let refused =
            camera.portal_devices_with(|| Some(true), |_| Err(CameraError::PermissionDenied));
        assert_eq!(refused.unwrap_err(), CameraError::PermissionDenied);
        assert!(matches!(*camera.portal(), PortalState::Denied));
        assert_eq!(
            camera
                .portal_devices_with(|| panic!("asked again"), no_connection)
                .unwrap_err(),
            CameraError::PermissionDenied
        );
    }

    #[test]
    fn opening_connects_first_and_a_failed_connection_stays_retryable() {
        let camera = camera_on(Route::Portal);
        let device = DeviceId::from_os_key("portal", "a");
        let failed =
            camera.portal_open_with(&device, CaptureRequest::default(), Box::new(Quiet), |_| {
                Err(CameraError::Backend("down".to_owned()))
            });
        assert_eq!(failed.err(), Some(CameraError::Backend("down".to_owned())));
        assert!(matches!(*camera.portal(), PortalState::Idle));

        let missing = camera.portal_open_with(
            &DeviceId::from_os_key("portal", "missing"),
            CaptureRequest::default(),
            Box::new(Quiet),
            |hotplug| Ok(portal::Connection::detached(&[("a", "First")], hotplug)),
        );
        assert_eq!(missing.err(), Some(CameraError::NoCamera));
        assert!(matches!(*camera.portal(), PortalState::Connected(_)));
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
