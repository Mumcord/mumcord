//! The own camera (spec 08): devices, the preview with its background effect, turning the
//! camera on and off, and its picture for the preview, the Settings preview and the self-view
//! (FR-8.10 – FR-8.15, FR-8.29, FR-8.30, FR-8.40). Availability per server is
//! `camera_unavailable` / `cameraAvailabilityChanged` (p2p.rs). The cameras of others come as
//! the camera room with its tiles and their frames (FR-8.53 – FR-8.58).

use std::sync::{Arc, Mutex, PoisonError};

use mumcord_engine::Engine;
use mumcord_engine::camera::{
    self as engine_camera, CameraFailure as EngineFailure, CameraPath as EnginePath,
    CameraRoomView as EngineRoomView, CameraState as EngineState, CameraTile as EngineTile,
    CameraView as EngineView, CameraViewer as EngineViewer, EffectLevel, EffectLoad,
    PreviewPicture, TileQuality as EngineQuality, TileState as EngineTileState,
};
use mumcord_engine::screen_share::wire::Codec;
use mumcord_engine::store;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use super::screen_share::VideoCodec;
use super::types::{
    ApiError, ApiResult, ErrorCode, ServerId, SessionId, to_api_server_id, to_engine_server_id,
};
use crate::screen_frames::{self, FrameChannel, ScreenFrames};

/// Where the own camera is (spec 08, section 6.4).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum CameraState {
    Off,
    /// The preview runs locally; nothing is sent (FR-8.10).
    Preview,
    /// **Turn on camera** was pressed; waiting for the broadcast (FR-8.13).
    Requesting,
    /// The camera is on air.
    OnAir,
}

impl From<EngineState> for CameraState {
    fn from(s: EngineState) -> Self {
        match s {
            EngineState::Off => Self::Off,
            EngineState::Preview => Self::Preview,
            EngineState::Requesting => Self::Requesting,
            EngineState::OnAir => Self::OnAir,
        }
    }
}

/// Why the preview could not open or the camera could not turn on; the UI shows the texts of
/// FR-8.25, FR-8.26 and FR-8.51.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum CameraFailure {
    NotConnected,
    /// Another camera runs already (one per Mumcord instance, FR-8.29), or the step does not fit
    /// the camera's state.
    Busy,
    NoCamera,
    PermissionDenied,
    DeviceGone,
    Unreadable,
    CameraFailed,
    RoomFull,
    RelayFull,
    UseNotAllowed,
    Denied,
    RelayDown,
    /// The relay ended the broadcast ("Camera stopped by the server's relay").
    RelayEnded,
    RateLimited,
    /// The P2P mode leaves the relay out.
    Mode,
    NoCertificate,
    /// The relay only serves registered users (#601).
    NotRegistered,
    /// The relay only serves members of certain groups (#601).
    GroupNotAllowed,
    /// Camera sharing works within one channel (#601).
    NotSameChannel,
    /// Join a channel first (#601).
    NotInChannel,
    /// The relay bot doesn't know this client yet; reconnect (#601).
    NoHello,
}

impl From<&EngineFailure> for CameraFailure {
    fn from(f: &EngineFailure) -> Self {
        use engine_camera::CameraError;
        match f {
            EngineFailure::NotConnected => Self::NotConnected,
            EngineFailure::Busy => Self::Busy,
            EngineFailure::Camera(CameraError::NoCamera) => Self::NoCamera,
            EngineFailure::Camera(CameraError::PermissionDenied) => Self::PermissionDenied,
            EngineFailure::Camera(CameraError::DeviceGone) => Self::DeviceGone,
            EngineFailure::Camera(CameraError::Unreadable) => Self::Unreadable,
            EngineFailure::Camera(CameraError::Backend(_)) => Self::CameraFailed,
            EngineFailure::RoomFull => Self::RoomFull,
            EngineFailure::RelayFull => Self::RelayFull,
            EngineFailure::UseNotAllowed => Self::UseNotAllowed,
            EngineFailure::Refused => Self::Denied,
            EngineFailure::RelayDown => Self::RelayDown,
            EngineFailure::RelayEnded => Self::RelayEnded,
            EngineFailure::RateLimited => Self::RateLimited,
            EngineFailure::Mode => Self::Mode,
            EngineFailure::NoCertificate => Self::NoCertificate,
            EngineFailure::NotRegistered => Self::NotRegistered,
            EngineFailure::GroupNotAllowed => Self::GroupNotAllowed,
            EngineFailure::NotSameChannel => Self::NotSameChannel,
            EngineFailure::NotInChannel => Self::NotInChannel,
            EngineFailure::NoHello => Self::NoHello,
        }
    }
}

