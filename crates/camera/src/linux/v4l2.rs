//! V4L2 directly on `/dev/video*`, the fallback when there is no camera portal (FR-8.25).
//!
//! There is no hot-plug notification here; the caller polls [`V4l2::devices`] every second.
//! Polling stays cheap because the capabilities of a `/dev/video*` node are only queried again
//! when the set of nodes changed.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use v4l::buffer::Type;
use v4l::capability::Flags;
use v4l::frameinterval::FrameIntervalEnum;
use v4l::framesize::FrameSizeEnum;
use v4l::io::mmap::Stream;
use v4l::io::traits::CaptureStream;
use v4l::v4l_sys::v4l2_format;
use v4l::video::Capture;
use v4l::{Device, Format, FourCC};

use super::{colorimetry, ranges};
use crate::mode::{self, Geometry, Mode, PixelFormat, Rate};
use crate::pump::{Pump, Raw};
use crate::{
    CameraDevice, CameraError, CaptureRequest, CaptureSession, ColorEncoding, DeviceId, FrameSink,
};

/// Backend name in [`DeviceId::from_os_key`].
const BACKEND: &str = "v4l2";

/// Driver buffers; one is with Mumcord while the driver fills the others.
const DRIVER_BUFFERS: u32 = 4;

/// How long the first picture may take after streaming starts (camera power-up, exposure).
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(5);

/// How often the capture thread checks for a stop while no picture arrives.
const STOP_POLL_MS: i32 = 200;

/// One capture node found by the last scan.
#[derive(Clone)]
struct Node {
    path: PathBuf,
    id: DeviceId,
    name: String,
}

#[derive(Default)]
struct Scan {
    /// The `/dev/video*` paths of the last scan, sorted; capture nodes are only re-read when
    /// this changes.
    paths: Vec<PathBuf>,
    nodes: Vec<Node>,
}

#[derive(Default)]
pub struct V4l2 {
    scan: Mutex<Scan>,
}

impl V4l2 {
    pub fn devices(&self) -> Vec<CameraDevice> {
        let mut paths: Vec<PathBuf> = v4l::context::enum_devices()
            .into_iter()
            .map(|node| node.path().to_owned())
            .collect();
        paths.sort();
        let mut scan = self.scan.lock().unwrap_or_else(PoisonError::into_inner);
        if scan.paths != paths {
            let by_id = stable_names();
            scan.nodes = paths
                .iter()
                .filter_map(|path| capture_node(path, &by_id))
                .collect();
            scan.paths = paths;
        }
        listing(&scan.nodes)
    }

    pub fn open(
        &self,
        device: &DeviceId,
        request: CaptureRequest,
        sink: Box<dyn FrameSink>,
    ) -> Result<Box<dyn CaptureSession>, CameraError> {
        // A rescan picks up a camera plugged in since the last poll.
        self.devices();
        let path = {
            let scan = self.scan.lock().unwrap_or_else(PoisonError::into_inner);
            path_of(&scan.nodes, device).ok_or(CameraError::NoCamera)?
        };
        let device = Device::with_path(&path).map_err(open_error)?;
        let candidates = mode::candidates(&modes(&device), &request);
        let mode = *candidates.first().ok_or_else(|| {
            CameraError::Backend("the camera offers no usable picture format".to_owned())
        })?;
        let geometry = geometry_for(mode, request)?;
        let (stride, encoding) = configure(&device, mode)?;
        tracing::debug!(?mode, ?encoding, "v4l2 camera mode");

        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let stop = Arc::clone(&stop);
            std::thread::Builder::new()
                .name("camera-v4l2".to_owned())
                .spawn(move || {
                    let mut pump = Pump::new(mode, geometry, sink);
                    pump.set_encoding(encoding);
                    let mut outcome = capture(&device, mode, stride, &mut pump, &stop);
                    // A mode that stays silent: try the next one with the same sink.
                    for &next in candidates.iter().skip(1) {
                        if !matches!(outcome, Run::NoFirstPicture) {
                            break;
                        }
                        tracing::info!(
                            silent = ?pump.mode(),
                            ?next,
                            "camera sent no picture, trying another mode"
                        );
                        let (Ok(geometry), Ok((stride, encoding))) =
                            (geometry_for(next, request), configure(&device, next))
                        else {
                            continue;
                        };
                        pump = Pump::new(next, geometry, pump.into_sink());
                        pump.set_encoding(encoding);
                        outcome = capture(&device, next, stride, &mut pump, &stop);
                    }
                    match outcome {
                        Run::Stopped => {}
                        Run::NoFirstPicture => pump.end(CameraError::Backend(
                            "the camera sends no pictures".to_owned(),
                        )),
                        Run::Failed(reason) => pump.end(reason),
                    }
                })
                .map_err(|err| CameraError::Backend(format!("camera thread: {err}")))?
        };
        Ok(Box::new(V4l2Session {
            stop,
            thread: Some(thread),
        }))
    }
}

