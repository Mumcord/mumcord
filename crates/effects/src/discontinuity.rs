//! Spots breaks in the camera's frame stream after which the background effects' temporal
//! smoothing must start afresh (issue #1152, an idea from Papo's camera effects).
//!
//! The smoothing blends each new mask with the masks of the frames before it. After a break
//! those older masks show a different picture, so keeping them briefly gives a wrong cut-out
//! (a halo, or the outline lagging behind). A break is:
//! - a gap between two frames longer than [`MAX_GAP`] (the camera stalled, the app was
//!   suspended);
//! - a timestamp equal to or before the previous one (the timestamps are monotonic, so this
//!   only happens when the capture started over);
//! - a change of the negotiated format: size, pixel format or colour encoding.

use std::time::Duration;

use mumcord_camera::{CameraFrame, ColorEncoding, PixelFormat};

/// The longest pause between two frames that the smoothing still bridges.
pub(crate) const MAX_GAP: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, PartialEq, Eq)]
struct Format {
    width: u32,
    height: u32,
    pixels: PixelFormat,
    encoding: ColorEncoding,
}

impl Format {
    fn of(frame: &CameraFrame) -> Self {
        Self {
            width: frame.width,
            height: frame.height,
            pixels: frame.format,
            encoding: frame.encoding,
        }
    }
}

/// Remembers the previous frame's timestamp and format. Copies and compares a few words per
/// frame; never allocates.
#[derive(Default)]
pub(crate) struct Discontinuity {
    last: Option<(Duration, Format)>,
}

impl Discontinuity {
    /// Whether `frame` breaks the stream: the effects then reset their history before it.
    /// The first frame never does, since the history is still empty.
    pub(crate) fn breaks(&mut self, frame: &CameraFrame) -> bool {
        let format = Format::of(frame);
        let broken = self.last.is_some_and(|(timestamp, last)| {
            format != last || frame.timestamp <= timestamp || frame.timestamp - timestamp > MAX_GAP
        });
        self.last = Some((frame.timestamp, format));
        broken
    }
}

#[cfg(test)]
mod tests {
    use mumcord_camera::{ColorMatrix, ColorRange, FramePool, nv12_len};

    use super::*;

    const STEP: Duration = Duration::from_millis(33);

    fn frame(pool: &FramePool, width: u32, height: u32, timestamp: Duration) -> CameraFrame {
        CameraFrame {
            width,
            height,
            timestamp,
            encoding: ColorEncoding::default(),
            format: PixelFormat::Nv12,
            data: pool.acquire().expect("free buffer"),
        }
    }

    /// Feeds 30 frames at 30 fps, letting `change` alter each by its index, and counts the
    /// breaks.
    fn resets(change: impl Fn(u32, &mut CameraFrame)) -> usize {
        let pool = FramePool::new(1, nv12_len(1280, 720));
        let mut detector = Discontinuity::default();
        let mut timestamp = Duration::ZERO;
        (0..30)
            .filter(|&index| {
                let mut frame = frame(&pool, 1280, 720, timestamp);
                change(index, &mut frame);
                timestamp = frame.timestamp + STEP;
                detector.breaks(&frame)
            })
            .count()
    }

    fn at(when: bool, frame: &mut CameraFrame, change: impl Fn(&mut CameraFrame)) {
        if when {
            change(frame);
        }
    }

    #[test]
    fn a_steady_stream_never_resets() {
        assert_eq!(resets(|_, _| {}), 0);
    }

    #[test]
    fn a_gap_resets_once() {
        assert_eq!(
            resets(|index, frame| at(index == 15, frame, |f| f.timestamp += MAX_GAP)),
            1
        );
    }

    #[test]
    fn a_gap_of_exactly_the_limit_is_bridged() {
        assert_eq!(
            resets(|index, frame| at(index == 15, frame, |f| f.timestamp += MAX_GAP - STEP)),
            0
        );
    }

    #[test]
    fn a_backward_timestamp_resets_once() {
        assert_eq!(
            resets(|index, frame| at(index == 15, frame, |f| f.timestamp -= STEP * 5)),
            1
        );
    }

    #[test]
    fn a_repeated_timestamp_resets_once() {
        assert_eq!(
            resets(|index, frame| at(index == 15, frame, |f| f.timestamp -= STEP)),
            1
        );
    }

    #[test]
    fn a_new_size_resets_once() {
        assert_eq!(
            resets(|index, frame| at(index >= 15, frame, |f| {
                f.width = 640;
                f.height = 360;
            })),
            1
        );
        assert_eq!(
            resets(|index, frame| at(index >= 15, frame, |f| f.height = 360)),
            1
        );
    }

    #[test]
    fn a_new_pixel_format_resets_once() {
        assert_eq!(
            resets(|index, frame| at(index >= 15, frame, |f| f.format = PixelFormat::Yuy2)),
            1
        );
    }

    #[test]
    fn a_new_colour_encoding_resets_once() {
        assert_eq!(
            resets(|index, frame| at(index >= 15, frame, |f| f.encoding.range = ColorRange::Full)),
            1
        );
        assert_eq!(
            resets(
                |index, frame| at(index >= 15, frame, |f| f.encoding.matrix =
                    ColorMatrix::Bt709)
            ),
            1
        );
    }
}
