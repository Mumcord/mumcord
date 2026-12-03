//! The recording writer thread: drains the audio threads' queues, places the frames on the
//! timeline, encodes and writes. It is a normal thread; only it touches the disk (FR-26.25).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mumcord_codec::recording::{OggOpusWriter, RecordFrame, RecordingMetadata, WavWriter};
use mumcord_store::RecordingFormat;

use super::people::{People, Person, Roster};
use super::timeline::Timeline;

/// How often the writer wakes to drain the queues.
const TICK: Duration = Duration::from_millis(20);
/// Frames are written this long after their time, so a frame of the other thread that is a
/// little late still finds its slot.
const WRITE_LAG: Duration = Duration::from_millis(200);
/// Header and page updates at most once per second (FR-26.27, FR-26.29).
const FLUSH_EVERY: Duration = Duration::from_secs(1);
/// Free space is checked every 10 seconds while recording (FR-26.26).
const SPACE_EVERY: Duration = Duration::from_secs(10);
/// Below this a running recording stops and saves (FR-26.26).
pub(crate) const STOP_BELOW_BYTES: u64 = 200 * 1024 * 1024;
/// A recording does not start with less than this free (FR-26.26).
pub(crate) const START_BELOW_BYTES: u64 = 500 * 1024 * 1024;
/// How long the writer waits for the audio threads to let go of their queues when stopping.
const RELEASE_WAIT: Duration = Duration::from_millis(500);

/// Why the writer ended on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WriterEnd {
    LowSpace,
    /// A write failed; the reason is the system's error text (no file names).
    WriteError(String),
}

/// What the engine sees of the writer while it runs.
#[derive(Debug, Default)]
pub(crate) struct WriterStatus {
    pub bytes: AtomicU64,
    /// Recorded length in 10 ms frames.
    pub frames: AtomicU64,
    /// Set once the writer stopped by itself; the engine then ends the recording.
    pub ended: Mutex<Option<WriterEnd>>,
    pub finished: AtomicBool,
    /// More people spoke than get their own file (FR-26.16).
    pub too_many: AtomicBool,
    /// All files written, the first one first (WAV can continue in parts).
    pub paths: Mutex<Vec<PathBuf>>,
}

enum Command {
    Attach(rtrb::Consumer<RecordFrame>),
    Stop,
}

/// What a recording writes: one mixed file, or one file per person.
pub(crate) enum Layout {
    Mixed(PathBuf),
    People {
        dir: PathBuf,
        own: Person,
        roster: Roster,
    },
}

/// One encoded file (WAV: with its later parts).
pub(crate) enum Output {
    Opus(OggOpusWriter),
    Wav(WavWriter),
}

impl Output {
    pub(crate) fn create(
        path: &Path,
        format: RecordingFormat,
        meta: &RecordingMetadata,
    ) -> io::Result<Self> {
        Ok(match format {
            RecordingFormat::Opus => Self::Opus(OggOpusWriter::create(path, meta)?),
            RecordingFormat::Wav => Self::Wav(WavWriter::create(path)?),
        })
    }

    pub(crate) fn write(&mut self, frame: &[i16]) -> io::Result<()> {
        match self {
            Self::Opus(w) => w.write_frame(frame),
            Self::Wav(w) => w.write_frame(frame),
        }
    }

    pub(crate) fn write_silence(&mut self, frames: u64) -> io::Result<()> {
        match self {
            Self::Opus(w) => w.write_silence(frames),
            Self::Wav(w) => w.write_silence(frames),
        }
    }

    /// Opus pages are flushed by the writer itself once per second.
    pub(crate) fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Opus(_) => Ok(()),
            Self::Wav(w) => w.flush(),
        }
    }

    pub(crate) fn bytes(&self) -> u64 {
        match self {
            Self::Opus(w) => w.bytes(),
            Self::Wav(w) => w.bytes(),
        }
    }

    pub(crate) fn paths(&self, first: &Path) -> Vec<PathBuf> {
        match self {
            Self::Opus(_) => vec![first.to_path_buf()],
            Self::Wav(w) => w.paths().to_vec(),
        }
    }

    pub(crate) fn finish(self) -> io::Result<()> {
        match self {
            Self::Opus(w) => w.finish(),
            Self::Wav(w) => w.finish(),
        }
    }
}

