//! Reading a sound pack file (#1113, FR-1.27b): a zip with `manifest.json` and the audio files
//! of its sounds at its root, one per sound or several takes of one (`user_joined_1.wav` …). Everything in it is untrusted: the zip is read in memory with limits
//! on its size, its entries and every file, and nothing is unpacked to disk here.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use serde::{Deserialize, Serialize};
use specta::Type;

use super::SOUND_NAMES;
use super::decode::{AudioKind, Decoded, MAX_SOUND_BYTES, SoundProblem, decode, size_u32};

/// Largest pack file.
pub const MAX_PACK_BYTES: u64 = 40 * 1024 * 1024;

/// Most entries a pack may have, folders and skipped files included.
pub const MAX_ENTRIES: usize = 100;

/// Highest take number: a sound may come as `<name>` and `<name>_1` … `<name>_9`.
pub const MAX_TAKE: u8 = 9;

/// Largest `manifest.json`.
pub const MAX_MANIFEST_BYTES: u64 = 16 * 1024;

/// The manifest format this Mumcord reads.
pub const FORMAT: u32 = 1;

const MANIFEST: &str = "manifest.json";

/// What `manifest.json` says about a pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Manifest {
    pub format: u32,
    pub name: String,
    pub author: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Which manifest field is wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ManifestField {
    Format,
    Name,
    Author,
    Version,
    Description,
}

/// Why a whole pack is refused; nothing of it is installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum PackProblem {
    /// Not a zip file (or a damaged one).
    NotZip,
    /// Larger than 40 MiB.
    TooLarge,
    /// More than 100 entries.
    TooManyEntries,
    /// An entry is encrypted, a link, in a folder or has a path that leaves the pack.
    BadEntry { file: String },
    /// `manifest.json` is missing.
    ManifestMissing,
    /// `manifest.json` is not valid JSON of the expected shape.
    ManifestInvalid,
    /// A manifest field is missing, empty, too long or has control characters.
    ManifestField { field: ManifestField },
    /// The pack is made for a newer Mumcord.
    NewerFormat { format: u32 },
    /// A sound file has a type Mumcord does not play.
    Unsupported { file: String },
    /// A sound file cannot be decoded.
    Unreadable { file: String },
    /// Two files are for the same sound.
    Duplicate { sound: String },
    /// No usable sound is left.
    NoSounds,
}

/// One sound of a pack that is used.
#[derive(Debug, Clone, PartialEq)]
pub struct PackSound {
    /// The sound name (`user_joined` …).
    pub name: String,
    /// Its first take: `<name>`, else the lowest numbered one.
    pub decoded: Decoded,
    /// Its further takes, by number. Each time the sound plays, one of all its takes is picked
    /// at random, so a sound heard often does not always sound the same.
    pub more_takes: Vec<Decoded>,
}

impl PackSound {
    /// Every take: the first, then the further ones.
    pub fn takes(&self) -> impl Iterator<Item = &Decoded> {
        std::iter::once(&self.decoded).chain(&self.more_takes)
    }
}

/// A sound file of a pack that is left out, with the reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RejectedSound {
    pub name: String,
    pub problem: SoundProblem,
}

/// A readable pack: its manifest, the sounds it brings and what was left out.
#[derive(Debug, Clone, PartialEq)]
pub struct Pack {
    pub manifest: Manifest,
    /// In the order of [`SOUND_NAMES`].
    pub sounds: Vec<PackSound>,
    /// Too long or too big; their events play the fallback theme.
    pub rejected: Vec<RejectedSound>,
    /// Files with a sound name this Mumcord does not know.
    pub skipped: Vec<String>,
}

impl Pack {
    /// The decoded sound `name`, if the pack has it.
    pub fn sound(&self, name: &str) -> Option<&Decoded> {
        self.sounds
            .iter()
            .find(|s| s.name == name)
            .map(|s| &s.decoded)
    }

    /// Every take of sound `name`; none if the pack does not have it.
    pub fn takes(&self, name: &str) -> Vec<&Decoded> {
        self.sounds
            .iter()
            .find(|s| s.name == name)
            .map(|s| s.takes().collect())
            .unwrap_or_default()
    }
}

