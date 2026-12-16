//! The install store with real libraries (`examples/minimal_mumble_plugin.rs` and
//! `examples/not_a_mumble_plugin.rs`): inspecting, installing, verifying and removing. The
//! libraries are only read and copied; no test loads one.

use std::collections::BTreeSet;
use std::env::consts::{DLL_EXTENSION, DLL_PREFIX};
use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use mumcord_mumble_plugins::Error;
use mumcord_mumble_plugins::abi::MANDATORY_FUNCTIONS;
use mumcord_mumble_plugins::bundle::Platform;
use mumcord_mumble_plugins::inspect::{Abilities, sha256_hex};
use mumcord_mumble_plugins::install::{InstallStore, PluginId, Verification};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const PLUGIN: &str = "minimal_mumble_plugin";
const NOT_A_PLUGIN: &str = "not_a_mumble_plugin";

struct Fixtures {
    plugin: Vec<u8>,
    not_a_plugin: Vec<u8>,
}

/// The two example libraries, built on demand.
///
/// `cargo test` compiles the examples itself, but a restored target cache can hide the
/// artifacts. Building them here keeps the tests working whatever the target directory holds;
/// `OnceLock` keeps the parallel tests to one build, which is a no-op when they are current.
fn fixtures() -> &'static Fixtures {
    static FIXTURES: OnceLock<Fixtures> = OnceLock::new();
    FIXTURES.get_or_init(|| {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let build = Command::new(cargo)
            .args(["build", "--locked", "-p", "mumcord-mumble-plugins"])
            .args(["--example", PLUGIN, "--example", NOT_A_PLUGIN])
            .arg("--message-format=json")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .expect("run cargo to build the example libraries");
        assert!(
            build.status.success(),
            "building the example libraries failed: {}",
            String::from_utf8_lossy(&build.stderr)
        );
        // Cargo reports where it put each artifact, so the layout never has to be guessed.
        let stdout = String::from_utf8_lossy(&build.stdout);
        let library = |name: &str| {
            let file_name = format!("{DLL_PREFIX}{name}.{DLL_EXTENSION}");
            let path = stdout
                .split('"')
                .filter(|part| part.ends_with(&file_name))
                .map(PathBuf::from)
                .find(|path| path.exists())
                .unwrap_or_else(|| panic!("cargo reported no {file_name}: {stdout}"));
            fs::read(path).expect("read example library")
        };
        Fixtures {
            plugin: library(PLUGIN),
            not_a_plugin: library(NOT_A_PLUGIN),
        }
    })
}

fn library_name(stem: &str) -> String {
    format!("{DLL_PREFIX}{stem}.{DLL_EXTENSION}")
}

/// A temp folder with the files the user picks from (`picked/`) and the store's root
/// (`data/mumble-plugins`), which starts out missing.
struct Sandbox {
    dir: tempfile::TempDir,
    store: InstallStore,
}

impl Sandbox {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        fs::create_dir(dir.path().join("picked")).expect("picked dir");
        fs::create_dir(dir.path().join("data")).expect("data dir");
        let store = InstallStore::new(dir.path().join("data").join("mumble-plugins"));
        Self { dir, store }
    }

    fn pick(&self, file_name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.dir.path().join("picked").join(file_name);
        fs::write(&path, bytes).expect("write picked file");
        path
    }

    /// Every file and folder below the temp folder, relative to it.
    fn tree(&self) -> BTreeSet<String> {
        fn walk(dir: &Path, base: &Path, found: &mut BTreeSet<String>) {
            for entry in fs::read_dir(dir).expect("read dir") {
                let path = entry.expect("dir entry").path();
                let relative = path.strip_prefix(base).expect("below the temp dir");
                found.insert(relative.to_string_lossy().replace('\\', "/"));
                let is_dir = fs::symlink_metadata(&path).expect("metadata").is_dir();
                if is_dir {
                    walk(&path, base, found);
                }
            }
        }
        let mut found = BTreeSet::new();
        walk(self.dir.path(), self.dir.path(), &mut found);
        found
    }

    /// What exists outside the store's root.
    fn outside_root(&self) -> BTreeSet<String> {
        self.tree()
            .into_iter()
            .filter(|path| !path.starts_with("data/mumble-plugins"))
            .collect()
    }
}