/// The files of a running recording and the timeline(s) in front of them.
enum Sink {
    Mixed {
        timeline: Timeline,
        output: Output,
        first: PathBuf,
    },
    People(People),
}

impl Sink {
    fn start(
        layout: Layout,
        format: RecordingFormat,
        meta: &RecordingMetadata,
        start: Instant,
    ) -> io::Result<Self> {
        Ok(match layout {
            Layout::Mixed(path) => Self::Mixed {
                timeline: Timeline::new(start),
                output: Output::create(&path, format, meta)?,
                first: path,
            },
            Layout::People { dir, own, roster } => {
                Self::People(People::start(&dir, format, meta, start, own, roster)?)
            }
        })
    }

    /// The folder whose drive the recording fills.
    fn folder(&self) -> PathBuf {
        match self {
            Self::Mixed { first, .. } => first.parent().map(Path::to_path_buf).unwrap_or_default(),
            Self::People(people) => people.dir().to_path_buf(),
        }
    }

    fn push(&mut self, frame: &RecordFrame) -> io::Result<()> {
        match self {
            Self::Mixed { timeline, .. } => {
                timeline.push(frame);
                Ok(())
            }
            Self::People(people) => people.push(frame),
        }
    }

    fn tick(&mut self) -> io::Result<()> {
        match self {
            Self::Mixed { .. } => Ok(()),
            Self::People(people) => people.tick(),
        }
    }

    fn drain(&mut self, until: Instant) -> io::Result<()> {
        match self {
            Self::Mixed {
                timeline, output, ..
            } => {
                let mut result = Ok(());
                timeline.drain(until, |frame| {
                    if result.is_ok() {
                        result = output.write(frame);
                    }
                });
                result
            }
            Self::People(people) => people.drain(until),
        }
    }

    fn written(&self) -> u64 {
        match self {
            Self::Mixed { timeline, .. } => timeline.written(),
            Self::People(people) => people.written(),
        }
    }

    fn too_many(&self) -> bool {
        match self {
            Self::Mixed { .. } => false,
            Self::People(people) => people.too_many(),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Mixed { output, .. } => output.flush(),
            Self::People(people) => people.flush(),
        }
    }

    fn bytes(&self) -> u64 {
        match self {
            Self::Mixed { output, .. } => output.bytes(),
            Self::People(people) => people.bytes(),
        }
    }

    fn paths(&self) -> Vec<PathBuf> {
        match self {
            Self::Mixed { output, first, .. } => output.paths(first),
            Self::People(people) => people.paths(),
        }
    }

    fn finish(self) -> io::Result<()> {
        match self {
            Self::Mixed { output, .. } => output.finish(),
            Self::People(people) => people.finish(),
        }
    }
}

/// Reads the free space of the recordings folder, or the test hook's value.
pub(crate) fn free_space(folder: &Path) -> io::Result<u64> {
    match crate::test_hooks::recording_free_space() {
        Some(bytes) => Ok(bytes),
        None => crate::files::receive::available_space(folder),
    }
}

pub(crate) struct Writer {
    commands: Sender<Command>,
    pub status: Arc<WriterStatus>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    /// Creates the first file and starts the thread. The timeline starts at `start`.
    pub(crate) fn start(
        layout: Layout,
        format: RecordingFormat,
        meta: &RecordingMetadata,
        start: Instant,
    ) -> io::Result<Self> {
        let sink = Sink::start(layout, format, meta, start)?;
        let status = Arc::new(WriterStatus::default());
        *super::lock(&status.paths) = sink.paths();
        let (commands, rx) = channel();
        let thread = {
            let status = status.clone();
            std::thread::Builder::new()
                .name("recording".into())
                .spawn(move || run(rx, sink, &status))?
        };
        Ok(Self {
            commands,
            status,
            thread: Some(thread),
        })
    }

