//! "Audio access" of Mumble plugins (spec 19, phase C, FR-19.51a … FR-19.51e).
//!
//! While a plugin runs with the switch on, Mumcord creates its shared audio file
//! (`mumcord_mumble_plugins::audio`), names it to the plugin's helper and puts it into the
//! [`AudioHub`](mumcord_mumble_plugins::audio::AudioHub) the capture and playback threads read.
//! A watcher looks at the counters every [`CHECK`]: a plugin that misses its budget too often or
//! stops answering gets the switch turned off, is told so with `mumble_deactivateFeatures` and
//! keeps running otherwise (FR-19.51b). The audio threads never wait for any of this; they pass
//! audio on unchanged whenever a plugin is not ready.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mumcord_mumble_plugins::abi;
use mumcord_mumble_plugins::audio::{
    AudioBridge, MISS_LIMIT, MISS_WINDOW, SILENCE_FRAMES, SILENCE_LIMIT,
};
use mumcord_mumble_plugins::protocol::{CallResult, PluginCall};
use mumcord_mumble_plugins::supervisor::PluginProcess;
use mumcord_store::MumblePluginProblem;

use super::{Inner, MumblePluginPermission, Phase};
use crate::session::lock;

/// How often the counters of a running plugin's audio are checked.
const CHECK: Duration = Duration::from_millis(250);
/// How long the helper may take to map the shared file.
const START_WAIT: Duration = Duration::from_secs(5);

// The audio threads count silence in 10 ms frames.
const _: () = assert!(SILENCE_FRAMES as u128 * 10 == SILENCE_LIMIT.as_millis());

/// The rules of FR-19.51b over the counters of one plugin.
#[derive(Debug, Default)]
pub(super) struct Budget {
    /// Miss counts as they were seen, oldest first, for the last [`MISS_WINDOW`].
    seen: VecDeque<(Instant, u64)>,
}

impl Budget {
    /// Whether the plugin is too slow by now: more than [`MISS_LIMIT`] misses within
    /// [`MISS_WINDOW`], or no answer for [`SILENCE_LIMIT`].
    pub(super) fn too_slow(&mut self, now: Instant, misses: u64, stalled_frames: u32) -> bool {
        if stalled_frames >= SILENCE_FRAMES {
            return true;
        }
        while self
            .seen
            .front()
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) > MISS_WINDOW)
        {
            self.seen.pop_front();
        }
        self.seen.push_back((now, misses));
        let oldest = self.seen.front().map_or(misses, |(_, count)| *count);
        misses.saturating_sub(oldest) > MISS_LIMIT
    }
}

impl Inner {
    /// Starts the audio callbacks of a running plugin whose "Audio access" is on, and watches
    /// its budget for as long as they run.
    pub(super) fn watch_audio(self: &Arc<Self>, id: &str, generation: u64) {
        let inner = Arc::downgrade(self);
        let id = id.to_owned();
        self.rt.spawn(async move {
            let Some(bridge) = start_audio(&inner, &id, generation).await else {
                return;
            };
            let mut budget = Budget::default();
            loop {
                tokio::time::sleep(CHECK).await;
                let Some(manager) = inner.upgrade() else {
                    return;
                };
                manager.audio.sweep();
                if !manager.audio_runs(&id, generation, &bridge) {
                    return;
                }
                let stats = bridge.stats();
                if budget.too_slow(Instant::now(), stats.misses(), stats.stalled_frames()) {
                    manager.audio_too_slow(&id, generation, &bridge);
                    return;
                }
            }
        });
    }

    fn audio_runs(&self, id: &str, generation: u64, bridge: &Arc<AudioBridge>) -> bool {
        lock(&self.state).slots.get(id).is_some_and(|slot| {
            slot.generation == generation
                && slot.audio.as_ref().is_some_and(|b| Arc::ptr_eq(b, bridge))
        })
    }

    /// Takes the plugin's audio out of use, if it runs; with `tell`, the plugin learns that
    /// its audio feature is off (FR-19.28).
    pub(super) fn end_audio(&self, id: &str, tell: bool) {
        let (bridge, process) = {
            let mut state = lock(&self.state);
            let Some(slot) = state.slots.get_mut(id) else {
                return;
            };
            (slot.audio.take(), slot.process.clone())
        };
        if let Some(bridge) = bridge {
            self.stop_bridge(&bridge, process.as_deref(), tell);
        }
    }

    /// The audio threads let go with their next frame; the helper stops calling the plugin.
    pub(super) fn stop_bridge(
        &self,
        bridge: &Arc<AudioBridge>,
        process: Option<&PluginProcess>,
        tell: bool,
    ) {
        bridge.deactivate();
        self.audio.remove(bridge);
        if let Some(process) = process {
            if tell {
                process.deactivate_features(abi::FEATURE_AUDIO);
            }
            // No answer is awaited; a helper that does not stop is ended by its supervisor.
            let _ = process.call_with_result(PluginCall::StopAudio);
        }
    }