fn bundle_manifest(plugins: &[(Platform, &str)]) -> String {
    let plugins: String = plugins
        .iter()
        .map(|(platform, path)| {
            format!(
                r#"<plugin os="{}" arch="{}">{path}</plugin>"#,
                platform.os, platform.arch
            )
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<bundle version="1.0.0"><assets>{plugins}</assets><name>Minimal</name><version>1.2.3</version></bundle>"#
    )
}

fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        writer
            .start_file(*name, SimpleFileOptions::default())
            .expect("start entry");
        writer.write_all(bytes).expect("write entry");
    }
    writer.finish().expect("finish zip").into_inner()
}

/// A platform the manifest format knows and that is not the running one.
fn other_platform() -> Platform {
    let other = Platform {
        os: "windows",
        arch: "x86",
    };
    if Platform::current() == Some(other) {
        Platform {
            os: "linux",
            arch: "x64",
        }
    } else {
        other
    }
}

#[test]
fn inspecting_a_library_reads_it_without_copying_anything() {
    let sandbox = Sandbox::new();
    let bytes = &fixtures().plugin;
    let picked = sandbox.pick(&library_name("Minimal_Mumble_Plugin"), bytes);
    let before = sandbox.tree();

    let candidate = InstallStore::inspect(&picked).expect("inspect");
    assert_eq!(candidate.id().as_str(), PLUGIN);
    assert_eq!(candidate.file_name(), library_name("Minimal_Mumble_Plugin"));
    assert!(candidate.bundle().is_none());
    // A log line names the plugin but never carries the library's bytes.
    let shown = format!("{candidate:?}");
    assert!(
        shown.contains(PLUGIN) && !shown.contains("bytes"),
        "{shown}"
    );
    let info = candidate.info();
    assert_eq!(info.size, bytes.len() as u64);
    assert_eq!(info.sha256, sha256_hex(bytes));
    for mandatory in MANDATORY_FUNCTIONS {
        assert!(info.exports.iter().any(|export| export == mandatory));
    }
    assert!(
        info.exports
            .iter()
            .all(|export| export.starts_with("mumble_"))
    );
    assert_eq!(
        info.abilities,
        Abilities {
            audio: true,
            keyboard: true,
            positional: true,
            plugin_messages: true,
            self_reported_updates: true,
        }
    );
    assert_eq!(sandbox.tree(), before);
    assert!(!sandbox.store.root().exists());
}

#[test]
fn installing_copies_the_library_into_the_plugins_own_private_folder() {
    let sandbox = Sandbox::new();
    let bytes = &fixtures().plugin;
    let picked = sandbox.pick(&library_name(PLUGIN), bytes);
    let outside = sandbox.outside_root();

    let candidate = InstallStore::inspect(&picked).expect("inspect");
    let installed = sandbox.store.install(&candidate).expect("install");
    let dir = sandbox.store.root().join(PLUGIN);
    assert_eq!(installed.id.as_str(), PLUGIN);
    assert_eq!(installed.file_name, library_name(PLUGIN));
    assert_eq!(installed.path, dir.join(library_name(PLUGIN)));
    assert_eq!(installed.size, bytes.len() as u64);
    assert_eq!(installed.sha256, sha256_hex(bytes));
    assert_eq!(
        &fs::read(&installed.path).expect("installed library"),
        bytes
    );
    assert_eq!(&fs::read(&picked).expect("picked library"), bytes);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| fs::metadata(path).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&installed.path), 0o600);
        assert_eq!(mode(sandbox.store.root()) & 0o077, 0);
    }

    // The store's root holds the plugin's folder and nothing else, and nothing changed
    // anywhere else.
    assert_eq!(sandbox.outside_root(), outside);
    let in_root: Vec<_> = fs::read_dir(sandbox.store.root())
        .expect("read root")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(in_root, [PLUGIN]);
    assert_eq!(
        sandbox
            .store
            .verify(&installed.id, &installed.file_name, &installed.sha256)
            .expect("verify"),
        Verification::Ok
    );
}