/// The sound a file stem is a take of: the sound name itself, or the name with `_1` … `_9`.
pub fn sound_of_take(stem: &str) -> Option<&'static str> {
    if let Some(name) = SOUND_NAMES.iter().copied().find(|n| *n == stem) {
        return Some(name);
    }
    let (name, number) = stem.rsplit_once('_')?;
    let take = number.parse::<u8>().ok()?;
    if number.len() != 1 || !(1..=MAX_TAKE).contains(&take) {
        return None;
    }
    SOUND_NAMES.iter().copied().find(|n| *n == name)
}

/// Reads and checks the pack in `data`. Returns every reason it is refused, so the import
/// dialog can list them all.
pub fn read_pack(data: &[u8]) -> Result<Pack, Vec<PackProblem>> {
    if data.len() as u64 > MAX_PACK_BYTES {
        return Err(vec![PackProblem::TooLarge]);
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(data)).map_err(|_| vec![PackProblem::NotZip])?;
    if zip.len() > MAX_ENTRIES {
        return Err(vec![PackProblem::TooManyEntries]);
    }
    let mut problems = Vec::new();
    let mut manifest = None;
    let mut files: BTreeMap<String, (String, AudioKind, Vec<u8>)> = BTreeMap::new();
    let mut skipped = Vec::new();
    let mut rejected = Vec::new();
    for index in 0..zip.len() {
        let Ok(entry) = zip.by_index_raw(index) else {
            return Err(vec![PackProblem::NotZip]);
        };
        let Ok(name) = entry.name().map(|n| n.into_owned()) else {
            return Err(vec![PackProblem::NotZip]);
        };
        if ignored(&name) {
            continue;
        }
        if entry.encrypted() || entry.is_symlink() || entry.is_dir() || !plain_name(&name) {
            problems.push(PackProblem::BadEntry { file: name });
            continue;
        }
        let declared = entry.size();
        drop(entry);
        if name == MANIFEST {
            match read_entry(&mut zip, index, MAX_MANIFEST_BYTES) {
                Some(Ok(bytes)) => manifest = Some(parse_manifest(&bytes)),
                Some(Err(())) | None => problems.push(PackProblem::ManifestInvalid),
            }
            continue;
        }
        let (stem, ext) = name.rsplit_once('.').unwrap_or((name.as_str(), ""));
        let Some(kind) = AudioKind::from_extension(ext) else {
            problems.push(PackProblem::Unsupported { file: name });
            continue;
        };
        if sound_of_take(stem).is_none() {
            skipped.push(name);
            continue;
        }
        if files.contains_key(stem) {
            problems.push(PackProblem::Duplicate {
                sound: stem.to_owned(),
            });
            continue;
        }
        if declared > MAX_SOUND_BYTES {
            rejected.push(RejectedSound {
                name: stem.to_owned(),
                problem: SoundProblem::TooLarge {
                    bytes: size_u32(declared),
                },
            });
            continue;
        }
        match read_entry(&mut zip, index, MAX_SOUND_BYTES) {
            Some(Ok(bytes)) => {
                files.insert(stem.to_owned(), (name.clone(), kind, bytes));
            }
            // The declared size lied: the entry is bigger than it says.
            Some(Err(())) => rejected.push(RejectedSound {
                name: stem.to_owned(),
                problem: SoundProblem::TooLarge {
                    bytes: size_u32(MAX_SOUND_BYTES + 1),
                },
            }),
            None => problems.push(PackProblem::Unreadable { file: name }),
        }
    }
    let manifest = match manifest {
        Some(Ok(manifest)) => Some(manifest),
        Some(Err(problem)) => {
            problems.push(problem);
            None
        }
        None => {
            if !problems.contains(&PackProblem::ManifestInvalid) {
                problems.push(PackProblem::ManifestMissing);
            }
            None
        }
    };
    let mut sounds = Vec::new();
    for name in SOUND_NAMES {
        // The stems sort as `name`, `name_1` … `name_9`: the takes in their order.
        let mut takes = Vec::new();
        for (stem, (file, kind, bytes)) in &files {
            if sound_of_take(stem) != Some(*name) {
                continue;
            }
            match decode(bytes, *kind) {
                Ok(decoded) => takes.push(decoded),
                Err(problem @ (SoundProblem::TooLong { .. } | SoundProblem::TooLarge { .. })) => {
                    rejected.push(RejectedSound {
                        name: stem.clone(),
                        problem,
                    });
                }
                Err(SoundProblem::Unsupported | SoundProblem::Unreadable) => {
                    problems.push(PackProblem::Unreadable { file: file.clone() });
                }
            }
        }
        let mut takes = takes.into_iter();
        if let Some(decoded) = takes.next() {
            sounds.push(PackSound {
                name: (*name).to_owned(),
                decoded,
                more_takes: takes.collect(),
            });
        }
    }
    if sounds.is_empty() && problems.is_empty() {
        problems.push(PackProblem::NoSounds);
    }
    match manifest {
        Some(manifest) if problems.is_empty() => {
            rejected.sort_by_key(|r| {
                let sound = sound_of_take(&r.name);
                (
                    SOUND_NAMES.iter().position(|n| Some(*n) == sound),
                    r.name.clone(),
                )
            });
            Ok(Pack {
                manifest,
                sounds,
                rejected,
                skipped,
            })
        }
        _ => Err(problems),
    }
}

