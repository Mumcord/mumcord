//! The share's sound on Linux through PipeWire (FR-7.81, FR-7.82, FR-7.86), on Wayland and X11.
//!
//! Mumcord opens one capture stream of its own that the session manager never connects, and
//! links the output ports of the wanted playback streams straight into it. PipeWire mixes
//! everything linked to one input port, so the desktop mix needs no mixer of Mumcord's and the
//! streams stay in step. The registry is watched for the whole share: a playback stream that
//! starts is linked as soon as its ports appear, and the links of a stream that ends go away
//! with it.
//!
//! Device monitors are never used, so Mumcord's own output (voices, sounds, watched shares)
//! cannot reach the mix by that route; Mumcord's own playback streams are recognised by the
//! process ids of its whole process tree, which includes the web view's processes, never by
//! name. A stream without any process id is left out too: it could be Mumcord's.
//!
//! The PipeWire loop runs on its own thread. Its process callback only turns samples into
//! 10 ms mono frames on a lock-free queue, which the share's sound thread takes.
//!
//! Logs carry reason codes only, never app names, binaries or process ids (FR-7.87).

use std::collections::HashMap;

use mumcord_audio::{FRAME_SAMPLES, Frame};

use super::matcher::{MatchedApp, SoundStream};

#[cfg(target_os = "linux")]
pub use pipewire_side::{PipeWireSound, playback_streams, running};

/// What a Linux share's sound is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SoundTarget {
    /// Every playback stream except Mumcord's (whole-screen share, FR-7.81).
    Desktop,
    /// Only this app's streams, followed by process id and binary, so streams the app opens
    /// during the share are included too (window share, FR-7.82).
    App(MatchedApp),
}

impl SoundTarget {
    /// Whether `stream` belongs in the share's sound; never one of `own` (Mumcord's processes).
    fn wants(&self, stream: &Playback, own: &[u32]) -> bool {
        if stream.is_own(own) {
            return false;
        }
        match self {
            Self::Desktop => true,
            Self::App(app) => {
                stream.pid().is_some_and(|pid| app.pids.contains(&pid))
                    || app
                        .binary
                        .as_deref()
                        .zip(stream.binary.as_deref())
                        .is_some_and(|(app, stream)| app.eq_ignore_ascii_case(stream))
            }
        }
    }
}

/// What PipeWire tells about one playback stream.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Playback {
    app_name: Option<String>,
    binary: Option<String>,
    desktop_id: Option<String>,
    /// The freedesktop icon name the app gives its streams.
    icon_name: Option<String>,
    /// The process id the app reports for itself.
    app_pid: Option<u32>,
    /// The process id PipeWire read from the connection. For apps that play through the
    /// PulseAudio layer this is the layer's own process, so it only stands in for a missing
    /// `app_pid`.
    socket_pid: Option<u32>,
}

impl Playback {
    fn from_props<'a>(prop: impl Fn(&str) -> Option<&'a str>) -> Self {
        let text = |key: &str| {
            prop(key)
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(String::from)
        };
        let pid = |key: &str| prop(key).and_then(|v| v.trim().parse().ok());
        Self {
            app_name: text("application.name"),
            binary: text("application.process.binary"),
            desktop_id: text("application.id").or_else(|| text("pipewire.access.portal.app_id")),
            icon_name: text("application.icon-name"),
            app_pid: pid("application.process.id"),
            socket_pid: pid("pipewire.sec.pid"),
        }
    }

    fn pid(&self) -> Option<u32> {
        self.app_pid.or(self.socket_pid)
    }

    /// Fills what the stream itself does not say from its client's details.
    fn or_client(self, client: Option<&Playback>) -> Self {
        let Some(client) = client else { return self };
        Self {
            app_name: self.app_name.or_else(|| client.app_name.clone()),
            binary: self.binary.or_else(|| client.binary.clone()),
            desktop_id: self.desktop_id.or_else(|| client.desktop_id.clone()),
            icon_name: self.icon_name.or_else(|| client.icon_name.clone()),
            app_pid: self.app_pid.or(client.app_pid),
            socket_pid: self.socket_pid.or(client.socket_pid),
        }
    }

    /// Played by Mumcord itself, or by a process nobody knows: never captured.
    fn is_own(&self, own: &[u32]) -> bool {
        let pids = [self.app_pid, self.socket_pid];
        pids.iter().all(Option::is_none) || pids.iter().flatten().any(|pid| own.contains(pid))
    }

    /// The stream as the matcher and the "Which app's sound?" list see it.
    fn stream(&self) -> SoundStream {
        SoundStream {
            app_name: self.app_name.clone(),
            binary: self.binary.clone(),
            desktop_id: self.desktop_id.clone(),
            icon_name: self.icon_name.clone(),
            pid: self.pid(),
        }
    }
}

/// Mumcord's own process ids: this process and all its descendants, the web view's processes
/// among them. Read anew whenever a stream appears, as the web view starts processes late.
pub fn own_pids() -> Vec<u32> {
    process_tree(std::process::id(), &process_table())
}

/// Every process with its parent, from `/proc`.
fn process_table() -> Vec<(u32, u32)> {
    let dir = match std::fs::read_dir("/proc") {
        Ok(dir) => dir,
        Err(e) => {
            tracing::warn!(error = %e, reason = "no_proc", "own processes unknown");
            return Vec::new();
        }
    };
    dir.flatten()
        .filter_map(|entry| {
            let pid = entry.file_name().to_str()?.parse().ok()?;
            // Processes may end while the table is read; they are simply left out.
            let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
            Some((pid, parent_of(&stat)?))
        })
        .collect()
}

