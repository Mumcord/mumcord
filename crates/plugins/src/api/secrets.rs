//! `secrets` (FR-6.25, official plugins only): named secrets in the OS keychain under service
//! [`SERVICE`], account `<plugin id>/<name>`. Only the user writes them, through a `password`
//! field ([`PluginSecrets::set`]); plugins can ask whether one exists and delete it, never read
//! it. `net.http` references them by name. Without a working keychain the permission is
//! unavailable ([`UNAVAILABLE_TEXT`]); there is no plaintext fallback.
//!
//! The keychain cannot list items, so each plugin also has an index item at account
//! `<plugin id>` (plugin ids have no `/`, so it cannot clash with a secret) holding the names as
//! a JSON array. "Reset data" and removing with data delete everything the index names.
//!
//! Every keychain item can cost the user a prompt (unsigned macOS builds), so the index is read
//! at most once per plugin per session and cached; `exists` answers from it. The OS calls can
//! block for as long as the user takes to answer a wallet unlock or keychain permission prompt.
//! A plugin's call waits on a helper thread for at most [`KEYCHAIN_WAIT_CAP`], so only that
//! plugin waits and it is never stopped for it; the user's own writes run on a blocking thread
//! outside the plugin-service lock. Never on the UI or audio path.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, mpsc};
use std::time::Duration;

use wasmtime::component::{HasSelf, Linker};

use crate::runtime::bindings::mumcord::plugin::secrets;
use crate::runtime::bindings::mumcord::plugin::types::Error;
use crate::runtime::{HostApi, KEYCHAIN_WAIT_CAP, PluginState};

/// Keychain service of plugin secrets.
pub const SERVICE: &str = "Mumcord plugins";
/// The catalogue permission every `secrets` call needs.
const PERMISSION: &str = "secrets";
/// Longest secret name in bytes.
pub const MAX_NAME_BYTES: usize = 128;
/// Shown instead of the permission when the keychain does not work.
pub const UNAVAILABLE_TEXT: &str = "Secure storage is not available on this system";
/// Account read once to learn whether the keychain works; never written.
const PROBE_ACCOUNT: &str = "availability-check";

/// Why a keychain operation failed. Never carries a secret value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretsError {
    #[error("{UNAVAILABLE_TEXT}")]
    Unavailable,
    #[error("the secret name is empty, too long or contains control characters")]
    InvalidName,
    #[error("the keychain failed: {0}")]
    Keychain(String),
    #[error("the keychain did not answer in time")]
    TimedOut,
}

trait Backend: Send + Sync {
    fn set(&self, account: &str, secret: &[u8]) -> Result<(), SecretsError>;
    fn get(&self, account: &str) -> Result<Option<Vec<u8>>, SecretsError>;
    /// Deleting a missing entry is not an error.
    fn delete(&self, account: &str) -> Result<(), SecretsError>;
}

struct KeyringBackend;

fn entry(account: &str) -> Result<keyring::Entry, SecretsError> {
    keyring::Entry::new(SERVICE, account).map_err(keychain_error)
}

fn keychain_error(error: keyring::Error) -> SecretsError {
    match error {
        keyring::Error::NoStorageAccess(_) | keyring::Error::PlatformFailure(_) => {
            SecretsError::Unavailable
        }
        error => SecretsError::Keychain(error.to_string()),
    }
}

impl Backend for KeyringBackend {
    fn set(&self, account: &str, secret: &[u8]) -> Result<(), SecretsError> {
        entry(account)?.set_secret(secret).map_err(keychain_error)
    }

    fn get(&self, account: &str) -> Result<Option<Vec<u8>>, SecretsError> {
        match entry(account)?.get_secret() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(keychain_error(e)),
        }
    }

    fn delete(&self, account: &str) -> Result<(), SecretsError> {
        match entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(keychain_error(e)),
        }
    }
}

/// The plugin secrets in the OS keychain.
pub struct PluginSecrets {
    backend: Box<dyn Backend>,
    available: OnceLock<bool>,
    /// Names per plugin, read from the index item once. The lock also serialises the index
    /// read-modify-write.
    names: Mutex<HashMap<String, BTreeSet<String>>>,
    /// How long a plugin's call waits for the keychain.
    wait_cap: Duration,
}