/// The device list of a scan; the first camera is the default.
fn listing(nodes: &[Node]) -> Vec<CameraDevice> {
    nodes
        .iter()
        .enumerate()
        .map(|(index, node)| CameraDevice {
            id: node.id.clone(),
            name: node.name.clone(),
            is_default: index == 0,
        })
        .collect()
}

fn path_of(nodes: &[Node], device: &DeviceId) -> Option<PathBuf> {
    nodes
        .iter()
        .find(|node| &node.id == device)
        .map(|node| node.path.clone())
}

/// `/dev/videoN` → the `/dev/v4l/by-id` name pointing at it. Those names hold vendor, model and
/// serial number, so they stay the same across replugs and restarts (FR-8.27).
fn stable_names() -> Vec<(PathBuf, String)> {
    stable_names_in(Path::new("/dev/v4l/by-id"))
}

fn stable_names_in(dir: &Path) -> Vec<(PathBuf, String)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let target = std::fs::canonicalize(entry.path()).ok()?;
            Some((target, entry.file_name().to_string_lossy().into_owned()))
        })
        .collect()
}

/// The camera at `path`, if it is a video capture node (not a metadata or output node) with at
/// least one format Mumcord reads.
fn capture_node(path: &Path, by_id: &[(PathBuf, String)]) -> Option<Node> {
    let device = Device::with_path(path).ok()?;
    let caps = device.query_caps().ok()?;
    if !is_capture_node(caps.capabilities) {
        return None;
    }
    let formats = device.enum_formats().ok()?;
    if !formats.iter().any(|f| pixel_format(f.fourcc).is_some()) {
        return None;
    }
    let key = stable_key(path, by_id, &caps.card, &caps.bus);
    Some(Node {
        path: path.to_owned(),
        id: DeviceId::from_os_key(BACKEND, &key),
        name: caps.card,
    })
}

/// Whether the node streams video pictures (not a metadata or output node).
fn is_capture_node(capabilities: Flags) -> bool {
    capabilities.contains(Flags::VIDEO_CAPTURE) && capabilities.contains(Flags::STREAMING)
}

/// The key a camera's id is made of: its `by-id` name, or card and bus position without one.
fn stable_key(path: &Path, by_id: &[(PathBuf, String)], card: &str, bus: &str) -> String {
    by_id
        .iter()
        .find(|(target, _)| target == path)
        .map(|(_, name)| name.clone())
        // No by-id link (e.g. built-in cameras on some buses): the bus position is stable as
        // long as the camera stays in the same port.
        .unwrap_or_else(|| format!("{card}\0{bus}"))
}

fn pixel_format(fourcc: FourCC) -> Option<PixelFormat> {
    match &fourcc.repr {
        b"NV12" => Some(PixelFormat::Nv12),
        b"YUYV" => Some(PixelFormat::Yuy2),
        b"MJPG" => Some(PixelFormat::Mjpeg),
        _ => None,
    }
}