#[test]
fn the_inspected_bytes_are_installed_even_if_the_picked_file_changes() {
    let sandbox = Sandbox::new();
    let bytes = &fixtures().plugin;
    let picked = sandbox.pick(&library_name(PLUGIN), bytes);
    let candidate = InstallStore::inspect(&picked).expect("inspect");

    // The file is swapped while the consent dialog is open.
    fs::write(&picked, &fixtures().not_a_plugin).expect("swap picked file");
    let installed = sandbox.store.install(&candidate).expect("install");
    assert_eq!(installed.sha256, sha256_hex(bytes));
    assert_eq!(
        &fs::read(&installed.path).expect("installed library"),
        bytes
    );
}

#[test]
fn a_changed_or_missing_library_is_noticed() {
    let sandbox = Sandbox::new();
    let picked = sandbox.pick(&library_name(PLUGIN), &fixtures().plugin);
    let candidate = InstallStore::inspect(&picked).expect("inspect");
    let installed = sandbox.store.install(&candidate).expect("install");
    let verify = || {
        sandbox
            .store
            .verify(&installed.id, &installed.file_name, &installed.sha256)
            .expect("verify")
    };
    assert_eq!(verify(), Verification::Ok);
    // The fingerprint may be stored in upper case.
    assert_eq!(
        sandbox
            .store
            .verify(
                &installed.id,
                &installed.file_name,
                &installed.sha256.to_uppercase()
            )
            .expect("verify"),
        Verification::Ok
    );

    // One byte changed, same size.
    let mut changed = fixtures().plugin.clone();
    let last = changed.len() - 1;
    changed[last] ^= 1;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&installed.path, fs::Permissions::from_mode(0o600)).expect("mode");
    }
    fs::write(&installed.path, &changed).expect("change library");
    assert_eq!(verify(), Verification::Changed);

    // A link to the approved library somewhere else is not the installed library.
    #[cfg(unix)]
    {
        fs::remove_file(&installed.path).expect("remove library");
        std::os::unix::fs::symlink(&picked, &installed.path).expect("link");
        assert_eq!(verify(), Verification::Changed);
    }

    fs::remove_file(&installed.path).expect("remove library");
    assert_eq!(verify(), Verification::Missing);
    fs::remove_dir(sandbox.store.root().join(PLUGIN)).expect("remove folder");
    assert_eq!(verify(), Verification::Missing);
}

#[test]
fn verify_takes_only_a_fingerprint_and_a_library_name_of_that_plugin() {
    let sandbox = Sandbox::new();
    let id = PluginId::parse(PLUGIN).expect("id");
    let sha256 = sha256_hex(b"x");
    for fingerprint in ["", "abc", &sha256[1..], &format!("{}g", &sha256[1..])] {
        assert!(matches!(
            sandbox
                .store
                .verify(&id, &library_name(PLUGIN), fingerprint),
            Err(Error::InvalidFingerprint)
        ));
    }
    for file_name in [
        library_name("other"),
        format!("../{}", library_name(PLUGIN)),
        format!("{PLUGIN}.txt"),
    ] {
        assert!(
            sandbox.store.verify(&id, &file_name, &sha256).is_err(),
            "{file_name}"
        );
        assert!(sandbox.store.library_path(&id, &file_name).is_err());
    }
}