impl fmt::Debug for PluginSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PluginSecrets")
            .field("available", &self.available.get())
            .finish_non_exhaustive()
    }
}

impl PluginSecrets {
    /// The OS keychain under [`SERVICE`].
    pub fn os() -> Self {
        Self::with_backend(Box::new(KeyringBackend))
    }

    fn with_backend(backend: Box<dyn Backend>) -> Self {
        Self {
            backend,
            available: OnceLock::new(),
            names: Mutex::new(HashMap::new()),
            wait_cap: KEYCHAIN_WAIT_CAP,
        }
    }

    /// Runs a keychain operation for a plugin's call on a helper thread and waits at most
    /// [`KEYCHAIN_WAIT_CAP`]. The keychain may be waiting for the user (an unlock prompt), and
    /// a blocking OS call cannot be cancelled: after the cap the plugin gets an error and the
    /// helper finishes on its own.
    fn for_plugin<T: Send + 'static>(
        self: &Arc<Self>,
        op: impl FnOnce(&Self) -> Result<T, SecretsError> + Send + 'static,
    ) -> Result<T, SecretsError> {
        let (tx, rx) = mpsc::sync_channel(1);
        let this = Arc::clone(self);
        std::thread::Builder::new()
            .name("plugin-keychain".into())
            .spawn(move || {
                // The plugin may have given up already; then nobody needs the answer.
                let _ = tx.send(op(&this));
            })
            .map_err(|e| SecretsError::Keychain(e.to_string()))?;
        match rx.recv_timeout(self.wait_cap) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(SecretsError::TimedOut),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err(SecretsError::Keychain("the keychain call panicked".into()))
            }
        }
    }

    /// Whether the keychain works; checked once per session. When it does not, the `secrets`
    /// permission is unavailable and the UI shows [`UNAVAILABLE_TEXT`].
    pub fn available(&self) -> bool {
        *self.available.get_or_init(|| {
            let ok = self.backend.get(PROBE_ACCOUNT).is_ok();
            if !ok {
                tracing::warn!("the keychain is not available; plugin secrets are off");
            }
            ok
        })
    }

    fn check(&self, name: &str) -> Result<(), SecretsError> {
        if !self.available() {
            return Err(SecretsError::Unavailable);
        }
        if name.is_empty() || name.len() > MAX_NAME_BYTES || name.chars().any(char::is_control) {
            return Err(SecretsError::InvalidName);
        }
        Ok(())
    }

    /// Stores what the user typed into a plugin's `password` field. The only way a secret is
    /// written.
    pub fn set(&self, plugin: &str, name: &str, value: &str) -> Result<(), SecretsError> {
        self.check(name)?;
        let mut names = self.lock();
        self.backend.set(&account(plugin, name), value.as_bytes())?;
        let mut list = self.names_of(&mut names, plugin)?.clone();
        if list.insert(name.to_owned()) {
            self.save_index(&mut names, plugin, list)?;
        }
        Ok(())
    }

    /// The secret for a `net.http` header (FR-6.37). Never handed to a plugin.
    #[allow(dead_code, reason = "read by the net.http executor (B19)")]
    pub(crate) fn get(&self, plugin: &str, name: &str) -> Result<Option<String>, SecretsError> {
        self.check(name)?;
        let _names = self.lock();
        Ok(self
            .backend
            .get(&account(plugin, name))?
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
    }

    pub fn exists(&self, plugin: &str, name: &str) -> Result<bool, SecretsError> {
        self.check(name)?;
        let mut names = self.lock();
        Ok(self.names_of(&mut names, plugin)?.contains(name))
    }

    /// Deletes one secret; a missing one is not an error.
    pub fn delete(&self, plugin: &str, name: &str) -> Result<(), SecretsError> {
        self.check(name)?;
        let mut names = self.lock();
        self.backend.delete(&account(plugin, name))?;
        let mut list = self.names_of(&mut names, plugin)?.clone();
        if list.remove(name) {
            self.save_index(&mut names, plugin, list)?;
        }
        Ok(())
    }

    /// Deletes every secret of a plugin ("Reset data", remove with data). Does nothing without
    /// a keychain, since nothing can have been stored.
    pub fn delete_all(&self, plugin: &str) -> Result<(), SecretsError> {
        if !self.available() {
            return Ok(());
        }
        let mut names = self.lock();
        let list = self.names_of(&mut names, plugin)?.clone();
        for name in &list {
            self.backend.delete(&account(plugin, name))?;
        }
        self.backend.delete(plugin)?;
        names.insert(plugin.to_owned(), BTreeSet::new());
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, BTreeSet<String>>> {
        self.names.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn names_of<'a>(
        &self,
        names: &'a mut HashMap<String, BTreeSet<String>>,
        plugin: &str,
    ) -> Result<&'a BTreeSet<String>, SecretsError> {
        if !names.contains_key(plugin) {
            let list = match self.backend.get(plugin)? {
                // A damaged index lists nothing; its secrets are overwritten when set again.
                Some(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                    tracing::warn!(plugin, %error, "unreadable plugin secrets index");
                    BTreeSet::new()
                }),
                None => BTreeSet::new(),
            };
            names.insert(plugin.to_owned(), list);
        }
        Ok(&names[plugin])
    }

    fn save_index(
        &self,
        names: &mut HashMap<String, BTreeSet<String>>,
        plugin: &str,
        list: BTreeSet<String>,
    ) -> Result<(), SecretsError> {
        if list.is_empty() {
            self.backend.delete(plugin)?;
        } else {
            let json =
                serde_json::to_vec(&list).map_err(|e| SecretsError::Keychain(e.to_string()))?;
            self.backend.set(plugin, &json)?;
        }
        names.insert(plugin.to_owned(), list);
        Ok(())
    }
}

