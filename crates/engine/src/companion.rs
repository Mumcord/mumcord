//! Store access for the companion update notice (spec 18): the cached latest releases of
//! Mumbot and Mumpeer and the dismissals per server. Deciding what to show happens in the app
//! next to its own update check; nothing here talks to a server.

use std::collections::HashMap;

use mumcord_store::{Companion, CompanionCache};

use crate::session::{Engine, lock, store_error};
use crate::{EngineResult, ServerId};

impl Engine {
    /// What is remembered about checking `companion`, if a check was ever attempted.
    pub fn companion_cache(&self, companion: Companion) -> EngineResult<Option<CompanionCache>> {
        lock(&self.store_handle())
            .companion_cache(companion)
            .map_err(store_error)
    }

    pub fn set_companion_cache(
        &self,
        companion: Companion,
        cache: &CompanionCache,
    ) -> EngineResult<()> {
        lock(&self.store_handle())
            .set_companion_cache(companion, cache)
            .map_err(store_error)
    }

    /// Deletes the cached releases: update checks were turned off (FR-18.25).
    pub fn clear_companion_cache(&self) -> EngineResult<()> {
        lock(&self.store_handle())
            .clear_companion_cache()
            .map_err(store_error)
    }

    /// The latest version dismissed per companion on `server_id` (FR-18.14).
    pub fn companion_dismissals(
        &self,
        server_id: ServerId,
    ) -> EngineResult<HashMap<Companion, String>> {
        lock(&self.store_handle())
            .companion_dismissals(server_id)
            .map_err(store_error)
    }

    pub fn dismiss_companion(
        &self,
        server_id: ServerId,
        companion: Companion,
        version: &str,
    ) -> EngineResult<()> {
        lock(&self.store_handle())
            .dismiss_companion(server_id, companion, version)
            .map_err(store_error)
    }
}
