//! xdg-desktop-portal Camera plus PipeWire (FR-8.25): the path inside Flatpak and on every
//! desktop whose portal has a camera backend.
//!
//! `AccessCamera` asks the user once (host apps are allowed without a dialog), then
//! `OpenPipeWireRemote` gives a PipeWire connection that shows only the camera nodes. One thread
//! per connection runs the PipeWire loop: it keeps the node list current from registry events
//! (that is the hot-plug notification), reads each camera's formats, and runs the one capture
//! stream. Pictures are converted on that thread and go straight to the sink.

use std::cell::RefCell;
use std::future::Future;
use std::io::Cursor;
use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use ashpd::desktop::ResponseError;
use ashpd::desktop::camera::{Camera, CameraAccessOptions, OpenPipeWireRemoteOptions};
use pipewire as pw;
use pw::spa;
use pw::spa::param::ParamType;
use pw::spa::param::format::{FormatProperties, MediaSubtype, MediaType};
use pw::spa::param::video::VideoFormat;
use pw::spa::pod::deserialize::PodDeserializer;
use pw::spa::pod::serialize::PodSerializer;
use pw::spa::pod::{
    CanonicalFixedSizedPod, ChoiceValue, Object, Pod, Property, PropertyFlags, Value,
};
use pw::spa::utils::{Choice, ChoiceEnum, Fraction, Id, Rectangle, SpaTypes};
use pw::stream::{StreamFlags, StreamState};

use super::{colorimetry, ranges};
use crate::mode::{self, Geometry, Mode, PixelFormat, Rate};
use crate::pump::{Pump, Raw};
use crate::{
    CameraDevice, CameraError, CaptureRequest, CaptureSession, ColorEncoding, DeviceId, FrameSink,
    HotplugCallback,
};

/// Backend name in [`DeviceId::from_os_key`].
const BACKEND: &str = "portal";

/// `IsCameraPresent` answers quickly; no answer means no usable portal.
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
/// `AccessCamera` may show a dialog; give the user time to answer it.
const ACCESS_TIMEOUT: Duration = Duration::from_secs(120);
/// Connecting, listing formats and starting a stream are local round trips.
const LOOP_TIMEOUT: Duration = Duration::from_secs(5);

/// Shared with [`super::LinuxCamera`]: the one hot-plug callback, if someone watches.
pub type HotplugSlot = Arc<Mutex<Option<HotplugCallback>>>;

/// Runs the portal's D-Bus calls. It lives for the whole process because `ashpd` keeps one
/// session-bus connection for every portal user in Mumcord, and that connection's tasks run on
/// the runtime that opened it.
fn portal_call<F>(future: F, timeout: Duration) -> Option<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    static RUNTIME: OnceLock<Option<tokio::runtime::Runtime>> = OnceLock::new();
    let runtime = RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .thread_name("camera-portal")
                .enable_all()
                .build()
                .inspect_err(|err| tracing::warn!(%err, "camera portal runtime not started"))
                .ok()
        })
        .as_ref()?;
    let (tx, rx) = mpsc::channel();
    runtime.spawn(async move {
        let _ = tx.send(future.await);
    });
    rx.recv_timeout(timeout).ok()
}

/// Whether the portal is there and reports a camera; `None` when there is no camera portal.
/// Never shows a dialog.
pub fn probe() -> Option<bool> {
    portal_call(
        async {
            let camera = Camera::new().await.ok()?;
            camera.is_present().await.ok()
        },
        PROBE_TIMEOUT,
    )
    .flatten()
}

/// Asks for camera access and opens the PipeWire remote with the camera nodes.
fn access() -> Result<OwnedFd, CameraError> {
    let result = portal_call(
        async {
            let camera = Camera::new().await?;
            camera
                .request_access(CameraAccessOptions::default())
                .await?
                .response()?;
            camera
                .open_pipe_wire_remote(OpenPipeWireRemoteOptions::default())
                .await
        },
        ACCESS_TIMEOUT,
    )
    .ok_or_else(|| CameraError::Backend("no answer from the camera portal".to_owned()))?;
    result.map_err(access_error)
}

/// A declined access request (dialog answered with no, or access blocked by policy) is a
/// permission problem the user can fix; everything else is a failure of the portal.
fn access_error(err: ashpd::Error) -> CameraError {
    match err {
        ashpd::Error::Response(ResponseError::Cancelled)
        | ashpd::Error::Portal(ashpd::PortalError::NotAllowed(_)) => CameraError::PermissionDenied,
        other => CameraError::Backend(format!("camera portal: {other}")),
    }
}

/// A camera node as the device list shows it.
#[derive(Clone)]
struct Listed {
    node: u32,
    id: DeviceId,
    name: String,
}

/// The device list a caller sees: the first camera is the default.
fn device_list(listed: &[Listed]) -> Vec<CameraDevice> {
    listed
        .iter()
        .enumerate()
        .map(|(index, camera)| CameraDevice {
            id: camera.id.clone(),
            name: camera.name.clone(),
            is_default: index == 0,
        })
        .collect()
}

/// State shared between the PipeWire thread and the callers.
struct Shared {
    cameras: Mutex<Vec<Listed>>,
    hotplug: HotplugSlot,
    /// Cleared when the PipeWire loop ended (PipeWire restarted, portal revoked access).
    alive: AtomicBool,
}

impl Shared {
    fn devices(&self) -> Vec<CameraDevice> {
        device_list(&self.cameras.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The PipeWire node of a listed camera.
    fn node_of(&self, device: &DeviceId) -> Option<u32> {
        self.cameras
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|camera| &camera.id == device)
            .map(|camera| camera.node)
    }

    fn notify(&self) {
        let callback = self
            .hotplug
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(callback) = callback {
            callback();
        }
    }
}

struct OpenRequest {
    node: u32,
    request: CaptureRequest,
    sink: Box<dyn FrameSink>,
    reply: mpsc::Sender<Result<(), CameraError>>,
}

enum Command {
    Open(OpenRequest),
    /// Stops the stream; the reply comes after the sink was dropped.
    Close(mpsc::Sender<()>),
    Quit,
}

/// A live portal connection with its PipeWire thread.
pub struct Connection {
    shared: Arc<Shared>,
    commands: pw::channel::Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl Connection {
    /// Asks for access (may show the portal dialog) and connects. Blocks until the first node
    /// list is known.
    pub fn open(hotplug: HotplugSlot) -> Result<Self, CameraError> {
        let fd = access()?;
        Self::spawn(hotplug, LOOP_TIMEOUT, move |shared, commands, ready| {
            run(fd, shared, commands, ready)
        })
    }

    /// Runs `body` (the PipeWire loop) on its own thread and waits until it says it is ready.
    fn spawn(
        hotplug: HotplugSlot,
        timeout: Duration,
        body: impl FnOnce(
            &Arc<Shared>,
            pw::channel::Receiver<Command>,
            mpsc::Sender<()>,
        ) -> Result<(), pw::Error>
        + Send
        + 'static,
    ) -> Result<Self, CameraError> {
        let shared = Arc::new(Shared {
            cameras: Mutex::new(Vec::new()),
            hotplug,
            alive: AtomicBool::new(true),
        });
        let (commands, commands_rx) = pw::channel::channel();
        let (ready, ready_rx) = mpsc::channel();
        let thread = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("camera-pipewire".to_owned())
                .spawn(move || {
                    let result = body(&shared, commands_rx, ready);
                    loop_ended(&shared, result);
                })
                .map_err(|err| CameraError::Backend(format!("camera thread: {err}")))?
        };
        let connection = Self {
            shared,
            commands,
            thread: Some(thread),
        };
        match ready_rx.recv_timeout(timeout) {
            Ok(()) => Ok(connection),
            Err(_) => Err(CameraError::Backend(
                "the camera PipeWire connection did not start".to_owned(),
            )),
        }
    }

    pub fn alive(&self) -> bool {
        self.shared.alive.load(Ordering::Acquire)
    }

    pub fn devices(&self) -> Vec<CameraDevice> {
        self.shared.devices()
    }

    pub fn capture(
        &self,
        device: &DeviceId,
        request: CaptureRequest,
        sink: Box<dyn FrameSink>,
    ) -> Result<Box<dyn CaptureSession>, CameraError> {
        let node = self.shared.node_of(device).ok_or(CameraError::NoCamera)?;
        let (reply, reply_rx) = mpsc::channel();
        let open = OpenRequest {
            node,
            request,
            sink,
            reply,
        };
        if self.commands.send(Command::Open(open)).is_err() {
            return Err(CameraError::Backend(
                "the camera PipeWire connection ended".to_owned(),
            ));
        }
        let session = PortalSession {
            commands: self.commands.clone(),
        };
        // Dropping `session` on an error stops whatever may still start.
        await_start(&reply_rx, LOOP_TIMEOUT)?;
        Ok(Box::new(session))
    }
}

/// The loop's answer to an open request; no answer in time counts as a stream that did not start.
fn await_start(
    reply: &mpsc::Receiver<Result<(), CameraError>>,
    timeout: Duration,
) -> Result<(), CameraError> {
    reply.recv_timeout(timeout).unwrap_or_else(|_| {
        Err(CameraError::Backend(
            "the camera stream did not start".to_owned(),
        ))
    })
}

/// What the PipeWire thread does when its loop returns: the connection is no longer alive.
fn loop_ended(shared: &Shared, result: Result<(), pw::Error>) {
    if let Err(err) = result {
        tracing::warn!(%err, "camera PipeWire connection failed");
    }
    shared.alive.store(false, Ordering::Release);
    // Lets a watcher list again, which reconnects.
    shared.notify();
}

#[cfg(test)]
impl Connection {
    /// A connection without a PipeWire loop, listing `cameras` (key, name).
    pub(super) fn detached(cameras: &[(&str, &str)], hotplug: HotplugSlot) -> Self {
        let (commands, _receiver) = pw::channel::channel();
        let listed = cameras
            .iter()
            .zip(1..)
            .map(|(&(key, name), node)| Listed {
                node,
                id: DeviceId::from_os_key(BACKEND, key),
                name: name.to_owned(),
            })
            .collect();
        Self {
            shared: Arc::new(Shared {
                cameras: Mutex::new(listed),
                hotplug,
                alive: AtomicBool::new(true),
            }),
            commands,
            thread: None,
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Quit);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the camera PipeWire thread panicked");
        }
    }
}

struct PortalSession {
    commands: pw::channel::Sender<Command>,
}

impl CaptureSession for PortalSession {}

impl Drop for PortalSession {
    fn drop(&mut self) {
        let (done, done_rx) = mpsc::channel();
        if self.commands.send(Command::Close(done)).is_ok() {
            // Either the stream is gone or the loop ended (which also drops the sink).
            let _ = done_rx.recv_timeout(LOOP_TIMEOUT);
        }
    }
}

/// A camera node the loop knows, with the formats it offers. `H` keeps the PipeWire proxy and
/// its listener alive.
struct Node<H> {
    id: u32,
    _handles: H,
    modes: Rc<RefCell<Vec<Mode>>>,
}

/// The capture stream. `H` keeps the PipeWire stream and its listener alive.
struct Active<H> {
    node: u32,
    pump: Rc<RefCell<Pump>>,
    _handles: H,
}

impl<H> Active<H> {
    /// Ends the stream without telling the sink: its owner stopped it.
    fn stop(self) {
        self.pump.borrow_mut().stop();
    }

    /// Tells the sink why the stream ended, then stops it.
    fn end(self, reason: CameraError) {
        self.pump.borrow_mut().end(reason);
        self.stop();
    }
}

struct Pending {
    seq: i32,
    open: OpenRequest,
}

/// What the loop knows: camera nodes, the stream and the open request waiting for the formats.
struct LoopState<N, A> {
    nodes: Vec<Node<N>>,
    listed: Vec<Listed>,
    active: Option<Active<A>>,
    pending: Option<Pending>,
    /// The sync that tells the first node list is complete, until it is answered.
    initial: Option<i32>,
}

impl<N, A> Default for LoopState<N, A> {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            listed: Vec::new(),
            active: None,
            pending: None,
            initial: None,
        }
    }
}

