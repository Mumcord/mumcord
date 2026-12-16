//! Reading a `.mumble_plugin` bundle (FR-19.7 to FR-19.9): a zip file with a top-level
//! `manifest.xml` that names one library per operating system and processor, as Mumble's
//! `docs/dev/plugins/Bundling.md` defines it.
//!
//! A bundle is untrusted input. Only the manifest and the one library for this system are
//! unpacked, into memory; nothing is written to disk and nothing is executed here.

use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use zip::ZipArchive;

use crate::error::{Error, Result};

/// File extension of a plugin bundle.
pub const BUNDLE_EXTENSION: &str = "mumble_plugin";
/// Largest bundle file that is read (FR-19.8).
pub const MAX_BUNDLE_BYTES: u64 = 64 * 1024 * 1024;
/// Most data a bundle may unpack to (FR-19.8).
pub const MAX_UNPACKED_BYTES: u64 = 256 * 1024 * 1024;
/// Most entries a bundle may hold (FR-19.8).
pub const MAX_BUNDLE_ENTRIES: usize = 64;
/// Longest name or version taken from a manifest, in characters (FR-19.8).
pub const MAX_TEXT_CHARS: usize = 100;

const MANIFEST_NAME: &str = "manifest.xml";
/// A manifest lists a handful of libraries; anything near this size is not a manifest.
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
/// Longest text of one manifest element, in bytes, before it is cut to its final length.
const MAX_ELEMENT_TEXT_BYTES: usize = 4096;
/// The manifest is three levels deep; deeper nesting is refused instead of followed.
const MAX_MANIFEST_DEPTH: usize = 8;
const BUNDLE_FORMAT: &str = "1.0.0";

/// The size rules of FR-19.8. Tests use small values so they need no huge fixtures.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub(crate) compressed: u64,
    pub(crate) unpacked: u64,
    pub(crate) entries: usize,
}

impl Limits {
    pub(crate) const SPEC: Self = Self {
        compressed: MAX_BUNDLE_BYTES,
        unpacked: MAX_UNPACKED_BYTES,
        entries: MAX_BUNDLE_ENTRIES,
    };
}

/// An operating system and processor in the manifest's own words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    /// `windows`, `linux` or `macos`.
    pub os: &'static str,
    /// `x86` or `x64`.
    pub arch: &'static str,
}

impl Platform {
    /// The running system, or `None` where the manifest format has no word for it: it knows
    /// only `x86` and `x64`, so a bundle can never match an ARM build (FR-19.9).
    pub fn current() -> Option<Self> {
        let os = if cfg!(target_os = "linux") {
            "linux"
        } else if cfg!(target_os = "windows") {
            "windows"
        } else if cfg!(target_os = "macos") {
            "macos"
        } else {
            return None;
        };
        let arch = if cfg!(target_arch = "x86_64") {
            "x64"
        } else if cfg!(target_arch = "x86") {
            "x86"
        } else {
            return None;
        };
        Some(Self { os, arch })
    }
}

/// The library a bundle holds for one system, with the bundle's own description.
#[derive(Clone, PartialEq, Eq)]
pub struct BundleLibrary {
    /// Plugin name from the manifest: untrusted, plain text, at most [`MAX_TEXT_CHARS`].
    pub name: String,
    /// Plugin version from the manifest: untrusted, plain text, at most [`MAX_TEXT_CHARS`].
    pub version: String,
    /// File name of the library inside the bundle, without its folders.
    pub file_name: String,
    /// The unpacked library.
    pub bytes: Vec<u8>,
}

/// Reads the bundle at `path` and unpacks the library for the running system into memory.
pub fn read_bundle(path: &Path) -> Result<BundleLibrary> {
    read_bundle_file(path, Platform::current(), Limits::SPEC)
}

pub(crate) fn read_bundle_file(
    path: &Path,
    platform: Option<Platform>,
    limits: Limits,
) -> Result<BundleLibrary> {
    // One byte more than allowed shows that the file is too large without reading all of it.
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limits.compressed.saturating_add(1))
        .read_to_end(&mut bytes)?;
    read_bundle_bytes(&bytes, platform, limits)
}

