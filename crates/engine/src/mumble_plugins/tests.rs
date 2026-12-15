//! The manager with the real helper program and the test plugin of `mumcord-mumble-plugins`
//! (`examples/test_mumble_plugin.rs`): the global switch, the install flow and every state a
//! plugin can end in.
//!
//! Linux only: the tests look into `/proc` to see whether a helper is gone.

use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::sync::OnceLock;
use std::time::Instant;

use mumcord_mumble_plugins::abi;
use mumcord_mumble_plugins::audio::AudioBridge;
use tempfile::TempDir;

use super::*;

/// Generous: other builds may keep the machine busy while the tests run.
const WAIT: Duration = Duration::from_secs(30);

/// The manager reports a helper as stopped once it was told to end; the system needs a moment
/// more to take the process away.
const SOON: Duration = Duration::from_secs(2);

/// Behaviours of the test plugin (its `MODE_*` constants).
const MODE_CRASH: &str = "crash";
const MODE_HANG: &str = "hang";
const MODE_INIT_FAILS: &str = "init_fails";
const MODE_API_2: &str = "api2";

struct Fixtures {
    helper: PathBuf,
    plugin: PathBuf,
    /// A plugin with only the mandatory functions.
    minimal: PathBuf,
}

/// The phase B scripts: (tag, mode). Each tag has a result file of its own.
const PHASE_B: [(&str, &str); 11] = [
    ("quiet", "messages"),
    ("bare", ""),
    ("actions", "actions"),
    ("messages", "messages"),
    ("update", "update"),
    ("positional", "positional"),
    ("receive", ""),
    ("keys", ""),
    ("winkeys", ""),
    ("gain", "audio_gain"),
    ("slow", "audio_slow"),
];

/// The helper program and the test plugin, built on demand: they belong to another package,
/// so `cargo test -p mumcord-engine` does not build them by itself.
fn fixtures() -> &'static Fixtures {
    static FIXTURES: OnceLock<Fixtures> = OnceLock::new();
    FIXTURES.get_or_init(|| {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let build = Command::new(cargo)
            .args([
                "build",
                "--locked",
                "-p",
                "mumcord-mumble-plugins",
                "--bin",
                "mumcord-mumble-plugin-host",
                "--example",
                "test_mumble_plugin",
                "--example",
                "minimal_mumble_plugin",
                "--message-format=json",
            ])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .expect("run cargo to build the helper and the test plugin");
        assert!(
            build.status.success(),
            "building the helper and the test plugin failed: {}",
            String::from_utf8_lossy(&build.stderr)
        );
        // Cargo reports where it put each artifact, so the layout never has to be guessed.
        let stdout = String::from_utf8_lossy(&build.stdout);
        let artifact = |name: &str| {
            stdout
                .split('"')
                .filter(|part| part.ends_with(name))
                .map(PathBuf::from)
                .find(|path| path.is_file())
                .unwrap_or_else(|| panic!("cargo reported no {name}: {stdout}"))
        };
        let fixtures = Fixtures {
            helper: artifact("/mumcord-mumble-plugin-host"),
            plugin: artifact("libtest_mumble_plugin.so"),
            minimal: artifact("libminimal_mumble_plugin.so"),
        };
        for (tag, mode) in PHASE_B {
            write_script(
                &phase_b_script(&fixtures.helper, tag),
                &format!(
                    "MUMCORD_TEST_MUMBLE_PLUGIN_MODE='{mode}' \
                     MUMCORD_TEST_MUMBLE_PLUGIN_RESULT='{}'",
                    result_file(&fixtures.helper, tag).display()
                ),
                &fixtures.helper,
            );
        }
        // Written here, before any test starts a helper: a script that is still open for
        // writing while another thread forks cannot be executed ("text file busy").
        for mode in [
            None,
            Some(MODE_CRASH),
            Some(MODE_HANG),
            Some(MODE_INIT_FAILS),
            Some(MODE_API_2),
        ] {
            write_helper_script(&fixtures.helper, mode);
        }
        fixtures
    })
}

/// The helper is steered through its environment, which the manager does not offer to set.
/// So the tests start the helper through a script that sets the test plugin's mode.
fn helper_script(helper: &Path, mode: Option<&str>) -> PathBuf {
    helper.with_file_name(format!(
        "mumble-plugin-host-for-engine-tests-{}.sh",
        mode.unwrap_or("plain")
    ))
}

fn write_helper_script(helper: &Path, mode: Option<&str>) {
    let path = helper_script(helper, mode);
    let env = format!(
        "MUMCORD_TEST_MUMBLE_PLUGIN_MODE='{}'",
        mode.unwrap_or_default()
    );
    write_script(&path, &env, helper);
}

fn phase_b_script(helper: &Path, tag: &str) -> PathBuf {
    helper.with_file_name(format!("mumble-plugin-host-for-engine-tests-b-{tag}.sh"))
}

fn result_file(helper: &Path, tag: &str) -> PathBuf {
    helper.with_file_name(format!("mumble-plugin-engine-tests-b-{tag}.result"))
}

fn write_script(path: &Path, env: &str, helper: &Path) {
    let script = format!("#!/bin/sh\n{env} exec '{}' \"$@\"\n", helper.display());
    if std::fs::read_to_string(path).is_ok_and(|existing| existing == script) {
        return;
    }
    std::fs::write(path, script).expect("write the helper script");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .expect("make the helper script executable");
}

/// Short waits, for the tests that wait for the watchdog.
fn quick() -> Timings {
    Timings {
        call_timeout: Duration::from_millis(800),
        silence_timeout: Duration::from_millis(800),
        ping_interval: Duration::from_millis(50),
        stop_grace: Duration::from_millis(300),
    }
}

/// A data folder with a store, as one installation of Mumcord has it.
struct Bench {
    dir: TempDir,
    store: Arc<Mutex<Store>>,
}