/// The parent process id from `/proc/<pid>/stat`. The process name in parentheses may contain
/// spaces and parentheses itself, so fields are counted from its last `)`.
fn parent_of(stat: &str) -> Option<u32> {
    let rest = stat.get(stat.rfind(')')? + 1..)?;
    rest.split_whitespace().nth(1)?.parse().ok()
}

/// `root` and all its descendants in `table` (pid, parent pid).
fn process_tree(root: u32, table: &[(u32, u32)]) -> Vec<u32> {
    let mut tree = vec![root];
    let mut next = 0;
    while let Some(&parent) = tree.get(next) {
        let children: Vec<u32> = table
            .iter()
            .filter(|(pid, ppid)| *ppid == parent && !tree.contains(pid))
            .map(|(pid, _)| *pid)
            .collect();
        tree.extend(children);
        next += 1;
    }
    tree
}

/// Which input of Mumcord's stereo capture stream a playback channel goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    /// Mono, centre, LFE and unnamed channels go to both.
    Both,
}

/// The side of a port's `audio.channel` (`FL`, `RR`, `MONO`, `AUX0`, …).
fn side(channel: Option<&str>) -> Side {
    match channel {
        Some(c) if c.ends_with('L') => Side::Left,
        Some(c) if c.ends_with('R') => Side::Right,
        _ => Side::Both,
    }
}

/// The links to have: each output port of a wanted stream into the capture input of its side
/// (`inputs` = left, right), as (output port, input port).
fn wanted_links(outputs: impl Iterator<Item = (u32, Side)>, inputs: [u32; 2]) -> Vec<(u32, u32)> {
    let [left, right] = inputs;
    let mut links = Vec::new();
    for (port, side) in outputs {
        match side {
            Side::Left => links.push((port, left)),
            Side::Right => links.push((port, right)),
            Side::Both => links.extend([(port, left), (port, right)]),
        }
    }
    links
}

/// Turns interleaved stereo f32 samples into 10 ms mono frames. Runs in the process callback:
/// no allocation.
#[derive(Debug)]
struct Frames {
    frame: Frame,
    fill: usize,
}

impl Default for Frames {
    fn default() -> Self {
        Self {
            frame: [0.0; FRAME_SAMPLES],
            fill: 0,
        }
    }
}

impl Frames {
    /// Adds little-endian stereo f32 `bytes`; `done` gets every frame that fills up.
    fn push_stereo_le(&mut self, bytes: &[u8], mut done: impl FnMut(&Frame)) {
        for &[l0, l1, l2, l3, r0, r1, r2, r3] in bytes.as_chunks::<8>().0 {
            let left = f32::from_le_bytes([l0, l1, l2, l3]);
            let right = f32::from_le_bytes([r0, r1, r2, r3]);
            if let Some(sample) = self.frame.get_mut(self.fill) {
                // Several apps add up on the same port, so the sum may leave the range.
                *sample = ((left + right) * 0.5).clamp(-1.0, 1.0);
            }
            self.fill += 1;
            if self.fill == FRAME_SAMPLES {
                done(&self.frame);
                self.fill = 0;
            }
        }
    }
}

/// What the share's sound knows of PipeWire's graph: the playback streams with their clients,
/// and the ports. A stream's app details come from its own properties, else from its client's:
/// native PipeWire apps set them only on the client. Kept apart from the PipeWire proxies, which
/// only feed it, so its decisions need no daemon.
#[derive(Debug, Default)]
struct Graph {
    /// `None` while only listing.
    target: Option<SoundTarget>,
    /// Each client's details, once its info came.
    clients: HashMap<u32, Option<Playback>>,
    streams: HashMap<u32, Stream>,
    ports: HashMap<u32, Port>,
}

/// A playback stream with what its info said.
#[derive(Debug, Default)]
struct Stream {
    props: Option<Playback>,
    /// The stream's client (from `client.id`).
    client: Option<u32>,
    /// The stream belongs in the share's sound.
    wanted: bool,
}

#[derive(Debug)]
struct Port {
    node: u32,
    output: bool,
    side: Side,
}

impl Graph {
    fn new(target: Option<SoundTarget>) -> Self {
        Self {
            target,
            ..Self::default()
        }
    }

    fn add_client(&mut self, id: u32) {
        self.clients.insert(id, None);
    }

    fn add_stream(&mut self, id: u32, client: Option<u32>) {
        self.streams.insert(
            id,
            Stream {
                client,
                ..Stream::default()
            },
        );
    }

    fn add_port(&mut self, id: u32, port: Port) {
        self.ports.insert(id, port);
    }

    /// A client's details came: its streams are decided anew. `own` is only read when it has
    /// any. Whether the links may have to change.
    fn client_info(&mut self, id: u32, props: Playback, own: impl FnOnce() -> Vec<u32>) -> bool {
        if let Some(client) = self.clients.get_mut(&id) {
            *client = Some(props);
        }
        let streams: Vec<u32> = self
            .streams
            .iter()
            .filter(|(_, s)| s.client == Some(id))
            .map(|(stream, _)| *stream)
            .collect();
        if streams.is_empty() {
            return false;
        }
        let own = own();
        for stream in streams {
            self.decide(stream, &own);
        }
        true
    }

    /// A stream's own details came: it is decided anew.
    fn stream_info(&mut self, id: u32, props: Playback, own: &[u32]) {
        if let Some(stream) = self.streams.get_mut(&id) {
            stream.props = Some(props);
        }
        self.decide(id, own);
    }

    fn remove(&mut self, id: u32) {
        self.clients.remove(&id);
        self.streams.remove(&id);
        self.ports.remove(&id);
    }

