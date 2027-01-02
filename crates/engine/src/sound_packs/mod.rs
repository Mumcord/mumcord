//! Sound packs and own sounds (#1113, FR-1.27b). A pack is a zip with `manifest.json` and one
//! audio file per sound ([`pack`]); [`decode`] turns its files into 48 kHz mono within the
//! limits and the loudness cap. The [`SoundLibrary`] installs packs as plain WAV files in the
//! data folder, keeps the own sound of each replaced event there, ships the bundled packs
//! Retro Arcade, Calm, Lo-fi and Heeey in the same format, and resolves which samples a sound
//! plays: own file, then the chosen pack, then the built-in theme. A pack sound with several
//! takes plays one of them at random each time.
//!
//! Everything here runs on the engine's command and event threads. The audio thread only gets
//! the finished samples through the mixer's mix-in port.

pub mod decode;
pub mod pack;

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use mumcord_store::{NotifyEvent, SoundSettings};
use serde::Serialize;
use specta::Type;

use crate::plugin_sounds::{SAMPLE_RATE, decode_wav};
use crate::sounds::Sound;
use decode::{AudioKind, SoundProblem};
use pack::{Manifest, Pack, PackProblem, RejectedSound};

/// The sound names a pack may bring, in the order of the settings list: the file names of the
/// built-in themes (`assets/sounds/rich/`).
pub const SOUND_NAMES: &[&str] = &[
    "message",
    "mention",
    "user_joined",
    "user_left",
    "server_joined",
    "server_left",
    "voice_join",
    "channel_switch",
    "mute",
    "unmute",
    "deafen",
    "undeafen",
    "hang_up",
    "quit",
    "party_started",
    "party_joined",
    "party_left",
    "share_started",
    "share_stopped",
    "viewer_started",
    "viewer_stopped",
    "camera_started",
    "camera_stopped",
    "own_camera_started",
    "own_camera_stopped",
    "plugin_activity",
    "plugin_event",
    "kicked",
    "banned",
];

/// Folder of the installed packs and own sounds in the data folder.
pub const DIR_NAME: &str = "sound-packs";

/// Sub-folder of the own sounds.
const CUSTOM_DIR: &str = "custom";

const MANIFEST_FILE: &str = "manifest.json";

/// The packs Mumcord ships (#1113), in the format users import.
const BUILT_IN: &[(&str, &[u8])] = &[
    (
        "retro-arcade",
        include_bytes!("../../../../assets/sounds/packs/retro-arcade.mcsounds"),
    ),
    (
        "calm",
        include_bytes!("../../../../assets/sounds/packs/calm.mcsounds"),
    ),
    (
        "lo-fi",
        include_bytes!("../../../../assets/sounds/packs/lo-fi.mcsounds"),
    ),
    (
        "heeey",
        include_bytes!("../../../../assets/sounds/packs/heeey.mcsounds"),
    ),
];

/// Bars of the waveform in the replace dialog.
const WAVEFORM_BARS: usize = 120;

/// An installed or built-in pack, as the settings list it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PackInfo {
    pub id: String,
    pub manifest: Manifest,
    /// Shipped with Mumcord; cannot be removed.
    pub built_in: bool,
    /// The sound names it brings, in the order of [`SOUND_NAMES`].
    pub sounds: Vec<String>,
    /// Size on disk (or of the bundled file).
    pub bytes: u32,
}

/// One sound of a pack in the import dialog.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PreviewSound {
    pub name: String,
    pub ms: u32,
    pub made_quieter: bool,
}

/// What the import dialog shows about a readable pack.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PackPreview {
    pub id: String,
    pub manifest: Manifest,
    pub sounds: Vec<PreviewSound>,
    /// Left out: too long or too big.
    pub rejected: Vec<RejectedSound>,
    /// Files with an unknown sound name.
    pub skipped: Vec<String>,
    /// Sounds the pack does not have; they come from the fallback pack or theme.
    pub missing: Vec<String>,
    /// The version of the installed pack this one replaces.
    pub replaces: Option<String>,
}

/// The result of reading a pack file for the import dialog.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum PackReport {
    Ok {
        file_name: String,
        preview: Box<PackPreview>,
    },
    Invalid {
        file_name: String,
        problems: Vec<PackProblem>,
    },
}

/// What the replace dialog shows about a picked file.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CustomReport {
    pub file_name: String,
    pub kind: Option<AudioKind>,
    pub bytes: u32,
    /// Length, if the file could be decoded.
    pub ms: Option<u32>,
    /// Peaks 0–100 across the sound.
    pub waveform: Vec<u8>,
    /// Why the file cannot be used; `None` if it can.
    pub problem: Option<SoundProblem>,
}