/// What a finished sync means for the loop.
struct Synced {
    /// The first node list is complete.
    ready: bool,
    /// The open request whose formats have arrived.
    start: Option<OpenRequest>,
}

impl<N, A> LoopState<N, A> {
    fn add_node(&mut self, node: Node<N>, key: &str, name: String) {
        self.listed.push(Listed {
            node: node.id,
            id: DeviceId::from_os_key(BACKEND, key),
            name,
        });
        self.nodes.push(node);
    }

    /// Forgets a node. `None` when it was not known; otherwise the stream that ran on it.
    fn remove_node(&mut self, id: u32) -> Option<Option<Active<A>>> {
        if !self.nodes.iter().any(|node| node.id == id) {
            return None;
        }
        self.nodes.retain(|node| node.id != id);
        self.listed.retain(|listed| listed.node != id);
        let gone = self.active.as_ref().is_some_and(|a| a.node == id);
        Some(if gone { self.active.take() } else { None })
    }

    /// One stream at a time, and none while a request waits for the formats.
    fn is_busy(&self) -> bool {
        self.active.is_some() || self.pending.is_some()
    }

    fn wait_for_formats(&mut self, seq: i32, open: OpenRequest) {
        self.pending = Some(Pending { seq, open });
    }

    fn synced(&mut self, seq: i32) -> Synced {
        let ready = self.initial == Some(seq);
        if ready {
            self.initial = None;
        }
        let start = match &self.pending {
            Some(p) if p.seq == seq => self.pending.take().map(|p| p.open),
            _ => None,
        };
        Synced { ready, start }
    }

    /// Takes the stream and drops a waiting request (which answers nobody).
    fn close(&mut self) -> Option<Active<A>> {
        self.pending = None;
        self.active.take()
    }

    /// The formats a node offers; `None` for an unknown node.
    fn modes_of_node(&self, node: u32) -> Option<Vec<Mode>> {
        self.nodes
            .iter()
            .find(|n| n.id == node)
            .map(|n| n.modes.borrow().clone())
    }
}

type NodeHandles = (pw::node::Node, pw::node::NodeListener);
type StreamHandles = (pw::stream::StreamListener<()>, pw::stream::StreamRc);
type PwState = LoopState<NodeHandles, StreamHandles>;

fn run(
    fd: OwnedFd,
    shared: &Arc<Shared>,
    commands: pw::channel::Receiver<Command>,
    ready: mpsc::Sender<()>,
) -> Result<(), pw::Error> {
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&mainloop, None)?;
    let core = context.connect_fd_rc(fd, None)?;
    let registry = core.get_registry_rc()?;
    let state = Rc::new(RefCell::new(PwState::default()));

    let _registry_listener = registry
        .add_listener_local()
        .global({
            let registry = registry.clone();
            let state = Rc::clone(&state);
            let shared = Arc::clone(shared);
            move |global| {
                if global.type_ != pw::types::ObjectType::Node {
                    return;
                }
                let Some(props) = global.props else { return };
                if !is_camera(props.get("media.role")) {
                    return;
                }
                let proxy: pw::node::Node = match registry.bind(global) {
                    Ok(proxy) => proxy,
                    Err(err) => {
                        tracing::warn!(%err, "camera node not bound");
                        return;
                    }
                };
                let modes = Rc::new(RefCell::new(Vec::new()));
                let listener = proxy
                    .add_listener_local()
                    .param({
                        let modes = Rc::clone(&modes);
                        move |_, id, _, _, param| collect_modes(&modes, id, param)
                    })
                    .register();
                proxy.enum_params(0, Some(ParamType::EnumFormat), 0, u32::MAX);
                // `node.name` comes from the device path or libcamera id, so it is the same for
                // the same camera across restarts; the object serial is not.
                let (key, name) = identity(|property| props.get(property));
                let node = Node {
                    id: global.id,
                    _handles: (proxy, listener),
                    modes,
                };
                node_added(&state, &shared, node, key, name);
            }
        })
        .global_remove({
            let state = Rc::clone(&state);
            let shared = Arc::clone(shared);
            move |id| node_gone(&state, &shared, id)
        })
        .register();

    let _core_listener = core
        .add_listener_local()
        .done({
            let state = Rc::clone(&state);
            let core = core.clone();
            move |id, seq| {
                if id != pw::core::PW_ID_CORE {
                    return;
                }
                on_sync(&state, &ready, seq.seq(), |open| start(&core, &state, open));
            }
        })
        .error({
            let mainloop = mainloop.clone();
            move |id, _, res, message| {
                if id == pw::core::PW_ID_CORE {
                    tracing::warn!(res, detail = message, "camera PipeWire connection lost");
                    mainloop.quit();
                }
            }
        })
        .register();

    let _commands = commands.attach(mainloop.loop_(), {
        let mainloop = mainloop.clone();
        let state = Rc::clone(&state);
        let core = core.clone();
        move |command| {
            on_command(
                &state,
                command,
                || core.sync(0).map(|seq| seq.seq()),
                || mainloop.quit(),
            );
        }
    });

    state.borrow_mut().initial = Some(core.sync(0)?.seq());
    mainloop.run();

    // Drop the stream (and with it the sink) before the loop goes away.
    wind_down(&state, shared);
    Ok(())
}

/// A camera node appeared: it joins the list, and watchers hear of it once the first complete
/// list has been reported.
fn node_added<N, A>(
    state: &RefCell<LoopState<N, A>>,
    shared: &Shared,
    node: Node<N>,
    key: &str,
    name: String,
) {
    let mut state = state.borrow_mut();
    state.add_node(node, key, name);
    publish(shared, &state.listed);
    let announce = state.initial.is_none();
    drop(state);
    if announce {
        shared.notify();
    }
}

/// A node told one of its parameters; the formats it offers are collected.
fn collect_modes(modes: &RefCell<Vec<Mode>>, id: ParamType, param: Option<&Pod>) {
    if id == ParamType::EnumFormat
        && let Some(param) = param
    {
        modes.borrow_mut().extend(modes_of(param));
    }
}

/// The loop is ending: the stream goes first (and with it the sink), then the node list.
fn wind_down<N, A>(state: &RefCell<LoopState<N, A>>, shared: &Shared) {
    let active = state.borrow_mut().active.take();
    if let Some(active) = active {
        active.end(CameraError::Backend(
            "the camera PipeWire connection ended".to_owned(),
        ));
    }
    shared
        .cameras
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
}

/// A camera node disappeared: the list shrinks, a stream on it ends, watchers hear of it.
fn node_gone<N, A>(state: &RefCell<LoopState<N, A>>, shared: &Shared, id: u32) {
    let mut state = state.borrow_mut();
    let Some(active) = state.remove_node(id) else {
        return;
    };
    publish(shared, &state.listed);
    drop(state);
    if let Some(active) = active {
        active.end(CameraError::DeviceGone);
    }
    shared.notify();
}

/// The core finished a sync: reports the first complete node list and starts the open request
/// that was waiting for the formats of this sync.
fn on_sync<N, A>(
    state: &RefCell<LoopState<N, A>>,
    ready: &mpsc::Sender<()>,
    seq: i32,
    start: impl FnOnce(OpenRequest),
) {
    let synced = state.borrow_mut().synced(seq);
    if synced.ready {
        let _ = ready.send(());
    }
    if let Some(open) = synced.start {
        start(open);
    }
}

/// Runs one command from the callers. `sync` asks the core for a sync and gives its sequence
/// number; `quit` ends the loop.
fn on_command<N, A, E: std::fmt::Display>(
    state: &RefCell<LoopState<N, A>>,
    command: Command,
    sync: impl FnOnce() -> Result<i32, E>,
    quit: impl FnOnce(),
) {
    match command {
        Command::Open(open) => {
            if state.borrow().is_busy() {
                let _ = open.reply.send(Err(CameraError::Backend(
                    "the camera is already on".to_owned(),
                )));
                return;
            }
            // The formats asked for when the node appeared arrive before this sync is done.
            match sync() {
                Ok(seq) => state.borrow_mut().wait_for_formats(seq, open),
                Err(err) => {
                    let _ = open
                        .reply
                        .send(Err(CameraError::Backend(format!("camera PipeWire: {err}"))));
                }
            }
        }
        Command::Close(done) => {
            let active = state.borrow_mut().close();
            if let Some(active) = active {
                active.stop();
            }
            let _ = done.send(());
        }
        Command::Quit => quit(),
    }
}

/// Whether a PipeWire node announces itself as a camera (`media.role`).
fn is_camera(role: Option<&str>) -> bool {
    role == Some("Camera")
}

/// The stable key and the display name of a camera node, from its properties.
fn identity<'a>(property: impl Fn(&str) -> Option<&'a str>) -> (&'a str, String) {
    let key = property("node.name")
        .or_else(|| property("object.path"))
        .unwrap_or_default();
    let name = property("node.description")
        .or_else(|| property("node.nick"))
        .unwrap_or("Camera")
        .to_owned();
    (key, name)
}

fn publish(shared: &Shared, listed: &[Listed]) {
    *shared
        .cameras
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = listed.to_vec();
}

/// Picks the mode for `open` and starts its stream; answers `open.reply`.
fn start(core: &pw::core::CoreRc, state: &Rc<RefCell<PwState>>, open: OpenRequest) {
    let OpenRequest {
        node,
        request,
        sink,
        reply,
    } = open;
    let (mode, geometry) = match plan_node(&state.borrow(), node, &request) {
        Ok(plan) => plan,
        Err(err) => {
            let _ = reply.send(Err(err));
            return;
        }
    };
    tracing::debug!(?mode, "portal camera mode");
    let pump = Rc::new(RefCell::new(Pump::new(mode, geometry, sink)));
    let limits = (request.max_width, request.max_height);
    let built = stream(core, node, mode, limits, &pump).map_err(|err| err.to_string());
    let _ = reply.send(settle(&mut state.borrow_mut(), node, pump, built));
}

/// The mode and crop for a stream on `node`, from the formats the node offered.
fn plan_node<N, A>(
    state: &LoopState<N, A>,
    node: u32,
    request: &CaptureRequest,
) -> Result<(Mode, Geometry), CameraError> {
    let modes = state.modes_of_node(node).ok_or(CameraError::NoCamera)?;
    plan(&modes, request)
}

/// Makes a started stream the active one, or stops the pump when it did not start. The result is
/// the answer to the open request.
fn settle<N, A>(
    state: &mut LoopState<N, A>,
    node: u32,
    pump: Rc<RefCell<Pump>>,
    built: Result<A, String>,
) -> Result<(), CameraError> {
    match built {
        Ok(handles) => {
            state.active = Some(Active {
                node,
                pump,
                _handles: handles,
            });
            Ok(())
        }
        Err(err) => {
            pump.borrow_mut().stop();
            Err(CameraError::Backend(format!("camera stream: {err}")))
        }
    }
}

/// The mode to stream and the crop for it, or why the camera cannot be used.
fn plan(modes: &[Mode], request: &CaptureRequest) -> Result<(Mode, Geometry), CameraError> {
    let mode = mode::choose(modes, request).ok_or_else(|| {
        CameraError::Backend("the camera offers no usable picture format".to_owned())
    })?;
    let geometry = Geometry::new(
        mode.width,
        mode.height,
        request.max_width,
        request.max_height,
    )
    .ok_or_else(|| CameraError::Backend("the camera picture is too small".to_owned()))?;
    Ok((mode, geometry))
}

/// How the end of a stream is reported to the sink; `None` for the states on the way there.
fn stream_end(state: &StreamState) -> Option<CameraError> {
    match state {
        StreamState::Error(_) => Some(CameraError::Backend("the camera stream failed".to_owned())),
        // The node went away under the stream (unplugged, access revoked).
        StreamState::Unconnected => Some(CameraError::DeviceGone),
        _ => None,
    }
}

