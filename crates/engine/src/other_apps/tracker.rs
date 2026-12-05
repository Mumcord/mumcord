//! Which streams were lowered, from what volume, and what each one needs next (FR-28.8 –
//! FR-28.13). Pure: the worker hands in the streams it read and the gain, and applies the
//! changes this returns.

use std::collections::{HashMap, HashSet};

use super::Stream;

/// Two volumes closer than this count as the same. Far below anything audible, far above the
/// rounding of PulseAudio's integer volumes (about 2e-5).
const SAME: f64 = 1e-3;

/// What one stream needs.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Change {
    /// Set the stream at `index` to `volume`. `original` is its volume before Mumcord touched
    /// it; `restore` marks the last change, after which the stream is no longer tracked.
    Set {
        index: usize,
        volume: Vec<f64>,
        original: Vec<f64>,
        restore: bool,
    },
    /// Someone else changed the stream's volume: Mumcord leaves it alone (FR-28.13).
    Forget { id: String },
}

#[derive(Debug)]
struct Tracked {
    original: Vec<f64>,
    /// The volume Mumcord set last.
    set: Vec<f64>,
}

#[derive(Debug, Default)]
pub(crate) struct Tracker {
    tracked: HashMap<String, Tracked>,
    /// Streams the user changed while lowered; untouched until everything is restored.
    ignored: HashSet<String>,
}

impl Tracker {
    pub(crate) fn is_tracked(&self, id: &str) -> bool {
        self.tracked.contains_key(id)
    }

    /// Whether any stream is lowered right now.
    pub(crate) fn active(&self) -> bool {
        !self.tracked.is_empty()
    }

    /// The changes for `streams` at `gain` (1.0 restores everything). Streams that ended are
    /// dropped; their restore entries stay with the caller (FR-28.15).
    pub(crate) fn step(
        &mut self,
        streams: &[Stream],
        gain: f64,
        excluded: impl Fn(&Stream) -> bool,
    ) -> Vec<Change> {
        self.tracked
            .retain(|id, _| streams.iter().any(|s| &s.id == id));
        let mut changes = Vec::new();
        for (index, stream) in streams.iter().enumerate() {
            if let Some(tracked) = self.tracked.get_mut(&stream.id) {
                if !same(&stream.volume, &tracked.set) {
                    self.tracked.remove(&stream.id);
                    self.ignored.insert(stream.id.clone());
                    changes.push(Change::Forget {
                        id: stream.id.clone(),
                    });
                } else if gain >= 1.0 || excluded(stream) {
                    let Some(tracked) = self.tracked.remove(&stream.id) else {
                        continue;
                    };
                    changes.push(Change::Set {
                        index,
                        volume: tracked.original.clone(),
                        original: tracked.original,
                        restore: true,
                    });
                } else {
                    let volume = scaled(&tracked.original, gain);
                    if !same(&volume, &tracked.set) {
                        tracked.set.clone_from(&volume);
                        changes.push(Change::Set {
                            index,
                            volume,
                            original: tracked.original.clone(),
                            restore: false,
                        });
                    }
                }
            } else if gain < 1.0 && !self.ignored.contains(&stream.id) && !excluded(stream) {
                let volume = scaled(&stream.volume, gain);
                self.tracked.insert(
                    stream.id.clone(),
                    Tracked {
                        original: stream.volume.clone(),
                        set: volume.clone(),
                    },
                );
                changes.push(Change::Set {
                    index,
                    volume,
                    original: stream.volume.clone(),
                    restore: false,
                });
            }
        }
        if gain >= 1.0 && self.tracked.is_empty() {
            self.ignored.clear();
        }
        changes
    }
}

/// `volume` with every channel multiplied by `gain` (both linear amplitudes).
pub(crate) fn scaled(volume: &[f64], gain: f64) -> Vec<f64> {
    volume.iter().map(|v| v * gain).collect()
}

pub(crate) fn same(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < SAME)
}

/// Whether `stream` is on the "Never lower these apps" list (FR-28.10): its shown or program
/// name equals an entry, ignoring case and a trailing `.exe`.
pub(crate) fn is_excluded(stream: &Stream, exclusions: &[String]) -> bool {
    let name = normalized(&stream.name);
    let program = normalized(&stream.program);
    exclusions
        .iter()
        .map(|e| normalized(e))
        .any(|e| !e.is_empty() && (e == name || e == program))
}

