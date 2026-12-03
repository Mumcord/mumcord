//! One file per person (spec 26, phase B): every person who is in the user's channel or speaks
//! to it during the recording gets a file, plus one for the user's own voice. All files start
//! when the recording started and end when it stopped, so they line up in any editor; time a
//! person was absent or silent is silence (FR-26.14 to FR-26.16).

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mumcord_codec::recording::{RecordFrame, RecordingMetadata, TAP_MAX_PEOPLE};
use mumcord_store::RecordingFormat;

use super::naming::PersonNames;
use super::timeline::Timeline;
use super::writer::Output;

/// At most this many files, the user's own included (FR-26.16, Q5).
pub(crate) const MAX_PEOPLE: usize = TAP_MAX_PEOPLE;
/// A frame of a session nobody is known for asks for a fresh roster at most this often.
const RESOLVE_EVERY: Duration = Duration::from_millis(100);
/// The roster is read this often anyway, to give people who are present but silent a file.
const REFRESH_EVERY: Duration = Duration::from_secs(1);
/// Frames of a session the roster still does not know are dropped after this long.
const PENDING_FOR: Duration = Duration::from_secs(2);

/// Someone on the server, as the recording sees them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Person {
    /// The session their frames carry (the microphone's own key for the user).
    pub session: u32,
    /// Who they are across sessions: the certificate hash, or the name without one (FR-26.15).
    pub key: String,
    pub name: String,
    /// In the user's channel: gets a file even while silent. People elsewhere (a linked
    /// channel) get one when they are heard.
    pub present: bool,
}

/// Reads who is on the voice server now, without the user and without people the user muted
/// or blocked (FR-26.11); `None` while there is no connection (reconnecting).
pub(crate) type Roster = Box<dyn FnMut() -> Option<Vec<Person>> + Send>;

struct Track {
    timeline: Timeline,
    output: Output,
    first: PathBuf,
}

pub(crate) struct People {
    dir: PathBuf,
    format: RecordingFormat,
    meta: RecordingMetadata,
    start: Instant,
    roster: Roster,
    own: Person,
    names: PersonNames,
    /// The user's own track first.
    tracks: Vec<Track>,
    by_key: HashMap<String, usize>,
    /// Who each known session is (key and name).
    sessions: HashMap<u32, (String, String)>,
    /// Frames of sessions the roster did not know yet.
    pending: Vec<RecordFrame>,
    /// When the roster was last read; `None` before the first read.
    refreshed: Option<Instant>,
    /// More people than [`MAX_PEOPLE`] were in the recording.
    too_many: bool,
}

impl People {
    /// Creates the folder's first file, the user's own. The roster is first read on the writer
    /// thread (the engine starts the writer while it holds its own lock).
    pub(crate) fn start(
        dir: &Path,
        format: RecordingFormat,
        meta: &RecordingMetadata,
        start: Instant,
        own: Person,
        roster: Roster,
    ) -> io::Result<Self> {
        let mut people = Self {
            dir: dir.to_path_buf(),
            format,
            meta: meta.clone(),
            start,
            roster,
            own: own.clone(),
            names: PersonNames::default(),
            tracks: Vec::new(),
            by_key: HashMap::new(),
            sessions: HashMap::new(),
            pending: Vec::new(),
            refreshed: None,
            too_many: false,
        };
        people.track(&own.key, &own.name)?;
        Ok(people)
    }

    /// Places a frame in its person's file; frames of an unknown session wait for the roster.
    pub(crate) fn push(&mut self, frame: &RecordFrame) -> io::Result<()> {
        if !self.sessions.contains_key(&frame.session) && self.due(RESOLVE_EVERY) {
            self.refresh()?;
        }
        let Some((key, name)) = self.sessions.get(&frame.session).cloned() else {
            self.pending.push(*frame);
            return Ok(());
        };
        if let Some(track) = self.track(&key, &name)? {
            self.tracks[track].timeline.push(frame);
        }
        Ok(())
    }

