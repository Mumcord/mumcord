//! Identities (client certificates): listing, creating, importing, exporting and the transfer
//! to another device (FR-1.2, 1.3). Secure-storage calls block, so they run on the blocking pool.

use std::path::PathBuf;
use std::sync::Arc;

use mumcord_store::transfer::{ImportReport, TransferPayload};
use mumcord_store::{Identity, IdentityId, IdentityRecord, NewIdentity, SecretStore, ServerId};

use super::now_ms;
use crate::session::IdentityView;
use crate::session::{Engine, EngineError, EngineResult, ErrorKind, lock, store_error};

fn identity_view(record: IdentityRecord, server_ids: Vec<ServerId>) -> IdentityView {
    IdentityView {
        id: record.id,
        label: record.label,
        name: record.cert_name,
        cert_hash: record.cert_hash,
        added_at: record.added_at,
        is_default: record.is_default,
        server_ids,
    }
}

/// The identity registry entry `id` with the servers that use it directly.
fn identity_view_by_id(
    store: &mumcord_store::Store,
    id: IdentityId,
) -> mumcord_store::Result<Option<IdentityView>> {
    let Some(record) = store.identity(id)? else {
        return Ok(None);
    };
    let server_ids = store.identity_servers(id)?;
    Ok(Some(identity_view(record, server_ids)))
}

/// Moves the single identity of older versions into the identity list (issue #148): it becomes
/// "Default" and every server keeps connecting with it, because servers without their own
/// identity use the default. Runs at every start and does nothing once the list exists.
///
/// The new keychain items are written before the old ones are removed, so a failure at any
/// point leaves a state the next start can retry from.
pub(crate) fn bootstrap_identities(store: &mumcord_store::Store, secrets: &SecretStore) {
    let existing = match store.identities() {
        Ok(identities) => identities,
        Err(e) => {
            tracing::warn!(error = %e, "reading the identity list failed");
            return;
        }
    };
    let legacy = match secrets.legacy_identity() {
        Ok(legacy) => legacy,
        Err(e) => {
            tracing::warn!(error = %e, "the identity of an older version is not readable");
            return;
        }
    };
    let Some(identity) = legacy else {
        return;
    };
    if let Some(record) = existing
        .iter()
        .find(|record| record.cert_hash == identity.cert_hash())
    {
        // The list was already migrated; an earlier start only failed to remove the old items.
        tracing::info!(
            identity = record.id,
            "removing the identity items of an older version"
        );
        if let Err(e) = secrets.delete_legacy_identity() {
            tracing::warn!(error = %e, "removing the identity items of an older version failed");
        }
        return;
    }
    if !existing.is_empty() {
        tracing::warn!("an identity of an older version does not belong to any entry in the list");
        return;
    }
    let added = store.add_identity(&NewIdentity::new(
        "Default",
        identity.name(),
        &identity.cert_hash(),
        now_ms(),
    ));
    let record = match added {
        Ok(record) => record,
        Err(e) => {
            tracing::warn!(error = %e, "migrating the identity failed");
            return;
        }
    };
    if let Err(e) = secrets.save_identity(record.id, &identity) {
        tracing::warn!(error = %e, "storing the migrated identity failed");
        if let Err(undo) = store.discard_identity(record.id) {
            tracing::warn!(error = %undo, "undoing the migrated identity failed");
        }
        return;
    }
    if let Err(e) = secrets.delete_legacy_identity() {
        tracing::warn!(error = %e, "removing the identity items of an older version failed");
    }
    tracing::info!(
        identity = record.id,
        "the single identity became the default identity"
    );
}

/// Undoes an identity whose key material could not be stored, so the list never shows an
/// identity that cannot connect.
fn discard(store: &Arc<std::sync::Mutex<mumcord_store::Store>>, id: IdentityId) {
    if let Err(e) = lock(store).discard_identity(id) {
        tracing::warn!(error = %e, "undoing an identity without key material failed");
    }
}

