//! The sharer's media path (FR-2.44): capture → one encoder (VP9 or AV1) → every viewer's queue
//! ([`fanout`]) → one writer task per viewer stream.
//!
//! Encoding runs on its own thread, never on the audio thread, and shares no lock with audio.
//! The quality step ([`quality`], FR-7.37/7.38) applies to every viewer, since there is one
//! encoder; it goes down when several viewers lag, when one viewer lost every layer and still
//! does not keep up, when encoding itself is too slow or when the upload limit no longer fits,
//! and back up once all is well. The sharer's picks change live ([`Media::set_prefs`]).
//!
//! The shared app's sound has its own thread and Opus encoder (music tuning) and goes into the
//! same viewer queues. Both threads stamp their frames from one clock, the start of the share.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use hwcodec::{Codec, EncodedFrame, EncoderConfig, I420Frame, TEMPORAL_LAYERS, VideoEncoder};
use mumcord_audio::codec::MAX_PACKET_BYTES;
use mumcord_audio::mixer::share::{SHARE_BITRATE_BPS, share_encoder};
use mumcord_audio::{FRAME_SAMPLES, SAMPLE_RATE};
use mumcord_p2p::media::{
    self as profile, AudioCodec, AudioTrack, Description, StreamKind, Track, VideoCodec, VideoTrack,
};
use mumcord_p2p::quinn::{RecvStream, SendStream};
use mumcord_store::ScreenOptimize;
use tokio::task::JoinHandle;

use super::capture::{CaptureSource, SoundSource};
use super::encoder::ActiveEncoder;
use super::encoder::monitor::{FrameLoad, LoadDetails, LoadMonitor};
use super::fanout::{RateLimit, ViewerQueue};
use super::quality::{Load, LoweredReason, Quality, QualityPrefs, Steps};
use super::state::ViewerCaps;
use super::thumbnail::ShareThumbnail;
use super::wire::{self, Frame, FrameHeader, FrameKind};
use crate::session::lock;

/// Encoding slower than this share of the frame time leaves no room for capture and sending.
const ENCODE_BUDGET: f64 = 0.8;
/// At most one keyframe per this time on viewer requests; joins always get one.
const KEYFRAME_REQUEST_PAUSE: Duration = Duration::from_secs(1);
/// How long the sound thread waits for sound before it looks at the stop flag again.
const SOUND_WAIT: Duration = Duration::from_millis(50);

/// Spaces out keyframes that viewers ask for, without losing a request: a viewer that waits for
/// a keyframe drops everything else, so a request that came too early is kept, not dropped.
#[derive(Default)]
struct KeyframeGate {
    last: Option<Instant>,
}

impl KeyframeGate {
    /// Whether the next frame has to be a keyframe: always when `forced` (a join, a restart),
    /// on a viewer request only once the pause since the last keyframe is over.
    fn due(&self, forced: bool, requested: bool, now: Instant) -> bool {
        forced
            || (requested
                && self
                    .last
                    .is_none_or(|at| now.duration_since(at) >= KEYFRAME_REQUEST_PAUSE))
    }

    fn sent(&mut self, now: Instant) {
        self.last = Some(now);
    }
}

/// How the own share is sent right now (test hook, and the numbers behind AC-2.29).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScreenMediaStats {
    /// Index into the share's quality steps: 0 is the sharer's pick, the highest the floor.
    pub step: usize,
    /// The step as the bar names it, e.g. "1080p30".
    pub quality: String,
    /// Why the share runs below the sharer's pick ("Lowered to {quality}: {reason}").
    pub lowered: Option<LoweredReason>,
    pub width: u32,
    pub height: u32,
    /// Frames encoded in the last second.
    pub fps: u32,
    /// Encoded kilobits in the last second.
    pub kbps: u32,
    /// Average encode time per frame in milliseconds.
    pub encode_ms: f64,
    pub keyframes: u32,
    /// Frames sent and frames dropped because encoding fell behind, since the share started;
    /// updated with the per-second figures (usage report, issue #908).
    pub frames_total: u64,
    pub dropped_total: u64,
    pub viewers: Vec<ViewerMediaStats>,
    /// The share left its encoder for VP9 (FR-7.57, FR-7.58); the bar shows it as a notice.
    pub switched: Option<EncoderSwitch>,
}

/// The share switched from AV1 to VP9 and still runs on VP9.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EncoderSwitch {
    pub reason: SwitchReason,
    pub from: ActiveEncoder,
    pub to: ActiveEncoder,
    /// "Undo" is offered: the first load fallback of the share (FR-7.57).
    pub undo: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SwitchReason {
    /// "Switched to VP9 to reduce load", with the numbers for "Details".
    Load(LoadDetails),
    /// "Switched to VP9 for {name}": this viewer cannot play AV1.
    Viewer { session: u32 },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ViewerMediaStats {
    pub session: u32,
    /// Highest temporal layer this viewer gets (2 is the full frame rate).
    pub max_layer: u8,
    /// What that layer means in frames per second (issue #163).
    pub fps: u32,
    /// It lost every layer it can and still does not keep up: the quality step is lowered for it.
    pub struggling: bool,
    /// It lost a layer in the last 10 s: the viewer list shows "slow connection" (FR-7.52).
    pub slow: bool,
    /// The share's codec, which every viewer gets; `None` until the encoder opened.
    pub codec: Option<Codec>,
    pub path: ViewerPath,
}

/// How the share reaches one viewer (viewer list, FR-7.52).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ViewerPath {
    #[default]
    Direct,
    /// A copy of its own over a relayed connection.
    Relay,
    /// The single upload the relay copies to every subscriber (set by the broadcast task, BC1).
    Broadcast,
}

impl ScreenMediaStats {
    /// Adds what the media path does not know: the share's codec and how each viewer's
    /// connection travels.
    pub(crate) fn add_viewer_paths(
        &mut self,
        encoder: Option<ActiveEncoder>,
        path: impl Fn(u32) -> ViewerPath,
    ) {
        for viewer in &mut self.viewers {
            viewer.codec = encoder.map(|e| e.codec);
            viewer.path = path(viewer.session);
        }
    }

    /// Adds the viewers that get the share through the relay broadcast, as their reports
    /// describe them (FR-7.52); the relay drops their layers, so none counts as struggling here.
    pub(crate) fn add_broadcast_viewers(
        &mut self,
        encoder: Option<ActiveEncoder>,
        relay_viewers: &[super::RelayViewer],
    ) {
        self.viewers
            .extend(relay_viewers.iter().map(|viewer| ViewerMediaStats {
                session: viewer.session,
                max_layer: wire::MAX_TEMPORAL_LAYER,
                fps: viewer.fps,
                struggling: false,
                slow: viewer.slow,
                codec: encoder.map(|e| e.codec),
                path: ViewerPath::Broadcast,
            }));
    }
}

/// What the encode thread, the writer tasks and the engine share.
struct Hub {
    /// Timestamps of both video and sound frames count from here.
    epoch: Instant,
    stop: AtomicBool,
    /// The capture ended on its own ([`CaptureSource::ended`]).
    ended: AtomicBool,
    /// The sound capture broke for good ([`SoundSource::failed`]).
    sound_failed: AtomicBool,
    paused: AtomicBool,
    /// The sharer has sound on (FR-2.45).
    sound: AtomicBool,
    /// The next frame has to be a keyframe.
    keyframe: AtomicBool,
    /// A viewer lost frames and waits for a keyframe ([`KeyframeGate`]).
    keyframe_requested: AtomicBool,
    viewers: Mutex<BTreeMap<u32, Arc<ViewerQueue>>>,
    /// One upload limit for all viewers together (test hook).
    limit: Mutex<Option<RateLimit>>,
    /// The sharer's upload limit for all viewers together (FR-7.38).
    upload: Mutex<Option<RateLimit>>,
    /// New picks for the encode thread, taken with the next frame.
    prefs: Mutex<Option<QualityPrefs>>,
    /// A viewer that cannot play AV1; while there is one the share runs VP9 (FR-7.58).
    av1_blocker: Mutex<Option<u32>>,
    /// The sharer pressed "Undo" on a load fallback (FR-7.57).
    undo: AtomicBool,
    /// Frame rate of the current step and the encoder's top temporal layer, for the stats.
    step_fps: AtomicU32,
    top_layer: AtomicU8,
    stats: Mutex<ScreenMediaStats>,
    /// The last keyframe the encoder took, for the picture in the sharer's bar (issue #163).
    thumbnail: Mutex<Option<I420Frame>>,
    /// Where the frames this share sends go for the packet inspector (FR-7.101). Set once,
    /// right after the share starts, before any viewer can be added.
    tap: OnceLock<crate::inspector::MediaTapSink>,
}

impl Hub {
    fn request_keyframe(&self) {
        self.keyframe_requested.store(true, Ordering::Relaxed);
    }

    fn load(&self) -> Load {
        let viewers = lock(&self.viewers);
        let mut load = Load::default();
        for queue in viewers.values() {
            queue.with_policy(|p| {
                load.lagging += usize::from(p.lagging());
                load.struggling += usize::from(p.struggling());
            });
        }
        load.copies = viewers.len();
        load
    }
}