/// `notConnected` keeps its own code; every other failure is `camera` with the reason
/// (a [`CameraFailure`] in camelCase) as `message`.
fn api_error(f: &EngineFailure) -> ApiError {
    let failure = CameraFailure::from(f);
    if failure == CameraFailure::NotConnected {
        return ApiError::new(ErrorCode::NotConnected, "not connected");
    }
    let code = serde_json::to_value(failure)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    ApiError::new(ErrorCode::Camera, code)
}

/// How one viewer gets the own camera (FR-8.62, FR-8.94); the camera room's viewer list shows
/// it.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum CameraPath {
    /// Through the relay broadcast.
    Relay,
    /// Through its own stream.
    Direct,
}

/// One admitted viewer of the own camera.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct CameraViewer {
    pub session: SessionId,
    pub path: CameraPath,
}

impl From<EngineViewer> for CameraViewer {
    fn from(v: EngineViewer) -> Self {
        Self {
            session: v.session,
            path: match v.path {
                EnginePath::Relay => CameraPath::Relay,
                EnginePath::Direct => CameraPath::Direct,
            },
        }
    }
}

/// The own camera as the preview dialog, Settings, the room and the tray see it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct CameraView {
    pub server_id: ServerId,
    pub state: CameraState,
    /// Why the last **Turn on camera** failed; shown in the preview until the next try.
    pub error: Option<CameraFailure>,
    /// The relay broadcast id (16 hex) while on air; `null` for a camera that runs without one.
    pub broadcast: Option<String>,
    /// The people who receive the camera now, with the path each of them gets.
    pub viewers: Vec<CameraViewer>,
}

impl From<EngineView> for CameraView {
    fn from(v: EngineView) -> Self {
        Self {
            server_id: to_api_server_id(v.server_id),
            state: v.state.into(),
            error: v.error.as_ref().map(Into::into),
            broadcast: v.broadcast,
            viewers: v.viewers.into_iter().map(Into::into).collect(),
        }
    }
}

/// The own camera changed (state, error, viewers). `state: "off"` once it is off.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct CameraChanged {
    pub view: CameraView,
}

/// A camera of this computer. The name is for the picker only and never logged (FR-8.28).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct CameraDevice {
    /// Stable id; Settings remember it as `cameraDeviceId` (FR-8.27).
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// A background choice (FR-8.11): none, blur, a built-in image or an own image.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum CameraBackground {
    None,
    Blur,
    Builtin { id: String },
    Own { id: String },
}

impl From<CameraBackground> for store::CameraBackground {
    fn from(b: CameraBackground) -> Self {
        match b {
            CameraBackground::None => Self::None,
            CameraBackground::Blur => Self::Blur,
            CameraBackground::Builtin { id } => Self::Builtin(id),
            CameraBackground::Own { id } => Self::Own(id),
        }
    }
}

/// Effect quality (FR-8.35).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum CameraEffectQuality {
    Auto,
    Best,
    Light,
}

impl From<CameraEffectQuality> for store::CameraEffectQuality {
    fn from(q: CameraEffectQuality) -> Self {
        match q {
            CameraEffectQuality::Auto => Self::Auto,
            CameraEffectQuality::Best => Self::Best,
            CameraEffectQuality::Light => Self::Light,
        }
    }
}

/// The effect level that runs: "Best" or "Light" (FR-8.36).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum CameraEffectLevel {
    Best,
    Light,
}

/// The load line "Effects run on this device. Load: {low|medium|high}" (FR-8.36).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum CameraEffectLoad {
    Low,
    Medium,
    High,
}

/// The background effects of this PC and of the running camera.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct CameraEffects {
    /// Why background effects are off on this PC, for "Background effects are not available on
    /// this PC: {reason}" (FR-8.33); `null` when they can run.
    pub unavailable: Option<String>,
    /// The level that runs; `null` while no camera runs or the background is None.
    pub level: Option<CameraEffectLevel>,
    /// `null` while no camera runs.
    pub load: Option<CameraEffectLoad>,
    /// "Your PC is too busy for this background effect." (FR-8.37)
    pub too_busy: bool,
}

