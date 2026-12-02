//! Applies the state machine to the slots of the engine: every step runs under the `core`
//! lock and only while the caller's generation is still the slot's.

use std::sync::Arc;

use mumcord_store::ServerId;

use super::{Machine, Step};
use crate::session::{ConnState, Core, EngineError, EngineEvent, Inner, lock};

impl Inner {
    /// Reports a server's state (`Disconnected` once it left its slot) and closes the audio
    /// devices when nothing needs them any more.
    pub(crate) fn emit_state(
        &self,
        core: &mut Core,
        server_id: ServerId,
        error: Option<EngineError>,
    ) {
        let state = core
            .slots
            .get(&server_id)
            .map_or(ConnState::Disconnected { error }, |slot| {
                slot.machine.state().clone()
            });
        self.release_audio_if_idle(core);
        self.events
            .for_server(server_id)
            .emit(EngineEvent::StateChanged(state));
    }

    /// Runs a state transition if `generation` is still the slot's and reports the new state.
    pub(crate) fn transition<R>(
        &self,
        server_id: ServerId,
        generation: u64,
        f: impl FnOnce(&mut Core) -> R,
    ) -> Option<R> {
        let mut core = lock(&self.core);
        if core.slots.get(&server_id)?.generation != generation {
            return None;
        }
        let result = f(&mut core);
        self.emit_state(&mut core, server_id, None);
        Some(result)
    }

    /// Runs a machine step if `generation` is still the slot's; giving up ends the slot.
    pub(crate) fn step(
        self: &Arc<Self>,
        server_id: ServerId,
        generation: u64,
        f: impl FnOnce(&mut Machine) -> Step,
    ) -> Option<Step> {
        let mut core = lock(&self.core);
        let slot = core
            .slots
            .get_mut(&server_id)
            .filter(|slot| slot.generation == generation)?;
        let step = f(&mut slot.machine);
        match step {
            Step::Retry(_) => self.emit_state(&mut core, server_id, None),
            // Gave up: voice ended without the app quitting.
            Step::Stop => {
                let error = match slot.machine.state() {
                    ConnState::Disconnected { error } => error.clone(),
                    _ => None,
                };
                self.end_slot(&mut core, server_id, error);
            }
        }
        Some(step)
    }

    /// The connection ended for good (kicked, banned or closed on request).
    pub(crate) fn finish(
        self: &Arc<Self>,
        server_id: ServerId,
        generation: u64,
        error: Option<EngineError>,
    ) {
        let mut core = lock(&self.core);
        if core
            .slots
            .get(&server_id)
            .is_some_and(|slot| slot.generation == generation)
        {
            self.end_slot(&mut core, server_id, error);
        }
    }
}