/// Every mode the camera offers in a format Mumcord reads.
fn modes(device: &Device) -> Vec<Mode> {
    let mut modes = Vec::new();
    for description in device.enum_formats().unwrap_or_default() {
        let Some(format) = pixel_format(description.fourcc) else {
            continue;
        };
        let sizes: Vec<(u32, u32)> = device
            .enum_framesizes(description.fourcc)
            .unwrap_or_default()
            .into_iter()
            .flat_map(|size| sizes_of(&size.size))
            .collect();
        for (width, height) in sizes {
            let intervals = device
                .enum_frameintervals(description.fourcc, width, height)
                .unwrap_or_default();
            for interval in intervals {
                modes.push(Mode {
                    format,
                    width,
                    height,
                    rate: rate_of(&interval.interval),
                });
            }
        }
    }
    modes
}

/// The sizes one `VIDIOC_ENUM_FRAMESIZES` entry stands for.
fn sizes_of(size: &FrameSizeEnum) -> Vec<(u32, u32)> {
    match size {
        FrameSizeEnum::Discrete(d) => vec![(d.width, d.height)],
        FrameSizeEnum::Stepwise(s) => ranges::sizes_in_range(
            (s.min_width, s.min_height),
            (s.max_width, s.max_height),
            (s.step_width, s.step_height),
        )
        .collect(),
    }
}

/// The frame rate of one `VIDIOC_ENUM_FRAMEINTERVALS` entry. V4L2 gives the time per frame; a
/// rate is its inverse, so the longest interval is the slowest rate.
fn rate_of(interval: &FrameIntervalEnum) -> Rate {
    match interval {
        FrameIntervalEnum::Discrete(t) => Rate {
            num: t.denominator,
            den: t.numerator,
        },
        FrameIntervalEnum::Stepwise(s) => ranges::rate_in_range(
            Rate {
                num: s.max.denominator,
                den: s.max.numerator,
            },
            Rate {
                num: s.min.denominator,
                den: s.min.numerator,
            },
            crate::MAX_FPS,
        ),
    }
}

fn fourcc_of(format: PixelFormat) -> FourCC {
    FourCC::new(match format {
        PixelFormat::Nv12 => b"NV12",
        PixelFormat::Yuy2 => b"YUYV",
        PixelFormat::Mjpeg => b"MJPG",
    })
}

/// Whether the driver set exactly the chosen format and size.
fn accepted(set: &Format, fourcc: FourCC, mode: Mode) -> bool {
    set.fourcc == fourcc && set.width == mode.width && set.height == mode.height
}

/// Sets the chosen mode; returns the row stride and the colour encoding of the pictures.
fn configure(device: &Device, mode: Mode) -> Result<(usize, ColorEncoding), CameraError> {
    let fourcc = fourcc_of(mode.format);
    let set = device
        .set_format(&Format::new(mode.width, mode.height, fourcc))
        .map_err(open_error)?;
    if !accepted(&set, fourcc, mode) {
        return Err(CameraError::Backend(
            "the camera did not accept the chosen mode".to_owned(),
        ));
    }
    let params =
        v4l::video::capture::Parameters::new(v4l::Fraction::new(mode.rate.den, mode.rate.num));
    if let Err(err) = device.set_params(&params) {
        // Some drivers have a fixed rate; the picture still comes.
        tracing::debug!(%err, "v4l2 frame rate not set");
    }
    Ok((set.stride as usize, encoding(device)))
}

/// The colour encoding of the format just set. `v4l::Format` leaves out `ycbcr_enc`, where
/// uvcvideo puts the camera's matrix, so the format is read once more here.
fn encoding(device: &Device) -> ColorEncoding {
    // SAFETY: an all-zero `v4l2_format` is valid; the ioctl fills the `pix` member for the
    // capture type, the one read below.
    let mut format = v4l2_format {
        type_: Type::VideoCapture as u32,
        ..unsafe { std::mem::zeroed() }
    };
    // SAFETY: a valid open device and a pointer to a local `v4l2_format`, as VIDIOC_G_FMT takes.
    let read = unsafe {
        v4l::v4l2::ioctl(
            device.handle().fd(),
            v4l::v4l2::vidioc::VIDIOC_G_FMT,
            (&raw mut format).cast(),
        )
    };
    if let Err(err) = read {
        tracing::debug!(%err, "v4l2 colour encoding not read");
        return ColorEncoding::default();
    }
    // SAFETY: VIDIOC_G_FMT on a capture device fills `pix`; `ycbcr_enc` is the member of its
    // union that Y'CbCr formats use. Both unions hold plain integers.
    let (pix, ycbcr_enc) = unsafe { (format.fmt.pix, format.fmt.pix.__bindgen_anon_1.ycbcr_enc) };
    colorimetry::v4l2(pix.colorspace, ycbcr_enc, pix.quantization)
}