impl From<engine_camera::CameraDevice> for CameraDevice {
    fn from(d: engine_camera::CameraDevice) -> Self {
        Self {
            id: d.id.as_str().to_owned(),
            name: d.name,
            is_default: d.is_default,
        }
    }
}

/// The cameras of this computer, in OS order (FR-8.11 picker, Settings → Camera).
#[tauri::command]
pub fn camera_devices(engine: State<'_, Engine>) -> ApiResult<Vec<CameraDevice>> {
    let devices = engine.camera_devices().map_err(|e| api_error(&e))?;
    Ok(devices.into_iter().map(Into::into).collect())
}

/// The own camera now; `null` while it is off.
#[tauri::command]
pub fn camera_view(engine: State<'_, Engine>) -> Option<CameraView> {
    engine.camera_view().map(Into::into)
}

/// Opens the preview dialog's camera on a server (Off → Preview, FR-8.10) with the default
/// background; nothing is sent. Takes over a running Settings preview (FR-8.29). Errors:
/// `notConnected`, `camera` (reason in `message`).
#[tauri::command]
pub fn camera_preview_start(engine: State<'_, Engine>, server_id: ServerId) -> ApiResult<()> {
    engine
        .camera_preview_start(to_engine_server_id(server_id))
        .map_err(|e| api_error(&e))
}

/// **Turn on camera** (FR-8.13): resolves once the camera is on air. A failure leaves the
/// camera in the preview; the reason is the error's `message` and `CameraView.error`.
#[tauri::command]
pub async fn camera_turn_on(engine: State<'_, Engine>, server_id: ServerId) -> ApiResult<()> {
    engine
        .camera_turn_on(to_engine_server_id(server_id))
        .await
        .map_err(|e| api_error(&e))
}

/// Turns the camera off from any state: Cancel / Esc in the preview, the camera button
/// (FR-8.12). Releases the device.
#[tauri::command]
pub fn camera_turn_off(engine: State<'_, Engine>, server_id: ServerId) {
    engine.camera_turn_off(to_engine_server_id(server_id));
}

/// Starts the Settings → Camera preview (FR-8.30), without a server. Errors: `camera` with
/// `busy` while the preview dialog or the camera runs, or the camera's reason.
#[tauri::command]
pub fn camera_local_preview_start(engine: State<'_, Engine>) -> ApiResult<()> {
    engine
        .camera_local_preview_start()
        .map_err(|e| api_error(&e))
}

/// Stops the Settings preview when the page or the Settings window closes (FR-8.30).
#[tauri::command]
pub fn camera_local_preview_stop(engine: State<'_, Engine>) {
    engine.camera_local_preview_stop();
}

/// Switches the running preview to another camera (id from `camera_devices`). Does not save
/// the choice; the UI stores it as `cameraDeviceId`. Errors: `camera` with `busy` while on
/// air, or the new camera's reason (the old one keeps running).
#[tauri::command]
pub fn camera_set_device(engine: State<'_, Engine>, device_id: String) -> ApiResult<()> {
    engine
        .camera_set_device(engine_camera::DeviceId::from_stored(device_id))
        .map_err(|e| api_error(&e))
}

/// Changes the background of the running camera, also on air (FR-8.11, FR-8.40). Does not
/// save it; "Use this background next time" saves the setting. Errors: `notFound` for an
/// unknown image, `invalidInput` for an image that can't be decoded.
#[tauri::command]
pub fn camera_set_background(
    engine: State<'_, Engine>,
    background: CameraBackground,
    blur_strength: u8,
) -> ApiResult<()> {
    let resolved = engine
        .camera_resolve_background(&background.into(), blur_strength)
        .map_err(|e| match e {
            engine_camera::EffectsError::UnknownBackground => {
                ApiError::new(ErrorCode::NotFound, e.to_string())
            }
            _ => ApiError::new(ErrorCode::InvalidInput, e.to_string()),
        })?;
    engine.camera_set_background(resolved);
    Ok(())
}

/// Changes the effect quality of the running camera (FR-8.35); Auto measures again.
#[tauri::command]
pub fn camera_set_effect_quality(engine: State<'_, Engine>, quality: CameraEffectQuality) {
    engine.camera_set_effect_quality(quality.into());
}

