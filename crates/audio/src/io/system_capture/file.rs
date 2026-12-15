//! The test hook: a WAV file stands in for the sound of the output device
//! (`MUMCORD_ECHO_REFERENCE=file:<wav>`, feature `test-backend`).
//!
//! The file must be 48 kHz; several channels are mixed down. It plays in real time and as
//! silence after its end. While the microphone itself is a file
//! (`MUMCORD_AUDIO_BACKEND=file:…`), the reference plays in step with it instead of from its own
//! start, so a test can put the "leak" into the microphone file at a known delay behind the
//! reference, whenever the voice pipeline happens to start.
//!
//! A test breaks the capture by creating `<wav>.fail` next to the file: a running capture then
//! reports a stream error and a new one does not open until the marker is gone.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mumcord_codec::dsp::EchoRefProducer;
use mumcord_codec::{FRAME_SAMPLES, SAMPLE_RATE};

use super::{CaptureError, ECHO_REFERENCE_ENV, Framer, Running};
use crate::io::test_backend;

/// How often the thread looks whether a frame is due.
const POLL: Duration = Duration::from_millis(2);
/// Frames between two looks for the failure marker.
const MARKER_EVERY_FRAMES: u64 = 10;
/// More than this behind its clock, the file skips ahead instead of playing a burst.
const MAX_LAG_FRAMES: u64 = 10;

/// The file named by [`ECHO_REFERENCE_ENV`], if the hook is in use.
pub(super) fn configured() -> Option<PathBuf> {
    parse(&std::env::var(ECHO_REFERENCE_ENV).unwrap_or_default())
}

