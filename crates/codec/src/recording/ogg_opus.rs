use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use ogg::writing::{PacketWriteEndInfo, PacketWriter};
use opus::{Application, Bitrate, Channels, Encoder, Signal};

use super::{RECORDING_FRAME, RECORDING_SAMPLE_RATE, RecordingMetadata, create_private_file};

/// 20 ms packets: half the per-packet overhead of 10 ms at the same quality.
const PACKET_SAMPLES: usize = RECORDING_FRAME * 2;
/// 64 kbit/s VBR voice (FR-26.17).
const BITRATE: i32 = 64_000;
/// Packets per Ogg page; one page per second keeps the file playable up to the last second.
const PACKETS_PER_PAGE: u32 = 50;
const MAX_PACKET: usize = 4000;
const SERIAL: u32 = 0x4d43_5243;

/// Writes an Ogg Opus file (RFC 7845) from 10 ms mono frames.
pub struct OggOpusWriter {
    writer: PacketWriter<BufWriter<File>>,
    encoder: Encoder,
    pre_skip: u64,
    pending: Vec<i16>,
    packet: Vec<u8>,
    /// Samples handed to [`Self::write_frame`], i.e. the real length of the recording.
    samples: u64,
    /// Samples already encoded, including the padding of the last packet.
    encoded: u64,
    packets_in_page: u32,
    bytes: u64,
}

impl OggOpusWriter {
    pub fn create(path: &Path, meta: &RecordingMetadata) -> io::Result<Self> {
        let file = create_private_file(path)?;
        let mut encoder = Encoder::new(RECORDING_SAMPLE_RATE, Channels::Mono, Application::Voip)
            .map_err(io::Error::other)?;
        encoder
            .set_bitrate(Bitrate::Bits(BITRATE))
            .and_then(|()| encoder.set_vbr(true))
            .and_then(|()| encoder.set_signal(Signal::Voice))
            .map_err(io::Error::other)?;
        let pre_skip = u64::try_from(encoder.get_lookahead().map_err(io::Error::other)?)
            .map_err(io::Error::other)?;
        let mut writer = PacketWriter::new(BufWriter::new(file));
        let head = opus_head(pre_skip as u16);
        let tags = opus_tags(meta);
        let bytes = (head.len() + tags.len()) as u64;
        writer.write_packet(
            head.into_boxed_slice(),
            SERIAL,
            PacketWriteEndInfo::EndPage,
            0,
        )?;
        writer.write_packet(
            tags.into_boxed_slice(),
            SERIAL,
            PacketWriteEndInfo::EndPage,
            0,
        )?;
        writer.inner_mut().flush()?;
        Ok(Self {
            writer,
            encoder,
            pre_skip,
            pending: Vec::with_capacity(PACKET_SAMPLES),
            packet: vec![0; MAX_PACKET],
            samples: 0,
            encoded: 0,
            packets_in_page: 0,
            bytes,
        })
    }

    /// Appends one 10 ms frame (480 samples).
    pub fn write_frame(&mut self, frame: &[i16]) -> io::Result<()> {
        self.samples += frame.len() as u64;
        self.pending.extend_from_slice(frame);
        while self.pending.len() >= PACKET_SAMPLES {
            self.encode_packet(PacketWriteEndInfo::NormalPacket)?;
        }
        Ok(())
    }

    /// Appends `frames` 10 ms frames of silence, e.g. the start of a per-person file for
    /// someone who joined late (FR-26.14). Encodes one silent packet and repeats it, and syncs
    /// once at the end instead of once per page, so even hours of padding take little time.
    pub fn write_silence(&mut self, frames: u64) -> io::Result<()> {
        let silence = [0i16; RECORDING_FRAME];
        let mut left = frames;
        // Complete a half-filled packet first, so the repeated packets line up.
        while left > 0 && !self.pending.is_empty() {
            self.write_frame(&silence)?;
            left -= 1;
        }
        let packets = left / 2;
        if packets > 0 {
            let len = self
                .encoder
                .encode(&[0i16; PACKET_SAMPLES], &mut self.packet)
                .map_err(io::Error::other)?;
            for _ in 0..packets {
                self.samples += PACKET_SAMPLES as u64;
                self.emit(len, PacketWriteEndInfo::NormalPacket, false)?;
            }
            let inner = self.writer.inner_mut();
            inner.flush()?;
            inner.get_ref().sync_data()?;
        }
        if left % 2 == 1 {
            self.write_frame(&silence)?;
        }
        Ok(())
    }