impl Bench {
    fn new(allowed: bool) -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Store::open(dir.path()).expect("store");
        let bench = Self {
            dir,
            store: Arc::new(Mutex::new(store)),
        };
        bench.save_allowed(allowed);
        bench
    }

    /// What the settings page does to the global switch.
    fn save_allowed(&self, allowed: bool) {
        let store = lock(&self.store);
        let mut settings = store.settings().expect("settings");
        settings.mumble_plugins_allowed = allowed;
        store.save_settings(&settings).expect("save settings");
    }

    fn config(&self, mode: Option<&str>) -> MumblePluginsConfig {
        MumblePluginsConfig {
            helper: Some(helper_script(&fixtures().helper, mode)),
            ..MumblePluginsConfig::new(self.dir.path(), false)
        }
    }

    fn manager_with(&self, config: MumblePluginsConfig) -> MumblePluginManager {
        MumblePluginManager::new(
            self.store.clone(),
            Runtime::current(),
            config,
            Arc::new(NoConnection),
        )
        .expect("manager")
    }

    fn manager(&self, mode: Option<&str>) -> MumblePluginManager {
        self.manager_with(self.config(mode))
    }

    /// The test plugin as a file the user picks; its name makes the plugin id `id`.
    fn picked(&self, id: &str) -> PathBuf {
        let folder = self.dir.path().join("picked");
        std::fs::create_dir_all(&folder).expect("folder for picked files");
        let path = folder.join(format!("lib{id}.so"));
        std::fs::copy(&fixtures().plugin, &path).expect("copy the test plugin");
        path
    }

    fn installed_file(&self, id: &str) -> PathBuf {
        self.dir
            .path()
            .join("mumble-plugins")
            .join(id)
            .join(format!("lib{id}.so"))
    }

    fn record(&self, id: &str) -> MumblePluginRecord {
        lock(&self.store)
            .mumble_plugin(id)
            .expect("read the record")
            .expect("the plugin is installed")
    }
}

async fn install(manager: &MumblePluginManager, bench: &Bench, id: &str) {
    let candidate = manager.inspect(&bench.picked(id)).await.expect("inspect");
    assert_eq!(
        manager
            .install(&candidate.token, false)
            .await
            .expect("install"),
        id
    );
}

async fn view(manager: &MumblePluginManager, id: &str) -> MumblePluginView {
    manager
        .list()
        .await
        .expect("list")
        .into_iter()
        .find(|plugin| plugin.id == id)
        .unwrap_or_else(|| panic!("{id} is not in the list"))
}