fn open_error(err: io::Error) -> CameraError {
    match err.raw_os_error() {
        Some(libc::EACCES | libc::EPERM) => CameraError::PermissionDenied,
        Some(libc::ENOENT | libc::ENODEV | libc::ENXIO) => CameraError::DeviceGone,
        Some(libc::EBUSY) => CameraError::Backend("the camera is in use by another app".to_owned()),
        _ => CameraError::Backend(format!("v4l2: {err}")),
    }
}

/// How a capture run ended.
enum Run {
    /// The owner stopped the session (or the pump ended it).
    Stopped,
    /// The first picture never came; another mode may work.
    NoFirstPicture,
    Failed(CameraError),
}

fn geometry_for(mode: Mode, request: CaptureRequest) -> Result<Geometry, CameraError> {
    Geometry::new(
        mode.width,
        mode.height,
        request.max_width,
        request.max_height,
    )
    .ok_or_else(|| CameraError::Backend("the camera picture is too small".to_owned()))
}

/// Streams until `stop` is set or the camera fails.
fn capture(device: &Device, mode: Mode, stride: usize, pump: &mut Pump, stop: &AtomicBool) -> Run {
    let mut stream = match Stream::with_buffers(device, Type::VideoCapture, DRIVER_BUFFERS) {
        Ok(stream) => stream,
        Err(err) => return Run::Failed(open_error(err)),
    };
    // `next` re-queues the previous buffer before it waits, so it must not time out after the
    // first picture (the buffer would be queued twice). The first wait has a deadline; later
    // ones wait for readiness in short slices first so a stop is noticed.
    stream.set_timeout(FIRST_FRAME_TIMEOUT);
    let handle = device.handle();
    let mut first = true;
    while !stop.load(Ordering::Acquire) {
        if !first {
            match handle.poll(libc::POLLIN, STOP_POLL_MS) {
                Ok(0) => continue,
                Ok(_) => {}
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Run::Failed(stream_error(err)),
            }
        }
        match stream.next() {
            Ok((data, meta)) => {
                let used = (meta.bytesused as usize).min(data.len());
                pump.push(raw(mode, &data[..used], stride));
                if pump.ended() {
                    return Run::Stopped;
                }
            }
            Err(err) => return wait_error(err, first),
        }
        first = false;
    }
    Run::Stopped
}

/// How a failed wait for a picture ends the run: silence before the first picture lets another
/// mode try, anything else is a failure.
fn wait_error(err: io::Error, first: bool) -> Run {
    if first && err.kind() == io::ErrorKind::TimedOut {
        Run::NoFirstPicture
    } else {
        Run::Failed(stream_error(err))
    }
}

/// One driver buffer as the pump reads it. Single-planar NV12 has the chroma rows right after
/// the luma rows, at the same stride.
fn raw(mode: Mode, data: &[u8], stride: usize) -> Raw<'_> {
    match mode.format {
        PixelFormat::Nv12 => {
            let (y, uv) = data.split_at((stride * mode.height as usize).min(data.len()));
            Raw::Nv12 {
                y,
                y_stride: stride,
                uv,
                uv_stride: stride,
            }
        }
        PixelFormat::Yuy2 | PixelFormat::Mjpeg => Raw::Packed { data, stride },
    }
}

fn stream_error(err: io::Error) -> CameraError {
    match err.raw_os_error() {
        // Unplugged while streaming.
        Some(libc::ENODEV | libc::ENXIO | libc::EIO) => CameraError::DeviceGone,
        _ if err.kind() == io::ErrorKind::TimedOut => {
            CameraError::Backend("the camera sends no pictures".to_owned())
        }
        _ => CameraError::Backend(format!("v4l2: {err}")),
    }
}

