//! The install store (FR-19.3, FR-19.12, FR-19.13, FR-19.16, FR-19.52, FR-19.61): Mumcord's
//! own folder of approved plugin libraries, `<root>/<id>/<library>`.
//!
//! Installing has two steps that fit around the consent dialog. [`InstallStore::inspect`]
//! reads a file the user picked and copies nothing; [`InstallStore::install`] writes exactly
//! the bytes that were inspected, so the file cannot be swapped between consent and copy.
//! Nothing here ever runs a library.
//!
//! The folder is private to the user: on Unix the plugin folder has mode 0700 and the
//! library 0600. On Windows no access rules are set; the files inherit those of the user's
//! own application data folder, which other users cannot write to by default.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::bundle::{BUNDLE_EXTENSION, MAX_UNPACKED_BYTES, read_bundle};
use crate::error::{Error, Result};
use crate::inspect::{LibraryInfo, hex, inspect_library};

/// Longest plugin id.
pub const MAX_ID_LEN: usize = 64;

/// Names Windows reserves for devices in every folder, with or without an extension.
const WINDOWS_DEVICE_NAMES: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// The id of a Mumble plugin: its library's file name without the `lib` prefix and the
/// extension, lower-cased (FR-19.12).
///
/// The id names the plugin's folder, so only ids that are a plain folder name on every
/// system exist: 1 to [`MAX_ID_LEN`] characters of `a-z`, `0-9`, `.`, `_`, `+` and `-`,
/// starting with a letter or digit and not ending with a dot. A value of this type can
/// therefore never point outside the store.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PluginId(String);

impl PluginId {
    /// Checks a stored or received id.
    pub fn parse(id: &str) -> Result<Self> {
        let allowed = |c: char| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '+' | '-')
        };
        let device = id.split('.').next().unwrap_or(id);
        let valid = !id.is_empty()
            && id.len() <= MAX_ID_LEN
            && id.chars().all(allowed)
            && id.starts_with(|c: char| c.is_ascii_alphanumeric())
            && !id.ends_with('.')
            && !WINDOWS_DEVICE_NAMES.contains(&device);
        if valid {
            Ok(Self(id.to_owned()))
        } else {
            Err(Error::InvalidId)
        }
    }

    /// The id of the library file `file_name`, by the rule Game plugins use, lower-cased.
    /// [`Error::UnsupportedFile`] if it is not a library file name of this system.
    pub fn from_file_name(file_name: &str) -> Result<Self> {
        let path = Path::new(file_name);
        let is_library = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                extension.eq_ignore_ascii_case(std::env::consts::DLL_EXTENSION)
            });
        if !is_library || path.file_name().and_then(|name| name.to_str()) != Some(file_name) {
            return Err(Error::UnsupportedFile);
        }
        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or(Error::UnsupportedFile)?;
        let id = stem
            .strip_prefix(std::env::consts::DLL_PREFIX)
            .filter(|id| !id.is_empty())
            .unwrap_or(stem);
        Self::parse(&id.to_lowercase())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for PluginId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Name and version a bundle states about itself: untrusted plain text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleDescription {
    pub name: String,
    pub version: String,
}

/// An inspected plugin file that waits for the user's decision. It holds the library's
/// bytes, so what gets installed is what was inspected, whatever happens to the picked file
/// in the meantime.
#[derive(Clone)]
pub struct Candidate {
    id: PluginId,
    file_name: String,
    bundle: Option<BundleDescription>,
    info: LibraryInfo,
    bytes: Vec<u8>,
}

impl Candidate {
    pub fn id(&self) -> &PluginId {
        &self.id
    }

    /// File name of the library, as it will be installed.
    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    /// The bundle's own description, if the file was a bundle.
    pub fn bundle(&self) -> Option<&BundleDescription> {
        self.bundle.as_ref()
    }

    /// Size, fingerprint, exported functions and abilities of the library.
    pub fn info(&self) -> &LibraryInfo {
        &self.info
    }
}

impl std::fmt::Debug for Candidate {
    /// Without the library's bytes, which would flood any log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Candidate")
            .field("id", &self.id)
            .field("file_name", &self.file_name)
            .field("bundle", &self.bundle)
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

/// An installed library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledFile {
    pub id: PluginId,
    pub file_name: String,
    /// `<root>/<id>/<file_name>`.
    pub path: PathBuf,
    pub size: u64,
    /// The fingerprint the user approved: SHA-256 as 64 lower-case hex digits.
    pub sha256: String,
}

