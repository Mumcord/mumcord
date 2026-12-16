//! Capture modes, the 16:9 crop and the choice of mode (FR-8.26).
//!
//! Every backend that negotiates formats itself (Linux portal/PipeWire and V4L2, Windows Media
//! Foundation) lists what a camera offers as [`Mode`]s and lets [`choose`] pick one, so the rule
//! "NV12/YUY2 first, MJPEG only when 720p30 needs it" lives in one place.

use crate::CaptureRequest;

/// Pixel formats Mumcord reads from a camera.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    Nv12,
    /// Packed 4:2:2, `Y0 U Y1 V`.
    Yuy2,
    Mjpeg,
}

impl PixelFormat {
    fn is_raw(self) -> bool {
        self != Self::Mjpeg
    }

    /// Tie-break between formats of equal quality: NV12 needs the least work.
    fn rank(self) -> u8 {
        match self {
            Self::Nv12 => 2,
            Self::Yuy2 => 1,
            Self::Mjpeg => 0,
        }
    }
}

/// Frames per second as a fraction (`num / den`), the way both APIs describe frame rates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    pub num: u32,
    pub den: u32,
}

impl Rate {
    // Media Foundation always reports rates as fractions; only Linux and tests build whole ones.
    #[cfg(any(target_os = "linux", test))]
    pub const fn fps(num: u32) -> Self {
        Self { num, den: 1 }
    }

    /// Rounded to whole frames, so 30000/1001 counts as 30.
    pub fn rounded(self) -> u32 {
        if self.den == 0 {
            return 0;
        }
        let (num, den) = (u64::from(self.num), u64::from(self.den));
        u32::try_from((num + den / 2) / den).unwrap_or(u32::MAX)
    }
}

/// One way a camera can deliver pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pub format: PixelFormat,
    pub width: u32,
    pub height: u32,
    pub rate: Rate,
}

/// How a camera picture becomes the delivered frame: a centred 16:9 crop, shrunk by a whole
/// factor when the camera only offers larger pictures than requested.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    /// Top-left corner of the crop in camera pixels; both even, so chroma samples line up.
    pub x: u32,
    pub y: u32,
    /// Each output pixel averages a `step × step` box of camera pixels.
    pub step: u32,
    /// Delivered frame size; both even, as NV12 needs.
    pub width: u32,
    pub height: u32,
}

impl Geometry {
    /// The crop for a `width × height` camera picture that fits in `max_width × max_height`.
    /// `None` when the picture is too small to give an even-sized frame.
    pub fn new(width: u32, height: u32, max_width: u32, max_height: u32) -> Option<Self> {
        let (width64, height64) = (u64::from(width), u64::from(height));
        // Widest 16:9 area inside the picture: 4:3 cameras lose rows, ultra-wide ones columns.
        let (crop_w, crop_h) = if width64 * 9 >= height64 * 16 {
            ((height64 * 16 / 9) as u32, height)
        } else {
            (width, (width64 * 9 / 16) as u32)
        };
        let max_width = max_width.max(2);
        let max_height = max_height.max(2);
        let step = crop_w
            .div_ceil(max_width)
            .max(crop_h.div_ceil(max_height))
            .max(1);
        let out_w = (crop_w / step) & !1;
        let out_h = (crop_h / step) & !1;
        if out_w == 0 || out_h == 0 {
            return None;
        }
        Some(Self {
            x: ((width - out_w * step) / 2) & !1,
            y: ((height - out_h * step) / 2) & !1,
            step,
            width: out_w,
            height: out_h,
        })
    }
}

/// Ordering key of a mode: smooth frame rate first, then picture size, then frame rate, then
/// the cheaper format, then the smaller camera picture (less to read and crop away).
fn score(mode: &Mode, request: &CaptureRequest) -> Option<(bool, u64, u32, u8, i64)> {
    let geometry = Geometry::new(
        mode.width,
        mode.height,
        request.max_width,
        request.max_height,
    )?;
    let fps = mode.rate.rounded().min(request.max_fps);
    if fps == 0 {
        return None;
    }
    let area = u64::from(geometry.width) * u64::from(geometry.height);
    let source = i64::from(mode.width) * i64::from(mode.height);
    Some((
        fps >= request.max_fps,
        area,
        fps,
        mode.format.rank(),
        -source,
    ))
}

