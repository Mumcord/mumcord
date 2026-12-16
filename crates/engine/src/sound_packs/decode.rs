//! Decoding of sound pack and own sound files (#1113, FR-1.27b): Ogg/Opus, WAV, MP3 and FLAC
//! to 48 kHz mono, with the length and size limits and the loudness cap. The files come from
//! strangers, so every decoder stops as soon as a sound passes the limits. Runs on the
//! engine's command threads, never on the audio thread.

use std::io::Cursor;

use serde::Serialize;
use specta::Type;

use crate::plugin_sounds::{SAMPLE_RATE, decode_wav, downmix, resample};

/// Largest audio file of a pack or an own sound.
pub const MAX_SOUND_BYTES: u64 = 1024 * 1024;

/// Longest sound in 48 kHz samples: 3.0 s.
pub const MAX_SOUND_SAMPLES: usize = SAMPLE_RATE as usize * 3;

/// Decoding stops past this length (10 s), so a tiny file cannot expand into a long one; the
/// reported length of such a sound is this.
const DECODE_LIMIT_MS: u32 = 10_000;

/// Loudest peak a sound may have: −18 dBFS, the peak of the built-in themes.
pub const PEAK_CAP: f32 = 0.125_892_54;

/// Loudest 100 ms RMS a sound may have: −22 dBFS, just above the loudest built-in sound.
pub const RMS_CAP: f32 = 0.079_432_82;

/// A lowering beyond this (in dB) shows as "Made quieter".
pub const QUIETER_NOTE_DB: f32 = 1.0;

/// The audio file types a pack or an own sound may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AudioKind {
    OggOpus,
    Wav,
    Mp3,
    Flac,
}

impl AudioKind {
    /// The type of a file by its extension (`.ogg`, `.opus`, `.wav`, `.mp3`, `.flac`).
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "ogg" | "opus" => Some(Self::OggOpus),
            "wav" => Some(Self::Wav),
            "mp3" => Some(Self::Mp3),
            "flac" => Some(Self::Flac),
            _ => None,
        }
    }
}

/// Why a single sound is not used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum SoundProblem {
    /// Longer than 3 seconds; `ms` is its length, at most 10 000 (decoding stops there).
    TooLong { ms: u32 },
    /// The file is larger than 1 MiB.
    TooLarge { bytes: u32 },
    /// The file type is not one of the supported ones.
    Unsupported,
    /// The file cannot be decoded as its type.
    Unreadable,
}

/// A decoded sound: 48 kHz mono samples within the loudness cap.
#[derive(Debug, Clone, PartialEq)]
pub struct Decoded {
    pub samples: Vec<f32>,
    /// How much the loudness cap lowered it, in dB (0 if not at all).
    pub lowered_db: f32,
}

impl Decoded {
    /// Length in milliseconds.
    pub fn ms(&self) -> u32 {
        samples_ms(self.samples.len())
    }

    /// Whether the cap lowered it enough to mention.
    pub fn made_quieter(&self) -> bool {
        self.lowered_db > QUIETER_NOTE_DB
    }
}

/// A byte count for the UI (TypeScript numbers); sizes here are far below 4 GiB.
pub fn size_u32(bytes: u64) -> u32 {
    u32::try_from(bytes).unwrap_or(u32::MAX)
}

fn samples_ms(samples: usize) -> u32 {
    u32::try_from(samples as u64 * 1000 / u64::from(SAMPLE_RATE)).unwrap_or(u32::MAX)
}

