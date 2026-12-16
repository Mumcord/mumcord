//! Whole-screen capture on X11 (FR-2.42 – FR-2.46).
//!
//! On X11 only the whole screen is shared, so the root window is read with the core `GetImage`
//! request. That needs no extension and no extra crate beyond the `x11rb` the app already uses.
//! The picture is scaled into the encoder's box and converted to I420 in one pass.
//!
//! The sound is the desktop's through PipeWire, as on Wayland (FR-7.81): with the whole screen
//! shared there is no window whose app could be asked for. PipeWire is Linux's sound server, so
//! a share on the BSDs carries no sound.
//!
//! The picture is scaled into the encoder's box by the shared capture conversion, which reads
//! each source pixel once: the whole screen is read at the source's size every frame, so a
//! full-size intermediate would cost more than the encode.

use hwcodec::I420Frame;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, ImageFormat, ImageOrder};
use x11rb::rust_connection::RustConnection;

use super::capture::CaptureSource;
use super::convert::bgra_to_i420;
use super::signal::ShareKind;
#[cfg(target_os = "linux")]
use super::sound::pick;
use super::sound::{SoundOutcome, SoundRequest};

/// Why the screen cannot be captured.
#[derive(Debug, thiserror::Error)]
pub enum X11CaptureError {
    #[error("cannot connect to the X server: {0}")]
    Connect(String),
    #[error("the screen format is not supported: {0}")]
    Format(String),
}

/// Captures the first screen of the X server named by `DISPLAY`.
pub struct X11Capture {
    conn: RustConnection,
    root: u32,
    width: u16,
    height: u16,
}

impl X11Capture {
    pub fn new() -> Result<Self, X11CaptureError> {
        let (conn, screen_num) =
            x11rb::connect(None).map_err(|e| X11CaptureError::Connect(e.to_string()))?;
        Self::on(conn, screen_num)
    }

    /// Captures screen `screen_num` of an open connection.
    fn on(conn: RustConnection, screen_num: usize) -> Result<Self, X11CaptureError> {
        let setup = conn.setup();
        let screen = setup
            .roots
            .get(screen_num)
            .ok_or_else(|| X11CaptureError::Format(format!("no screen {screen_num}")))?;
        let depth = screen.root_depth;
        let format = setup
            .pixmap_formats
            .iter()
            .find(|f| f.depth == depth)
            .ok_or_else(|| {
                X11CaptureError::Format(format!("no pixmap format for depth {depth}"))
            })?;
        // Every X server in practice hands out 32 bits per pixel, little endian, for 24-bit
        // colour; anything else would need its own unpacking.
        if format.bits_per_pixel != 32 || setup.image_byte_order != ImageOrder::LSB_FIRST {
            return Err(X11CaptureError::Format(format!(
                "{} bits per pixel at depth {depth}",
                format.bits_per_pixel
            )));
        }
        Ok(Self {
            root: screen.root,
            width: screen.width_in_pixels,
            height: screen.height_in_pixels,
            conn,
        })
    }
}

impl CaptureSource for X11Capture {
    /// X11 has no picker: the whole screen is shared.
    fn kind(&self) -> Option<ShareKind> {
        Some(ShareKind::Screen)
    }

    fn take_sound(&mut self, request: SoundRequest) -> SoundOutcome {
        #[cfg(target_os = "linux")]
        {
            pick::take(request, &[])
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = request;
            SoundOutcome::NoSound
        }
    }

