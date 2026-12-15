//! Plugins in helper processes as a position source: installed Mumble plugins with "Positional
//! data" (spec 19, FR-19.49, FR-19.63) and Game plugins (section 16, FR-19.93) share this one
//! path.
//!
//! While the engine asks for positions (positional audio is on), a plugin is handed the running
//! programs every [`SEARCH_INTERVAL`] until it finds its game, then asked for positions on every
//! poll. Once nobody asks for [`DEMAND_TIMEOUT`], or the plugin stops, it is told to stop
//! reading the game.
//!
//! The poll never waits for a helper: each call's answer is picked up on a later poll, and only
//! one call per plugin is open at a time. A plugin that does not answer is ended by its
//! supervisor's watchdog.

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
    id: String,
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

    fn tick(
        &mut self,
        now: Instant,
        programs: &mut Option<Vec<(String, u64)>>,
        context_prefix: ContextPrefix,
    ) {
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
                    context_prefix: reported_prefix,
                })) => {
                    tracing::info!(plugin = %self.id, "plugin found its game");
                    Step::Active {
                        prefix: context_prefix(&self.name, reported_prefix),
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

/// Builds the bytes in front of a game's context from the plugin's name and the prefix it
/// reported, if any.
pub(crate) type ContextPrefix = fn(&str, Option<String>) -> Vec<u8>;

/// A running helper that may deliver positions.
pub(crate) struct PositionHelper {
    pub id: String,
    /// Tells this start of the plugin from an earlier one.
    pub generation: u64,
    /// The name the plugin reported; the position source's name.
    pub name: String,
    pub process: Arc<PluginProcess>,
}

/// The plugins behind one [`HelperPositions`] source.
pub(crate) trait PositionPlugins: Send + Sync + 'static {
    /// The helpers that may deliver positions now, the preferred first.
    fn position_helpers(&self) -> Vec<PositionHelper>;
    /// Whether the plugin delivers positions right now, for the settings.
    fn set_delivering(&self, id: &str, generation: u64, delivering: bool);
    /// How the context the server gets is prefixed.
    const CONTEXT_PREFIX: ContextPrefix;
}

/// The plugins of one kind as one source; the first that delivers wins, as only one source is
/// active at a time (FR-19.63).
pub(crate) struct HelperPositions<P: PositionPlugins> {
    plugins: Weak<P>,
    /// In the order of [`PositionPlugins::position_helpers`].
    readers: Vec<Reader>,
    demanded_at: Option<Instant>,
}

impl<P: PositionPlugins> HelperPositions<P> {
    pub(crate) fn new(plugins: Weak<P>) -> Self {
        Self {
            plugins,
            readers: Vec::new(),
            demanded_at: None,
        }
    }

    fn poll(&mut self, now: Instant) {
        let Some(plugins) = self.plugins.upgrade() else {
            self.readers.clear();
            return;
        };
        let helpers = plugins.position_helpers();
        // Plugins that stopped, restarted or lost the switch.
        self.readers.retain_mut(|reader| {
            let keep = helpers
                .iter()
                .any(|h| h.id == reader.id && h.generation == reader.generation);
            if !keep {
                reader.stop_reading(now);
                plugins.set_delivering(&reader.id, reader.generation, false);
            }
            keep
        });
        let mut readers = std::mem::take(&mut self.readers);
        for helper in helpers {
            let reader = match readers.iter().position(|r| r.id == helper.id) {
                Some(at) => readers.swap_remove(at),
                None => Reader {
                    id: helper.id,
                    generation: helper.generation,
                    name: helper.name,
                    process: helper.process,
                    step: Step::Searching { next: now },
                    latest: None,
                },
            };
            self.readers.push(reader);
        }
        let demanded = self
            .demanded_at
            .is_some_and(|at| now.saturating_duration_since(at) < DEMAND_TIMEOUT);
        let mut programs = None;
        for reader in &mut self.readers {
            if demanded {
                reader.tick(now, &mut programs, P::CONTEXT_PREFIX);
            } else {
                reader.stop_reading(now);
            }
            let delivering = reader
                .latest
                .as_ref()
                .is_some_and(|(at, _)| now.saturating_duration_since(*at) < STALE);
            plugins.set_delivering(&reader.id, reader.generation, delivering);
        }
    }
}

impl<P: PositionPlugins> PositionSource for HelperPositions<P> {
    fn fetch(&mut self, now: Instant) -> Option<Fetch> {
        self.demanded_at = Some(now);
        self.poll(now);
        self.readers
            .iter()
            .filter_map(|reader| reader.latest.as_ref())
            .find(|(at, _)| now.saturating_duration_since(*at) < STALE)
            .map(|(_, fetch)| fetch.clone())
    }
}

impl<P: PositionPlugins> Drop for HelperPositions<P> {
    fn drop(&mut self) {
        let now = Instant::now();
        let plugins = self.plugins.upgrade();
        for reader in &mut self.readers {
            reader.stop_reading(now);
            if let Some(plugins) = &plugins {
                plugins.set_delivering(&reader.id, reader.generation, false);
            }
        }
    }
}

impl PositionPlugins for Inner {
    fn position_helpers(&self) -> Vec<PositionHelper> {
        self.positional_plugins()
    }

    fn set_delivering(&self, id: &str, generation: u64, delivering: bool) {
        Inner::set_delivering(self, id, generation, delivering);
    }

    /// A Mumble plugin's own prefix, else its name (FR-19.49).
    const CONTEXT_PREFIX: ContextPrefix =
        |name, reported| reported.unwrap_or_else(|| name.to_owned()).into_bytes();
}

impl MumblePluginManager {
    /// The installed Mumble plugins as a position source, for `Engine::set_position_sources`
    /// after the game plugins.
    pub fn position_source(&self) -> Box<dyn PositionSource> {
        Box::new(HelperPositions::new(Arc::downgrade(&self.inner)))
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

    /// A real helper process, started from a system program that ends at once.
    #[cfg(unix)]
    mod stopped_helper {
        use super::*;

        use std::sync::Mutex;

        use mumcord_mumble_plugins::protocol::{ApiError, ApiRequest, ApiResponse};
        use mumcord_mumble_plugins::supervisor::{
            HelperConfig, Outcome, PluginHandler, PluginInfo,
        };

        /// Reports when the helper has ended.
        struct Ended(Mutex<std::sync::mpsc::Sender<()>>);

        impl PluginHandler for Ended {
            fn started(&self, _info: &PluginInfo) {}
            fn api_request(&self, _request: ApiRequest) -> ApiResponse {
                ApiResponse::Error(ApiError::Generic)
            }
            fn log(&self, _line: &str) {}
            fn exited(&self, _outcome: &Outcome) {
                let _ = self.0.lock().expect("lock").send(());
            }
        }

        /// One helper, and what the source reported about it.
        struct Plugins {
            process: Arc<PluginProcess>,
            delivering: Mutex<Vec<bool>>,
        }

        impl PositionPlugins for Plugins {
            fn position_helpers(&self) -> Vec<PositionHelper> {
                vec![PositionHelper {
                    id: "radio".into(),
                    generation: 1,
                    name: "Radio".into(),
                    process: self.process.clone(),
                }]
            }

            fn set_delivering(&self, id: &str, generation: u64, delivering: bool) {
                assert_eq!((id, generation), ("radio", 1));
                self.delivering.lock().expect("lock").push(delivering);
            }

            const CONTEXT_PREFIX: ContextPrefix = Inner::CONTEXT_PREFIX;
        }

        /// A helper that has already ended, so the plugin takes no calls.
        fn stopped_plugins() -> Arc<Plugins> {
            let config =
                HelperConfig::new("/usr/bin/true".into(), "/nonexistent/libradio.so".into(), 1);
            let (ended, exited) = std::sync::mpsc::channel();
            let process = PluginProcess::start(config, Arc::new(Ended(Mutex::new(ended))))
                .expect("start the helper");
            exited
                .recv_timeout(Duration::from_secs(20))
                .expect("the helper ends");
            Arc::new(Plugins {
                process: Arc::new(process),
                delivering: Mutex::default(),
            })
        }

        #[test]
        fn a_plugin_that_takes_no_calls_delivers_nothing() {
            let plugins = stopped_plugins();
            let mut source = HelperPositions::new(Arc::downgrade(&plugins));
            let now = Instant::now();
            assert!(source.fetch(now).is_none());
            assert!(matches!(source.readers[0].step, Step::Failed));
            // A failed plugin is not asked again.
            assert!(source.fetch(now + SEARCH_INTERVAL).is_none());
            assert!(matches!(source.readers[0].step, Step::Failed));
            assert_eq!(*plugins.delivering.lock().expect("lock"), [false, false]);
        }

        #[test]
        fn a_source_whose_plugins_are_gone_forgets_its_readers() {
            let plugins = stopped_plugins();
            let mut source = HelperPositions::new(Arc::downgrade(&plugins));
            assert!(source.fetch(Instant::now()).is_none());
            assert_eq!(source.readers.len(), 1);
            drop(plugins);
            assert!(source.fetch(Instant::now()).is_none());
            assert!(source.readers.is_empty());
        }
    }
}
