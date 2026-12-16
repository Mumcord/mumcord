//! Looking at a plugin library without running it (FR-19.2, FR-19.10, FR-19.11): its size,
//! its SHA-256 fingerprint and the `mumble_…` functions it exports, read from the file's
//! export table. The library is only ever parsed as data here; nothing in this module loads
//! it as code.

use object::read::NameOrOrdinal;
use object::read::macho::{FatArch, MachOFatFile32, MachOFatFile64};
use object::{Architecture, BinaryFormat, FileKind, Object};
use sha2::{Digest, Sha256};

use crate::abi::{MANDATORY_FUNCTIONS, symbols};
use crate::error::{Error, Result};

/// Every plugin function starts with this.
const FUNCTION_PREFIX: &str = "mumble_";
/// The interface has about forty functions; a library exporting far more names with the
/// prefix is cut off here so the list shown to the user stays bounded.
const MAX_LISTED_FUNCTIONS: usize = 256;
/// Longest function name that is listed, in bytes.
const MAX_FUNCTION_NAME_BYTES: usize = 100;

/// What a plugin can ask for, derived from the functions it exports (FR-19.11). The consent
/// dialog lists these; none of them is granted by installing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Abilities {
    /// It has at least one of the three audio callbacks.
    pub audio: bool,
    /// It has `mumble_onKeyEvent`.
    pub keyboard: bool,
    /// It has `mumble_initPositionalData`.
    pub positional: bool,
    /// It has `mumble_onReceiveData`.
    pub plugin_messages: bool,
    /// It has `mumble_hasUpdate`.
    pub self_reported_updates: bool,
}

impl Abilities {
    /// Derives the abilities from exported function names.
    pub fn from_exports<S: AsRef<str>>(exports: &[S]) -> Self {
        let has = |name: &str| exports.iter().any(|export| export.as_ref() == name);
        Self {
            audio: has(symbols::ON_AUDIO_INPUT)
                || has(symbols::ON_AUDIO_SOURCE_FETCHED)
                || has(symbols::ON_AUDIO_OUTPUT_ABOUT_TO_PLAY),
            keyboard: has(symbols::ON_KEY_EVENT),
            positional: has(symbols::INIT_POSITIONAL_DATA),
            plugin_messages: has(symbols::ON_RECEIVE_DATA),
            self_reported_updates: has(symbols::HAS_UPDATE),
        }
    }
}

/// What is known about a plugin library before the user decides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryInfo {
    /// File size in bytes.
    pub size: u64,
    /// SHA-256 of the file as 64 lower-case hex digits.
    pub sha256: String,
    /// The exported `mumble_…` functions, sorted; cut off after a few hundred.
    pub exports: Vec<String>,
    pub abilities: Abilities,
}

