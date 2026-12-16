//! The camera's colour encoding reaches the background effects (#1141): a replaced background
//! is written in the frames' own matrix and range, and the person stays untouched. Its own test
//! binary, because it turns on the fixture mask through the environment.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mumcord_camera::{
    CameraError, CameraFrame, ColorEncoding, ColorMatrix, ColorRange, FramePool, FrameSink,
    TestCamera, nv12_len,
};
use mumcord_effects::{Background, BackgroundImage, Effects, EffectsConfig};
use mumcord_store::CameraEffectQuality;

const W: usize = 1280;
const H: usize = 720;
const FPS: u32 = 30;
/// Beyond the reach of the edge refinement, the light wrap and the mask's model pixels.
const MARGIN: u32 = 48;

/// Pure green as Y, U, V in each encoding (ITU-T H.273, rounded; the values bgmatte's own
/// tests use).
const GREEN_BT601_LIMITED: [u8; 3] = [145, 54, 34];
const GREEN_BT709_LIMITED: [u8; 3] = [173, 42, 26];
const GREEN_BT709_FULL: [u8; 3] = [182, 30, 12];

#[derive(Clone, Default)]
struct Collector(Arc<Mutex<Vec<Vec<u8>>>>);

impl Collector {
    fn count(&self) -> usize {
        self.0.lock().map(|f| f.len()).unwrap_or_default()
    }
}

impl FrameSink for Collector {
    fn frame(&mut self, frame: CameraFrame) {
        if let Ok(mut frames) = self.0.lock() {
            frames.push(frame.data.to_vec());
        }
    }

    fn ended(&mut self, _reason: CameraError) {}
}

/// Sends test-camera frame `n` tagged with `encoding` and waits for the effects' output.
fn process(
    input: &mut Box<dyn FrameSink>,
    collector: &Collector,
    pool: &FramePool,
    n: u64,
    encoding: ColorEncoding,
) -> Vec<u8> {
    let before = collector.count();
    let mut data = pool.acquire().expect("a free buffer");
    TestCamera::render(n, &mut data);
    input.frame(CameraFrame {
        width: W as u32,
        height: H as u32,
        timestamp: Duration::from_secs_f64(n as f64 / f64::from(FPS)),
        encoding,
        format: mumcord_camera::PixelFormat::Nv12,
        data,
    });
    let start = Instant::now();
    while collector.count() == before {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "effects thread stalled"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    collector
        .0
        .lock()
        .ok()
        .and_then(|frames| frames.last().cloned())
        .expect("a frame")
}

/// Whether the person's outline stays more than `MARGIN` away from `(x, y)` on every row
/// within `MARGIN` (`inside` false), or covers that whole neighbourhood (`inside` true).
fn clear_of_edges(x: u32, y: u32, frame: u64, inside: bool) -> bool {
    (y.saturating_sub(MARGIN)..=(y + MARGIN).min(H as u32 - 1)).all(|row| {
        match TestCamera::person_span(row, frame) {
            Some((s, e)) if inside => s + MARGIN <= x && x + MARGIN < e,
            Some((s, e)) => x + MARGIN < s || x > e + MARGIN,
            None => !inside,
        }
    })
}

fn points(frame: u64, inside: bool) -> Vec<(usize, usize)> {
    let mut points = Vec::new();
    for y in (MARGIN..H as u32 - MARGIN).step_by(23) {
        for x in (MARGIN..W as u32 - MARGIN).step_by(31) {
            if clear_of_edges(x, y, frame, inside) {
                points.push((x as usize, y as usize));
            }
        }
    }
    points
}

fn yuv(nv12: &[u8], x: usize, y: usize) -> [u8; 3] {
    let c = W * H + (y / 2) * W + (x / 2) * 2;
    [nv12[y * W + x], nv12[c], nv12[c + 1]]
}

/// Runs a few frames in `encoding` and checks the last: green background in that encoding,
/// the person exactly as the camera sent it.
fn check(
    input: &mut Box<dyn FrameSink>,
    collector: &Collector,
    pool: &FramePool,
    first: u64,
    encoding: ColorEncoding,
    green: [u8; 3],
) {
    let last = first + 5;
    let mut out = Vec::new();
    for n in first..=last {
        out = process(input, collector, pool, n, encoding);
    }
    let mut original = vec![0; nv12_len(W as u32, H as u32)];
    TestCamera::render(last, &mut original);

    let background = points(last, false);
    assert!(background.len() > 50, "too few background points");
    for (x, y) in background {
        let got = yuv(&out, x, y);
        assert!(
            got.iter().zip(green).all(|(&g, w)| g.abs_diff(w) <= 2),
            "{encoding:?}: background at {x},{y} is {got:?}, expected {green:?}"
        );
    }
    let person = points(last, true);
    assert!(person.len() > 20, "too few person points");
    for (x, y) in person {
        assert_eq!(
            yuv(&out, x, y),
            yuv(&original, x, y),
            "{encoding:?}: person at {x},{y}"
        );
    }
}

#[test]
fn a_replaced_background_takes_the_cameras_encoding() {
    // SAFETY: set before any other thread of this test binary reads the environment.
    unsafe { std::env::set_var("MUMCORD_TEST_SEGMENT_MASK", "fixture") };

    let green = image::RgbImage::from_pixel(64, 64, image::Rgb([0, 255, 0]));
    let collector = Collector::default();
    let config = EffectsConfig {
        fps: FPS,
        quality: CameraEffectQuality::Best,
        background: Background::Image(Arc::new(BackgroundImage::from_rgb(green))),
        on_battery: Arc::new(|| false),
    };
    let (effects, mut input) =
        Effects::start(config, Box::new(collector.clone())).expect("start effects");
    let pool = FramePool::new(2, nv12_len(W as u32, H as u32));

    // A camera that reports nothing: BT.601 limited range, as before cameras were asked.
    check(
        &mut input,
        &collector,
        &pool,
        0,
        ColorEncoding::default(),
        GREEN_BT601_LIMITED,
    );
    // The format changes to BT.709 while the camera runs.
    let bt709 = ColorEncoding {
        matrix: ColorMatrix::Bt709,
        range: ColorRange::Limited,
    };
    check(
        &mut input,
        &collector,
        &pool,
        10,
        bt709,
        GREEN_BT709_LIMITED,
    );
    let bt709_full = ColorEncoding {
        matrix: ColorMatrix::Bt709,
        range: ColorRange::Full,
    };
    check(
        &mut input,
        &collector,
        &pool,
        20,
        bt709_full,
        GREEN_BT709_FULL,
    );
    assert_eq!(effects.stats().unavailable, None);
}