/// macOS resource folders and hidden files at the root, which zip tools add on their own.
fn ignored(name: &str) -> bool {
    name.starts_with("__MACOSX/") || (name.starts_with('.') && plain_name(name))
}

/// A file name at the root of the pack: no folder, no backslash, no `..`, no absolute path.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['/', '\\', ':'])
        && !name.contains("..")
        && !name.chars().any(char::is_control)
}

/// The bytes of entry `index`, at most `limit` of them. `None` if the entry cannot be read,
/// `Some(Err)` if it is bigger than `limit`.
fn read_entry(
    zip: &mut zip::ZipArchive<Cursor<&[u8]>>,
    index: usize,
    limit: u64,
) -> Option<Result<Vec<u8>, ()>> {
    let entry = zip.by_index(index).ok()?;
    let mut bytes = Vec::new();
    entry.take(limit + 1).read_to_end(&mut bytes).ok()?;
    Some(if bytes.len() as u64 > limit {
        Err(())
    } else {
        Ok(bytes)
    })
}

/// Parses and checks `manifest.json`.
pub fn parse_manifest(bytes: &[u8]) -> Result<Manifest, PackProblem> {
    let mut manifest: Manifest =
        serde_json::from_slice(bytes).map_err(|_| PackProblem::ManifestInvalid)?;
    if manifest.format > FORMAT {
        return Err(PackProblem::NewerFormat {
            format: manifest.format,
        });
    }
    if manifest.format == 0 {
        return Err(PackProblem::ManifestField {
            field: ManifestField::Format,
        });
    }
    let check = |text: &mut String, max: usize, field: ManifestField| {
        let trimmed = text.trim();
        if trimmed.is_empty()
            || trimmed.chars().count() > max
            || trimmed.chars().any(char::is_control)
        {
            return Err(PackProblem::ManifestField { field });
        }
        *text = trimmed.to_owned();
        Ok(())
    };
    check(&mut manifest.name, 40, ManifestField::Name)?;
    check(&mut manifest.author, 40, ManifestField::Author)?;
    check(&mut manifest.version, 20, ManifestField::Version)?;
    if let Some(description) = manifest.description.as_mut() {
        if description.trim().is_empty() {
            manifest.description = None;
        } else {
            check(description, 200, ManifestField::Description)?;
        }
    }
    Ok(manifest)
}