/// Whether effects can run on this PC, and the load line of the running camera (FR-8.33,
/// FR-8.36, FR-8.37). The preview polls it about once a second.
#[tauri::command]
pub fn camera_effects(engine: State<'_, Engine>) -> CameraEffects {
    let stats = engine.camera_effect_stats();
    let unavailable = engine
        .camera_effects_available()
        .err()
        .or_else(|| stats.as_ref().and_then(|s| s.unavailable.clone()));
    CameraEffects {
        unavailable,
        level: stats.as_ref().and_then(|s| s.level).map(Into::into),
        load: stats.as_ref().map(|s| s.load.into()),
        too_busy: stats.is_some_and(|s| s.too_busy),
    }
}

impl From<EffectLevel> for CameraEffectLevel {
    fn from(level: EffectLevel) -> Self {
        match level {
            EffectLevel::Full => Self::Best,
            EffectLevel::Light => Self::Light,
        }
    }
}

impl From<EffectLoad> for CameraEffectLoad {
    fn from(load: EffectLoad) -> Self {
        match load {
            EffectLoad::Low => Self::Low,
            EffectLoad::Medium => Self::Medium,
            EffectLoad::High => Self::High,
        }
    }
}

/// The window that gets the own camera's picture now.
#[derive(Default)]
pub struct CameraPreview {
    channel: Mutex<Option<FrameChannel>>,
}

impl CameraPreview {
    fn send(&self, picture: &PreviewPicture<'_>) {
        let channel = self.channel.lock().unwrap_or_else(PoisonError::into_inner);
        if let (Some(channel), Some(message)) = (
            channel.as_ref(),
            screen_frames::rgba_message(picture.width, picture.height, picture.rgba),
        ) && let Err(e) = channel.send(message)
        {
            tracing::debug!(error = %e, "camera preview picture not delivered");
        }
    }
}

/// Sends the own camera's picture (after the effect, at most 640×360) to `frames` from now on:
/// binary messages with an RGBA picture in the screen-share layout (`ui/src/api/screenFrames.ts`).
/// One window at a time: the preview dialog, Settings or the room's self-view; attaching
/// replaces the earlier channel. Pictures come while the camera runs in any state.
#[tauri::command]
pub fn camera_preview_attach(
    engine: State<'_, Engine>,
    preview: State<'_, Arc<CameraPreview>>,
    frames: FrameChannel,
) {
    *preview
        .channel
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(frames);
    let target = Arc::clone(&preview);
    engine.camera_set_preview_sink(Some(Box::new(move |picture| target.send(&picture))));
}

/// Stops sending the picture to the channel `channel_id` (`Channel.id` in JavaScript); does
/// nothing when another window attached since.
#[tauri::command]
pub fn camera_preview_detach(
    engine: State<'_, Engine>,
    preview: State<'_, Arc<CameraPreview>>,
    channel_id: u32,
) {
    let mut channel = preview
        .channel
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if channel.as_ref().is_some_and(|c| c.id() == channel_id) {
        *channel = None;
        drop(channel);
        engine.camera_set_preview_sink(None);
    }
}

/// Where a camera tile is (spec 08, section 6.6).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum CameraTileState {
    /// The person's camera is on; nothing is downloaded yet.
    Announced,
    /// Joining the camera; the tile shows the loading state.
    Joining,
    /// Receiving video; its frames come on the tile's channel (`camera_frames_attach`).
    Playing,
    /// "Too many people are watching {name}" (FR-8.52).
    Full,
    /// The join brought no answer; retried every 10 s.
    Failed,
    /// The camera needs Mumcord 0.9.0; the text stays until the camera's next `on` (FR-8.95).
    NeedsUpdate,
    /// Not downloading: the tile, the room or all cameras are hidden, or Show cameras is Never.
    Hidden,
}

impl From<EngineTileState> for CameraTileState {
    fn from(s: EngineTileState) -> Self {
        match s {
            EngineTileState::Announced => Self::Announced,
            EngineTileState::Joining => Self::Joining,
            EngineTileState::Playing => Self::Playing,
            EngineTileState::Full => Self::Full,
            EngineTileState::Failed => Self::Failed,
            EngineTileState::NeedsUpdate => Self::NeedsUpdate,
            EngineTileState::Hidden => Self::Hidden,
        }
    }
}

/// "Quality for me" of one tile (FR-8.56).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum CameraTileQuality {
    Auto,
    DataSaver,
    Best,
}

impl From<EngineQuality> for CameraTileQuality {
    fn from(q: EngineQuality) -> Self {
        match q {
            EngineQuality::Auto => Self::Auto,
            EngineQuality::DataSaver => Self::DataSaver,
            EngineQuality::Best => Self::Best,
        }
    }
}

