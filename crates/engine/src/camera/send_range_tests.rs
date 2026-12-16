//! Full-range cameras (most MJPEG webcams) are sent in limited range, the range every viewer
//! decodes, and the own preview shows the same picture (issue #1147).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use hwcodec::{Codec as HwCodec, I420Frame, open_software_decoder};
use mumcord_camera::{
    CameraBackend, CameraDevice, CameraError, CameraFrame, CaptureRequest, CaptureSession,
    ColorEncoding, ColorRange, DeviceId, FramePool, FrameSink, nv12_len,
};
use mumcord_store::CameraSendQuality;

use super::super::preview::{PreviewPicture, PreviewTap};
use super::{CameraFrames, CameraSend, SendCeiling, Stages, nv12_to_i420};
use crate::screen_share::broadcast::link::FrameSource;
use crate::screen_share::encoder::natural_factory;
use crate::screen_share::encoder::select::{Candidate, Kind};
use crate::screen_share::wire::{Codec, Frame};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;

/// Full-range samples a camera may send: black, white, mid grey, dark grey and a saturated
/// colour (BT.601 full-range red), as (Y, U, V).
const SAMPLES: [(u8, u8, u8); 5] = [
    (0, 128, 128),
    (255, 128, 128),
    (128, 128, 128),
    (32, 128, 128),
    (76, 85, 255),
];

/// The full-range value a limited-range sample stands for.
fn expand_luma(y: u8) -> f64 {
    (f64::from(y) - 16.0) * 255.0 / 219.0
}

fn expand_chroma(c: u8) -> f64 {
    (f64::from(c) - 128.0) * 255.0 / 224.0 + 128.0
}

/// Writes a flat NV12 picture of one colour.
fn fill(nv12: &mut [u8], (y, u, v): (u8, u8, u8)) {
    let luma = (WIDTH * HEIGHT) as usize;
    nv12[..luma].fill(y);
    for pair in nv12[luma..].as_chunks_mut::<2>().0 {
        pair[0] = u;
        pair[1] = v;
    }
}

fn vp9_only() -> crate::screen_share::EncoderFactory {
    natural_factory(
        vec![Candidate {
            codec: Codec::Vp9,
            kind: Kind::Software,
        }],
        Arc::default(),
    )
}

/// A camera that reports full range and sends one flat colour.
struct FullRangeCamera {
    colour: (u8, u8, u8),
}

struct Session {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl CaptureSession for Session {}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl CameraBackend for FullRangeCamera {
    fn devices(&self) -> Result<Vec<CameraDevice>, CameraError> {
        Ok(Vec::new())
    }

    fn open(
        &self,
        _: &DeviceId,
        _: CaptureRequest,
        mut sink: Box<dyn FrameSink>,
    ) -> Result<Box<dyn CaptureSession>, CameraError> {
        let colour = self.colour;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let thread = thread::spawn(move || {
            let pool = FramePool::new(4, nv12_len(WIDTH, HEIGHT));
            let start = Instant::now();
            while !stopped.load(Ordering::Acquire) {
                if let Some(mut data) = pool.acquire() {
                    fill(&mut data, colour);
                    sink.frame(CameraFrame {
                        width: WIDTH,
                        height: HEIGHT,
                        timestamp: start.elapsed(),
                        encoding: ColorEncoding::JPEG,
                        format: mumcord_camera::PixelFormat::Mjpeg,
                        data,
                    });
                }
                thread::sleep(Duration::from_millis(33));
            }
        });
        Ok(Box::new(Session {
            stop,
            thread: Some(thread),
        }))
    }
}

fn next_frame(rt: &tokio::runtime::Runtime, frames: &CameraFrames) -> Arc<Frame> {
    rt.block_on(async { tokio::time::timeout(Duration::from_secs(10), frames.next()).await })
        .expect("an encoded frame")
}

/// Sends the camera's colour through the real pipeline and returns the centre of the decoded
/// first keyframe (Y, U, V) and of the preview picture (R, G, B).
// Without `camera-effects` the preview is the only stage.
#[cfg_attr(not(feature = "camera-effects"), allow(clippy::needless_update))]
fn through_the_pipeline(colour: (u8, u8, u8)) -> ((u8, u8, u8), [u8; 3]) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("runtime");
    let tap = Arc::new(PreviewTap::default());
    let (tx, rx) = mpsc::channel();
    tap.set_sink(Some(Box::new(move |p: PreviewPicture<'_>| {
        let centre = ((p.height / 2 * p.width + p.width / 2) * 4) as usize;
        let _ = tx.send([p.rgba[centre], p.rgba[centre + 1], p.rgba[centre + 2]]);
    })));
    let mut send = CameraSend::start(
        &FullRangeCamera { colour },
        &DeviceId::from_os_key("test", "full-range"),
        SendCeiling::from_setting(CameraSendQuality::Auto),
        vp9_only(),
        Stages {
            preview: Some(tap.clone()),
            ..Stages::default()
        },
    )
    .expect("camera opens");
    let preview = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("a preview picture");
    tap.set_sink(None);
    let hub = send.take_frames().expect("one taker");
    hub.pump(&rt.handle().clone());
    let frames = hub.relay("cam");
    send.set_on_air(true);
    frames.viewers_changed(1, None);
    let keyframe = next_frame(&rt, &frames);
    assert!(keyframe.header.keyframe);
    let mut decoder = open_software_decoder(HwCodec::Vp9).expect("VP9 decoder");
    let picture = decoder
        .decode(&keyframe.payload)
        .expect("decodes")
        .expect("a picture");
    (centre(&picture), preview)
}