/// The [`Media::subscribe`] key of the relay broadcast; no Mumble session gets this number.
pub(crate) const BROADCAST_KEY: u32 = u32::MAX;

/// The running media path of the own share; dropping it stops encoding and every viewer stream.
pub(crate) struct Media {
    hub: Arc<Hub>,
    /// The sharer's current picks, as the Quality menu shows them checked.
    choice: Mutex<QualityPrefs>,
}

/// Opens the share's encoder for a size and the "Optimize for" pick, AV1 only when the flag
/// allows it; returns which encoder opened.
pub(crate) type OpenEncoder = Box<
    dyn Fn(
            EncoderConfig,
            ScreenOptimize,
            bool,
        ) -> hwcodec::Result<(Box<dyn VideoEncoder>, ActiveEncoder)>
        + Send,
>;

/// The share's encoders as the selection (FR-7.53, `encoder::factory`) hands them in.
pub(crate) struct EncoderFactory {
    /// Some encoder of the selection is AV1; without one, viewers never make the share switch.
    pub offers_av1: bool,
    pub open: OpenEncoder,
}

/// VP9 on libvpx, which every viewer can play.
#[cfg(test)]
pub(crate) fn vp9_encoder() -> EncoderFactory {
    EncoderFactory {
        offers_av1: false,
        open: Box::new(|config, _, _| {
            let opened = ActiveEncoder {
                codec: Codec::Vp9,
                gpu: None,
            };
            Ok((super::codecs::open_vp9(config)?, opened))
        }),
    }
}

impl Media {
    pub fn start(
        capture: Box<dyn CaptureSource>,
        prefs: QualityPrefs,
        encoder: EncoderFactory,
    ) -> Self {
        let hub = Arc::new(Hub {
            epoch: Instant::now(),
            stop: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            sound_failed: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            sound: AtomicBool::new(false),
            keyframe: AtomicBool::new(true),
            keyframe_requested: AtomicBool::new(false),
            viewers: Mutex::new(BTreeMap::new()),
            limit: Mutex::new(None),
            upload: Mutex::new(prefs.upload_limit_kbps().map(RateLimit::new)),
            prefs: Mutex::new(None),
            av1_blocker: Mutex::new(None),
            undo: AtomicBool::new(false),
            step_fps: AtomicU32::new(0),
            top_layer: AtomicU8::new(TEMPORAL_LAYERS - 1),
            stats: Mutex::new(ScreenMediaStats::default()),
            thumbnail: Mutex::new(None),
            tap: OnceLock::new(),
        });
        crate::crash::set_context("screen share", "sending");
        let thread_hub = hub.clone();
        let spawned = thread::Builder::new()
            .name("screen-encode".into())
            .spawn(move || encode_loop(&thread_hub, capture, prefs, &encoder));
        if let Err(e) = spawned {
            tracing::error!(error = %e, "screen share encode thread did not start");
        }
        Self {
            hub,
            choice: Mutex::new(prefs),
        }
    }

    /// Tells this media apart from a later one of the same server.
    pub fn token(&self) -> usize {
        Arc::as_ptr(&self.hub) as usize
    }

    /// The capture ended on its own; nothing more is sent.
    pub fn ended(&self) -> bool {
        self.hub.ended.load(Ordering::Relaxed)
    }

    /// The sound capture broke during the share; the video goes on (FR-7.84).
    pub fn sound_failed(&self) -> bool {
        self.hub.sound_failed.load(Ordering::Relaxed)
    }

    pub fn set_paused(&self, paused: bool) {
        let was = self.hub.paused.swap(paused, Ordering::Relaxed);
        if was && !paused {
            // Viewers may have dropped frames while nothing came; restart cleanly.
            self.hub.keyframe.store(true, Ordering::Relaxed);
        }
    }

    /// Applies new picks from the Quality menu within a frame or two (FR-7.39): the share
    /// starts over at the new ceiling, with a keyframe when the size changes.
    pub fn set_prefs(&self, prefs: QualityPrefs) {
        *lock(&self.hub.upload) = prefs.upload_limit_kbps().map(RateLimit::new);
        *lock(&self.hub.prefs) = Some(prefs);
        *lock(&self.choice) = prefs;
    }

    /// The sharer's current picks: those the share started with or the last Quality menu change.
    pub fn choice(&self) -> QualityPrefs {
        *lock(&self.choice)
    }

    /// Sends `source`'s sound along while sound is on ([`Self::set_sound`]); at most one source.
    pub fn start_sound(&self, source: Box<dyn SoundSource>) {
        let hub = self.hub.clone();
        let spawned = thread::Builder::new()
            .name("screen-sound".into())
            .spawn(move || sound_loop(&hub, source));
        if let Err(e) = spawned {
            tracing::error!(error = %e, "screen share sound thread did not start");
        }
    }

    /// Turns sending the sound on or off (FR-2.45).
    pub fn set_sound(&self, on: bool) {
        self.hub.sound.store(on, Ordering::Relaxed);
    }

    /// Starts sending to `session` over its screen stream; the returned link ends it on drop.
    /// The first viewer that cannot play AV1, if any; the encode thread switches codecs with
    /// the next frame (FR-7.58).
    pub fn set_av1_blocker(&self, viewer: Option<u32>) {
        *lock(&self.hub.av1_blocker) = viewer;
    }

    /// Records what this share sends for the packet inspector (FR-7.101); call it once, before
    /// any viewer is added.
    pub fn set_media_tap(&self, tap: crate::inspector::MediaTapSink) {
        let _ = self.hub.tap.set(tap);
    }

    /// Goes back to the encoder before a load fallback; false when the share offers no Undo.
    pub fn undo_encoder_switch(&self) -> bool {
        let offered = lock(&self.hub.stats).switched.is_some_and(|s| s.undo);
        if offered {
            self.hub.undo.store(true, Ordering::Relaxed);
        }
        offered
    }

    /// Sends the share to `session` in the frame version and codecs it can play.
    pub fn add_viewer(
        &self,
        rt: &tokio::runtime::Handle,
        session: u32,
        caps: ViewerCaps,
        send: SendStream,
        recv: RecvStream,
    ) -> ViewerLink {
        let queue = Arc::new(ViewerQueue::new());
        lock(&self.hub.viewers).insert(session, queue.clone());
        self.hub.keyframe.store(true, Ordering::Relaxed);
        let writer = rt.spawn(write_frames(queue, self.hub.clone(), send, caps));
        let hub = self.hub.clone();
        let requests = rt.spawn(read_requests(hub, recv));
        ViewerLink {
            hub: self.hub.clone(),
            session,
            tasks: [writer, requests],
        }
    }

    /// A queue of every frame for a sender other than a direct stream: the relay broadcast
    /// (spec 07, FR-7.41) takes the share once, like one more viewer under `key`. The queue
    /// loses layers when the upload lags, as a direct viewer's would.
    pub fn subscribe(&self, key: u32) -> Subscription {
        let queue = Arc::new(ViewerQueue::new());
        lock(&self.hub.viewers).insert(key, queue.clone());
        self.hub.keyframe.store(true, Ordering::Relaxed);
        Subscription {
            hub: self.hub.clone(),
            key,
            queue,
        }
    }

    /// The last keyframe as the small picture the sharer's bar shows (issue #163).
    pub fn thumbnail(&self) -> Option<ShareThumbnail> {
        lock(&self.hub.thumbnail)
            .as_ref()
            .and_then(super::thumbnail::thumbnail)
    }

    pub fn stats(&self) -> ScreenMediaStats {
        let mut stats = lock(&self.hub.stats).clone();
        let base_fps = self.hub.step_fps.load(Ordering::Relaxed);
        let top = self.hub.top_layer.load(Ordering::Relaxed);
        let now = Instant::now();
        stats.viewers = lock(&self.hub.viewers)
            .iter()
            .filter(|(key, _)| **key != BROADCAST_KEY)
            .map(|(session, queue)| {
                let layer = queue.with_policy(super::fanout::Policy::max_layer);
                ViewerMediaStats {
                    session: *session,
                    max_layer: layer,
                    // Every layer below the top one halves the frame rate (fanout).
                    fps: base_fps >> top.saturating_sub(layer),
                    struggling: queue.with_policy(super::fanout::Policy::struggling),
                    slow: queue.with_policy(|p| p.slow(now)),
                    codec: None,
                    path: ViewerPath::Direct,
                }
            })
            .collect();
        stats
    }

    /// Throttles sending to `viewer`, or to all viewers together with `None` (test hook).
    #[cfg(feature = "test-backend")]
    pub fn set_upload_limit(&self, viewer: Option<u32>, kbps: Option<u32>) {
        let limit = kbps.map(RateLimit::new);
        match viewer {
            None => *lock(&self.hub.limit) = limit,
            Some(session) => {
                if let Some(queue) = lock(&self.hub.viewers).get(&session) {
                    *lock(&queue.limit) = limit;
                }
            }
        }
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        crate::crash::clear_context("screen share");
        self.hub.stop.store(true, Ordering::Relaxed);
    }
}

