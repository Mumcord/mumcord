//! Installed Mumble plugins as a position source (spec 19, FR-19.49, FR-19.63).
//!
//! Follows the game plugin host (`mumcord_positional::plugins`): while the engine asks for
//! positions (positional audio is on), a plugin with "Positional data" is handed the running
//! programs every [`SEARCH_INTERVAL`] until it finds its game, then asked for positions on every
//! poll. Once nobody asks for [`DEMAND_TIMEOUT`], or the switch goes off, the plugin is told to
//! stop reading the game.
//!
//! The poll never waits for a helper: each call's answer is picked up on a later poll, and only
//! one call per plugin is open at a time. A plugin that does not answer is ended by its
//! supervisor's watchdog.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use mumcord_mumble_plugins::abi;
use mumcord_mumble_plugins::protocol::{CallResult, PluginCall, PositionalData};
use mumcord_mumble_plugins::supervisor::PluginProcess;
use mumcord_positional::plugins::running_programs;
use mumcord_positional::{Fetch, Pose, PositionSource, Positional};

use super::{Inner, MumblePluginManager};

const SEARCH_INTERVAL: Duration = Duration::from_secs(2);
const DEMAND_TIMEOUT: Duration = Duration::from_secs(1);
const STALE: Duration = Duration::from_millis(500);

type Answer = Receiver<Option<CallResult>>;

enum Step {
    Searching {
        next: Instant,
    },
    Initialising(Answer),
    Active {
        prefix: Vec<u8>,
    },
    Fetching {
        prefix: Vec<u8>,
        answer: Answer,
    },
    /// The plugin cannot deliver positions on this system.
    Failed,
}

struct Reader {
    generation: u64,
    name: String,
    process: Arc<PluginProcess>,
    step: Step,
    latest: Option<(Instant, Fetch)>,
}

impl Reader {
    fn call(&self, call: PluginCall) -> Option<Answer> {
        self.process.call_with_result(call)
    }

    fn stop_reading(&mut self, now: Instant) {
        if matches!(self.step, Step::Active { .. } | Step::Fetching { .. }) {
            let _ = self.call(PluginCall::ShutdownPositional);
        }
        self.step = Step::Searching { next: now };
        self.latest = None;
    }

    fn tick(&mut self, now: Instant, programs: &mut Option<Vec<(String, u64)>>) {
        let step = std::mem::replace(&mut self.step, Step::Failed);
        self.step = match step {
            Step::Searching { next } if now >= next => {
                let programs = programs.get_or_insert_with(running_programs).clone();
                match self.call(PluginCall::InitPositional { programs }) {
                    Some(answer) => Step::Initialising(answer),
                    None => Step::Failed,
                }
            }
            Step::Initialising(answer) => match answer.try_recv() {
                Err(TryRecvError::Empty) => Step::Initialising(answer),
                Ok(Some(CallResult::PositionalInit {
                    code: abi::PDEC_OK,
                    context_prefix,
                })) => {
                    tracing::info!(plugin = %self.name, "Mumble plugin found its game");
                    let prefix = context_prefix.unwrap_or_else(|| self.name.clone());
                    Step::Active {
                        prefix: prefix.into_bytes(),
                    }
                }
                Ok(Some(CallResult::PositionalInit {
                    code: abi::PDEC_ERROR_PERM,
                    ..
                })) => Step::Failed,
                _ => Step::Searching {
                    next: now + SEARCH_INTERVAL,
                },
            },
            Step::Active { prefix } => match self.call(PluginCall::FetchPositional) {
                Some(answer) => Step::Fetching { prefix, answer },
                None => Step::Failed,
            },
            Step::Fetching { prefix, answer } => match answer.try_recv() {
                Err(TryRecvError::Empty) => Step::Fetching { prefix, answer },
                Ok(Some(CallResult::Positional(Some(data)))) => {
                    match to_fetch(&self.name, &prefix, data) {
                        Some(fetch) => {
                            self.latest = Some((now, fetch));
                            Step::Active { prefix }
                        }
                        None => Step::Active { prefix },
                    }
                }
                _ => {
                    // The game is gone (or the answer was lost): search again later.
                    let _ = self.call(PluginCall::ShutdownPositional);
                    self.latest = None;
                    Step::Searching {
                        next: now + SEARCH_INTERVAL,
                    }
                }
            },
            other => other,
        };
    }
}