impl From<CameraTileQuality> for EngineQuality {
    fn from(q: CameraTileQuality) -> Self {
        match q {
            CameraTileQuality::Auto => Self::Auto,
            CameraTileQuality::DataSaver => Self::DataSaver,
            CameraTileQuality::Best => Self::Best,
        }
    }
}

/// One camera of another person in the room.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct CameraTile {
    /// The camera owner's session.
    pub sharer: SessionId,
    pub state: CameraTileState,
    /// The user chose "Hide {name}'s video" on this tile.
    pub hidden: bool,
    pub quality: CameraTileQuality,
    /// Data saver is in effect (the tile's choice or the Settings switch).
    pub data_saver: bool,
    /// The "{n} fps" badge with "Weak connection" (FR-8.58); `null` hides it.
    pub fps_badge: Option<u32>,
    /// The person's app paused the camera (it went to the background); no frames come until it
    /// resumes.
    pub paused: bool,
}

impl From<EngineTile> for CameraTile {
    fn from(t: EngineTile) -> Self {
        Self {
            sharer: t.sharer,
            state: t.state.into(),
            hidden: t.hidden,
            quality: t.quality.into(),
            data_saver: t.data_saver,
            fps_badge: t.fps_badge,
            paused: t.paused,
        }
    }
}

/// The cameras of the own channel on one server; blocked people are left out (FR-8.59).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct CameraRoomView {
    pub server_id: ServerId,
    /// The room is open (also opened by the engine for "Show cameras: Always", FR-8.53).
    pub open: bool,
    /// The strip position Hidden is in effect (FR-8.71).
    pub videos_hidden: bool,
    /// Ordered by session.
    pub tiles: Vec<CameraTile>,
}

impl From<EngineRoomView> for CameraRoomView {
    fn from(v: EngineRoomView) -> Self {
        Self {
            server_id: to_api_server_id(v.server_id),
            open: v.open,
            videos_hidden: v.videos_hidden,
            tiles: v.tiles.into_iter().map(Into::into).collect(),
        }
    }
}

/// The camera room of a server changed (tiles, their states, open, hidden).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct CameraRoomChanged {
    pub view: CameraRoomView,
}

/// The channel of every camera tile, by server and camera owner. Its own map, so a person's
/// camera and screen share never take each other's channel.
#[derive(Default)]
pub struct CameraFrames(pub Arc<ScreenFrames>);

/// The camera room of a server now (empty while nobody's camera is on).
#[tauri::command]
pub fn camera_room(engine: State<'_, Engine>, server_id: ServerId) -> CameraRoomView {
    engine.camera_room(to_engine_server_id(server_id)).into()
}

/// The UI opened or closed the camera room (FR-8.53); closing stops every download.
#[tauri::command]
pub fn camera_room_set_open(engine: State<'_, Engine>, server_id: ServerId, open: bool) {
    engine.camera_room_set_open(to_engine_server_id(server_id), open);
}

/// The strip position Hidden (FR-8.71): no video is downloaded while it is in effect.
#[tauri::command]
pub fn camera_room_set_videos_hidden(engine: State<'_, Engine>, server_id: ServerId, hidden: bool) {
    engine.camera_room_set_videos_hidden(to_engine_server_id(server_id), hidden);
}

/// "Hide {name}'s video" / "Show video" on one tile (FR-8.57).
#[tauri::command]
pub fn camera_tile_set_hidden(
    engine: State<'_, Engine>,
    server_id: ServerId,
    sharer: SessionId,
    hidden: bool,
) {
    engine.camera_tile_set_hidden(to_engine_server_id(server_id), sharer, hidden);
}

/// "Quality for me" of one tile (FR-8.56).
#[tauri::command]
pub fn camera_tile_set_quality(
    engine: State<'_, Engine>,
    server_id: ServerId,
    sharer: SessionId,
    quality: CameraTileQuality,
) {
    engine.camera_tile_set_quality(to_engine_server_id(server_id), sharer, quality.into());
}

/// The tile's height on screen in device pixels, so Auto asks for a fitting resolution.
#[tauri::command]
pub fn camera_tile_set_height(
    engine: State<'_, Engine>,
    server_id: ServerId,
    sharer: SessionId,
    height: u32,
) {
    engine.camera_tile_set_height(to_engine_server_id(server_id), sharer, height);
}