/// The id of a pack named `name`: lowercase ASCII letters and digits, other runs become one
/// dash, at most 40 characters; `pack` if nothing is left.
pub fn pack_id(name: &str) -> String {
    let mut id = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            id.push(c.to_ascii_lowercase());
        } else if !id.is_empty() && !id.ends_with('-') {
            id.push('-');
        }
    }
    let mut id: String = id.trim_end_matches('-').chars().take(40).collect();
    while id.ends_with('-') {
        id.pop();
    }
    if id.is_empty() { "pack".to_owned() } else { id }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use std::io::Write;

    use super::super::decode::tests::{ogg_opus, wav};
    use super::*;

    pub(crate) const MANIFEST_JSON: &str =
        r#"{"format":1,"name":"Test Pack","author":"Tester","version":"1.0"}"#;

    /// A zip of `entries` (name, bytes), deflated.
    pub(crate) fn zip_of(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut out);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in entries {
            zip.start_file(*name, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        out.into_inner()
    }

    fn quiet(ms: u32) -> Vec<u8> {
        wav(ms, 48_000, 0.05)
    }

    fn problems(data: &[u8]) -> Vec<PackProblem> {
        read_pack(data).unwrap_err()
    }

    #[test]
    fn a_valid_pack_reads_with_its_sounds_in_order() {
        let pack = read_pack(&zip_of(&[
            ("mention.wav", quiet(200)),
            ("manifest.json", MANIFEST_JSON.into()),
            ("user_joined.ogg", ogg_opus(300, 1)),
            (".DS_Store", vec![1, 2, 3]),
            ("__MACOSX/._mention.wav", vec![0]),
        ]))
        .unwrap();
        assert_eq!(pack.manifest.name, "Test Pack");
        let names: Vec<&str> = pack.sounds.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["mention", "user_joined"]);
        assert!(pack.sound("mention").is_some());
        assert!(pack.sound("message").is_none());
        assert!(pack.rejected.is_empty() && pack.skipped.is_empty());
    }

    #[test]
    fn too_long_and_too_big_sounds_are_left_out_not_cut() {
        let pack = read_pack(&zip_of(&[
            ("manifest.json", MANIFEST_JSON.into()),
            ("message.wav", quiet(200)),
            ("mention.wav", wav(4100, 8000, 0.05)),
            ("quit.wav", vec![0; MAX_SOUND_BYTES as usize + 10]),
            ("future_event.wav", quiet(100)),
        ]))
        .unwrap();
        assert_eq!(pack.sounds.len(), 1);
        assert_eq!(
            pack.rejected,
            vec![
                RejectedSound {
                    name: "mention".into(),
                    problem: SoundProblem::TooLong { ms: 4100 },
                },
                RejectedSound {
                    name: "quit".into(),
                    problem: SoundProblem::TooLarge {
                        bytes: size_u32(MAX_SOUND_BYTES + 10)
                    },
                },
            ]
        );
        assert_eq!(pack.skipped, vec!["future_event.wav".to_owned()]);
    }

    #[test]
    fn a_sound_may_come_in_numbered_takes() {
        let pack = read_pack(&zip_of(&[
            ("manifest.json", MANIFEST_JSON.into()),
            ("user_joined_3.wav", quiet(300)),
            ("user_joined_1.wav", quiet(100)),
            ("user_joined.wav", quiet(200)),
            ("user_joined_2.wav", wav(4100, 8000, 0.05)),
            ("user_left_2.wav", quiet(400)),
            ("user_left_0.wav", quiet(100)),
            ("user_left_10.wav", quiet(100)),
            ("user_left_01.wav", quiet(100)),
            ("future_event_1.wav", quiet(100)),
        ]))
        .unwrap();
        let lengths = |name| -> Vec<u32> { pack.takes(name).iter().map(|d| d.ms()).collect() };
        // The plain name first, then by number; the too long take is left out.
        assert_eq!(lengths("user_joined"), [200, 100, 300]);
        assert_eq!(pack.sound("user_joined").map(Decoded::ms), Some(200));
        // A sound without the plain name starts with its lowest take.
        assert_eq!(lengths("user_left"), [400]);
        assert!(pack.takes("message").is_empty());
        assert_eq!(
            pack.rejected,
            vec![RejectedSound {
                name: "user_joined_2".into(),
                problem: SoundProblem::TooLong { ms: 4100 },
            }]
        );
        let mut skipped = pack.skipped.clone();
        skipped.sort();
        assert_eq!(
            skipped,
            [
                "future_event_1.wav",
                "user_left_0.wav",
                "user_left_01.wav",
                "user_left_10.wav"
            ]
        );
    }

    #[test]
    fn two_files_for_one_take_are_refused() {
        assert_eq!(
            problems(&zip_of(&[
                ("manifest.json", MANIFEST_JSON.into()),
                ("user_joined_1.wav", quiet(100)),
                ("user_joined_1.ogg", ogg_opus(100, 1)),
            ])),
            vec![PackProblem::Duplicate {
                sound: "user_joined_1".into()
            }]
        );
    }

    #[test]
    fn not_a_zip_and_too_large_are_refused() {
        assert_eq!(problems(b"hello"), vec![PackProblem::NotZip]);
        let huge = vec![0u8; MAX_PACK_BYTES as usize + 1];
        assert_eq!(problems(&huge), vec![PackProblem::TooLarge]);
    }

    #[test]
    fn too_many_entries_are_refused() {
        let entries: Vec<(String, Vec<u8>)> = (0..=MAX_ENTRIES)
            .map(|i| (format!("x{i}.txt"), Vec::new()))
            .collect();
        let refs: Vec<(&str, Vec<u8>)> = entries
            .iter()
            .map(|(n, b)| (n.as_str(), b.clone()))
            .collect();
        assert_eq!(problems(&zip_of(&refs)), vec![PackProblem::TooManyEntries]);
    }

    #[test]
    fn paths_that_leave_the_pack_and_folders_are_refused() {
        for name in [
            "../user_joined.wav",
            "/etc/user_joined.wav",
            "sounds/user_joined.wav",
            "..\\user_joined.wav",
            "C:user_joined.wav",
            "a\u{0}.wav",
        ] {
            assert!(!plain_name(name), "{name}");
        }
        assert!(plain_name("user_joined.wav"));
        // What a zip tool keeps of such names is refused in the pack too.
        for name in [
            "../user_joined.wav",
            "sounds/user_joined.wav",
            "..\\user_joined.wav",
            "C:user_joined.wav",
        ] {
            let found = read_pack(&zip_of(&[
                ("manifest.json", MANIFEST_JSON.into()),
                ("message.wav", quiet(100)),
                (name, quiet(100)),
            ]))
            .unwrap_err();
            assert_eq!(
                found,
                vec![PackProblem::BadEntry { file: name.into() }],
                "{name}"
            );
        }
    }

    #[test]
    fn links_and_folder_entries_are_refused() {
        let mut out = Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut out);
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("manifest.json", options).unwrap();
        zip.write_all(MANIFEST_JSON.as_bytes()).unwrap();
        zip.add_directory("sounds/", options).unwrap();
        zip.add_symlink("message.wav", "/etc/passwd", options)
            .unwrap();
        zip.finish().unwrap();
        let found = problems(&out.into_inner());
        assert!(found.contains(&PackProblem::BadEntry {
            file: "sounds/".into()
        }));
        assert!(found.contains(&PackProblem::BadEntry {
            file: "message.wav".into()
        }));
    }

    #[test]
    fn encrypted_entries_are_refused() {
        let mut data = zip_of(&[
            ("manifest.json", MANIFEST_JSON.into()),
            ("message.wav", quiet(100)),
        ]);
        // Sets the "encrypted" flag of every local and central header.
        for sig in [[0x50, 0x4b, 0x03, 0x04], [0x50, 0x4b, 0x01, 0x02]] {
            let flag = if sig[2] == 3 { 6 } else { 8 };
            let starts: Vec<usize> = data
                .windows(4)
                .enumerate()
                .filter(|(_, w)| *w == sig)
                .map(|(i, _)| i)
                .collect();
            for start in starts {
                data[start + flag] |= 1;
            }
        }
        let found = problems(&data);
        assert!(
            found.contains(&PackProblem::BadEntry {
                file: "message.wav".into()
            }),
            "{found:?}"
        );
    }

    #[test]
    fn manifest_problems_are_reported() {
        let sound = ("message.wav", quiet(100));
        assert_eq!(
            problems(&zip_of(std::slice::from_ref(&sound))),
            vec![PackProblem::ManifestMissing]
        );
        assert_eq!(
            problems(&zip_of(&[("manifest.json", b"{".to_vec()), sound.clone()])),
            vec![PackProblem::ManifestInvalid]
        );
        assert_eq!(
            problems(&zip_of(&[
                ("manifest.json", vec![b' '; MAX_MANIFEST_BYTES as usize + 1]),
                sound.clone()
            ])),
            vec![PackProblem::ManifestInvalid]
        );
        assert_eq!(
            problems(&zip_of(&[
                (
                    "manifest.json",
                    br#"{"format":2,"name":"A","author":"B","version":"1"}"#.to_vec()
                ),
                sound
            ])),
            vec![PackProblem::NewerFormat { format: 2 }]
        );
    }

    #[test]
    fn manifest_fields_are_checked_and_trimmed() {
        let field = |json: &str| match parse_manifest(json.as_bytes()) {
            Err(PackProblem::ManifestField { field }) => Some(field),
            _ => None,
        };
        assert_eq!(
            field(r#"{"format":0,"name":"A","author":"B","version":"1"}"#),
            Some(ManifestField::Format)
        );
        assert_eq!(
            field(r#"{"format":1,"name":"  ","author":"B","version":"1"}"#),
            Some(ManifestField::Name)
        );
        let long = "x".repeat(41);
        assert_eq!(
            field(&format!(
                r#"{{"format":1,"name":"A","author":"{long}","version":"1"}}"#
            )),
            Some(ManifestField::Author)
        );
        assert_eq!(
            field(r#"{"format":1,"name":"A","author":"B","version":"1\u0007"}"#),
            Some(ManifestField::Version)
        );
        let long = "x".repeat(201);
        assert_eq!(
            field(&format!(
                r#"{{"format":1,"name":"A","author":"B","version":"1","description":"{long}"}}"#
            )),
            Some(ManifestField::Description)
        );
        let ok = parse_manifest(
            br#"{"format":1,"name":" Calm ","author":"Me","version":"2","description":" ","extra":true}"#,
        )
        .unwrap();
        assert_eq!(ok.name, "Calm");
        assert_eq!(ok.description, None);
    }

    #[test]
    fn bad_audio_is_refused_with_the_file_name() {
        let found = problems(&zip_of(&[
            ("manifest.json", MANIFEST_JSON.into()),
            ("message.aiff", vec![1]),
            ("mention.mp3", b"not an mp3".to_vec()),
            ("quit.wav", quiet(100)),
            ("quit.ogg", ogg_opus(100, 1)),
        ]));
        assert_eq!(
            found,
            vec![
                PackProblem::Unsupported {
                    file: "message.aiff".into()
                },
                PackProblem::Duplicate {
                    sound: "quit".into()
                },
                PackProblem::Unreadable {
                    file: "mention.mp3".into()
                },
            ]
        );
    }

    #[test]
    fn a_pack_without_usable_sounds_is_refused() {
        assert_eq!(
            problems(&zip_of(&[("manifest.json", MANIFEST_JSON.into())])),
            vec![PackProblem::NoSounds]
        );
        assert_eq!(
            problems(&zip_of(&[
                ("manifest.json", MANIFEST_JSON.into()),
                ("mention.wav", wav(3500, 8000, 0.05)),
            ])),
            vec![PackProblem::NoSounds]
        );
    }

    #[test]
    fn ids_come_from_the_name() {
        assert_eq!(pack_id("Retro Arcade"), "retro-arcade");
        assert_eq!(pack_id("  Lo-fi  Desk!! 2 "), "lo-fi-desk-2");
        assert_eq!(pack_id("日本"), "pack");
        assert_eq!(pack_id(&"a".repeat(60)).len(), 40);
        assert_eq!(pack_id(&format!("{}-b", "a".repeat(39))), "a".repeat(39));
    }
}
