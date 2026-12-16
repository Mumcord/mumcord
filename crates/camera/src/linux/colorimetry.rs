//! The colour encoding of a negotiated Linux camera format: V4L2's colorspace, Y'CbCr encoding
//! and quantization, or the colour matrix and range of a PipeWire (SPA) video format.
//!
//! Matrices Mumcord's effects can't use (BT.2020, SMPTE 240M) and unknown values fall back to
//! BT.601, the encoding frames had before cameras were asked.

use pipewire::spa::sys::{SPA_VIDEO_COLOR_MATRIX_BT709, SPA_VIDEO_COLOR_RANGE_0_255};
use v4l::v4l_sys::{
    v4l2_colorspace_V4L2_COLORSPACE_DCI_P3 as COLORSPACE_DCI_P3,
    v4l2_colorspace_V4L2_COLORSPACE_JPEG as COLORSPACE_JPEG,
    v4l2_colorspace_V4L2_COLORSPACE_REC709 as COLORSPACE_REC709,
    v4l2_quantization_V4L2_QUANTIZATION_FULL_RANGE as QUANTIZATION_FULL_RANGE,
    v4l2_quantization_V4L2_QUANTIZATION_LIM_RANGE as QUANTIZATION_LIM_RANGE,
    v4l2_ycbcr_encoding_V4L2_YCBCR_ENC_601 as YCBCR_ENC_601,
    v4l2_ycbcr_encoding_V4L2_YCBCR_ENC_709 as YCBCR_ENC_709,
    v4l2_ycbcr_encoding_V4L2_YCBCR_ENC_DEFAULT as YCBCR_ENC_DEFAULT,
    v4l2_ycbcr_encoding_V4L2_YCBCR_ENC_SYCC as YCBCR_ENC_SYCC,
    v4l2_ycbcr_encoding_V4L2_YCBCR_ENC_XV601 as YCBCR_ENC_XV601,
    v4l2_ycbcr_encoding_V4L2_YCBCR_ENC_XV709 as YCBCR_ENC_XV709,
};

use crate::{ColorEncoding, ColorMatrix, ColorRange};

/// From `struct v4l2_pix_format`'s `colorspace`, `ycbcr_enc` and `quantization` after
/// `VIDIOC_S_FMT`. The defaults follow the kernel's `V4L2_MAP_*_DEFAULT` rules for Y'CbCr
/// formats: the encoding comes from the colorspace, and only the JPEG colorspace is full range.
pub fn v4l2(colorspace: u32, ycbcr_enc: u32, quantization: u32) -> ColorEncoding {
    let matrix = match ycbcr_enc {
        YCBCR_ENC_709 | YCBCR_ENC_XV709 => ColorMatrix::Bt709,
        YCBCR_ENC_601 | YCBCR_ENC_XV601 | YCBCR_ENC_SYCC => ColorMatrix::Bt601,
        YCBCR_ENC_DEFAULT if colorspace == COLORSPACE_REC709 || colorspace == COLORSPACE_DCI_P3 => {
            ColorMatrix::Bt709
        }
        _ => ColorMatrix::Bt601,
    };
    let range = match quantization {
        QUANTIZATION_FULL_RANGE => ColorRange::Full,
        QUANTIZATION_LIM_RANGE => ColorRange::Limited,
        _ if colorspace == COLORSPACE_JPEG => ColorRange::Full,
        _ => ColorRange::Limited,
    };
    ColorEncoding { matrix, range }
}

/// From the `colorMatrix` and `colorRange` properties of a negotiated SPA video format; either
/// may be missing.
pub fn spa(matrix: Option<u32>, range: Option<u32>) -> ColorEncoding {
    ColorEncoding {
        matrix: match matrix {
            Some(SPA_VIDEO_COLOR_MATRIX_BT709) => ColorMatrix::Bt709,
            _ => ColorMatrix::Bt601,
        },
        range: match range {
            Some(SPA_VIDEO_COLOR_RANGE_0_255) => ColorRange::Full,
            _ => ColorRange::Limited,
        },
    }
}

#[cfg(test)]
mod tests {
    use pipewire::spa::sys::{
        SPA_VIDEO_COLOR_MATRIX_BT601, SPA_VIDEO_COLOR_MATRIX_BT2020,
        SPA_VIDEO_COLOR_MATRIX_UNKNOWN, SPA_VIDEO_COLOR_RANGE_16_235,
        SPA_VIDEO_COLOR_RANGE_UNKNOWN,
    };
    use v4l::v4l_sys::{
        v4l2_colorspace_V4L2_COLORSPACE_BT2020 as COLORSPACE_BT2020,
        v4l2_colorspace_V4L2_COLORSPACE_DEFAULT as COLORSPACE_DEFAULT,
        v4l2_colorspace_V4L2_COLORSPACE_SMPTE170M as COLORSPACE_SMPTE170M,
        v4l2_colorspace_V4L2_COLORSPACE_SRGB as COLORSPACE_SRGB,
        v4l2_quantization_V4L2_QUANTIZATION_DEFAULT as QUANTIZATION_DEFAULT,
        v4l2_ycbcr_encoding_V4L2_YCBCR_ENC_BT2020 as YCBCR_ENC_BT2020,
    };