/// Asks the camera owner for a keyframe, e.g. after the tile's decoder failed.
#[tauri::command]
pub fn camera_request_keyframe(engine: State<'_, Engine>, server_id: ServerId, sharer: SessionId) {
    engine.camera_request_keyframe(to_engine_server_id(server_id), sharer);
}

/// Sends the frames of `sharer`'s camera to `frames` from now on (layout in
/// `ui/src/api/screenFrames.ts`), replacing an earlier channel of that tile: the main window and
/// the pop-out each attach their tiles. Asks for a keyframe so the new decoder can start.
#[tauri::command]
pub fn camera_frames_attach(
    engine: State<'_, Engine>,
    camera_frames: State<'_, CameraFrames>,
    server_id: ServerId,
    sharer: SessionId,
    frames: FrameChannel,
) {
    let server_id = to_engine_server_id(server_id);
    camera_frames.0.attach(server_id, sharer, frames);
    engine.camera_request_keyframe(server_id, sharer);
}

/// Stops sending `sharer`'s frames to the channel `channel_id` (`Channel.id` in JavaScript);
/// does nothing when another window attached that tile since.
#[tauri::command]
pub fn camera_frames_detach(
    camera_frames: State<'_, CameraFrames>,
    server_id: ServerId,
    sharer: SessionId,
    channel_id: u32,
) {
    camera_frames
        .0
        .detach_channel(to_engine_server_id(server_id), sharer, channel_id);
}