/// Why a library change failed.
#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("no pack or sound was inspected")]
    NothingPending,
    #[error("built-in packs cannot be removed")]
    BuiltIn,
    #[error("no such sound pack")]
    NotFound,
    #[error("sound packs are not available without a data folder")]
    NoDataFolder,
    #[error("cannot write the sound files: {0}")]
    Io(#[from] std::io::Error),
}

/// Where a sound's samples come from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Source {
    Custom(NotifyEvent),
    /// Take `u8` of a sound of an imported pack; 0 is the first.
    Pack(String, &'static str, u8),
}

/// A pack read and checked for the import dialog, waiting for "Install".
struct PendingPack {
    id: String,
    pack: Pack,
}

/// A file picked in the replace dialog, decoded and capped, waiting for "Use this sound".
struct PendingCustom {
    file_name: String,
    samples: Vec<f32>,
}

/// Installed packs, own sounds and the samples they resolve to. Cheap to share.
pub struct SoundLibrary {
    /// `sound-packs/` in the data folder; `None` plays only the built-in themes and packs.
    dir: Option<PathBuf>,
    /// Samples read from disk, `None` for files that are missing or broken. Cleared on every
    /// change.
    cache: Mutex<HashMap<Source, Option<Arc<[f32]>>>>,
    pending_pack: Mutex<Option<PendingPack>>,
    pending_custom: Mutex<Option<PendingCustom>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The bundled packs, read once on first use through the same checks as imported ones.
fn built_in() -> &'static [(&'static str, Pack, u32)] {
    static PACKS: OnceLock<Vec<(&'static str, Pack, u32)>> = OnceLock::new();
    PACKS.get_or_init(|| {
        BUILT_IN
            .iter()
            .filter_map(|(id, bytes)| match pack::read_pack(bytes) {
                Ok(pack) => Some((*id, pack, decode::size_u32(bytes.len() as u64))),
                Err(problems) => {
                    tracing::error!(id, ?problems, "a bundled sound pack is broken");
                    None
                }
            })
            .collect()
    })
}

fn built_in_pack(id: &str) -> Option<&'static Pack> {
    built_in()
        .iter()
        .find(|(built, _, _)| *built == id)
        .map(|(_, pack, _)| pack)
}

/// The stored name of `event`, as in the settings (`channel_joins` …).
fn event_key(event: NotifyEvent) -> String {
    serde_json::to_value(event)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The static name of a sound file, if it is one of [`SOUND_NAMES`].
fn sound_name(name: &str) -> Option<&'static str> {
    SOUND_NAMES.iter().copied().find(|n| *n == name)
}

/// The file of take `take` of sound `name` in an installed pack: `user_joined.wav` for the
/// first, `user_joined_1.wav` … for the further ones.
fn take_file(name: &str, take: u8) -> String {
    if take == 0 {
        format!("{name}.wav")
    } else {
        format!("{name}_{take}.wav")
    }
}

/// One of `takes` at random; `None` if there are none.
fn pick<T>(takes: &[T]) -> Option<&T> {
    match takes.len() {
        0 => None,
        n => takes.get(rand::random_range(0..n)),
    }
}

/// Writes `samples` as a 16-bit 48 kHz mono WAV.
fn write_wav(path: &Path, samples: &[f32]) -> std::io::Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut bytes = Cursor::new(Vec::new());
    let mut writer = hound::WavWriter::new(&mut bytes, spec).map_err(std::io::Error::other)?;
    for s in samples {
        #[allow(clippy::cast_possible_truncation)]
        let value = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        writer.write_sample(value).map_err(std::io::Error::other)?;
    }
    writer.finalize().map_err(std::io::Error::other)?;
    std::fs::write(path, bytes.into_inner())
}