#[test]
fn installing_the_same_id_again_replaces_the_library() {
    let sandbox = Sandbox::new();
    let first = &fixtures().plugin;
    // Bytes after the end of a library do not change what it is, only its fingerprint.
    let mut second = first.clone();
    second.push(0);

    let picked = sandbox.pick(&library_name(PLUGIN), first);
    let candidate = InstallStore::inspect(&picked).expect("inspect");
    let old = sandbox.store.install(&candidate).expect("install");

    let picked = sandbox.pick(&library_name("Minimal_Mumble_PLUGIN"), &second);
    let candidate = InstallStore::inspect(&picked).expect("inspect update");
    assert_eq!(candidate.id(), &old.id);
    let new = sandbox.store.install(&candidate).expect("install update");
    assert_ne!(new.sha256, old.sha256);

    let files: Vec<_> = fs::read_dir(sandbox.store.root().join(PLUGIN))
        .expect("read plugin folder")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(files, [library_name("Minimal_Mumble_PLUGIN").as_str()]);
    // The earlier approval does not cover the new file (FR-19.14).
    assert_eq!(
        sandbox
            .store
            .verify(&new.id, &new.file_name, &old.sha256)
            .expect("verify"),
        Verification::Changed
    );
    assert_eq!(
        sandbox
            .store
            .verify(&new.id, &new.file_name, &new.sha256)
            .expect("verify"),
        Verification::Ok
    );
}