/// Decodes camera frames of `codecs` in Rust and sends RGBA pictures instead, for the codecs the
/// webview's WebCodecs cannot decode (FR-8.54). Replaces the earlier list; for every camera.
#[tauri::command]
pub fn camera_set_decode_codecs(engine: State<'_, Engine>, codecs: Vec<VideoCodec>) {
    let codecs: Vec<Codec> = codecs.into_iter().map(Codec::from).collect();
    engine.camera_set_decode_codecs(&codecs);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestApp;
    use tauri::Manager;
    use tauri::ipc::{Channel, InvokeResponseBody};

    #[test]
    fn a_camera_keeps_its_stored_id_name_and_default_mark() {
        let device: CameraDevice = engine_camera::CameraDevice {
            id: engine_camera::DeviceId::from_stored("v4l2-00ff"),
            name: "Front camera".into(),
            is_default: true,
        }
        .into();
        assert_eq!(
            device,
            CameraDevice {
                id: "v4l2-00ff".into(),
                name: "Front camera".into(),
                is_default: true,
            }
        );
    }

    #[test]
    fn camera_failures_go_to_the_ui_as_camel_case_reasons() {
        let e = api_error(&EngineFailure::RoomFull);
        assert_eq!(
            (e.code, e.message.as_str()),
            (ErrorCode::Camera, "roomFull")
        );
        let e = api_error(&EngineFailure::Refused);
        assert_eq!(e.message, "denied");
        let e = api_error(&EngineFailure::NotConnected);
        assert_eq!(e.code, ErrorCode::NotConnected);
    }

    #[test]
    fn background_choices_map_to_the_stored_setting() {
        let own: store::CameraBackground = CameraBackground::Own { id: "abc".into() }.into();
        assert_eq!(own, store::CameraBackground::Own("abc".into()));
        let json = serde_json::to_value(CameraBackground::Builtin { id: "beach".into() });
        assert_eq!(
            json.ok(),
            Some(serde_json::json!({ "kind": "builtin", "id": "beach" }))
        );
    }

    #[test]
    fn tile_qualities_go_both_ways_in_camel_case() {
        for q in [
            CameraTileQuality::Auto,
            CameraTileQuality::DataSaver,
            CameraTileQuality::Best,
        ] {
            assert_eq!(CameraTileQuality::from(EngineQuality::from(q)), q);
        }
        assert_eq!(
            serde_json::to_value(CameraTileQuality::DataSaver).ok(),
            Some(serde_json::json!("dataSaver"))
        );
    }

    #[test]
    fn every_camera_failure_has_its_own_reason() {
        use engine_camera::CameraError;
        let cases = [
            (EngineFailure::Busy, "busy"),
            (EngineFailure::Camera(CameraError::NoCamera), "noCamera"),
            (
                EngineFailure::Camera(CameraError::PermissionDenied),
                "permissionDenied",
            ),
            (EngineFailure::Camera(CameraError::DeviceGone), "deviceGone"),
            (EngineFailure::Camera(CameraError::Unreadable), "unreadable"),
            (
                EngineFailure::Camera(CameraError::Backend("v4l2".into())),
                "cameraFailed",
            ),
            (EngineFailure::RoomFull, "roomFull"),
            (EngineFailure::RelayFull, "relayFull"),
            (EngineFailure::UseNotAllowed, "useNotAllowed"),
            (EngineFailure::RelayDown, "relayDown"),
            (EngineFailure::RelayEnded, "relayEnded"),
            (EngineFailure::RateLimited, "rateLimited"),
            (EngineFailure::Mode, "mode"),
            (EngineFailure::NoCertificate, "noCertificate"),
            (EngineFailure::NotRegistered, "notRegistered"),
            (EngineFailure::GroupNotAllowed, "groupNotAllowed"),
            (EngineFailure::NotSameChannel, "notSameChannel"),
            (EngineFailure::NotInChannel, "notInChannel"),
            (EngineFailure::NoHello, "noHello"),
        ];
        for (failure, reason) in cases {
            let e = api_error(&failure);
            assert_eq!((e.code, e.message.as_str()), (ErrorCode::Camera, reason));
        }
    }

    #[test]
    fn camera_and_room_views_reach_the_ui() {
        let view = CameraView::from(EngineView {
            server_id: 3,
            state: EngineState::OnAir,
            error: Some(EngineFailure::RelayDown),
            broadcast: Some("b1".into()),
            viewers: vec![
                EngineViewer {
                    session: 4,
                    path: EnginePath::Relay,
                },
                EngineViewer {
                    session: 5,
                    path: EnginePath::Direct,
                },
            ],
            paused: false,
        });
        assert_eq!(
            view,
            CameraView {
                server_id: 3,
                state: CameraState::OnAir,
                error: Some(CameraFailure::RelayDown),
                broadcast: Some("b1".into()),
                viewers: vec![
                    CameraViewer {
                        session: 4,
                        path: CameraPath::Relay,
                    },
                    CameraViewer {
                        session: 5,
                        path: CameraPath::Direct,
                    },
                ],
            }
        );
        for (engine, state) in [
            (EngineState::Off, CameraState::Off),
            (EngineState::Preview, CameraState::Preview),
            (EngineState::Requesting, CameraState::Requesting),
        ] {
            assert_eq!(CameraState::from(engine), state);
        }

        let tile = |state| EngineTile {
            sharer: 7,
            state,
            hidden: false,
            quality: EngineQuality::Best,
            data_saver: true,
            fps_badge: Some(15),
            paused: true,
        };
        let room = CameraRoomView::from(EngineRoomView {
            server_id: 3,
            open: true,
            videos_hidden: false,
            tiles: vec![tile(EngineTileState::Playing)],
        });
        assert_eq!(
            room,
            CameraRoomView {
                server_id: 3,
                open: true,
                videos_hidden: false,
                tiles: vec![CameraTile {
                    sharer: 7,
                    state: CameraTileState::Playing,
                    hidden: false,
                    quality: CameraTileQuality::Best,
                    data_saver: true,
                    fps_badge: Some(15),
                    paused: true,
                }],
            }
        );
        for (engine, state) in [
            (EngineTileState::Announced, CameraTileState::Announced),
            (EngineTileState::Joining, CameraTileState::Joining),
            (EngineTileState::Full, CameraTileState::Full),
            (EngineTileState::Failed, CameraTileState::Failed),
            (EngineTileState::NeedsUpdate, CameraTileState::NeedsUpdate),
            (EngineTileState::Hidden, CameraTileState::Hidden),
        ] {
            assert_eq!(CameraTile::from(tile(engine)).state, state);
        }
    }

    #[test]
    fn effect_levels_and_loads_map_one_to_one() {
        assert_eq!(
            CameraEffectLevel::from(EffectLevel::Full),
            CameraEffectLevel::Best
        );
        assert_eq!(
            CameraEffectLevel::from(EffectLevel::Light),
            CameraEffectLevel::Light
        );
        for (engine, load) in [
            (EffectLoad::Low, CameraEffectLoad::Low),
            (EffectLoad::Medium, CameraEffectLoad::Medium),
            (EffectLoad::High, CameraEffectLoad::High),
        ] {
            assert_eq!(CameraEffectLoad::from(engine), load);
        }
    }

    #[test]
    fn effect_qualities_map_to_the_stored_setting() {
        for (ui, stored) in [
            (CameraEffectQuality::Auto, store::CameraEffectQuality::Auto),
            (CameraEffectQuality::Best, store::CameraEffectQuality::Best),
            (
                CameraEffectQuality::Light,
                store::CameraEffectQuality::Light,
            ),
        ] {
            assert_eq!(store::CameraEffectQuality::from(ui), stored);
        }
        assert_eq!(
            store::CameraBackground::from(CameraBackground::None),
            store::CameraBackground::None
        );
        assert_eq!(
            store::CameraBackground::from(CameraBackground::Blur),
            store::CameraBackground::Blur
        );
    }

    fn recording() -> (FrameChannel, Arc<Mutex<Vec<Vec<u8>>>>) {
        let got = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&got);
        let channel = Channel::new(move |body| {
            if let InvokeResponseBody::Raw(bytes) = body {
                sink.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(bytes);
            }
            Ok(())
        });
        (channel, got)
    }

    fn picture(preview: &CameraPreview) {
        preview.send(&PreviewPicture {
            width: 1,
            height: 1,
            rgba: &[1, 2, 3, 4],
        });
    }

    #[test]
    fn the_preview_goes_to_the_attached_channel_until_it_detaches() {
        let t = TestApp::new();
        t.app.manage(Arc::new(CameraPreview::default()));
        let preview = t.app.state::<Arc<CameraPreview>>();
        let (channel, got) = recording();
        let id = channel.id();
        camera_preview_attach(t.engine(), t.app.state(), channel);
        picture(&preview);
        let first = got.lock().unwrap_or_else(PoisonError::into_inner).clone();
        assert_eq!(first.len(), 1);
        assert!(first[0].ends_with(&[1, 2, 3, 4]));

        // A stale detach of an older channel leaves the current one in place.
        camera_preview_detach(t.engine(), t.app.state(), id.wrapping_add(1));
        picture(&preview);
        assert_eq!(got.lock().unwrap_or_else(PoisonError::into_inner).len(), 2);

        camera_preview_detach(t.engine(), t.app.state(), id);
        picture(&preview);
        assert_eq!(got.lock().unwrap_or_else(PoisonError::into_inner).len(), 2);
    }

    #[test]
    fn camera_commands_without_a_connection() {
        let t = TestApp::new();
        assert_eq!(camera_view(t.engine()), None);
        assert_eq!(
            camera_preview_start(t.engine(), 9).err().map(|e| e.code),
            Some(ErrorCode::NotConnected)
        );
        let on = t.block_on(camera_turn_on(t.engine(), 9));
        assert_eq!(on.err().map(|e| e.message), Some("busy".to_owned()));
        camera_turn_off(t.engine(), 9);
        camera_local_preview_stop(t.engine());
        // Without a running camera a new device is only remembered.
        assert_eq!(camera_set_device(t.engine(), "cam-2".into()), Ok(()));

        assert_eq!(
            camera_set_background(t.engine(), CameraBackground::Blur, 50),
            Ok(())
        );
        let unknown = camera_set_background(
            t.engine(),
            CameraBackground::Builtin {
                id: "no-such-picture".into(),
            },
            50,
        );
        assert_eq!(unknown.err().map(|e| e.code), Some(ErrorCode::NotFound));
        camera_set_effect_quality(t.engine(), CameraEffectQuality::Light);
        let effects = camera_effects(t.engine());
        assert_eq!((effects.level, effects.load), (None, None));
        assert!(!effects.too_busy);
    }

    #[test]
    fn the_camera_room_of_an_unknown_server_is_empty() {
        let t = TestApp::new();
        camera_room_set_open(t.engine(), 9, true);
        camera_room_set_videos_hidden(t.engine(), 9, true);
        camera_tile_set_hidden(t.engine(), 9, 7, true);
        camera_tile_set_quality(t.engine(), 9, 7, CameraTileQuality::DataSaver);
        camera_tile_set_height(t.engine(), 9, 7, 360);
        camera_request_keyframe(t.engine(), 9, 7);
        camera_set_decode_codecs(t.engine(), vec![VideoCodec::Vp9, VideoCodec::Av1]);
        assert!(camera_room(t.engine(), 9).tiles.is_empty());

        t.app.manage(CameraFrames::default());
        let (channel, got) = recording();
        let id = channel.id();
        camera_frames_attach(t.engine(), t.app.state(), 9, 7, channel);
        camera_frames_detach(t.app.state(), 9, 7, id);
        assert!(
            got.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty()
        );
    }
}