/// Decodes `data` of type `kind` to 48 kHz mono without the loudness cap, refusing files over
/// 1 MiB and sounds over 3 s.
pub fn decode_raw(data: &[u8], kind: AudioKind) -> Result<Vec<f32>, SoundProblem> {
    let bytes = data.len() as u64;
    if bytes > MAX_SOUND_BYTES {
        return Err(SoundProblem::TooLarge {
            bytes: size_u32(bytes),
        });
    }
    let (mono, rate) = match kind {
        AudioKind::Wav => decode_wav(data).ok_or(SoundProblem::Unreadable)?,
        AudioKind::OggOpus => decode_ogg_opus(data)?,
        AudioKind::Mp3 => decode_symphonia(data, "mp3")?,
        AudioKind::Flac => decode_symphonia(data, "flac")?,
    };
    if rate == 0 {
        return Err(SoundProblem::Unreadable);
    }
    let ms = u32::try_from(mono.len() as u64 * 1000 / u64::from(rate)).unwrap_or(u32::MAX);
    let samples = resample(&mono, rate);
    if samples.len() > MAX_SOUND_SAMPLES {
        return Err(SoundProblem::TooLong {
            ms: ms.min(DECODE_LIMIT_MS),
        });
    }
    Ok(samples)
}

/// [`decode_raw`] with the loudness cap applied.
pub fn decode(data: &[u8], kind: AudioKind) -> Result<Decoded, SoundProblem> {
    let mut samples = decode_raw(data, kind)?;
    let lowered_db = cap_loudness(&mut samples);
    Ok(Decoded {
        samples,
        lowered_db,
    })
}

/// Whether `frames` at `rate` already pass the decode limit.
fn past_limit(frames: usize, rate: u32) -> bool {
    frames as u64 * 1000 > u64::from(DECODE_LIMIT_MS) * u64::from(rate)
}

/// The loudest 100 ms RMS of `samples` (the whole sound if it is shorter).
pub fn loudest_rms(samples: &[f32]) -> f32 {
    let window = SAMPLE_RATE as usize / 10;
    let mean_square = |part: &[f32]| {
        #[allow(clippy::cast_precision_loss)]
        let len = part.len().max(1) as f32;
        part.iter().map(|s| s * s).sum::<f32>() / len
    };
    if samples.len() <= window {
        return mean_square(samples).sqrt();
    }
    (0..=samples.len() - window)
        .step_by(window / 4)
        .map(|start| mean_square(&samples[start..start + window]))
        .fold(0.0_f32, f32::max)
        .sqrt()
}

/// Peak of `samples`.
pub fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0_f32, |p, s| p.max(s.abs()))
}

/// Turns `samples` down so neither the peak nor the loudest 100 ms pass the built-in themes'
/// loudness. Returns how much it lowered them in dB.
pub fn cap_loudness(samples: &mut [f32]) -> f32 {
    let peak = peak(samples);
    let rms = loudest_rms(samples);
    let mut gain = 1.0_f32;
    if peak > 0.0 {
        gain = gain.min(PEAK_CAP / peak);
    }
    if rms > 0.0 {
        gain = gain.min(RMS_CAP / rms);
    }
    // Within a thousandth counts as at the cap: the bundled packs sit exactly on it.
    if gain >= 0.999 {
        return 0.0;
    }
    for s in samples.iter_mut() {
        *s *= gain;
    }
    -20.0 * gain.log10()
}

/// Applies a volume trim in dB, then the loudness cap again.
pub fn trimmed(samples: &[f32], trim_db: i8) -> Vec<f32> {
    let gain = 10f32.powf(f32::from(trim_db) / 20.0);
    let mut out: Vec<f32> = samples.iter().map(|s| s * gain).collect();
    cap_loudness(&mut out);
    out
}

/// At most `bars` peak values (0–100) across the sound, for the waveform of the replace
/// dialog. The bars are scaled to the loudest one.
pub fn waveform(samples: &[f32], bars: usize) -> Vec<u8> {
    if samples.is_empty() || bars == 0 {
        return Vec::new();
    }
    let chunk = samples.len().div_ceil(bars);
    let peaks: Vec<f32> = samples.chunks(chunk).map(peak).collect();
    let top = peaks.iter().copied().fold(0.0_f32, f32::max);
    peaks
        .into_iter()
        .map(|p| {
            if top <= 0.0 {
                0
            } else {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let bar = (p / top * 100.0).round() as u8;
                bar
            }
        })
        .collect()
}