    /// Adds the queue of an audio thread (again after the pipeline restarted).
    pub(crate) fn attach(&self, consumer: rtrb::Consumer<RecordFrame>) {
        let _ = self.commands.send(Command::Attach(consumer));
    }

    /// Writes what is left, closes the file and waits for the thread.
    pub(crate) fn stop(mut self) {
        let _ = self.commands.send(Command::Stop);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the recording writer panicked");
        }
    }
}

fn run(commands: Receiver<Command>, mut sink: Sink, status: &WriterStatus) {
    let mut queues: Vec<rtrb::Consumer<RecordFrame>> = Vec::new();
    let folder = sink.folder();
    let mut last_flush = Instant::now();
    let mut last_space = Instant::now();
    let write_delay = crate::test_hooks::recording_write_delay();
    let mut stopping = false;
    let result = loop {
        match commands.recv_timeout(TICK) {
            Ok(Command::Attach(queue)) => queues.push(queue),
            Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => stopping = true,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if let Err(e) = sink
            .tick()
            .and_then(|()| drain_queues(&mut queues, &mut sink))
        {
            break Err(WriterEnd::WriteError(e.to_string()));
        }
        // The audio threads drop their end first, so the queues' memory is freed here and never
        // on an audio thread; a queue whose producer is gone was read empty just above.
        queues.retain(|q| !q.is_abandoned());
        let until = if stopping {
            Instant::now()
        } else {
            Instant::now() - WRITE_LAG
        };
        let drained = sink.drain(until);
        if let Some(delay) = write_delay {
            std::thread::sleep(delay);
        }
        if let Err(e) = drained {
            break Err(WriterEnd::WriteError(e.to_string()));
        }
        status.bytes.store(sink.bytes(), Ordering::Relaxed);
        status.frames.store(sink.written(), Ordering::Relaxed);
        status.too_many.store(sink.too_many(), Ordering::Relaxed);
        *super::lock(&status.paths) = sink.paths();
        if stopping {
            break Ok(());
        }
        if last_flush.elapsed() >= FLUSH_EVERY {
            last_flush = Instant::now();
            if let Err(e) = sink.flush() {
                break Err(WriterEnd::WriteError(e.to_string()));
            }
        }
        if last_space.elapsed() >= SPACE_EVERY {
            last_space = Instant::now();
            match free_space(&folder) {
                Ok(free) if free < STOP_BELOW_BYTES => break Err(WriterEnd::LowSpace),
                Ok(_) => {}
                Err(e) => {
                    tracing::warn!(error = %e, "reading the free space for the recording failed")
                }
            }
        }
    };
    let close = sink.finish();
    if let Err(end) = result {
        *super::lock(&status.ended) = Some(end);
    } else if let Err(e) = close {
        *super::lock(&status.ended) = Some(WriterEnd::WriteError(e.to_string()));
    }
    release_queues(&mut queues, &commands);
    status.finished.store(true, Ordering::Relaxed);
}

fn drain_queues(queues: &mut [rtrb::Consumer<RecordFrame>], sink: &mut Sink) -> io::Result<()> {
    for queue in queues {
        while let Ok(frame) = queue.pop() {
            sink.push(&frame)?;
        }
    }
    Ok(())
}

/// Waits briefly until the audio threads dropped their ends, so the last owner of each queue
/// is this thread. Queues attached meanwhile are taken too.
fn release_queues(queues: &mut Vec<rtrb::Consumer<RecordFrame>>, commands: &Receiver<Command>) {
    let deadline = Instant::now() + RELEASE_WAIT;
    while Instant::now() < deadline {
        while let Ok(command) = commands.try_recv() {
            if let Command::Attach(queue) = command {
                queues.push(queue);
            }
        }
        queues.retain(|q| !q.is_abandoned());
        if queues.is_empty() {
            return;
        }
        std::thread::sleep(TICK);
    }
}

#[cfg(test)]
mod tests {
    use mumcord_codec::recording::{RECORDING_FRAME, RecordTap, TapShared};

    use super::*;

    fn meta() -> RecordingMetadata {
        RecordingMetadata {
            title: "Lobby".into(),
            date: "2026-12-03 14:05".into(),
            encoder: "Mumcord test".into(),
            person: None,
        }
    }

    #[test]
    fn writes_what_the_taps_hand_over_for_the_recorded_time() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("r.wav");
        let start = Instant::now();
        let writer = Writer::start(
            Layout::Mixed(path.clone()),
            RecordingFormat::Wav,
            &meta(),
            start,
        )
        .expect("start");
        let shared = Arc::new(TapShared::default());
        let (mut tap, queue) = RecordTap::single(shared);
        writer.attach(queue);
        let tone = [0.5f32; RECORDING_FRAME];
        for i in 0..30u32 {
            tap.push(1, start + Duration::from_millis(10) * i, &tone);
        }
        std::thread::sleep(Duration::from_millis(400));
        drop(tap);
        let status = writer.status.clone();
        writer.stop();
        assert!(status.finished.load(Ordering::Relaxed));
        assert_eq!(*lock(&status.ended), None);
        let samples: Vec<i16> = hound::WavReader::open(&path)
            .expect("read")
            .into_samples()
            .map(|s| s.expect("sample"))
            .collect();
        // The file is as long as the recording ran, with the tone at its start.
        assert!(samples.len() >= 40 * RECORDING_FRAME, "{}", samples.len());
        assert!(samples[..30 * RECORDING_FRAME].iter().all(|&s| s > 16_000));
        assert!(samples[31 * RECORDING_FRAME..].iter().all(|&s| s == 0));
    }

    #[test]
    fn per_person_files_come_out_of_the_taps_with_equal_lengths() {
        let dir = tempfile::tempdir().expect("dir");
        let start = Instant::now();
        let own = Person {
            session: u32::MAX,
            key: "me".into(),
            name: "Me".into(),
            present: true,
        };
        let alex = Person {
            session: 5,
            key: "alex".into(),
            name: "Alex".into(),
            present: true,
        };
        let writer = Writer::start(
            Layout::People {
                dir: dir.path().to_path_buf(),
                own,
                roster: Box::new(move || Some(vec![alex.clone()])),
            },
            RecordingFormat::Wav,
            &meta(),
            start,
        )
        .expect("start");
        let shared = Arc::new(TapShared::default());
        let (mut voices, voices_queue) = RecordTap::people(shared.clone());
        let (mut mic, mic_queue) = RecordTap::single(shared);
        writer.attach(voices_queue);
        writer.attach(mic_queue);
        let tone = [0.5f32; RECORDING_FRAME];
        for i in 0..10u32 {
            mic.push(u32::MAX, start + Duration::from_millis(10) * i, &tone);
            voices.push(5, start + Duration::from_millis(10) * (i + 10), &tone);
        }
        std::thread::sleep(Duration::from_millis(400));
        drop((voices, mic));
        let status = writer.status.clone();
        writer.stop();
        assert_eq!(*lock(&status.ended), None);
        let paths = lock(&status.paths).clone();
        assert_eq!(
            paths,
            vec![dir.path().join("Me.wav"), dir.path().join("Alex.wav")]
        );
        let read = |p: &Path| -> Vec<i16> {
            hound::WavReader::open(p)
                .expect("read")
                .into_samples()
                .map(|s| s.expect("sample"))
                .collect()
        };
        let (me, alex) = (read(&paths[0]), read(&paths[1]));
        assert_eq!(me.len(), alex.len());
        assert!(me.len() >= 40 * RECORDING_FRAME);
        assert!(me[..10 * RECORDING_FRAME].iter().all(|&s| s > 16_000));
        assert!(me[10 * RECORDING_FRAME..].iter().all(|&s| s == 0));
        assert!(alex[..10 * RECORDING_FRAME].iter().all(|&s| s == 0));
        assert!(
            alex[10 * RECORDING_FRAME..20 * RECORDING_FRAME]
                .iter()
                .all(|&s| s > 16_000)
        );
    }

    use super::super::lock;
}