    /// Reads the roster again if it is due.
    pub(crate) fn tick(&mut self) -> io::Result<()> {
        if self.due(REFRESH_EVERY) {
            self.refresh()?;
        }
        Ok(())
    }

    fn due(&self, every: Duration) -> bool {
        self.refreshed.is_none_or(|at| at.elapsed() >= every)
    }

    /// Reads who is there: present people get a file, waiting frames find their person.
    pub(crate) fn refresh(&mut self) -> io::Result<()> {
        self.refreshed = Some(Instant::now());
        let Some(roster) = (self.roster)() else {
            // Reconnecting: nobody speaks, the files continue with silence.
            return Ok(());
        };
        self.sessions.clear();
        self.sessions.insert(
            self.own.session,
            (self.own.key.clone(), self.own.name.clone()),
        );
        for person in &roster {
            self.sessions
                .insert(person.session, (person.key.clone(), person.name.clone()));
        }
        for person in roster.iter().filter(|p| p.present) {
            self.track(&person.key, &person.name)?;
        }
        let now = Instant::now();
        for frame in std::mem::take(&mut self.pending) {
            if self.sessions.contains_key(&frame.session) {
                self.push(&frame)?;
            } else if now.saturating_duration_since(frame.at) < PENDING_FOR {
                self.pending.push(frame);
            }
        }
        Ok(())
    }

    /// Writes every slot that ended before `until` into every file, so they stay of equal
    /// length.
    pub(crate) fn drain(&mut self, until: Instant) -> io::Result<()> {
        for track in &mut self.tracks {
            let mut result = Ok(());
            let output = &mut track.output;
            track.timeline.drain(until, |frame| {
                if result.is_ok() {
                    result = output.write(frame);
                }
            });
            result?;
        }
        Ok(())
    }

    /// The recording's folder.
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    /// Recorded length in 10 ms frames.
    pub(crate) fn written(&self) -> u64 {
        self.tracks.first().map_or(0, |t| t.timeline.written())
    }

    pub(crate) fn too_many(&self) -> bool {
        self.too_many
    }

    pub(crate) fn flush(&mut self) -> io::Result<()> {
        self.tracks.iter_mut().try_for_each(|t| t.output.flush())
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.tracks.iter().map(|t| t.output.bytes()).sum()
    }

    /// Every file, the user's own first.
    pub(crate) fn paths(&self) -> Vec<PathBuf> {
        self.tracks
            .iter()
            .flat_map(|t| t.output.paths(&t.first))
            .collect()
    }

    /// Closes every file; the first error wins.
    pub(crate) fn finish(self) -> io::Result<()> {
        let mut result = Ok(());
        for track in self.tracks {
            let closed = track.output.finish();
            if result.is_ok() {
                result = closed;
            }
        }
        result
    }