struct V4l2Session {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl CaptureSession for V4l2Session {}

impl Drop for V4l2Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the v4l2 camera thread panicked");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::mpsc;
    use std::time::Instant;

    use super::*;
    use crate::CameraFrame;

    struct Sink(mpsc::Sender<Result<(u32, u32, usize), CameraError>>);

    impl FrameSink for Sink {
        fn frame(&mut self, frame: CameraFrame) {
            let _ = self
                .0
                .send(Ok((frame.width, frame.height, frame.data.len())));
        }
        fn ended(&mut self, reason: CameraError) {
            let _ = self.0.send(Err(reason));
        }
    }

    fn node(path: &str, key: &str, name: &str) -> Node {
        Node {
            path: PathBuf::from(path),
            id: DeviceId::from_os_key(BACKEND, key),
            name: name.to_owned(),
        }
    }

    fn mode(format: PixelFormat, width: u32, height: u32) -> Mode {
        Mode {
            format,
            width,
            height,
            rate: Rate::fps(30),
        }
    }

    #[test]
    fn only_the_three_readable_fourccs_map_to_a_pixel_format() {
        assert_eq!(pixel_format(FourCC::new(b"NV12")), Some(PixelFormat::Nv12));
        assert_eq!(pixel_format(FourCC::new(b"YUYV")), Some(PixelFormat::Yuy2));
        assert_eq!(pixel_format(FourCC::new(b"MJPG")), Some(PixelFormat::Mjpeg));
        assert_eq!(pixel_format(FourCC::new(b"H264")), None);
        for format in [PixelFormat::Nv12, PixelFormat::Yuy2, PixelFormat::Mjpeg] {
            assert_eq!(pixel_format(fourcc_of(format)), Some(format));
        }
    }

    #[test]
    fn a_capture_node_must_stream_video() {
        assert!(is_capture_node(Flags::VIDEO_CAPTURE | Flags::STREAMING));
        assert!(!is_capture_node(Flags::VIDEO_CAPTURE));
        assert!(!is_capture_node(Flags::STREAMING));
        assert!(!is_capture_node(Flags::META_CAPTURE | Flags::STREAMING));
    }

    #[test]
    fn the_by_id_name_is_the_key_and_card_plus_bus_the_fallback() {
        let by_id = vec![(
            PathBuf::from("/dev/video2"),
            "usb-Vendor_Cam-video-index0".to_owned(),
        )];
        assert_eq!(
            stable_key(Path::new("/dev/video2"), &by_id, "Cam", "usb-1"),
            "usb-Vendor_Cam-video-index0"
        );
        assert_eq!(
            stable_key(Path::new("/dev/video0"), &by_id, "Cam", "usb-1"),
            "Cam\0usb-1"
        );
    }

    #[test]
    fn stable_names_follow_the_symlinks_to_the_device_nodes() {
        let dir = tempfile::tempdir().unwrap();
        let node = dir.path().join("video7");
        std::fs::write(&node, b"").unwrap();
        let by_id = dir.path().join("by-id");
        std::fs::create_dir(&by_id).unwrap();
        std::os::unix::fs::symlink(&node, by_id.join("usb-Cam-index0")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("gone"), by_id.join("dangling")).unwrap();
        assert_eq!(
            stable_names_in(&by_id),
            vec![(
                std::fs::canonicalize(&node).unwrap(),
                "usb-Cam-index0".to_owned()
            )]
        );
        assert!(stable_names_in(&dir.path().join("missing")).is_empty());
    }