impl Engine {
    /// The default identity, or `None` before the wizard created one.
    pub async fn identity(&self) -> EngineResult<Option<IdentityView>> {
        let store = self.inner.store.clone();
        self.blocking(move |_| {
            let store = lock(&store);
            match store.default_identity()? {
                Some(record) => Ok(Some(identity_view(
                    record.clone(),
                    store.identity_servers(record.id)?,
                ))),
                None => Ok(None),
            }
        })
        .await
    }

    /// Every identity: the default first, then by the date it was added (issue #148).
    pub async fn identity_list(&self) -> EngineResult<Vec<IdentityView>> {
        let store = self.inner.store.clone();
        self.blocking(move |_| {
            let store = lock(&store);
            store
                .identities()?
                .into_iter()
                .map(|record| {
                    let server_ids = store.identity_servers(record.id)?;
                    Ok(identity_view(record, server_ids))
                })
                .collect()
        })
        .await
    }

    /// Creates a new self-signed identity and stores it in secure storage (FR-1.2). The first
    /// identity becomes the default; the label defaults to the certificate name.
    pub async fn identity_create(
        &self,
        name: String,
        label: Option<String>,
    ) -> EngineResult<IdentityView> {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return Err(EngineError::invalid("name is empty"));
        }
        let store = self.inner.store.clone();
        let record = self
            .blocking(move |secrets| {
                let identity = Identity::generate(&name)?;
                let label = label.as_deref().unwrap_or(&name);
                let record = lock(&store).add_identity(&NewIdentity::new(
                    label,
                    identity.name(),
                    &identity.cert_hash(),
                    now_ms(),
                ))?;
                if let Err(e) = secrets.save_identity(record.id, &identity) {
                    discard(&store, record.id);
                    return Err(e);
                }
                Ok(record)
            })
            .await?;
        tracing::info!(identity = record.id, "identity created");
        Ok(identity_view(record, Vec::new()))
    }

    /// Imports a PKCS#12 file as an additional identity (FR-1.3, issue #148). A certificate
    /// that is already in the list is refused.
    pub async fn identity_import(
        &self,
        path: PathBuf,
        password: Option<String>,
        label: Option<String>,
    ) -> EngineResult<IdentityView> {
        let data = tokio::fs::read(&path).await.map_err(|e| {
            EngineError::new(ErrorKind::Io, format!("reading the file failed: {e}"))
        })?;
        // AC-3.3: the label defaults to the certificate's common name, and to the file name when
        // the certificate has none (a label the person typed always wins).
        let file_fallback = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_default();
        self.identity_import_data(data, password, label, &file_fallback)
            .await
    }

    /// [`Self::identity_import`] from the file's bytes, for apps that get a picked file as bytes
    /// and keep no temporary copy (the phone apps). Without a common name in the certificate
    /// and without a typed label, the identity is named after the certificate's other fields.
    /// A wrong password is [`ErrorKind::WrongPassword`], data that holds no identity
    /// [`ErrorKind::InvalidInput`].
    pub async fn identity_import_bytes(
        &self,
        data: Vec<u8>,
        password: Option<String>,
        label: Option<String>,
    ) -> EngineResult<IdentityView> {
        self.identity_import_data(data, password, label, "").await
    }

    /// Imports PKCS#12 data as an additional identity; shared by the file import and the
    /// import from the official client (issue #66). `fallback` is the label to use when the
    /// certificate carries no common name.
    pub(crate) async fn identity_import_data(
        &self,
        data: Vec<u8>,
        password: Option<String>,
        label: Option<String>,
        fallback: &str,
    ) -> EngineResult<IdentityView> {
        let fallback = fallback.to_string();
        let store = self.inner.store.clone();
        let record = self
            .blocking(move |secrets| {
                let identity = Identity::from_pkcs12(&data, password.as_deref().unwrap_or(""))?;
                let typed = label
                    .as_deref()
                    .map(|value| value.trim())
                    .filter(|value| !value.is_empty());
                let cert_name = (!identity.name().is_empty()).then_some(identity.name());
                let named = (!fallback.is_empty()).then_some(fallback.as_str());
                let label = typed
                    .or(cert_name)
                    .or(named)
                    .unwrap_or_else(|| identity.name());
                let record = lock(&store).add_identity(&NewIdentity::new(
                    label,
                    identity.name(),
                    &identity.cert_hash(),
                    now_ms(),
                ))?;
                if let Err(e) = secrets.save_identity(record.id, &identity) {
                    discard(&store, record.id);
                    return Err(e);
                }
                Ok(record)
            })
            .await?;
        tracing::info!(identity = record.id, "identity imported");
        Ok(identity_view(record, Vec::new()))
    }

    /// Takes back an identity the import from the official client just added (issue #66).
    /// Unlike [`Engine::identity_delete`] this may remove the last identity: the user
    /// undoes the import, e.g. in the first-start wizard before any identity existed.
    #[cfg(feature = "mumble-import")]
    pub(crate) async fn identity_undo_import(&self, id: IdentityId) -> EngineResult<()> {
        let store = self.inner.store.clone();
        self.blocking(move |secrets| {
            secrets.delete_identity(id)?;
            lock(&store).discard_identity(id)
        })
        .await
    }

    /// Changes the local label of an identity; the certificate is untouched (issue #148).
    pub async fn identity_rename(
        &self,
        id: IdentityId,
        label: String,
    ) -> EngineResult<IdentityView> {
        let store = self.inner.store.clone();
        self.blocking(move |_| {
            let store = lock(&store);
            let record = store.rename_identity(id, &label)?;
            identity_view_by_id(&store, record.id)?.ok_or(mumcord_store::Error::UnknownIdentity(id))
        })
        .await
    }

    /// Exports the identity as a password-protected PKCS#12 file (FR-1.3).
    pub async fn identity_export(
        &self,
        id: IdentityId,
        path: PathBuf,
        password: String,
    ) -> EngineResult<()> {
        let data = self.identity_export_bytes(id, password).await?;
        tokio::fs::write(&path, data)
            .await
            .map_err(|e| EngineError::new(ErrorKind::Io, format!("writing the file failed: {e}")))
    }

    /// [`Self::identity_export`] as bytes, for apps that hand the file to the system's share
    /// sheet without writing it themselves (the phone apps).
    pub async fn identity_export_bytes(
        &self,
        id: IdentityId,
        password: String,
    ) -> EngineResult<Vec<u8>> {
        if password.is_empty() {
            return Err(EngineError::invalid("the export password is empty"));
        }
        let store = self.inner.store.clone();
        let data = self
            .blocking(move |secrets| {
                let known = lock(&store).identity(id)?;
                let identity = secrets
                    .load_identity(id)?
                    .ok_or(mumcord_store::Error::UnknownIdentity(id))?;
                if known.is_none() {
                    return Err(mumcord_store::Error::UnknownIdentity(id));
                }
                identity.to_pkcs12(&password)
            })
            .await?;
        Ok(data)
    }

    /// Collects the chosen identities and, if wanted, the server list for "Send to your phone"
    /// (spec 05, FR-5.64). Saved server passwords and channel access tokens are never part of
    /// it (FR-5.66). The result holds private keys: hand it to
    /// [`Transfer::create`](mumcord_store::transfer::Transfer::create) and drop it.
    pub async fn transfer_export_payload(
        &self,
        identity_ids: Vec<IdentityId>,
        include_servers: bool,
    ) -> EngineResult<TransferPayload> {
        let store = self.inner.store.clone();
        self.blocking(move |secrets| {
            lock(&store).export_transfer_payload(secrets, &identity_ids, include_servers)
        })
        .await
    }

    /// Imports what a [`TransferReader`](mumcord_store::transfer::TransferReader) opened
    /// (spec 05, FR-5.65, FR-5.66): identities whose certificate is already in the list and
    /// servers that are already saved are skipped, everything else is added. The report says
    /// what happened to each entry.
    pub async fn transfer_import(&self, payload: TransferPayload) -> EngineResult<ImportReport> {
        let store = self.inner.store.clone();
        let report = self
            .blocking(move |secrets| {
                lock(&store).import_transfer_payload(secrets, &payload, now_ms())
            })
            .await?;
        tracing::info!(
            identities = report.identities_imported.len(),
            servers = report.servers_imported.len(),
            "transfer imported"
        );
        Ok(report)
    }

    /// Removes an identity with its key material. Servers that used it go back to the default;
    /// a connected one is disconnected first. The last identity cannot be removed.
    pub async fn identity_delete(&self, id: IdentityId) -> EngineResult<()> {
        let users = {
            let store = lock(&self.inner.store);
            store.identity_servers(id).map_err(store_error)?
        };
        for server in users {
            self.disconnect(server);
        }
        let store = self.inner.store.clone();
        self.blocking(move |secrets| lock(&store).remove_identity(id, secrets))
            .await?;
        tracing::info!(identity = id, "identity deleted");
        Ok(())
    }

    /// Makes an identity the default one; servers without their own identity follow it on
    /// their next connect.
    pub async fn identity_set_default(&self, id: IdentityId) -> EngineResult<Vec<IdentityView>> {
        {
            let store = lock(&self.inner.store);
            store.set_default_identity(id).map_err(store_error)?;
        }
        self.identity_list().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::local::tests::{engine, fields};
    use crate::session::{PasswordChange, ServerFields};

    #[tokio::test]
    async fn identities_are_listed_created_renamed_and_made_default() {
        let (_dir, engine) = engine().await;
        assert!(engine.identity_list().await.expect("empty list").is_empty());
        assert_eq!(engine.identity().await.expect("no default"), None);

        let main = engine
            .identity_create("Zoe".into(), Some("Main".into()))
            .await
            .expect("create main");
        assert!(main.is_default, "the first identity is the default");
        assert_eq!((main.label.as_str(), main.name.as_str()), ("Main", "Zoe"));
        let work = engine
            .identity_create("Zoe (Acme)".into(), None)
            .await
            .expect("create work");
        assert!(!work.is_default);
        assert_eq!(work.label, "Zoe (Acme)", "the label defaults to the name");

        let list = engine.identity_list().await.expect("list");
        assert_eq!(
            list.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(),
            ["Main", "Zoe (Acme)"]
        );

        let renamed = engine
            .identity_rename(work.id, "Work".into())
            .await
            .expect("rename");
        assert_eq!(renamed.label, "Work");
        assert_eq!(
            renamed.cert_hash, work.cert_hash,
            "rename keeps the certificate"
        );

        let list = engine.identity_set_default(work.id).await.expect("default");
        assert_eq!(list[0].id, work.id);
        assert!(list[0].is_default);
        assert_eq!(list.iter().filter(|i| i.is_default).count(), 1);
        assert_eq!(
            engine.identity().await.expect("default").map(|i| i.id),
            Some(work.id)
        );
    }

    #[tokio::test]
    async fn a_transfer_moves_identities_and_servers_but_no_password() {
        let (_dir, engine) = engine().await;
        let main = engine
            .identity_create("Zoe".into(), Some("Main".into()))
            .await
            .expect("create");
        engine
            .server_add(ServerFields {
                password: PasswordChange::Set("server-password".into()),
                ..fields("Home", "voice.example.org", "Zoe")
            })
            .await
            .expect("add server");
        let payload = engine
            .transfer_export_payload(vec![main.id], true)
            .await
            .expect("export");
        assert_eq!(payload.identities.len(), 1);
        assert_eq!(payload.servers.as_ref().map(Vec::len), Some(1));

        // The phone: a fresh data folder with empty secure storage.
        let phone_dir = tempfile::tempdir().expect("tempdir");
        let (phone, _phone_rx) = Engine::new(
            phone_dir.path(),
            crate::SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("second engine");
        let report = phone
            .transfer_import(payload.clone())
            .await
            .expect("import");
        assert_eq!(report.identities_imported.len(), 1);
        assert_eq!(report.servers_imported.len(), 1);
        let identities = phone.identity_list().await.expect("identities");
        assert_eq!(identities.len(), 1);
        assert_eq!(identities[0].label, "Main");
        assert!(identities[0].is_default);
        let servers = phone.servers().await.expect("servers");
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].address, "voice.example.org");
        assert!(!servers[0].has_password);

        // A second import adds nothing (spec 03: duplicates are refused).
        let again = phone.transfer_import(payload).await.expect("import");
        assert!(again.identities_imported.is_empty());
        assert!(again.servers_imported.is_empty());
        assert_eq!(phone.identity_list().await.expect("identities").len(), 1);
    }

    #[tokio::test]
    async fn identities_are_exported_and_imported_and_duplicates_refused() {
        let (dir, engine) = engine().await;
        let main = engine
            .identity_create("Zoe".into(), Some("Main".into()))
            .await
            .expect("create");
        let file = dir.path().join("export.p12");
        assert!(
            engine
                .identity_export(main.id, file.clone(), String::new())
                .await
                .is_err(),
            "an empty export password is refused"
        );
        engine
            .identity_export(main.id, file.clone(), "s3cret".into())
            .await
            .expect("export");

        // A second Mumcord (fresh data folder) imports the file as its first identity.
        let other_dir = tempfile::tempdir().expect("tempdir");
        let (other, _other_rx) = Engine::new(
            other_dir.path(),
            crate::SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("second engine");
        let imported = other
            .identity_import(file.clone(), Some("s3cret".into()), Some("Backup".into()))
            .await
            .expect("import");
        assert_eq!(imported.label, "Backup");
        assert_eq!(imported.cert_hash, main.cert_hash);
        assert!(
            imported.is_default,
            "the first identity becomes the default"
        );

        // The same certificate again is refused instead of adding a second entry.
        let again = other
            .identity_import(file, Some("s3cret".into()), None)
            .await
            .expect_err("duplicate");
        assert_eq!(again.kind, ErrorKind::DuplicateIdentity);
        assert_eq!(other.identity_list().await.expect("list").len(), 1);
        let _ = other_dir;
    }

    #[tokio::test]
    async fn identities_travel_as_bytes_and_a_wrong_password_is_told_apart() {
        let (_dir, engine) = engine().await;
        let main = engine
            .identity_create("Zoe".into(), Some("Main".into()))
            .await
            .expect("create");
        // Derived at run time: a literal password in a test reads as a hard-coded secret.
        let password = main.cert_hash.clone();
        let wrong: String = password.chars().rev().collect();
        let data = engine
            .identity_export_bytes(main.id, password.clone())
            .await
            .expect("export");

        let other_dir = tempfile::tempdir().expect("tempdir");
        let (other, _other_rx) = Engine::new(
            other_dir.path(),
            crate::SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("second engine");
        let wrong = other
            .identity_import_bytes(data.clone(), Some(wrong), None)
            .await
            .expect_err("wrong password");
        assert_eq!(wrong.kind, ErrorKind::WrongPassword);
        let not_an_identity = other
            .identity_import_bytes(b"a photo, not a certificate".to_vec(), None, None)
            .await
            .expect_err("no identity");
        assert_eq!(not_an_identity.kind, ErrorKind::InvalidInput);
        let imported = other
            .identity_import_bytes(data, Some(password), None)
            .await
            .expect("import");
        assert_eq!(imported.cert_hash, main.cert_hash);
        assert_eq!(imported.label, "Zoe", "named after the certificate");
        let _ = other_dir;
    }

    #[tokio::test]
    async fn deleting_identities_moves_servers_to_the_default_and_keeps_one() {
        let (_dir, engine) = engine().await;
        let main = engine
            .identity_create("Zoe".into(), Some("Main".into()))
            .await
            .expect("create main");
        let work = engine
            .identity_create("Zoe (Acme)".into(), Some("Work".into()))
            .await
            .expect("create work");
        let server = engine
            .server_add(fields("a", "a.example", "me"))
            .await
            .expect("server");
        let chosen = engine
            .server_set_identity(server.id, Some(work.id))
            .await
            .expect("choose");
        assert_eq!(chosen.identity_id, Some(work.id));
        assert_eq!(
            engine.identity_list().await.expect("list")[1].server_ids,
            [server.id]
        );

        engine.identity_delete(work.id).await.expect("delete work");
        let servers = engine.servers().await.expect("servers");
        assert_eq!(servers[0].identity_id, None, "back on the default");
        assert_eq!(engine.identity_list().await.expect("list").len(), 1);

        let last = engine.identity_delete(main.id).await.expect_err("last");
        assert_eq!(last.kind, ErrorKind::InvalidInput);
        assert_eq!(engine.identity_list().await.expect("list").len(), 1);
    }

    #[tokio::test]
    async fn the_single_identity_of_older_versions_becomes_default() {
        let dir = tempfile::tempdir().expect("tempdir");
        let secrets = crate::SecretStore::in_memory();
        let old = Identity::generate("Old Tester").expect("generate");
        secrets.seed_legacy_identity(&old).expect("seed legacy");

        let (engine, _rx) = Engine::new(
            dir.path(),
            secrets.reopen(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        let list = engine.identity_list().await.expect("list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].label, "Default");
        assert_eq!(list[0].name, "Old Tester");
        assert_eq!(list[0].cert_hash, old.cert_hash());
        assert!(list[0].is_default);
        // The old items are gone and the certificate is still readable for connecting.
        assert_eq!(secrets.legacy_identity().expect("gone"), None);
        assert_eq!(
            engine
                .identity()
                .await
                .expect("default")
                .map(|i| i.cert_hash),
            Some(old.cert_hash())
        );

        // A second start does not add a second entry.
        let (again, _rx) = Engine::new(
            dir.path(),
            secrets.reopen(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine again");
        assert_eq!(again.identity_list().await.expect("list").len(), 1);
    }

    #[tokio::test]
    async fn old_identity_items_left_behind_are_removed_and_foreign_ones_ignored() {
        let dir = tempfile::tempdir().expect("tempdir");
        let secrets = crate::SecretStore::in_memory();
        let old = Identity::generate("Old Tester").expect("generate");
        secrets.seed_legacy_identity(&old).expect("seed legacy");
        let open = || {
            Engine::new(
                dir.path(),
                secrets.reopen(),
                tokio::runtime::Handle::current(),
            )
            .expect("engine")
        };
        drop(open());
        // An earlier start migrated it but failed to remove the old items.
        secrets.seed_legacy_identity(&old).expect("seed again");
        let (engine, _rx) = open();
        assert_eq!(secrets.reopen().legacy_identity().expect("gone"), None);
        assert_eq!(engine.identity_list().await.expect("list").len(), 1);
        drop(engine);

        // An old identity that belongs to no entry is left alone.
        let stranger = Identity::generate("Stranger").expect("generate");
        secrets.seed_legacy_identity(&stranger).expect("seed");
        let (engine, _rx) = open();
        assert_eq!(engine.identity_list().await.expect("list").len(), 1);
        assert!(secrets.reopen().legacy_identity().expect("kept").is_some());
    }
}