pub(crate) fn read_bundle_bytes(
    bytes: &[u8],
    platform: Option<Platform>,
    limits: Limits,
) -> Result<BundleLibrary> {
    if bytes.len() as u64 > limits.compressed {
        return Err(Error::BundleTooLarge);
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| Error::BundleUnreadable)?;
    check_entries(&mut archive, limits)?;

    // The sizes an archive declares can lie, so what is really unpacked is counted too.
    let mut budget = limits.unpacked;
    let manifest = read_entry(
        &mut archive,
        MANIFEST_NAME,
        MAX_MANIFEST_BYTES,
        &mut budget,
        Error::BundleManifest("it is missing"),
        Error::BundleManifest("it is too large"),
    )?;
    let manifest = std::str::from_utf8(&manifest)
        .map_err(|_| Error::BundleManifest("it is not UTF-8 text"))?;
    let manifest = parse_manifest(manifest.trim_start_matches('\u{feff}'))?;

    let library = platform
        .and_then(|platform| {
            manifest
                .plugins
                .iter()
                .find(|plugin| plugin.os == platform.os && plugin.arch == platform.arch)
        })
        .ok_or(Error::NoVersionForThisComputer)?;
    check_entry_path(&library.path)?;
    let file_name = library
        .path
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .ok_or(Error::BundleManifest("a library path names no file"))?
        .to_owned();
    let allowed = budget;
    let bytes = read_entry(
        &mut archive,
        &library.path,
        allowed,
        &mut budget,
        Error::BundleManifest("it names a library that is not in the bundle"),
        Error::BundleUnpackedTooLarge,
    )?;
    Ok(BundleLibrary {
        name: manifest.name,
        version: manifest.version,
        file_name,
        bytes,
    })
}

/// Applies the rules of FR-19.8 to every entry, also to those that are never unpacked: a
/// bundle that breaks one is refused as a whole.
fn check_entries(archive: &mut ZipArchive<Cursor<&[u8]>>, limits: Limits) -> Result<()> {
    if archive.len() > limits.entries {
        return Err(Error::BundleTooManyEntries);
    }
    let mut declared: u64 = 0;
    for index in 0..archive.len() {
        let entry = archive
            .by_index_raw(index)
            .map_err(|_| Error::BundleUnreadable)?;
        let name = entry.name().map_err(|_| Error::BundleUnsafePath)?;
        check_entry_path(&name)?;
        if entry.is_symlink() {
            return Err(Error::BundleLink);
        }
        declared = declared.saturating_add(entry.size());
    }
    if declared > limits.unpacked {
        return Err(Error::BundleUnpackedTooLarge);
    }
    Ok(())
}

/// Refuses every path that is not a plain relative path with forward slashes. Entries are
/// never written to disk under their own names; this is the second line of defence.
fn check_entry_path(path: &str) -> Result<()> {
    let unsafe_path = path.is_empty()
        || path.starts_with('/')
        // Backslashes are separators on Windows, and a colon makes a drive letter or an
        // alternate data stream there.
        || path.contains(['\\', ':'])
        || path.chars().any(char::is_control)
        || path.split('/').any(|part| part == "..");
    if unsafe_path {
        Err(Error::BundleUnsafePath)
    } else {
        Ok(())
    }
}

/// Unpacks the entry `name`, at most `allowed` bytes and never more than the bundle's
/// remaining `budget`.
fn read_entry(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
    allowed: u64,
    budget: &mut u64,
    missing: Error,
    too_large: Error,
) -> Result<Vec<u8>> {
    let entry = match archive.by_name(name) {
        Ok(entry) if entry.is_file() => entry,
        Ok(_) | Err(zip::result::ZipError::FileNotFound) => return Err(missing),
        Err(_) => return Err(Error::BundleUnreadable),
    };
    let allowed = allowed.min(*budget);
    let mut bytes = Vec::new();
    entry
        .take(allowed.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| Error::BundleUnreadable)?;
    if bytes.len() as u64 > allowed {
        return Err(too_large);
    }
    *budget -= bytes.len() as u64;
    Ok(bytes)
}

struct Manifest {
    name: String,
    version: String,
    plugins: Vec<ManifestPlugin>,
}

struct ManifestPlugin {
    os: String,
    arch: String,
    path: String,
}