/// Picks the mode to capture with (FR-8.26): the best NV12/YUY2 mode, unless only MJPEG reaches
/// the full request (720p at 30 fps, typical for USB 2 cameras). `None` when nothing is usable.
pub fn choose(modes: &[Mode], request: &CaptureRequest) -> Option<Mode> {
    let best = |raw: bool| {
        modes
            .iter()
            .filter(|mode| mode.format.is_raw() == raw)
            .filter_map(|mode| score(mode, request).map(|key| (key, *mode)))
            .max_by_key(|(key, _)| *key)
    };
    let full_area = u64::from(request.max_width) * u64::from(request.max_height);
    let is_full = |key: &(bool, u64, u32, u8, i64)| key.0 && key.1 >= full_area;
    match (best(true), best(false)) {
        (Some((raw_key, raw)), Some((mjpeg_key, mjpeg))) => {
            if !is_full(&raw_key) && is_full(&mjpeg_key) {
                Some(mjpeg)
            } else {
                Some(raw)
            }
        }
        (Some((_, raw)), None) => Some(raw),
        (None, Some((_, mjpeg))) => Some(mjpeg),
        (None, None) => None,
    }
}

/// The modes to try, best first (FR-8.26): [`choose`] for the request, then the same at a lower
/// frame rate, then a smaller picture. Some cameras list modes they never deliver pictures in
/// (seen: 720p and 1080p at 30 fps over NV12), so a backend moves on when one stays silent.
/// Only the V4L2 backend can tell a silent mode apart; the others pick with [`choose`].
#[cfg(target_os = "linux")]
pub fn candidates(modes: &[Mode], request: &CaptureRequest) -> Vec<Mode> {
    let lower_fps = CaptureRequest {
        max_fps: (request.max_fps / 2).max(1),
        ..*request
    };
    let smaller = CaptureRequest {
        max_width: request.max_width.min(640),
        max_height: request.max_height.min(360),
        ..*request
    };
    let smaller_lower_fps = CaptureRequest {
        max_fps: lower_fps.max_fps,
        ..smaller
    };
    let mut out: Vec<Mode> = Vec::new();
    for attempt in [*request, lower_fps, smaller, smaller_lower_fps] {
        if let Some(mode) = choose(modes, &attempt)
            && !out.contains(&mode)
        {
            out.push(mode);
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn mode(format: PixelFormat, width: u32, height: u32, fps: u32) -> Mode {
        Mode {
            format,
            width,
            height,
            rate: Rate::fps(fps),
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn candidates_fall_back_to_a_lower_frame_rate_then_a_smaller_picture() {
        // The modes a Logitech StreamCam lists: only 720p at 15 fps actually delivers.
        let modes = [
            mode(PixelFormat::Nv12, 1920, 1080, 30),
            mode(PixelFormat::Nv12, 1920, 1080, 15),
            mode(PixelFormat::Nv12, 1280, 720, 30),
            mode(PixelFormat::Nv12, 1280, 720, 15),
            mode(PixelFormat::Nv12, 640, 360, 30),
        ];
        let request = CaptureRequest::default();
        let list = candidates(&modes, &request);
        assert_eq!(list.first(), choose(&modes, &request).as_ref());
        assert_eq!(list.first().map(|m| m.rate.rounded()), Some(30));
        assert!(list.contains(&mode(PixelFormat::Nv12, 1280, 720, 15)));
        assert!(list.contains(&mode(PixelFormat::Nv12, 640, 360, 30)));
        let unique: std::collections::HashSet<_> = list
            .iter()
            .map(|m| (m.width, m.height, m.rate.rounded()))
            .collect();
        assert_eq!(unique.len(), list.len(), "no mode is tried twice");
    }

    fn request() -> CaptureRequest {
        CaptureRequest::default()
    }

    #[test]
    fn a_16_9_picture_is_kept_whole() {
        let g = Geometry::new(1280, 720, 1280, 720).unwrap();
        assert_eq!(
            g,
            Geometry {
                x: 0,
                y: 0,
                step: 1,
                width: 1280,
                height: 720
            }
        );
    }

    #[test]
    fn a_4_3_picture_loses_top_and_bottom_rows_equally() {
        let g = Geometry::new(640, 480, 1280, 720).unwrap();
        assert_eq!((g.x, g.y, g.step, g.width, g.height), (0, 60, 1, 640, 360));
        let g = Geometry::new(1280, 960, 1280, 720).unwrap();
        assert_eq!((g.x, g.y, g.width, g.height), (0, 120, 1280, 720));
    }

    #[test]
    fn an_ultra_wide_picture_loses_columns() {
        let g = Geometry::new(2560, 720, 1280, 720).unwrap();
        assert_eq!(
            (g.x, g.y, g.step, g.width, g.height),
            (640, 0, 1, 1280, 720)
        );
    }

    #[test]
    fn a_larger_picture_is_shrunk_by_a_whole_factor() {
        let g = Geometry::new(1920, 1080, 1280, 720).unwrap();
        assert_eq!((g.x, g.y, g.step, g.width, g.height), (0, 0, 2, 960, 540));
        let g = Geometry::new(2560, 1440, 1280, 720).unwrap();
        assert_eq!((g.step, g.width, g.height), (2, 1280, 720));
    }

    #[test]
    fn odd_sizes_give_even_frames_and_an_even_offset() {
        let g = Geometry::new(176, 144, 1280, 720).unwrap();
        assert_eq!((g.width, g.height), (176, 98));
        assert_eq!(g.x % 2, 0);
        assert_eq!(g.y % 2, 0);
        assert!(g.y + g.height <= 144);
        assert_eq!(Geometry::new(1, 1, 1280, 720), None);
    }

    #[test]
    fn raw_720p30_wins_over_mjpeg() {
        let modes = [
            mode(PixelFormat::Mjpeg, 1280, 720, 30),
            mode(PixelFormat::Yuy2, 1280, 720, 30),
            mode(PixelFormat::Yuy2, 640, 480, 30),
        ];
        assert_eq!(choose(&modes, &request()), Some(modes[1]));
    }

    #[test]
    fn mjpeg_is_used_only_when_raw_cannot_reach_720p30() {
        // Typical USB 2 camera: YUY2 720p only at 10 fps.
        let modes = [
            mode(PixelFormat::Yuy2, 1280, 720, 10),
            mode(PixelFormat::Yuy2, 640, 480, 30),
            mode(PixelFormat::Mjpeg, 1280, 720, 30),
        ];
        assert_eq!(choose(&modes, &request()), Some(modes[2]));
    }

    #[test]
    fn mjpeg_that_does_not_reach_720p30_is_not_used() {
        let modes = [
            mode(PixelFormat::Yuy2, 640, 480, 30),
            mode(PixelFormat::Mjpeg, 960, 540, 30),
        ];
        assert_eq!(choose(&modes, &request()), Some(modes[0]));
    }

    #[test]
    fn smooth_rate_beats_size_and_nv12_beats_yuy2() {
        let modes = [
            mode(PixelFormat::Yuy2, 1280, 720, 10),
            mode(PixelFormat::Yuy2, 640, 360, 30),
            mode(PixelFormat::Nv12, 640, 360, 30),
        ];
        assert_eq!(choose(&modes, &request()), Some(modes[2]));
    }

    #[test]
    fn ntsc_rates_count_as_30_and_mjpeg_only_cameras_work() {
        let modes = [Mode {
            format: PixelFormat::Mjpeg,
            width: 1280,
            height: 720,
            rate: Rate {
                num: 30000,
                den: 1001,
            },
        }];
        assert_eq!(choose(&modes, &request()), Some(modes[0]));
        assert_eq!(choose(&[], &request()), None);
    }

    #[test]
    fn a_smaller_request_is_honoured() {
        let small = CaptureRequest {
            max_width: 640,
            max_height: 360,
            max_fps: 15,
        };
        let modes = [
            mode(PixelFormat::Yuy2, 1280, 720, 30),
            mode(PixelFormat::Yuy2, 640, 480, 30),
        ];
        // Both fit after crop (and halving for 720p); the 640×480 one needs less work.
        assert_eq!(choose(&modes, &small), Some(modes[1]));
    }

    #[test]
    fn a_rate_without_a_denominator_rounds_to_zero_and_is_never_chosen() {
        let broken = Mode {
            format: PixelFormat::Nv12,
            width: 1280,
            height: 720,
            rate: Rate { num: 30, den: 0 },
        };
        assert_eq!(broken.rate.rounded(), 0);
        assert_eq!(choose(&[broken], &CaptureRequest::default()), None);
        let silent = CaptureRequest {
            max_fps: 0,
            ..CaptureRequest::default()
        };
        assert_eq!(
            choose(&[mode(PixelFormat::Nv12, 1280, 720, 30)], &silent),
            None
        );
    }
}