/// Result of comparing an installed library with its approved fingerprint (FR-19.52).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verification {
    /// The library is the approved one.
    Ok,
    /// The library differs from the approved one, or something else sits in its place.
    Changed,
    /// The library is gone.
    Missing,
}

/// Mumcord's folder of installed Mumble plugins, `<data>/mumble-plugins`.
#[derive(Debug, Clone)]
pub struct InstallStore {
    root: PathBuf,
}

impl InstallStore {
    /// A store in `root`. The folder is created by the first install.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Reads the file the user picked, a `.mumble_plugin` bundle or a single library, and
    /// inspects its library for the running system. Nothing is copied and nothing is run.
    pub fn inspect(path: &Path) -> Result<Candidate> {
        let picked = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(Error::UnsupportedFile)?;
        let extension = Path::new(picked)
            .extension()
            .and_then(|extension| extension.to_str())
            .ok_or(Error::UnsupportedFile)?;
        let (file_name, bundle, bytes) = if extension.eq_ignore_ascii_case(BUNDLE_EXTENSION) {
            let library = read_bundle(path)?;
            let description = BundleDescription {
                name: library.name,
                version: library.version,
            };
            (library.file_name, Some(description), library.bytes)
        } else if extension.eq_ignore_ascii_case(std::env::consts::DLL_EXTENSION) {
            (picked.to_owned(), None, read_library(path)?)
        } else {
            return Err(Error::UnsupportedFile);
        };
        let info = inspect_library(&bytes)?;
        let id = PluginId::from_file_name(&file_name)?;
        Ok(Candidate {
            id,
            file_name,
            bundle,
            info,
            bytes,
        })
    }

    /// Copies the candidate's library to `<root>/<id>/<file_name>`, readable and writable
    /// only by the user. An installed plugin with the same id is replaced (an update).
    ///
    /// Call this only after the user approved the candidate's fingerprint.
    pub fn install(&self, candidate: &Candidate) -> Result<InstalledFile> {
        create_private_dir(&self.root)?;
        // The library is written into a folder next to the final one and moved into place
        // complete. No id starts with a dot, so the staging folder can never be taken for a
        // plugin, and it is deleted again if anything fails.
        let staging = tempfile::Builder::new()
            .prefix(".staging-")
            .tempdir_in(&self.root)?;
        restrict_to_user(staging.path())?;
        let mut file = private_file_options().open(staging.path().join(&candidate.file_name))?;
        file.write_all(&candidate.bytes)?;
        file.sync_all()?;
        drop(file);

        let dir = self.plugin_dir(&candidate.id);
        remove_entry(&dir)?;
        fs::rename(staging.path(), &dir)?;
        // The folder has its final name now; nothing is left for the guard to delete.
        let _ = staging.keep();

        Ok(InstalledFile {
            id: candidate.id.clone(),
            file_name: candidate.file_name.clone(),
            path: dir.join(&candidate.file_name),
            size: candidate.info.size,
            sha256: candidate.info.sha256.clone(),
        })
    }

    /// Deletes the plugin's folder with everything in it. Removing a plugin that is not
    /// installed is not an error.
    pub fn remove(&self, id: &PluginId) -> Result<()> {
        remove_entry(&self.plugin_dir(id))
    }

    /// Where the library `file_name` of plugin `id` is installed. The file name has to be a
    /// library name of this id, so the path always lies in the plugin's folder.
    pub fn library_path(&self, id: &PluginId, file_name: &str) -> Result<PathBuf> {
        if PluginId::from_file_name(file_name)? != *id {
            return Err(Error::InvalidId);
        }
        Ok(self.plugin_dir(id).join(file_name))
    }

    /// Recomputes the fingerprint of the installed library and compares it with the approved
    /// one. Call this before every start of the plugin (FR-19.52).
    pub fn verify(
        &self,
        id: &PluginId,
        file_name: &str,
        approved_sha256: &str,
    ) -> Result<Verification> {
        if approved_sha256.len() != 64 || !approved_sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::InvalidFingerprint);
        }
        let path = self.library_path(id, file_name)?;
        // A link in place of the folder or the library would make the helper load a file
        // from somewhere else (FR-19.3), so links are never followed here.
        for (entry, wanted_dir) in [(self.plugin_dir(id), true), (path.clone(), false)] {
            match fs::symlink_metadata(&entry) {
                Ok(metadata) if metadata.is_dir() == wanted_dir && !metadata.is_symlink() => {}
                Ok(_) => return Ok(Verification::Changed),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Ok(Verification::Missing);
                }
                Err(error) => return Err(error.into()),
            }
        }
        let mut file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Verification::Missing);
            }
            Err(error) => return Err(error.into()),
        };
        let mut hasher = Sha256::new();
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        if hex(&hasher.finalize()).eq_ignore_ascii_case(approved_sha256) {
            Ok(Verification::Ok)
        } else {
            Ok(Verification::Changed)
        }
    }

    fn plugin_dir(&self, id: &PluginId) -> PathBuf {
        self.root.join(id.as_str())
    }
}