#[test]
fn removing_deletes_the_plugins_folder_and_nothing_else() {
    let sandbox = Sandbox::new();
    let picked = sandbox.pick(&library_name(PLUGIN), &fixtures().plugin);
    let kept_picked = sandbox.pick(&library_name("kept"), &fixtures().plugin);
    let outside = sandbox.outside_root();
    let removed = sandbox
        .store
        .install(&InstallStore::inspect(&picked).expect("inspect"))
        .expect("install");
    let kept = sandbox
        .store
        .install(&InstallStore::inspect(&kept_picked).expect("inspect"))
        .expect("install");

    sandbox.store.remove(&removed.id).expect("remove");
    assert!(!sandbox.store.root().join(PLUGIN).exists());
    assert!(kept.path.is_file());
    assert_eq!(sandbox.outside_root(), outside);
    // Removing again, or something never installed, is fine.
    sandbox.store.remove(&removed.id).expect("remove again");
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_the_plugin_folder_is_replaced_not_followed() {
    let sandbox = Sandbox::new();
    let picked = sandbox.pick(&library_name(PLUGIN), &fixtures().plugin);
    let elsewhere = sandbox.dir.path().join("elsewhere");
    fs::create_dir(&elsewhere).expect("other folder");
    fs::write(elsewhere.join("keep.txt"), b"keep").expect("other file");
    fs::create_dir_all(sandbox.store.root()).expect("root");
    let link = sandbox.store.root().join(PLUGIN);
    std::os::unix::fs::symlink(&elsewhere, &link).expect("link");
    let outside = sandbox.outside_root();
    let id = PluginId::parse(PLUGIN).expect("id");
    let sha256 = sha256_hex(&fixtures().plugin);
    assert_eq!(
        sandbox
            .store
            .verify(&id, &library_name(PLUGIN), &sha256)
            .expect("verify"),
        Verification::Changed
    );

    let candidate = InstallStore::inspect(&picked).expect("inspect");
    let installed = sandbox.store.install(&candidate).expect("install");
    assert!(fs::symlink_metadata(&link).expect("metadata").is_dir());
    assert!(installed.path.is_file());
    assert_eq!(sandbox.outside_root(), outside);

    // The same for removing: only the link goes away.
    fs::remove_dir_all(&link).expect("remove plugin folder");
    std::os::unix::fs::symlink(&elsewhere, &link).expect("link");
    sandbox.store.remove(&id).expect("remove");
    assert!(fs::symlink_metadata(&link).is_err());
    assert_eq!(sandbox.outside_root(), outside);
}

#[test]
fn a_bundle_installs_the_library_for_this_system() {
    let sandbox = Sandbox::new();
    let bytes = &fixtures().plugin;
    let inner = format!("sub/{}", library_name("Bundled"));
    let Some(platform) = Platform::current() else {
        // The manifest format has no word for this processor (FR-19.9).
        let manifest = bundle_manifest(&[(other_platform(), &inner)]);
        let bundle = zip_of(&[("manifest.xml", manifest.as_bytes()), (&inner, bytes)]);
        let picked = sandbox.pick("minimal.mumble_plugin", &bundle);
        assert!(matches!(
            InstallStore::inspect(&picked),
            Err(Error::NoVersionForThisComputer)
        ));
        return;
    };
    let manifest = bundle_manifest(&[(other_platform(), "other.bin"), (platform, &inner)]);
    let bundle = zip_of(&[
        ("manifest.xml", manifest.as_bytes()),
        ("other.bin", b"a library for another system"),
        (&inner, bytes),
    ]);
    let picked = sandbox.pick("Minimal.MUMBLE_PLUGIN", &bundle);
    let outside = sandbox.outside_root();

    let candidate = InstallStore::inspect(&picked).expect("inspect bundle");
    assert_eq!(candidate.id().as_str(), "bundled");
    let description = candidate.bundle().expect("bundle description");
    assert_eq!(description.name, "Minimal");
    assert_eq!(description.version, "1.2.3");
    assert_eq!(candidate.info().sha256, sha256_hex(bytes));
    assert_eq!(sandbox.outside_root(), outside);
    assert!(!sandbox.store.root().exists());

    let installed = sandbox.store.install(&candidate).expect("install");
    assert_eq!(
        installed.path,
        sandbox
            .store
            .root()
            .join("bundled")
            .join(library_name("Bundled"))
    );
    assert_eq!(
        &fs::read(&installed.path).expect("installed library"),
        bytes
    );
    assert_eq!(sandbox.outside_root(), outside);
    assert_eq!(
        sandbox.tree().len(),
        outside.len() + 3,
        "the root, the plugin folder and the library"
    );
}

#[test]
fn refused_files_leave_nothing_behind() {
    let sandbox = Sandbox::new();
    let plugin = &fixtures().plugin;
    let inner = library_name(PLUGIN);
    let this_system = Platform::current().unwrap_or_else(other_platform);
    let manifest = bundle_manifest(&[(this_system, &inner)]);
    let foreign_manifest = bundle_manifest(&[(other_platform(), &inner)]);

    let traversal = zip_of(&[
        ("manifest.xml", manifest.as_bytes()),
        (&inner, plugin),
        ("../../data/mumble-plugins/evil/evil.so", b"evil"),
    ]);
    let absolute = zip_of(&[
        ("manifest.xml", manifest.as_bytes()),
        (&inner, plugin),
        ("/tmp/evil.so", b"evil"),
    ]);
    let foreign = zip_of(&[
        ("manifest.xml", foreign_manifest.as_bytes()),
        (&inner, plugin),
    ]);
    let picked = [
        sandbox.pick("traversal.mumble_plugin", &traversal),
        sandbox.pick("absolute.mumble_plugin", &absolute),
        sandbox.pick("foreign.mumble_plugin", &foreign),
        sandbox.pick(&library_name("text"), b"this is no library at all"),
        sandbox.pick(&library_name(NOT_A_PLUGIN), &fixtures().not_a_plugin),
        sandbox.pick("plugin.txt", plugin),
        sandbox.pick(&library_name("bad name"), plugin),
    ];
    let before = sandbox.tree();

    let refusal = |path: &Path| match InstallStore::inspect(path) {
        Ok(candidate) => panic!("{} was accepted: {candidate:?}", path.display()),
        Err(error) => error,
    };
    assert!(matches!(refusal(&picked[0]), Error::BundleUnsafePath));
    assert!(matches!(refusal(&picked[1]), Error::BundleUnsafePath));
    assert!(matches!(
        refusal(&picked[2]),
        Error::NoVersionForThisComputer
    ));
    assert!(matches!(refusal(&picked[3]), Error::NotAMumblePlugin));
    assert!(matches!(refusal(&picked[4]), Error::NotAMumblePlugin));
    assert!(matches!(refusal(&picked[5]), Error::UnsupportedFile));
    assert!(matches!(refusal(&picked[6]), Error::InvalidId));

    assert_eq!(sandbox.tree(), before);
    assert!(!sandbox.store.root().exists());
}
