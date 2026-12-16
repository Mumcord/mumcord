//! Game plugins with the real helper program and the Game test plugin of `mumcord-positional`
//! (`examples/test_plugin.rs`), spec 19 section 16.9: AC-19.50 … AC-19.59 as far as they hold
//! below the UI. The "game" the test plugin looks for is this test program.
//!
//! Linux only: the tests look into `/proc` for helpers and for libraries mapped into this
//! process.

use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;
use std::time::Instant;

use mumcord_mumble_plugins::inspect::sha256_hex;
use tempfile::TempDir;

use super::*;

/// Generous: other builds may keep the machine busy while the tests run.
const WAIT: Duration = Duration::from_secs(30);

struct Fixtures {
    helper: PathBuf,
    plugin: PathBuf,
}

/// The helper program and the test plugin, built on demand: they belong to other packages.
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
                "-p",
                "mumcord-positional",
                "--example",
                "test_plugin",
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
        let stdout = String::from_utf8_lossy(&build.stdout);
        let artifact = |name: &str| {
            stdout
                .split('"')
                .filter(|part| part.ends_with(name))
                .map(PathBuf::from)
                .find(|path| path.is_file())
                .unwrap_or_else(|| panic!("cargo reported no {name}: {stdout}"))
        };
        Fixtures {
            helper: artifact("/mumcord-mumble-plugin-host"),
            plugin: artifact("/libtest_plugin.so"),
        }
    })
}

/// The name this test program has in the list of running programs.
fn this_program() -> String {
    let arg0 = std::env::args().next().expect("argv[0]");
    Path::new(&arg0)
        .file_name()
        .expect("file name")
        .to_string_lossy()
        .into_owned()
}

/// The checks of a protected installation (AC-19.58): nothing is writable, not elevated.
struct OutOfReach;

impl FolderAccess for OutOfReach {
    fn writable(&self, _path: &Path) -> bool {
        false
    }

    fn elevated(&self) -> bool {
        false
    }
}

/// A data folder with a store and a Game plugin folder, as one installation has it.
struct Bench {
    dir: TempDir,
    store: Arc<Mutex<Store>>,
}

impl Bench {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir_all(dir.path().join("plugins")).expect("plugin folder");
        let store = Store::open(dir.path()).expect("store");
        Self {
            dir,
            store: Arc::new(Mutex::new(store)),
        }
    }

    fn plugins(&self) -> PathBuf {
        self.dir.path().join("plugins")
    }

    fn marker(&self, id: &str) -> PathBuf {
        self.dir.path().join(format!("{id}.loaded"))
    }

    /// Copies the test plugin in as `lib<id>.so` with its settings file; returns its path.
    fn add_plugin(&self, id: &str, mode: &str) -> PathBuf {
        let path = self.plugins().join(format!("lib{id}.so"));
        std::fs::copy(&fixtures().plugin, &path).expect("copy the test plugin");
        self.configure(&path, id, mode);
        path
    }

    fn configure(&self, path: &Path, id: &str, mode: &str) {
        let mut conf = path.as_os_str().to_owned();
        conf.push(".conf");
        std::fs::write(
            conf,
            format!(
                "game={}\nmode={mode}\nload_marker={}\n",
                this_program(),
                self.marker(id).display()
            ),
        )
        .expect("write the plugin's settings");
    }

    fn config(&self, kind: FolderKind, access: Arc<dyn FolderAccess>) -> GamePluginsConfig {
        GamePluginsConfig {
            dirs: vec![PluginDir {
                path: self.plugins(),
                kind,
            }],
            helper: Some(fixtures().helper.clone()),
            no_mumble_plugins: false,
            timings: Timings::default(),
            access,
        }
    }

    fn manager_with(&self, config: GamePluginsConfig) -> GamePluginManager {
        GamePluginManager::new(self.store.clone(), Runtime::current(), config)
    }

    fn manager(&self) -> GamePluginManager {
        self.manager_with(self.config(FolderKind::Mumcord, Arc::new(SystemAccess)))
    }

    fn enabled(&self) -> Vec<String> {
        lock(&self.store)
            .settings()
            .expect("settings")
            .enabled_plugins
    }

    /// What the settings page does when the switch goes on or off.
    fn set_enabled(&self, ids: &[&str]) {
        let store = lock(&self.store);
        let mut settings = store.settings().expect("settings");
        settings.enabled_plugins = ids.iter().map(|id| (*id).to_owned()).collect();
        store.save_settings(&settings).expect("save settings");
    }

    fn approval(&self, id: &str) -> Option<GamePluginApproval> {
        lock(&self.store).game_plugin_approval(id).expect("read")
    }
}

