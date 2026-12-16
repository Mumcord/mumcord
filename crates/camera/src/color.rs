//! How a camera's Y, U and V values encode colours (issue #1141). Every backend reads it from
//! the format it negotiated and stamps it on each [`crate::CameraFrame`], so the background
//! effects work on the frames as they are, with the camera's own matrix and range.

/// The YUV → RGB matrix of a camera format.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ColorMatrix {
    /// ITU-R BT.601 (SDTV; also what JPEG and most small webcam modes use).
    #[default]
    Bt601,
    /// ITU-R BT.709 (HDTV; common on HD cameras).
    Bt709,
}

/// The code value range of a camera format.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ColorRange {
    /// Black at Y = 16, white at Y = 235 ("TV" or "video" range).
    #[default]
    Limited,
    /// 0..=255 ("PC" or "JPEG" range).
    Full,
}

/// Matrix and range of the frames of one capture. The default, BT.601 limited range, is what
/// a camera that reports nothing gets: Mumcord's behaviour before cameras were asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ColorEncoding {
    pub matrix: ColorMatrix,
    pub range: ColorRange,
}

/// Full-range luma (0..=255) to limited range (16..=235): Y' = 16 + Y · 219 / 255, rounded.
static LUMA_TO_LIMITED: [u8; 256] = limited_table(0, 16, 219);
/// Full-range chroma (0..=255) to limited range (16..=240) around 128:
/// C' = 128 + (C − 128) · 224 / 255, rounded; 128 stays 128.
static CHROMA_TO_LIMITED: [u8; 256] = limited_table(128, 128, 224);

/// One table of [`LUMA_TO_LIMITED`] or [`CHROMA_TO_LIMITED`]: the full-range code `reference`
/// becomes `offset`, and the 255 full-range steps shrink to `span`.
const fn limited_table(reference: i32, offset: i32, span: i32) -> [u8; 256] {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let scaled = (i as i32 - reference) * span;
        // Rounds half away from zero, the same both sides of 128.
        let rounded = if scaled < 0 {
            (scaled - 127) / 255
        } else {
            (scaled + 127) / 255
        };
        table[i] = (offset + rounded) as u8;
        i += 1;
    }
    table
}

/// Rewrites full-range samples in limited range in place: `luma` is a Y plane, `chroma` the U
/// and V samples (interleaved as in NV12 or as two planes as in I420; each byte maps alone).
/// One table lookup per byte, no allocation.
pub(crate) fn full_to_limited(luma: &mut [u8], chroma: &mut [u8]) {
    for y in luma {
        *y = LUMA_TO_LIMITED[usize::from(*y)];
    }
    for c in chroma {
        *c = CHROMA_TO_LIMITED[usize::from(*c)];
    }
}

impl ColorEncoding {
    /// BT.601 full range: what a JFIF/MJPEG picture decodes to.
    pub const JPEG: Self = Self {
        matrix: ColorMatrix::Bt601,
        range: ColorRange::Full,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_range_luma_maps_onto_16_to_235() {
        let mut luma = [0, 1, 128, 254, 255];
        full_to_limited(&mut luma, &mut []);
        assert_eq!(luma, [16, 17, 126, 234, 235]);
    }

    #[test]
    fn full_range_chroma_maps_onto_16_to_240_around_128() {
        let mut chroma = [0, 1, 127, 128, 129, 255];
        full_to_limited(&mut [], &mut chroma);
        assert_eq!(chroma, [16, 16, 127, 128, 129, 240]);
    }

    #[test]
    fn the_tables_are_monotonic_and_match_the_formula() {
        for i in 0..=255_u8 {
            let y = 16.0 + f64::from(i) * 219.0 / 255.0;
            let c = 128.0 + (f64::from(i) - 128.0) * 224.0 / 255.0;
            assert!((f64::from(LUMA_TO_LIMITED[usize::from(i)]) - y).abs() <= 0.5);
            assert!((f64::from(CHROMA_TO_LIMITED[usize::from(i)]) - c).abs() <= 0.5);
        }
        assert!(LUMA_TO_LIMITED.is_sorted());
        assert!(CHROMA_TO_LIMITED.is_sorted());
    }
}