/// A viewer being sent to; dropping it closes the viewer's stream.
pub(crate) struct ViewerLink {
    hub: Arc<Hub>,
    session: u32,
    tasks: [JoinHandle<()>; 2],
}

impl Drop for ViewerLink {
    fn drop(&mut self) {
        lock(&self.hub.viewers).remove(&self.session);
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// The next frame for `queue` that a reader of `av1` can play, once the upload limits allow
/// sending `header_len` + payload bytes.
async fn paced_next(queue: &ViewerQueue, hub: &Hub, header_len: usize, av1: bool) -> Arc<Frame> {
    let frame = loop {
        let frame = queue.next().await;
        if av1 || frame.header.kind != FrameKind::Video(Codec::Av1) {
            break frame;
        }
        // Left over from before the switch to VP9 for this viewer; the VP9 encoder starts
        // with a keyframe, and the viewer decodes nothing before it.
    };
    let bytes = header_len + frame.payload.len();
    let now = Instant::now();
    let wait = [&queue.limit, &hub.limit, &hub.upload]
        .iter()
        .filter_map(|limit| lock(limit).as_mut().map(|l| l.take(bytes, now)))
        .max()
        .unwrap_or_default();
    if !wait.is_zero() {
        tokio::time::sleep(wait).await;
    }
    frame
}

/// A frame queue from [`Media::subscribe`]; dropping it leaves the share.
pub(crate) struct Subscription {
    hub: Arc<Hub>,
    key: u32,
    queue: Arc<ViewerQueue>,
}

impl Subscription {
    /// The description this share sends to a media-profile viewer, for the last video frame.
    pub(crate) fn description(&self, video: FrameHeader) -> Description {
        media_description(
            video,
            self.hub.top_layer.load(Ordering::Relaxed),
            self.hub.step_fps.load(Ordering::Relaxed),
            self.hub.sound.load(Ordering::Relaxed),
        )
    }

    /// The next frame to send, once the upload limits allow it. Relay units carry frame
    /// version 2, and while a viewer that cannot play AV1 watches (on any path), AV1 frames
    /// left from before the switch to VP9 are skipped (FR-7.58).
    pub async fn next(&self) -> Arc<Frame> {
        let av1 = lock(&self.hub.av1_blocker).is_none();
        paced_next(&self.queue, &self.hub, wire::MAX_HEADER_LEN, av1).await
    }

    /// Asks the encoder for a keyframe (a new subscriber at the relay, or a rekey).
    pub fn request_keyframe(&self) {
        self.hub.request_keyframe();
    }

    /// The next frame is a keyframe, without waiting out the request pause: a new share key
    /// takes effect only at a keyframe (FR-7.44).
    pub fn force_keyframe(&self) {
        self.hub.keyframe.store(true, Ordering::Relaxed);
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        lock(&self.hub.viewers).remove(&self.key);
    }
}

async fn write_frames(
    queue: Arc<ViewerQueue>,
    hub: Arc<Hub>,
    mut send: SendStream,
    caps: ViewerCaps,
) {
    let format = if caps.media {
        wire::Format::Media
    } else {
        wire::Format::Legacy(caps.wire)
    };
    let mut writer = wire::FrameWriter::new(&mut send, format).with_tap(hub.tap.get().cloned());
    let mut video = None;
    let mut description = None;
    loop {
        let frame = paced_next(&queue, &hub, wire::MAX_HEADER_LEN, caps.av1).await;
        if matches!(frame.header.kind, FrameKind::Video(_)) {
            video = Some(frame.header);
        }
        if caps.media
            && let Some(video) = video
        {
            let key = DescriptionKey {
                width: video.width,
                height: video.height,
                codec: video.kind,
                top_layer: hub.top_layer.load(Ordering::Relaxed),
                fps: hub.step_fps.load(Ordering::Relaxed),
                sound: hub.sound.load(Ordering::Relaxed),
            };
            if description != Some(key) {
                let wanted = media_description(video, key.top_layer, key.fps, key.sound);
                if let Err(e) = writer.write_description(&wanted).await {
                    tracing::debug!(error = %e, "screen stream description to a viewer failed");
                    return;
                }
                description = Some(key);
                // The viewer applies a new description at a keyframe, so ask for one.
                hub.keyframe.store(true, Ordering::Relaxed);
            }
        }
        if let Err(e) = writer.write_frame(&frame).await {
            tracing::debug!(error = %e, "screen stream to a viewer ended");
            return;
        }
    }
}

/// What a media description depends on; comparing this every frame avoids building a new
/// description (and allocating its track list) unless something actually changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DescriptionKey {
    width: u16,
    height: u16,
    codec: FrameKind,
    top_layer: u8,
    fps: u32,
    sound: bool,
}

/// The description of what this share sends to a media viewer: one video track per temporal
/// layer the encoder can emit, plus the audio track while the share has sound (FR-7.95).
pub(crate) fn media_description(
    video: FrameHeader,
    top_layer: u8,
    fps: u32,
    sound: bool,
) -> Description {
    let FrameKind::Video(codec) = video.kind else {
        // Callers only pass a video header; keep the profile model valid if that ever changes.
        return Description {
            kind: StreamKind::Screen,
            timebase: 1,
            id: None,
            tracks: vec![Track::Video(VideoTrack {
                channel: profile::CHANNEL_VIDEO_BASE,
                codec: VideoCodec::Vp9,
                layer: 0,
                width: video.width.max(1),
                height: video.height.max(1),
                rate: 30.0,
            })],
        };
    };
    let codec = match codec {
        Codec::Vp9 => VideoCodec::Vp9,
        Codec::Av1 => VideoCodec::Av1,
        // hwcodec's enums are open for additions; Mumcord itself only creates AV1 and VP9.
        // Anything else is treated like VP9, the codec every viewer plays.
        _ => VideoCodec::Vp9,
    };
    let rate = if fps == 0 {
        30.0
    } else {
        f32::from(u16::try_from(fps).unwrap_or(u16::MAX))
    };
    let top = top_layer.min(profile::MAX_LAYER);
    let mut tracks: Vec<Track> = (0..=top)
        .map(|layer| {
            Track::Video(VideoTrack {
                channel: profile::CHANNEL_VIDEO_BASE + u16::from(layer),
                codec,
                layer,
                width: video.width.max(1),
                height: video.height.max(1),
                rate,
            })
        })
        .collect();
    if sound {
        tracks.push(Track::Audio(AudioTrack {
            channel: profile::CHANNEL_AUDIO,
            codec: AudioCodec::Opus,
            rate: SAMPLE_RATE,
            bitrate: u32::try_from(SHARE_BITRATE_BPS / 1000).unwrap_or(96),
        }));
    }
    Description {
        kind: StreamKind::Screen,
        timebase: 1,
        id: None,
        tracks,
    }
}

/// Reads what the viewer sends back: keyframe requests after it lost frames.
async fn read_requests(hub: Arc<Hub>, mut recv: RecvStream) {
    let mut byte = [0u8; 1];
    loop {
        match recv.read(&mut byte).await {
            Ok(None) => return,
            Ok(Some(_)) if byte[0] == wire::KEYFRAME_REQUEST => hub.request_keyframe(),
            Ok(Some(_)) => {
                tracing::debug!(byte = byte[0], "ignoring an unknown screen stream request")
            }
            Err(e) => {
                tracing::debug!(error = %e, "screen stream from a viewer ended");
                return;
            }
        }
    }
}

/// Frames and bytes of the last second, for [`ScreenMediaStats`].
struct Meter {
    since: Instant,
    frames: u32,
    bytes: usize,
    encode: Duration,
    encoded: u32,
}

impl Meter {
    fn new(now: Instant) -> Self {
        Self {
            since: now,
            frames: 0,
            bytes: 0,
            encode: Duration::ZERO,
            encoded: 0,
        }
    }
}

fn encode_loop(
    hub: &Hub,
    mut capture: Box<dyn CaptureSource>,
    prefs: QualityPrefs,
    make_encoder: &EncoderFactory,
) {
    let start = hub.epoch;
    let mut steps = Steps::new(prefs, Codec::Vp9);
    let mut encoder: Option<Box<dyn VideoEncoder>> = None;
    let mut codecs = CodecChoice::new(make_encoder.offers_av1);
    let mut meter = Meter::new(start);
    let mut keyframes = KeyframeGate::default();
    let mut encode_avg = 0.0_f64;
    let mut late = 0_u32;
    let mut frames_total = 0_u64;
    let mut dropped_total = 0_u64;
    let mut next = start;
    while !hub.stop.load(Ordering::Relaxed) {
        if capture.ended() {
            hub.ended.store(true, Ordering::Relaxed);
            return;
        }
        if let Some(prefs) = lock(&hub.prefs).take() {
            let screen_content_changed = prefs.optimize != steps.prefs().optimize;
            steps.set_prefs(prefs);
            if screen_content_changed && encoder.as_ref().is_some_and(|e| e.codec() == Codec::Av1) {
                // AV1's screen-content tools are set when the encoder starts; the new one
                // begins with a keyframe.
                encoder = None;
            }
        }
        let undo = hub.undo.swap(false, Ordering::Relaxed);
        let blocker = *lock(&hub.av1_blocker);
        if undo || blocker != codecs.blocker {
            if codecs.update(blocker, undo) {
                encoder = None;
            }
            lock(&hub.stats).switched = codecs.switched;
        }
        if steps.limit(hub.load().copies, Instant::now()) {
            log_quality(steps.quality());
        }
        let quality = steps.quality();
        let frame_time = Duration::from_secs(1) / quality.fps;
        next += frame_time;
        let now = Instant::now();
        if next > now {
            thread::sleep(next - now);
        } else {
            // Behind by more than a frame: skip ahead instead of rushing frames out.
            next = now;
            late = late.saturating_add(1);
        }
        if hub.paused.load(Ordering::Relaxed) {
            late = 0;
            continue;
        }
        let Some(picture) = capture.frame(quality.width, quality.height) else {
            continue;
        };
        let size = (picture.width(), picture.height());
        let mut keyframe = keyframes.due(
            hub.keyframe.swap(false, Ordering::Relaxed),
            hub.keyframe_requested.load(Ordering::Relaxed),
            Instant::now(),
        );
        if encoder
            .as_deref()
            .is_some_and(|enc| size_changed(enc, size))
        {
            encoder = None;
        }
        if encoder.is_none() {
            let config = EncoderConfig::new(size.0, size.1, quality.fps, quality.bitrate_kbps);
            match (make_encoder.open)(config, steps.prefs().optimize, codecs.want_av1()) {
                Ok((enc, opened)) => {
                    steps.set_codec(enc.codec());
                    encoder = Some(enc);
                    keyframe = true;
                    // The old encoder's times say nothing about the new one.
                    encode_avg = 0.0;
                    late = 0;
                    lock(&hub.stats).switched = codecs.opened(opened);
                }
                Err(e) => {
                    tracing::error!(error = %e, "screen share encoder did not start");
                    return;
                }
            }
        }
        let Some(enc) = encoder.as_mut() else {
            continue;
        };
        if let Err(e) = reconfigure(enc.as_mut(), steps.quality()) {
            // Opening anew falls through to the next encoder of the selection.
            tracing::warn!(error = %e, "screen share encoder refused the new quality; opening it again");
            encoder = None;
            continue;
        }
        hub.step_fps.store(quality.fps, Ordering::Relaxed);
        let top_layer = enc.temporal_layers().saturating_sub(1);
        hub.top_layer.store(top_layer, Ordering::Relaxed);
        let codec = enc.codec();
        let pts =
            i64::try_from(Instant::now().duration_since(start).as_millis()).unwrap_or(i64::MAX);
        let began = Instant::now();
        let encoded = match enc.encode(&picture, pts, keyframe) {
            Ok(encoded) => encoded,
            Err(e) => {
                tracing::warn!(error = %e, "screen share frame not encoded");
                hub.keyframe.store(true, Ordering::Relaxed);
                continue;
            }
        };
        if let Some(delay) = crate::test_hooks::encode_delay() {
            thread::sleep(delay);
        }
        let took = began.elapsed();
        encode_avg = encode_avg * 0.9 + took.as_secs_f64() * 0.1;
        meter.encode += took;
        meter.encoded += 1;
        let now = Instant::now();
        for out in encoded {
            meter.frames += 1;
            meter.bytes += out.data.len();
            if out.keyframe {
                keyframes.sent(now);
                hub.keyframe_requested.store(false, Ordering::Relaxed);
                lock(&hub.stats).keyframes += 1;
                // The bar shows the last keyframe, so the picture is only the size the encoder was
                // given; the sharer's own client does not decode anything for it.
                lock(&hub.thumbnail).replace(picture.clone());
            }
            fan_out(hub, to_frame(out, size, codec), top_layer, now);
        }
        let busy = encode_avg > frame_time.as_secs_f64() * ENCODE_BUDGET;
        let dropped = std::mem::take(&mut late);
        dropped_total += u64::from(dropped);
        let frame_load = FrameLoad {
            encode: took,
            budget: frame_time,
            busy,
            dropped,
        };
        if codecs.load(frame_load, now) {
            encoder = None;
        }
        let load = Load {
            // Software AV1 falls back to VP9 instead of lowering the quality (FR-7.57).
            encoder_busy: busy && !codecs.on_software_av1(),
            ..hub.load()
        };
        if steps.observe(load, now) {
            log_quality(steps.quality());
        }
        let window = now.duration_since(meter.since);
        if window >= Duration::from_secs(1) {
            // The window closes on the first frame after a full second, so at 15 fps it spans 16
            // frames (1.07 s); per second, not per window, or the rates read about 7% high.
            let seconds = window.as_secs_f64();
            frames_total += u64::from(meter.frames);
            let mut stats = lock(&hub.stats);
            stats.step = steps.step();
            stats.quality = steps.quality().label();
            stats.lowered = steps.lowered();
            (stats.width, stats.height) = size;
            stats.fps = (f64::from(meter.frames) / seconds).round() as u32;
            stats.kbps = (meter.bytes as f64 * 8.0 / 1000.0 / seconds).round() as u32;
            stats.encode_ms = meter.encode.as_secs_f64() * 1000.0 / f64::from(meter.encoded.max(1));
            stats.frames_total = frames_total;
            stats.dropped_total = dropped_total;
            drop(stats);
            meter = Meter::new(now);
        }
    }
}

/// Which codec the share runs and why (FR-7.57, FR-7.58). It decides; the encode thread
/// reopens the encoder (with a keyframe, at the same size) whenever a method says so.
struct CodecChoice {
    /// The selection has an AV1 encoder that opened, as far as known.
    av1_possible: bool,
    /// The encoder running now.
    active: Option<ActiveEncoder>,
    /// A viewer that cannot play AV1.
    blocker: Option<u32>,
    /// Load fallbacks in this share; Undo ends with the second.
    load_fallbacks: u32,
    /// VP9 because software AV1 could not keep up, until Undo.
    load_hold: bool,
    monitor: LoadMonitor,
    /// Why the next encoder is opened, for the notice.
    pending: Option<SwitchReason>,
    /// The notice of the switch that still holds.
    switched: Option<EncoderSwitch>,
}

impl CodecChoice {
    fn new(offers_av1: bool) -> Self {
        Self {
            av1_possible: offers_av1,
            active: None,
            blocker: None,
            load_fallbacks: 0,
            load_hold: false,
            monitor: LoadMonitor::default(),
            pending: None,
            switched: None,
        }
    }