/// Reads one of the library's own WAV files.
fn read_wav(path: &Path) -> Option<Arc<[f32]>> {
    let bytes = std::fs::read(path).ok()?;
    let (samples, _) = decode_wav(&bytes)?;
    Some(samples.into())
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl SoundLibrary {
    /// A library with its files in `data_dir/sound-packs/`.
    pub fn new(data_dir: &Path) -> Arc<Self> {
        Self::with_dir(Some(data_dir.join(DIR_NAME)))
    }

    /// A library with only the built-in themes and packs (tests, no data folder).
    pub fn built_in_only() -> Arc<Self> {
        Self::with_dir(None)
    }

    fn with_dir(dir: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            dir,
            cache: Mutex::new(HashMap::new()),
            pending_pack: Mutex::new(None),
            pending_custom: Mutex::new(None),
        })
    }

    fn dir(&self) -> Result<&Path, LibraryError> {
        self.dir.as_deref().ok_or(LibraryError::NoDataFolder)
    }

    fn changed(&self) {
        lock(&self.cache).clear();
    }

    /// The samples `sound` plays with `settings`: the event's own file, else the chosen pack's
    /// sound, else the fallback pack's, else the built-in theme's. Without a chosen pack the
    /// theme plays alone.
    pub fn samples(&self, sound: Sound, settings: &SoundSettings) -> Arc<[f32]> {
        let event = sound.event();
        if settings.custom(event).is_some()
            && let Some(samples) = self.cached(Source::Custom(event))
        {
            return samples;
        }
        if let Some(id) = settings.pack.as_deref()
            && let Some(samples) = self.pack_samples(id, sound.file()).or_else(|| {
                let fallback = settings.fallback_pack.as_deref()?;
                self.pack_samples(fallback, sound.file())
            })
        {
            return samples;
        }
        sound.samples(settings.theme).into()
    }

    /// The samples of sound `name` in pack `id`, if it has it: one of its takes at random.
    fn pack_samples(&self, id: &str, name: &'static str) -> Option<Arc<[f32]>> {
        if let Some(pack) = built_in_pack(id) {
            return pick(&pack.takes(name)).map(|d| d.samples.clone().into());
        }
        // An installed pack's takes are numbered without gaps: the first missing file ends them.
        let takes: Vec<Arc<[f32]>> = (0..=pack::MAX_TAKE)
            .map_while(|take| self.cached(Source::Pack(id.to_owned(), name, take)))
            .collect();
        pick(&takes).cloned()
    }

    fn cached(&self, source: Source) -> Option<Arc<[f32]>> {
        let dir = self.dir.as_deref()?;
        let mut cache = lock(&self.cache);
        cache
            .entry(source)
            .or_insert_with_key(|source| match source {
                Source::Custom(event) => read_wav(
                    &dir.join(CUSTOM_DIR)
                        .join(format!("{}.wav", event_key(*event))),
                ),
                Source::Pack(id, name, take) => {
                    if !installed_id(id) {
                        return None;
                    }
                    read_wav(&dir.join(id).join(take_file(name, *take)))
                }
            })
            .clone()
    }

    /// The ▶ preview of a pack card: its own join sound, else its first sound.
    pub fn pack_preview(&self, id: &str) -> Option<Arc<[f32]>> {
        let info = self.packs().into_iter().find(|p| p.id == id)?;
        let name = if info.sounds.iter().any(|s| s == "voice_join") {
            "voice_join"
        } else {
            sound_name(info.sounds.first()?)?
        };
        self.pack_samples(id, name)
    }

    /// The bundled packs, then the imported ones by name.
    pub fn packs(&self) -> Vec<PackInfo> {
        let mut packs: Vec<PackInfo> = built_in()
            .iter()
            .map(|(id, pack, bytes)| PackInfo {
                id: (*id).to_owned(),
                manifest: pack.manifest.clone(),
                built_in: true,
                sounds: pack.sounds.iter().map(|s| s.name.clone()).collect(),
                bytes: *bytes,
            })
            .collect();
        let mut imported = self.imported();
        imported.sort_by_key(|p| p.manifest.name.to_lowercase());
        packs.extend(imported);
        packs
    }

    fn imported(&self) -> Vec<PackInfo> {
        let Some(dir) = self.dir.as_deref() else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let id = entry.file_name().to_str()?.to_owned();
                if !installed_id(&id) {
                    return None;
                }
                let folder = entry.path();
                let manifest = std::fs::read(folder.join(MANIFEST_FILE)).ok()?;
                let manifest = match pack::parse_manifest(&manifest) {
                    Ok(manifest) => manifest,
                    Err(problem) => {
                        tracing::warn!(%id, ?problem, "an installed sound pack is broken");
                        return None;
                    }
                };
                let mut bytes = 0;
                let sounds = SOUND_NAMES
                    .iter()
                    .filter(|name| {
                        let takes: Vec<u64> = (0..=pack::MAX_TAKE)
                            .map_while(|take| {
                                std::fs::metadata(folder.join(take_file(name, take))).ok()
                            })
                            .map(|m| m.len())
                            .collect();
                        bytes += takes.iter().map(|len| decode::size_u32(*len)).sum::<u32>();
                        !takes.is_empty()
                    })
                    .map(|name| (*name).to_owned())
                    .collect();
                Some(PackInfo {
                    id,
                    manifest,
                    built_in: false,
                    sounds,
                    bytes,
                })
            })
            .collect()
    }

    /// Reads the pack file at `path` for the import dialog. A readable pack waits for
    /// [`install_pending`](Self::install_pending).
    pub fn inspect_pack(&self, path: &Path) -> PackReport {
        let file_name = file_name_of(path);
        let data = match std::fs::metadata(path) {
            Ok(meta) if meta.len() > pack::MAX_PACK_BYTES => Err(PackProblem::TooLarge),
            Ok(_) => std::fs::read(path).map_err(|_| PackProblem::NotZip),
            Err(_) => Err(PackProblem::NotZip),
        };
        let result = data
            .map_err(|problem| vec![problem])
            .and_then(|data| pack::read_pack(&data));
        let pack = match result {
            Ok(pack) => pack,
            Err(problems) => {
                *lock(&self.pending_pack) = None;
                return PackReport::Invalid {
                    file_name,
                    problems,
                };
            }
        };
        let id = self.id_for(&pack.manifest.name);
        let replaces = self
            .imported()
            .into_iter()
            .find(|p| p.id == id)
            .map(|p| p.manifest.version);
        let preview = PackPreview {
            id: id.clone(),
            manifest: pack.manifest.clone(),
            sounds: pack
                .sounds
                .iter()
                .map(|s| PreviewSound {
                    name: s.name.clone(),
                    ms: s.decoded.ms(),
                    made_quieter: s.decoded.made_quieter(),
                })
                .collect(),
            rejected: pack.rejected.clone(),
            skipped: pack.skipped.clone(),
            missing: SOUND_NAMES
                .iter()
                .filter(|name| pack.sound(name).is_none())
                .map(|name| (*name).to_owned())
                .collect(),
            replaces,
        };
        *lock(&self.pending_pack) = Some(PendingPack { id, pack });
        PackReport::Ok {
            file_name,
            preview: Box::new(preview),
        }
    }

    /// The id an imported pack named `name` gets; never one of the bundled packs' ids.
    fn id_for(&self, name: &str) -> String {
        let id = pack::pack_id(name);
        if installed_id(&id) {
            id
        } else {
            format!("{id}-imported")
        }
    }

    /// Sound `name` of the pack waiting in the import dialog.
    pub fn pending_pack_sound(&self, name: &str) -> Option<Vec<f32>> {
        lock(&self.pending_pack)
            .as_ref()?
            .pack
            .sound(name)
            .map(|d| d.samples.clone())
    }

    /// Installs the pack waiting in the import dialog, replacing an imported pack with the same
    /// id. Returns its id.
    pub fn install_pending(&self) -> Result<String, LibraryError> {
        let dir = self.dir()?.to_owned();
        let PendingPack { id, pack } = lock(&self.pending_pack)
            .take()
            .ok_or(LibraryError::NothingPending)?;
        std::fs::create_dir_all(&dir)?;
        let staging = dir.join(format!(".install-{id}-{}", std::process::id()));
        if staging.exists() {
            std::fs::remove_dir_all(&staging)?;
        }
        std::fs::create_dir_all(&staging)?;
        let written = (|| {
            let manifest =
                serde_json::to_vec_pretty(&pack.manifest).map_err(std::io::Error::other)?;
            std::fs::write(staging.join(MANIFEST_FILE), manifest)?;
            for sound in &pack.sounds {
                for (take, decoded) in (0..).zip(sound.takes()) {
                    write_wav(
                        &staging.join(take_file(&sound.name, take)),
                        &decoded.samples,
                    )?;
                }
            }
            let target = dir.join(&id);
            if target.exists() {
                std::fs::remove_dir_all(&target)?;
            }
            std::fs::rename(&staging, &target)
        })();
        if written.is_err() {
            let _ = std::fs::remove_dir_all(&staging);
        }
        written?;
        self.changed();
        Ok(id)
    }

    /// Removes the imported pack `id`.
    pub fn remove(&self, id: &str) -> Result<(), LibraryError> {
        if built_in_pack(id).is_some() {
            return Err(LibraryError::BuiltIn);
        }
        if !installed_id(id) {
            return Err(LibraryError::NotFound);
        }
        let folder = self.dir()?.join(id);
        if !folder.join(MANIFEST_FILE).exists() {
            return Err(LibraryError::NotFound);
        }
        std::fs::remove_dir_all(folder)?;
        self.changed();
        Ok(())
    }

    /// Reads a file picked in the replace dialog. A usable file waits for
    /// [`save_custom`](Self::save_custom).
    pub fn inspect_custom(&self, path: &Path) -> CustomReport {
        let file_name = file_name_of(path);
        let kind = path
            .extension()
            .and_then(|e| e.to_str())
            .and_then(AudioKind::from_extension);
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let bytes = decode::size_u32(size);
        let mut report = CustomReport {
            file_name: file_name.clone(),
            kind,
            bytes,
            ms: None,
            waveform: Vec::new(),
            problem: None,
        };
        *lock(&self.pending_custom) = None;
        let result = match kind {
            None => Err(SoundProblem::Unsupported),
            Some(_) if size > decode::MAX_SOUND_BYTES => Err(SoundProblem::TooLarge { bytes }),
            Some(kind) => std::fs::read(path)
                .map_err(|_| SoundProblem::Unreadable)
                .and_then(|data| decode::decode(&data, kind)),
        };
        match result {
            Ok(decoded) => {
                report.ms = Some(decoded.ms());
                report.waveform = decode::waveform(&decoded.samples, WAVEFORM_BARS);
                *lock(&self.pending_custom) = Some(PendingCustom {
                    file_name,
                    samples: decoded.samples,
                });
            }
            Err(problem) => {
                if let SoundProblem::TooLong { ms } = problem {
                    report.ms = Some(ms);
                }
                report.problem = Some(problem);
            }
        }
        report
    }

    /// The picked file with the volume trim, for the replace dialog's preview.
    pub fn pending_custom_sound(&self, trim_db: i8) -> Option<Vec<f32>> {
        lock(&self.pending_custom)
            .as_ref()
            .map(|p| decode::trimmed(&p.samples, trim_db))
    }

    /// Stores the picked file with the trim as the own sound of `event`. Returns the picked
    /// file's name for the settings.
    pub fn save_custom(&self, event: NotifyEvent, trim_db: i8) -> Result<String, LibraryError> {
        let dir = self.dir()?.join(CUSTOM_DIR);
        let pending = lock(&self.pending_custom)
            .take()
            .ok_or(LibraryError::NothingPending)?;
        std::fs::create_dir_all(&dir)?;
        let samples = decode::trimmed(&pending.samples, trim_db);
        write_wav(&dir.join(format!("{}.wav", event_key(event))), &samples)?;
        self.changed();
        Ok(pending.file_name)
    }

    /// Deletes the own sound of `event`; a missing file is fine.
    pub fn reset_custom(&self, event: NotifyEvent) -> Result<(), LibraryError> {
        let file = self
            .dir()?
            .join(CUSTOM_DIR)
            .join(format!("{}.wav", event_key(event)));
        match std::fs::remove_file(file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        self.changed();
        Ok(())
    }
}