fn parse(value: &str) -> Option<PathBuf> {
    value
        .strip_prefix("file:")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

fn marker(path: &Path) -> PathBuf {
    let mut marker = path.as_os_str().to_owned();
    marker.push(".fail");
    PathBuf::from(marker)
}

struct FileCapture {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Option<EchoRefProducer>>,
}

impl Running for FileCapture {
    fn close(self: Box<Self>) -> Option<EchoRefProducer> {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.join().ok().flatten()
    }
}

/// Where the file stands: the microphone file's position, `None` to play on its own clock.
type Position = fn() -> Option<Duration>;

pub(super) fn open(
    framer: Box<Framer>,
    path: &Path,
) -> Result<Box<dyn Running>, (Box<Framer>, CaptureError)> {
    open_following(framer, path, test_backend::input_file_position)
}

pub(super) fn open_following(
    framer: Box<Framer>,
    path: &Path,
    position: Position,
) -> Result<Box<dyn Running>, (Box<Framer>, CaptureError)> {
    let marker = marker(path);
    if marker.exists() {
        return Err((framer, CaptureError::OpenFailed));
    }
    let reader = match hound::WavReader::open(path) {
        Ok(reader) if reader.spec().sample_rate == SAMPLE_RATE => reader,
        _ => return Err((framer, CaptureError::OpenFailed)),
    };
    let stop = Arc::new(AtomicBool::new(false));
    // The framer follows the thread through a channel, so a failed spawn does not lose it.
    let (hand_over, handed) = mpsc::sync_channel::<Box<Framer>>(1);
    let spawned = std::thread::Builder::new()
        .name("mumcord-echo-ref-file".into())
        .spawn({
            let stop = stop.clone();
            move || {
                let framer = handed.recv().ok()?;
                Some(play(framer, reader, &marker, &stop, position))
            }
        });
    let Ok(thread) = spawned else {
        return Err((framer, CaptureError::OpenFailed));
    };
    match hand_over.send(framer) {
        Ok(()) => Ok(Box::new(FileCapture { stop, thread })),
        Err(mpsc::SendError(framer)) => Err((framer, CaptureError::OpenFailed)),
    }
}

/// Mono samples of the file, silence after its end.
struct Samples {
    reader: hound::WavReader<std::io::BufReader<std::fs::File>>,
    channels: usize,
    scale: Option<f32>,
}

impl Samples {
    fn new(reader: hound::WavReader<std::io::BufReader<std::fs::File>>) -> Self {
        let spec = reader.spec();
        Self {
            channels: usize::from(spec.channels.max(1)),
            scale: (spec.sample_format == hound::SampleFormat::Int)
                .then(|| 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32),
            reader,
        }
    }

    fn next(&mut self) -> f32 {
        let mut sum = 0.0;
        for _ in 0..self.channels {
            sum += match self.scale {
                Some(scale) => self
                    .reader
                    .samples::<i32>()
                    .next()
                    .and_then(Result::ok)
                    .map_or(0.0, |s| s as f32 * scale),
                None => self
                    .reader
                    .samples::<f32>()
                    .next()
                    .and_then(Result::ok)
                    .unwrap_or(0.0),
            };
        }
        sum / self.channels as f32
    }
}

fn play(
    mut framer: Box<Framer>,
    reader: hound::WavReader<std::io::BufReader<std::fs::File>>,
    marker: &Path,
    stop: &AtomicBool,
    position: Position,
) -> EchoRefProducer {
    let mut samples = Samples::new(reader);
    let start = Instant::now();
    // Frames of the file that are through, played or skipped.
    let mut done = 0u64;
    while !stop.load(Ordering::Relaxed) {
        // The microphone file's position while there is one, else this capture's own clock.
        let position = position().unwrap_or_else(|| start.elapsed());
        let due = (position.as_secs_f64() * 100.0) as u64;
        if due > done + MAX_LAG_FRAMES {
            for _ in 0..(due - done - 1) * FRAME_SAMPLES as u64 {
                samples.next();
            }
            done = due - 1;
            framer.reset();
        }
        while done < due {
            for _ in 0..FRAME_SAMPLES {
                framer.push(samples.next());
            }
            done += 1;
            if done.is_multiple_of(MARKER_EVERY_FRAMES) && marker.exists() {
                framer.shared.fail(CaptureError::StreamError);
                return framer.into_producer();
            }
        }
        std::thread::sleep(POLL);
    }
    framer.into_producer()
}

#[cfg(test)]
mod tests {
    use mumcord_codec::dsp::{DspChain, DspControls, echo_reference};

    use super::super::Shared;
    use super::*;

    fn wav(dir: &Path, seconds: u32) -> PathBuf {
        let path = dir.join("reference.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).expect("create wav");
        for n in 0..SAMPLE_RATE * seconds {
            let sample = ((n as f32 * 0.05).sin() * 8000.0) as i16;
            writer.write_sample(sample).expect("left");
            writer.write_sample(sample).expect("right");
        }
        writer.finalize().expect("finalize");
        path
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("mumcord-echo-ref-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn own_clock() -> Option<Duration> {
        None
    }

    #[test]
    fn the_hook_value_names_a_file() {
        assert_eq!(parse("file:/tmp/a.wav"), Some(PathBuf::from("/tmp/a.wav")));
        assert_eq!(parse(""), None);
        assert_eq!(parse("file:"), None);
        assert_eq!(parse("/tmp/a.wav"), None);
    }

    /// The file feeds the chain's system reference in real time, and the marker file breaks the
    /// capture until it is removed (AC-20.16). It plays on its own clock: the microphone file
    /// position is process-wide, and other tests of this crate open and close microphone files
    /// in parallel, which would stall or rewind it.
    #[test]
    fn a_file_plays_into_the_chain_and_the_marker_breaks_it() {
        let dir = temp_dir("play");
        let path = wav(&dir, 2);
        let controls = Arc::new(DspControls::default());
        controls.set_system_echo_reference(true);
        let (_own, own_consumer) = echo_reference();
        let (producer, consumer) = echo_reference();
        let mut chain =
            DspChain::new(controls.clone(), own_consumer).with_system_reference(consumer);

        let shared = Arc::new(Shared::default());
        let running = open_following(
            Box::new(Framer::new(producer, shared.clone())),
            &path,
            own_clock,
        )
        .map_err(|(_, e)| e)
        .expect("file capture opens");
        let (input, mut output) = ([0.0; FRAME_SAMPLES], [0.0; FRAME_SAMPLES]);
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(10));
            chain.process(&input, &mut output);
        }
        assert!(controls.system_reference_active());
        assert!(controls.system_reference_frames() >= 15);
        assert!(shared.frames_with_signal.load(Ordering::Relaxed) >= 15);

        std::fs::write(marker(&path), b"").expect("marker");
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(10));
            chain.process(&input, &mut output);
        }
        assert_eq!(shared.failure(), Some(CaptureError::StreamError));
        assert!(!controls.system_reference_active());
        assert_eq!(controls.system_reference_fallbacks(), 1);

        let producer = running.close().expect("ring end comes back");
        let Err((framer, error)) = open_following(
            Box::new(Framer::new(producer, shared.clone())),
            &path,
            own_clock,
        ) else {
            panic!("opens while the marker exists");
        };
        assert_eq!(error, CaptureError::OpenFailed);
        std::fs::remove_file(marker(&path)).expect("remove marker");
        let running = open_following(framer, &path, own_clock)
            .map_err(|(_, e)| e)
            .expect("opens again");
        drop(running.close());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_at_another_rate_is_refused() {
        let dir = temp_dir("rate");
        let path = dir.join("slow.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        hound::WavWriter::create(&path, spec)
            .expect("create wav")
            .finalize()
            .expect("finalize");
        let (producer, _consumer) = echo_reference();
        let result = open(
            Box::new(Framer::new(producer, Arc::new(Shared::default()))),
            &path,
        );
        assert!(matches!(result, Err((_, CaptureError::OpenFailed))));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn write_wav<S: hound::Sample + Copy>(
        dir: &Path,
        name: &str,
        spec: hound::WavSpec,
        samples: &[S],
    ) -> hound::WavReader<std::io::BufReader<std::fs::File>> {
        let path = dir.join(name);
        let mut writer = hound::WavWriter::create(&path, spec).expect("create wav");
        for sample in samples {
            writer.write_sample(*sample).expect("sample");
        }
        writer.finalize().expect("finalize");
        hound::WavReader::open(&path).expect("open wav")
    }

    #[test]
    fn integer_samples_are_scaled_and_channels_averaged() {
        let dir = temp_dir("int");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 24,
            sample_format: hound::SampleFormat::Int,
        };
        let half = 1 << 22;
        let reader = write_wav(&dir, "int.wav", spec, &[half, -half, half, half]);
        let mut samples = Samples::new(reader);
        assert_eq!(samples.next(), 0.0, "opposite channels cancel");
        assert_eq!(samples.next(), 0.5);
        assert_eq!(samples.next(), 0.0, "silence after the end");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn float_samples_are_used_as_they_are() {
        let dir = temp_dir("float");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let reader = write_wav(&dir, "float.wav", spec, &[0.25f32, -0.75]);
        let mut samples = Samples::new(reader);
        assert_eq!(samples.next(), 0.25);
        assert_eq!(samples.next(), -0.75);
        assert_eq!(samples.next(), 0.0, "silence after the end");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A capture far behind the microphone file skips ahead instead of playing a burst: of the
    /// five seconds it is behind, only the last frame is played.
    #[test]
    fn a_capture_far_behind_its_clock_skips_ahead() {
        static STOP: AtomicBool = AtomicBool::new(false);
        fn five_seconds_in() -> Option<Duration> {
            // The loop ends after this pass.
            STOP.store(true, Ordering::Relaxed);
            Some(Duration::from_secs(5))
        }
        let dir = temp_dir("skip");
        let path = wav(&dir, 1);
        let reader = hound::WavReader::open(&path).expect("open wav");
        let (producer, _consumer) = echo_reference();
        let shared = Arc::new(Shared::default());
        let framer = Box::new(Framer::new(producer, shared.clone()));
        let producer = play(framer, reader, &marker(&path), &STOP, five_seconds_in);
        assert_eq!(shared.frames.load(Ordering::Relaxed), 1);
        assert_eq!(shared.failure(), None);
        drop(producer);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_that_is_not_a_wav_is_refused() {
        let dir = temp_dir("garbage");
        let path = dir.join("garbage.wav");
        std::fs::write(&path, b"not a wav").expect("write");
        let (producer, _consumer) = echo_reference();
        let result = open_following(
            Box::new(Framer::new(producer, Arc::new(Shared::default()))),
            &path,
            own_clock,
        );
        assert!(matches!(result, Err((_, CaptureError::OpenFailed))));
        let _ = std::fs::remove_dir_all(dir);
    }
}