fn normalized(name: &str) -> String {
    let name = name.trim().to_lowercase();
    match name.strip_suffix(".exe") {
        Some(stem) => stem.to_owned(),
        None => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(id: &str, volume: f64) -> Stream {
        Stream {
            id: id.into(),
            app_key: format!("key-{id}"),
            name: format!("App {id}"),
            program: id.into(),
            playing: true,
            volume: vec![volume, volume],
        }
    }

    fn set_to(changes: &[Change], streams: &mut [Stream]) {
        for change in changes {
            if let Change::Set { index, volume, .. } = change {
                streams[*index].volume.clone_from(volume);
            }
        }
    }

    #[test]
    fn a_lowered_stream_returns_exactly_to_its_original_volume() {
        let mut tracker = Tracker::default();
        let mut streams = vec![stream("a", 0.8)];
        let changes = tracker.step(&streams, 0.5, |_| false);
        assert_eq!(changes.len(), 1);
        set_to(&changes, &mut streams);
        assert!(same(&streams[0].volume, &[0.4, 0.4]));
        set_to(&tracker.step(&streams, 0.3, |_| false), &mut streams);
        assert!(
            same(&streams[0].volume, &[0.24, 0.24]),
            "scaled from the original"
        );
        let changes = tracker.step(&streams, 1.0, |_| false);
        assert!(matches!(changes[0], Change::Set { restore: true, .. }));
        set_to(&changes, &mut streams);
        assert_eq!(streams[0].volume, vec![0.8, 0.8], "exact");
        assert!(!tracker.active());
        assert!(tracker.step(&streams, 1.0, |_| false).is_empty());
    }

    #[test]
    fn a_stream_changed_by_someone_else_is_left_alone() {
        let mut tracker = Tracker::default();
        let mut streams = vec![stream("a", 1.0)];
        set_to(&tracker.step(&streams, 0.3, |_| false), &mut streams);
        streams[0].volume = vec![0.9, 0.9];
        assert_eq!(
            tracker.step(&streams, 0.3, |_| false),
            vec![Change::Forget { id: "a".into() }]
        );
        assert!(
            tracker.step(&streams, 0.3, |_| false).is_empty(),
            "not lowered again"
        );
        assert!(
            tracker.step(&streams, 1.0, |_| false).is_empty(),
            "not restored over it"
        );
        assert_eq!(
            tracker.step(&streams, 0.3, |_| false).len(),
            1,
            "next lowering"
        );
    }

    #[test]
    fn an_excluded_stream_is_restored_and_then_left_alone() {
        let mut tracker = Tracker::default();
        let mut streams = vec![stream("a", 1.0), stream("b", 1.0)];
        set_to(&tracker.step(&streams, 0.3, |_| false), &mut streams);
        let changes = tracker.step(&streams, 0.3, |s| s.id == "b");
        assert_eq!(changes.len(), 1);
        assert!(matches!(
            changes[0],
            Change::Set {
                index: 1,
                restore: true,
                ..
            }
        ));
        set_to(&changes, &mut streams);
        assert_eq!(streams[1].volume, vec![1.0, 1.0]);
        assert!(tracker.step(&streams, 0.3, |s| s.id == "b").is_empty());
    }

    #[test]
    fn a_stream_that_starts_while_lowered_is_lowered_and_ended_ones_are_dropped() {
        let mut tracker = Tracker::default();
        let mut streams = vec![stream("a", 1.0)];
        set_to(&tracker.step(&streams, 0.3, |_| false), &mut streams);
        streams.push(stream("b", 0.5));
        let changes = tracker.step(&streams, 0.3, |_| false);
        assert_eq!(changes.len(), 1);
        set_to(&changes, &mut streams);
        assert!(same(&streams[1].volume, &[0.15, 0.15]));
        streams.remove(0);
        streams.remove(0);
        assert!(tracker.step(&streams, 0.3, |_| false).is_empty());
        assert!(!tracker.active());
    }

    #[test]
    fn exclusions_match_name_or_program_ignoring_case_and_exe() {
        let mut s = stream("x", 1.0);
        s.name = "Spotify".into();
        s.program = "Spotify.exe".into();
        assert!(is_excluded(&s, &["spotify".into()]));
        assert!(is_excluded(&s, &["SPOTIFY.EXE".into()]));
        assert!(!is_excluded(&s, &["spot".into(), String::new()]));
        s.name = "Dungeon Quest".into();
        s.program = "dungeonquest".into();
        assert!(is_excluded(&s, &["DungeonQuest".into()]));
        assert!(is_excluded(&s, &["dungeon quest".into()]));
    }
}