/// Ogg/Opus: `OpusHead`, `OpusTags`, then audio packets, decoded at 48 kHz. Only the channel
/// mapping family 0 (mono or stereo) is accepted.
fn decode_ogg_opus(data: &[u8]) -> Result<(Vec<f32>, u32), SoundProblem> {
    let mut reader = ogg::PacketReader::new(Cursor::new(data));
    let next = |reader: &mut ogg::PacketReader<Cursor<&[u8]>>| {
        reader.read_packet().map_err(|_| SoundProblem::Unreadable)
    };
    let head = next(&mut reader)?.ok_or(SoundProblem::Unreadable)?;
    let head = &head.data;
    if head.len() < 19 || &head[..8] != b"OpusHead" || head[18] != 0 {
        return Err(SoundProblem::Unreadable);
    }
    let channels = match head[9] {
        1 => opus::Channels::Mono,
        2 => opus::Channels::Stereo,
        _ => return Err(SoundProblem::Unreadable),
    };
    let count = usize::from(head[9]);
    let pre_skip = usize::from(u16::from_le_bytes([head[10], head[11]]));
    let mut decoder =
        opus::Decoder::new(SAMPLE_RATE, channels).map_err(|_| SoundProblem::Unreadable)?;
    let mut mono = Vec::new();
    // 120 ms per channel, the longest Opus packet.
    let mut buffer = vec![0.0_f32; 5760 * count];
    let mut tags_seen = false;
    while let Some(packet) = next(&mut reader)? {
        if !tags_seen {
            tags_seen = true;
            if packet.data.starts_with(b"OpusTags") {
                continue;
            }
        }
        let frames = decoder
            .decode_float(&packet.data, &mut buffer, false)
            .map_err(|_| SoundProblem::Unreadable)?;
        mono.extend(downmix(&buffer[..frames * count], count));
        if past_limit(mono.len(), SAMPLE_RATE) {
            break;
        }
    }
    if mono.is_empty() {
        return Err(SoundProblem::Unreadable);
    }
    mono.drain(..pre_skip.min(mono.len()));
    Ok((mono, SAMPLE_RATE))
}