    fn want_av1(&self) -> bool {
        self.av1_possible && !self.load_hold && self.blocker.is_none()
    }

    fn on_av1(&self) -> bool {
        self.active.is_some_and(|a| a.codec == Codec::Av1)
    }

    fn on_software_av1(&self) -> bool {
        self.active
            .is_some_and(|a| a.codec == Codec::Av1 && a.gpu.is_none())
    }

    /// The running encoder no longer fits what is wanted.
    fn needs_reopen(&self) -> bool {
        self.active.is_some() && self.on_av1() != self.want_av1()
    }

    /// The current AV1 blocker and whether the sharer pressed Undo; true when the encoder has
    /// to change.
    fn update(&mut self, blocker: Option<u32>, undo: bool) -> bool {
        if blocker != self.blocker {
            self.blocker = blocker;
            let on_av1 = self.on_av1();
            match (blocker, self.switched.as_mut()) {
                (Some(session), _) if on_av1 => {
                    self.pending = Some(SwitchReason::Viewer { session });
                }
                (Some(session), Some(switch))
                    if matches!(switch.reason, SwitchReason::Viewer { .. }) =>
                {
                    switch.reason = SwitchReason::Viewer { session };
                }
                _ => {}
            }
        }
        if undo && self.switched.is_some_and(|s| s.undo) {
            self.load_hold = false;
            if !self.needs_reopen() {
                // A viewer still holds the share on VP9; the load notice is over all the same.
                self.switched = None;
            }
        }
        self.needs_reopen()
    }

    /// One encoded frame; true when software AV1 could not keep up and the share falls back.
    fn load(&mut self, frame: FrameLoad, now: Instant) -> bool {
        if !self.on_software_av1() {
            return false;
        }
        let Some(details) = self.monitor.frame(frame, now) else {
            return false;
        };
        tracing::info!(
            encode_ms = details.encode_ms,
            budget_ms = details.budget_ms,
            dropped = details.dropped,
            "software AV1 cannot keep up; switching the screen share to VP9"
        );
        self.load_fallbacks += 1;
        self.load_hold = true;
        self.pending = Some(SwitchReason::Load(details));
        true
    }