    use super::*;

    const BT601_LIMITED: ColorEncoding = ColorEncoding {
        matrix: ColorMatrix::Bt601,
        range: ColorRange::Limited,
    };
    const BT709_LIMITED: ColorEncoding = ColorEncoding {
        matrix: ColorMatrix::Bt709,
        range: ColorRange::Limited,
    };
    const BT709_FULL: ColorEncoding = ColorEncoding {
        matrix: ColorMatrix::Bt709,
        range: ColorRange::Full,
    };

    const DEFAULT_ENC: u32 = YCBCR_ENC_DEFAULT;
    const DEFAULT_QUANT: u32 = QUANTIZATION_DEFAULT;

    #[test]
    fn v4l2_defaults_follow_the_colorspace() {
        // uvcvideo's usual answer: sRGB primaries, everything else default.
        let srgb = COLORSPACE_SRGB;
        assert_eq!(v4l2(srgb, DEFAULT_ENC, DEFAULT_QUANT), BT601_LIMITED);
        let smpte170m = COLORSPACE_SMPTE170M;
        assert_eq!(v4l2(smpte170m, DEFAULT_ENC, DEFAULT_QUANT), BT601_LIMITED);
        let rec709 = COLORSPACE_REC709;
        assert_eq!(v4l2(rec709, DEFAULT_ENC, DEFAULT_QUANT), BT709_LIMITED);
        let dci_p3 = COLORSPACE_DCI_P3;
        assert_eq!(v4l2(dci_p3, DEFAULT_ENC, DEFAULT_QUANT), BT709_LIMITED);
        let jpeg = COLORSPACE_JPEG;
        assert_eq!(v4l2(jpeg, DEFAULT_ENC, DEFAULT_QUANT), ColorEncoding::JPEG);
    }

    #[test]
    fn v4l2_explicit_values_win_over_the_colorspace() {
        let srgb = COLORSPACE_SRGB;
        let rec709 = COLORSPACE_REC709;
        let jpeg = COLORSPACE_JPEG;
        let full = QUANTIZATION_FULL_RANGE;
        let limited = QUANTIZATION_LIM_RANGE;
        // A UVC camera whose descriptor says BT.709 matrix with sRGB primaries.
        assert_eq!(v4l2(srgb, YCBCR_ENC_709, DEFAULT_QUANT), BT709_LIMITED);
        assert_eq!(v4l2(srgb, YCBCR_ENC_XV709, full), BT709_FULL);
        assert_eq!(v4l2(rec709, YCBCR_ENC_601, DEFAULT_QUANT), BT601_LIMITED);
        assert_eq!(v4l2(rec709, YCBCR_ENC_XV601, DEFAULT_QUANT), BT601_LIMITED);
        assert_eq!(v4l2(srgb, YCBCR_ENC_SYCC, full), ColorEncoding::JPEG);
        assert_eq!(v4l2(jpeg, DEFAULT_ENC, limited), BT601_LIMITED);
    }

    #[test]
    fn v4l2_unusable_or_unknown_values_fall_back_to_bt601_limited() {
        let default = COLORSPACE_DEFAULT;
        assert_eq!(v4l2(default, DEFAULT_ENC, DEFAULT_QUANT), BT601_LIMITED);
        let bt2020 = COLORSPACE_BT2020;
        assert_eq!(v4l2(bt2020, YCBCR_ENC_BT2020, DEFAULT_QUANT), BT601_LIMITED);
        assert_eq!(v4l2(99, 99, 99), BT601_LIMITED);
    }

    #[test]
    fn spa_matrix_and_range_map_one_to_one() {
        assert_eq!(
            spa(
                Some(SPA_VIDEO_COLOR_MATRIX_BT709),
                Some(SPA_VIDEO_COLOR_RANGE_16_235)
            ),
            BT709_LIMITED
        );
        assert_eq!(
            spa(
                Some(SPA_VIDEO_COLOR_MATRIX_BT709),
                Some(SPA_VIDEO_COLOR_RANGE_0_255)
            ),
            BT709_FULL
        );
        assert_eq!(
            spa(
                Some(SPA_VIDEO_COLOR_MATRIX_BT601),
                Some(SPA_VIDEO_COLOR_RANGE_0_255)
            ),
            ColorEncoding::JPEG
        );
        assert_eq!(
            spa(
                Some(SPA_VIDEO_COLOR_MATRIX_BT601),
                Some(SPA_VIDEO_COLOR_RANGE_16_235)
            ),
            BT601_LIMITED
        );
    }

    #[test]
    fn spa_without_colorimetry_stays_bt601_limited() {
        assert_eq!(spa(None, None), BT601_LIMITED);
        assert_eq!(
            spa(
                Some(SPA_VIDEO_COLOR_MATRIX_UNKNOWN),
                Some(SPA_VIDEO_COLOR_RANGE_UNKNOWN)
            ),
            BT601_LIMITED
        );
        assert_eq!(
            spa(Some(SPA_VIDEO_COLOR_MATRIX_BT2020), None),
            BT601_LIMITED
        );
    }
}