/// Reads a single library file, refusing one larger than a bundle may unpack to.
fn read_library(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_UNPACKED_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_UNPACKED_BYTES {
        return Err(Error::FileTooLarge);
    }
    Ok(bytes)
}

/// Deletes whatever is at `path`: a folder with its content, or a file or link put in its
/// place. Links are deleted, never followed.
fn remove_entry(path: &Path) -> Result<()> {
    let removed = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    match removed {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

fn create_private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

#[cfg(unix)]
fn restrict_to_user(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn restrict_to_user(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// Options for a new file only the user can read and write. `create_new` never follows a
/// link and never overwrites.
fn private_file_options() -> fs::OpenOptions {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

#[cfg(test)]
mod tests {
    use std::env::consts::{DLL_EXTENSION, DLL_PREFIX};

    use super::*;

    #[test]
    fn ids_are_plain_lower_case_folder_names() {
        for id in [
            "a",
            "myplugin",
            "my-plugin_2.0+x",
            "0ad",
            &"a".repeat(MAX_ID_LEN),
        ] {
            assert_eq!(PluginId::parse(id).expect(id).as_str(), id);
        }
        for id in [
            "",
            ".",
            "..",
            ".hidden",
            "../evil",
            "a/b",
            "a\\b",
            "/abs",
            "c:evil",
            "MyPlugin",
            "my plugin",
            "plugin.",
            "-dash",
            "pl\0ugin",
            "plügin",
            "nul",
            "con.x",
            "com1",
            &"a".repeat(MAX_ID_LEN + 1),
        ] {
            assert!(
                matches!(PluginId::parse(id), Err(Error::InvalidId)),
                "{id:?}"
            );
        }
    }

    #[test]
    fn the_id_is_the_lower_cased_file_name_without_prefix_and_extension() {
        let named = |stem: &str| format!("{DLL_PREFIX}{stem}.{DLL_EXTENSION}");
        let id = |file_name: &str| PluginId::from_file_name(file_name).map(|id| id.0);
        assert_eq!(id(&named("MyPlugin")).expect("id"), "myplugin");
        assert_eq!(id(&format!("Other.{DLL_EXTENSION}")).expect("id"), "other");
        assert_eq!(
            id(&format!("UPPER.{}", DLL_EXTENSION.to_uppercase())).expect("id"),
            "upper"
        );
        // Only the prefix: the whole stem is the id, as for Game plugins.
        if !DLL_PREFIX.is_empty() {
            assert_eq!(
                id(&format!("{DLL_PREFIX}.{DLL_EXTENSION}")).expect("id"),
                DLL_PREFIX
            );
        }
    }

    #[test]
    fn file_names_that_give_no_safe_id_are_refused() {
        assert!(matches!(
            PluginId::from_file_name("plugin.txt"),
            Err(Error::UnsupportedFile)
        ));
        assert!(matches!(
            PluginId::from_file_name("plugin"),
            Err(Error::UnsupportedFile)
        ));
        for file_name in [
            format!("../evil.{DLL_EXTENSION}"),
            format!("sub/evil.{DLL_EXTENSION}"),
            format!("/abs/evil.{DLL_EXTENSION}"),
        ] {
            assert!(
                matches!(
                    PluginId::from_file_name(&file_name),
                    Err(Error::UnsupportedFile)
                ),
                "{file_name}"
            );
        }
        for file_name in [
            format!("my plugin.{DLL_EXTENSION}"),
            format!("{DLL_PREFIX}..{DLL_EXTENSION}"),
            format!(".{DLL_EXTENSION}.{DLL_EXTENSION}"),
        ] {
            assert!(
                matches!(PluginId::from_file_name(&file_name), Err(Error::InvalidId)),
                "{file_name}"
            );
        }
    }

    #[test]
    fn an_id_prints_as_its_folder_name() {
        let id = PluginId::parse("my-plugin").expect("valid id");
        assert_eq!(id.to_string(), "my-plugin");
    }
}