async fn wait_for_state(manager: &MumblePluginManager, id: &str, wanted: MumblePluginState) {
    let started = Instant::now();
    loop {
        let state = view(manager, id).await.state;
        if state == wanted {
            return;
        }
        assert!(
            started.elapsed() < WAIT,
            "{id} is {state:?}, not {wanted:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn install_and_run(manager: &MumblePluginManager, bench: &Bench, id: &str) {
    install(manager, bench, id).await;
    manager.set_enabled(id, true).await.expect("enable");
    wait_for_state(manager, id, MumblePluginState::Running).await;
}

/// The helper process of a plugin, if the manager has one.
fn helper_pid(manager: &MumblePluginManager, id: &str) -> Option<u32> {
    let state = lock(&manager.inner.state);
    let process = state.slots.get(id)?.process.as_ref()?;
    Some(process.pid())
}

/// Whether the manager ever got as far as starting a plugin: every start takes a number.
fn started_nothing(manager: &MumblePluginManager) -> bool {
    let state = lock(&manager.inner.state);
    state.slots.is_empty() && state.next_number == 1
}

/// Whether the process is gone. A helper the test process has not reaped yet still has its
/// `/proc` entry, as a zombie; that counts as gone.
fn process_gone(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat
            .rsplit_once(") ")
            .is_some_and(|(_, rest)| rest.starts_with('Z')),
        Err(_) => true,
    }
}

async fn wait_gone(pid: u32, limit: Duration) {
    let started = Instant::now();
    while !process_gone(pid) {
        assert!(
            started.elapsed() < limit,
            "the helper still runs after {limit:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn user_added() -> PluginEvent {
    PluginEvent::UserAdded {
        connection: 1,
        user: 7,
    }
}

#[test]
fn without_a_connection_every_api_call_fails() {
    assert_eq!(
        NoConnection.answer("alpha", ApiRequest::GetActiveServerConnection),
        ApiResponse::Error(ApiError::NoActiveConnection)
    );
    assert_eq!(
        NoConnection.answer("alpha", ApiRequest::GetLocalUserId { connection: 1 }),
        ApiResponse::Error(ApiError::Generic)
    );
    assert_eq!(
        NoConnection.answer("alpha", ApiRequest::IsLocalUserMuted),
        ApiResponse::Error(ApiError::Generic)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_engine_passes_the_setting_on_and_stops_the_plugins_when_it_shuts_down() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (engine, _events) = crate::Engine::new(
        dir.path(),
        crate::SecretStore::in_memory(),
        Runtime::current(),
    )
    .expect("engine");
    assert!(engine.mumble_plugins().is_none());
    let manager = engine.open_mumble_plugins(false).await.expect("open");
    assert!(!manager.allowed());

    let mut settings = engine.settings().expect("settings");
    settings.mumble_plugins_allowed = true;
    engine.update_settings(settings).await.expect("save");
    assert!(manager.allowed());
    assert!(engine.mumble_plugins().is_some_and(|m| m.allowed()));

    engine.shutdown().await;
    assert!(!manager.allowed());
    // The setting itself is untouched by the shutdown.
    assert!(engine.settings().expect("settings").mumble_plugins_allowed);
}

#[tokio::test(flavor = "multi_thread")]
async fn while_the_switch_is_off_nothing_is_inspected_installed_or_started() {
    let bench = Bench::new(true);
    let first = bench.manager(None);
    install_and_run(&first, &bench, "alpha").await;
    first.shutdown().await;

    bench.save_allowed(false);
    let manager = bench.manager(None);
    manager.start().await;
    assert!(started_nothing(&manager));
    let alpha = view(&manager, "alpha").await;
    assert_eq!(alpha.state, MumblePluginState::Off);
    // The user's switch is kept for the day the global switch is turned on again.
    assert!(alpha.enabled);

    let picked = bench.picked("beta");
    assert!(matches!(
        manager.inspect(&picked).await,
        Err(MumblePluginError::NotAllowed)
    ));
    assert!(matches!(
        manager.approve_changed("alpha").await,
        Err(MumblePluginError::NotAllowed)
    ));
    assert!(matches!(
        manager.set_enabled("alpha", true).await,
        Err(MumblePluginError::NotAllowed)
    ));
    assert!(started_nothing(&manager));

    // A candidate approved in a dialog that was open while the switch went off.
    let late = bench.manager(None);
    late.set_allowed(true).await;
    let candidate = late.inspect(&picked).await.expect("inspect");
    late.set_allowed(false).await;
    assert!(matches!(
        late.install(&candidate.token, false).await,
        Err(MumblePluginError::NotAllowed)
    ));
    assert!(!bench.installed_file("beta").exists());
    late.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_installed_plugin_is_off_until_the_user_turns_it_on() {
    let bench = Bench::new(true);
    let manager = bench.manager(None);
    let changes = manager.subscribe();
    let picked = bench.picked("alpha");

    let candidate = manager.inspect(&picked).await.expect("inspect");
    assert_eq!(candidate.id, "alpha");
    assert_eq!(candidate.display_name, "libalpha.so");
    assert_eq!(candidate.file_name, "libalpha.so");
    assert_eq!(candidate.bundle_version, None);
    assert_eq!(
        candidate.size,
        std::fs::metadata(&picked).expect("picked file").len()
    );
    assert_eq!(candidate.sha256.len(), 64);
    assert_eq!(candidate.installed, None);
    // Inspecting installs nothing.
    assert!(manager.list().await.expect("list").is_empty());
    assert!(!changes.has_changed().expect("the manager lives"));

    manager
        .install(&candidate.token, false)
        .await
        .expect("install");
    assert!(changes.has_changed().expect("the manager lives"));
    assert!(matches!(
        manager.install(&candidate.token, false).await,
        Err(MumblePluginError::UnknownToken)
    ));
    let alpha = view(&manager, "alpha").await;
    assert_eq!(alpha.state, MumblePluginState::Off);
    assert!(!alpha.enabled);
    assert_eq!(alpha.sha256, candidate.sha256);
    assert_eq!(alpha.size, candidate.size);
    assert_eq!(alpha.file_name, "libalpha.so");
    assert_eq!(alpha.reported_name, None);
    assert_eq!(alpha.abilities, Some(candidate.abilities));
    assert!(started_nothing(&manager));

    // The same file again is an update of the installed plugin.
    let again = manager.inspect(&picked).await.expect("inspect again");
    assert_eq!(
        again.installed,
        Some(InstalledMumblePlugin {
            version: None,
            sha256: candidate.sha256.clone(),
        })
    );
    manager.cancel(&again.token);
    assert!(matches!(
        manager.install(&again.token, false).await,
        Err(MumblePluginError::UnknownToken)
    ));

    // Candidates nobody decides about do not pile up.
    let mut tokens = Vec::new();
    for _ in 0..=MAX_PENDING {
        tokens.push(manager.inspect(&picked).await.expect("inspect").token);
    }
    assert_eq!(lock(&manager.inner.state).pending.len(), MAX_PENDING);
    assert!(matches!(
        manager.install(&tokens[0], false).await,
        Err(MumblePluginError::UnknownToken)
    ));
    manager
        .install(&tokens[1], false)
        .await
        .expect("install the second");

    // A list built without the abilities this manager remembered reads them from the file.
    let later = bench.manager(None);
    assert_eq!(
        view(&later, "alpha").await.abilities,
        Some(candidate.abilities)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_enabled_plugin_runs_and_reports_itself() {
    let bench = Bench::new(true);
    let manager = bench.manager(None);
    install_and_run(&manager, &bench, "alpha").await;

    let alpha = view(&manager, "alpha").await;
    assert!(alpha.enabled);
    assert_eq!(alpha.reported_name.as_deref(), Some("Mumcord Test Plugin"));
    assert_eq!(alpha.author.as_deref(), Some("Mumcord tests"));
    assert_eq!(
        alpha.description.as_deref(),
        Some("Records what the host does")
    );
    assert!(alpha.reported_version.is_some());
    assert!(
        alpha
            .api_version
            .as_deref()
            .is_some_and(|v| v.starts_with("1."))
    );
    assert_eq!(manager.broadcast_event(user_added()), 1);

    // A plugin that runs is replaced only after it stopped.
    let pid = helper_pid(&manager, "alpha").expect("a helper runs");
    let update = manager
        .inspect(&bench.picked("alpha"))
        .await
        .expect("inspect");
    assert!(
        update
            .installed
            .as_ref()
            .is_some_and(|old| old.version.is_some())
    );
    manager.install(&update.token, false).await.expect("update");
    wait_gone(pid, SOON).await;
    let alpha = view(&manager, "alpha").await;
    assert_eq!(alpha.state, MumblePluginState::Off);
    assert!(!alpha.enabled);

    manager.set_enabled("alpha", true).await.expect("enable");
    wait_for_state(&manager, "alpha", MumblePluginState::Running).await;
    let pid = helper_pid(&manager, "alpha").expect("a helper runs");
    manager.set_enabled("alpha", false).await.expect("disable");
    wait_gone(pid, SOON).await;
    let alpha = view(&manager, "alpha").await;
    assert_eq!(alpha.state, MumblePluginState::Off);
    assert!(!alpha.enabled);
    assert_eq!(manager.broadcast_event(user_added()), 0);
    assert_eq!(manager.helper_crashes(), 0);

    assert!(matches!(
        manager.set_enabled("nobody", true).await,
        Err(MumblePluginError::UnknownPlugin)
    ));
    assert!(matches!(
        manager.set_enabled("nobody", false).await,
        Err(MumblePluginError::UnknownPlugin)
    ));
}

/// #981: the sandbox is off after install; switching it starts the running plugin again, in
/// the sandbox, and the view says what it blocks. With the sandbox on, "Positional data"
/// restarts the plugin too, because reading game memory is decided at the start.
#[tokio::test(flavor = "multi_thread")]
async fn the_sandbox_switch_restarts_the_plugin_in_its_sandbox() {
    use mumcord_mumble_plugins::sandbox::{SandboxRequest, planned};

    let bench = Bench::new(true);
    let manager = bench.manager(None);
    install_and_run(&manager, &bench, "alpha").await;
    let alpha = view(&manager, "alpha").await;
    assert!(!alpha.sandbox);
    let first = helper_pid(&manager, "alpha").expect("a helper runs");

    manager
        .set_sandbox("alpha", true)
        .await
        .expect("sandbox on");
    wait_gone(first, SOON).await;
    wait_for_state(&manager, "alpha", MumblePluginState::Running).await;
    let alpha = view(&manager, "alpha").await;
    assert!(alpha.sandbox && alpha.enabled);
    let strict = planned(SandboxRequest { game_memory: false });
    assert_eq!(alpha.sandbox_limits, strict);
    assert!(lock(&manager.inner.state).slots["alpha"].sandbox == Some(strict));

    let second = helper_pid(&manager, "alpha").expect("a helper runs");
    manager
        .set_permission("alpha", MumblePluginPermission::Positional, true)
        .await
        .expect("positional on");
    wait_gone(second, SOON).await;
    wait_for_state(&manager, "alpha", MumblePluginState::Running).await;
    let positional = planned(SandboxRequest { game_memory: true });
    assert_eq!(view(&manager, "alpha").await.sandbox_limits, positional);

    let third = helper_pid(&manager, "alpha").expect("a helper runs");
    manager
        .set_sandbox("alpha", false)
        .await
        .expect("sandbox off");
    wait_gone(third, SOON).await;
    wait_for_state(&manager, "alpha", MumblePluginState::Running).await;
    assert!(!view(&manager, "alpha").await.sandbox);
    assert!(lock(&manager.inner.state).slots["alpha"].sandbox.is_none());
    assert!(matches!(
        manager.set_sandbox("nobody", true).await,
        Err(MumblePluginError::UnknownPlugin)
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crashed_plugin_stays_off() {
    let bench = Bench::new(true);
    let manager = bench.manager(Some(MODE_CRASH));
    install_and_run(&manager, &bench, "alpha").await;

    // The test plugin crashes on a join, not on the people announced while connecting.
    manager.broadcast_event(PluginEvent::ServerSynchronized { connection: 1 });
    manager.broadcast_event(user_added());
    wait_for_state(&manager, "alpha", MumblePluginState::StoppedAfterCrash).await;
    assert!(!bench.record("alpha").enabled);
    assert_eq!(manager.helper_crashes(), 1);
    assert!(lock(&manager.inner.state).slots.is_empty());

    // The next start of Mumcord does not start it again.
    let next = bench.manager(None);
    next.start().await;
    assert!(started_nothing(&next));
    let alpha = view(&next, "alpha").await;
    assert_eq!(alpha.state, MumblePluginState::StoppedAfterCrash);
    assert!(!alpha.enabled);
    assert_eq!(next.helper_crashes(), 0);

    // Only the user does, and that forgets the crash.
    next.set_enabled("alpha", true).await.expect("enable");
    wait_for_state(&next, "alpha", MumblePluginState::Running).await;
    next.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_that_hangs_is_ended_as_not_responding() {
    let bench = Bench::new(true);
    let manager = bench.manager_with(MumblePluginsConfig {
        timings: quick(),
        ..bench.config(Some(MODE_HANG))
    });
    install_and_run(&manager, &bench, "alpha").await;
    let pid = helper_pid(&manager, "alpha").expect("a helper runs");

    manager.broadcast_event(PluginEvent::ChannelEntered {
        connection: 1,
        user: 7,
        previous_channel: None,
        new_channel: 5,
    });
    wait_for_state(&manager, "alpha", MumblePluginState::NotResponding).await;
    assert!(!bench.record("alpha").enabled);
    wait_gone(pid, WAIT).await;
    // Not a crash: the helper was ended by Mumcord.
    assert_eq!(manager.helper_crashes(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_file_is_not_started_until_it_is_approved_again() {
    let bench = Bench::new(true);
    let manager = bench.manager(None);
    install(&manager, &bench, "alpha").await;
    let approved = bench.record("alpha").sha256;

    // One more byte at the end: still a library that loads, but not the approved file.
    let mut library = std::fs::read(bench.installed_file("alpha")).expect("installed file");
    library.push(0);
    std::fs::write(bench.installed_file("alpha"), library).expect("change the file");

    manager.set_enabled("alpha", true).await.expect("enable");
    let alpha = view(&manager, "alpha").await;
    assert_eq!(alpha.state, MumblePluginState::Changed);
    assert!(!alpha.enabled);
    assert!(lock(&manager.inner.state).slots.is_empty());

    let candidate = manager.approve_changed("alpha").await.expect("inspect");
    assert_eq!(candidate.id, "alpha");
    assert_ne!(candidate.sha256, approved);
    assert_eq!(
        candidate.installed.as_ref().map(|old| old.sha256.as_str()),
        Some(approved.as_str())
    );
    // Asking is not approving.
    assert_eq!(bench.record("alpha").sha256, approved);

    manager
        .install(&candidate.token, false)
        .await
        .expect("approve");
    assert_eq!(bench.record("alpha").sha256, candidate.sha256);
    let alpha = view(&manager, "alpha").await;
    assert_eq!(alpha.state, MumblePluginState::Off);
    assert!(alpha.abilities.is_some());

    manager.set_enabled("alpha", true).await.expect("enable");
    wait_for_state(&manager, "alpha", MumblePluginState::Running).await;
    manager.shutdown().await;

    // What a changed file could ask for is not shown as if it were approved.
    let mut library = std::fs::read(bench.installed_file("alpha")).expect("installed file");
    library.push(0);
    std::fs::write(bench.installed_file("alpha"), library).expect("change the file");
    assert_eq!(view(&bench.manager(None), "alpha").await.abilities, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_for_another_interface_version_is_incompatible() {
    let bench = Bench::new(true);
    let manager = bench.manager(Some(MODE_API_2));
    install(&manager, &bench, "alpha").await;
    manager.set_enabled("alpha", true).await.expect("enable");
    wait_for_state(&manager, "alpha", MumblePluginState::Incompatible).await;
    assert!(!bench.record("alpha").enabled);
    assert_eq!(manager.helper_crashes(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_that_cannot_start_cannot_load() {
    let bench = Bench::new(true);
    let manager = bench.manager(Some(MODE_INIT_FAILS));
    install(&manager, &bench, "alpha").await;
    manager.set_enabled("alpha", true).await.expect("enable");
    wait_for_state(&manager, "alpha", MumblePluginState::CannotLoad).await;
    assert!(!bench.record("alpha").enabled);

    // A library that is gone.
    install(&manager, &bench, "beta").await;
    std::fs::remove_file(bench.installed_file("beta")).expect("delete the library");
    manager.set_enabled("beta", true).await.expect("enable");
    let beta = view(&manager, "beta").await;
    assert_eq!(beta.state, MumblePluginState::CannotLoad);
    assert!(!beta.enabled);

    // An installation without the helper program.
    let bare = bench.manager_with(MumblePluginsConfig {
        helper: None,
        ..bench.config(None)
    });
    install(&bare, &bench, "gamma").await;
    bare.set_enabled("gamma", true).await.expect("enable");
    assert_eq!(
        view(&bare, "gamma").await.state,
        MumblePluginState::CannotLoad
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_plugin_stops_and_forgets_it() {
    let bench = Bench::new(true);
    let manager = bench.manager(None);
    install_and_run(&manager, &bench, "alpha").await;
    let pid = helper_pid(&manager, "alpha").expect("a helper runs");

    manager.remove("alpha").await.expect("remove");
    wait_gone(pid, SOON).await;
    assert!(manager.list().await.expect("list").is_empty());
    assert!(!bench.installed_file("alpha").exists());
    assert!(
        !bench
            .installed_file("alpha")
            .parent()
            .expect("folder")
            .exists()
    );
    assert!(
        lock(&bench.store)
            .mumble_plugin("alpha")
            .expect("read")
            .is_none()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn turning_the_switch_off_stops_every_plugin_and_keeps_its_switch() {
    let bench = Bench::new(true);
    let manager = bench.manager(None);
    install_and_run(&manager, &bench, "alpha").await;
    install_and_run(&manager, &bench, "beta").await;
    let pids = [
        helper_pid(&manager, "alpha").expect("alpha runs"),
        helper_pid(&manager, "beta").expect("beta runs"),
    ];

    let asked = Instant::now();
    manager.set_allowed(false).await;
    assert!(asked.elapsed() < Duration::from_secs(5));
    for pid in pids {
        wait_gone(pid, SOON).await;
    }
    assert!(!manager.allowed());
    for id in ["alpha", "beta"] {
        let plugin = view(&manager, id).await;
        assert_eq!(plugin.state, MumblePluginState::Off);
        assert!(plugin.enabled);
        assert!(bench.installed_file(id).exists());
    }

    manager.set_allowed(true).await;
    wait_for_state(&manager, "alpha", MumblePluginState::Running).await;
    wait_for_state(&manager, "beta", MumblePluginState::Running).await;

    let pids = [
        helper_pid(&manager, "alpha").expect("alpha runs"),
        helper_pid(&manager, "beta").expect("beta runs"),
    ];
    manager.shutdown().await;
    for pid in pids {
        wait_gone(pid, SOON).await;
    }
    assert!(bench.record("alpha").enabled);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_without_mumble_plugins_starts_nothing() {
    let bench = Bench::new(true);
    let first = bench.manager(None);
    install_and_run(&first, &bench, "alpha").await;
    first.shutdown().await;

    let manager = bench.manager_with(MumblePluginsConfig {
        no_mumble_plugins: true,
        ..bench.config(None)
    });
    manager.start().await;
    // Turning the switch off and on in such a run starts nothing either.
    manager.set_allowed(false).await;
    manager.set_allowed(true).await;
    assert!(started_nothing(&manager));
    assert!(matches!(
        manager.inspect(&bench.picked("beta")).await,
        Err(MumblePluginError::DisabledForRun)
    ));
    assert!(matches!(
        manager.set_enabled("alpha", true).await,
        Err(MumblePluginError::DisabledForRun)
    ));
    assert!(started_nothing(&manager));
    // Nothing stored changed: the next normal run starts the plugin again.
    let alpha = view(&manager, "alpha").await;
    assert_eq!(alpha.state, MumblePluginState::Off);
    assert!(alpha.enabled);
    assert!(
        lock(&bench.store)
            .settings()
            .expect("settings")
            .mumble_plugins_allowed
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_of_one_plugin_leaves_the_other_running() {
    let bench = Bench::new(true);
    let manager = bench.manager(None);
    install_and_run(&manager, &bench, "alpha").await;
    install_and_run(&manager, &bench, "beta").await;
    let alpha = helper_pid(&manager, "alpha").expect("alpha runs");
    let beta = helper_pid(&manager, "beta").expect("beta runs");

    let killed = Command::new("kill")
        .args(["-KILL", &alpha.to_string()])
        .status()
        .expect("run kill");
    assert!(killed.success());
    wait_for_state(&manager, "alpha", MumblePluginState::StoppedAfterCrash).await;
    assert_eq!(manager.helper_crashes(), 1);
    assert!(!bench.record("alpha").enabled);

    let other = view(&manager, "beta").await;
    assert_eq!(other.state, MumblePluginState::Running);
    assert!(other.enabled);
    assert_eq!(helper_pid(&manager, "beta"), Some(beta));
    assert!(!process_gone(beta));
    assert_eq!(manager.broadcast_event(user_added()), 1);

    // Stopping the survivor does not bring the crashed one back.
    manager.set_enabled("beta", false).await.expect("disable");
    wait_gone(beta, SOON).await;
    assert_eq!(
        view(&manager, "alpha").await.state,
        MumblePluginState::StoppedAfterCrash
    );
}

// Phase B (FR-19.40 … FR-19.57), through the real helper and the test plugin.

/// Stands in for the connected servers: connection 1 with the users 1 (the local user) and 2,
/// and records what the plugins asked Mumcord to do.
#[derive(Default)]
struct Recorder {
    acted: Mutex<Vec<ApiRequest>>,
}

impl MumbleApiSource for Recorder {
    fn answer(&self, _plugin_id: &str, request: ApiRequest) -> ApiResponse {
        match request {
            ApiRequest::GetActiveServerConnection => ApiResponse::Connection(1),
            ApiRequest::GetAllUsers { .. } => ApiResponse::Users(vec![1, 2]),
            ApiRequest::GetLocalUserId { .. } => ApiResponse::User(1),
            _ => ApiResponse::Error(ApiError::Generic),
        }
    }

    fn with_connections(&self, greet: &mut dyn FnMut(&[i32])) {
        greet(&[1]);
    }

    fn act(&self, _plugin_id: &str, request: ApiRequest) -> ApiResponse {
        let response = match &request {
            ApiRequest::GetMumbleSetting { .. } => ApiResponse::Double(0.5),
            _ => ApiResponse::Ok,
        };
        lock(&self.acted).push(request);
        response
    }

    fn connection_of_server(&self, _server_id: mumcord_store::ServerId) -> Option<i32> {
        Some(1)
    }
}

impl Recorder {
    fn acted(&self) -> Vec<ApiRequest> {
        lock(&self.acted).clone()
    }
}

impl Bench {
    fn phase_b(&self, tag: &str, recorder: &Arc<Recorder>) -> MumblePluginManager {
        let _ = std::fs::remove_file(result_file(&fixtures().helper, tag));
        let config = MumblePluginsConfig {
            helper: Some(phase_b_script(&fixtures().helper, tag)),
            ..MumblePluginsConfig::new(self.dir.path(), false)
        };
        MumblePluginManager::new(
            self.store.clone(),
            Runtime::current(),
            config,
            recorder.clone(),
        )
        .expect("manager")
    }
}

/// The lines of a phase B result file.
fn results(tag: &str) -> Vec<String> {
    std::fs::read_to_string(result_file(&fixtures().helper, tag))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Waits for a result line that starts with `start`.
async fn wait_for_line(tag: &str, start: &str) -> String {
    let started = Instant::now();
    loop {
        if let Some(line) = results(tag).into_iter().find(|l| l.starts_with(start)) {
            return line;
        }
        assert!(
            started.elapsed() < WAIT,
            "no `{start}` in {:?}",
            results(tag)
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The error code the test plugin recorded for an API call (`api <name> <code> …`).
fn code_of(tag: &str, name: &str) -> i32 {
    results(tag)
        .iter()
        .find_map(|line| {
            let mut parts = line.split_whitespace();
            (parts.next() == Some("api") && parts.next() == Some(name))
                .then(|| parts.next().and_then(|code| code.parse().ok()))
                .flatten()
        })
        .unwrap_or_else(|| panic!("no answer for {name} in {:?}", results(tag)))
}

fn is_action(request: &ApiRequest) -> bool {
    !matches!(
        request,
        ApiRequest::GetMumbleSetting { .. } | ApiRequest::PlaySample { .. }
    )
}

const ACTIONS: [&str; 7] = [
    "requestLocalUserTransmissionMode",
    "requestUserMove",
    "requestMicrophoneActivationOverwrite",
    "requestLocalMute",
    "requestLocalUserMute",
    "requestLocalUserDeaf",
    "requestSetLocalUserComment",
];

#[tokio::test(flavor = "multi_thread")]
async fn actions_need_act_for_me_and_reach_the_engine() {
    let bench = Bench::new(true);
    let recorder = Arc::new(Recorder::default());
    let manager = bench.phase_b("actions", &recorder);
    install_and_run(&manager, &bench, "actor").await;
    assert_eq!(
        view(&manager, "actor").await.permissions,
        MumblePluginPermissions::default()
    );
    wait_for_line("actions", "api playSample:null").await;
    for name in ACTIONS.iter().chain(&["setMumbleSetting_double:4"]) {
        assert_eq!(code_of("actions", name), abi::EC_GENERIC_ERROR, "{name}");
    }
    // Reading settings and playing a sample need no switch.
    assert!(recorder.acted().iter().all(|request| !is_action(request)));
    assert_eq!(code_of("actions", "getMumbleSetting_double:2"), abi::EC_OK);

    manager
        .set_permission("actor", MumblePluginPermission::Act, true)
        .await
        .expect("switch on");
    assert!(view(&manager, "actor").await.permissions.act);
    manager.set_enabled("actor", false).await.expect("stop");
    let _ = std::fs::remove_file(result_file(&fixtures().helper, "actions"));
    manager.set_enabled("actor", true).await.expect("start");
    wait_for_line("actions", "api playSample:null").await;
    for name in ACTIONS {
        assert_eq!(code_of("actions", name), abi::EC_OK, "{name}");
    }
    assert_eq!(code_of("actions", "setMumbleSetting_double:4"), abi::EC_OK);
    let acted = recorder.acted();
    assert!(acted.contains(&ApiRequest::RequestLocalUserMute { muted: true }));
    assert!(acted.contains(&ApiRequest::RequestUserMove {
        connection: 1,
        user: 1,
        channel: 5,
        password: Some("secret".into()),
    }));
    assert!(acted.iter().any(|request| matches!(
        request,
        ApiRequest::SetMumbleSetting {
            key: abi::SK_AUDIO_OUTPUT_PA_MAXIMUM_DISTANCE,
            ..
        }
    )));
    assert_eq!(manager.helper_crashes(), 0);
}

#[test]
fn actions_beyond_ten_per_second_are_refused() {
    let limit = RateLimit::new(gate::ACTIONS_PER_SECOND, gate::ACTIONS_PER_SECOND);
    let now = Instant::now();
    assert_eq!((0..11).filter(|_| limit.allow(now)).count(), 10);
}

#[tokio::test(flavor = "multi_thread")]
async fn plugin_data_needs_its_switch_keeps_mumcord_ids_and_is_limited() {
    let bench = Bench::new(true);
    let recorder = Arc::new(Recorder::default());
    let manager = bench.phase_b("messages", &recorder);
    install(&manager, &bench, "sender").await;
    manager
        .set_permission("sender", MumblePluginPermission::Messages, true)
        .await
        .expect("switch on");
    manager.set_enabled("sender", true).await.expect("start");
    wait_for_line("messages", "api sendData:flood").await;

    assert_eq!(code_of("messages", "sendData"), abi::EC_OK);
    assert_eq!(
        code_of("messages", "sendData:mumcord"),
        abi::EC_GENERIC_ERROR
    );
    assert_eq!(
        code_of("messages", "sendData:MUMCORD"),
        abi::EC_GENERIC_ERROR
    );
    assert_eq!(
        code_of("messages", "sendData:oversized"),
        abi::EC_DATA_TOO_BIG
    );
    assert_eq!(
        code_of("messages", "sendData:longID"),
        abi::EC_DATA_ID_TOO_LONG
    );
    let sent: Vec<String> = recorder
        .acted()
        .into_iter()
        .filter_map(|request| match request {
            ApiRequest::SendData { data_id, .. } => Some(data_id),
            _ => None,
        })
        .collect();
    assert!(
        sent.iter()
            .all(|id| !id.to_ascii_lowercase().starts_with("mumcord."))
    );
    // A burst of five, the first of them the plain message: four of the flood got through.
    assert_eq!(sent.len(), 5, "{sent:?}");
    assert_eq!(sent.iter().filter(|id| *id == "test.flood").count(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn plugin_data_is_not_sent_without_its_switch() {
    let bench = Bench::new(true);
    let recorder = Arc::new(Recorder::default());
    let manager = bench.phase_b("quiet", &recorder);
    install_and_run(&manager, &bench, "quiet").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        recorder
            .acted()
            .iter()
            .all(|request| !matches!(request, ApiRequest::SendData { .. }))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn received_data_reaches_plugins_with_the_switch_but_never_mumcord_ids() {
    let bench = Bench::new(true);
    let recorder = Arc::new(Recorder::default());
    let manager = bench.phase_b("receive", &recorder);
    install_and_run(&manager, &bench, "listener").await;
    let server: mumcord_store::ServerId = 1;
    manager
        .inner
        .deliver_data(server, 2, "test.off".into(), b"x".to_vec());
    manager
        .set_permission("listener", MumblePluginPermission::Messages, true)
        .await
        .expect("switch on");
    for id in [
        "mumcord.hello",
        "MUMCORD.p.dice",
        " mumcord.screen",
        "test.chat",
    ] {
        manager
            .inner
            .deliver_data(server, 2, id.into(), b"hi".to_vec());
    }
    let line = wait_for_line("receive", "event onReceiveData").await;
    assert_eq!(line, "event onReceiveData 1 2 test.chat hi");
    let received: Vec<String> = results("receive")
        .into_iter()
        .filter(|l| l.starts_with("event onReceiveData"))
        .collect();
    assert_eq!(received.len(), 1, "{received:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn key_events_need_the_switch_and_stop_at_password_fields() {
    let bench = Bench::new(true);
    let recorder = Arc::new(Recorder::default());
    let manager = bench.phase_b("keys", &recorder);
    install_and_run(&manager, &bench, "keys").await;
    manager.key_event(65, true);
    manager
        .set_permission("keys", MumblePluginPermission::Keyboard, true)
        .await
        .expect("switch on");
    manager.set_password_focus(true);
    manager.key_event(66, true);
    manager.set_password_focus(false);
    manager.key_event(67, true);
    manager.key_event(67, false);
    wait_for_line("keys", "event onKeyEvent 67 false").await;
    let keys: Vec<String> = results("keys")
        .into_iter()
        .filter(|l| l.starts_with("event onKeyEvent"))
        .collect();
    assert_eq!(
        keys,
        ["event onKeyEvent 67 true", "event onKeyEvent 67 false"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn window_keys_arrive_with_upstream_codes() {
    let bench = Bench::new(true);
    let recorder = Arc::new(Recorder::default());
    let manager = bench.phase_b("winkeys", &recorder);
    install_and_run(&manager, &bench, "winkeys").await;
    manager
        .set_permission("winkeys", MumblePluginPermission::Keyboard, true)
        .await
        .expect("switch on");
    manager.window_key_event("a", true);
    manager.window_key_event("MediaPlayPause", true);
    manager.window_key_event("a", false);
    manager.window_key_event("Escape", true);
    manager.window_key_event("F5", false);
    wait_for_line("winkeys", "event onKeyEvent 260 false").await;
    let keys: Vec<String> = results("winkeys")
        .into_iter()
        .filter(|l| l.starts_with("event onKeyEvent"))
        .collect();
    assert_eq!(
        keys,
        [
            "event onKeyEvent 65 true",
            "event onKeyEvent 65 false",
            "event onKeyEvent 27 true",
            "event onKeyEvent 260 false"
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reported_update_is_shown_as_an_address_only() {
    let bench = Bench::new(true);
    let recorder = Arc::new(Recorder::default());
    let manager = bench.phase_b("update", &recorder);
    install_and_run(&manager, &bench, "updater").await;
    let started = Instant::now();
    while view(&manager, "updater").await.update_url.is_none() {
        assert!(started.elapsed() < WAIT, "no update reported");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        view(&manager, "updater").await.update_url.as_deref(),
        Some("https://example.invalid/plugin-update")
    );
    wait_for_line("update", "call getUpdateDownloadURL").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn positions_come_only_with_the_switch_and_while_asked_for() {
    let bench = Bench::new(true);
    let recorder = Arc::new(Recorder::default());
    let manager = bench.phase_b("positional", &recorder);
    // The game the test plugin looks for: a copy of `sleep` under its name.
    let game = bench.dir.path().join("mumcord-test-game");
    std::fs::copy("/bin/sleep", &game).expect("copy sleep");
    // Another test may start a process while the copy is still open for writing; that process
    // holds it open for a moment, and until then the copy cannot be started ("Text file busy").
    let started = Instant::now();
    let mut running = loop {
        match Command::new(&game).arg("60").spawn() {
            Ok(child) => break child,
            Err(e)
                if e.kind() == std::io::ErrorKind::ExecutableFileBusy
                    && started.elapsed() < WAIT =>
            {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(e) => panic!("start the game: {e}"),
        }
    };
    install_and_run(&manager, &bench, "gamer").await;
    let mut source = manager.position_source();
    let fetch_for = |source: &mut Box<dyn mumcord_positional::PositionSource>, limit| {
        let started = Instant::now();
        loop {
            if let Some(fetch) = source.fetch(Instant::now()) {
                return Some(fetch);
            }
            if started.elapsed() > limit {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let mut off = manager.position_source();
    assert!(tokio::task::block_in_place(|| fetch_for(&mut off, Duration::from_secs(1))).is_none());
    manager
        .set_permission("gamer", MumblePluginPermission::Positional, true)
        .await
        .expect("switch on");
    let fetch = tokio::task::block_in_place(|| fetch_for(&mut source, WAIT)).expect("positions");
    assert_eq!(fetch.data.context, b"mumcord-test:test-context");
    assert!(view(&manager, "gamer").await.delivering_positions);
    drop(source);
    assert!(!view(&manager, "gamer").await.delivering_positions);
    let _ = running.kill();
    let _ = running.wait();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_without_the_optional_functions_keeps_running() {
    let bench = Bench::new(true);
    let recorder = Arc::new(Recorder::default());
    let manager = bench.phase_b("bare", &recorder);
    let picked = bench.dir.path().join("libbare.so");
    std::fs::copy(&fixtures().minimal, &picked).expect("copy");
    let candidate = manager.inspect(&picked).await.expect("inspect");
    manager
        .install(&candidate.token, false)
        .await
        .expect("install");
    for permission in [
        MumblePluginPermission::Act,
        MumblePluginPermission::Messages,
        MumblePluginPermission::Keyboard,
        MumblePluginPermission::Positional,
    ] {
        manager
            .set_permission("bare", permission, true)
            .await
            .expect("switch on");
    }
    manager.set_enabled("bare", true).await.expect("start");
    wait_for_state(&manager, "bare", MumblePluginState::Running).await;
    manager.key_event(65, true);
    manager
        .inner
        .deliver_data(1, 2, "test.chat".into(), b"hi".to_vec());
    let mut source = manager.position_source();
    for _ in 0..20 {
        assert!(source.fetch(Instant::now()).is_none());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let bare = view(&manager, "bare").await;
    assert_eq!(bare.state, MumblePluginState::Running);
    assert_eq!(bare.update_url, None);
    assert!(!bare.delivering_positions);
    assert_eq!(manager.helper_crashes(), 0);
}

/// The bridge the manager put into use for `id`, if its audio runs.
fn audio_bridge(manager: &MumblePluginManager, id: &str) -> Option<Arc<AudioBridge>> {
    lock(&manager.inner.state)
        .slots
        .get(id)
        .and_then(|slot| slot.audio.clone())
        .filter(|bridge| bridge.lanes() != 0)
}

async fn wait_for_audio(manager: &MumblePluginManager, id: &str) -> Arc<AudioBridge> {
    let started = Instant::now();
    loop {
        if let Some(bridge) = audio_bridge(manager, id) {
            return bridge;
        }
        assert!(started.elapsed() < WAIT, "the audio of {id} never started");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// AC-19.40 in the engine: the switch starts and ends the plugin's audio; while it is on the
/// audio threads find the plugin in the hub and get the microphone back halved.
#[tokio::test(flavor = "multi_thread")]
async fn audio_access_starts_and_ends_the_plugins_audio() {
    let bench = Bench::new(true);
    let recorder = Arc::new(Recorder::default());
    let manager = bench.phase_b("gain", &recorder);
    let hub = manager.inner.audio.clone();
    install_and_run(&manager, &bench, "gain").await;
    // Off: told at the start, and no audio callback ever runs.
    wait_for_line("gain", "call deactivateFeatures 3").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(hub.is_empty());
    assert!(audio_bridge(&manager, "gain").is_none());

    manager
        .set_permission("gain", MumblePluginPermission::Audio, true)
        .await
        .expect("switch on");
    let plugin = view(&manager, "gain").await;
    assert!(plugin.permissions.audio && plugin.audio_confirmed);
    wait_for_audio(&manager, "gain").await;
    assert!(!hub.is_empty());
    let mut tap = hub.input_tap();
    let mut halved = 0;
    for n in 1..30_i16 {
        let mut frame = [f32::from(n * 64) / 32768.0; mumcord_audio::FRAME_SAMPLES];
        tap.process(&mut frame, true);
        if frame == [f32::from((n - 1) * 32) / 32768.0; mumcord_audio::FRAME_SAMPLES] {
            halved += 1;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(halved >= 20, "only {halved} of 29 frames were halved");
    wait_for_line("gain", "audio onAudioInput 480 1 48000 true").await;

    manager
        .set_permission("gain", MumblePluginPermission::Audio, false)
        .await
        .expect("switch off");
    assert!(hub.is_empty());
    assert!(audio_bridge(&manager, "gain").is_none());
    wait_for_line("gain", "call deactivateFeatures 2").await;
    let mut frame = [0.25; mumcord_audio::FRAME_SAMPLES];
    tap.process(&mut frame, true);
    assert_eq!(frame, [0.25; mumcord_audio::FRAME_SAMPLES]);
    assert_eq!(
        view(&manager, "gain").await.state,
        MumblePluginState::Running
    );
}

/// AC-19.41 in the engine: a plugin that takes 20 ms per frame gets "Audio access" turned off
/// within seconds, keeps running and shows why; turning it on again clears that.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_audio_plugin_loses_audio_access_and_keeps_running() {
    let bench = Bench::new(true);
    let recorder = Arc::new(Recorder::default());
    let manager = bench.phase_b("slow", &recorder);
    let hub = manager.inner.audio.clone();
    install_and_run(&manager, &bench, "slow").await;
    manager
        .set_permission("slow", MumblePluginPermission::Audio, true)
        .await
        .expect("switch on");
    wait_for_audio(&manager, "slow").await;
    let mut tap = hub.input_tap();
    let started = Instant::now();
    let mut previous = [0.0; mumcord_audio::FRAME_SAMPLES];
    while !view(&manager, "slow").await.audio_too_slow {
        assert!(
            started.elapsed() < Duration::from_secs(15),
            "the slow plugin kept its audio access"
        );
        // Every frame passes unchanged, a frame late while the plugin has the lane.
        let original = [started.elapsed().as_secs_f32() / 100.0; mumcord_audio::FRAME_SAMPLES];
        let mut frame = original;
        tap.process(&mut frame, true);
        assert!(frame == previous || frame == original);
        previous = original;
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let plugin = view(&manager, "slow").await;
    assert!(!plugin.permissions.audio);
    assert_eq!(plugin.state, MumblePluginState::Running);
    assert!(!bench.record("slow").allow_audio);
    assert!(hub.is_empty());
    wait_for_line("slow", "call deactivateFeatures 2").await;

    manager
        .set_permission("slow", MumblePluginPermission::Audio, true)
        .await
        .expect("switch on again");
    assert!(!view(&manager, "slow").await.audio_too_slow);
}
