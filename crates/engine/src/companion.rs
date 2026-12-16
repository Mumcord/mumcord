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

#[cfg(test)]
mod tests {
    use mumcord_store::{Companion, CompanionCache};

    use crate::{Engine, PasswordChange, SecretStore, ServerFields};

    #[tokio::test]
    async fn the_cache_and_the_dismissals_are_kept_until_cleared() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (engine, _events) = Engine::new(
            dir.path(),
            SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        assert_eq!(
            engine.companion_cache(Companion::Mumbot).expect("read"),
            None
        );
        let cache = CompanionCache {
            release: None,
            last_attempt_at: Some(5),
        };
        engine
            .set_companion_cache(Companion::Mumbot, &cache)
            .expect("store");
        assert_eq!(
            engine.companion_cache(Companion::Mumbot).expect("read"),
            Some(cache)
        );
        assert_eq!(
            engine.companion_cache(Companion::Mumpeer).expect("read"),
            None
        );
        engine.clear_companion_cache().expect("clear");
        assert_eq!(
            engine.companion_cache(Companion::Mumbot).expect("read"),
            None
        );

        let server = engine
            .server_add(ServerFields {
                label: "Home".into(),
                address: "127.0.0.1".into(),
                port: 64738,
                username: "Me".into(),
                password: PasswordChange::Keep,
            })
            .await
            .expect("server")
            .id;
        assert!(
            engine
                .companion_dismissals(server)
                .expect("read")
                .is_empty()
        );
        engine
            .dismiss_companion(server, Companion::Mumpeer, "1.2.0")
            .expect("dismiss");
        let dismissed = engine.companion_dismissals(server).expect("read");
        assert_eq!(
            dismissed.get(&Companion::Mumpeer).map(String::as_str),
            Some("1.2.0")
        );
        assert_eq!(dismissed.len(), 1);
    }
}