async fn view(manager: &GamePluginManager, id: &str) -> GamePluginView {
    manager
        .list()
        .await
        .expect("list")
        .into_iter()
        .find(|plugin| plugin.id == id)
        .unwrap_or_else(|| panic!("{id} is not listed"))
}

/// Confirms the plugin's file in the consent dialog and turns it on, as the app does.
async fn confirm(manager: &GamePluginManager, bench: &Bench, id: &str) {
    let candidate = manager.consent(id).await.expect("consent");
    assert_eq!(
        manager.approve(&candidate.token).await.expect("approve"),
        id
    );
    let mut enabled = bench.enabled();
    enabled.push(id.to_owned());
    let enabled: Vec<&str> = enabled.iter().map(String::as_str).collect();
    bench.set_enabled(&enabled);
    manager.apply().await;
}

/// The pid of the plugin's running helper, once it runs.
async fn running_helper(manager: &GamePluginManager, id: &str) -> u32 {
    let deadline = Instant::now() + WAIT;
    loop {
        let pid = {
            let state = lock(&manager.inner.state);
            state
                .slots
                .get(id)
                .filter(|slot| slot.phase == Phase::Running)
                .and_then(|slot| slot.process.as_ref().map(|p| p.pid()))
        };
        if let Some(pid) = pid {
            return pid;
        }
        assert!(Instant::now() < deadline, "{id} never ran");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn no_helper(manager: &GamePluginManager) -> bool {
    lock(&manager.inner.state).slots.is_empty()
}

/// Whether the process is gone (a zombie counts as gone).
fn process_gone(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat
            .rsplit_once(") ")
            .is_some_and(|(_, rest)| rest.starts_with('Z')),
        Err(_) => true,
    }
}

async fn wait_gone(pid: u32, limit: Duration) {
    let deadline = Instant::now() + limit;
    while !process_gone(pid) {
        assert!(Instant::now() < deadline, "helper {pid} still runs");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn wait_for_state(manager: &GamePluginManager, id: &str, wanted: GamePluginState) {
    let deadline = Instant::now() + WAIT;
    loop {
        let state = view(manager, id).await.state;
        if state == wanted {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{id} stays {state:?}, not {wanted:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Polls the source like the engine does until it delivers.
async fn first_positions(source: &mut Box<dyn PositionSource>) -> mumcord_positional::Fetch {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(fetch) = source.fetch(Instant::now()) {
            return fetch;
        }
        assert!(
            Instant::now() < deadline,
            "the plugin never delivered positions"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// AC-19.52: no code path of Mumcord opens a Game plugin library.
fn mapped_here(path: &Path) -> bool {
    std::fs::read_to_string("/proc/self/maps")
        .expect("maps")
        .contains(&*path.to_string_lossy())
}

/// AC-19.50, AC-19.51: the list and the dialog read the file only.
#[tokio::test(flavor = "multi_thread")]
async fn listing_and_the_dialog_read_the_file_without_loading_it() {
    let bench = Bench::new();
    let path = bench.add_plugin("test_plugin", "normal");
    std::fs::write(bench.plugins().join("readme.txt"), b"not a plugin").expect("write");
    let manager = bench.manager();
    manager.open(&[], true).await.expect("open");

    let plugins = manager.list().await.expect("list");
    assert_eq!(plugins.len(), 1);
    let plugin = &plugins[0];
    assert_eq!(plugin.id, "test_plugin");
    assert_eq!(plugin.file_name, "libtest_plugin.so");
    assert_eq!(plugin.folder, bench.plugins());
    assert_eq!(plugin.folder_kind, FolderKind::Mumcord);
    assert_eq!(plugin.state, GamePluginState::NeedsConfirmation);
    assert_eq!(
        (plugin.reported_name.as_deref(), plugin.enabled),
        (None, false)
    );

    let bytes = std::fs::read(&path).expect("read");
    let candidate = manager.consent("test_plugin").await.expect("consent");
    assert_eq!(candidate.file_name, "libtest_plugin.so");
    assert_eq!(candidate.folder, bench.plugins());
    assert_eq!(candidate.size, bytes.len() as u64);
    assert_eq!(candidate.sha256, sha256_hex(&bytes));
    assert!(!candidate.protected);
    manager.cancel(&candidate.token);
    assert!(matches!(
        manager.approve(&candidate.token).await,
        Err(GamePluginError::UnknownToken)
    ));
    // Turning it on without the dialog is refused.
    assert!(matches!(
        manager.prepare_enable("test_plugin").await,
        Err(GamePluginError::NeedsConfirmation)
    ));

    assert!(
        !bench.marker("test_plugin").exists(),
        "the library was loaded"
    );
    assert!(no_helper(&manager));
    assert!(!mapped_here(&path));
    assert!(bench.approval("test_plugin").is_none());
}

/// AC-19.52 … AC-19.54 and FR-19.92: after the confirmation the plugin runs in a helper
/// while positional audio is on, delivers positions and reports its name.
#[tokio::test(flavor = "multi_thread")]
async fn a_confirmed_plugin_runs_in_its_helper_only_while_positional_audio_is_on() {
    let bench = Bench::new();
    let path = bench.add_plugin("test_plugin", "normal");
    let manager = bench.manager();
    manager.open(&[], true).await.expect("open");
    confirm(&manager, &bench, "test_plugin").await;
    let pid = running_helper(&manager, "test_plugin").await;
    let loaded_by: u32 = std::fs::read_to_string(bench.marker("test_plugin"))
        .expect("the helper loaded the plugin")
        .parse()
        .expect("pid");
    assert_eq!(loaded_by, pid);

    let mut source = manager.position_source();
    let fetch = first_positions(&mut source).await;
    assert_eq!(fetch.source, "Mumcord Test Game");
    assert_eq!(fetch.data.context, b"Mumcord Test Game\0test-context");
    assert_eq!(fetch.data.identity, "tester");
    assert_eq!(fetch.data.avatar.position, [1.0, 2.0, 3.0]);
    wait_for_state(
        &manager,
        "test_plugin",
        GamePluginState::DeliveringPositions,
    )
    .await;
    let plugin = view(&manager, "test_plugin").await;
    assert_eq!(plugin.reported_name.as_deref(), Some("Mumcord Test Game"));
    assert_eq!(plugin.reported_version.as_deref(), Some("1.2.3"));
    assert_eq!(plugin.origin, Some(GamePluginOrigin::Confirmed));

    // AC-19.54: off ends the helper within 5 seconds; on starts it again.
    let off = Instant::now();
    manager.set_positional(false).await;
    wait_gone(pid, Duration::from_secs(5).saturating_sub(off.elapsed())).await;
    assert!(no_helper(&manager));
    manager.set_positional(true).await;
    let again = running_helper(&manager, "test_plugin").await;
    assert_ne!(again, pid);
    drop(source);
    manager.shutdown().await;
    wait_gone(again, WAIT).await;

    // AC-19.53: after a restart it is on without a dialog and keeps its name while off.
    let restarted = bench.manager();
    restarted.open(&[], false).await.expect("open");
    let plugin = view(&restarted, "test_plugin").await;
    assert!(plugin.enabled);
    assert_eq!(plugin.state, GamePluginState::On);
    assert_eq!(plugin.reported_name.as_deref(), Some("Mumcord Test Game"));
    assert!(no_helper(&restarted));
    restarted.set_positional(true).await;
    running_helper(&restarted, "test_plugin").await;
    restarted.shutdown().await;

    assert!(!mapped_here(&path), "Mumcord itself loaded the plugin");
}

/// FR-19.92: turned on while positional audio is off, the plugin starts once to report its
/// name and is ended right after.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_file_reports_its_name_once_while_positional_audio_is_off() {
    let bench = Bench::new();
    bench.add_plugin("test_plugin", "normal");
    let manager = bench.manager();
    manager.open(&[], false).await.expect("open");
    confirm(&manager, &bench, "test_plugin").await;
    let deadline = Instant::now() + WAIT;
    while bench
        .approval("test_plugin")
        .and_then(|a| a.reported_name)
        .is_none()
    {
        assert!(
            Instant::now() < deadline,
            "the plugin never reported its name"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let deadline = Instant::now() + WAIT;
    while !no_helper(&manager) {
        assert!(Instant::now() < deadline, "the probe never ended");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let plugin = view(&manager, "test_plugin").await;
    assert_eq!(plugin.state, GamePluginState::On);
    assert_eq!(plugin.reported_name.as_deref(), Some("Mumcord Test Game"));
    // It does not start again while positional audio stays off.
    manager.apply().await;
    assert!(no_helper(&manager));
}

/// AC-19.55: a changed file in a folder the user can write is not started until it is
/// confirmed again.
#[tokio::test(flavor = "multi_thread")]
async fn a_changed_file_asks_again() {
    let bench = Bench::new();
    let path = bench.add_plugin("test_plugin", "normal");
    let manager = bench.manager();
    manager.open(&[], true).await.expect("open");
    confirm(&manager, &bench, "test_plugin").await;
    running_helper(&manager, "test_plugin").await;
    manager.shutdown().await;

    let mut bytes = std::fs::read(&path).expect("read");
    bytes.push(0);
    std::fs::write(&path, &bytes).expect("change one byte");
    let restarted = bench.manager();
    restarted.open(&[], true).await.expect("open");
    let plugin = view(&restarted, "test_plugin").await;
    assert_eq!(plugin.state, GamePluginState::Changed);
    assert!(!plugin.enabled);
    assert!(no_helper(&restarted));
    assert!(matches!(
        restarted.prepare_enable("test_plugin").await,
        Err(GamePluginError::NeedsConfirmation)
    ));

    let candidate = restarted.consent("test_plugin").await.expect("consent");
    assert_eq!(candidate.sha256, sha256_hex(&bytes));
    restarted.approve(&candidate.token).await.expect("approve");
    restarted.apply().await;
    running_helper(&restarted, "test_plugin").await;
    restarted.shutdown().await;
}

/// AC-19.58: in a protected Mumble installation the approval follows a changed file.
#[tokio::test(flavor = "multi_thread")]
async fn an_approval_follows_an_update_of_a_protected_installation() {
    let bench = Bench::new();
    let path = bench.add_plugin("test_plugin", "normal");
    let protected =
        bench.manager_with(bench.config(FolderKind::MumbleInstallation, Arc::new(OutOfReach)));
    protected.open(&[], false).await.expect("open");
    let candidate = protected.consent("test_plugin").await.expect("consent");
    assert!(candidate.protected);
    protected.approve(&candidate.token).await.expect("approve");
    bench.set_enabled(&["test_plugin"]);

    let mut bytes = std::fs::read(&path).expect("read");
    bytes.push(0);
    std::fs::write(&path, &bytes).expect("update the file");
    protected.set_positional(true).await;
    running_helper(&protected, "test_plugin").await;
    let approval = bench.approval("test_plugin").expect("approval");
    assert_eq!(approval.sha256, sha256_hex(&bytes));
    assert_eq!(approval.origin, GamePluginOrigin::FollowedProtectedUpdate);
    let plugin = view(&protected, "test_plugin").await;
    assert!(plugin.updated_by_installation);
    assert_eq!(
        plugin.origin,
        Some(GamePluginOrigin::FollowedProtectedUpdate)
    );
    protected.shutdown().await;

    // The same folder within the user's reach asks again.
    bytes.push(0);
    std::fs::write(&path, &bytes).expect("change the file again");
    let writable =
        bench.manager_with(bench.config(FolderKind::MumbleInstallation, Arc::new(SystemAccess)));
    writable.open(&[], true).await.expect("open");
    assert_eq!(
        view(&writable, "test_plugin").await.state,
        GamePluginState::Changed
    );
    assert!(no_helper(&writable));
}

/// AC-19.56: a crash ends only the helper; the plugin is off and stays off after a restart.
#[tokio::test(flavor = "multi_thread")]
async fn a_crash_in_fetch_turns_the_plugin_off_for_good() {
    let bench = Bench::new();
    bench.add_plugin("test_plugin", "crash_in_fetch");
    let manager = bench.manager();
    manager.open(&[], true).await.expect("open");
    confirm(&manager, &bench, "test_plugin").await;
    let pid = running_helper(&manager, "test_plugin").await;
    let mut source = manager.position_source();
    let deadline = Instant::now() + WAIT;
    while view(&manager, "test_plugin").await.state != GamePluginState::StoppedAfterCrash {
        assert_eq!(source.fetch(Instant::now()), None);
        assert!(Instant::now() < deadline, "the crash was never noticed");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    wait_gone(pid, WAIT).await;
    assert_eq!(manager.helper_crashes(), 1);
    assert!(bench.enabled().is_empty());
    assert!(!view(&manager, "test_plugin").await.enabled);
    assert_eq!(source.fetch(Instant::now()), None);

    let restarted = bench.manager();
    restarted.open(&[], true).await.expect("open");
    assert_eq!(
        view(&restarted, "test_plugin").await.state,
        GamePluginState::StoppedAfterCrash
    );
    assert!(no_helper(&restarted));
}

/// AC-19.56: a plugin that hangs in fetch is "Not responding" within 10 seconds.
#[tokio::test(flavor = "multi_thread")]
async fn a_hang_in_fetch_ends_the_helper_within_ten_seconds() {
    let bench = Bench::new();
    bench.add_plugin("test_plugin", "hang_in_fetch");
    let manager = bench.manager();
    manager.open(&[], true).await.expect("open");
    confirm(&manager, &bench, "test_plugin").await;
    let pid = running_helper(&manager, "test_plugin").await;
    let mut source = manager.position_source();
    let started = Instant::now();
    loop {
        source.fetch(Instant::now());
        if view(&manager, "test_plugin").await.state == GamePluginState::NotResponding {
            break;
        }
        // The first fetch happens once the game was found, two seconds at most.
        assert!(
            started.elapsed() < Duration::from_secs(12),
            "not reported as not responding in time"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    wait_gone(pid, Duration::from_secs(2)).await;
    assert!(bench.enabled().is_empty());
}

/// AC-19.57: plugins turned on before phase D are carried over once, without a dialog; a
/// second copy that was off needs a confirmation.
#[tokio::test(flavor = "multi_thread")]
async fn plugins_turned_on_before_the_update_are_carried_over_once() {
    let bench = Bench::new();
    bench.add_plugin("test_plugin", "normal");
    bench.add_plugin("test_plugin_b", "normal");
    {
        // What the migration to schema v40 leaves for a profile with Game plugins turned on;
        // ids followed the file name's letter case before.
        let store = lock(&bench.store);
        let mut settings = store.settings().expect("settings");
        settings.enabled_plugins = vec!["Test_Plugin".into(), "gone".into()];
        store.save_settings(&settings).expect("save");
        store
            .set_game_plugin_carry_over(&settings.enabled_plugins)
            .expect("carry over");
    }
    let manager = bench.manager();
    manager.open(&[], true).await.expect("open");
    assert_eq!(bench.enabled(), ["test_plugin"]);
    let approval = bench.approval("test_plugin").expect("carried over");
    assert_eq!(approval.origin, GamePluginOrigin::CarriedOver);
    assert!(bench.approval("test_plugin_b").is_none());
    {
        let store = lock(&bench.store);
        assert_eq!(store.game_plugin_carry_over().expect("carry over"), [""; 0]);
        assert!(
            !store.settings().expect("settings").game_plugins_notice_seen,
            "the information line is shown"
        );
    }

    running_helper(&manager, "test_plugin").await;
    let mut source = manager.position_source();
    assert_eq!(
        first_positions(&mut source).await.source,
        "Mumcord Test Game"
    );
    assert_eq!(
        view(&manager, "test_plugin_b").await.state,
        GamePluginState::NeedsConfirmation
    );
    drop(source);
    manager.shutdown().await;

    // A second start carries nothing over again.
    let restarted = bench.manager();
    restarted.open(&[], false).await.expect("open");
    assert_eq!(bench.enabled(), ["test_plugin"]);
    assert_eq!(
        bench.approval("test_plugin").expect("approval").approved_at,
        approval.approved_at
    );
    assert!(bench.approval("test_plugin_b").is_none());
}

/// AC-19.59, FR-19.85: `--no-mumble-plugins` starts no Game plugin helper, and a Game plugin
/// with the id of an installed Mumble plugin is never started here.
#[tokio::test(flavor = "multi_thread")]
async fn no_helper_runs_without_native_plugins_or_for_a_managed_id() {
    let bench = Bench::new();
    bench.add_plugin("test_plugin", "normal");
    let manager = bench.manager();
    manager.open(&[], false).await.expect("open");
    let candidate = manager.consent("test_plugin").await.expect("consent");
    manager.approve(&candidate.token).await.expect("approve");
    bench.set_enabled(&["test_plugin"]);
    manager.shutdown().await;

    let stopped = bench.manager_with(GamePluginsConfig {
        no_mumble_plugins: true,
        ..bench.config(FolderKind::Mumcord, Arc::new(SystemAccess))
    });
    stopped.open(&[], true).await.expect("open");
    assert!(stopped.disabled_for_run());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(no_helper(&stopped));
    assert!(!bench.marker("test_plugin").exists());

    let managed = bench.manager();
    managed
        .open(&["TEST_PLUGIN".to_owned()], true)
        .await
        .expect("open");
    let plugin = view(&managed, "test_plugin").await;
    assert_eq!(plugin.state, GamePluginState::ManagedElsewhere);
    assert!(!plugin.enabled);
    assert!(matches!(
        managed.prepare_enable("test_plugin").await,
        Err(GamePluginError::ManagedElsewhere)
    ));
    assert!(no_helper(&managed));
    // Released again, it starts as the settings say.
    managed.set_managed_elsewhere(&[]).await;
    running_helper(&managed, "test_plugin").await;
    managed.shutdown().await;
}

/// FR-19.94 and the list: why an approved plugin does not run, until the user turns it on
/// again.
#[tokio::test(flavor = "multi_thread")]
async fn the_list_shows_why_an_approved_plugin_does_not_run() {
    let bench = Bench::new();
    bench.add_plugin("test_plugin", "normal");
    let manager = bench.manager();
    manager.open(&[], false).await.expect("open");
    assert!(!manager.disabled_for_run());
    let mut changes = manager.subscribe();
    changes.mark_unchanged();
    let candidate = manager.consent("test_plugin").await.expect("consent");
    manager.approve(&candidate.token).await.expect("approve");
    assert!(changes.has_changed().expect("watch"));
    assert_eq!(
        view(&manager, "test_plugin").await.state,
        GamePluginState::Off
    );
    for (problem, state) in [
        (
            GamePluginProblem::Incompatible,
            GamePluginState::Incompatible,
        ),
        (GamePluginProblem::CannotLoad, GamePluginState::CannotLoad),
        (GamePluginProblem::Crash, GamePluginState::StoppedAfterCrash),
        (
            GamePluginProblem::NotResponding,
            GamePluginState::NotResponding,
        ),
    ] {
        lock(&bench.store)
            .set_game_plugin_problem("test_plugin", Some(problem))
            .expect("problem");
        assert_eq!(view(&manager, "test_plugin").await.state, state);
    }
    // Turning it on again clears the problem.
    manager
        .prepare_enable("test_plugin")
        .await
        .expect("prepare");
    assert_eq!(
        view(&manager, "test_plugin").await.state,
        GamePluginState::Off
    );
    assert!(matches!(
        manager.prepare_enable("unknown").await,
        Err(GamePluginError::Unknown)
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_dialog_keeps_four_files_waiting_and_none_of_a_managed_plugin() {
    let bench = Bench::new();
    bench.add_plugin("test_plugin", "normal");
    let manager = bench.manager();
    manager.open(&[], false).await.expect("open");
    let mut tokens = Vec::new();
    for _ in 0..=MAX_PENDING {
        tokens.push(manager.consent("test_plugin").await.expect("consent").token);
    }
    // The oldest waiting file gave way to the newest.
    assert!(matches!(
        manager.approve(&tokens[0]).await,
        Err(GamePluginError::UnknownToken)
    ));
    assert_eq!(
        manager.approve(&tokens[1]).await.expect("approve"),
        "test_plugin"
    );
    manager
        .set_managed_elsewhere(&["test_plugin".to_owned()])
        .await;
    assert!(matches!(
        manager.consent("test_plugin").await,
        Err(GamePluginError::ManagedElsewhere)
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_helper_program_an_approved_plugin_cannot_load() {
    let bench = Bench::new();
    bench.add_plugin("test_plugin", "normal");
    let config = GamePluginsConfig {
        helper: None,
        ..bench.config(FolderKind::Mumcord, Arc::new(SystemAccess))
    };
    let manager = bench.manager_with(config);
    manager.open(&[], true).await.expect("open");
    confirm(&manager, &bench, "test_plugin").await;
    wait_for_state(&manager, "test_plugin", GamePluginState::CannotLoad).await;
    assert!(
        !bench.marker("test_plugin").exists(),
        "the library was loaded"
    );
    assert!(no_helper(&manager));
}

#[test]
fn the_app_looks_in_its_own_folder_first_and_logs_short_fingerprints() {
    let dir = PathBuf::from("/data/mumcord/plugins");
    let config = GamePluginsConfig::new(dir.clone(), true);
    assert!(config.no_mumble_plugins);
    assert_eq!(
        (config.dirs[0].path.clone(), config.dirs[0].kind),
        (dir, FolderKind::Mumcord)
    );
    assert_eq!(fingerprint_prefix("abc"), "abc");
    assert_eq!(fingerprint_prefix(&"f".repeat(64)), "f".repeat(16));
}