    /// A stream's details, once its own info and that of its client (if any) came.
    fn playback(&self, stream: u32) -> Option<Playback> {
        let stream = self.streams.get(&stream)?;
        let own = stream.props.clone()?;
        let client = match stream.client.and_then(|c| self.clients.get(&c)) {
            Some(client) => Some(client.as_ref()?),
            None => None,
        };
        Some(own.or_client(client))
    }

    /// Every stream whose details are complete.
    fn playbacks(&self) -> Vec<Playback> {
        self.streams
            .keys()
            .filter_map(|id| self.playback(*id))
            .collect()
    }

    fn decide(&mut self, stream: u32, own: &[u32]) {
        let Some(target) = &self.target else { return };
        let Some(playback) = self.playback(stream) else {
            return;
        };
        let wanted = target.wants(&playback, own);
        if let Some(stream) = self.streams.get_mut(&stream) {
            stream.wanted = wanted;
        }
    }

    /// The links to have into the capture stream `capture`, as (output port, input port);
    /// `None` until its two inputs are known.
    fn links(&self, capture: u32) -> Option<Vec<(u32, u32)>> {
        let input = |side| {
            self.ports
                .iter()
                .find(|(_, p)| p.node == capture && !p.output && p.side == side)
                .map(|(id, _)| *id)
        };
        let (left, right) = (input(Side::Left)?, input(Side::Right)?);
        let outputs = self
            .ports
            .iter()
            .filter(|(_, p)| p.output && self.streams.get(&p.node).is_some_and(|s| s.wanted));
        Some(wanted_links(
            outputs.map(|(id, p)| (*id, p.side)),
            [left, right],
        ))
    }

    /// The node a port belongs to.
    fn node_of(&self, port: u32) -> Option<u32> {
        self.ports.get(&port).map(|p| p.node)
    }
}

#[cfg(target_os = "linux")]
mod pipewire_side {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    use crossbeam_queue::ArrayQueue;
    use mumcord_audio::{Frame, SAMPLE_RATE};
    use pipewire as pw;
    use pw::client::{Client, ClientChangeMask, ClientListener};
    use pw::context::ContextRc;
    use pw::core::CoreRc;
    use pw::link::Link;
    use pw::loop_::Timeout;
    use pw::main_loop::MainLoopRc;
    use pw::node::{Node, NodeChangeMask, NodeListener};
    use pw::properties::PropertiesBox;
    use pw::registry::{GlobalObject, RegistryRc};
    use pw::spa;
    use pw::spa::utils::dict::DictRef;
    use pw::stream::{StreamFlags, StreamRc, StreamState};
    use pw::types::ObjectType;

    use super::{Frames, Graph, Playback, Port, SoundTarget, own_pids, side};
    use crate::screen_share::capture::SoundSource;
    use crate::screen_share::sound::SoundUnavailable;
    use crate::screen_share::sound::matcher::SoundStream;

    /// Ready frames between the PipeWire loop and the sound thread: half a second. When the
    /// sound thread stalls longer, the oldest frames are dropped.
    const QUEUE_FRAMES: usize = 50;
    /// How long connecting and opening the capture stream may take.
    const START_TIMEOUT: Duration = Duration::from_secs(3);
    /// How long one round trip to the daemon may take while listing.
    const LIST_TIMEOUT: Duration = Duration::from_secs(2);
    /// How often the sound thread looks for a new frame while it waits.
    const POLL: Duration = Duration::from_millis(2);

    const PLAYBACK_CLASS: &str = "Stream/Output/Audio";

    /// Whether a PipeWire daemon answers (FR-7.84). libpipewire itself is linked into Mumcord
    /// (cpal and the Wayland capture use it); what can be missing is the running daemon, e.g. on
    /// a PulseAudio-only system.
    pub fn running() -> bool {
        let connected = connect(None).is_ok();
        if !connected {
            tracing::info!(reason = "no_pipewire", "screen share sound unavailable");
        }
        connected
    }

    /// Connects to the daemon `remote` names; `None` is the user's own.
    fn connect(remote: Option<&str>) -> Result<(MainLoopRc, CoreRc), pw::Error> {
        pw::init();
        let mainloop = MainLoopRc::new(None)?;
        let context = ContextRc::new(&mainloop, None)?;
        let props = remote.map(|name| {
            let mut props = PropertiesBox::new();
            props.insert(*pw::keys::REMOTE_NAME, name);
            props
        });
        let core = context.connect_rc(props)?;
        Ok((mainloop, core))
    }

    /// The playback streams running now, without Mumcord's own: what the window matcher and
    /// the "Which app's sound?" list work with (FR-7.82, FR-7.83). Call it again to refresh.
    pub fn playback_streams() -> Result<Vec<SoundStream>, SoundUnavailable> {
        playback_streams_on(None)
    }

    /// [`playback_streams`] of the daemon `remote` names.
    pub(super) fn playback_streams_on(
        remote: Option<&str>,
    ) -> Result<Vec<SoundStream>, SoundUnavailable> {
        let found = list(remote).map_err(|e| {
            tracing::info!(error = %e, reason = "no_pipewire", "playback streams not listed");
            SoundUnavailable::NoPipeWire
        })?;
        let own = own_pids();
        Ok(found
            .iter()
            .filter(|p| !p.is_own(&own))
            .map(Playback::stream)
            .collect())
    }

    fn list(remote: Option<&str>) -> Result<Vec<Playback>, pw::Error> {
        let (mainloop, core) = connect(remote)?;
        let registry = core.get_registry_rc()?;
        let live = Rc::new(RefCell::new(Live::new(None, core.clone(), None)));
        let _registry_listener = Live::watch(&live, &registry);
        // Round trips: the globals, then the bound objects' info.
        roundtrip(&mainloop, &core)?;
        roundtrip(&mainloop, &core)?;
        Ok(live.borrow().graph.playbacks())
    }