fn account(plugin: &str, name: &str) -> String {
    format!("{plugin}/{name}")
}

/// What a plugin sees of a keychain failure: `not-permitted` when there is no keychain (the
/// permission is unavailable), `invalid` for a bad name. Other failures are logged without the
/// name and also reported as `not-permitted`, the one error every caller handles; so is a
/// keychain that did not answer within [`KEYCHAIN_WAIT_CAP`].
fn plugin_error(plugin: &str, error: SecretsError) -> Error {
    match error {
        SecretsError::InvalidName => Error::Invalid,
        SecretsError::Unavailable => Error::NotPermitted,
        SecretsError::Keychain(message) => {
            tracing::warn!(plugin, %message, "plugin secrets failed");
            Error::NotPermitted
        }
        SecretsError::TimedOut => {
            tracing::warn!(plugin, "the keychain did not answer in time");
            Error::NotPermitted
        }
    }
}

pub(crate) struct SecretsApi;

impl HostApi for SecretsApi {
    fn add_to_linker(linker: &mut Linker<PluginState>) -> wasmtime::Result<()> {
        secrets::add_to_linker::<PluginState, HasSelf<PluginState>>(linker, |s| s)
    }
}

impl PluginState {
    /// The shared permission gate: grants can change while the plugin runs.
    fn permit_secrets(&self) -> Result<(), Error> {
        self.ctx.grants.check(&self.id, PERMISSION)
    }
}

impl secrets::Host for PluginState {
    fn exists(&mut self, name: String) -> Result<bool, Error> {
        self.permit_secrets()?;
        if name.len() > MAX_NAME_BYTES {
            return Err(Error::TooLarge);
        }
        let secrets = self.ctx.secrets.clone().ok_or(Error::NotPermitted)?;
        let id = self.id.clone();
        // The keychain may wait for the user (an unlock prompt): neither the plugin's own work
        // nor bounded by the call's wall cap, only by KEYCHAIN_WAIT_CAP.
        self.clock
            .waiting_on_user(|| secrets.for_plugin(move |s| s.exists(&id, &name)))
            .map_err(|e| plugin_error(&self.id, e))
    }

    fn delete(&mut self, name: String) -> Result<(), Error> {
        self.permit_secrets()?;
        if name.len() > MAX_NAME_BYTES {
            return Err(Error::TooLarge);
        }
        let secrets = self.ctx.secrets.clone().ok_or(Error::NotPermitted)?;
        let id = self.id.clone();
        // The keychain may wait for the user (an unlock prompt): neither the plugin's own work
        // nor bounded by the call's wall cap, only by KEYCHAIN_WAIT_CAP.
        self.clock
            .waiting_on_user(|| secrets.for_plugin(move |s| s.delete(&id, &name)))
            .map_err(|e| plugin_error(&self.id, e))
    }
}

