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

impl ColorEncoding {
    /// BT.601 full range: what a JFIF/MJPEG picture decodes to.
    pub const JPEG: Self = Self {
        matrix: ColorMatrix::Bt601,
        range: ColorRange::Full,
    };
}