    /// The encoder that just opened; returns the notice that holds now.
    fn opened(&mut self, opened: ActiveEncoder) -> Option<EncoderSwitch> {
        let asked_av1 = self.want_av1();
        let from = self.active.replace(opened);
        self.monitor.reset();
        if asked_av1 && opened.codec != Codec::Av1 {
            // Every AV1 encoder failed to open; staying on VP9 avoids reopening each frame.
            self.av1_possible = false;
        }
        match (self.pending.take(), from) {
            (Some(reason), Some(from)) if opened.codec == Codec::Vp9 => {
                self.switched = Some(EncoderSwitch {
                    reason,
                    from,
                    to: opened,
                    undo: matches!(reason, SwitchReason::Load(_)) && self.load_fallbacks == 1,
                });
            }
            _ if opened.codec == Codec::Av1 => self.switched = None,
            _ => {}
        }
        self.switched
    }
}

fn log_quality(q: Quality) {
    tracing::info!(
        width = q.width,
        height = q.height,
        fps = q.fps,
        "screen share quality changed"
    );
}

/// Whether a picture of `size` needs a new encoder. A size change always opens one instead of
/// resizing the running encoder: libvpx corrupts its heap when a running multi-threaded VP9
/// encoder with temporal layers is reconfigured to another size (#931, `STATUS_HEAP_CORRUPTION`
/// on Windows), and a hardware encoder may refuse a size it would not open at either (AMF wants
/// 64x16 blocks), so opening anew also falls through to the next encoder. The new encoder starts
/// on a keyframe, which a size change needs anyway because not every WebCodecs decoder follows a
/// size change on an inter frame.
fn size_changed(enc: &dyn VideoEncoder, size: (u32, u32)) -> bool {
    let current = enc.config();
    (current.width, current.height) != size
}

/// Moves the encoder to the step's frame rate and bitrate; its size is fixed (see
/// [`size_changed`]).
fn reconfigure(enc: &mut dyn VideoEncoder, quality: Quality) -> hwcodec::Result<()> {
    let current = enc.config();
    if current.fps != quality.fps {
        enc.set_fps(quality.fps)?;
    }
    if current.bitrate_kbps != quality.bitrate_kbps {
        enc.set_bitrate(quality.bitrate_kbps)?;
    }
    Ok(())
}

fn sound_loop(hub: &Hub, mut source: Box<dyn SoundSource>) {
    let mut encoder = match share_encoder() {
        Ok(encoder) => encoder,
        Err(e) => {
            tracing::error!(error = %e, "screen share sound encoder did not start");
            return;
        }
    };
    let packet_time = Duration::from_micros(
        (encoder.packet_duration().frames() * FRAME_SAMPLES) as u64 * 1_000_000
            / u64::from(SAMPLE_RATE),
    );
    let mut frame = [0.0; FRAME_SAMPLES];
    let mut out = [0u8; MAX_PACKET_BYTES];
    let mut sending = false;
    while !hub.stop.load(Ordering::Relaxed) {
        if !source.next_frame(&mut frame, SOUND_WAIT) {
            if source.failed() {
                hub.sound_failed.store(true, Ordering::Relaxed);
                return;
            }
            continue;
        }
        if !hub.sound.load(Ordering::Relaxed) || hub.paused.load(Ordering::Relaxed) {
            if sending {
                // The next sound is a new stream; no half packet or old codec state in front.
                if let Err(e) = encoder.reset() {
                    tracing::warn!(error = %e, "screen share sound encoder reset failed");
                }
                sending = false;
            }
            continue;
        }
        sending = true;
        let len = match encoder.push_frame(&frame, &mut out) {
            Ok(Some(len)) => len,
            Ok(None) => continue,
            Err(e) => {
                tracing::warn!(error = %e, "screen share sound not encoded");
                continue;
            }
        };
        let now = Instant::now();
        // The packet's first sample was captured one packet before its last.
        let captured = now.duration_since(hub.epoch).saturating_sub(packet_time);
        fan_out(
            hub,
            sound_frame(&out[..len], captured),
            hub.top_layer.load(Ordering::Relaxed),
            now,
        );
    }
}

fn sound_frame(packet: &[u8], captured: Duration) -> Frame {
    Frame {
        header: FrameHeader {
            kind: FrameKind::Audio,
            keyframe: false,
            temporal_layer: 0,
            timestamp_us: u64::try_from(captured.as_micros()).unwrap_or(u64::MAX),
            width: 0,
            height: 0,
            payload_len: u32::try_from(packet.len()).unwrap_or(u32::MAX),
        },
        payload: packet.to_vec(),
    }
}

fn fan_out(hub: &Hub, frame: Frame, top_layer: u8, now: Instant) {
    let frame = Arc::new(frame);
    let viewers: Vec<Arc<ViewerQueue>> = lock(&hub.viewers).values().cloned().collect();
    for queue in viewers {
        if queue.push(frame.clone(), top_layer, now).need_keyframe {
            hub.request_keyframe();
        }
    }
}

fn to_frame(out: EncodedFrame, (width, height): (u32, u32), codec: Codec) -> Frame {
    let payload_len = u32::try_from(out.data.len()).unwrap_or(u32::MAX);
    Frame {
        header: FrameHeader {
            kind: FrameKind::Video(codec),
            keyframe: out.keyframe,
            temporal_layer: out.temporal_layer,
            timestamp_us: u64::try_from(out.pts).unwrap_or_default() * 1000,
            width: u16::try_from(width).unwrap_or(u16::MAX),
            height: u16::try_from(height).unwrap_or(u16::MAX),
            payload_len,
        },
        payload: out.data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default share's steps (1080p30 → 720p30 → 720p15 → 480p15).
    #[cfg(feature = "vp9")]
    fn steps() -> Steps {
        Steps::new(QualityPrefs::default(), Codec::Vp9)
    }

    /// The lowest quality step (480p15).
    #[cfg(feature = "vp9")]
    const FLOOR: usize = 3;

    #[test]
    fn media_description_lists_every_layer_and_the_audio_track() {
        let video = FrameHeader {
            kind: FrameKind::Video(Codec::Av1),
            keyframe: true,
            temporal_layer: 2,
            timestamp_us: 0,
            width: 1920,
            height: 1080,
            payload_len: 1,
        };
        let description = media_description(video, 2, 30, true);
        assert_eq!(description.kind, StreamKind::Screen);
        assert_eq!(description.tracks.len(), 4);
        for (at, track) in description.tracks[..3].iter().enumerate() {
            let Track::Video(track) = track else {
                panic!("layer {at} is not video");
            };
            assert_eq!(track.channel, 1 + at as u16);
            assert_eq!(track.layer, at as u8);
            assert_eq!(track.codec, VideoCodec::Av1);
            assert_eq!((track.width, track.height), (1920, 1080));
            assert_eq!(track.rate, 30.0);
        }
        let Track::Audio(audio) = description.tracks[3] else {
            panic!("no audio track");
        };
        assert_eq!(audio.channel, profile::CHANNEL_AUDIO);
        assert_eq!(audio.bitrate, 96);
    }

    #[test]
    fn media_description_has_no_audio_while_the_share_has_no_sound() {
        let video = FrameHeader {
            kind: FrameKind::Video(Codec::Vp9),
            keyframe: false,
            temporal_layer: 0,
            timestamp_us: 0,
            width: 640,
            height: 360,
            payload_len: 1,
        };
        let description = media_description(video, 9, 0, false);
        assert_eq!(
            description.tracks.len(),
            usize::from(profile::MAX_LAYER) + 1
        );
        assert!(
            description
                .tracks
                .iter()
                .all(|track| matches!(track, Track::Video(_)))
        );
        let Some(Track::Video(last)) = description.tracks.last() else {
            panic!("no video track");
        };
        assert_eq!(last.layer, profile::MAX_LAYER);
        assert_eq!(last.rate, 30.0, "a missing rate falls back to 30 Hz");
    }

    #[test]
    fn viewer_stats_get_the_share_codec_and_their_path() {
        let mut stats = ScreenMediaStats {
            viewers: vec![
                ViewerMediaStats {
                    session: 3,
                    ..ViewerMediaStats::default()
                },
                ViewerMediaStats {
                    session: 7,
                    ..ViewerMediaStats::default()
                },
            ],
            ..ScreenMediaStats::default()
        };
        stats.add_viewer_paths(None, |_| ViewerPath::Direct);
        assert_eq!(stats.viewers[0].codec, None, "no encoder opened yet");
        let av1 = ActiveEncoder {
            codec: Codec::Av1,
            gpu: None,
        };
        stats.add_viewer_paths(Some(av1), |session| {
            if session == 7 {
                ViewerPath::Relay
            } else {
                ViewerPath::Direct
            }
        });
        let got: Vec<_> = stats.viewers.iter().map(|v| (v.codec, v.path)).collect();
        assert_eq!(
            got,
            [
                (Some(Codec::Av1), ViewerPath::Direct),
                (Some(Codec::Av1), ViewerPath::Relay)
            ]
        );
    }

    struct Ending;
    impl CaptureSource for Ending {
        fn frame(&mut self, _: u32, _: u32) -> Option<hwcodec::I420Frame> {
            None
        }
        fn ended(&self) -> bool {
            true
        }
    }

    #[test]
    fn media_keeps_the_current_choice_for_the_quality_menu() {
        use mumcord_store::{ScreenFps, ScreenResolution};
        let start = QualityPrefs {
            resolution: ScreenResolution::P720,
            ..QualityPrefs::default()
        };
        let media = Media::start(Box::new(Ending), start, vp9_encoder());
        assert_eq!(media.choice(), start);
        let changed = QualityPrefs {
            resolution: ScreenResolution::P1440,
            fps: ScreenFps::Fps60,
            ..start
        };
        media.set_prefs(changed);
        assert_eq!(media.choice(), changed);
    }

    #[test]
    fn media_reports_a_capture_that_ended() {
        let media = Media::start(Box::new(Ending), QualityPrefs::default(), vp9_encoder());
        let deadline = Instant::now() + Duration::from_secs(5);
        while !media.ended() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(media.ended());
    }

    struct BrokenSound;
    impl SoundSource for BrokenSound {
        fn next_frame(&mut self, _: &mut mumcord_audio::Frame, _: Duration) -> bool {
            false
        }
        fn failed(&self) -> bool {
            true
        }
    }

    #[test]
    fn media_reports_a_broken_sound_capture() {
        let media = Media::start(Box::new(Ending), QualityPrefs::default(), vp9_encoder());
        assert!(!media.sound_failed());
        media.start_sound(Box::new(BrokenSound));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !media.sound_failed() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(media.sound_failed());
    }

    #[test]
    fn a_keyframe_request_waits_out_the_pause_but_is_kept() {
        let now = Instant::now();
        let mut gate = KeyframeGate::default();
        assert!(gate.due(false, true, now), "the first request is served");
        gate.sent(now);
        assert!(!gate.due(false, true, now + Duration::from_millis(500)));
        assert!(gate.due(true, false, now), "a join always gets one");
        assert!(gate.due(false, true, now + KEYFRAME_REQUEST_PAUSE));
        assert!(!gate.due(false, false, now + KEYFRAME_REQUEST_PAUSE));
    }

    /// Software AV1 behind the encoder trait, with screen-content tools for "Sharp text".
    #[cfg(feature = "desktop-codecs")]
    fn av1_encoder(screen_content: Arc<Mutex<Vec<bool>>>) -> EncoderFactory {
        EncoderFactory {
            offers_av1: true,
            open: Box::new(move |config, optimize, _| {
                let options = hwcodec::Av1Options::new(optimize == ScreenOptimize::Text);
                lock(&screen_content).push(options.screen_content);
                Ok((
                    super::super::codecs::open_av1(config, options)?,
                    SOFTWARE_AV1,
                ))
            }),
        }
    }

    const SOFTWARE_AV1: ActiveEncoder = ActiveEncoder {
        codec: Codec::Av1,
        gpu: None,
    };
    const SOFTWARE_VP9: ActiveEncoder = ActiveEncoder {
        codec: Codec::Vp9,
        gpu: None,
    };

    /// An encoder that only takes time: one tiny frame per picture after `delay`.
    struct Fake {
        codec: Codec,
        config: EncoderConfig,
        delay: Duration,
        /// Like AMF: sizes must be multiples of this, at open and on resize.
        blocks: Option<(u32, u32)>,
    }

    impl Fake {
        fn check_size(&self, width: u32, height: u32) -> hwcodec::Result<()> {
            match self.blocks {
                Some((bw, bh)) if !width.is_multiple_of(bw) || !height.is_multiple_of(bh) => {
                    Err(hwcodec::Error::HardwareUnavailable {
                        encoder: hwcodec::HardwareEncoder::Amf,
                        reason: format!("{width}x{height} is not aligned"),
                    })
                }
                _ => Ok(()),
            }
        }
    }

    impl VideoEncoder for Fake {
        fn codec(&self) -> Codec {
            self.codec
        }
        fn config(&self) -> EncoderConfig {
            self.config
        }
        fn temporal_layers(&self) -> u8 {
            1
        }
        fn encode(
            &mut self,
            _: &I420Frame,
            pts: i64,
            keyframe: bool,
        ) -> hwcodec::Result<Vec<EncodedFrame>> {
            thread::sleep(self.delay);
            Ok(vec![EncodedFrame {
                data: vec![0],
                keyframe,
                temporal_layer: 0,
                pts,
            }])
        }
        fn set_resolution(&mut self, _: u32, _: u32) -> hwcodec::Result<()> {
            panic!("the share opens a new encoder for a new size (#931)");
        }
        fn set_bitrate(&mut self, kbps: u32) -> hwcodec::Result<()> {
            self.config.bitrate_kbps = kbps;
            Ok(())
        }
        fn set_fps(&mut self, fps: u32) -> hwcodec::Result<()> {
            self.config.fps = fps;
            Ok(())
        }
    }

    /// Software AV1 that takes `av1_delay` per frame, else VP9 at no cost; every open is logged.
    fn fake_encoders(av1_delay: Duration, opened: Arc<Mutex<Vec<Codec>>>) -> EncoderFactory {
        EncoderFactory {
            offers_av1: true,
            open: Box::new(move |config, _, av1| {
                let (active, delay) = if av1 {
                    (SOFTWARE_AV1, av1_delay)
                } else {
                    (SOFTWARE_VP9, Duration::ZERO)
                };
                lock(&opened).push(active.codec);
                let codec = active.codec;
                Ok((
                    Box::new(Fake {
                        codec,
                        config,
                        delay,
                        blocks: None,
                    }),
                    active,
                ))
            }),
        }
    }

    #[test]
    fn a_hardware_encoder_refusing_a_new_size_falls_back_to_the_next_one() {
        use mumcord_store::ScreenResolution;
        const AMD_AV1: ActiveEncoder = ActiveEncoder {
            codec: Codec::Av1,
            gpu: Some(super::super::GpuVendor::Amd),
        };
        let opened = Arc::new(Mutex::new(Vec::new()));
        let log = opened.clone();
        // The selection's order: AMD AV1 that wants 64x16 blocks, else VP9 in software.
        let factory = EncoderFactory {
            offers_av1: true,
            open: Box::new(move |config, _, _| {
                let amd = Fake {
                    codec: Codec::Av1,
                    config,
                    delay: Duration::ZERO,
                    blocks: Some((64, 16)),
                };
                if amd.check_size(config.width, config.height).is_ok() {
                    lock(&log).push(AMD_AV1);
                    return Ok((Box::new(amd), AMD_AV1));
                }
                lock(&log).push(SOFTWARE_VP9);
                let vp9 = Fake {
                    codec: Codec::Vp9,
                    config,
                    delay: Duration::ZERO,
                    blocks: None,
                };
                Ok((Box::new(vp9), SOFTWARE_VP9))
            }),
        };
        let prefs = QualityPrefs {
            resolution: ScreenResolution::P720,
            ..QualityPrefs::default()
        };
        let media = Media::start(
            Box::new(super::super::capture::TestPattern::default()),
            prefs,
            factory,
        );
        wait_for(&media, |s| s.fps > 0 && s.width == 1280);
        // 1080 is not a multiple of 16: the resize is refused and AMD does not open either.
        media.set_prefs(QualityPrefs {
            resolution: ScreenResolution::P1080,
            ..prefs
        });
        let stats = wait_for(&media, |s| s.width == 1920 && s.fps > 0);
        assert_eq!((stats.width, stats.height), (1920, 1080));
        assert_eq!(*lock(&opened), [AMD_AV1, SOFTWARE_VP9]);
    }

    /// A running encoder is never resized, shrinking or growing: libvpx corrupts its heap when
    /// a running VP9 encoder changes size (#931). `Fake` panics on a resize.
    #[test]
    fn a_size_change_opens_a_new_encoder() {
        use mumcord_store::ScreenResolution;
        let sizes = Arc::new(Mutex::new(Vec::new()));
        let log = sizes.clone();
        let factory = EncoderFactory {
            offers_av1: false,
            open: Box::new(move |config: EncoderConfig, _, _| {
                lock(&log).push((config.width, config.height));
                let vp9 = Fake {
                    codec: Codec::Vp9,
                    config,
                    delay: Duration::ZERO,
                    blocks: None,
                };
                Ok((Box::new(vp9) as Box<dyn VideoEncoder>, SOFTWARE_VP9))
            }),
        };
        let prefs = QualityPrefs {
            resolution: ScreenResolution::P1080,
            ..QualityPrefs::default()
        };
        let media = Media::start(
            Box::new(super::super::capture::TestPattern::default()),
            prefs,
            factory,
        );
        wait_for(&media, |s| s.fps > 0 && s.width == 1920);
        media.set_prefs(QualityPrefs {
            resolution: ScreenResolution::P720,
            ..prefs
        });
        wait_for(&media, |s| s.width == 1280);
        media.set_prefs(prefs);
        let stats = wait_for(&media, |s| s.width == 1920);
        assert_eq!((stats.width, stats.height), (1920, 1080));
        assert_eq!(*lock(&sizes), [(1920, 1080), (1280, 720), (1920, 1080)]);
        assert!(
            stats.keyframes >= 3,
            "every new encoder starts on a keyframe"
        );
    }

    #[test]
    fn a_vp9_only_viewer_switches_the_share_to_vp9_until_it_leaves() {
        let opened = Arc::new(Mutex::new(Vec::new()));
        let media = Media::start(
            Box::new(super::super::capture::TestPattern::default()),
            QualityPrefs::default(),
            fake_encoders(Duration::ZERO, opened.clone()),
        );
        wait_for(&media, |s| s.fps > 0);
        media.set_av1_blocker(Some(7));
        let stats = wait_for(&media, |s| s.switched.is_some());
        assert_eq!(
            stats.switched,
            Some(EncoderSwitch {
                reason: SwitchReason::Viewer { session: 7 },
                from: SOFTWARE_AV1,
                to: SOFTWARE_VP9,
                undo: false,
            })
        );
        assert!(!media.undo_encoder_switch(), "no Undo for a viewer switch");
        media.set_av1_blocker(None);
        let stats = wait_for(&media, |s| s.switched.is_none());
        assert_eq!(stats.switched, None);
        assert_eq!(*lock(&opened), [Codec::Av1, Codec::Vp9, Codec::Av1]);
    }

    #[test]
    fn the_relay_subscription_gets_no_av1_while_a_viewer_blocks_it() {
        let media = Media::start(
            Box::new(super::super::capture::TestPattern::default()),
            QualityPrefs::default(),
            fake_encoders(Duration::ZERO, Arc::default()),
        );
        let subscription = media.subscribe(BROADCAST_KEY);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime");
        let video = |frame: Arc<Frame>| match frame.header.kind {
            FrameKind::Video(codec) => Some(codec),
            FrameKind::Audio => None,
        };
        rt.block_on(async {
            while video(subscription.next().await) != Some(Codec::Av1) {}
            // A relay viewer that can only play VP9 joined (FR-7.58).
            media.set_av1_blocker(Some(7));
            for _ in 0..20 {
                let codec = video(subscription.next().await);
                assert_ne!(codec, Some(Codec::Av1), "AV1 after the blocker came");
            }
        });
    }

    #[test]
    fn av1_that_never_opens_is_not_asked_for_again() {
        let mut codecs = CodecChoice::new(true);
        assert!(codecs.want_av1());
        assert_eq!(codecs.opened(SOFTWARE_VP9), None);
        assert!(!codecs.want_av1());
        assert!(!codecs.update(Some(3), false), "already on VP9");
        assert!(!codecs.update(None, false), "nothing to go back to");
    }

    #[test]
    fn hardware_av1_never_falls_back_for_load() {
        let mut codecs = CodecChoice::new(true);
        codecs.opened(ActiveEncoder {
            codec: Codec::Av1,
            gpu: Some(super::super::GpuVendor::Nvidia),
        });
        let start = Instant::now();
        let behind = FrameLoad {
            encode: Duration::from_millis(80),
            budget: Duration::from_millis(33),
            busy: true,
            dropped: 1,
        };
        assert!((0..300).all(|n| !codecs.load(behind, start + Duration::from_millis(33 * n))));
    }

    #[test]
    fn software_av1_that_falls_behind_switches_to_vp9_with_undo() {
        use mumcord_store::{ScreenFps, ScreenResolution};
        let opened = Arc::new(Mutex::new(Vec::new()));
        // 15 fps leaves 66 ms per frame; 80 ms per AV1 frame is always behind.
        let media = Media::start(
            Box::new(super::super::capture::TestPattern::default()),
            QualityPrefs {
                resolution: ScreenResolution::P720,
                fps: ScreenFps::Fps15,
                ..QualityPrefs::default()
            },
            fake_encoders(Duration::from_millis(80), opened.clone()),
        );
        let started = Instant::now();
        let stats = wait_for(&media, |s| s.switched.is_some());
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "within 5 s (AC-7.38)"
        );
        let switch = stats.switched.expect("switched");
        let SwitchReason::Load(details) = switch.reason else {
            panic!("not a load switch: {switch:?}");
        };
        assert!(
            details.encode_ms >= 80.0 && details.budget_ms > 60.0,
            "{details:?}"
        );
        assert_eq!(
            (switch.from, switch.to, switch.undo),
            (SOFTWARE_AV1, SOFTWARE_VP9, true)
        );
        assert_eq!(
            stats.lowered, None,
            "AV1 falls back instead of lowering the quality"
        );
        assert!(media.undo_encoder_switch());
        wait_for(&media, |s| s.switched.is_none());
        assert_eq!(*lock(&opened), [Codec::Av1, Codec::Vp9, Codec::Av1]);
        // The second fallback of the share ends Undo.
        let stats = wait_for(&media, |s| s.switched.is_some());
        assert_eq!(stats.switched.map(|s| s.undo), Some(false));
        assert!(!media.undo_encoder_switch());
    }

    fn wait_for(media: &Media, what: impl Fn(&ScreenMediaStats) -> bool) -> ScreenMediaStats {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let stats = media.stats();
            if what(&stats) || Instant::now() > deadline {
                return stats;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    #[cfg(feature = "desktop-codecs")]
    #[test]
    fn picks_change_live_and_sharp_text_restarts_av1_with_screen_content() {
        use mumcord_store::{ScreenFps, ScreenResolution};
        let made = Arc::new(Mutex::new(Vec::new()));
        let prefs = QualityPrefs {
            resolution: ScreenResolution::P720,
            fps: ScreenFps::Fps15,
            ..QualityPrefs::default()
        };
        let media = Media::start(
            Box::new(super::super::capture::TestPattern::default()),
            prefs,
            av1_encoder(made.clone()),
        );
        let stats = wait_for(&media, |s| s.fps > 0);
        assert_eq!((stats.quality.as_str(), stats.lowered), ("720p15", None));
        let changed = Instant::now();
        media.set_prefs(QualityPrefs {
            resolution: ScreenResolution::P1080,
            optimize: ScreenOptimize::Text,
            ..prefs
        });
        let stats = wait_for(&media, |s| s.quality == "1080p15");
        assert_eq!(stats.quality, "1080p15");
        assert!(changed.elapsed() < Duration::from_secs(3), "applied live");
        assert_eq!(*lock(&made), [false, true]);
        assert!(stats.keyframes >= 2, "the new encoder starts on a keyframe");
    }

    /// Encodes the test pattern the way the encode loop does: 10 s at 720p30 (long enough for
    /// rate control to settle), 2 s at 720p15, then `seconds` at the floor; the kbps of each
    /// second at the floor. Full HD before them would only make the test slower.
    #[cfg(feature = "vp9")]
    fn floor_kbps(seconds: u32) -> Vec<usize> {
        let mut capture = super::super::capture::TestPattern::default();
        let mut encoder: Option<Box<dyn VideoEncoder>> = None;
        let mut pts = 0_i64;
        let mut per_second = Vec::new();
        for (step, seconds) in [(FLOOR - 2, 10), (FLOOR - 1, 2), (FLOOR, seconds)] {
            let quality = steps().at(step);
            for _ in 0..seconds {
                let mut bytes = 0;
                for _ in 0..quality.fps {
                    let picture = capture
                        .frame(quality.width, quality.height)
                        .expect("pattern");
                    let size = (picture.width(), picture.height());
                    if encoder
                        .as_deref()
                        .is_some_and(|enc| size_changed(enc, size))
                    {
                        encoder = None;
                    }
                    let keyframe = match encoder.as_mut() {
                        Some(enc) => {
                            reconfigure(enc.as_mut(), quality).expect("reconfigure");
                            false
                        }
                        None => {
                            encoder = Some(
                                super::super::codecs::open_vp9(EncoderConfig::new(
                                    size.0,
                                    size.1,
                                    quality.fps,
                                    quality.bitrate_kbps,
                                ))
                                .expect("encoder"),
                            );
                            true
                        }
                    };
                    let enc = encoder.as_mut().expect("encoder");
                    for out in enc.encode(&picture, pts, keyframe).expect("encode") {
                        bytes += out.data.len();
                    }
                    pts += 1000 / i64::from(quality.fps);
                }
                if step == FLOOR {
                    per_second.push(bytes * 8 / 1000);
                }
            }
        }
        per_second
    }

    /// A throttled viewer's upload is sized for the floor's bitrate, so no second, not even the
    /// one right after the step down, may overshoot it by much.
    #[cfg(feature = "vp9")]
    #[test]
    fn the_floor_stays_near_its_bitrate() {
        let per_second = floor_kbps(10);
        let target = steps().at(FLOOR).bitrate_kbps as usize;
        assert!(
            per_second.iter().all(|kbps| *kbps <= target * 11 / 10),
            "{per_second:?} kbit/s for a target of {target}"
        );
    }

    /// The kinds of the next `count` frames of `subscription`, in order.
    #[cfg(feature = "vp9")]
    async fn kinds(subscription: &Subscription, count: usize) -> Vec<FrameKind> {
        let mut kinds = Vec::with_capacity(count);
        for _ in 0..count {
            let frame = tokio::time::timeout(Duration::from_secs(10), subscription.next())
                .await
                .expect("a frame in time");
            kinds.push(frame.header.kind);
        }
        kinds
    }

    #[cfg(feature = "vp9")]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_subscriber_gets_the_sound_only_while_it_is_on() {
        use mumcord_store::{ScreenFps, ScreenResolution};
        let media = Media::start(
            Box::new(super::super::capture::TestPattern::default()),
            QualityPrefs {
                resolution: ScreenResolution::P720,
                fps: ScreenFps::Fps15,
                ..QualityPrefs::default()
            },
            vp9_encoder(),
        );
        let subscription = media.subscribe(7);
        assert_eq!(
            media
                .stats()
                .viewers
                .iter()
                .map(|v| v.session)
                .collect::<Vec<_>>(),
            [7],
            "a subscriber counts as a viewer"
        );
        media.start_sound(Box::new(super::super::capture::TestTone::new(440.0, 0.3)));
        media.set_sound(true);
        let mut video = None;
        while video.is_none() {
            let frame = subscription.next().await;
            if frame.header.kind != FrameKind::Audio {
                video = Some(frame.header);
            }
        }
        let video = video.expect("a picture");
        let has_audio = |description: &Description| {
            description
                .tracks
                .iter()
                .any(|t| matches!(t, Track::Audio(_)))
        };
        assert!(has_audio(&subscription.description(video)));
        // 20 ms packets at 15 fps: several sound frames come with every picture.
        let heard = kinds(&subscription, 60).await;
        assert!(heard.contains(&FrameKind::Audio) && heard.contains(&FrameKind::Video(Codec::Vp9)));

        media.set_sound(false);
        assert!(!has_audio(&subscription.description(video)));
        // What was sent before the switch may still be queued; after that only pictures come.
        let mut pictures = 0;
        let mut since_last_sound = 0;
        while pictures < 15 {
            match kinds(&subscription, 1).await[0] {
                FrameKind::Audio => since_last_sound = 0,
                FrameKind::Video(_) => {
                    pictures += 1;
                    since_last_sound += 1;
                }
            }
        }
        assert!(since_last_sound >= 10, "the sound stopped");

        // A pause ends with a keyframe, so viewers restart cleanly.
        media.set_paused(true);
        media.set_paused(false);
        subscription.request_keyframe();
        subscription.force_keyframe();
        let keyframe = loop {
            let frame = subscription.next().await;
            if frame.header.keyframe {
                break frame;
            }
        };
        assert_eq!(keyframe.header.kind, FrameKind::Video(Codec::Vp9));
        drop(subscription);
        assert!(media.stats().viewers.is_empty(), "the subscriber left");
    }

    #[test]
    fn relay_viewers_are_listed_with_their_reports() {
        let mut stats = ScreenMediaStats::default();
        let vp9 = ActiveEncoder {
            codec: Codec::Vp9,
            gpu: None,
        };
        stats.add_broadcast_viewers(
            Some(vp9),
            &[super::super::RelayViewer {
                session: 4,
                fps: 12,
                slow: true,
            }],
        );
        let viewer = &stats.viewers[0];
        assert_eq!(
            (viewer.session, viewer.fps, viewer.slow, viewer.struggling),
            (4, 12, true, false)
        );
        assert_eq!(viewer.max_layer, wire::MAX_TEMPORAL_LAYER);
        assert_eq!(
            (viewer.codec, viewer.path),
            (Some(Codec::Vp9), ViewerPath::Broadcast)
        );
    }

    #[test]
    fn a_description_for_a_sound_header_stays_a_valid_screen() {
        let audio = FrameHeader {
            kind: FrameKind::Audio,
            keyframe: false,
            temporal_layer: 0,
            timestamp_us: 0,
            width: 0,
            height: 0,
            payload_len: 1,
        };
        let description = media_description(audio, 2, 30, true);
        assert_eq!(description.kind, StreamKind::Screen);
        let [Track::Video(track)] = description.tracks.as_slice() else {
            panic!("one video track: {:?}", description.tracks);
        };
        assert_eq!(
            (track.codec, track.width, track.height, track.layer),
            (VideoCodec::Vp9, 1, 1, 0)
        );
    }

    /// Both ends of a direct connection over loopback.
    #[cfg(feature = "vp9")]
    async fn direct_pair() -> (mumcord_p2p::PeerConnection, mumcord_p2p::PeerConnection) {
        use mumble_client_protocol::pki_types::{
            CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer,
        };
        use mumble_client_protocol::{ClientIdentity, cert_hash};
        use mumcord_p2p::{P2p, P2pConfig};

        let identity = || {
            let made = rcgen::generate_simple_self_signed(vec!["mumcord-test".to_owned()])
                .expect("certificate");
            let hash = cert_hash(made.cert.der());
            let identity = ClientIdentity {
                chain: vec![CertificateDer::clone(made.cert.der())],
                key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                    made.signing_key.serialize_der(),
                )),
            };
            (identity, hash)
        };
        let p2p = |identity: &ClientIdentity| {
            P2p::new(
                identity,
                P2pConfig {
                    connect_timeout: Duration::from_secs(5),
                    port_mapping: false,
                    allow_loopback: true,
                    ..P2pConfig::default()
                },
            )
        };
        let ((sharer, sharer_hash), (viewer, viewer_hash)) = (identity(), identity());
        let offer = p2p(&sharer).offer(&viewer_hash).await.expect("offer");
        let answer = p2p(&viewer)
            .answer(offer.signal(), &sharer_hash)
            .await
            .expect("answer");
        let reply = answer.signal().clone();
        let (a, b) = tokio::join!(offer.complete(&reply), answer.connect());
        (a.expect("sharer side"), b.expect("viewer side"))
    }