/// Parses `manifest.xml`. The parser never fetches or expands anything: a document type
/// definition (where entities are declared) is refused outright, and so is every entity
/// reference other than the five XML defines itself and numeric character references.
fn parse_manifest(xml: &str) -> Result<Manifest> {
    let mut reader = Reader::from_str(xml);
    let mut path: Vec<String> = Vec::new();
    let mut text = String::new();
    let mut name = None;
    let mut version = None;
    let mut plugins = Vec::new();
    let mut plugin_target = None;
    let mut seen_bundle = false;

    loop {
        let event = reader
            .read_event()
            .map_err(|_| Error::BundleManifest("it is not well-formed XML"))?;
        match event {
            Event::DocType(_) => {
                return Err(Error::BundleManifest(
                    "document type definitions are not allowed",
                ));
            }
            Event::Start(start) => {
                open_element(&start, &mut path, &mut seen_bundle, &mut plugin_target)?;
                text.clear();
            }
            Event::Empty(start) => {
                open_element(&start, &mut path, &mut seen_bundle, &mut plugin_target)?;
                path.pop();
                plugin_target = None;
            }
            Event::Text(part) => push_text(&mut text, &part.xml10_content())?,
            Event::CData(part) => push_text(&mut text, &part)?,
            Event::GeneralRef(reference) => {
                let resolved = match reference.resolve_char_ref() {
                    Ok(Some(character)) => character,
                    Ok(None) => predefined_entity(&reference)
                        .ok_or(Error::BundleManifest("entities are not allowed"))?,
                    Err(_) => return Err(Error::BundleManifest("it is not well-formed XML")),
                };
                push_text(&mut text, resolved.encode_utf8(&mut [0; 4]))?;
            }
            Event::End(_) => {
                let parts: Vec<&str> = path.iter().map(String::as_str).collect();
                match parts.as_slice() {
                    ["bundle", "name"] => name = Some(plain_text(&text)),
                    ["bundle", "version"] => version = Some(plain_text(&text)),
                    ["bundle", "assets", "plugin"] => {
                        if let Some((os, arch)) = plugin_target.take() {
                            plugins.push(ManifestPlugin {
                                os,
                                arch,
                                path: text.trim().to_owned(),
                            });
                        }
                    }
                    _ => {}
                }
                path.pop();
                text.clear();
            }
            Event::Eof => break,
            Event::Decl(_) | Event::PI(_) | Event::Comment(_) => {}
        }
    }

    if !seen_bundle {
        return Err(Error::BundleManifest("it has no bundle element"));
    }
    let name = name
        .filter(|name: &String| !name.is_empty())
        .ok_or(Error::BundleManifest("it has no name"))?;
    let version = version.ok_or(Error::BundleManifest("it has no version"))?;
    if plugins.is_empty() {
        return Err(Error::BundleManifest("it lists no plugin library"));
    }
    Ok(Manifest {
        name,
        version,
        plugins,
    })
}

/// Enters an element: checks the bundle format on the root and takes `os` and `arch` of a
/// `plugin` element.
fn open_element(
    start: &BytesStart<'_>,
    path: &mut Vec<String>,
    seen_bundle: &mut bool,
    plugin_target: &mut Option<(String, String)>,
) -> Result<()> {
    if path.len() >= MAX_MANIFEST_DEPTH {
        return Err(Error::BundleManifest("it is nested too deeply"));
    }
    let element = start.name().as_ref().to_owned();
    if path.is_empty() {
        if element != "bundle" {
            return Err(Error::BundleManifest("it has no bundle element"));
        }
        // Mumble's documentation calls the attribute `format` in the text and `version` in
        // its example, and Mumble itself reads `version`; both spellings are accepted.
        let format = match attribute(start, "version")? {
            Some(format) => Some(format),
            None => attribute(start, "format")?,
        };
        if format.as_deref() != Some(BUNDLE_FORMAT) {
            return Err(Error::BundleManifest("its bundle format is not 1.0.0"));
        }
        *seen_bundle = true;
    }
    path.push(element);
    let parts: Vec<&str> = path.iter().map(String::as_str).collect();
    if parts.as_slice() == ["bundle", "assets", "plugin"] {
        let os = attribute(start, "os")?;
        let arch = attribute(start, "arch")?;
        *plugin_target = Some(
            os.zip(arch)
                .ok_or(Error::BundleManifest("a plugin entry lacks its os or arch"))?,
        );
    }
    Ok(())
}