    /// Bytes written so far (approximate: Ogg page headers are not counted).
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Recorded length in samples.
    pub fn samples(&self) -> u64 {
        self.samples
    }

    /// Ends the stream: pads the last packet with silence and marks the real length in the
    /// final granule position, so players stop exactly at the end.
    pub fn finish(mut self) -> io::Result<()> {
        // With nothing pending this is a silent packet; the end granule still marks the real
        // length, so players drop it.
        self.pending.resize(PACKET_SAMPLES, 0);
        self.encode_packet(PacketWriteEndInfo::EndStream)?;
        let mut inner = self.writer.into_inner();
        inner.flush()?;
        inner.get_ref().sync_data()
    }

    fn encode_packet(&mut self, end: PacketWriteEndInfo) -> io::Result<()> {
        let len = self
            .encoder
            .encode(&self.pending[..PACKET_SAMPLES], &mut self.packet)
            .map_err(io::Error::other)?;
        self.pending.drain(..PACKET_SAMPLES);
        self.emit(len, end, true)
    }

    /// Writes the packet in `self.packet[..len]`; a page ends every second. `sync` makes each
    /// finished page durable right away (crash safety, FR-26.29).
    fn emit(&mut self, len: usize, end: PacketWriteEndInfo, sync: bool) -> io::Result<()> {
        self.encoded += PACKET_SAMPLES as u64;
        self.packets_in_page += 1;
        let end = if end == PacketWriteEndInfo::NormalPacket
            && self.packets_in_page >= PACKETS_PER_PAGE
        {
            PacketWriteEndInfo::EndPage
        } else {
            end
        };
        let granule = if end == PacketWriteEndInfo::EndStream {
            self.pre_skip + self.samples
        } else {
            self.pre_skip + self.encoded
        };
        self.bytes += len as u64;
        self.writer
            .write_packet(self.packet[..len].into(), SERIAL, end, granule)?;
        if end != PacketWriteEndInfo::NormalPacket {
            self.packets_in_page = 0;
            if !sync {
                return Ok(());
            }
            let inner = self.writer.inner_mut();
            inner.flush()?;
            inner.get_ref().sync_data()?;
        }
        Ok(())
    }
}

fn opus_head(pre_skip: u16) -> Vec<u8> {
    let mut head = Vec::with_capacity(19);
    head.extend_from_slice(b"OpusHead");
    head.push(1); // version
    head.push(1); // channels
    head.extend_from_slice(&pre_skip.to_le_bytes());
    head.extend_from_slice(&RECORDING_SAMPLE_RATE.to_le_bytes());
    head.extend_from_slice(&0i16.to_le_bytes()); // output gain
    head.push(0); // channel mapping family
    head
}

fn opus_tags(meta: &RecordingMetadata) -> Vec<u8> {
    let mut comments = vec![
        format!("TITLE={}", meta.title),
        format!("DATE={}", meta.date),
        format!("ENCODER={}", meta.encoder),
    ];
    if let Some(person) = &meta.person {
        comments.push(format!("ARTIST={person}"));
    }
    let mut tags = Vec::new();
    tags.extend_from_slice(b"OpusTags");
    push_str(&mut tags, &meta.encoder);
    tags.extend_from_slice(&(comments.len() as u32).to_le_bytes());
    for comment in &comments {
        push_str(&mut tags, comment);
    }
    tags
}

fn push_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}
