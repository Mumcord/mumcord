//! File writers for local call recordings (spec 26): Ogg Opus and WAV, both 48 kHz mono.
//!
//! The writers run on the recording writer thread, never on an audio thread. Both stay
//! playable after a crash: Opus pages and WAV header lengths are written at least once per
//! second, and [`repair_wav`] fixes the header lengths of a WAV file that was never closed.

mod ogg_opus;
mod tap;
mod wav;

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

pub use ogg_opus::OggOpusWriter;
pub use tap::{RecordFrame, RecordTap, TAP_MAX_PEOPLE, TAP_SECONDS, TapShared};
pub use wav::{WAV_SPLIT_BYTES, WavWriter, repair_wav};

/// Sample rate of every recording file.
pub const RECORDING_SAMPLE_RATE: u32 = 48_000;
/// Samples in one 10 ms frame at [`RECORDING_SAMPLE_RATE`].
pub const RECORDING_FRAME: usize = 480;

/// The minimal metadata a recording file carries (FR-26.20).
#[derive(Debug, Clone, Default)]
pub struct RecordingMetadata {
    /// `<channel> – <date time>`.
    pub title: String,
    /// Local date and time of the start, e.g. `2026-12-03 14:05`.
    pub date: String,
    /// `Mumcord <version>`.
    pub encoder: String,
    /// The person whose voice a per-person file holds; `None` for the mixed file.
    pub person: Option<String>,
}

/// Creates a new recording file that only the user can read (FR-26.30). Fails if it exists,
/// so a recording never overwrites another file.
pub fn create_private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

#[cfg(test)]
mod tests;