fn stream(
    core: &pw::core::CoreRc,
    node: u32,
    mode: Mode,
    limits: (u32, u32),
    pump: &Rc<RefCell<Pump>>,
) -> Result<StreamHandles, pw::Error> {
    let stream = pw::stream::StreamRc::new(
        core.clone(),
        "mumcord-camera",
        pw::properties::properties! {
            *pw::keys::MEDIA_TYPE => "Video",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Camera",
        },
    )?;
    let listener = stream
        .add_local_listener_with_user_data(())
        .state_changed({
            let pump = Rc::clone(pump);
            move |_, _, _, new| {
                if let Some(reason) = stream_end(&new) {
                    pump.borrow_mut().end(reason);
                }
            }
        })
        .param_changed({
            let pump = Rc::clone(pump);
            move |stream, _, id, param| {
                let Some(bytes) = format_changed(&mut pump.borrow_mut(), id, param, mode, limits)
                else {
                    return;
                };
                let Some(pod) = Pod::from_bytes(&bytes) else {
                    return;
                };
                if let Err(err) = stream.update_params(&mut [pod]) {
                    tracing::warn!(%err, "camera buffer type not set");
                }
            }
        })
        .process({
            let pump = Rc::clone(pump);
            let mut layout_logged = false;
            move |stream, _| {
                let Some(mut buffer) = stream.dequeue_buffer() else {
                    return;
                };
                let Some((first, rest)) = buffer.datas_mut().split_first_mut() else {
                    return;
                };
                if !layout_logged {
                    // Producers lay out buffers differently; the first buffer's layout and the
                    // negotiated mode explain an "unreadable pictures" stop without a debugger.
                    layout_logged = true;
                    tracing::info!(
                        mode = ?pump.borrow().mode(),
                        planes = 1 + rest.len(),
                        first = ?layout(first),
                        second = ?rest.first_mut().map(layout),
                        "camera buffer layout"
                    );
                }
                deliver(&pump, plane(first), rest.first_mut().and_then(plane));
            }
        })
        .register()?;
    let formats = offered_formats(mode).ok_or(pw::Error::CreationFailed)?;
    let mut pods = formats
        .iter()
        .map(|format| Pod::from_bytes(format))
        .collect::<Option<Vec<&Pod>>>()
        .ok_or(pw::Error::CreationFailed)?;
    stream.connect(
        spa::utils::Direction::Input,
        Some(node),
        StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
        &mut pods,
    )?;
    Ok((listener, stream))
}

/// The stream's format parameter changed. When it is a format Mumcord reads, gives the buffer
/// parameter to answer it with.
fn format_changed(
    pump: &mut Pump,
    id: u32,
    param: Option<&Pod>,
    requested: Mode,
    limits: (u32, u32),
) -> Option<Vec<u8>> {
    if id != ParamType::Format.as_raw() {
        return None;
    }
    if !adopt(pump, param?, requested, limits) {
        return None;
    }
    buffers()
}

/// Converts one dequeued buffer and gives it to the pump; a buffer without a readable picture
/// is dropped.
fn deliver(pump: &RefCell<Pump>, first: Option<PlaneView<'_>>, second: Option<PlaneView<'_>>) {
    let Some(first) = first else {
        return;
    };
    let mode = pump.borrow().mode();
    let Some(raw) = picture(mode, first, second) else {
        return;
    };
    pump.borrow_mut().push(raw);
}

/// Reads the pictures in the format the stream negotiated instead of the requested one.
/// False (and the session ended) when that format cannot be read.
fn adopt(pump: &mut Pump, format: &Pod, requested: Mode, limits: (u32, u32)) -> bool {
    let Some(negotiated) = negotiated_mode(format, requested) else {
        tracing::warn!(
            ?requested,
            "the camera negotiated a picture format Mumcord cannot read"
        );
        pump.end(CameraError::Backend(
            "the camera offers no usable picture format".to_owned(),
        ));
        return false;
    };
    let Some(geometry) = Geometry::new(negotiated.width, negotiated.height, limits.0, limits.1)
    else {
        tracing::warn!(?negotiated, "the negotiated camera picture is too small");
        pump.end(CameraError::Backend(
            "the camera picture is too small".to_owned(),
        ));
        return false;
    };
    if negotiated != pump.mode() {
        tracing::info!(
            ?requested,
            ?negotiated,
            "camera delivers another mode than requested"
        );
        pump.renegotiate(negotiated, geometry);
    }
    let encoding = negotiated_encoding(format);
    tracing::debug!(?encoding, "camera colour encoding");
    pump.set_encoding(encoding);
    true
}

/// One mapped buffer plane and the part of it PipeWire says it filled.
struct PlaneView<'a> {
    mapped: &'a [u8],
    offset: usize,
    size: usize,
    /// 0 when the producer leaves it unset; the callers then use the tight row length.
    stride: usize,
}

impl<'a> PlaneView<'a> {
    /// The filled bytes, or everything after the offset when the chunk size is unset.
    fn filled(&self) -> &'a [u8] {
        let start = self.offset.min(self.mapped.len());
        let end = if self.size == 0 {
            self.mapped.len()
        } else {
            start.saturating_add(self.size).min(self.mapped.len())
        };
        &self.mapped[start..end]
    }

    /// Everything after the offset, whatever the chunk size says.
    fn rest(&self) -> &'a [u8] {
        &self.mapped[self.offset.min(self.mapped.len())..]
    }

    fn stride_or(&self, tight: usize) -> usize {
        if self.stride == 0 { tight } else { self.stride }
    }
}

/// Offset, size and stride of a plane's chunk and the length of its mapping, for the log.
fn layout(data: &mut spa::buffer::Data) -> (u32, u32, i32, Option<usize>) {
    let chunk = data.chunk();
    let (offset, size, stride) = (chunk.offset(), chunk.size(), chunk.stride());
    (offset, size, stride, data.data().map(|mapped| mapped.len()))
}

/// A buffer plane with mapped memory. `None` when it has none (no picture).
fn plane(data: &mut spa::buffer::Data) -> Option<PlaneView<'_>> {
    let chunk = data.chunk();
    let (offset, size, stride) = (chunk.offset(), chunk.size(), chunk.stride());
    plane_view(data.data()?, offset, size, stride)
}

/// A plane from its mapping and chunk fields; a negative stride counts as unset.
fn plane_view(mapped: &[u8], offset: u32, size: u32, stride: i32) -> Option<PlaneView<'_>> {
    if mapped.is_empty() {
        return None;
    }
    Some(PlaneView {
        mapped,
        offset: offset as usize,
        size: size as usize,
        stride: usize::try_from(stride).unwrap_or(0),
    })
}

/// The picture in the buffer's planes, read the way the negotiated format lays it out.
fn picture<'a>(mode: Mode, first: PlaneView<'a>, second: Option<PlaneView<'a>>) -> Option<Raw<'a>> {
    match mode.format {
        PixelFormat::Nv12 => nv12_raw(first, second, mode.width as usize, mode.height as usize),
        PixelFormat::Yuy2 | PixelFormat::Mjpeg => packed_raw(&first, mode.width as usize),
    }
}

/// A packed picture (YUYV or MJPEG) from its plane; `None` when the producer filled nothing.
fn packed_raw<'a>(plane: &PlaneView<'a>, width: usize) -> Option<Raw<'a>> {
    if plane.size == 0 {
        return None;
    }
    Some(Raw::Packed {
        data: plane.filled(),
        stride: plane.stride_or(width * 2),
    })
}

/// NV12 from one plane (Y followed by UV) or two (Y, UV). PipeWire producers differ: some leave
/// the stride at 0 and some fill only the first chunk's size, so both fall back to the tight
/// layout instead of reporting every picture as unreadable. `None` when the first plane has no
/// picture.
fn nv12_raw<'a>(
    y: PlaneView<'a>,
    uv: Option<PlaneView<'a>>,
    width: usize,
    height: usize,
) -> Option<Raw<'a>> {
    if y.size == 0 && uv.is_none() {
        return None;
    }
    let y_stride = y.stride_or(width);
    let luma = y.filled();
    Some(match uv {
        Some(uv) => {
            let uv_stride = uv.stride_or(y_stride);
            let chroma = uv.filled();
            let chroma = &chroma[..chroma.len().min(uv_stride * height.div_ceil(2))];
            Raw::Nv12 {
                y: luma,
                y_stride,
                uv: chroma,
                uv_stride,
            }
        }
        None => {
            // Some producers set the chunk size to the Y plane alone although the chroma
            // follows it in the same buffer; then the chroma lies beyond the size.
            let whole = y_stride * height + y_stride * height.div_ceil(2);
            let luma = if luma.len() < whole { y.rest() } else { luma };
            let split = (y_stride * height).min(luma.len());
            let (y, uv) = luma.split_at(split);
            Raw::Nv12 {
                y,
                y_stride,
                uv,
                uv_stride: y_stride,
            }
        }
    })
}

fn serialize(object: Object) -> Option<Vec<u8>> {
    PodSerializer::serialize(Cursor::new(Vec::new()), &Value::Object(object))
        .ok()
        .map(|(cursor, _)| cursor.into_inner())
}

fn property(key: FormatProperties, value: Value) -> Property {
    Property {
        key: key.as_raw(),
        flags: PropertyFlags::empty(),
        value,
    }
}

/// The stream's `EnumFormat` params: every format Mumcord can read, the chosen one first, each at
/// any size and rate but preferring the chosen ones. PipeWire tries the params in order and
/// fixates a choice to its default, so it settles on the chosen mode when the camera can do it
/// and otherwise on any readable mode (another app may hold the camera in its own mode). The
/// pictures are read in whatever was negotiated, see [`negotiated_mode`]. PipeWire files a
/// connect param under its object id, so only `EnumFormat` restricts the negotiation.
fn offered_formats(mode: Mode) -> Option<Vec<Vec<u8>>> {
    let others = [PixelFormat::Nv12, PixelFormat::Yuy2, PixelFormat::Mjpeg]
        .into_iter()
        .filter(|&format| format != mode.format);
    std::iter::once(mode.format)
        .chain(others)
        .map(|format| offered_format(format, mode))
        .collect()
}

/// One `EnumFormat` param: `format` at any size and rate, preferring those of `preferred`.
fn offered_format(format: PixelFormat, preferred: Mode) -> Option<Vec<u8>> {
    let subtype = match format {
        PixelFormat::Mjpeg => MediaSubtype::Mjpg,
        PixelFormat::Nv12 | PixelFormat::Yuy2 => MediaSubtype::Raw,
    };
    let mut properties = vec![
        property(
            FormatProperties::MediaType,
            Value::Id(Id(MediaType::Video.as_raw())),
        ),
        property(
            FormatProperties::MediaSubtype,
            Value::Id(Id(subtype.as_raw())),
        ),
    ];
    let raw_format = match format {
        PixelFormat::Nv12 => Some(VideoFormat::NV12),
        PixelFormat::Yuy2 => Some(VideoFormat::YUY2),
        PixelFormat::Mjpeg => None,
    };
    if let Some(format) = raw_format {
        properties.push(property(
            FormatProperties::VideoFormat,
            Value::Id(Id(format.as_raw())),
        ));
    }
    properties.push(property(
        FormatProperties::VideoSize,
        Value::Choice(ChoiceValue::Rectangle(Choice(
            spa::utils::ChoiceFlags::empty(),
            ChoiceEnum::Range {
                default: Rectangle {
                    width: preferred.width,
                    height: preferred.height,
                },
                min: Rectangle {
                    width: 1,
                    height: 1,
                },
                max: Rectangle {
                    width: MAX_SIDE,
                    height: MAX_SIDE,
                },
            },
        ))),
    ));
    properties.push(property(
        FormatProperties::VideoFramerate,
        Value::Choice(ChoiceValue::Fraction(Choice(
            spa::utils::ChoiceFlags::empty(),
            ChoiceEnum::Range {
                default: Fraction {
                    num: preferred.rate.num,
                    denom: preferred.rate.den,
                },
                // 0/1 is how PipeWire describes a variable frame rate.
                min: Fraction { num: 0, denom: 1 },
                max: Fraction {
                    num: MAX_OFFERED_FPS,
                    denom: 1,
                },
            },
        ))),
    ));
    serialize(Object {
        type_: SpaTypes::ObjectParamFormat.as_raw(),
        id: ParamType::EnumFormat.as_raw(),
        properties,
    })
}

/// Bounds of the "any size and rate" ranges: far beyond any camera, so they never exclude one.
const MAX_SIDE: u32 = 16384;
const MAX_OFFERED_FPS: u32 = 1000;