    fn frame(&mut self, max_width: u32, max_height: u32) -> Option<I420Frame> {
        let image = self
            .conn
            .get_image(
                ImageFormat::Z_PIXMAP,
                self.root,
                0,
                0,
                self.width,
                self.height,
                !0,
            )
            .ok()?
            .reply();
        match image {
            Ok(image) => bgra_to_i420(
                &image.data,
                u32::from(self.width),
                u32::from(self.height),
                max_width,
                max_height,
            ),
            Err(e) => {
                tracing::warn!("screen capture failed: {e}");
                None
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::thread::JoinHandle;

    use x11rb::protocol::xproto::{Depth, Format, GetImageReply, Screen, Setup};
    use x11rb::rust_connection::DefaultStream;
    use x11rb::x11_utils::Serialize;

    use super::*;

    const ROOT: u32 = 0x100;
    const QUERY_EXTENSION: u8 = 98;
    const GET_IMAGE: u8 = 73;

    /// How the pretend X server answers `GetImage`.
    #[derive(Clone, Copy)]
    enum Answer {
        /// A picture of the screen's size whose blue channel is `0x40`.
        Picture,
        /// A `Match` error, as when the root window cannot be read.
        Error,
    }

    /// A screen of `width` × `height` at depth 24 with `bits` per pixel.
    fn setup(width: u16, height: u16, bits: u8, order: ImageOrder) -> Setup {
        let mut setup = Setup {
            status: 1,
            protocol_major_version: 11,
            resource_id_mask: 0x001f_ffff,
            maximum_request_length: u16::MAX,
            image_byte_order: order,
            bitmap_format_scanline_unit: 32,
            bitmap_format_scanline_pad: 32,
            min_keycode: 8,
            max_keycode: 255,
            pixmap_formats: vec![Format {
                depth: 24,
                bits_per_pixel: bits,
                scanline_pad: 32,
            }],
            roots: vec![Screen {
                root: ROOT,
                width_in_pixels: width,
                height_in_pixels: height,
                root_depth: 24,
                allowed_depths: vec![Depth {
                    depth: 24,
                    visuals: Vec::new(),
                }],
                ..Screen::default()
            }],
            ..Setup::default()
        };
        setup.length = u16::try_from((setup.serialize().len() - 8) / 4).unwrap();
        setup
    }

    /// A pretend X server on one end of a socket pair: it answers the connection setup with
    /// `setup`, says no to every extension and answers `GetImage` as `answer` says. Returns the
    /// client's connection and the server thread, which ends with the connection and reports
    /// how many images were asked for.
    fn x_server(setup: Setup, answer: Answer) -> (RustConnection, JoinHandle<usize>) {
        let (client, mut server) = UnixStream::pair().unwrap();
        let (width, height) = setup
            .roots
            .first()
            .map_or((0, 0), |s| (s.width_in_pixels, s.height_in_pixels));
        let thread = std::thread::spawn(move || {
            let mut hello = [0u8; 12];
            server.read_exact(&mut hello).unwrap();
            server.write_all(&setup.serialize()).unwrap();
            let (mut sequence, mut images) = (0u16, 0);
            let mut head = [0u8; 4];
            while server.read_exact(&mut head).is_ok() {
                let words = usize::from(u16::from_le_bytes([head[2], head[3]]));
                let mut rest = vec![0u8; words.saturating_sub(1) * 4];
                server.read_exact(&mut rest).unwrap();
                sequence = sequence.wrapping_add(1);
                let mut reply = [0u8; 32];
                reply[2..4].copy_from_slice(&sequence.to_le_bytes());
                let reply = match (head[0], answer) {
                    (GET_IMAGE, Answer::Picture) => {
                        images += 1;
                        let pixels = usize::from(width) * usize::from(height);
                        GetImageReply {
                            depth: 24,
                            sequence,
                            visual: 0,
                            data: [0x40, 0, 0, 0].repeat(pixels),
                        }
                        .serialize()
                    }
                    (GET_IMAGE, Answer::Error) => {
                        images += 1;
                        reply[1] = 8;
                        reply[10] = GET_IMAGE;
                        reply.to_vec()
                    }
                    // QueryExtension (BIG-REQUESTS): not present.
                    (QUERY_EXTENSION, _) => {
                        reply[0] = 1;
                        reply.to_vec()
                    }
                    (opcode, _) => panic!("unexpected request {opcode}"),
                };
                if server.write_all(&reply).is_err() {
                    break;
                }
            }
            images
        });
        let (stream, _) = DefaultStream::from_unix_stream(client).unwrap();
        (
            RustConnection::connect_to_stream(stream, 0).unwrap(),
            thread,
        )
    }

    #[test]
    fn the_whole_screen_is_read_and_scaled_into_the_box() {
        let (conn, server) = x_server(setup(64, 32, 32, ImageOrder::LSB_FIRST), Answer::Picture);
        let mut capture = X11Capture::on(conn, 0).unwrap();
        assert_eq!(capture.kind(), Some(ShareKind::Screen));
        let frame = capture.frame(32, 32).expect("a picture");
        assert_eq!((frame.width(), frame.height()), (32, 16), "aspect kept");
        let full = capture.frame(640, 480).expect("a second picture");
        assert_eq!((full.width(), full.height()), (64, 32), "never scaled up");
        drop(capture);
        assert_eq!(server.join().unwrap(), 2);
    }

    #[test]
    fn a_refused_image_gives_no_picture() {
        let (conn, server) = x_server(setup(16, 16, 32, ImageOrder::LSB_FIRST), Answer::Error);
        let mut capture = X11Capture::on(conn, 0).unwrap();
        assert!(capture.frame(16, 16).is_none());
        drop(capture);
        assert_eq!(server.join().unwrap(), 1);
    }

    #[test]
    fn unusual_screen_formats_are_refused() {
        for (setup, what) in [
            (
                setup(16, 16, 24, ImageOrder::LSB_FIRST),
                "24 bits per pixel",
            ),
            (setup(16, 16, 32, ImageOrder::MSB_FIRST), "big endian"),
        ] {
            let (conn, _server) = x_server(setup, Answer::Picture);
            let refused = X11Capture::on(conn, 0);
            assert!(matches!(refused, Err(X11CaptureError::Format(_))), "{what}");
        }
        let mut other_depth = setup(16, 16, 32, ImageOrder::LSB_FIRST);
        other_depth.pixmap_formats[0].depth = 16;
        let (conn, _server) = x_server(other_depth, Answer::Picture);
        assert!(matches!(
            X11Capture::on(conn, 0),
            Err(X11CaptureError::Format(_))
        ));
        let (conn, _server) = x_server(setup(16, 16, 32, ImageOrder::LSB_FIRST), Answer::Picture);
        assert!(
            matches!(X11Capture::on(conn, 1), Err(X11CaptureError::Format(_))),
            "a screen the server does not have"
        );
    }
}