/// SHA-256 of `bytes` as 64 lower-case hex digits.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub(crate) fn hex(digest: &[u8]) -> String {
    use std::fmt::Write;
    digest.iter().fold(String::new(), |mut hex, byte| {
        // Writing to a `String` cannot fail.
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

/// Inspects a library for the running system.
///
/// Refuses a file that is no library or lacks one of the six mandatory functions
/// ([`Error::NotAMumblePlugin`]) and a library built for another operating system or
/// processor ([`Error::NoVersionForThisComputer`]).
pub fn inspect_library(bytes: &[u8]) -> Result<LibraryInfo> {
    inspect_library_for(bytes, Target::current())
}

/// The kind of library a system loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) format: BinaryFormat,
    /// `None` on a processor Mumcord has no build for; nothing matches then.
    pub(crate) architecture: Option<Architecture>,
}

impl Target {
    pub(crate) fn current() -> Self {
        let format = if cfg!(target_os = "windows") {
            BinaryFormat::Pe
        } else if cfg!(target_os = "macos") {
            BinaryFormat::MachO
        } else {
            // ELF does not reliably say which Unix a library is for, so Linux and the BSDs
            // are not told apart here; the helper fails to load a foreign one ("Cannot be
            // loaded").
            BinaryFormat::Elf
        };
        let architecture = if cfg!(target_arch = "x86_64") {
            Some(Architecture::X86_64)
        } else if cfg!(target_arch = "aarch64") {
            Some(Architecture::Aarch64)
        } else {
            None
        };
        Self {
            format,
            architecture,
        }
    }
}

pub(crate) fn inspect_library_for(bytes: &[u8], target: Target) -> Result<LibraryInfo> {
    let image = thin_image(bytes, target)?;
    let file = object::File::parse(image).map_err(|_| Error::NotAMumblePlugin)?;
    // Mumcord has only 64-bit builds, and a 64-bit process cannot load a 32-bit library.
    if file.format() != target.format
        || Some(file.architecture()) != target.architecture
        || !file.is_64()
    {
        return Err(Error::NoVersionForThisComputer);
    }

    let mut exports = Vec::new();
    for export in file.exports().map_err(|_| Error::NotAMumblePlugin)? {
        let export = export.map_err(|_| Error::NotAMumblePlugin)?;
        // A function exported by number only has no name to recognise it by.
        let NameOrOrdinal::Name(name) = export.name() else {
            continue;
        };
        let Ok(name) = std::str::from_utf8(name) else {
            continue;
        };
        // Mach-O stores C names with a leading underscore.
        let name = match target.format {
            BinaryFormat::MachO => name.strip_prefix('_').unwrap_or(name),
            _ => name,
        };
        if name.starts_with(FUNCTION_PREFIX) && name.len() <= MAX_FUNCTION_NAME_BYTES {
            exports.push(name.to_owned());
        }
    }
    exports.sort_unstable();
    exports.dedup();
    if !MANDATORY_FUNCTIONS
        .iter()
        .all(|mandatory| exports.iter().any(|export| export == mandatory))
    {
        return Err(Error::NotAMumblePlugin);
    }
    // Checked and derived on the full list; only the list kept for display is cut.
    let abilities = Abilities::from_exports(&exports);
    exports.truncate(MAX_LISTED_FUNCTIONS);

    Ok(LibraryInfo {
        size: bytes.len() as u64,
        sha256: sha256_hex(bytes),
        exports,
        abilities,
    })
}

/// The part of the file that is the library for `target`: the whole file, or the matching
/// slice of a macOS universal library, which packs one library per processor.
fn thin_image(bytes: &[u8], target: Target) -> Result<&[u8]> {
    match FileKind::parse(bytes).map_err(|_| Error::NotAMumblePlugin)? {
        FileKind::MachOFat32 => {
            let fat = MachOFatFile32::parse(bytes).map_err(|_| Error::NotAMumblePlugin)?;
            fat_slice(bytes, fat.arches(), target)
        }
        FileKind::MachOFat64 => {
            let fat = MachOFatFile64::parse(bytes).map_err(|_| Error::NotAMumblePlugin)?;
            fat_slice(bytes, fat.arches(), target)
        }
        _ => Ok(bytes),
    }
}

fn fat_slice<'data, A: FatArch>(
    bytes: &'data [u8],
    arches: &[A],
    target: Target,
) -> Result<&'data [u8]> {
    if target.format != BinaryFormat::MachO {
        return Err(Error::NoVersionForThisComputer);
    }
    let arch = arches
        .iter()
        .find(|arch| Some(arch.architecture()) == target.architecture)
        .ok_or(Error::NoVersionForThisComputer)?;
    arch.data(bytes).map_err(|_| Error::NotAMumblePlugin)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINUX_X64: Target = Target {
        format: BinaryFormat::Elf,
        architecture: Some(Architecture::X86_64),
    };

    /// The header of an ELF shared library without any content.
    fn elf_header(class: u8, machine: u16) -> Vec<u8> {
        let mut header = vec![0x7f, b'E', b'L', b'F', class, 1, 1, 0];
        header.resize(16, 0);
        header.extend_from_slice(&3u16.to_le_bytes()); // ET_DYN
        header.extend_from_slice(&machine.to_le_bytes());
        header.extend_from_slice(&1u32.to_le_bytes());
        let (rest, header_size, program_header_size, section_header_size) = match class {
            1 => (12, 52u16, 32u16, 40u16),
            _ => (24, 64, 56, 64),
        };
        header.resize(header.len() + rest, 0); // entry and table offsets
        header.extend_from_slice(&0u32.to_le_bytes()); // flags
        header.extend_from_slice(&header_size.to_le_bytes());
        header.extend_from_slice(&program_header_size.to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes());
        header.extend_from_slice(&section_header_size.to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes());
        assert_eq!(header.len(), usize::from(header_size));
        header
    }

    const EM_386: u16 = 3;
    const EM_X86_64: u16 = 62;
    const EM_AARCH64: u16 = 183;

    #[test]
    fn a_file_that_is_no_library_is_not_a_mumble_plugin() {
        for bytes in [
            b"".as_slice(),
            b"just some text that is long enough to hold a header of any format",
            b"\x7fELF but cut off",
        ] {
            assert!(matches!(
                inspect_library_for(bytes, LINUX_X64),
                Err(Error::NotAMumblePlugin)
            ));
        }
    }

    #[test]
    fn a_library_for_another_processor_has_no_version_for_this_computer() {
        let arm = elf_header(2, EM_AARCH64);
        assert!(matches!(
            inspect_library_for(&arm, LINUX_X64),
            Err(Error::NoVersionForThisComputer)
        ));
        let unknown = Target {
            architecture: None,
            ..LINUX_X64
        };
        assert!(matches!(
            inspect_library_for(&elf_header(2, EM_X86_64), unknown),
            Err(Error::NoVersionForThisComputer)
        ));
    }

    #[test]
    fn a_32_bit_library_is_refused() {
        assert!(matches!(
            inspect_library_for(&elf_header(1, EM_386), LINUX_X64),
            Err(Error::NoVersionForThisComputer)
        ));
    }

    #[test]
    fn a_library_for_another_operating_system_has_no_version_for_this_computer() {
        let elf = elf_header(2, EM_X86_64);
        for format in [BinaryFormat::Pe, BinaryFormat::MachO] {
            let target = Target {
                format,
                ..LINUX_X64
            };
            assert!(matches!(
                inspect_library_for(&elf, target),
                Err(Error::NoVersionForThisComputer)
            ));
        }
    }

    #[test]
    fn a_library_without_exports_is_not_a_mumble_plugin() {
        assert!(matches!(
            inspect_library_for(&elf_header(2, EM_X86_64), LINUX_X64),
            Err(Error::NotAMumblePlugin)
        ));
    }

    #[test]
    fn abilities_follow_the_exported_functions() {
        assert_eq!(
            Abilities::from_exports(&MANDATORY_FUNCTIONS),
            Abilities::default()
        );
        for audio in [
            "mumble_onAudioInput",
            "mumble_onAudioSourceFetched",
            "mumble_onAudioOutputAboutToPlay",
        ] {
            assert_eq!(
                Abilities::from_exports(&[audio]),
                Abilities {
                    audio: true,
                    ..Abilities::default()
                }
            );
        }
        assert_eq!(
            Abilities::from_exports(&[
                "mumble_onKeyEvent",
                "mumble_initPositionalData",
                "mumble_onReceiveData",
                "mumble_hasUpdate",
            ]),
            Abilities {
                audio: false,
                keyboard: true,
                positional: true,
                plugin_messages: true,
                self_reported_updates: true,
            }
        );
    }

    #[test]
    fn the_fingerprint_is_lower_case_hex() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    /// A universal Mach-O header with one library of 8 bytes at offset 64.
    fn fat_binary(cpu_type: u32) -> Vec<u8> {
        let mut bytes = 0xcafe_babe_u32.to_be_bytes().to_vec();
        bytes.extend_from_slice(&1u32.to_be_bytes());
        for field in [cpu_type, 0, 64, 8, 0] {
            bytes.extend_from_slice(&field.to_be_bytes());
        }
        bytes.resize(64, 0);
        bytes.extend_from_slice(b"ABCDEFGH");
        bytes
    }

    #[test]
    fn a_universal_library_is_cut_down_to_the_matching_processor() {
        const X86_64: u32 = 0x0100_0007;
        let mac = |architecture| Target {
            format: BinaryFormat::MachO,
            architecture: Some(architecture),
        };
        let bytes = fat_binary(X86_64);
        assert_eq!(
            thin_image(&bytes, mac(Architecture::X86_64)).expect("slice"),
            b"ABCDEFGH"
        );
        assert!(matches!(
            thin_image(&bytes, mac(Architecture::Aarch64)),
            Err(Error::NoVersionForThisComputer)
        ));
        assert!(matches!(
            thin_image(&bytes, LINUX_X64),
            Err(Error::NoVersionForThisComputer)
        ));
        // Anything that is not universal is used as it is.
        let plain = elf_header(2, 62);
        assert_eq!(thin_image(&plain, LINUX_X64).expect("whole file"), plain);
    }
}