    /// Runs the loop until the daemon answered everything sent so far.
    fn roundtrip(mainloop: &MainLoopRc, core: &CoreRc) -> Result<(), pw::Error> {
        let done = Rc::new(Cell::new(false));
        let pending = core.sync(0)?;
        let _listener = core
            .add_listener_local()
            .done({
                let done = done.clone();
                move |id, seq| {
                    if id == pw::core::PW_ID_CORE && seq == pending {
                        done.set(true);
                    }
                }
            })
            .register();
        let deadline = Instant::now() + LIST_TIMEOUT;
        while !done.get() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(pw::Error::CreationFailed);
            }
            mainloop.loop_().iterate(Timeout::Finite(left));
        }
        Ok(())
    }

    fn props_of<P: AsRef<DictRef>>(global: &GlobalObject<P>, key: &str) -> Option<String> {
        global
            .props
            .as_ref()
            .and_then(|p| p.as_ref().get(key))
            .map(String::from)
    }

    fn playback(props: &DictRef) -> Playback {
        Playback::from_props(|key| props.get(key))
    }

    /// The share's sound from PipeWire (FR-7.81, FR-7.82): the capture graph runs on its own
    /// thread and leaves ready frames on a queue. Dropping it ends the capture and its links.
    pub struct PipeWireSound {
        frames: Arc<ArrayQueue<Frame>>,
        failed: Arc<AtomicBool>,
        quit: pw::channel::Sender<()>,
        thread: Option<JoinHandle<()>>,
    }

    impl std::fmt::Debug for PipeWireSound {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("PipeWireSound")
                .field("failed", &self.failed.load(Ordering::Relaxed))
                .finish_non_exhaustive()
        }
    }

    impl PipeWireSound {
        /// Starts capturing `target`. `NoPipeWire` without a daemon, `CaptureFailed` when the
        /// capture stream could not be opened.
        pub fn start(target: SoundTarget) -> Result<Self, SoundUnavailable> {
            Self::start_on(target, None)
        }

        /// [`Self::start`] on the daemon `remote` names.
        pub(super) fn start_on(
            target: SoundTarget,
            remote: Option<String>,
        ) -> Result<Self, SoundUnavailable> {
            let frames = Arc::new(ArrayQueue::new(QUEUE_FRAMES));
            let failed = Arc::new(AtomicBool::new(false));
            let (quit, quit_rx) = pw::channel::channel();
            let (ready_tx, ready_rx) = mpsc::sync_channel(1);
            let thread = std::thread::Builder::new()
                .name("screen-sound-pw".into())
                .spawn({
                    let (frames, failed) = (frames.clone(), failed.clone());
                    move || {
                        let remote = remote.as_deref();
                        if let Err(reason) =
                            run(target, remote, frames, &failed, quit_rx, &ready_tx)
                        {
                            // Nobody may wait any more when the start timed out.
                            let _ = ready_tx.send(Err(reason));
                        }
                    }
                })
                .map_err(|e| {
                    tracing::warn!(error = %e, reason = "no_thread", "screen share sound not started");
                    SoundUnavailable::CaptureFailed
                })?;
            let sound = Self {
                frames,
                failed,
                quit,
                thread: Some(thread),
            };
            match ready_rx.recv_timeout(START_TIMEOUT) {
                Ok(Ok(())) => Ok(sound),
                Ok(Err(reason)) => Err(reason),
                Err(_) => {
                    tracing::warn!(reason = "start_timeout", "screen share sound not started");
                    Err(SoundUnavailable::CaptureFailed)
                }
            }
        }
    }

    impl SoundSource for PipeWireSound {
        fn next_frame(&mut self, frame: &mut Frame, timeout: Duration) -> bool {
            let deadline = Instant::now() + timeout;
            loop {
                if let Some(ready) = self.frames.pop() {
                    *frame = ready;
                    return true;
                }
                let now = Instant::now();
                if now >= deadline || self.failed() {
                    return false;
                }
                std::thread::sleep(POLL.min(deadline - now));
            }
        }

        fn failed(&self) -> bool {
            self.failed.load(Ordering::Relaxed)
        }
    }

    impl Drop for PipeWireSound {
        fn drop(&mut self) {
            // The loop is gone already when the capture failed.
            let _ = self.quit.send(());
            if let Some(thread) = self.thread.take()
                && thread.join().is_err()
            {
                tracing::warn!(
                    reason = "thread_panic",
                    "screen share sound thread panicked"
                );
            }
        }
    }

    /// The PipeWire side of [`Graph`]: the bound clients and playback streams that feed it, and
    /// while capturing, the links that carry the wanted streams into the capture stream.
    struct Live {
        graph: Graph,
        core: CoreRc,
        stream: Option<StreamRc>,
        clients: HashMap<u32, Watched<Client, ClientListener>>,
        nodes: HashMap<u32, Watched<Node, NodeListener>>,
        links: HashMap<(u32, u32), Link>,
    }

    /// A bound client or playback stream, kept for as long as its info is wanted.
    struct Watched<P, L> {
        _proxy: P,
        _listener: L,
    }

    impl Live {
        fn new(target: Option<SoundTarget>, core: CoreRc, stream: Option<StreamRc>) -> Self {
            Self {
                graph: Graph::new(target),
                core,
                stream,
                clients: HashMap::new(),
                nodes: HashMap::new(),
                links: HashMap::new(),
            }
        }

        /// Follows the registry for as long as the returned listener lives.
        fn watch(live: &Rc<RefCell<Self>>, registry: &RegistryRc) -> pw::registry::Listener {
            registry
                .add_listener_local()
                .global({
                    let (live, registry) = (Rc::downgrade(live), registry.downgrade());
                    move |global| {
                        if let (Some(live), Some(registry)) = (live.upgrade(), registry.upgrade()) {
                            Self::add(&live, &registry, global);
                        }
                    }
                })
                .global_remove({
                    let live = Rc::downgrade(live);
                    move |id| {
                        if let Some(live) = live.upgrade() {
                            live.borrow_mut().remove(id);
                        }
                    }
                })
                .register()
        }

        fn add(live: &Rc<RefCell<Self>>, registry: &RegistryRc, global: &GlobalObject<&DictRef>) {
            let id = global.id;
            match global.type_ {
                ObjectType::Client => {
                    let Ok(client) = registry.bind::<Client, _>(global) else {
                        tracing::debug!(reason = "bind_failed", "sound client not watched");
                        return;
                    };
                    let weak = Rc::downgrade(live);
                    let listener = client
                        .add_listener_local()
                        .info(move |info| {
                            if !info.change_mask().contains(ClientChangeMask::PROPS) {
                                return;
                            }
                            let (Some(live), Some(props)) = (weak.upgrade(), info.props()) else {
                                return;
                            };
                            let mut live = live.borrow_mut();
                            if live.graph.client_info(id, playback(props), own_pids) {
                                live.reconcile();
                            }
                        })
                        .register();
                    let mut live = live.borrow_mut();
                    live.graph.add_client(id);
                    live.clients.insert(
                        id,
                        Watched {
                            _proxy: client,
                            _listener: listener,
                        },
                    );
                }
                ObjectType::Node
                    if props_of(global, "media.class").as_deref() == Some(PLAYBACK_CLASS) =>
                {
                    let Ok(node) = registry.bind::<Node, _>(global) else {
                        tracing::debug!(reason = "bind_failed", "playback stream not watched");
                        return;
                    };
                    let weak = Rc::downgrade(live);
                    let listener = node
                        .add_listener_local()
                        .info(move |info| {
                            if !info.change_mask().contains(NodeChangeMask::PROPS) {
                                return;
                            }
                            let (Some(live), Some(props)) = (weak.upgrade(), info.props()) else {
                                return;
                            };
                            let mut live = live.borrow_mut();
                            live.graph.stream_info(id, playback(props), &own_pids());
                            live.reconcile();
                        })
                        .register();
                    let client = props_of(global, "client.id").and_then(|c| c.parse().ok());
                    let mut live = live.borrow_mut();
                    live.graph.add_stream(id, client);
                    live.nodes.insert(
                        id,
                        Watched {
                            _proxy: node,
                            _listener: listener,
                        },
                    );
                }
                ObjectType::Port => {
                    let Some(node) = props_of(global, "node.id").and_then(|n| n.parse().ok())
                    else {
                        return;
                    };
                    let port = Port {
                        node,
                        output: props_of(global, "port.direction").as_deref() == Some("out"),
                        side: side(props_of(global, "audio.channel").as_deref()),
                    };
                    let mut live = live.borrow_mut();
                    live.graph.add_port(id, port);
                    live.reconcile();
                }
                _ => {}
            }
        }

        fn remove(&mut self, id: u32) {
            self.graph.remove(id);
            self.clients.remove(&id);
            self.nodes.remove(&id);
            self.links
                .retain(|(output, input), _| *output != id && *input != id);
        }

        /// Creates the links that are missing and drops those no longer wanted.
        fn reconcile(&mut self) {
            let Some(stream) = &self.stream else { return };
            let own = stream.node_id();
            // Until the stream is connected and its ports are known there is nothing to link.
            let Some(wanted) = self.graph.links(own) else {
                return;
            };
            self.links.retain(|key, _| wanted.contains(key));
            for (output, input) in wanted {
                if self.links.contains_key(&(output, input)) {
                    continue;
                }
                let Some(node) = self.graph.node_of(output) else {
                    continue;
                };
                let mut props = PropertiesBox::new();
                props.insert("link.output.node", node.to_string());
                props.insert("link.output.port", output.to_string());
                props.insert("link.input.node", own.to_string());
                props.insert("link.input.port", input.to_string());
                // The link belongs to this connection and ends with it.
                props.insert("object.linger", "false");
                match self.core.create_object::<Link>("link-factory", &props) {
                    Ok(link) => {
                        self.links.insert((output, input), link);
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, reason = "link_failed", "screen share sound link");
                    }
                }
            }
        }
    }

    /// The capture thread: connects, opens the capture stream, reports `ready` and runs until
    /// told to quit or PipeWire goes away.
    fn run(
        target: SoundTarget,
        remote: Option<&str>,
        frames: Arc<ArrayQueue<Frame>>,
        failed: &Arc<AtomicBool>,
        quit: pw::channel::Receiver<()>,
        ready: &mpsc::SyncSender<Result<(), SoundUnavailable>>,
    ) -> Result<(), SoundUnavailable> {
        let (mainloop, core) = connect(remote).map_err(|e| {
            tracing::info!(error = %e, reason = "no_pipewire", "screen share sound not started");
            SoundUnavailable::NoPipeWire
        })?;
        let broken = |e: pw::Error| {
            tracing::warn!(error = %e, reason = "capture_failed", "screen share sound not started");
            SoundUnavailable::CaptureFailed
        };
        let registry = core.get_registry_rc().map_err(broken)?;
        let stream =
            StreamRc::new(core.clone(), "mumcord-share-sound", capture_props()).map_err(broken)?;
        let live = Rc::new(RefCell::new(Live::new(
            Some(target),
            core.clone(),
            Some(stream.clone()),
        )));

        let _quit = quit.attach(mainloop.loop_(), {
            let mainloop = mainloop.downgrade();
            move |()| {
                if let Some(mainloop) = mainloop.upgrade() {
                    mainloop.quit();
                }
            }
        });
        let stop = Rc::new({
            let (mainloop, failed) = (mainloop.downgrade(), failed.clone());
            move |reason: &'static str| {
                tracing::warn!(reason, "screen share sound stopped");
                failed.store(true, Ordering::Relaxed);
                if let Some(mainloop) = mainloop.upgrade() {
                    mainloop.quit();
                }
            }
        });
        let _core_listener = core
            .add_listener_local()
            .error({
                let stop = stop.clone();
                move |id, _, _, _| {
                    if id == pw::core::PW_ID_CORE {
                        stop("pipewire_lost");
                    } else {
                        tracing::debug!(reason = "pipewire_error", "screen share sound");
                    }
                }
            })
            .register();
        let _registry_listener = Live::watch(&live, &registry);
        let _stream_listener = stream
            .add_local_listener_with_user_data(Frames::default())
            .state_changed({
                let live = Rc::downgrade(&live);
                move |_, _, _, new| match new {
                    StreamState::Error(_) => stop("stream_error"),
                    // The stream's node id is known from here on; its ports may be too.
                    StreamState::Paused | StreamState::Streaming => {
                        if let Some(live) = live.upgrade() {
                            live.borrow_mut().reconcile();
                        }
                    }
                    _ => {}
                }
            })
            .process(move |stream, builder| {
                // Real-time path: no allocation, locks, I/O or logging.
                let Some(mut buffer) = stream.dequeue_buffer() else {
                    return;
                };
                let Some(data) = buffer.datas_mut().first_mut() else {
                    return;
                };
                let chunk = data.chunk();
                let (offset, size) = (chunk.offset() as usize, chunk.size() as usize);
                let Some(bytes) = data.data().and_then(|d| d.get(offset..offset + size)) else {
                    return;
                };
                builder.push_stereo_le(bytes, |frame| {
                    frames.force_push(*frame);
                });
            })
            .register()
            .map_err(broken)?;
        let format = format_pod().ok_or_else(|| broken(pw::Error::CreationFailed))?;
        let pod =
            spa::pod::Pod::from_bytes(&format).ok_or_else(|| broken(pw::Error::CreationFailed))?;
        // Not AUTOCONNECT: the session manager must never link a microphone or a monitor in.
        stream
            .connect(
                spa::utils::Direction::Input,
                None,
                StreamFlags::MAP_BUFFERS,
                &mut [pod],
            )
            .map_err(broken)?;
        // The receiver is gone when the start timed out; the share then has no sound anyway.
        let _ = ready.send(Ok(()));
        mainloop.run();
        Ok(())
    }

    fn capture_props() -> PropertiesBox {
        let mut props = PropertiesBox::new();
        props.insert("media.type", "Audio");
        props.insert("media.category", "Capture");
        props.insert("node.name", "mumcord-share-sound");
        props.insert("node.autoconnect", "false");
        props.insert("node.dont-reconnect", "true");
        props
    }

    /// 48 kHz interleaved stereo f32: PipeWire converts whatever the apps play to that.
    fn format_pod() -> Option<Vec<u8>> {
        let mut info = spa::param::audio::AudioInfoRaw::new();
        info.set_format(spa::param::audio::AudioFormat::F32LE);
        info.set_rate(SAMPLE_RATE);
        info.set_channels(2);
        let mut position = [0; spa::sys::SPA_AUDIO_MAX_CHANNELS as usize];
        position[0] = spa::sys::SPA_AUDIO_CHANNEL_FL;
        position[1] = spa::sys::SPA_AUDIO_CHANNEL_FR;
        info.set_position(position);
        let object = spa::pod::Object {
            type_: spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
            id: spa::param::ParamType::EnumFormat.as_raw(),
            properties: info.into(),
        };
        spa::pod::serialize::PodSerializer::serialize(
            std::io::Cursor::new(Vec::new()),
            &spa::pod::Value::Object(object),
        )
        .ok()
        .map(|(cursor, _)| cursor.into_inner())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn stream(pid: Option<u32>, binary: &str) -> Playback {
        Playback {
            app_name: Some(binary.to_uppercase()),
            binary: Some(binary.into()),
            app_pid: pid,
            ..Playback::default()
        }
    }

    #[test]
    fn properties_are_read_and_blank_ones_ignored() {
        let props = [
            ("application.name", "Firefox"),
            ("application.process.binary", "firefox"),
            ("application.process.id", "4242"),
            ("pipewire.sec.pid", "17"),
            ("application.id", " "),
            ("pipewire.access.portal.app_id", "org.mozilla.firefox"),
            ("application.icon-name", "firefox"),
        ];
        let get = |key: &str| props.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
        let playback = Playback::from_props(get);
        assert_eq!(playback.app_pid, Some(4242));
        assert_eq!(playback.socket_pid, Some(17));
        assert_eq!(playback.desktop_id.as_deref(), Some("org.mozilla.firefox"));
        let stream = playback.stream();
        assert_eq!(stream.pid, Some(4242), "the app's own pid wins");
        assert_eq!(stream.binary.as_deref(), Some("firefox"));
        assert_eq!(stream.icon_name.as_deref(), Some("firefox"));
    }

    #[test]
    fn a_native_stream_gets_its_details_from_its_client() {
        let node = Playback {
            app_name: Some("Stream name".into()),
            ..Playback::default()
        };
        let client = Playback {
            app_name: Some("mpv".into()),
            binary: Some("mpv".into()),
            app_pid: Some(77),
            socket_pid: Some(77),
            ..Playback::default()
        };
        let merged = node.clone().or_client(Some(&client));
        assert_eq!(
            merged.app_name.as_deref(),
            Some("Stream name"),
            "the stream's own wins"
        );
        assert_eq!(merged.binary.as_deref(), Some("mpv"));
        assert_eq!(merged.app_pid, Some(77));
        assert_eq!(node.clone().or_client(None), node);
    }

    #[test]
    fn the_desktop_takes_every_stream_but_mumcords_and_unknown_ones() {
        let own = [100, 101, 102];
        assert!(SoundTarget::Desktop.wants(&stream(Some(5), "mpv"), &own));
        assert!(
            !SoundTarget::Desktop.wants(&stream(Some(101), "WebKitWebProcess"), &own),
            "the web view is Mumcord"
        );
        assert!(
            !SoundTarget::Desktop.wants(&stream(None, "mpv"), &own),
            "no pid: could be Mumcord"
        );
        let socket_only = Playback {
            socket_pid: Some(100),
            ..stream(None, "mumcord")
        };
        assert!(!SoundTarget::Desktop.wants(&socket_only, &own));
        // Mumcord pretending to be another app by name is still Mumcord.
        assert!(!SoundTarget::Desktop.wants(&stream(Some(100), "firefox"), &own));
    }

    #[test]
    fn one_app_is_followed_by_pid_and_binary_only() {
        let app = SoundTarget::App(MatchedApp {
            app_name: Some("Firefox".into()),
            binary: Some("firefox".into()),
            icon_name: None,
            pids: vec![10, 11],
        });
        let own = [100];
        assert!(app.wants(&stream(Some(11), "firefox"), &own));
        assert!(
            app.wants(&stream(Some(12), "Firefox"), &own),
            "a new process of the same binary"
        );
        assert!(
            app.wants(&stream(Some(10), "plugin-container"), &own),
            "a known pid"
        );
        assert!(!app.wants(&stream(Some(13), "mpv"), &own));
        assert!(
            !app.wants(&stream(Some(100), "firefox"), &own),
            "never Mumcord"
        );

        let pulse = Playback {
            app_pid: None,
            socket_pid: Some(13),
            ..stream(None, "mpv")
        };
        assert!(!app.wants(&pulse, &own));
    }

    #[test]
    fn the_own_tree_holds_all_descendants() {
        let table = [
            (1, 0),
            (100, 1),
            (101, 100),
            (102, 101),
            (103, 100),
            (200, 1),
            (201, 200),
        ];
        let mut tree = process_tree(100, &table);
        tree.sort_unstable();
        assert_eq!(tree, [100, 101, 102, 103]);
        assert_eq!(process_tree(300, &table), [300], "unknown root");
    }

    #[test]
    fn the_parent_is_read_after_the_name() {
        assert_eq!(parent_of("42 (bash) S 7 42 42 0"), Some(7));
        assert_eq!(parent_of("43 (Web Content (x)) S 9 1 1"), Some(9));
        assert_eq!(parent_of("garbage"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_own_tree_of_this_process_contains_its_children() {
        let mut child = std::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .unwrap();
        let own = own_pids();
        let _ = child.kill();
        let _ = child.wait();
        assert!(own.contains(&std::process::id()));
        assert!(own.contains(&child.id()));
    }

    #[test]
    fn channels_go_to_their_side() {
        assert_eq!(side(Some("FL")), Side::Left);
        assert_eq!(side(Some("RL")), Side::Left);
        assert_eq!(side(Some("FR")), Side::Right);
        assert_eq!(side(Some("SR")), Side::Right);
        assert_eq!(side(Some("MONO")), Side::Both);
        assert_eq!(side(Some("FC")), Side::Both);
        assert_eq!(side(Some("LFE")), Side::Both);
        assert_eq!(side(None), Side::Both);
    }

    #[test]
    fn mono_ports_feed_both_inputs() {
        let links = wanted_links(
            [(1, Side::Left), (2, Side::Right), (3, Side::Both)].into_iter(),
            [90, 91],
        );
        assert_eq!(links, [(1, 90), (2, 91), (3, 90), (3, 91)]);
    }

    #[test]
    fn stereo_bytes_become_mono_frames() {
        let mut frames = Frames::default();
        let mut bytes = Vec::new();
        for _ in 0..FRAME_SAMPLES + 10 {
            bytes.extend(0.5f32.to_le_bytes());
            bytes.extend((-0.1f32).to_le_bytes());
        }
        let mut done = Vec::new();
        frames.push_stereo_le(&bytes, |f| done.push(*f));
        assert_eq!(done.len(), 1);
        assert!(done[0].iter().all(|s| (s - 0.2).abs() < 1e-6));
        assert_eq!(frames.fill, 10, "the rest waits for the next buffer");

        let loud: Vec<u8> = [1.0f32, 1.0]
            .repeat(FRAME_SAMPLES * 2)
            .iter()
            .flat_map(|s| (s * 3.0).to_le_bytes())
            .collect();
        let mut done = Vec::new();
        frames.push_stereo_le(&loud, |f| done.push(*f));
        assert!(done.iter().flatten().all(|s| *s <= 1.0), "clamped");
    }

    /// The capture stream's node with its left (90) and right (91) inputs.
    const CAPTURE: u32 = 9;

    fn port(node: u32, output: bool, side: Side) -> Port {
        Port { node, output, side }
    }

    /// A graph with the capture stream's two inputs.
    fn capturing(target: SoundTarget) -> Graph {
        let mut graph = Graph::new(Some(target));
        graph.add_port(90, port(CAPTURE, false, Side::Left));
        graph.add_port(91, port(CAPTURE, false, Side::Right));
        graph
    }

    fn sorted(links: Option<Vec<(u32, u32)>>) -> Vec<(u32, u32)> {
        let mut links = links.unwrap();
        links.sort_unstable();
        links
    }

    #[test]
    fn nothing_is_linked_until_both_capture_inputs_are_known() {
        let mut graph = Graph::new(Some(SoundTarget::Desktop));
        graph.add_stream(1, None);
        graph.stream_info(1, stream(Some(5), "mpv"), &[]);
        graph.add_port(10, port(1, true, Side::Left));
        assert_eq!(graph.links(CAPTURE), None);
        graph.add_port(90, port(CAPTURE, false, Side::Left));
        assert_eq!(graph.links(CAPTURE), None, "the right input is missing");
        graph.add_port(91, port(CAPTURE, false, Side::Right));
        assert_eq!(sorted(graph.links(CAPTURE)), [(10, 90)]);
    }

    #[test]
    fn the_desktop_links_foreign_streams_and_leaves_mumcord_out() {
        let mut graph = capturing(SoundTarget::Desktop);
        let own = [100];
        graph.add_stream(1, None);
        graph.add_stream(2, None);
        graph.add_port(10, port(1, true, Side::Left));
        graph.add_port(11, port(1, true, Side::Right));
        graph.add_port(20, port(2, true, Side::Both));
        // An input port of a stream is never linked.
        graph.add_port(12, port(1, false, Side::Left));
        assert_eq!(sorted(graph.links(CAPTURE)), [], "no details yet");

        graph.stream_info(1, stream(Some(5), "mpv"), &own);
        graph.stream_info(2, stream(Some(100), "mumcord"), &own);
        assert_eq!(sorted(graph.links(CAPTURE)), [(10, 90), (11, 91)]);
        assert_eq!(graph.node_of(11), Some(1));
        assert_eq!(graph.node_of(99), None);
    }

    #[test]
    fn a_native_stream_is_decided_once_its_client_spoke() {
        let app = SoundTarget::App(MatchedApp {
            app_name: Some("mpv".into()),
            binary: Some("mpv".into()),
            icon_name: None,
            pids: vec![],
        });
        let mut graph = capturing(app);
        graph.add_client(7);
        graph.add_stream(1, Some(7));
        graph.add_port(10, port(1, true, Side::Both));
        graph.stream_info(
            1,
            Playback {
                app_name: Some("Video".into()),
                ..Playback::default()
            },
            &[],
        );
        assert_eq!(graph.playback(1), None, "the client's details are missing");
        assert_eq!(sorted(graph.links(CAPTURE)), []);

        let mut asked = false;
        let changed = graph.client_info(7, stream(Some(55), "mpv"), || {
            asked = true;
            vec![100]
        });
        assert!(changed && asked);
        assert_eq!(sorted(graph.links(CAPTURE)), [(10, 90), (10, 91)]);
        let merged = graph.playback(1).unwrap();
        assert_eq!(merged.app_name.as_deref(), Some("Video"));
        assert_eq!(merged.binary.as_deref(), Some("mpv"));
    }

    #[test]
    fn a_client_without_streams_changes_nothing() {
        let mut graph = capturing(SoundTarget::Desktop);
        graph.add_client(7);
        let changed = graph.client_info(7, stream(Some(55), "mpv"), || {
            panic!("own processes are only read for streams")
        });
        assert!(!changed);
        assert_eq!(graph.clients.get(&7), Some(&Some(stream(Some(55), "mpv"))));
        // A client nobody announced is not taken in.
        assert!(!graph.client_info(8, stream(Some(56), "vlc"), Vec::new));
        assert!(!graph.clients.contains_key(&8));
    }

    #[test]
    fn a_removed_stream_or_port_leaves_the_links() {
        let mut graph = capturing(SoundTarget::Desktop);
        graph.add_stream(1, None);
        graph.add_stream(2, None);
        graph.stream_info(1, stream(Some(5), "mpv"), &[]);
        graph.stream_info(2, stream(Some(6), "vlc"), &[]);
        graph.add_port(10, port(1, true, Side::Left));
        graph.add_port(20, port(2, true, Side::Right));
        assert_eq!(sorted(graph.links(CAPTURE)), [(10, 90), (20, 91)]);

        graph.remove(20);
        assert_eq!(sorted(graph.links(CAPTURE)), [(10, 90)]);
        graph.remove(1);
        assert_eq!(sorted(graph.links(CAPTURE)), []);
        graph.remove(90);
        assert_eq!(graph.links(CAPTURE), None, "the capture input went away");
    }

    #[test]
    fn listing_only_collects_the_complete_streams() {
        let mut graph = Graph::new(None);
        graph.add_client(7);
        graph.add_stream(1, None);
        graph.add_stream(2, Some(7));
        graph.add_stream(3, None);
        graph.stream_info(1, stream(Some(5), "mpv"), &[]);
        graph.stream_info(2, Playback::default(), &[]);
        graph.client_info(7, stream(Some(6), "vlc"), Vec::new);
        // An info for a stream that went away is dropped.
        graph.stream_info(4, stream(Some(8), "gone"), &[]);
        let mut binaries: Vec<_> = graph
            .playbacks()
            .into_iter()
            .filter_map(|p| p.binary)
            .collect();
        binaries.sort();
        assert_eq!(binaries, ["mpv", "vlc"]);
        assert!(
            graph.streams.values().all(|s| !s.wanted),
            "nothing is wanted without a target"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn without_a_daemon_nothing_is_listed_or_captured() {
        use crate::screen_share::sound::SoundUnavailable;
        const NOWHERE: &str = "mumcord-test-no-such-pipewire";
        assert_eq!(
            pipewire_side::playback_streams_on(Some(NOWHERE)),
            Err(SoundUnavailable::NoPipeWire)
        );
        let started = PipeWireSound::start_on(SoundTarget::Desktop, Some(NOWHERE.into()));
        assert_eq!(started.err(), Some(SoundUnavailable::NoPipeWire));
    }
}