    /// FR-19.51b: turns "Audio access" off for a plugin that was too slow, in the store too,
    /// and shows why.
    fn audio_too_slow(&self, id: &str, generation: u64, bridge: &Arc<AudioBridge>) {
        let process = {
            let mut state = lock(&self.state);
            let Some(slot) = state.slots.get_mut(id).filter(|slot| {
                slot.generation == generation
                    && slot.audio.as_ref().is_some_and(|b| Arc::ptr_eq(b, bridge))
            }) else {
                return;
            };
            slot.audio = None;
            slot.permissions.set(MumblePluginPermission::Audio, false);
            slot.process.clone()
        };
        self.stop_bridge(bridge, process.as_deref(), true);
        let stored = (|| {
            let store = self.store();
            let Some(record) = store.mumble_plugin(id)? else {
                return Ok(());
            };
            let mut switches = record.permissions();
            switches.audio = false;
            store.set_mumble_plugin_permissions(id, &switches)?;
            store.set_mumble_plugin_last_problem(id, Some(MumblePluginProblem::AudioTooSlow))?;
            Ok::<_, mumcord_store::Error>(())
        })();
        if let Err(error) = stored {
            tracing::error!(plugin = %id, %error, "storing that a Mumble plugin's audio is off failed");
        }
        let stats = bridge.stats();
        tracing::warn!(
            plugin = %id,
            misses = stats.misses(),
            frames = stats.frames(),
            stalled_frames = stats.stalled_frames(),
            "Mumble plugin too slow for audio; audio access turned off"
        );
        self.notify();
    }
}

/// Creates the shared file, has the helper map it and puts it into use. `None` if the switch
/// is off, the plugin stopped or has no audio callback, or the file could not be set up.
async fn start_audio(
    inner: &std::sync::Weak<Inner>,
    id: &str,
    generation: u64,
) -> Option<Arc<AudioBridge>> {
    let manager = inner.upgrade()?;
    let bridge = match tokio::task::spawn_blocking(AudioBridge::create).await {
        Ok(Ok(bridge)) => Arc::new(bridge),
        Ok(Err(error)) => {
            tracing::error!(plugin = %id, error = ?error.kind(), "no shared audio file for a Mumble plugin");
            return None;
        }
        Err(_) => return None,
    };
    // Claimed before the helper is asked, so a second start for the same plugin gives way.
    let process = {
        let mut state = lock(&manager.state);
        let slot = state.slots.get_mut(id).filter(|slot| {
            slot.generation == generation
                && slot.phase == Phase::Running
                && slot.audio.is_none()
                && slot.permissions.get(MumblePluginPermission::Audio)
        })?;
        slot.audio = Some(bridge.clone());
        slot.process.clone()?
    };
    let path = bridge.path()?;
    let asked = {
        let process = process.clone();
        tokio::task::spawn_blocking(move || {
            process
                .call_with_result(PluginCall::StartAudio { path, file: None })
                .and_then(|answer| answer.recv_timeout(START_WAIT).ok().flatten())
        })
        .await
    };
    bridge.remove_file();
    let lanes = match asked {
        Ok(Some(CallResult::Audio { lanes })) => lanes,
        _ => 0,
    };
    let current = manager.audio_runs(id, generation, &bridge);
    if lanes == 0 || !current {
        if lanes == 0 {
            tracing::info!(plugin = %id, "Mumble plugin serves no audio callback");
        }
        if current {
            manager.end_audio(id, false);
        } else {
            manager.stop_bridge(&bridge, Some(&process), false);
        }
        return None;
    }
    bridge.activate(lanes);
    if !manager.audio.add(bridge.clone()) {
        tracing::warn!(plugin = %id, "too many Mumble plugins with audio access at once");
        manager.end_audio(id, false);
        return None;
    }
    tracing::info!(plugin = %id, lanes, "Mumble plugin audio running");
    Some(bridge)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn more_than_fifty_misses_in_ten_seconds_are_too_slow() {
        let start = Instant::now();
        let mut budget = Budget::default();
        // A miss every 250 ms stays far below the limit for a long time.
        for i in 0..200_u64 {
            let at = start + Duration::from_millis(250 * i);
            assert!(!budget.too_slow(at, i, 0), "at check {i}");
        }
        // 51 misses within a second are too many.
        let at = start + Duration::from_millis(250 * 200);
        assert!(budget.too_slow(at + Duration::from_secs(1), 199 + 51, 0));
    }

    #[test]
    fn misses_older_than_the_window_do_not_count() {
        let start = Instant::now();
        let mut budget = Budget::default();
        assert!(!budget.too_slow(start, 0, 0));
        assert!(!budget.too_slow(start + Duration::from_secs(5), 50, 0));
        // 50 more after the first ones left the window: 50 within ten seconds, not more.
        assert!(!budget.too_slow(start + Duration::from_secs(11), 100, 0));
        assert!(budget.too_slow(start + Duration::from_secs(12), 101, 0));
    }

    #[test]
    fn a_second_without_an_answer_is_too_slow() {
        let mut budget = Budget::default();
        assert!(!budget.too_slow(Instant::now(), 0, SILENCE_FRAMES - 1));
        assert!(budget.too_slow(Instant::now(), 0, SILENCE_FRAMES));
    }
}