#[cfg(test)]
mod memory {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Condvar, Mutex};

    use super::*;

    #[derive(Default)]
    pub(super) struct State {
        pub items: Mutex<HashMap<String, Vec<u8>>>,
        pub reads: AtomicUsize,
        pub broken: AtomicBool,
        /// While true, reads block, like a keychain waiting for the user to unlock it.
        pub held: Mutex<bool>,
        pub released: Condvar,
        /// Reads that have started.
        pub started: AtomicUsize,
    }

    impl State {
        pub fn hold(&self) {
            *self.held.lock().expect("lock") = true;
        }

        pub fn release(&self) {
            *self.held.lock().expect("lock") = false;
            self.released.notify_all();
        }
    }

    pub(super) struct MemoryBackend(pub Arc<State>);

    impl MemoryBackend {
        fn fail(&self) -> Result<(), SecretsError> {
            if self.0.broken.load(Ordering::Relaxed) {
                Err(SecretsError::Unavailable)
            } else {
                Ok(())
            }
        }
    }

    impl Backend for MemoryBackend {
        fn set(&self, account: &str, secret: &[u8]) -> Result<(), SecretsError> {
            self.fail()?;
            self.0
                .items
                .lock()
                .expect("lock")
                .insert(account.to_owned(), secret.to_vec());
            Ok(())
        }

        fn get(&self, account: &str) -> Result<Option<Vec<u8>>, SecretsError> {
            self.fail()?;
            self.0.started.fetch_add(1, Ordering::Relaxed);
            let held = self.0.held.lock().expect("lock");
            drop(
                self.0
                    .released
                    .wait_while(held, |held| *held)
                    .expect("lock"),
            );
            self.0.reads.fetch_add(1, Ordering::Relaxed);
            Ok(self.0.items.lock().expect("lock").get(account).cloned())
        }

        fn delete(&self, account: &str) -> Result<(), SecretsError> {
            self.fail()?;
            self.0.items.lock().expect("lock").remove(account);
            Ok(())
        }
    }

    impl PluginSecrets {
        pub(crate) fn in_memory() -> Self {
            Self::with_backend(Box::new(MemoryBackend(Arc::default())))
        }

        pub(super) fn in_memory_with(state: Arc<State>) -> Self {
            Self::with_backend(Box::new(MemoryBackend(state)))
        }

        pub(super) fn with_wait_cap(mut self, cap: Duration) -> Self {
            self.wait_cap = cap;
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    use super::memory::State;
    use super::*;

    fn secrets() -> (Arc<State>, PluginSecrets) {
        let state = Arc::new(State::default());
        let secrets = PluginSecrets::in_memory_with(Arc::clone(&state));
        (state, secrets)
    }

    fn items(state: &State) -> Vec<String> {
        let mut keys: Vec<_> = state.items.lock().expect("lock").keys().cloned().collect();
        keys.sort();
        keys
    }

    #[test]
    fn keychain_failures_map_to_what_a_plugin_may_learn() {
        assert_eq!(
            keychain_error(keyring::Error::NoStorageAccess("locked".into())),
            SecretsError::Unavailable
        );
        assert_eq!(
            keychain_error(keyring::Error::PlatformFailure("boom".into())),
            SecretsError::Unavailable
        );
        assert!(matches!(
            keychain_error(keyring::Error::TooLong("name".into(), 1)),
            SecretsError::Keychain(_)
        ));
        assert_eq!(plugin_error("p", SecretsError::InvalidName), Error::Invalid);
        for hidden in [
            SecretsError::Unavailable,
            SecretsError::Keychain("x".into()),
            SecretsError::TimedOut,
        ] {
            assert_eq!(plugin_error("p", hidden), Error::NotPermitted);
        }
    }

    #[test]
    fn a_damaged_index_lists_nothing_and_is_replaced_on_the_next_set() {
        let (state, s) = secrets();
        state
            .items
            .lock()
            .expect("lock")
            .insert("p".into(), b"not json".to_vec());
        assert_eq!(s.exists("p", "token"), Ok(false));
        s.set("p", "token", "x").expect("set");
        assert_eq!(s.exists("p", "token"), Ok(true));
        assert!(format!("{s:?}").contains("PluginSecrets"));
    }

    #[test]
    fn secrets_live_under_plugin_and_name_and_are_indexed() {
        let (state, s) = secrets();
        s.set("mumbot-music", "bot/1/abc", "key-1").expect("set");
        s.set("mumbot-music", "bot/1/abc", "key-2")
            .expect("replace");
        s.set("other", "token", "x").expect("set");
        assert_eq!(
            items(&state),
            [
                "mumbot-music",
                "mumbot-music/bot/1/abc",
                "other",
                "other/token"
            ]
        );
        assert_eq!(s.get("mumbot-music", "bot/1/abc"), Ok(Some("key-2".into())));
        assert_eq!(s.exists("mumbot-music", "bot/1/abc"), Ok(true));
        assert_eq!(s.exists("mumbot-music", "token"), Ok(false));

        s.delete("mumbot-music", "bot/1/abc").expect("delete");
        s.delete("mumbot-music", "missing")
            .expect("missing is fine");
        assert_eq!(items(&state), ["other", "other/token"]);
    }

    #[test]
    fn the_index_survives_a_restart_and_is_read_once() {
        let (state, s) = secrets();
        s.set("pet", "a", "1").expect("set");
        s.set("pet", "b", "2").expect("set");
        drop(s);

        let s = PluginSecrets::in_memory_with(Arc::clone(&state));
        let before = state.reads.load(Ordering::Relaxed);
        assert_eq!(s.exists("pet", "a"), Ok(true));
        assert_eq!(s.exists("pet", "b"), Ok(true));
        assert_eq!(s.exists("pet", "c"), Ok(false));
        // One probe and one index read.
        assert_eq!(state.reads.load(Ordering::Relaxed) - before, 2);

        s.delete_all("pet").expect("delete all");
        assert!(items(&state).is_empty());
        assert_eq!(s.exists("pet", "a"), Ok(false));
    }

    #[test]
    fn names_are_checked() {
        let (_state, s) = secrets();
        assert_eq!(s.set("pet", "", "x"), Err(SecretsError::InvalidName));
        assert_eq!(s.set("pet", "a\nb", "x"), Err(SecretsError::InvalidName));
        let long = "n".repeat(MAX_NAME_BYTES + 1);
        assert_eq!(s.exists("pet", &long), Err(SecretsError::InvalidName));
        s.set("pet", &"n".repeat(MAX_NAME_BYTES), "x")
            .expect("128 bytes is fine");
    }

    #[test]
    fn without_a_keychain_nothing_is_stored_anywhere() {
        let (state, s) = secrets();
        state.broken.store(true, Ordering::Relaxed);
        assert!(!s.available());
        assert_eq!(s.set("pet", "token", "x"), Err(SecretsError::Unavailable));
        assert_eq!(s.exists("pet", "token"), Err(SecretsError::Unavailable));
        assert_eq!(s.delete_all("pet"), Ok(()));
        assert!(items(&state).is_empty());
        assert_eq!(
            plugin_error("pet", SecretsError::Unavailable),
            Error::NotPermitted
        );
        assert_eq!(
            plugin_error("pet", SecretsError::InvalidName),
            Error::Invalid
        );
    }

    /// A plugin that asks for secret "k" on every event.
    const ASKING_PLUGIN: &str = r#"
(module
  (import "mumcord:plugin/secrets@1.0.0" "exists" (func $exists (param i32 i32 i32)))
  (memory (export "memory") 1)
  (global $heap (mut i32) (i32.const 4096))
  (data (i32.const 32) "k")
  (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32)
    (local $p i32)
    (local.set $p (i32.and (i32.add (global.get $heap) (i32.sub (local.get 2) (i32.const 1)))
      (i32.sub (i32.const 0) (local.get 2))))
    (global.set $heap (i32.add (local.get $p) (local.get 3)))
    (local.get $p))
  (func (export "start") (param i32 i32 i32 i32 i32) (result i32)
    (i32.store8 (i32.const 64) (i32.const 0))
    (i32.const 64))
  (func (export "on-event") (param i32)
    (call $exists (i32.const 32) (i32.const 1) (i32.const 100))
    ;; A function entry checks the epoch deadline once the host call has returned.
    (call $own_work))
  (func $own_work)
  (func (export "stop"))
)"#;

    fn asking_plugin(root: &std::path::Path) -> std::path::PathBuf {
        let mut module = wat::parse_str(ASKING_PLUGIN).expect("valid WAT");
        let mut resolve = wit_parser::Resolve::default();
        let (package, _) = resolve
            .push_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wit/1.0.0"))
            .expect("WIT parses");
        let world = resolve
            .select_world(&[package], Some("plugin"))
            .expect("world exists");
        wit_component::embed_component_metadata(
            &mut module,
            &resolve,
            world,
            wit_component::StringEncoding::UTF8,
            false,
        )
        .expect("metadata embeds");
        let wasm = wit_component::ComponentEncoder::default()
            .validate(true)
            .module(&module)
            .expect("module is accepted")
            .encode()
            .expect("component encodes");
        let dir = root.join("asker");
        std::fs::create_dir_all(dir.join("i18n")).expect("mkdir");
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"manifest":1,"id":"asker","name":"Test","version":"1.0.0","api":"^1.0",
                "authors":["Tests"],"description":"A test plugin","categories":["tools"],
                "license":"MIT","permissions":{"required":["secrets"]}}"#,
        )
        .expect("write manifest");
        std::fs::write(dir.join("plugin.wasm"), wasm).expect("write wasm");
        std::fs::write(dir.join("i18n/en.json"), "{}").expect("write i18n");
        dir
    }

    /// A keychain waiting for the user (an unlock prompt) takes seconds: far beyond the 50 ms
    /// budget and the 500 ms hard cap, and the plugin is still not stopped (F54).
    #[test]
    fn waiting_for_a_locked_keychain_does_not_stop_the_plugin() {
        use std::time::{Duration, Instant};

        use crate::runtime::CALL_WALL_CAP;
        use crate::runtime::wit::events::Event;
        use crate::{HostContext, HostEvent, PluginHost};

        let (state, secrets) = secrets();
        state.hold();
        let ctx = HostContext {
            secrets: Some(Arc::new(secrets)),
            ..HostContext::default()
        };
        ctx.grants.set("asker", ["secrets"]);
        let root = tempfile::tempdir().expect("temp dir");
        let (outbox, mut events) = tokio::sync::mpsc::unbounded_channel();
        let mut host = PluginHost::new(semver::Version::new(0, 7, 0), None, Arc::new(ctx), outbox)
            .expect("runtime starts");
        host.load(&asking_plugin(root.path()), None).expect("loads");
        host.enable("asker").expect("starts");
        assert!(host.send("asker", Event::Timer(1)));

        let deadline = Instant::now() + Duration::from_secs(10);
        while state.started.load(Ordering::Relaxed) == 0 {
            assert!(Instant::now() < deadline, "the plugin never asked");
            std::thread::sleep(Duration::from_millis(5));
        }
        // The user takes a while to unlock the wallet.
        std::thread::sleep(CALL_WALL_CAP * 2);
        state.release();
        while state.reads.load(Ordering::Relaxed) < 2 {
            assert!(Instant::now() < deadline, "the reads never finished");
            std::thread::sleep(Duration::from_millis(5));
        }
        // The plugin keeps running: it takes the next event, and nothing reports it stopped.
        assert!(host.send("asker", Event::Timer(2)));
        std::thread::sleep(CALL_WALL_CAP);
        while let Ok(event) = events.try_recv() {
            assert!(
                !matches!(event, HostEvent::Failed { .. }),
                "the plugin was stopped: {event:?}"
            );
        }
    }

    /// A keychain that never answers: the plugin's call gets `not-permitted` after the cap.
    #[test]
    fn a_keychain_that_never_answers_returns_an_error_after_the_cap() {
        use std::time::{Duration, Instant};

        let (state, secrets) = secrets();
        let secrets = Arc::new(secrets.with_wait_cap(Duration::from_millis(50)));
        state.hold();
        let asked = Instant::now();
        let result = secrets.for_plugin(|s| s.exists("pet", "token"));
        assert_eq!(result, Err(SecretsError::TimedOut));
        assert!(asked.elapsed() < Duration::from_secs(5));
        assert_eq!(
            plugin_error("pet", SecretsError::TimedOut),
            Error::NotPermitted
        );

        // Once the user answers, the next call works.
        state.release();
        assert_eq!(secrets.for_plugin(|s| s.exists("pet", "token")), Ok(false));
    }
}