    /// The track of `key`, created on first use with silence back to the start. `None` once
    /// [`MAX_PEOPLE`] files exist.
    fn track(&mut self, key: &str, name: &str) -> io::Result<Option<usize>> {
        if let Some(&index) = self.by_key.get(key) {
            return Ok(Some(index));
        }
        if self.tracks.len() >= MAX_PEOPLE {
            self.too_many = true;
            return Ok(None);
        }
        let extension = match self.format {
            RecordingFormat::Opus => "opus",
            RecordingFormat::Wav => "wav",
        };
        let first = self.names.file_path(&self.dir, name, extension);
        let meta = RecordingMetadata {
            person: Some(name.to_owned()),
            ..self.meta.clone()
        };
        let mut output = Output::create(&first, self.format, &meta)?;
        let written = self.written();
        output.write_silence(written)?;
        self.tracks.push(Track {
            timeline: Timeline::starting_at(self.start, written),
            output,
            first,
        });
        let index = self.tracks.len() - 1;
        self.by_key.insert(key.to_owned(), index);
        Ok(Some(index))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use mumcord_codec::recording::RECORDING_FRAME;

    use super::*;

    const SLOT: Duration = Duration::from_millis(10);
    const MIC: u32 = u32::MAX;

    fn person(session: u32, name: &str, present: bool) -> Person {
        Person {
            session,
            key: format!("cert-{name}"),
            name: name.to_owned(),
            present,
        }
    }

    fn frame(start: Instant, slot: u32, session: u32, value: i16) -> RecordFrame {
        RecordFrame {
            at: start + SLOT * slot,
            session,
            samples: [value; RECORDING_FRAME],
        }
    }

    struct Setup {
        _dir: tempfile::TempDir,
        start: Instant,
        roster: Arc<Mutex<Option<Vec<Person>>>>,
        people: People,
    }

    fn setup(roster: Vec<Person>) -> Setup {
        let dir = tempfile::tempdir().expect("dir");
        let start = Instant::now();
        let shared = Arc::new(Mutex::new(Some(roster)));
        let reader = shared.clone();
        let meta = RecordingMetadata {
            title: "Lobby".into(),
            date: "2026-12-03 14:05".into(),
            encoder: "Mumcord test".into(),
            person: None,
        };
        let people = People::start(
            dir.path(),
            RecordingFormat::Wav,
            &meta,
            start,
            person(MIC, "Me", true),
            Box::new(move || reader.lock().expect("roster").clone()),
        )
        .expect("start");
        let mut people = people;
        people.refresh().expect("roster");
        Setup {
            _dir: dir,
            start,
            roster: shared,
            people,
        }
    }

    impl Setup {
        fn set_roster(&mut self, roster: Option<Vec<Person>>) {
            *self.roster.lock().expect("roster") = roster;
            self.people.refresh().expect("refresh");
        }

        /// Closes the files and returns each one's samples by file name.
        fn finish(self) -> HashMap<String, Vec<i16>> {
            let paths = self.people.paths();
            self.people.finish().expect("finish");
            paths
                .iter()
                .map(|p| {
                    let samples = hound::WavReader::open(p)
                        .expect("read")
                        .into_samples::<i16>()
                        .map(|s| s.expect("sample"))
                        .collect();
                    let name = p.file_name().expect("name").to_string_lossy().into_owned();
                    (name, samples)
                })
                .collect()
        }
    }

    fn frame_values(samples: &[i16]) -> Vec<i16> {
        samples.chunks(RECORDING_FRAME).map(|f| f[0]).collect()
    }

    #[test]
    fn everyone_present_gets_a_file_of_the_same_length() {
        let mut s = setup(vec![person(5, "Alex", true), person(6, "Bo", true)]);
        s.people.push(&frame(s.start, 1, MIC, 100)).expect("push");
        s.people.push(&frame(s.start, 2, 5, 200)).expect("push");
        s.people.drain(s.start + SLOT * 4).expect("drain");
        assert_eq!(s.people.written(), 4);
        let files = s.finish();
        assert_eq!(files.len(), 3);
        assert_eq!(frame_values(&files["Me.wav"]), vec![0, 100, 0, 0]);
        assert_eq!(frame_values(&files["Alex.wav"]), vec![0, 0, 200, 0]);
        // Bo was there but silent: a silent file of the same length.
        assert_eq!(frame_values(&files["Bo.wav"]), vec![0, 0, 0, 0]);
    }

    #[test]
    fn a_late_joiner_is_padded_with_silence_back_to_the_start() {
        let mut s = setup(vec![]);
        s.people.drain(s.start + SLOT * 3).expect("drain");
        s.set_roster(Some(vec![person(7, "Cleo", true)]));
        s.people.push(&frame(s.start, 4, 7, 300)).expect("push");
        s.people.drain(s.start + SLOT * 6).expect("drain");
        let files = s.finish();
        assert_eq!(frame_values(&files["Cleo.wav"]), vec![0, 0, 0, 0, 300, 0]);
        assert_eq!(files["Me.wav"].len(), files["Cleo.wav"].len());
    }

    /// FR-26.15: someone who leaves and comes back (with a new session) continues in their
    /// file; the time away is silence.
    #[test]
    fn a_person_who_rejoins_continues_in_their_file() {
        let mut s = setup(vec![person(7, "Cleo", true)]);
        s.people.push(&frame(s.start, 0, 7, 1)).expect("push");
        s.people.drain(s.start + SLOT * 2).expect("drain");
        s.set_roster(Some(vec![]));
        s.people.drain(s.start + SLOT * 4).expect("drain");
        s.set_roster(Some(vec![person(9, "Cleo", true)]));
        s.people.push(&frame(s.start, 4, 9, 2)).expect("push");
        s.people.drain(s.start + SLOT * 5).expect("drain");
        let files = s.finish();
        assert_eq!(files.len(), 2);
        assert_eq!(frame_values(&files["Cleo.wav"]), vec![1, 0, 0, 0, 2]);
    }

    #[test]
    fn people_with_the_same_name_but_another_identity_get_separate_files() {
        let mut twin = person(8, "Alex", true);
        twin.key = "cert-other".into();
        let mut s = setup(vec![person(7, "Alex", true), twin]);
        s.people.push(&frame(s.start, 0, 8, 5)).expect("push");
        s.people.drain(s.start + SLOT).expect("drain");
        let files = s.finish();
        assert_eq!(frame_values(&files["Alex.wav"]), vec![0]);
        assert_eq!(frame_values(&files["Alex (2).wav"]), vec![5]);
    }

    /// Someone in a linked channel is heard but not present: a file only once they speak.
    #[test]
    fn people_elsewhere_get_a_file_only_when_heard() {
        let mut s = setup(vec![person(7, "Far", false), person(8, "Quiet", false)]);
        s.people.drain(s.start + SLOT).expect("drain");
        s.people.push(&frame(s.start, 1, 7, 4)).expect("push");
        s.people.drain(s.start + SLOT * 2).expect("drain");
        let files = s.finish();
        assert_eq!(files.len(), 2);
        assert_eq!(frame_values(&files["Far.wav"]), vec![0, 4]);
    }

    #[test]
    fn frames_wait_for_the_roster_to_know_their_session() {
        let mut s = setup(vec![]);
        // The roster was just read, so this frame waits.
        s.people.push(&frame(s.start, 0, 7, 6)).expect("push");
        s.set_roster(Some(vec![person(7, "New", true)]));
        s.people.drain(s.start + SLOT).expect("drain");
        let files = s.finish();
        assert_eq!(frame_values(&files["New.wav"]), vec![6]);
    }

    #[test]
    fn files_continue_with_silence_while_reconnecting() {
        let mut s = setup(vec![person(7, "Cleo", true)]);
        s.set_roster(None);
        s.people.drain(s.start + SLOT * 3).expect("drain");
        let files = s.finish();
        assert_eq!(files.len(), 2);
        assert_eq!(files["Cleo.wav"].len(), 3 * RECORDING_FRAME);
    }

    /// FR-26.16: 32 files at most, the user's own included; the rest is flagged.
    #[test]
    fn only_32_people_get_files_and_the_rest_is_flagged() {
        let roster: Vec<Person> = (0..40)
            .map(|i| person(100 + i, &format!("P{i}"), true))
            .collect();
        let mut s = setup(roster);
        assert!(s.people.too_many());
        s.people.push(&frame(s.start, 0, 139, 9)).expect("push");
        s.people.drain(s.start + SLOT).expect("drain");
        let files = s.finish();
        assert_eq!(files.len(), MAX_PEOPLE);
        assert!(files.contains_key("Me.wav"));
        assert!(!files.contains_key("P39.wav"));
        assert!(files.values().all(|f| f.len() == RECORDING_FRAME));
    }
}