    #[test]
    fn the_first_listed_camera_is_the_default_and_ids_find_their_path() {
        let nodes = [
            node("/dev/video0", "a", "First"),
            node("/dev/video2", "b", "Second"),
        ];
        let devices = listing(&nodes);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].name, "First");
        assert!(devices[0].is_default);
        assert!(!devices[1].is_default);
        assert_eq!(devices[1].id, nodes[1].id);
        assert_eq!(
            path_of(&nodes, &nodes[1].id),
            Some(PathBuf::from("/dev/video2"))
        );
        assert_eq!(
            path_of(&nodes, &DeviceId::from_os_key(BACKEND, "other")),
            None
        );
    }

    #[test]
    fn a_stepwise_size_range_lists_the_common_sizes_and_a_discrete_one_itself() {
        use v4l::framesize::{Discrete, Stepwise};
        assert_eq!(
            sizes_of(&FrameSizeEnum::Discrete(Discrete {
                width: 800,
                height: 600
            })),
            vec![(800, 600)]
        );
        let sizes = sizes_of(&FrameSizeEnum::Stepwise(Stepwise {
            min_width: 320,
            max_width: 1280,
            step_width: 1,
            min_height: 240,
            max_height: 720,
            step_height: 1,
        }));
        assert!(sizes.contains(&(1280, 720)) && sizes.contains(&(640, 480)));
    }

    #[test]
    fn a_frame_interval_becomes_its_inverse_rate() {
        use v4l::Fraction;
        use v4l::frameinterval::Stepwise;
        assert_eq!(
            rate_of(&FrameIntervalEnum::Discrete(Fraction::new(1, 30))),
            Rate::fps(30)
        );
        let range = |min_fps: u32, max_fps: u32| {
            rate_of(&FrameIntervalEnum::Stepwise(Stepwise {
                min: Fraction::new(1, max_fps),
                max: Fraction::new(1, min_fps),
                step: Fraction::new(1, 1),
            }))
        };
        assert_eq!(range(5, 60), Rate::fps(crate::MAX_FPS));
        assert_eq!(range(5, 15), Rate::fps(15));
    }

    #[test]
    fn the_driver_must_accept_the_exact_format_and_size() {
        let chosen = mode(PixelFormat::Yuy2, 640, 480);
        let fourcc = fourcc_of(PixelFormat::Yuy2);
        assert!(accepted(&Format::new(640, 480, fourcc), fourcc, chosen));
        assert!(!accepted(&Format::new(640, 360, fourcc), fourcc, chosen));
        assert!(!accepted(&Format::new(480, 640, fourcc), fourcc, chosen));
        assert!(!accepted(
            &Format::new(640, 480, FourCC::new(b"MJPG")),
            fourcc,
            chosen
        ));
    }

    #[test]
    fn open_errors_map_to_what_the_user_can_act_on() {
        let os = io::Error::from_raw_os_error;
        assert_eq!(open_error(os(libc::EACCES)), CameraError::PermissionDenied);
        assert_eq!(open_error(os(libc::EPERM)), CameraError::PermissionDenied);
        for gone in [libc::ENOENT, libc::ENODEV, libc::ENXIO] {
            assert_eq!(open_error(os(gone)), CameraError::DeviceGone);
        }
        assert_eq!(
            open_error(os(libc::EBUSY)),
            CameraError::Backend("the camera is in use by another app".to_owned())
        );
        assert!(
            matches!(open_error(os(libc::EINVAL)), CameraError::Backend(m) if m.starts_with("v4l2: "))
        );
    }

    #[test]
    fn stream_errors_tell_unplugging_from_silence() {
        let os = io::Error::from_raw_os_error;
        for gone in [libc::ENODEV, libc::ENXIO, libc::EIO] {
            assert_eq!(stream_error(os(gone)), CameraError::DeviceGone);
        }
        assert_eq!(
            stream_error(io::ErrorKind::TimedOut.into()),
            CameraError::Backend("the camera sends no pictures".to_owned())
        );
        assert!(
            matches!(stream_error(os(libc::EINVAL)), CameraError::Backend(m) if m.starts_with("v4l2: "))
        );
    }

    #[test]
    fn silence_before_the_first_picture_lets_another_mode_try() {
        let timeout = || io::Error::from(io::ErrorKind::TimedOut);
        assert!(matches!(wait_error(timeout(), true), Run::NoFirstPicture));
        assert!(matches!(
            wait_error(timeout(), false),
            Run::Failed(CameraError::Backend(_))
        ));
        assert!(matches!(
            wait_error(io::Error::from_raw_os_error(libc::ENODEV), true),
            Run::Failed(CameraError::DeviceGone)
        ));
    }

    #[test]
    fn the_geometry_follows_the_mode_and_the_request_limits() {
        let request = CaptureRequest {
            max_width: 640,
            max_height: 360,
            ..CaptureRequest::default()
        };
        let geometry = geometry_for(mode(PixelFormat::Nv12, 1280, 720), request).unwrap();
        assert_eq!((geometry.width, geometry.height), (640, 360));
        assert_eq!(
            geometry_for(mode(PixelFormat::Nv12, 1, 1), request).unwrap_err(),
            CameraError::Backend("the camera picture is too small".to_owned())
        );
    }

    #[test]
    fn nv12_buffers_split_after_the_luma_rows_and_packed_ones_stay_whole() {
        let data: Vec<u8> = (0..24).collect();
        match raw(mode(PixelFormat::Nv12, 4, 4), &data, 4) {
            Raw::Nv12 {
                y,
                y_stride,
                uv,
                uv_stride,
            } => {
                assert_eq!(y, &data[..16]);
                assert_eq!(uv, &data[16..]);
                assert_eq!((y_stride, uv_stride), (4, 4));
            }
            Raw::Packed { .. } => panic!("NV12 must stay planar"),
        }
        // A short buffer gives all of it as luma and no chroma.
        match raw(mode(PixelFormat::Nv12, 4, 4), &data[..10], 4) {
            Raw::Nv12 { y, uv, .. } => assert_eq!((y.len(), uv.len()), (10, 0)),
            Raw::Packed { .. } => panic!("NV12 must stay planar"),
        }
        for format in [PixelFormat::Yuy2, PixelFormat::Mjpeg] {
            match raw(mode(format, 4, 4), &data, 8) {
                Raw::Packed {
                    data: packed,
                    stride,
                } => {
                    assert_eq!((packed, stride), (&data[..], 8));
                }
                Raw::Nv12 { .. } => panic!("packed formats stay packed"),
            }
        }
    }

    #[test]
    fn dropping_a_session_stops_and_joins_its_thread() {
        let stop = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            while !seen.load(Ordering::Acquire) {
                std::thread::yield_now();
            }
        });
        drop(V4l2Session {
            stop: Arc::clone(&stop),
            thread: Some(thread),
        });
        assert!(stop.load(Ordering::Acquire));
    }

    /// Runs against the first real camera or v4l2loopback device; skipped without one (CI).
    #[test]
    fn live_camera_delivers_16_9_nv12_frames() {
        let backend = V4l2::default();
        let Some(camera) = backend.devices().into_iter().next() else {
            eprintln!("no V4L2 camera: live test skipped");
            return;
        };
        let loopback = {
            let scan = backend.scan.lock().unwrap();
            let path = &scan.nodes[0].path;
            Device::with_path(path)
                .and_then(|d| d.query_caps())
                .is_ok_and(|caps| caps.driver.contains("loopback"))
        };
        let (tx, rx) = mpsc::channel();
        let session = match backend.open(&camera.id, CaptureRequest::default(), Box::new(Sink(tx)))
        {
            Ok(session) => session,
            Err(err) if loopback => {
                eprintln!("v4l2loopback without a producer ({err}): live test skipped");
                return;
            }
            Err(err) => panic!("opening the camera failed: {err}"),
        };
        let deadline = Instant::now() + Duration::from_secs(8);
        let mut frames = 0;
        while frames < 3 {
            let left = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(Ok((width, height, len))) => {
                    assert!(width <= crate::MAX_WIDTH && height <= crate::MAX_HEIGHT);
                    assert_eq!(width * 9 / 16 / 2, height / 2, "16:9 after the crop");
                    assert_eq!(len, crate::nv12_len(width, height));
                    frames += 1;
                }
                Ok(Err(err)) if loopback => {
                    eprintln!("v4l2loopback without a producer ({err}): live test skipped");
                    return;
                }
                Ok(Err(err)) => panic!("the camera stopped: {err}"),
                Err(_) => panic!("only {frames} frames within 8 s"),
            }
        }
        drop(session);
        assert!(
            rx.try_iter().all(|event| event.is_ok()),
            "no end event after the session was dropped"
        );
    }
}