    /// Watches `media` as `session` with `caps` over a loopback connection: the viewer's reader
    /// and the stream it sends requests on, and the sharer's link.
    #[cfg(feature = "vp9")]
    async fn watch(
        media: &Media,
        session: u32,
        caps: ViewerCaps,
    ) -> (
        wire::FrameReader<mumcord_p2p::quinn::RecvStream>,
        SendStream,
        ViewerLink,
        [mumcord_p2p::PeerConnection; 2],
    ) {
        let (sharer, viewer) = direct_pair().await;
        let (send, recv) = sharer.connection().open_bi().await.expect("stream");
        let link = media.add_viewer(
            &tokio::runtime::Handle::current(),
            session,
            caps,
            send,
            recv,
        );
        let (requests, frames) = viewer.connection().accept_bi().await.expect("accepted");
        let format = if caps.media {
            wire::Format::Media
        } else {
            wire::Format::Legacy(caps.wire)
        };
        (
            wire::FrameReader::new(frames, format),
            requests,
            link,
            [sharer, viewer],
        )
    }

    #[cfg(feature = "vp9")]
    async fn next_frame(reader: &mut wire::FrameReader<mumcord_p2p::quinn::RecvStream>) -> Frame {
        tokio::time::timeout(Duration::from_secs(10), reader.read_frame())
            .await
            .expect("a frame in time")
            .expect("readable")
            .expect("not the end")
    }