/// MP3 and FLAC through Symphonia (pure Rust).
fn decode_symphonia(data: &[u8], extension: &str) -> Result<(Vec<f32>, u32), SoundProblem> {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;

    let source = MediaSourceStream::new(Box::new(Cursor::new(data.to_vec())), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(extension);
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            source,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|_| SoundProblem::Unreadable)?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or(SoundProblem::Unreadable)?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or(SoundProblem::Unreadable)?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|_| SoundProblem::Unreadable)?;
    let mut mono = Vec::new();
    let mut rate = 0;
    let mut interleaved = Vec::new();
    while let Some(packet) = format.next_packet().map_err(|_| SoundProblem::Unreadable)? {
        if packet.track_id != track_id {
            continue;
        }
        let buffer = match decoder.decode(&packet) {
            Ok(buffer) => buffer,
            // A damaged frame in the middle is skipped, like players do.
            Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
            Err(_) => return Err(SoundProblem::Unreadable),
        };
        let spec = buffer.spec();
        let channels = spec.channels().count();
        if channels == 0 || (rate != 0 && rate != spec.rate()) {
            return Err(SoundProblem::Unreadable);
        }
        rate = spec.rate();
        interleaved.resize(buffer.samples_interleaved(), 0.0_f32);
        buffer.copy_to_slice_interleaved(&mut interleaved);
        mono.extend(downmix(&interleaved, channels));
        if past_limit(mono.len(), rate) {
            break;
        }
    }
    if mono.is_empty() {
        return Err(SoundProblem::Unreadable);
    }
    Ok((mono, rate))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use super::*;

    /// A 16-bit mono WAV of a sine at `amplitude` lasting `ms` at `rate`.
    pub(crate) fn wav(ms: u32, rate: u32, amplitude: f32) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::new(&mut out, spec).unwrap();
        let frames = rate * ms / 1000;
        for i in 0..frames {
            #[allow(clippy::cast_precision_loss)]
            let t = i as f32 / rate as f32;
            let s = (t * 440.0 * std::f32::consts::TAU).sin() * amplitude;
            #[allow(clippy::cast_possible_truncation)]
            writer.write_sample((s * 32767.0) as i16).unwrap();
        }
        writer.finalize().unwrap();
        out.into_inner()
    }

    /// An Ogg/Opus file of a sine lasting `ms`, with `channels` channels.
    pub(crate) fn ogg_opus(ms: u32, channels: u8) -> Vec<u8> {
        let mut out = Vec::new();
        let mut writer = ogg::PacketWriter::new(&mut out);
        let mut head = b"OpusHead".to_vec();
        head.extend([1, channels]);
        head.extend(312u16.to_le_bytes());
        head.extend(48_000u32.to_le_bytes());
        head.extend([0, 0, 0]);
        writer
            .write_packet(head, 1, ogg::PacketWriteEndInfo::EndPage, 0)
            .unwrap();
        writer
            .write_packet(
                b"OpusTags\0\0\0\0\0\0\0\0".to_vec(),
                1,
                ogg::PacketWriteEndInfo::EndPage,
                0,
            )
            .unwrap();
        let ch = if channels == 2 {
            opus::Channels::Stereo
        } else {
            opus::Channels::Mono
        };
        let mut encoder = opus::Encoder::new(48_000, ch, opus::Application::Audio).unwrap();
        let frames = ms / 20;
        for f in 0..frames {
            let pcm: Vec<f32> = (0..960 * usize::from(channels))
                .map(|i| {
                    #[allow(clippy::cast_precision_loss)]
                    let t = (f as usize * 960 + i / usize::from(channels)) as f32 / 48_000.0;
                    (t * 440.0 * std::f32::consts::TAU).sin() * 0.5
                })
                .collect();
            let packet = encoder.encode_vec_float(&pcm, 4000).unwrap();
            let end = if f + 1 == frames {
                ogg::PacketWriteEndInfo::EndStream
            } else {
                ogg::PacketWriteEndInfo::NormalPacket
            };
            writer
                .write_packet(packet, 1, end, u64::from(f + 1) * 960)
                .unwrap();
        }
        drop(writer);
        out
    }

    fn db(gain: f32) -> f32 {
        20.0 * gain.log10()
    }

    #[test]
    fn extensions_map_to_the_supported_types() {
        assert_eq!(AudioKind::from_extension("OGG"), Some(AudioKind::OggOpus));
        assert_eq!(AudioKind::from_extension("opus"), Some(AudioKind::OggOpus));
        assert_eq!(AudioKind::from_extension("wav"), Some(AudioKind::Wav));
        assert_eq!(AudioKind::from_extension("Mp3"), Some(AudioKind::Mp3));
        assert_eq!(AudioKind::from_extension("flac"), Some(AudioKind::Flac));
        assert_eq!(AudioKind::from_extension("aiff"), None);
    }

    #[test]
    fn a_wav_decodes_to_48k_mono_and_is_capped() {
        let decoded = decode(&wav(500, 44_100, 0.9), AudioKind::Wav).unwrap();
        assert!((decoded.ms() as i64 - 500).abs() <= 2, "{}", decoded.ms());
        assert!(db(peak(&decoded.samples)) <= -17.9);
        assert!(db(loudest_rms(&decoded.samples)) <= -21.9);
        assert!(decoded.made_quieter());
    }

    #[test]
    fn a_sound_within_the_cap_stays_untouched() {
        let quiet = decode(&wav(300, 48_000, 0.05), AudioKind::Wav).unwrap();
        assert!(quiet.lowered_db.abs() < f32::EPSILON);
        assert!(!quiet.made_quieter());
    }

    #[test]
    fn longer_than_three_seconds_is_rejected_not_cut() {
        assert_eq!(
            decode(&wav(4200, 8000, 0.1), AudioKind::Wav),
            Err(SoundProblem::TooLong { ms: 4200 })
        );
        assert!(decode(&wav(2990, 8000, 0.1), AudioKind::Wav).is_ok());
    }

    #[test]
    fn bigger_than_one_mib_is_rejected() {
        let big = vec![0u8; MAX_SOUND_BYTES as usize + 1];
        assert_eq!(
            decode(&big, AudioKind::Wav),
            Err(SoundProblem::TooLarge {
                bytes: size_u32(MAX_SOUND_BYTES + 1)
            })
        );
    }

    #[test]
    fn garbage_is_unreadable_in_every_format() {
        for kind in [
            AudioKind::Wav,
            AudioKind::OggOpus,
            AudioKind::Mp3,
            AudioKind::Flac,
        ] {
            assert_eq!(
                decode(b"definitely not audio", kind),
                Err(SoundProblem::Unreadable),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn ogg_opus_decodes_mono_and_stereo() {
        for channels in [1, 2] {
            let decoded = decode(&ogg_opus(600, channels), AudioKind::OggOpus).unwrap();
            let ms = decoded.ms();
            assert!((560..=620).contains(&ms), "{channels}: {ms}");
            assert!(peak(&decoded.samples) > 0.01);
        }
    }

    #[test]
    fn mp3_and_flac_decode_through_symphonia() {
        for (kind, data) in [
            (AudioKind::Mp3, &include_bytes!("testdata/tone.mp3")[..]),
            (AudioKind::Flac, &include_bytes!("testdata/tone.flac")[..]),
        ] {
            let decoded = decode(data, kind).unwrap();
            let ms = decoded.ms();
            assert!((380..=460).contains(&ms), "{kind:?}: {ms}");
            assert!(peak(&decoded.samples) > 0.05, "{kind:?}");
        }
    }

    #[test]
    fn a_long_ogg_opus_stops_decoding_at_the_limit() {
        assert_eq!(
            decode(&ogg_opus(12_000, 1), AudioKind::OggOpus),
            Err(SoundProblem::TooLong { ms: 10_000 })
        );
    }

    #[test]
    fn ogg_without_opus_head_is_unreadable() {
        let mut out = Vec::new();
        let mut writer = ogg::PacketWriter::new(&mut out);
        writer
            .write_packet(
                b"\x01vorbis-header-ish".to_vec(),
                1,
                ogg::PacketWriteEndInfo::EndStream,
                0,
            )
            .unwrap();
        drop(writer);
        assert_eq!(
            decode(&out, AudioKind::OggOpus),
            Err(SoundProblem::Unreadable)
        );
    }

    #[test]
    fn trim_lowers_and_never_passes_the_cap() {
        let base = decode(&wav(300, 48_000, 0.05), AudioKind::Wav)
            .unwrap()
            .samples;
        let lower = trimmed(&base, -6);
        assert!((db(peak(&lower)) - (db(peak(&base)) - 6.0)).abs() < 0.1);
        let louder = trimmed(&base, 6);
        assert!(db(peak(&louder)) <= -17.9);
        assert!(db(loudest_rms(&louder)) <= -21.9);
    }

    #[test]
    fn waveform_has_the_bars_scaled_to_the_loudest() {
        let samples: Vec<f32> = (0..1000)
            .map(|i| if i < 500 { 0.1 } else { 0.05 })
            .collect();
        let bars = waveform(&samples, 10);
        assert_eq!(bars.len(), 10);
        assert_eq!(bars[0], 100);
        assert_eq!(bars[9], 50);
        assert!(waveform(&[], 10).is_empty());
        assert_eq!(waveform(&[0.0; 10], 2), vec![0, 0]);
    }
}
