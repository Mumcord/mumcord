use std::fs::File;
use std::path::Path;

use super::*;

fn tone_frame(index: usize) -> Vec<i16> {
    (0..RECORDING_FRAME)
        .map(|i| {
            let t = (index * RECORDING_FRAME + i) as f32 / RECORDING_SAMPLE_RATE as f32;
            ((t * 440.0 * std::f32::consts::TAU).sin() * 8000.0) as i16
        })
        .collect()
}

fn meta() -> RecordingMetadata {
    RecordingMetadata {
        title: "Lobby – 2026-12-03 14:05".into(),
        date: "2026-12-03 14:05".into(),
        encoder: "Mumcord test".into(),
    }
}

/// Decodes an Ogg Opus file and returns the number of samples a player outputs: decoded
/// samples minus pre-skip, capped by the last granule position.
fn decoded_samples(path: &Path) -> u64 {
    let mut reader = ogg::PacketReader::new(File::open(path).expect("open"));
    let head = reader.read_packet_expected().expect("head");
    assert_eq!(&head.data[..8], b"OpusHead");
    let pre_skip = u64::from(u16::from_le_bytes([head.data[10], head.data[11]]));
    let tags = reader.read_packet_expected().expect("tags");
    assert_eq!(&tags.data[..8], b"OpusTags");
    let mut decoder = opus::Decoder::new(48_000, opus::Channels::Mono).expect("decoder");
    let mut out = vec![0i16; 5760];
    let mut decoded = 0u64;
    let mut last_granule = 0u64;
    while let Ok(Some(packet)) = reader.read_packet() {
        decoded += decoder
            .decode(&packet.data, &mut out, false)
            .expect("decode") as u64;
        last_granule = packet.absgp_page();
    }
    decoded.min(last_granule).saturating_sub(pre_skip)
}

#[test]
fn opus_file_decodes_to_the_written_length() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("a.opus");
    let mut writer = OggOpusWriter::create(&path, &meta()).expect("create");
    // 3.05 s: an odd number of 10 ms frames exercises the padded last packet.
    for i in 0..305 {
        writer.write_frame(&tone_frame(i)).expect("write");
    }
    writer.finish().expect("finish");
    let samples = decoded_samples(&path);
    assert!(samples.abs_diff(305 * 480) <= 480, "decoded {samples}");
}

#[test]
fn opus_file_without_finish_plays_up_to_the_last_flushed_second() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("crash.opus");
    let mut writer = OggOpusWriter::create(&path, &meta()).expect("create");
    for i in 0..350 {
        writer.write_frame(&tone_frame(i)).expect("write");
    }
    // Simulates a crash: the writer is never finished.
    std::mem::forget(writer);
    let samples = decoded_samples(&path);
    assert!(samples >= 2 * 48_000, "decoded only {samples}");
    assert!(samples <= 350 * 480);
}

#[test]
fn opus_tags_carry_only_the_minimal_metadata() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("tags.opus");
    let writer = OggOpusWriter::create(&path, &meta()).expect("create");
    writer.finish().expect("finish");
    let mut reader = ogg::PacketReader::new(File::open(&path).expect("open"));
    reader.read_packet_expected().expect("head");
    let tags = reader.read_packet_expected().expect("tags").data;
    let text = String::from_utf8_lossy(&tags);
    assert!(text.contains("TITLE=Lobby"));
    assert!(text.contains("DATE=2026-12-03 14:05"));
    assert!(text.contains("ENCODER=Mumcord test"));
}

#[test]
fn wav_cut_off_without_closing_is_repaired_to_the_written_samples() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("cut.wav");
    let mut writer = WavWriter::create(&path).expect("create");
    let mut written = Vec::new();
    for i in 0..350 {
        let frame = tone_frame(i);
        writer.write_frame(&frame).expect("write");
        written.extend_from_slice(&frame);
    }
    writer.finish().expect("finish");
    // A crash leaves the lengths of the last once-per-second header update (here: 3 s)
    // in front of 3.5 s of samples.
    stale_header(&path, 300 * 480 * 2);
    repair_wav(&path).expect("repair");
    let reader = hound::WavReader::open(&path).expect("read");
    assert_eq!(reader.spec().sample_rate, 48_000);
    assert_eq!(reader.spec().channels, 1);
    let samples: Vec<i16> = reader.into_samples().map(|s| s.expect("sample")).collect();
    assert_eq!(samples.len(), written.len());
    assert_eq!(samples, written);
}

#[test]
fn wav_splits_into_parts_at_the_size_limit() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("long.wav");
    // Room for exactly 10 frames per part.
    let mut writer = WavWriter::with_split(&path, 44 + 10 * 960).expect("create");
    let mut written = Vec::new();
    for i in 0..25 {
        let frame = tone_frame(i);
        writer.write_frame(&frame).expect("write");
        written.extend_from_slice(&frame);
    }
    let paths = writer.paths().to_vec();
    writer.finish().expect("finish");
    assert_eq!(
        paths,
        vec![
            path.clone(),
            dir.path().join("long (part 2).wav"),
            dir.path().join("long (part 3).wav"),
        ]
    );
    let joined: Vec<i16> = paths
        .iter()
        .flat_map(|p| {
            hound::WavReader::open(p)
                .expect("read")
                .into_samples::<i16>()
                .map(|s| s.expect("sample"))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(joined, written);
}

#[test]
fn repair_rejects_files_that_are_not_wav() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("x.wav");
    std::fs::write(&path, b"not a wav file at all").expect("write");
    assert!(repair_wav(&path).is_err());
}

#[test]
fn recording_files_never_overwrite_and_are_private() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("p.wav");
    WavWriter::create(&path)
        .expect("create")
        .finish()
        .expect("finish");
    assert!(WavWriter::create(&path).is_err());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).expect("meta").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

fn stale_header(path: &Path, data_bytes: u32) {
    use std::io::{Seek, SeekFrom, Write};
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .expect("open");
    file.seek(SeekFrom::Start(4)).expect("seek");
    file.write_all(&(36 + data_bytes).to_le_bytes())
        .expect("riff");
    file.seek(SeekFrom::Start(40)).expect("seek");
    file.write_all(&data_bytes.to_le_bytes()).expect("data");
}