/// Buffer types the stream takes: plain shared memory only, mapped by PipeWire.
fn buffers() -> Option<Vec<u8>> {
    let types = (1 << spa::buffer::DataType::MemPtr.as_raw())
        | (1 << spa::buffer::DataType::MemFd.as_raw());
    serialize(Object {
        type_: SpaTypes::ObjectParamBuffers.as_raw(),
        id: ParamType::Buffers.as_raw(),
        properties: vec![Property {
            key: spa::sys::SPA_PARAM_BUFFERS_dataType,
            flags: PropertyFlags::empty(),
            value: Value::Choice(ChoiceValue::Int(Choice(
                spa::utils::ChoiceFlags::empty(),
                ChoiceEnum::Flags {
                    default: types,
                    flags: vec![],
                },
            ))),
        }],
    })
}

/// The modes one `EnumFormat` param of a camera node describes.
fn modes_of(param: &Pod) -> Vec<Mode> {
    let Some((formats, sizes, rates)) = format_parts(param) else {
        return Vec::new();
    };
    let mut modes = Vec::new();
    for &format in &formats {
        for &(width, height) in &sizes {
            for &rate in &rates {
                modes.push(Mode {
                    format,
                    width,
                    height,
                    rate,
                });
            }
        }
    }
    modes
}

/// The mode the stream settled on, from its negotiated `Format` param. That is what the camera
/// sends, whatever was asked for: a camera that is busy elsewhere or ignores the request
/// delivers its own format and size. A format without a frame rate keeps the requested rate;
/// the rate does not change how a picture is read. `None` when the format is not one Mumcord
/// can read.
fn negotiated_mode(param: &Pod, requested: Mode) -> Option<Mode> {
    let (formats, sizes, rates) = format_parts(param)?;
    let (&format, &(width, height)) = (formats.first()?, sizes.first()?);
    Some(Mode {
        format,
        width,
        height,
        rate: rates.first().copied().unwrap_or(requested.rate),
    })
}

/// The colour matrix and range of the negotiated format; BT.601 limited range when the
/// producer leaves them out.
fn negotiated_encoding(param: &Pod) -> ColorEncoding {
    let Ok((_, Value::Object(object))) = PodDeserializer::deserialize_any_from(param.as_bytes())
    else {
        return ColorEncoding::default();
    };
    let id = |key: FormatProperties| {
        object.properties.iter().find_map(|p| match p.value {
            Value::Id(Id(value)) if p.key == key.as_raw() => Some(value),
            _ => None,
        })
    };
    colorimetry::spa(
        id(FormatProperties::VideoColorMatrix),
        id(FormatProperties::VideoColorRange),
    )
}

/// Pixel formats Mumcord can read, picture sizes and frame rates of a format param.
type FormatParts = (Vec<PixelFormat>, Vec<(u32, u32)>, Vec<Rate>);

fn format_parts(param: &Pod) -> Option<FormatParts> {
    let Ok((_, Value::Object(object))) = PodDeserializer::deserialize_any_from(param.as_bytes())
    else {
        return None;
    };
    let find = |key: FormatProperties| {
        object
            .properties
            .iter()
            .find(|p| p.key == key.as_raw())
            .map(|p| &p.value)
    };
    if find(FormatProperties::MediaType) != Some(&Value::Id(Id(MediaType::Video.as_raw()))) {
        return None;
    }
    let formats: Vec<PixelFormat> = match find(FormatProperties::MediaSubtype) {
        Some(Value::Id(Id(subtype))) if *subtype == MediaSubtype::Mjpg.as_raw() => {
            vec![PixelFormat::Mjpeg]
        }
        Some(Value::Id(Id(subtype))) if *subtype == MediaSubtype::Raw.as_raw() => {
            choices(find(FormatProperties::VideoFormat), |v| match v {
                Value::Id(id) => Some(*id),
                _ => None,
            })
            .into_iter()
            .filter_map(|Id(raw)| {
                if raw == VideoFormat::NV12.as_raw() {
                    Some(PixelFormat::Nv12)
                } else if raw == VideoFormat::YUY2.as_raw() {
                    Some(PixelFormat::Yuy2)
                } else {
                    None
                }
            })
            .collect()
        }
        _ => return None,
    };
    Some((
        formats,
        sizes(find(FormatProperties::VideoSize)),
        rates(find(FormatProperties::VideoFramerate)),
    ))
}

/// The values of a fixed property or of an enum choice; ranges are handled by the callers.
fn choices<T: CanonicalFixedSizedPod + Clone>(
    value: Option<&Value>,
    single: impl Fn(&Value) -> Option<T>,
) -> Vec<T>
where
    ChoiceValue: ChoiceOf<T>,
{
    match value {
        Some(Value::Choice(choice)) => match ChoiceValue::choice(choice) {
            Some(ChoiceEnum::None(v)) => vec![v.clone()],
            Some(ChoiceEnum::Enum {
                default,
                alternatives,
            }) => {
                if alternatives.is_empty() {
                    vec![default.clone()]
                } else {
                    alternatives.clone()
                }
            }
            _ => Vec::new(),
        },
        Some(other) => single(other).into_iter().collect(),
        None => Vec::new(),
    }
}

/// Reads the typed choice out of a [`ChoiceValue`].
trait ChoiceOf<T: CanonicalFixedSizedPod> {
    fn choice(&self) -> Option<&ChoiceEnum<T>>;
}

impl ChoiceOf<Id> for ChoiceValue {
    fn choice(&self) -> Option<&ChoiceEnum<Id>> {
        match self {
            ChoiceValue::Id(Choice(_, choice)) => Some(choice),
            _ => None,
        }
    }
}

impl ChoiceOf<Rectangle> for ChoiceValue {
    fn choice(&self) -> Option<&ChoiceEnum<Rectangle>> {
        match self {
            ChoiceValue::Rectangle(Choice(_, choice)) => Some(choice),
            _ => None,
        }
    }
}

impl ChoiceOf<Fraction> for ChoiceValue {
    fn choice(&self) -> Option<&ChoiceEnum<Fraction>> {
        match self {
            ChoiceValue::Fraction(Choice(_, choice)) => Some(choice),
            _ => None,
        }
    }
}

fn sizes(value: Option<&Value>) -> Vec<(u32, u32)> {
    let range = |min: &Rectangle, max: &Rectangle, step: (u32, u32)| {
        ranges::sizes_in_range((min.width, min.height), (max.width, max.height), step).collect()
    };
    if let Some(Value::Choice(choice)) = value {
        match ChoiceOf::<Rectangle>::choice(choice) {
            Some(ChoiceEnum::Range { min, max, .. }) => return range(min, max, (1, 1)),
            Some(ChoiceEnum::Step { min, max, step, .. }) => {
                return range(min, max, (step.width, step.height));
            }
            _ => {}
        }
    }
    choices(value, |v| match v {
        Value::Rectangle(r) => Some(*r),
        _ => None,
    })
    .into_iter()
    .map(|r| (r.width, r.height))
    .collect()
}

