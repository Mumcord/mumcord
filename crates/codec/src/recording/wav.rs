use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use super::{RECORDING_FRAME, RECORDING_SAMPLE_RATE, create_private_file};

/// A WAV file is closed at 3.9 GB and continues in ` (part N)` because WAV cannot exceed
/// 4 GB (FR-26.18).
pub const WAV_SPLIT_BYTES: u64 = 3_900_000_000;
const HEADER_BYTES: u64 = 44;

/// Writes 48 kHz mono 16-bit WAV files from 10 ms frames, splitting at a size limit.
pub struct WavWriter {
    first_path: PathBuf,
    current: hound::WavWriter<BufWriter<File>>,
    part: u32,
    split_bytes: u64,
    part_bytes: u64,
    bytes: u64,
    samples: u64,
    paths: Vec<PathBuf>,
}

impl WavWriter {
    pub fn create(path: &Path) -> io::Result<Self> {
        Self::with_split(path, WAV_SPLIT_BYTES)
    }

    /// Like [`Self::create`] with a custom split size (tests use a small one).
    pub fn with_split(path: &Path, split_bytes: u64) -> io::Result<Self> {
        Ok(Self {
            first_path: path.to_path_buf(),
            current: open_part(path)?,
            part: 1,
            split_bytes,
            part_bytes: HEADER_BYTES,
            bytes: HEADER_BYTES,
            samples: 0,
            paths: vec![path.to_path_buf()],
        })
    }

    /// Appends one frame of samples, starting the next part first if it would not fit.
    pub fn write_frame(&mut self, frame: &[i16]) -> io::Result<()> {
        let frame_bytes = 2 * frame.len() as u64;
        if self.part_bytes + frame_bytes > self.split_bytes {
            self.next_part()?;
        }
        let mut samples = self.current.get_i16_writer(frame.len() as u32);
        for &sample in frame {
            samples.write_sample(sample);
        }
        samples.flush().map_err(hound_err)?;
        self.part_bytes += frame_bytes;
        self.bytes += frame_bytes;
        self.samples += frame.len() as u64;
        Ok(())
    }

    /// Appends `frames` 10 ms frames of silence (the start of a late joiner's per-person file,
    /// FR-26.14), splitting into parts as usual.
    pub fn write_silence(&mut self, frames: u64) -> io::Result<()> {
        let silence = [0i16; RECORDING_FRAME];
        for _ in 0..frames {
            self.write_frame(&silence)?;
        }
        Ok(())
    }

    /// Writes buffered samples and the current lengths into the header, so the file is
    /// complete up to here even if Mumcord is killed afterwards.
    pub fn flush(&mut self) -> io::Result<()> {
        self.current.flush().map_err(hound_err)
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn samples(&self) -> u64 {
        self.samples
    }

    /// Every file written so far, the first one first.
    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    pub fn finish(self) -> io::Result<()> {
        self.current.finalize().map_err(hound_err)
    }

    fn next_part(&mut self) -> io::Result<()> {
        self.part += 1;
        let path = part_path(&self.first_path, self.part);
        let next = open_part(&path)?;
        let previous = std::mem::replace(&mut self.current, next);
        previous.finalize().map_err(hound_err)?;
        self.paths.push(path);
        self.part_bytes = HEADER_BYTES;
        self.bytes += HEADER_BYTES;
        Ok(())
    }
}

/// `name.wav` → `name (part N).wav`.
fn part_path(first: &Path, part: u32) -> PathBuf {
    let stem = first
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    first.with_file_name(format!("{stem} (part {part}).wav"))
}

fn open_part(path: &Path) -> io::Result<hound::WavWriter<BufWriter<File>>> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RECORDING_SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let file = create_private_file(path)?;
    hound::WavWriter::new(BufWriter::new(file), spec).map_err(hound_err)
}

fn hound_err(e: hound::Error) -> io::Error {
    match e {
        hound::Error::IoError(e) => e,
        other => io::Error::other(other),
    }
}

/// Sets the RIFF and `data` lengths of a WAV file to its real size, e.g. after a crash cut
/// off the last header update (FR-26.29). Only whole samples are counted.
pub fn repair_wav(path: &Path) -> io::Result<()> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    let len = file.metadata()?.len();
    let mut riff = [0u8; 12];
    file.read_exact(&mut riff)?;
    if &riff[0..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not a WAV file"));
    }
    let mut pos = 12u64;
    loop {
        let mut chunk = [0u8; 8];
        file.seek(SeekFrom::Start(pos))?;
        file.read_exact(&mut chunk)?;
        let size = u64::from(u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
        if &chunk[0..4] == b"data" {
            let data = (len - pos - 8) & !1;
            let data = u32::try_from(data).unwrap_or(u32::MAX - 1);
            file.seek(SeekFrom::Start(pos + 4))?;
            file.write_all(&data.to_le_bytes())?;
            let riff_len = u32::try_from(pos + u64::from(data)).unwrap_or(u32::MAX);
            file.seek(SeekFrom::Start(4))?;
            file.write_all(&riff_len.to_le_bytes())?;
            return file.sync_all();
        }
        pos += 8 + size + (size & 1);
        if pos + 8 > len {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "WAV file has no data",
            ));
        }
    }
}
