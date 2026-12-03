//! Game plugins as a position source, on the path installed Mumble plugins use (FR-19.93).

use std::sync::Arc;

use crate::mumble_plugins::positional::{
    ContextPrefix, HelperPositions, PositionHelper, PositionPlugins,
};
use crate::session::lock;

use super::{Inner, Phase};

pub(super) fn source(inner: &Arc<Inner>) -> HelperPositions<Inner> {
    HelperPositions::new(Arc::downgrade(inner))
}

impl PositionPlugins for Inner {
    /// The running plugins in the order they were turned on; probes only report their name.
    fn position_helpers(&self) -> Vec<PositionHelper> {
        let state = lock(&self.state);
        state
            .enabled
            .iter()
            .filter_map(|id| {
                let slot = state.slots.get(id)?;
                if slot.phase != Phase::Running || slot.probe {
                    return None;
                }
                let process = slot.process.clone()?;
                let reported = process.info()?.name;
                Some(PositionHelper {
                    name: if reported.is_empty() {
                        id.clone()
                    } else {
                        reported
                    },
                    id: id.clone(),
                    generation: slot.generation,
                    process,
                })
            })
            .collect()
    }

    fn set_delivering(&self, id: &str, generation: u64, delivering: bool) {
        let changed = {
            let mut state = lock(&self.state);
            match state.slots.get_mut(id) {
                Some(slot) if slot.generation == generation && slot.delivering != delivering => {
                    slot.delivering = delivering;
                    true
                }
                _ => false,
            }
        };
        if changed {
            tracing::info!(plugin = %id, delivering, "Game plugin positional data");
            self.notify();
        }
    }

    /// The plugin's name and a NUL byte, as the official client prefixes a game plugin's
    /// context: only players with the same plugin and context hear each other in 3D.
    const CONTEXT_PREFIX: ContextPrefix = |name, _reported| {
        let mut prefix = name.as_bytes().to_vec();
        prefix.push(0);
        prefix
    };
}