fn rates(value: Option<&Value>) -> Vec<Rate> {
    let rate = |f: &Fraction| Rate {
        num: f.num,
        den: f.denom,
    };
    if let Some(Value::Choice(choice)) = value
        && let Some(ChoiceEnum::Range { min, max, .. } | ChoiceEnum::Step { min, max, .. }) =
            ChoiceOf::<Fraction>::choice(choice)
    {
        return vec![ranges::rate_in_range(rate(min), rate(max), crate::MAX_FPS)];
    }
    choices(value, |v| match v {
        Value::Fraction(f) => Some(*f),
        _ => None,
    })
    .iter()
    .map(rate)
    .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::{ColorMatrix, ColorRange};

    fn view(mapped: &[u8], offset: usize, size: usize, stride: usize) -> PlaneView<'_> {
        PlaneView {
            mapped,
            offset,
            size,
            stride,
        }
    }

    fn nv12_parts<'a>(raw: Raw<'a>) -> (&'a [u8], usize, &'a [u8], usize) {
        match raw {
            Raw::Nv12 {
                y,
                y_stride,
                uv,
                uv_stride,
            } => (y, y_stride, uv, uv_stride),
            Raw::Packed { .. } => panic!("expected NV12"),
        }
    }

    // 8×4 NV12: 32 bytes of Y, then 16 bytes of interleaved UV.
    const W: usize = 8;
    const H: usize = 4;

    #[test]
    fn one_plane_without_a_stride_uses_the_tight_row() {
        let frame = [7u8; W * H * 3 / 2];
        let raw = nv12_raw(view(&frame, 0, frame.len(), 0), None, W, H).unwrap();
        let (y, y_stride, uv, uv_stride) = nv12_parts(raw);
        assert_eq!(
            (y.len(), y_stride, uv.len(), uv_stride),
            (W * H, W, W * H / 2, W)
        );
    }

    #[test]
    fn one_plane_whose_size_covers_only_the_luma_still_gives_the_chroma() {
        let mut frame = [1u8; W * H * 3 / 2];
        frame[W * H..].fill(2);
        let raw = nv12_raw(view(&frame, 0, W * H, W), None, W, H).unwrap();
        let (y, _, uv, uv_stride) = nv12_parts(raw);
        assert_eq!((y.len(), uv.len(), uv_stride), (W * H, W * H / 2, W));
        assert!(uv.iter().all(|&b| b == 2));
    }

    #[test]
    fn a_second_plane_without_a_chunk_size_still_gives_the_chroma() {
        let luma = [1u8; W * H];
        let chroma = [2u8; W * H / 2];
        let raw = nv12_raw(
            view(&luma, 0, luma.len(), W),
            Some(view(&chroma, 0, 0, 0)),
            W,
            H,
        )
        .unwrap();
        let (y, y_stride, uv, uv_stride) = nv12_parts(raw);
        assert_eq!(
            (y.len(), y_stride, uv.len(), uv_stride),
            (W * H, W, W * H / 2, W)
        );
        assert!(uv.iter().all(|&b| b == 2));
    }

    #[test]
    fn a_padded_two_plane_frame_keeps_its_strides() {
        let stride = 16;
        let luma = [1u8; 16 * H];
        let chroma = [2u8; 16 * H / 2];
        let raw = nv12_raw(
            view(&luma, 0, luma.len(), stride),
            Some(view(&chroma, 0, chroma.len(), stride)),
            W,
            H,
        )
        .unwrap();
        let (_, y_stride, uv, uv_stride) = nv12_parts(raw);
        assert_eq!(
            (y_stride, uv_stride, uv.len()),
            (stride, stride, 16 * H / 2)
        );
    }

    #[test]
    fn an_empty_single_plane_is_no_picture() {
        let frame = [0u8; W * H * 3 / 2];
        assert!(nv12_raw(view(&frame, 0, 0, W), None, W, H).is_none());
    }

    fn enum_format(subtype: MediaSubtype, extra: Vec<Property>) -> Vec<u8> {
        let mut properties = vec![
            property(
                FormatProperties::MediaType,
                Value::Id(Id(MediaType::Video.as_raw())),
            ),
            property(
                FormatProperties::MediaSubtype,
                Value::Id(Id(subtype.as_raw())),
            ),
        ];
        properties.extend(extra);
        serialize(Object {
            type_: SpaTypes::ObjectParamFormat.as_raw(),
            id: ParamType::EnumFormat.as_raw(),
            properties,
        })
        .unwrap()
    }

    fn modes(bytes: &[u8]) -> Vec<Mode> {
        modes_of(Pod::from_bytes(bytes).unwrap())
    }

    #[test]
    fn a_v4l2_style_raw_format_lists_its_modes() {
        // What the PipeWire V4L2 plugin offers for a UVC camera: one size, enumerated rates.
        let bytes = enum_format(
            MediaSubtype::Raw,
            vec![
                property(
                    FormatProperties::VideoFormat,
                    Value::Id(Id(VideoFormat::YUY2.as_raw())),
                ),
                property(
                    FormatProperties::VideoSize,
                    Value::Rectangle(Rectangle {
                        width: 1280,
                        height: 720,
                    }),
                ),
                property(
                    FormatProperties::VideoFramerate,
                    Value::Choice(ChoiceValue::Fraction(Choice(
                        spa::utils::ChoiceFlags::empty(),
                        ChoiceEnum::Enum {
                            default: Fraction { num: 10, denom: 1 },
                            alternatives: vec![
                                Fraction { num: 10, denom: 1 },
                                Fraction { num: 5, denom: 1 },
                            ],
                        },
                    ))),
                ),
            ],
        );
        let rate = |num| Rate { num, den: 1 };
        assert_eq!(
            modes(&bytes),
            [10, 5].map(|fps| Mode {
                format: PixelFormat::Yuy2,
                width: 1280,
                height: 720,
                rate: rate(fps),
            })
        );
    }

    #[test]
    fn mjpeg_and_ranges_are_read_and_unknown_formats_skipped() {
        let mjpeg = enum_format(
            MediaSubtype::Mjpg,
            vec![
                property(
                    FormatProperties::VideoSize,
                    Value::Choice(ChoiceValue::Rectangle(Choice(
                        spa::utils::ChoiceFlags::empty(),
                        ChoiceEnum::Range {
                            default: Rectangle {
                                width: 640,
                                height: 480,
                            },
                            min: Rectangle {
                                width: 160,
                                height: 120,
                            },
                            max: Rectangle {
                                width: 1280,
                                height: 720,
                            },
                        },
                    ))),
                ),
                property(
                    FormatProperties::VideoFramerate,
                    Value::Choice(ChoiceValue::Fraction(Choice(
                        spa::utils::ChoiceFlags::empty(),
                        ChoiceEnum::Range {
                            default: Fraction { num: 30, denom: 1 },
                            min: Fraction { num: 1, denom: 1 },
                            max: Fraction { num: 60, denom: 1 },
                        },
                    ))),
                ),
            ],
        );
        let found = modes(&mjpeg);
        assert!(found.iter().all(|m| m.format == PixelFormat::Mjpeg));
        assert!(found.contains(&Mode {
            format: PixelFormat::Mjpeg,
            width: 1280,
            height: 720,
            rate: Rate::fps(30),
        }));

        let rgb = enum_format(
            MediaSubtype::Raw,
            vec![property(
                FormatProperties::VideoFormat,
                Value::Id(Id(VideoFormat::RGB.as_raw())),
            )],
        );
        assert!(modes(&rgb).is_empty());
    }

    /// The preferred value of a fixed property or of a range choice.
    fn preferred<T: CanonicalFixedSizedPod + Clone>(
        object: &Object,
        key: FormatProperties,
        single: impl Fn(&Value) -> Option<T>,
    ) -> Option<T>
    where
        ChoiceValue: ChoiceOf<T>,
    {
        let value = &object
            .properties
            .iter()
            .find(|p| p.key == key.as_raw())?
            .value;
        match value {
            Value::Choice(choice) => match ChoiceValue::choice(choice)? {
                ChoiceEnum::Range { default, .. } => Some(default.clone()),
                _ => None,
            },
            other => single(other),
        }
    }

    /// The mode one offered `EnumFormat` prefers: its format, default size and default rate.
    fn preferred_mode(bytes: &[u8]) -> Mode {
        let Ok((_, Value::Object(object))) = PodDeserializer::deserialize_any_from(bytes) else {
            panic!("not an object");
        };
        assert_eq!(object.id, ParamType::EnumFormat.as_raw());
        assert_eq!(object.type_, SpaTypes::ObjectParamFormat.as_raw());
        let subtype = preferred(&object, FormatProperties::MediaSubtype, |v| match v {
            Value::Id(id) => Some(*id),
            _ => None,
        })
        .unwrap();
        let format = if subtype == Id(MediaSubtype::Mjpg.as_raw()) {
            PixelFormat::Mjpeg
        } else {
            let Id(raw) = preferred(&object, FormatProperties::VideoFormat, |v| match v {
                Value::Id(id) => Some(*id),
                _ => None,
            })
            .unwrap();
            if raw == VideoFormat::NV12.as_raw() {
                PixelFormat::Nv12
            } else if raw == VideoFormat::YUY2.as_raw() {
                PixelFormat::Yuy2
            } else {
                panic!("unreadable format offered")
            }
        };
        let size = preferred(&object, FormatProperties::VideoSize, |v| match v {
            Value::Rectangle(r) => Some(*r),
            _ => None,
        })
        .unwrap();
        let rate = preferred(&object, FormatProperties::VideoFramerate, |v| match v {
            Value::Fraction(f) => Some(*f),
            _ => None,
        })
        .unwrap();
        Mode {
            format,
            width: size.width,
            height: size.height,
            rate: Rate {
                num: rate.num,
                den: rate.denom,
            },
        }
    }

    const REQUESTED: Mode = Mode {
        format: PixelFormat::Yuy2,
        width: 1280,
        height: 720,
        rate: Rate {
            num: 30000,
            den: 1001,
        },
    };

    #[test]
    fn the_requested_mode_is_offered_first_and_preferred() {
        for format in [PixelFormat::Nv12, PixelFormat::Yuy2, PixelFormat::Mjpeg] {
            let mode = Mode {
                format,
                ..REQUESTED
            };
            let offers = offered_formats(mode).unwrap();
            assert_eq!(preferred_mode(&offers[0]), mode);
        }
    }

    #[test]
    fn every_readable_format_is_offered_once_preferring_the_requested_size_and_rate() {
        // A camera another app holds in a different mode must still negotiate something.
        let offers = offered_formats(REQUESTED).unwrap();
        let preferred: Vec<Mode> = offers.iter().map(|o| preferred_mode(o)).collect();
        assert_eq!(
            preferred,
            [PixelFormat::Yuy2, PixelFormat::Nv12, PixelFormat::Mjpeg].map(|format| Mode {
                format,
                ..REQUESTED
            })
        );
    }

    #[test]
    fn the_offers_accept_any_size_and_rate() {
        for offer in offered_formats(REQUESTED).unwrap() {
            let found = modes(&offer);
            assert!(found.iter().any(|m| (m.width, m.height) == (640, 480)));
            assert!(found.iter().any(|m| (m.width, m.height) == (320, 240)));
        }
    }

    #[test]
    fn the_negotiated_format_wins_over_the_requested_mode() {
        // The log of issue: NV12 1280x720 asked for, YUYV 640x480 delivered.
        let negotiated = enum_format(
            MediaSubtype::Raw,
            vec![
                property(
                    FormatProperties::VideoFormat,
                    Value::Id(Id(VideoFormat::YUY2.as_raw())),
                ),
                property(
                    FormatProperties::VideoSize,
                    Value::Rectangle(Rectangle {
                        width: 640,
                        height: 480,
                    }),
                ),
                property(
                    FormatProperties::VideoFramerate,
                    Value::Fraction(Fraction { num: 30, denom: 1 }),
                ),
            ],
        );
        let requested = Mode {
            format: PixelFormat::Nv12,
            width: 1280,
            height: 720,
            rate: Rate { num: 30, den: 1 },
        };
        let mode = negotiated_mode(Pod::from_bytes(&negotiated).unwrap(), requested).unwrap();
        assert_eq!(
            mode,
            Mode {
                format: PixelFormat::Yuy2,
                width: 640,
                height: 480,
                rate: Rate { num: 30, den: 1 },
            }
        );
    }

    #[test]
    fn a_negotiated_format_without_a_frame_rate_keeps_the_requested_rate() {
        let negotiated = enum_format(
            MediaSubtype::Raw,
            vec![
                property(
                    FormatProperties::VideoFormat,
                    Value::Id(Id(VideoFormat::NV12.as_raw())),
                ),
                property(
                    FormatProperties::VideoSize,
                    Value::Rectangle(Rectangle {
                        width: 1280,
                        height: 720,
                    }),
                ),
            ],
        );
        let requested = Mode {
            format: PixelFormat::Nv12,
            width: 1280,
            height: 720,
            rate: Rate { num: 30, den: 1 },
        };
        let mode = negotiated_mode(Pod::from_bytes(&negotiated).unwrap(), requested);
        assert_eq!(mode, Some(requested));
    }

    #[test]
    fn an_unusable_negotiated_format_gives_no_mode() {
        let negotiated = enum_format(
            MediaSubtype::Raw,
            vec![property(
                FormatProperties::VideoFormat,
                Value::Id(Id(VideoFormat::RGB.as_raw())),
            )],
        );
        let requested = Mode {
            format: PixelFormat::Nv12,
            width: 1280,
            height: 720,
            rate: Rate { num: 30, den: 1 },
        };
        assert_eq!(
            negotiated_mode(Pod::from_bytes(&negotiated).unwrap(), requested),
            None
        );
    }

    #[test]
    fn the_negotiated_colorimetry_becomes_the_encoding() {
        let negotiated = enum_format(
            MediaSubtype::Raw,
            vec![
                property(
                    FormatProperties::VideoFormat,
                    Value::Id(Id(VideoFormat::NV12.as_raw())),
                ),
                property(
                    FormatProperties::VideoColorMatrix,
                    Value::Id(Id(spa::sys::SPA_VIDEO_COLOR_MATRIX_BT709)),
                ),
                property(
                    FormatProperties::VideoColorRange,
                    Value::Id(Id(spa::sys::SPA_VIDEO_COLOR_RANGE_0_255)),
                ),
            ],
        );
        assert_eq!(
            negotiated_encoding(Pod::from_bytes(&negotiated).unwrap()),
            ColorEncoding {
                matrix: ColorMatrix::Bt709,
                range: ColorRange::Full,
            }
        );
    }

    #[test]
    fn a_format_without_colorimetry_stays_bt601_limited() {
        let negotiated = enum_format(
            MediaSubtype::Raw,
            vec![property(
                FormatProperties::VideoFormat,
                Value::Id(Id(VideoFormat::YUY2.as_raw())),
            )],
        );
        assert_eq!(
            negotiated_encoding(Pod::from_bytes(&negotiated).unwrap()),
            ColorEncoding::default()
        );
        assert_eq!(
            negotiated_encoding(Pod::from_bytes(&[0; 8]).unwrap()),
            ColorEncoding::default(),
            "not an object"
        );
    }

    fn mode(format: PixelFormat, width: u32, height: u32) -> Mode {
        Mode {
            format,
            width,
            height,
            rate: Rate::fps(30),
        }
    }

    struct Ends(mpsc::Sender<CameraError>);

    impl FrameSink for Ends {
        fn frame(&mut self, _: crate::CameraFrame) {}
        fn ended(&mut self, reason: CameraError) {
            let _ = self.0.send(reason);
        }
    }

    fn pump_for(requested: Mode) -> (Pump, mpsc::Receiver<CameraError>) {
        let (tx, rx) = mpsc::channel();
        let geometry = Geometry::new(requested.width, requested.height, 1280, 720).unwrap();
        (Pump::new(requested, geometry, Box::new(Ends(tx))), rx)
    }

    fn negotiated(format: VideoFormat, width: u32, height: u32) -> Vec<u8> {
        enum_format(
            MediaSubtype::Raw,
            vec![
                property(
                    FormatProperties::VideoFormat,
                    Value::Id(Id(format.as_raw())),
                ),
                property(
                    FormatProperties::VideoSize,
                    Value::Rectangle(Rectangle { width, height }),
                ),
                property(
                    FormatProperties::VideoFramerate,
                    Value::Fraction(Fraction { num: 30, denom: 1 }),
                ),
            ],
        )
    }

    #[test]
    fn a_different_negotiated_mode_is_adopted_by_the_pump() {
        let requested = mode(PixelFormat::Nv12, 1280, 720);
        let (mut pump, rx) = pump_for(requested);
        let bytes = negotiated(VideoFormat::YUY2, 640, 480);
        assert!(adopt(
            &mut pump,
            Pod::from_bytes(&bytes).unwrap(),
            requested,
            (1280, 720)
        ));
        assert_eq!(pump.mode(), mode(PixelFormat::Yuy2, 640, 480));
        assert!(rx.try_recv().is_err(), "the session goes on");
    }

    #[test]
    fn the_requested_mode_stays_when_the_camera_delivers_it() {
        let requested = mode(PixelFormat::Nv12, 1280, 720);
        let (mut pump, rx) = pump_for(requested);
        let bytes = negotiated(VideoFormat::NV12, 1280, 720);
        assert!(adopt(
            &mut pump,
            Pod::from_bytes(&bytes).unwrap(),
            requested,
            (1280, 720)
        ));
        assert_eq!(pump.mode(), requested);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn an_unreadable_negotiated_format_ends_the_session() {
        let requested = mode(PixelFormat::Nv12, 1280, 720);
        let (mut pump, rx) = pump_for(requested);
        let bytes = negotiated(VideoFormat::RGB, 1280, 720);
        assert!(!adopt(
            &mut pump,
            Pod::from_bytes(&bytes).unwrap(),
            requested,
            (1280, 720)
        ));
        assert_eq!(
            rx.try_recv().unwrap(),
            CameraError::Backend("the camera offers no usable picture format".to_owned())
        );
        assert!(pump.ended());
    }

    #[test]
    fn a_negotiated_picture_too_small_for_a_frame_ends_the_session() {
        let requested = mode(PixelFormat::Nv12, 1280, 720);
        let (mut pump, rx) = pump_for(requested);
        let bytes = negotiated(VideoFormat::NV12, 2, 2);
        assert!(!adopt(
            &mut pump,
            Pod::from_bytes(&bytes).unwrap(),
            requested,
            (1280, 720)
        ));
        assert_eq!(
            rx.try_recv().unwrap(),
            CameraError::Backend("the camera picture is too small".to_owned())
        );
    }

    #[test]
    fn the_stream_only_takes_plain_shared_memory_buffers() {
        let bytes = buffers().unwrap();
        let (_, Value::Object(object)) =
            PodDeserializer::deserialize_any_from(Pod::from_bytes(&bytes).unwrap().as_bytes())
                .unwrap()
        else {
            panic!("buffers is an object");
        };
        assert_eq!(object.id, ParamType::Buffers.as_raw());
        let [property] = object.properties.as_slice() else {
            panic!("one property");
        };
        assert_eq!(property.key, spa::sys::SPA_PARAM_BUFFERS_dataType);
        let wanted = (1 << spa::buffer::DataType::MemPtr.as_raw())
            | (1 << spa::buffer::DataType::MemFd.as_raw());
        let Value::Choice(ChoiceValue::Int(Choice(_, ChoiceEnum::Flags { default, .. }))) =
            &property.value
        else {
            panic!("a flags choice");
        };
        assert_eq!(*default, wanted);
    }

    fn range<T: CanonicalFixedSizedPod>(
        make: impl Fn(ChoiceEnum<T>) -> ChoiceValue,
        choice: ChoiceEnum<T>,
    ) -> Value {
        Value::Choice(make(choice))
    }

    fn rect(width: u32, height: u32) -> Rectangle {
        Rectangle { width, height }
    }

    fn frac(num: u32, denom: u32) -> Fraction {
        Fraction { num, denom }
    }

    #[test]
    fn size_ranges_and_steps_list_the_common_sizes_inside_them() {
        let make = |c| ChoiceValue::Rectangle(Choice(spa::utils::ChoiceFlags::empty(), c));
        let continuous = range(
            make,
            ChoiceEnum::Range {
                default: rect(640, 480),
                min: rect(320, 240),
                max: rect(1280, 720),
            },
        );
        let sizes_found = sizes(Some(&continuous));
        assert!(sizes_found.contains(&(1280, 720)) && sizes_found.contains(&(640, 480)));
        let stepped = range(
            make,
            ChoiceEnum::Step {
                default: rect(640, 480),
                min: rect(320, 240),
                max: rect(1280, 720),
                step: rect(320, 240),
            },
        );
        let sizes_found = sizes(Some(&stepped));
        assert!(sizes_found.contains(&(640, 480)));
        assert!(!sizes_found.contains(&(960, 540)), "off the 320x240 grid");
    }

    #[test]
    fn size_choices_and_single_values_list_exactly_what_is_offered() {
        let make = |c| ChoiceValue::Rectangle(Choice(spa::utils::ChoiceFlags::empty(), c));
        let list = range(
            make,
            ChoiceEnum::Enum {
                default: rect(640, 480),
                alternatives: vec![rect(640, 480), rect(1280, 720)],
            },
        );
        assert_eq!(sizes(Some(&list)), vec![(640, 480), (1280, 720)]);
        assert_eq!(
            sizes(Some(&Value::Rectangle(rect(800, 600)))),
            vec![(800, 600)]
        );
        assert!(sizes(Some(&Value::Int(3))).is_empty(), "not a size");
        assert!(sizes(None).is_empty());
        // An id choice where a size choice belongs is no size list.
        let wrong = Value::Choice(ChoiceValue::Id(Choice(
            spa::utils::ChoiceFlags::empty(),
            ChoiceEnum::Range {
                default: Id(1),
                min: Id(0),
                max: Id(2),
            },
        )));
        assert!(sizes(Some(&wrong)).is_empty());
    }

    #[test]
    fn rate_ranges_pick_one_rate_and_choices_list_all() {
        let make = |c| ChoiceValue::Fraction(Choice(spa::utils::ChoiceFlags::empty(), c));
        let continuous = range(
            make,
            ChoiceEnum::Range {
                default: frac(30, 1),
                min: frac(1, 1),
                max: frac(60, 1),
            },
        );
        assert_eq!(
            rates(Some(&continuous)),
            vec![Rate::fps(crate::MAX_FPS.min(60))]
        );
        let stepped = range(
            make,
            ChoiceEnum::Step {
                default: frac(10, 1),
                min: frac(1, 1),
                max: frac(15, 1),
                step: frac(1, 1),
            },
        );
        assert_eq!(rates(Some(&stepped)), vec![Rate::fps(15)]);
        let list = range(
            make,
            ChoiceEnum::Enum {
                default: frac(30, 1),
                alternatives: vec![frac(15, 1), frac(30, 1)],
            },
        );
        assert_eq!(rates(Some(&list)), vec![Rate::fps(15), Rate::fps(30)]);
        let only_default = range(
            make,
            ChoiceEnum::Enum {
                default: frac(24, 1),
                alternatives: vec![],
            },
        );
        assert_eq!(rates(Some(&only_default)), vec![Rate::fps(24)]);
        let fixed = range(make, ChoiceEnum::None(frac(25, 1)));
        assert_eq!(rates(Some(&fixed)), vec![Rate::fps(25)]);
        assert_eq!(
            rates(Some(&Value::Fraction(frac(20, 1)))),
            vec![Rate::fps(20)]
        );
        assert!(rates(Some(&Value::Int(1))).is_empty());
        assert!(rates(None).is_empty());
    }

    #[test]
    fn a_plane_with_nothing_filled_is_no_picture_for_packed_formats() {
        let mapped = [0u8; 16];
        assert!(packed_raw(&view(&mapped, 0, 0, 0), 4).is_none());
        match packed_raw(&view(&mapped, 2, 8, 0), 4).unwrap() {
            Raw::Packed { data, stride } => {
                assert_eq!(data.len(), 8);
                assert_eq!(
                    stride, 8,
                    "a missing stride falls back to two bytes a pixel"
                );
            }
            Raw::Nv12 { .. } => panic!("packed"),
        }
        match packed_raw(&view(&mapped, 0, 16, 12), 4).unwrap() {
            Raw::Packed { stride, .. } => assert_eq!(stride, 12),
            Raw::Nv12 { .. } => panic!("packed"),
        }
    }

    #[test]
    fn camera_nodes_are_recognised_by_their_role_and_named_from_their_properties() {
        assert!(is_camera(Some("Camera")));
        assert!(!is_camera(Some("Screen")));
        assert!(!is_camera(None));
        let props = |pairs: &'static [(&'static str, &'static str)]| {
            move |key: &str| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
        };
        assert_eq!(
            identity(props(&[
                ("node.name", "v4l2_input.pci-1"),
                ("object.path", "v4l2:/dev/video0"),
                ("node.description", "Webcam"),
                ("node.nick", "cam"),
            ])),
            ("v4l2_input.pci-1", "Webcam".to_owned())
        );
        assert_eq!(
            identity(props(&[
                ("object.path", "v4l2:/dev/video0"),
                ("node.nick", "cam")
            ])),
            ("v4l2:/dev/video0", "cam".to_owned())
        );
        assert_eq!(identity(props(&[])), ("", "Camera".to_owned()));
    }

    #[test]
    fn a_mode_and_crop_are_planned_or_the_camera_is_refused() {
        let request = CaptureRequest::default();
        let modes = [mode(PixelFormat::Nv12, 1280, 720)];
        let (chosen, geometry) = plan(&modes, &request).unwrap();
        assert_eq!(chosen, modes[0]);
        assert_eq!((geometry.width, geometry.height), (1280, 720));
        assert_eq!(
            plan(&[], &request).unwrap_err(),
            CameraError::Backend("the camera offers no usable picture format".to_owned())
        );
    }

    #[test]
    fn a_failed_or_disconnected_stream_ends_the_session() {
        assert_eq!(
            stream_end(&StreamState::Error("x".to_owned())),
            Some(CameraError::Backend("the camera stream failed".to_owned()))
        );
        assert_eq!(
            stream_end(&StreamState::Unconnected),
            Some(CameraError::DeviceGone)
        );
        assert_eq!(stream_end(&StreamState::Paused), None);
        assert_eq!(stream_end(&StreamState::Streaming), None);
    }

    #[test]
    fn a_declined_access_request_is_a_permission_problem() {
        assert_eq!(
            access_error(ashpd::Error::Response(ResponseError::Cancelled)),
            CameraError::PermissionDenied
        );
        assert_eq!(
            access_error(ashpd::Error::Portal(ashpd::PortalError::NotAllowed(
                "no".to_owned()
            ))),
            CameraError::PermissionDenied
        );
        assert!(matches!(
            access_error(ashpd::Error::NoResponse),
            CameraError::Backend(m) if m.starts_with("camera portal: ")
        ));
    }

    #[test]
    fn portal_calls_return_their_result_or_nothing_when_unanswered() {
        assert_eq!(portal_call(async { 7 }, Duration::from_secs(5)), Some(7));
        assert_eq!(
            portal_call(std::future::pending::<u8>(), Duration::from_millis(20)),
            None
        );
    }

    fn listed(node: u32, key: &str, name: &str) -> Listed {
        Listed {
            node,
            id: DeviceId::from_os_key(BACKEND, key),
            name: name.to_owned(),
        }
    }

    fn connection(
        cameras: Vec<Listed>,
        hotplug: HotplugSlot,
    ) -> (Connection, pw::channel::Receiver<Command>) {
        let (commands, receiver) = pw::channel::channel();
        let shared = Arc::new(Shared {
            cameras: Mutex::new(cameras),
            hotplug,
            alive: AtomicBool::new(true),
        });
        (
            Connection {
                shared,
                commands,
                thread: None,
            },
            receiver,
        )
    }

    #[test]
    fn the_connection_lists_its_cameras_and_knows_when_the_loop_ended() {
        let slot: HotplugSlot = Arc::new(Mutex::new(None));
        let (connection, _commands) = connection(
            vec![listed(3, "a", "First"), listed(4, "b", "Second")],
            slot,
        );
        let devices = connection.devices();
        assert_eq!(devices.len(), 2);
        assert_eq!(
            (devices[0].name.as_str(), devices[0].is_default),
            ("First", true)
        );
        assert!(!devices[1].is_default);
        assert!(connection.alive());
        connection.shared.alive.store(false, Ordering::Release);
        assert!(!connection.alive());
    }

    #[test]
    fn opening_an_unknown_camera_fails() {
        let slot: HotplugSlot = Arc::new(Mutex::new(None));
        let (connection, _commands) = connection(vec![listed(3, "a", "First")], slot);
        let (tx, _rx) = mpsc::channel();
        let unknown = DeviceId::from_os_key(BACKEND, "missing");
        assert_eq!(
            connection
                .capture(
                    &unknown,
                    CaptureRequest::default(),
                    Box::new(Ends(tx.clone()))
                )
                .err(),
            Some(CameraError::NoCamera)
        );
    }

    #[test]
    fn a_watcher_hears_about_changes_only_while_one_is_registered() {
        let slot: HotplugSlot = Arc::new(Mutex::new(None));
        let (connection, _commands) = connection(Vec::new(), Arc::clone(&slot));
        connection.shared.notify();
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = Arc::clone(&count);
        *slot.lock().unwrap() = Some(Arc::new(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        }));
        connection.shared.notify();
        connection.shared.notify();
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }

    type TestState = LoopState<(), ()>;

    fn node(id: u32, modes: Vec<Mode>) -> Node<()> {
        Node {
            id,
            _handles: (),
            modes: Rc::new(RefCell::new(modes)),
        }
    }

    fn open_request(node: u32) -> (OpenRequest, mpsc::Receiver<Result<(), CameraError>>) {
        let (reply, reply_rx) = mpsc::channel();
        let (ends, _) = mpsc::channel();
        (
            OpenRequest {
                node,
                request: CaptureRequest::default(),
                sink: Box::new(Ends(ends)),
                reply,
            },
            reply_rx,
        )
    }

    fn active(node: u32, requested: Mode) -> (Active<()>, mpsc::Receiver<CameraError>) {
        let (pump, ends) = pump_for(requested);
        (
            Active {
                node,
                pump: Rc::new(RefCell::new(pump)),
                _handles: (),
            },
            ends,
        )
    }

    #[test]
    fn nodes_are_listed_in_the_order_they_appear_and_forgotten_when_removed() {
        let mut state = TestState::default();
        state.add_node(node(3, Vec::new()), "cam-a", "First".to_owned());
        state.add_node(node(4, Vec::new()), "cam-b", "Second".to_owned());
        assert_eq!(
            state.listed.iter().map(|l| l.node).collect::<Vec<_>>(),
            [3, 4]
        );
        assert_eq!(state.listed[1].id, DeviceId::from_os_key(BACKEND, "cam-b"));
        assert_eq!(state.listed[1].name, "Second");

        assert!(state.remove_node(9).is_none());
        let removed = state.remove_node(3).unwrap();
        assert!(removed.is_none());
        assert_eq!(state.nodes.len(), 1);
        assert_eq!(state.listed[0].node, 4);
    }

    #[test]
    fn removing_the_node_under_the_stream_hands_the_stream_back() {
        let mut state = TestState::default();
        state.add_node(node(3, Vec::new()), "a", "A".to_owned());
        state.add_node(node(4, Vec::new()), "b", "B".to_owned());
        let (stream, ends) = active(3, mode(PixelFormat::Nv12, 1280, 720));
        state.active = Some(stream);

        // Another camera going away leaves the stream alone.
        assert!(state.remove_node(4).unwrap().is_none());
        assert!(state.active.is_some());

        let gone = state.remove_node(3).unwrap().unwrap();
        assert!(state.active.is_none());
        gone.end(CameraError::DeviceGone);
        assert_eq!(ends.try_recv().unwrap(), CameraError::DeviceGone);
    }

    #[test]
    fn stopping_a_stream_does_not_tell_the_sink() {
        let (stream, ends) = active(3, mode(PixelFormat::Nv12, 1280, 720));
        stream.stop();
        assert!(ends.try_recv().is_err());
    }

    #[test]
    fn only_one_stream_or_waiting_request_at_a_time() {
        let mut state = TestState::default();
        assert!(!state.is_busy());
        let (open, _reply) = open_request(3);
        state.wait_for_formats(7, open);
        assert!(state.is_busy());
        assert!(state.close().is_none());
        assert!(!state.is_busy());

        state.active = Some(active(3, mode(PixelFormat::Nv12, 1280, 720)).0);
        assert!(state.is_busy());
        assert!(state.close().is_some());
        assert!(!state.is_busy());
    }

    #[test]
    fn the_first_sync_means_the_node_list_is_complete_and_the_matching_sync_starts_the_request() {
        let mut state = TestState {
            initial: Some(1),
            ..TestState::default()
        };
        let (open, _reply) = open_request(3);
        state.wait_for_formats(2, open);

        let other = state.synced(5);
        assert!(!other.ready && other.start.is_none());
        let first = state.synced(1);
        assert!(first.ready && first.start.is_none());
        assert_eq!(state.initial, None);
        // The first sync is reported once.
        assert!(!state.synced(1).ready);

        let started = state.synced(2);
        assert_eq!(started.start.map(|open| open.node), Some(3));
        assert!(state.pending.is_none());
        assert!(state.synced(2).start.is_none());
    }

    #[test]
    fn a_node_reports_the_formats_it_offered_so_far() {
        let mut state = TestState::default();
        let offered = vec![mode(PixelFormat::Yuy2, 640, 480)];
        state.add_node(node(3, offered.clone()), "a", "A".to_owned());
        assert_eq!(state.modes_of_node(3), Some(offered));
        assert_eq!(state.modes_of_node(4), None);
    }

    #[test]
    fn a_stream_is_planned_from_the_formats_of_its_node() {
        let mut state = TestState::default();
        state.add_node(
            node(3, vec![mode(PixelFormat::Nv12, 1280, 720)]),
            "a",
            "A".to_owned(),
        );
        state.add_node(node(4, Vec::new()), "b", "B".to_owned());
        let request = CaptureRequest::default();
        let (chosen, _) = plan_node(&state, 3, &request).unwrap();
        assert_eq!(chosen, mode(PixelFormat::Nv12, 1280, 720));
        assert_eq!(
            plan_node(&state, 9, &request).unwrap_err(),
            CameraError::NoCamera
        );
        assert_eq!(
            plan_node(&state, 4, &request).unwrap_err(),
            CameraError::Backend("the camera offers no usable picture format".to_owned())
        );
    }

    #[test]
    fn a_started_stream_becomes_active_and_a_failed_one_stops_its_pump() {
        let requested = mode(PixelFormat::Nv12, 1280, 720);
        let mut state = TestState::default();
        let (pump, ends) = pump_for(requested);
        let pump = Rc::new(RefCell::new(pump));
        assert_eq!(settle(&mut state, 3, Rc::clone(&pump), Ok(())), Ok(()));
        assert_eq!(state.active.as_ref().map(|a| a.node), Some(3));
        assert!(ends.try_recv().is_err());

        let (pump, _ends) = pump_for(requested);
        let pump = Rc::new(RefCell::new(pump));
        let mut idle = TestState::default();
        assert_eq!(
            settle(&mut idle, 3, Rc::clone(&pump), Err("no pipe".to_owned())),
            Err(CameraError::Backend("camera stream: no pipe".to_owned()))
        );
        assert!(idle.active.is_none());
        assert!(pump.borrow().ended());
    }

    #[test]
    fn the_reply_to_an_open_request_is_awaited_with_a_deadline() {
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(())).unwrap();
        assert_eq!(await_start(&rx, Duration::from_secs(5)), Ok(()));
        tx.send(Err(CameraError::NoCamera)).unwrap();
        assert_eq!(
            await_start(&rx, Duration::from_secs(5)),
            Err(CameraError::NoCamera)
        );
        assert_eq!(
            await_start(&rx, Duration::from_millis(10)),
            Err(CameraError::Backend(
                "the camera stream did not start".to_owned()
            ))
        );
    }

    #[test]
    fn a_loop_that_returned_marks_the_connection_dead_and_wakes_the_watcher() {
        let slot: HotplugSlot = Arc::new(Mutex::new(None));
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = Arc::clone(&count);
        *slot.lock().unwrap() = Some(Arc::new(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        }));
        for result in [Ok(()), Err(pw::Error::CreationFailed)] {
            let (connection, _commands) = connection(Vec::new(), Arc::clone(&slot));
            loop_ended(&connection.shared, result);
            assert!(!connection.alive());
        }
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn the_device_list_marks_the_first_camera_as_default_and_finds_nodes_by_id() {
        let slot: HotplugSlot = Arc::new(Mutex::new(None));
        let (connection, _commands) = connection(
            vec![listed(3, "a", "First"), listed(4, "b", "Second")],
            slot,
        );
        assert_eq!(
            connection
                .shared
                .node_of(&DeviceId::from_os_key(BACKEND, "b")),
            Some(4)
        );
        assert_eq!(
            connection
                .shared
                .node_of(&DeviceId::from_os_key(BACKEND, "c")),
            None
        );
        assert!(device_list(&[]).is_empty());
    }

    #[test]
    fn plane_chunks_become_views_and_unset_strides_count_as_zero() {
        let bytes = [1u8, 2, 3, 4];
        assert!(plane_view(&[], 0, 0, 0).is_none());
        let view = plane_view(&bytes, 1, 2, 8).unwrap();
        assert_eq!((view.offset, view.size, view.stride), (1, 2, 8));
        assert_eq!(view.filled(), &[2, 3]);
        assert_eq!(plane_view(&bytes, 0, 4, -1).unwrap().stride, 0);
    }

    #[test]
    fn a_picture_is_read_as_its_format_lays_it_out() {
        let bytes = [0u8; 24];
        let nv12 = mode(PixelFormat::Nv12, 4, 4);
        match picture(
            nv12,
            view(&bytes[..16], 0, 16, 4),
            Some(view(&bytes[16..], 0, 8, 4)),
        )
        .unwrap()
        {
            Raw::Nv12 { y, uv, .. } => assert_eq!((y.len(), uv.len()), (16, 8)),
            Raw::Packed { .. } => panic!("NV12 must stay planar"),
        }
        for format in [PixelFormat::Yuy2, PixelFormat::Mjpeg] {
            match picture(mode(format, 4, 4), view(&bytes, 0, 24, 0), None).unwrap() {
                Raw::Packed { data, stride } => assert_eq!((data.len(), stride), (24, 8)),
                Raw::Nv12 { .. } => panic!("packed formats stay packed"),
            }
            assert!(picture(mode(format, 4, 4), view(&bytes, 0, 0, 0), None).is_none());
        }
    }

    struct Frames(mpsc::Sender<(u32, u32)>);

    impl FrameSink for Frames {
        fn frame(&mut self, frame: crate::CameraFrame) {
            let _ = self.0.send((frame.width, frame.height));
        }
        fn ended(&mut self, _: CameraError) {}
    }

    fn shared_with(cameras: Vec<Listed>) -> (Shared, Arc<std::sync::atomic::AtomicUsize>) {
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = Arc::clone(&count);
        let slot: HotplugSlot = Arc::new(Mutex::new(Some(Arc::new(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        }))));
        let shared = Shared {
            cameras: Mutex::new(cameras),
            hotplug: slot,
            alive: AtomicBool::new(true),
        };
        (shared, count)
    }

    #[test]
    fn a_vanished_node_leaves_the_list_ends_its_stream_and_wakes_the_watcher() {
        let state = RefCell::new(TestState::default());
        let (shared, woken) = shared_with(Vec::new());
        {
            let mut state = state.borrow_mut();
            state.add_node(node(3, Vec::new()), "a", "A".to_owned());
            state.add_node(node(4, Vec::new()), "b", "B".to_owned());
            publish(&shared, &state.listed);
        }
        let (stream, ends) = active(3, mode(PixelFormat::Nv12, 1280, 720));
        state.borrow_mut().active = Some(stream);

        node_gone(&state, &shared, 9);
        assert_eq!(woken.load(Ordering::SeqCst), 0);
        assert_eq!(shared.devices().len(), 2);

        node_gone(&state, &shared, 3);
        assert_eq!(woken.load(Ordering::SeqCst), 1);
        assert_eq!(shared.devices().len(), 1);
        assert_eq!(ends.try_recv().unwrap(), CameraError::DeviceGone);
        assert!(state.borrow().active.is_none());
    }

    #[test]
    fn a_sync_reports_the_first_node_list_and_starts_the_waiting_request() {
        let state = RefCell::new(TestState::default());
        state.borrow_mut().initial = Some(1);
        let (open, _reply) = open_request(3);
        state.borrow_mut().wait_for_formats(2, open);
        let (ready, ready_rx) = mpsc::channel();
        let started = std::cell::Cell::new(None);

        on_sync(&state, &ready, 7, |open| started.set(Some(open.node)));
        assert!(ready_rx.try_recv().is_err() && started.get().is_none());
        on_sync(&state, &ready, 1, |open| started.set(Some(open.node)));
        assert!(ready_rx.try_recv().is_ok() && started.get().is_none());
        on_sync(&state, &ready, 2, |open| started.set(Some(open.node)));
        assert_eq!(started.get(), Some(3));
    }

    #[test]
    fn an_open_command_waits_for_the_formats_unless_the_camera_is_busy() {
        let state = RefCell::new(TestState::default());
        let (open, reply) = open_request(3);
        on_command(&state, Command::Open(open), || Ok::<_, String>(11), || ());
        assert_eq!(state.borrow().pending.as_ref().map(|p| p.seq), Some(11));
        assert!(reply.try_recv().is_err());

        let (second, second_reply) = open_request(3);
        on_command(&state, Command::Open(second), || Ok::<_, String>(12), || ());
        assert_eq!(
            second_reply.try_recv().unwrap(),
            Err(CameraError::Backend("the camera is already on".to_owned()))
        );
        assert_eq!(state.borrow().pending.as_ref().map(|p| p.seq), Some(11));
    }

    #[test]
    fn an_open_command_fails_when_the_core_cannot_sync() {
        let state = RefCell::new(TestState::default());
        let (open, reply) = open_request(3);
        on_command(
            &state,
            Command::Open(open),
            || Err::<i32, _>("closed"),
            || (),
        );
        assert_eq!(
            reply.try_recv().unwrap(),
            Err(CameraError::Backend("camera PipeWire: closed".to_owned()))
        );
        assert!(!state.borrow().is_busy());
    }

    #[test]
    fn a_close_command_stops_the_stream_silently_and_confirms() {
        let state = RefCell::new(TestState::default());
        let (stream, ends) = active(3, mode(PixelFormat::Nv12, 1280, 720));
        state.borrow_mut().active = Some(stream);
        let (done, done_rx) = mpsc::channel();
        on_command(&state, Command::Close(done), || Ok::<_, String>(0), || ());
        assert!(done_rx.try_recv().is_ok());
        assert!(!state.borrow().is_busy());
        assert!(ends.try_recv().is_err());
    }

    #[test]
    fn a_quit_command_ends_the_loop() {
        let state = RefCell::new(TestState::default());
        let quit = std::cell::Cell::new(false);
        on_command(
            &state,
            Command::Quit,
            || Ok::<_, String>(0),
            || quit.set(true),
        );
        assert!(quit.get());
    }

    #[test]
    fn a_readable_format_is_answered_with_the_buffer_parameter_and_others_are_not() {
        let requested = mode(PixelFormat::Nv12, 1280, 720);
        let (mut pump, ends) = pump_for(requested);
        let bytes = negotiated(VideoFormat::NV12, 1280, 720);
        let pod = Pod::from_bytes(&bytes).unwrap();
        let format = ParamType::Format.as_raw();

        assert!(format_changed(&mut pump, format, Some(pod), requested, (1280, 720)).is_some());
        // Other parameters and a cleared format change nothing.
        assert!(
            format_changed(
                &mut pump,
                ParamType::Props.as_raw(),
                Some(pod),
                requested,
                (1280, 720)
            )
            .is_none()
        );
        assert!(format_changed(&mut pump, format, None, requested, (1280, 720)).is_none());
        assert!(!pump.ended());

        let rgb = negotiated(VideoFormat::RGB, 1280, 720);
        let rgb = Pod::from_bytes(&rgb).unwrap();
        assert!(format_changed(&mut pump, format, Some(rgb), requested, (1280, 720)).is_none());
        assert!(ends.try_recv().is_ok());
    }

    #[test]
    fn a_buffer_with_a_picture_reaches_the_sink_and_one_without_is_dropped() {
        let requested = mode(PixelFormat::Nv12, 1280, 720);
        let geometry = Geometry::new(1280, 720, 1280, 720).unwrap();
        let (tx, frames) = mpsc::channel();
        let pump = RefCell::new(Pump::new(requested, geometry, Box::new(Frames(tx))));
        let luma = vec![16u8; 1280 * 720];
        let chroma = vec![128u8; 1280 * 360];

        deliver(&pump, None, None);
        deliver(
            &pump,
            Some(view(&luma, 0, luma.len(), 1280)),
            Some(view(&chroma, 0, chroma.len(), 1280)),
        );
        assert_eq!(frames.try_recv().unwrap(), (1280, 720));
        // A packed plane with nothing filled is no picture for the YUYV mode either.
        assert!(frames.try_recv().is_err());
        pump.borrow_mut().renegotiate(
            mode(PixelFormat::Yuy2, 1280, 720),
            Geometry::new(1280, 720, 1280, 720).unwrap(),
        );
        deliver(&pump, Some(view(&luma, 0, 0, 0)), None);
        assert!(frames.try_recv().is_err());
    }

    /// A connection whose PipeWire thread answers every open request with `answer`.
    fn looped(answer: Result<(), CameraError>) -> (Connection, Arc<AtomicBool>) {
        let (commands, receiver) = pw::channel::channel::<Command>();
        let slot: HotplugSlot = Arc::new(Mutex::new(None));
        let shared = Arc::new(Shared {
            cameras: Mutex::new(vec![listed(3, "a", "First")]),
            hotplug: slot,
            alive: AtomicBool::new(true),
        });
        let closed = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&closed);
        let thread = std::thread::spawn(move || {
            pw::init();
            let mainloop = pw::main_loop::MainLoopRc::new(None).unwrap();
            let _attached = receiver.attach(mainloop.loop_(), {
                let mainloop = mainloop.clone();
                move |command| match command {
                    Command::Open(open) => {
                        let _ = open.reply.send(answer.clone());
                    }
                    Command::Close(done) => {
                        seen.store(true, Ordering::SeqCst);
                        let _ = done.send(());
                    }
                    Command::Quit => mainloop.quit(),
                }
            });
            mainloop.run();
        });
        (
            Connection {
                shared,
                commands,
                thread: Some(thread),
            },
            closed,
        )
    }

    #[test]
    fn a_started_stream_gives_a_session_that_closes_it_when_dropped() {
        let (connection, closed) = looped(Ok(()));
        let (tx, _rx) = mpsc::channel();
        let session = connection
            .capture(
                &DeviceId::from_os_key(BACKEND, "a"),
                CaptureRequest::default(),
                Box::new(Ends(tx)),
            )
            .unwrap();
        assert!(!closed.load(Ordering::SeqCst));
        drop(session);
        assert!(closed.load(Ordering::SeqCst));
        // Dropping the connection quits the loop and joins its thread.
        drop(connection);
    }

    #[test]
    fn a_refused_stream_start_reaches_the_caller_without_a_session() {
        let (connection, closed) = looped(Err(CameraError::DeviceGone));
        let (tx, _rx) = mpsc::channel();
        let result = connection.capture(
            &DeviceId::from_os_key(BACKEND, "a"),
            CaptureRequest::default(),
            Box::new(Ends(tx)),
        );
        assert_eq!(result.err(), Some(CameraError::DeviceGone));
        // The unused session still closes whatever may have started.
        assert!(closed.load(Ordering::SeqCst));
    }

    #[test]
    fn a_new_node_is_listed_and_announced_only_after_the_first_list_was_reported() {
        let state = RefCell::new(TestState::default());
        let (shared, woken) = shared_with(Vec::new());
        state.borrow_mut().initial = Some(1);
        node_added(
            &state,
            &shared,
            node(3, Vec::new()),
            "a",
            "First".to_owned(),
        );
        assert_eq!(shared.devices().len(), 1);
        assert_eq!(woken.load(Ordering::SeqCst), 0);

        state.borrow_mut().initial = None;
        node_added(
            &state,
            &shared,
            node(4, Vec::new()),
            "b",
            "Second".to_owned(),
        );
        assert_eq!(shared.devices().len(), 2);
        assert_eq!(woken.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn only_the_enumerated_formats_of_a_node_are_collected() {
        let modes = RefCell::new(Vec::new());
        let bytes = enum_format(
            MediaSubtype::Raw,
            vec![
                property(
                    FormatProperties::VideoFormat,
                    Value::Id(Id(VideoFormat::YUY2.as_raw())),
                ),
                property(
                    FormatProperties::VideoSize,
                    Value::Rectangle(rect(640, 480)),
                ),
                property(
                    FormatProperties::VideoFramerate,
                    Value::Fraction(frac(30, 1)),
                ),
            ],
        );
        let pod = Pod::from_bytes(&bytes).unwrap();
        collect_modes(&modes, ParamType::Props, Some(pod));
        collect_modes(&modes, ParamType::EnumFormat, None);
        assert!(modes.borrow().is_empty());
        collect_modes(&modes, ParamType::EnumFormat, Some(pod));
        collect_modes(&modes, ParamType::EnumFormat, Some(pod));
        assert_eq!(modes.borrow().len(), 2);
        assert_eq!(modes.borrow()[0], mode(PixelFormat::Yuy2, 640, 480));
    }

    #[test]
    fn winding_down_ends_the_stream_and_empties_the_camera_list() {
        let state = RefCell::new(TestState::default());
        let (shared, _) = shared_with(vec![listed(3, "a", "First")]);
        let (stream, ends) = active(3, mode(PixelFormat::Nv12, 1280, 720));
        state.borrow_mut().active = Some(stream);
        wind_down(&state, &shared);
        assert_eq!(
            ends.try_recv().unwrap(),
            CameraError::Backend("the camera PipeWire connection ended".to_owned())
        );
        assert!(shared.devices().is_empty());
        wind_down(&state, &shared);
    }

    #[test]
    fn a_connection_is_ready_when_its_loop_says_so_and_is_dead_after_it_ends() {
        let slot: HotplugSlot = Arc::new(Mutex::new(None));
        let (finish, finished) = mpsc::channel::<()>();
        let connection =
            Connection::spawn(slot, Duration::from_secs(5), move |_, _commands, ready| {
                let _ = ready.send(());
                let _ = finished.recv();
                Ok(())
            })
            .unwrap();
        assert!(connection.alive());
        finish.send(()).unwrap();
        let mut connection = connection;
        // The thread ends after the loop returned; joining makes the check deterministic.
        connection.thread.take().unwrap().join().unwrap();
        assert!(!connection.alive());
    }

    #[test]
    fn a_loop_that_ends_before_it_is_ready_is_a_failed_connection() {
        let slot: HotplugSlot = Arc::new(Mutex::new(None));
        let failed = Connection::spawn(slot, Duration::from_secs(5), |_, _, _| {
            Err(pw::Error::CreationFailed)
        });
        assert_eq!(
            failed.err(),
            Some(CameraError::Backend(
                "the camera PipeWire connection did not start".to_owned()
            ))
        );
    }

    #[test]
    fn params_that_are_no_video_format_list_no_modes() {
        // Not an object at all.
        let plain = PodSerializer::serialize(Cursor::new(Vec::new()), &Value::Int(3))
            .unwrap()
            .0
            .into_inner();
        assert!(modes(&plain).is_empty());
        // Audio, an unreadable subtype, and a missing subtype.
        let mut audio = vec![property(
            FormatProperties::MediaType,
            Value::Id(Id(MediaType::Audio.as_raw())),
        )];
        let audio = serialize(Object {
            type_: SpaTypes::ObjectParamFormat.as_raw(),
            id: ParamType::EnumFormat.as_raw(),
            properties: std::mem::take(&mut audio),
        })
        .unwrap();
        assert!(modes(&audio).is_empty());
        assert!(modes(&enum_format(MediaSubtype::H264, Vec::new())).is_empty());
    }

    #[test]
    fn properties_of_the_wrong_type_offer_nothing() {
        let wrong = enum_format(
            MediaSubtype::Raw,
            vec![
                // A format, size and rate each given as another kind of value or choice.
                property(FormatProperties::VideoFormat, Value::Int(1)),
                property(
                    FormatProperties::VideoSize,
                    Value::Choice(ChoiceValue::Id(Choice(
                        spa::utils::ChoiceFlags::empty(),
                        ChoiceEnum::None(Id(1)),
                    ))),
                ),
                property(
                    FormatProperties::VideoFramerate,
                    Value::Choice(ChoiceValue::Rectangle(Choice(
                        spa::utils::ChoiceFlags::empty(),
                        ChoiceEnum::None(rect(1, 1)),
                    ))),
                ),
            ],
        );
        assert!(modes(&wrong).is_empty());
    }
}