fn centre(picture: &I420Frame) -> (u8, u8, u8) {
    let (w, h) = (picture.width() as usize, picture.height() as usize);
    let chroma = h / 4 * (w / 2) + w / 4;
    (
        picture.y()[h / 2 * w + w / 2],
        picture.u()[chroma],
        picture.v()[chroma],
    )
}

/// BT.601 full-range YUV → RGB, the colour the camera means.
fn full_range_rgb((y, u, v): (u8, u8, u8)) -> [f64; 3] {
    let (y, d, e) = (f64::from(y), f64::from(u) - 128.0, f64::from(v) - 128.0);
    [
        y + 1.402 * e,
        y - 0.344_136 * d - 0.714_136 * e,
        y + 1.772 * d,
    ]
    .map(|c| c.clamp(0.0, 255.0))
}

fn assert_near(actual: f64, expected: f64, tolerance: f64, what: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{what}: got {actual:.1}, expected {expected:.1} ± {tolerance}"
    );
}

// Opens a real VP9 encoder and decoder.
#[test]
fn a_full_range_camera_is_sent_in_limited_range_and_previewed_alike() {
    for colour in SAMPLES {
        let ((y, u, v), preview) = through_the_pipeline(colour);
        let what = format!("{colour:?}");
        assert_near(
            expand_luma(y),
            f64::from(colour.0),
            4.0,
            &format!("Y of {what}"),
        );
        assert_near(
            expand_chroma(u),
            f64::from(colour.1),
            4.0,
            &format!("U of {what}"),
        );
        assert_near(
            expand_chroma(v),
            f64::from(colour.2),
            4.0,
            &format!("V of {what}"),
        );
        for (channel, expected) in full_range_rgb(colour).into_iter().enumerate() {
            assert_near(
                f64::from(preview[channel]),
                expected,
                4.0,
                &format!("preview channel {channel} of {what}"),
            );
        }
    }
}

/// The full-range conversion runs on the camera's buffer before the scaling to I420; a
/// limited-range frame is left exactly as it came.
#[test]
fn a_limited_range_frame_is_encoded_unchanged() {
    let pool = FramePool::new(1, nv12_len(WIDTH, HEIGHT));
    let mut data = pool.acquire().expect("buffer");
    fill(&mut data, (16, 64, 200));
    let mut frame = CameraFrame {
        width: WIDTH,
        height: HEIGHT,
        timestamp: Duration::ZERO,
        encoding: ColorEncoding::default(),
        format: mumcord_camera::PixelFormat::Nv12,
        data,
    };
    frame.limit_range();
    assert_eq!(frame.encoding.range, ColorRange::Limited);
    let mut i420 = vec![0; I420Frame::buffer_len(WIDTH, HEIGHT)];
    nv12_to_i420(&frame.data, (WIDTH, HEIGHT), &mut i420, (WIDTH, HEIGHT));
    let luma = (WIDTH * HEIGHT) as usize;
    assert!(i420[..luma].iter().all(|y| *y == 16));
    assert!(i420[luma..luma + luma / 4].iter().all(|u| *u == 64));
    assert!(i420[luma + luma / 4..].iter().all(|v| *v == 200));
}