/// Whether `id` can name an imported pack's folder: an id [`pack::pack_id`] makes, not the own
/// sounds' folder and not a bundled pack.
fn installed_id(id: &str) -> bool {
    !id.is_empty()
        && id != CUSTOM_DIR
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && BUILT_IN.iter().all(|(built, _)| *built != id)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use decode::tests::wav;
    use mumcord_store::SoundTheme;
    use pack::tests::{MANIFEST_JSON, zip_of};

    fn temp() -> (tempfile::TempDir, Arc<SoundLibrary>) {
        let dir = tempfile::tempdir().unwrap();
        let library = SoundLibrary::new(dir.path());
        (dir, library)
    }

    fn write_pack(dir: &Path, name: &str, entries: &[(&str, Vec<u8>)]) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, zip_of(entries)).unwrap();
        path
    }

    fn settings(pack: Option<&str>, theme: SoundTheme) -> SoundSettings {
        SoundSettings {
            theme,
            pack: pack.map(str::to_owned),
            ..SoundSettings::default()
        }
    }

    #[test]
    fn sound_names_are_the_files_of_every_sound() {
        assert_eq!(SOUND_NAMES.len(), Sound::ALL.len());
        for sound in Sound::ALL {
            assert!(SOUND_NAMES.contains(&sound.file()), "{sound:?}");
        }
    }

    #[test]
    fn bundled_packs_cover_their_sounds_within_the_cap() {
        let packs = built_in();
        assert_eq!(packs.len(), 4);
        for (id, pack, _) in packs {
            // Heeey brings only the join sound, in five takes; the others bring every sound.
            if *id == "heeey" {
                let names: Vec<&str> = pack.sounds.iter().map(|s| s.name.as_str()).collect();
                assert_eq!(names, ["user_joined"]);
                assert_eq!(pack.takes("user_joined").len(), 5);
            } else {
                assert_eq!(pack.sounds.len(), SOUND_NAMES.len(), "{id}");
            }
            assert!(pack.rejected.is_empty() && pack.skipped.is_empty(), "{id}");
            for sound in &pack.sounds {
                for take in sound.takes() {
                    assert!(!take.made_quieter(), "{id} {}", sound.name);
                    assert!(take.ms() <= 3000);
                }
            }
        }
        let library = SoundLibrary::built_in_only();
        let names: Vec<String> = library
            .packs()
            .into_iter()
            .map(|p| p.manifest.name)
            .collect();
        assert_eq!(names, ["Retro Arcade", "Calm", "Lo-fi", "Heeey"]);
        assert!(library.packs().iter().all(|p| p.built_in));
    }

    #[test]
    fn priority_is_own_file_then_pack_then_theme() {
        let (dir, library) = temp();
        let rich = settings(None, SoundTheme::Rich);
        let theme = library.samples(Sound::Message, &rich);
        assert_eq!(&*theme, Sound::Message.samples(SoundTheme::Rich).as_slice());

        let arcade = settings(Some("retro-arcade"), SoundTheme::Rich);
        let from_pack = library.samples(Sound::Message, &arcade);
        assert_ne!(from_pack, theme);
        assert_eq!(
            from_pack,
            library.pack_samples("retro-arcade", "message").unwrap()
        );

        let picked = dir.path().join("pling.wav");
        std::fs::write(&picked, wav(400, 48_000, 0.05)).unwrap();
        let report = library.inspect_custom(&picked);
        assert_eq!(report.problem, None);
        assert_eq!(
            library.save_custom(NotifyEvent::Message, -3).unwrap(),
            "pling.wav"
        );
        let mut own = arcade.clone();
        own.custom.push(mumcord_store::CustomSound {
            event: NotifyEvent::Message,
            file_name: "pling.wav".into(),
            trim_db: -3,
        });
        let custom = library.samples(Sound::Message, &own);
        assert_ne!(custom, from_pack);
        assert_eq!(custom.len(), 48_000 * 400 / 1000);
        // Other events keep the pack.
        assert_eq!(
            library.samples(Sound::Mention, &own),
            library.samples(Sound::Mention, &arcade)
        );

        library.reset_custom(NotifyEvent::Message).unwrap();
        library.reset_custom(NotifyEvent::Message).unwrap();
        assert_eq!(library.samples(Sound::Message, &own), from_pack);
    }

    #[test]
    fn a_missing_pack_or_sound_falls_back_to_the_chosen_theme() {
        let (dir, library) = temp();
        let classic = Sound::Quit.samples(SoundTheme::Classic);
        let gone = settings(Some("not-installed"), SoundTheme::Classic);
        assert_eq!(&*library.samples(Sound::Quit, &gone), classic.as_slice());

        let path = write_pack(
            dir.path(),
            "p.mcsounds",
            &[
                ("manifest.json", MANIFEST_JSON.into()),
                ("message.wav", wav(200, 48_000, 0.05)),
            ],
        );
        assert!(matches!(library.inspect_pack(&path), PackReport::Ok { .. }));
        let id = library.install_pending().unwrap();
        let partial = settings(Some(&id), SoundTheme::Classic);
        assert_eq!(&*library.samples(Sound::Quit, &partial), classic.as_slice());
        assert_eq!(library.samples(Sound::Message, &partial).len(), 9600);
    }

    #[test]
    fn a_missing_sound_comes_from_the_fallback_pack_before_the_theme() {
        let library = SoundLibrary::built_in_only();
        let calm = library.samples(Sound::Quit, &settings(Some("calm"), SoundTheme::Classic));
        let classic = Sound::Quit.samples(SoundTheme::Classic);
        assert_ne!(&*calm, classic.as_slice());

        // Heeey has only the join sound.
        let mut heeey = settings(Some("heeey"), SoundTheme::Classic);
        heeey.fallback_pack = Some("calm".into());
        assert_eq!(library.samples(Sound::Quit, &heeey), calm);
        heeey.fallback_pack = Some("not-installed".into());
        assert_eq!(&*library.samples(Sound::Quit, &heeey), classic.as_slice());

        // Without a chosen pack the theme plays alone.
        heeey.pack = None;
        heeey.fallback_pack = Some("calm".into());
        assert_eq!(&*library.samples(Sound::Quit, &heeey), classic.as_slice());
    }

    #[test]
    fn import_previews_installs_replaces_and_removes() {
        let (dir, library) = temp();
        let path = write_pack(
            dir.path(),
            "test.mcsounds",
            &[
                ("manifest.json", MANIFEST_JSON.into()),
                ("message.wav", wav(200, 48_000, 0.9)),
                ("mention.wav", wav(3200, 8000, 0.05)),
            ],
        );
        let PackReport::Ok { file_name, preview } = library.inspect_pack(&path) else {
            panic!("pack refused");
        };
        assert_eq!(file_name, "test.mcsounds");
        assert_eq!(preview.id, "test-pack");
        assert_eq!(preview.sounds.len(), 1);
        assert!(preview.sounds[0].made_quieter);
        assert_eq!(preview.rejected.len(), 1);
        assert_eq!(preview.missing.len(), SOUND_NAMES.len() - 1);
        assert_eq!(preview.replaces, None);
        assert!(library.pending_pack_sound("message").is_some());
        assert!(library.pending_pack_sound("quit").is_none());

        assert_eq!(library.install_pending().unwrap(), "test-pack");
        assert!(matches!(
            library.install_pending(),
            Err(LibraryError::NothingPending)
        ));
        let info = library
            .packs()
            .into_iter()
            .find(|p| p.id == "test-pack")
            .unwrap();
        assert!(!info.built_in);
        assert_eq!(info.sounds, ["message"]);
        assert!(info.bytes > 0);
        assert!(library.pack_preview("test-pack").is_some());
        assert!(library.pack_preview("calm").is_some());
        assert!(library.pack_preview("nope").is_none());

        let PackReport::Ok { preview, .. } = library.inspect_pack(&path) else {
            panic!("pack refused");
        };
        assert_eq!(preview.replaces.as_deref(), Some("1.0"));
        library.install_pending().unwrap();
        assert_eq!(library.packs().len(), 5);

        assert!(matches!(library.remove("calm"), Err(LibraryError::BuiltIn)));
        assert!(matches!(
            library.remove("nope"),
            Err(LibraryError::NotFound)
        ));
        assert!(matches!(
            library.remove("../etc"),
            Err(LibraryError::NotFound)
        ));
        library.remove("test-pack").unwrap();
        assert_eq!(library.packs().len(), 4);
    }

    /// Every take of a sound shows up when it plays often enough: with 3 takes the chance that
    /// one of them is missing after 200 plays is below 1e-34.
    fn lengths_heard(library: &SoundLibrary, sound: Sound, settings: &SoundSettings) -> Vec<usize> {
        let mut heard: Vec<usize> = (0..200)
            .map(|_| library.samples(sound, settings).len())
            .collect();
        heard.sort_unstable();
        heard.dedup();
        heard
    }

    #[test]
    fn a_sound_with_takes_plays_one_of_them_at_random() {
        let (dir, library) = temp();
        let path = write_pack(
            dir.path(),
            "takes.mcsounds",
            &[
                ("manifest.json", MANIFEST_JSON.into()),
                ("user_joined_1.wav", wav(100, 48_000, 0.05)),
                ("user_joined_2.wav", wav(200, 48_000, 0.05)),
                ("user_joined_3.wav", wav(300, 48_000, 0.05)),
                ("user_left.wav", wav(400, 48_000, 0.05)),
            ],
        );
        assert!(matches!(library.inspect_pack(&path), PackReport::Ok { .. }));
        let id = library.install_pending().unwrap();
        let folder = dir.path().join(DIR_NAME).join(&id);
        // Installed as the first take and the further ones, numbered from 1.
        for file in [
            "user_joined.wav",
            "user_joined_1.wav",
            "user_joined_2.wav",
            "user_left.wav",
        ] {
            assert!(folder.join(file).exists(), "{file}");
        }
        assert!(!folder.join("user_joined_3.wav").exists());
        let info = library.packs().into_iter().find(|p| p.id == id).unwrap();
        assert_eq!(info.sounds, ["user_joined", "user_left"]);
        let files: u64 = std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap())
            .filter(|e| e.file_name() != MANIFEST_FILE)
            .map(|e| e.metadata().unwrap().len())
            .sum();
        assert_eq!(u64::from(info.bytes), files);

        let settings = settings(Some(&id), SoundTheme::Classic);
        assert_eq!(
            lengths_heard(&library, Sound::UserJoined, &settings),
            [4800, 9600, 14_400]
        );
        assert_eq!(
            lengths_heard(&library, Sound::UserLeft, &settings),
            [19_200]
        );
    }

    #[test]
    fn the_heeey_pack_calls_out_on_joins_and_leaves_the_rest_to_the_theme() {
        let library = SoundLibrary::built_in_only();
        let heeey = settings(Some("heeey"), SoundTheme::Rich);
        let takes: Vec<usize> = built_in_pack("heeey")
            .unwrap()
            .takes("user_joined")
            .iter()
            .map(|d| d.samples.len())
            .collect();
        let mut expected = takes.clone();
        expected.sort_unstable();
        expected.dedup();
        assert_eq!(expected.len(), 5, "the takes differ in length");
        // With 5 takes the chance that one is missing after 200 plays is below 1e-18.
        assert_eq!(lengths_heard(&library, Sound::UserJoined, &heeey), expected);
        assert_eq!(
            library.samples(Sound::UserLeft, &heeey).len(),
            Sound::UserLeft.samples(SoundTheme::Rich).len()
        );
    }

    #[test]
    fn an_imported_pack_never_takes_a_bundled_id() {
        let (dir, library) = temp();
        let path = write_pack(
            dir.path(),
            "calm.zip",
            &[
                (
                    "manifest.json",
                    br#"{"format":1,"name":"Calm","author":"Someone","version":"9"}"#.to_vec(),
                ),
                ("message.wav", wav(200, 48_000, 0.05)),
            ],
        );
        let PackReport::Ok { preview, .. } = library.inspect_pack(&path) else {
            panic!("pack refused");
        };
        assert_eq!(preview.id, "calm-imported");
        assert_eq!(library.install_pending().unwrap(), "calm-imported");
    }

    #[test]
    fn an_invalid_pack_installs_nothing() {
        let (dir, library) = temp();
        let path = write_pack(
            dir.path(),
            "my-sounds.zip",
            &[("message.wav", wav(200, 48_000, 0.05))],
        );
        assert_eq!(
            library.inspect_pack(&path),
            PackReport::Invalid {
                file_name: "my-sounds.zip".into(),
                problems: vec![PackProblem::ManifestMissing],
            }
        );
        assert!(matches!(
            library.install_pending(),
            Err(LibraryError::NothingPending)
        ));
        let missing = library.inspect_pack(&dir.path().join("gone.mcsounds"));
        assert!(matches!(missing, PackReport::Invalid { .. }));
        assert_eq!(library.packs().len(), 4);
    }

    #[test]
    fn replace_dialog_reports_the_file_and_refuses_long_ones() {
        let (dir, library) = temp();
        let long = dir.path().join("door-bell.wav");
        std::fs::write(&long, wav(4200, 8000, 0.05)).unwrap();
        let report = library.inspect_custom(&long);
        assert_eq!(report.kind, Some(AudioKind::Wav));
        assert_eq!(report.ms, Some(4200));
        assert_eq!(report.problem, Some(SoundProblem::TooLong { ms: 4200 }));
        assert!(library.pending_custom_sound(0).is_none());
        assert!(matches!(
            library.save_custom(NotifyEvent::Message, 0),
            Err(LibraryError::NothingPending)
        ));

        let odd = dir.path().join("x.aiff");
        std::fs::write(&odd, b"x").unwrap();
        assert_eq!(
            library.inspect_custom(&odd).problem,
            Some(SoundProblem::Unsupported)
        );

        let big = dir.path().join("big.wav");
        std::fs::write(&big, vec![0; decode::MAX_SOUND_BYTES as usize + 1]).unwrap();
        assert!(matches!(
            library.inspect_custom(&big).problem,
            Some(SoundProblem::TooLarge { .. })
        ));

        let good = dir.path().join("ok.wav");
        std::fs::write(&good, wav(500, 48_000, 0.05)).unwrap();
        let report = library.inspect_custom(&good);
        assert_eq!(report.problem, None);
        assert_eq!(report.waveform.len(), WAVEFORM_BARS);
        let full = library.pending_custom_sound(0).unwrap();
        let quieter = library.pending_custom_sound(-12).unwrap();
        assert!(decode::peak(&quieter) < decode::peak(&full) / 3.0);
    }

    #[test]
    fn without_a_data_folder_only_built_ins_work() {
        let library = SoundLibrary::built_in_only();
        assert!(matches!(
            library.install_pending(),
            Err(LibraryError::NoDataFolder)
        ));
        assert!(matches!(
            library.reset_custom(NotifyEvent::Message),
            Err(LibraryError::NoDataFolder)
        ));
        assert!(matches!(
            library.remove("x"),
            Err(LibraryError::NoDataFolder)
        ));
        let mut own = settings(Some("calm"), SoundTheme::Rich);
        own.custom.push(mumcord_store::CustomSound {
            event: NotifyEvent::Message,
            file_name: "x.wav".into(),
            trim_db: 0,
        });
        assert_eq!(
            library.samples(Sound::Message, &own),
            library.pack_samples("calm", "message").unwrap()
        );
    }
}