    #[cfg(feature = "vp9")]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_direct_viewer_gets_keyframes_on_request_and_leaves_with_its_link() {
        use mumcord_store::{ScreenFps, ScreenResolution};
        let media = Media::start(
            Box::new(super::super::capture::TestPattern::default()),
            QualityPrefs {
                resolution: ScreenResolution::P720,
                fps: ScreenFps::Fps15,
                ..QualityPrefs::default()
            },
            vp9_encoder(),
        );
        for (session, caps) in [
            (
                3,
                ViewerCaps {
                    av1: false,
                    wire: 2,
                    media: true,
                },
            ),
            (
                5,
                ViewerCaps {
                    av1: false,
                    wire: 2,
                    media: false,
                },
            ),
        ] {
            let (mut reader, mut requests, link, _connections) = watch(&media, session, caps).await;
            let first = next_frame(&mut reader).await;
            assert!(first.header.keyframe, "a new viewer starts on a keyframe");
            assert_eq!(first.header.kind, FrameKind::Video(Codec::Vp9));
            assert!(media.stats().viewers.iter().any(|v| v.session == session));
            let before = media.stats().keyframes;
            // An unknown byte is ignored; the keyframe request is answered.
            requests
                .write_all(&[0x7f, wire::KEYFRAME_REQUEST])
                .await
                .expect("request");
            // A keyframe encoded before `before` was read can still be on its way; the requested
            // one is counted before it is sent, so it is the first that arrives with a higher count.
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let frame = next_frame(&mut reader).await;
                if frame.header.keyframe && media.stats().keyframes > before {
                    break;
                }
                assert!(Instant::now() < deadline, "the requested keyframe");
            }
            requests.finish().expect("finish");
            drop(link);
            assert!(
                media.stats().viewers.iter().all(|v| v.session != session),
                "the link's end removes the viewer"
            );
        }
    }
}