fn attribute(start: &BytesStart<'_>, name: &str) -> Result<Option<String>> {
    let attribute = start
        .try_get_attribute(name)
        .map_err(|_| Error::BundleManifest("it is not well-formed XML"))?;
    match attribute {
        // Entity references in attribute values are refused like those in text.
        Some(attribute) if attribute.value.contains('&') => {
            Err(Error::BundleManifest("entities are not allowed"))
        }
        Some(attribute) => Ok(Some(attribute.value.into_owned())),
        None => Ok(None),
    }
}

fn push_text(text: &mut String, part: &str) -> Result<()> {
    if text.len() + part.len() > MAX_ELEMENT_TEXT_BYTES {
        return Err(Error::BundleManifest("a text in it is too long"));
    }
    text.push_str(part);
    Ok(())
}

fn predefined_entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "apos" => Some('\''),
        "quot" => Some('"'),
        _ => None,
    }
}

/// Name and version are shown to the user before they decide: one line of plain text, without
/// control characters or characters that reorder the text around them, cut to
/// [`MAX_TEXT_CHARS`].
fn plain_text(text: &str) -> String {
    let visible: String = text
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .collect();
    visible.trim().chars().take(MAX_TEXT_CHARS).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Write;

    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    use super::*;

    pub(crate) const LINUX_X64: Platform = Platform {
        os: "linux",
        arch: "x64",
    };

    const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<bundle version="1.0.0">
  <assets>
    <plugin os="windows" arch="x86">myPlugin.dll</plugin>
    <plugin os="windows" arch="x64">sub/myPlugin.dll</plugin>
    <plugin os="linux" arch="x64">sub/libmyPlugin.so</plugin>
  </assets>
  <name>MyPlugin</name>
  <version>1.0.0</version>
</bundle>
"#;

    /// A zip file with the given entries, compressed.
    pub(crate) fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, bytes) in entries {
            writer.start_file(*name, options).expect("start entry");
            writer.write_all(bytes).expect("write entry");
        }
        writer.finish().expect("finish zip").into_inner()
    }

    fn sample_bundle() -> Vec<u8> {
        zip_of(&[
            (MANIFEST_NAME, MANIFEST.as_bytes()),
            ("myPlugin.dll", b"windows x86"),
            ("sub/myPlugin.dll", b"windows x64"),
            ("sub/libmyPlugin.so", b"linux x64"),
        ])
    }

    fn read(bytes: &[u8]) -> Result<BundleLibrary> {
        read_bundle_bytes(bytes, Some(LINUX_X64), Limits::SPEC)
    }

    fn refusal(bytes: &[u8]) -> Error {
        match read(bytes) {
            Ok(_) => panic!("the bundle was accepted"),
            Err(error) => error,
        }
    }

    fn with_manifest(manifest: &str) -> Vec<u8> {
        zip_of(&[
            (MANIFEST_NAME, manifest.as_bytes()),
            ("sub/libmyPlugin.so", b"linux x64"),
        ])
    }

    #[test]
    fn only_the_library_of_the_asked_system_is_unpacked() {
        let library = read(&sample_bundle()).expect("read bundle");
        assert_eq!(library.name, "MyPlugin");
        assert_eq!(library.version, "1.0.0");
        assert_eq!(library.file_name, "libmyPlugin.so");
        assert_eq!(library.bytes, b"linux x64");

        let windows = Platform {
            os: "windows",
            arch: "x64",
        };
        let library =
            read_bundle_bytes(&sample_bundle(), Some(windows), Limits::SPEC).expect("read bundle");
        assert_eq!(library.file_name, "myPlugin.dll");
        assert_eq!(library.bytes, b"windows x64");
    }

    #[test]
    fn a_bundle_without_a_library_for_this_system_has_no_version_for_it() {
        let macos = Platform {
            os: "macos",
            arch: "x64",
        };
        for platform in [Some(macos), None] {
            let result = read_bundle_bytes(&sample_bundle(), platform, Limits::SPEC);
            assert!(matches!(result, Err(Error::NoVersionForThisComputer)));
        }
    }

    #[test]
    fn the_format_attribute_may_be_spelled_format() {
        let manifest =
            MANIFEST.replace(r#"<bundle version="1.0.0">"#, r#"<bundle format="1.0.0">"#);
        assert!(read(&with_manifest(&manifest)).is_ok());
    }

    #[test]
    fn another_bundle_format_is_refused() {
        for root in [r#"<bundle version="2.0.0">"#, "<bundle>"] {
            let manifest = MANIFEST.replace(r#"<bundle version="1.0.0">"#, root);
            assert!(matches!(
                refusal(&with_manifest(&manifest)),
                Error::BundleManifest(_)
            ));
        }
    }

    #[test]
    fn the_manifest_must_be_a_top_level_entry() {
        let bundle = zip_of(&[
            ("sub/manifest.xml", MANIFEST.as_bytes()),
            ("sub/libmyPlugin.so", b"linux x64"),
        ]);
        assert!(matches!(refusal(&bundle), Error::BundleManifest(_)));
    }

    #[test]
    fn a_manifest_naming_a_missing_library_is_refused() {
        let bundle = zip_of(&[(MANIFEST_NAME, MANIFEST.as_bytes())]);
        assert!(matches!(refusal(&bundle), Error::BundleManifest(_)));
    }

    #[test]
    fn entries_that_leave_the_bundle_are_refused() {
        for name in [
            "../evil.so",
            "sub/../../evil.so",
            "/etc/evil.so",
            "C:/evil.dll",
            "sub\\..\\evil.dll",
        ] {
            let bundle = zip_of(&[
                (MANIFEST_NAME, MANIFEST.as_bytes()),
                ("sub/libmyPlugin.so", b"linux x64"),
                (name, b"evil"),
            ]);
            assert!(
                matches!(refusal(&bundle), Error::BundleUnsafePath),
                "{name}"
            );
        }
    }

    #[test]
    fn a_manifest_path_that_leaves_the_bundle_is_refused() {
        for path in ["../libmyPlugin.so", "/sub/libmyPlugin.so", "sub/"] {
            let manifest = MANIFEST.replace("sub/libmyPlugin.so", path);
            assert!(
                matches!(
                    refusal(&with_manifest(&manifest)),
                    Error::BundleUnsafePath | Error::BundleManifest(_)
                ),
                "{path}"
            );
        }
    }

    #[test]
    fn a_link_entry_is_refused() {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default();
        writer.start_file(MANIFEST_NAME, options).expect("manifest");
        writer.write_all(MANIFEST.as_bytes()).expect("manifest");
        writer
            .add_symlink("sub/libmyPlugin.so", "/usr/lib/libc.so.6", options)
            .expect("link");
        let bundle = writer.finish().expect("finish zip").into_inner();
        assert!(matches!(refusal(&bundle), Error::BundleLink));
    }

    #[test]
    fn more_entries_than_allowed_are_refused() {
        let names: Vec<String> = (0..MAX_BUNDLE_ENTRIES)
            .map(|n| format!("file{n}"))
            .collect();
        let mut entries: Vec<(&str, &[u8])> = vec![(MANIFEST_NAME, MANIFEST.as_bytes())];
        entries.extend(names.iter().map(|name| (name.as_str(), b"x".as_slice())));
        assert_eq!(entries.len(), MAX_BUNDLE_ENTRIES + 1);
        assert!(matches!(
            refusal(&zip_of(&entries)),
            Error::BundleTooManyEntries
        ));
    }

    #[test]
    fn a_bundle_file_over_the_size_limit_is_refused() {
        let bundle = sample_bundle();
        let limits = Limits {
            compressed: bundle.len() as u64 - 1,
            ..Limits::SPEC
        };
        let result = read_bundle_bytes(&bundle, Some(LINUX_X64), limits);
        assert!(matches!(result, Err(Error::BundleTooLarge)));

        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("big.mumble_plugin");
        std::fs::write(&path, &bundle).expect("write bundle");
        let result = read_bundle_file(&path, Some(LINUX_X64), limits);
        assert!(matches!(result, Err(Error::BundleTooLarge)));
        assert!(read_bundle_file(&path, Some(LINUX_X64), Limits::SPEC).is_ok());
    }

    /// A megabyte of zeros packs to about a kilobyte.
    fn bomb() -> Vec<u8> {
        zip_of(&[
            (MANIFEST_NAME, MANIFEST.as_bytes()),
            ("sub/libmyPlugin.so", &vec![0; 1024 * 1024]),
        ])
    }

    #[test]
    fn a_bundle_that_unpacks_to_too_much_is_refused() {
        let bundle = bomb();
        assert!(bundle.len() < 16 * 1024);
        let limits = Limits {
            unpacked: 64 * 1024,
            ..Limits::SPEC
        };
        let result = read_bundle_bytes(&bundle, Some(LINUX_X64), limits);
        assert!(matches!(result, Err(Error::BundleUnpackedTooLarge)));
        assert!(read(&bundle).is_ok());
    }

    #[test]
    fn data_in_entries_that_are_not_unpacked_counts_too() {
        let bundle = zip_of(&[
            (MANIFEST_NAME, MANIFEST.as_bytes()),
            ("sub/libmyPlugin.so", b"linux x64"),
            ("padding", &vec![0; 1024 * 1024]),
        ]);
        let limits = Limits {
            unpacked: 64 * 1024,
            ..Limits::SPEC
        };
        let result = read_bundle_bytes(&bundle, Some(LINUX_X64), limits);
        assert!(matches!(result, Err(Error::BundleUnpackedTooLarge)));
    }

    /// Overwrites the unpacked size of the last entry, in the entry's own header and in the
    /// directory at the end of the zip file.
    fn declare_last_unpacked_size(zip: &mut [u8], size: u32) {
        for (signature, offset) in [(b"PK\x03\x04", 22), (b"PK\x01\x02", 24)] {
            let header = zip
                .windows(4)
                .rposition(|window| window == signature)
                .expect("zip header");
            zip[header + offset..header + offset + 4].copy_from_slice(&size.to_le_bytes());
        }
    }

    #[test]
    fn the_limit_holds_when_the_declared_sizes_lie() {
        let mut bundle = bomb();
        declare_last_unpacked_size(&mut bundle, 8);
        let limits = Limits {
            unpacked: 64 * 1024,
            ..Limits::SPEC
        };
        // The declared sizes pass the check on the entry list. The zip reader refuses an
        // entry whose data does not fit its declared size; if it ever stopped doing so, the
        // count of what is really unpacked refuses it. Either way nothing is handed out.
        let result = read_bundle_bytes(&bundle, Some(LINUX_X64), limits);
        assert!(matches!(
            result,
            Err(Error::BundleUnreadable | Error::BundleUnpackedTooLarge)
        ));
    }

    #[test]
    fn a_manifest_with_a_document_type_definition_is_refused() {
        let external = MANIFEST.replace(
            "<bundle ",
            "<!DOCTYPE bundle [<!ENTITY xxe SYSTEM \"file:///etc/passwd\">]>\n<bundle ",
        );
        let external = external.replace("MyPlugin", "&xxe;");
        let expanding = MANIFEST.replace(
            "<bundle ",
            "<!DOCTYPE bundle [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;\">]>\n<bundle ",
        );
        let expanding = expanding.replace("MyPlugin", "&b;&b;&b;");
        for manifest in [external, expanding] {
            assert!(matches!(
                refusal(&with_manifest(&manifest)),
                Error::BundleManifest(_)
            ));
        }
    }

    #[test]
    fn an_unknown_entity_is_refused() {
        let manifest = MANIFEST.replace("MyPlugin", "&xxe;");
        assert!(matches!(
            refusal(&with_manifest(&manifest)),
            Error::BundleManifest(_)
        ));
        let manifest = MANIFEST.replace(r#"os="linux""#, r#"os="&xxe;""#);
        assert!(matches!(
            refusal(&with_manifest(&manifest)),
            Error::BundleManifest(_)
        ));
    }

    #[test]
    fn name_and_version_are_plain_capped_text() {
        let long = "n".repeat(MAX_TEXT_CHARS + 50);
        let manifest = MANIFEST
            .replace(
                "MyPlugin",
                &format!("  A &amp; B&#33;\n\u{202e}<![CDATA[<b>]]> {long}"),
            )
            .replace(
                "<version>1.0.0</version>",
                "<version>\t1.0\u{7}.0 </version>",
            );
        let library = read(&with_manifest(&manifest)).expect("read bundle");
        assert!(
            library.name.starts_with("A & B!<b> nnn"),
            "{}",
            library.name
        );
        assert_eq!(library.name.chars().count(), MAX_TEXT_CHARS);
        assert_eq!(library.version, "1.0.0");
    }

    #[test]
    fn a_file_that_is_no_zip_is_refused() {
        assert!(matches!(
            refusal(b"this is not a zip file"),
            Error::BundleUnreadable
        ));
    }

    #[test]
    fn the_running_system_is_named_the_way_manifests_name_it() {
        let platform = Platform::current();
        if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            assert_eq!(
                platform,
                Some(Platform {
                    os: "linux",
                    arch: "x64"
                })
            );
        }
    }
}