/// Positions of upstream's left-handed coordinates as Mumcord's [`Fetch`]; `None` if a value
/// is not a finite number (untrusted input).
fn to_fetch(name: &str, prefix: &[u8], data: PositionalData) -> Option<Fetch> {
    let all = [
        data.avatar_pos,
        data.avatar_dir,
        data.avatar_axis,
        data.camera_pos,
        data.camera_dir,
        data.camera_axis,
    ];
    if all.iter().flatten().any(|v| !v.is_finite()) {
        return None;
    }
    let mut context = prefix.to_vec();
    context.extend_from_slice(data.context.as_bytes());
    Some(Fetch {
        source: name.to_owned(),
        game: None,
        data: Positional {
            avatar: Pose {
                position: data.avatar_pos,
                front: data.avatar_dir,
                top: data.avatar_axis,
            },
            camera: Pose {
                position: data.camera_pos,
                front: data.camera_dir,
                top: data.camera_axis,
            },
            context,
            identity: data.identity,
        },
    })
}

/// All installed Mumble plugins with "Positional data" as one source; the first that delivers
/// wins, as only one source is active at a time (FR-19.63).
pub struct MumblePluginPositions {
    inner: Weak<Inner>,
    readers: HashMap<String, Reader>,
    demanded_at: Option<Instant>,
}

impl PositionSource for MumblePluginPositions {
    fn fetch(&mut self, now: Instant) -> Option<Fetch> {
        self.demanded_at = Some(now);
        self.poll(now);
        self.readers
            .values()
            .filter_map(|reader| reader.latest.as_ref())
            .find(|(at, _)| now.saturating_duration_since(*at) < STALE)
            .map(|(_, fetch)| fetch.clone())
    }
}

impl MumblePluginPositions {
    fn poll(&mut self, now: Instant) {
        let Some(inner) = self.inner.upgrade() else {
            self.readers.clear();
            return;
        };
        let allowed = inner.positional_plugins();
        // Plugins that stopped, restarted or lost the switch.
        self.readers.retain(|id, reader| {
            let keep = allowed
                .iter()
                .any(|(other, generation, ..)| other == id && *generation == reader.generation);
            if !keep {
                reader.stop_reading(now);
                inner.set_delivering(id, reader.generation, false);
            }
            keep
        });
        for (id, generation, name, process) in allowed {
            self.readers.entry(id).or_insert_with(|| Reader {
                generation,
                name,
                process,
                step: Step::Searching { next: now },
                latest: None,
            });
        }
        let demanded = self
            .demanded_at
            .is_some_and(|at| now.saturating_duration_since(at) < DEMAND_TIMEOUT);
        let mut programs = None;
        for (id, reader) in &mut self.readers {
            if demanded {
                reader.tick(now, &mut programs);
            } else {
                reader.stop_reading(now);
            }
            let delivering = reader
                .latest
                .as_ref()
                .is_some_and(|(at, _)| now.saturating_duration_since(*at) < STALE);
            inner.set_delivering(id, reader.generation, delivering);
        }
    }
}

impl Drop for MumblePluginPositions {
    fn drop(&mut self) {
        let now = Instant::now();
        let inner = self.inner.upgrade();
        for (id, reader) in &mut self.readers {
            reader.stop_reading(now);
            if let Some(inner) = &inner {
                inner.set_delivering(id, reader.generation, false);
            }
        }
    }
}

impl MumblePluginManager {
    /// The installed Mumble plugins as a position source, for `Engine::set_position_sources`
    /// after the game plugins.
    pub fn position_source(&self) -> Box<dyn PositionSource> {
        Box::new(MumblePluginPositions {
            inner: Arc::downgrade(&self.inner),
            readers: HashMap::new(),
            demanded_at: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> PositionalData {
        PositionalData {
            avatar_pos: [1.0, 2.0, 3.0],
            avatar_dir: [0.0, 0.0, 1.0],
            avatar_axis: [0.0, 1.0, 0.0],
            camera_pos: [1.0, 2.0, 3.0],
            camera_dir: [0.0, 0.0, 1.0],
            camera_axis: [0.0, 1.0, 0.0],
            context: "map1".into(),
            identity: "player".into(),
        }
    }

    #[test]
    fn positions_carry_the_context_prefix_and_reject_non_finite_values() {
        let fetch = to_fetch("Radio", b"radio:", data()).expect("fetch");
        assert_eq!(fetch.data.context, b"radio:map1");
        assert_eq!(fetch.data.identity, "player");
        assert_eq!(fetch.source, "Radio");
        let mut broken = data();
        broken.camera_dir[1] = f32::NAN;
        assert!(to_fetch("Radio", b"", broken).is_none());
    }
}
