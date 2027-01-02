//! Sound packs and own sounds in the engine API (#1113, FR-1.27b): the commands of the
//! Notifications page. The library does the file work; this keeps the settings in step and
//! plays the previews. File reading and decoding run on the blocking pool, never on the audio
//! thread.

use std::path::PathBuf;
use std::sync::Arc;

use mumcord_store::{CustomSound, NotifyEvent, SoundSettings};

use super::{Engine, EngineError, EngineResult, lock, store_error};
use crate::sound_packs::{CustomReport, LibraryError, PackInfo, PackReport, SoundLibrary};

fn library_error(error: LibraryError) -> EngineError {
    match error {
        LibraryError::NothingPending | LibraryError::BuiltIn | LibraryError::NotFound => {
            EngineError::invalid(error.to_string())
        }
        LibraryError::NoDataFolder | LibraryError::Io(_) => {
            EngineError::internal(error.to_string())
        }
    }
}

impl Engine {
    fn sound_library(&self) -> Arc<SoundLibrary> {
        Arc::clone(self.inner.events.sounds().library())
    }

    /// Runs `f` with the library on the blocking pool.
    async fn with_library<T: Send + 'static>(
        &self,
        f: impl FnOnce(&SoundLibrary) -> T + Send + 'static,
    ) -> EngineResult<T> {
        let library = self.sound_library();
        self.inner
            .rt
            .spawn_blocking(move || f(&library))
            .await
            .map_err(|e| EngineError::internal(e.to_string()))
    }

    /// Changes the stored sound settings with `change`.
    fn change_sounds(&self, change: impl FnOnce(&mut SoundSettings)) -> EngineResult<()> {
        let store = lock(&self.inner.store);
        let mut settings = store.settings().map_err(store_error)?;
        change(&mut settings.sounds);
        store.save_settings(&settings).map_err(store_error)
    }

    /// The bundled and imported packs.
    pub async fn sound_packs(&self) -> EngineResult<Vec<PackInfo>> {
        self.with_library(SoundLibrary::packs).await
    }

    /// Reads a pack file for the import dialog.
    pub async fn sound_pack_inspect(&self, path: PathBuf) -> EngineResult<PackReport> {
        self.with_library(move |library| library.inspect_pack(&path))
            .await
    }

    /// Plays sound `name` of the pack in the import dialog.
    pub fn sound_pack_preview_pending(&self, name: &str) {
        if let Some(samples) = self.sound_library().pending_pack_sound(name) {
            self.inner.events.sounds().preview_samples(&samples);
        }
    }

    /// Installs the pack of the import dialog and chooses it. Returns its id.
    pub async fn sound_pack_install(&self) -> EngineResult<String> {
        let id = self
            .with_library(SoundLibrary::install_pending)
            .await?
            .map_err(library_error)?;
        let chosen = id.clone();
        self.change_sounds(move |sounds| {
            // A pack cannot fill its own gaps, and its new version may have some.
            if sounds.fallback_pack.as_ref() == Some(&chosen) {
                sounds.fallback_pack = None;
            }
            sounds.pack = Some(chosen);
        })?;
        Ok(id)
    }

    /// Removes an imported pack; if it was in use, its fallback plays from now on.
    pub async fn sound_pack_remove(&self, id: String) -> EngineResult<()> {
        let removed = id.clone();
        self.with_library(move |library| library.remove(&removed))
            .await?
            .map_err(library_error)?;
        self.change_sounds(|sounds| {
            if sounds.fallback_pack.as_deref() == Some(id.as_str()) {
                sounds.fallback_pack = None;
            }
            if sounds.pack.as_deref() == Some(id.as_str()) {
                sounds.pack = sounds.fallback_pack.take();
            }
        })
    }

    /// The ▶ preview of a pack card.
    pub fn preview_sound_pack(&self, id: &str) {
        if let Some(samples) = self.sound_library().pack_preview(id) {
            self.inner.events.sounds().preview_samples(&samples);
        }
    }

    /// Reads a file for the replace dialog.
    pub async fn custom_sound_inspect(&self, path: PathBuf) -> EngineResult<CustomReport> {
        self.with_library(move |library| library.inspect_custom(&path))
            .await
    }

    /// Plays the file of the replace dialog with the trim.
    pub fn custom_sound_preview(&self, trim_db: i8) {
        if let Some(samples) = self.sound_library().pending_custom_sound(trim_db) {
            self.inner.events.sounds().preview_samples(&samples);
        }
    }

    /// Makes the file of the replace dialog the own sound of `event`.
    pub async fn custom_sound_save(&self, event: NotifyEvent, trim_db: i8) -> EngineResult<()> {
        let trim_db = trim_db.clamp(
            mumcord_store::MIN_CUSTOM_SOUND_TRIM_DB,
            mumcord_store::MAX_CUSTOM_SOUND_TRIM_DB,
        );
        let file_name = self
            .with_library(move |library| library.save_custom(event, trim_db))
            .await?
            .map_err(library_error)?;
        self.change_sounds(|sounds| {
            sounds.custom.retain(|c| c.event != event);
            sounds.custom.push(CustomSound {
                event,
                file_name,
                trim_db,
            });
        })
    }

    /// Removes the own sounds of `events` (one row's "Reset", or "Reset all").
    pub async fn custom_sound_reset(&self, events: Vec<NotifyEvent>) -> EngineResult<()> {
        let reset = events.clone();
        self.with_library(move |library| {
            reset
                .into_iter()
                .try_for_each(|event| library.reset_custom(event))
        })
        .await?
        .map_err(library_error)?;
        self.change_sounds(|sounds| sounds.custom.retain(|c| !events.contains(&c.event)))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::sound_packs::decode::tests::wav;
    use crate::sound_packs::pack::tests::{MANIFEST_JSON, zip_of};
    use mumcord_store::SoundTheme;

    #[tokio::test(flavor = "multi_thread")]
    async fn import_choose_remove_and_own_sounds_keep_the_settings_in_step() {
        let (dir, engine) = super::super::local::tests::engine().await;
        assert_eq!(engine.sound_packs().await.unwrap().len(), 4);

        let path = dir.path().join("test.mcsounds");
        std::fs::write(
            &path,
            zip_of(&[
                ("manifest.json", MANIFEST_JSON.into()),
                ("message.wav", wav(200, 48_000, 0.05)),
            ]),
        )
        .unwrap();
        assert!(matches!(
            engine.sound_pack_inspect(path).await.unwrap(),
            PackReport::Ok { .. }
        ));
        engine.sound_pack_preview_pending("message");
        let id = engine.sound_pack_install().await.unwrap();
        assert_eq!(
            engine.settings().unwrap().sounds.pack.as_deref(),
            Some(id.as_str())
        );
        engine.preview_sound_pack(&id);
        assert!(engine.sound_pack_install().await.is_err());

        // The UI's settings round trip keeps the pack but never the own sounds.
        let picked = dir.path().join("pling.wav");
        std::fs::write(&picked, wav(300, 48_000, 0.05)).unwrap();
        let report = engine.custom_sound_inspect(picked).await.unwrap();
        assert_eq!(report.problem, None);
        engine.custom_sound_preview(-3);
        engine
            .custom_sound_save(NotifyEvent::ChannelJoins, 40)
            .await
            .unwrap();
        let mut stale = engine.settings().unwrap();
        let own = stale.sounds.custom(NotifyEvent::ChannelJoins).unwrap();
        assert_eq!(own.file_name, "pling.wav");
        assert_eq!(own.trim_db, mumcord_store::MAX_CUSTOM_SOUND_TRIM_DB);
        stale.sounds.custom.clear();
        stale.sounds.theme = SoundTheme::Rich;
        let saved = engine.update_settings(stale).await.unwrap();
        assert_eq!(saved.sounds.custom.len(), 1);
        assert_eq!(engine.settings().unwrap().sounds.custom.len(), 1);

        engine
            .custom_sound_reset(vec![NotifyEvent::ChannelJoins, NotifyEvent::Message])
            .await
            .unwrap();
        assert!(engine.settings().unwrap().sounds.custom.is_empty());

        assert!(engine.sound_pack_remove("calm".into()).await.is_err());
        let mut with_fallback = engine.settings().unwrap();
        with_fallback.sounds.fallback_pack = Some("calm".into());
        engine.update_settings(with_fallback).await.unwrap();
        engine.sound_pack_remove(id).await.unwrap();
        let after = engine.settings().unwrap().sounds;
        assert_eq!(after.pack.as_deref(), Some("calm"), "its fallback plays on");
        assert_eq!(after.fallback_pack, None);
        assert_eq!(after.theme, SoundTheme::Rich);
        assert_eq!(engine.sound_packs().await.unwrap().len(), 4);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_fallback_pack_that_is_replaced_or_removed_is_no_longer_the_fallback() {
        let (dir, engine) = super::super::local::tests::engine().await;
        let path = dir.path().join("test.mcsounds");
        let pack = zip_of(&[
            ("manifest.json", MANIFEST_JSON.into()),
            ("message.wav", wav(200, 48_000, 0.05)),
        ]);
        std::fs::write(&path, pack).unwrap();
        engine.sound_pack_inspect(path.clone()).await.unwrap();
        let id = engine.sound_pack_install().await.unwrap();
        let use_as_fallback = || {
            engine.change_sounds(|sounds| {
                sounds.pack = Some("heeey".into());
                sounds.fallback_pack = Some(id.clone());
            })
        };

        use_as_fallback().unwrap();
        engine.sound_pack_inspect(path).await.unwrap();
        engine.sound_pack_install().await.unwrap();
        let sounds = engine.settings().unwrap().sounds;
        assert_eq!(sounds.pack.as_deref(), Some(id.as_str()));
        assert_eq!(sounds.fallback_pack, None);

        use_as_fallback().unwrap();
        engine.sound_pack_remove(id.clone()).await.unwrap();
        let sounds = engine.settings().unwrap().sounds;
        assert_eq!(sounds.pack.as_deref(), Some("heeey"));
        assert_eq!(sounds.fallback_pack, None);
    }

    #[test]
    fn library_errors_map_to_invalid_or_internal() {
        assert_eq!(
            library_error(LibraryError::BuiltIn).kind,
            super::super::ErrorKind::InvalidInput
        );
        assert_eq!(
            library_error(LibraryError::NoDataFolder).kind,
            super::super::ErrorKind::Internal
        );
    }
}
