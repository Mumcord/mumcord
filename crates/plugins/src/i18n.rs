//! Translated plugin name and description (FR-6.10): `i18n/<lang>.json` holds flat string keys;
//! `manifest.name` and `manifest.description` override the manifest's English text. The app
//! language wins, then its base language, then English, then the manifest itself. The languages a
//! plugin offers are simply the files present. `chat_patterns.<n>.description` translates the
//! description of the manifest's chat pattern `n` the same way, `app_menu.<id>.label` the label of
//! its Apps-menu item `<id>`.

use std::collections::BTreeMap;
use std::path::Path;

use crate::manifest::{AppMenuItem, MAX_LABEL_CHARS, Manifest, is_language_tag, is_reserved_label};
use crate::package::Package;
use crate::patterns::MAX_PATTERN_DESCRIPTION_CHARS;

/// Larger translation files are ignored.
pub const MAX_I18N_BYTES: u64 = 64 * 1024;

const NAME_KEY: &str = "manifest.name";
const DESCRIPTION_KEY: &str = "manifest.description";
const MAX_NAME_CHARS: usize = 32;
const MAX_DESCRIPTION_CHARS: usize = 140;
const MAX_PURPOSE_CHARS: usize = 140;

/// The plugin texts a website purpose key (`net.origins[].purpose`) is resolved in: the app
/// language, its base language, English, then the key itself.
pub struct PurposeTexts {
    tables: Vec<BTreeMap<String, String>>,
}

impl PurposeTexts {
    /// The translation files of an installed plugin folder.
    pub fn from_dir(plugin_dir: &Path, language: &str) -> Self {
        Self {
            tables: tables(language, |tag| {
                read_table(&plugin_dir.join("i18n").join(format!("{tag}.json")))
            }),
        }
    }

    /// The translation files of a package that is not installed (yet).
    pub fn from_package(package: &Package, language: &str) -> Self {
        Self {
            tables: package_tables(package, language),
        }
    }

    /// The text of `key`; the key itself when no language file has a usable text for it.
    pub fn resolve(&self, key: &str) -> String {
        self.tables
            .iter()
            .find_map(|t| clean(t.get(key)?, MAX_PURPOSE_CHARS))
            .unwrap_or_else(|| key.to_owned())
    }
}

/// Name and description in the user's language, as plain text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayText {
    pub name: String,
    pub description: String,
    /// What the manifest's chat patterns recognise, in manifest order.
    pub chat_patterns: Vec<String>,
}

/// Looks up the display text for `language` (e.g. `de-AT`) in a plugin directory.
pub fn display_text(manifest: &Manifest, plugin_dir: &Path, language: &str) -> DisplayText {
    let tables = tables(language, |tag| {
        read_table(&plugin_dir.join("i18n").join(format!("{tag}.json")))
    });
    let lookup = |key: &str, max: usize| {
        tables
            .iter()
            .find_map(|t| t.get(key))
            .and_then(|text| clean(text, max))
    };
    DisplayText {
        name: lookup(NAME_KEY, MAX_NAME_CHARS).unwrap_or_else(|| manifest.name.clone()),
        description: lookup(DESCRIPTION_KEY, MAX_DESCRIPTION_CHARS)
            .unwrap_or_else(|| manifest.description.clone()),
        chat_patterns: pattern_descriptions(manifest, &tables),
    }
}

/// The descriptions of the manifest's chat patterns in `language`, read from a package before it
/// is installed (the install prompt shows them with `chat.patterns`).
pub fn chat_pattern_descriptions(package: &Package, language: &str) -> Vec<String> {
    pattern_descriptions(&package.manifest, &package_tables(package, language))
}

/// The manifest's Apps-menu items with their labels in `language` (FR-9.53). The manifest's rules
/// hold for translations too: one that is too long or that Mumcord uses itself is skipped, so a
/// plugin cannot pass off its item as a built-in one in another language (FR-9.54).
pub fn app_menu_items(manifest: &Manifest, plugin_dir: &Path, language: &str) -> Vec<AppMenuItem> {
    if manifest.app_menu.is_empty() {
        return Vec::new();
    }
    let tables = tables(language, |tag| {
        read_table(&plugin_dir.join("i18n").join(format!("{tag}.json")))
    });
    manifest
        .app_menu
        .iter()
        .map(|item| {
            let key = format!("app_menu.{}.label", item.id);
            let label = tables.iter().find_map(|t| {
                let label = t.get(&key)?.trim();
                let usable = label.chars().count() <= MAX_LABEL_CHARS && !is_reserved_label(label);
                usable.then(|| clean(label, MAX_LABEL_CHARS)).flatten()
            });
            AppMenuItem {
                label: label.unwrap_or_else(|| item.label.clone()),
                ..item.clone()
            }
        })
        .collect()
}

fn package_tables(package: &Package, language: &str) -> Vec<BTreeMap<String, String>> {
    tables(language, |tag| {
        let bytes = package.file(&format!("i18n/{tag}.json"))?;
        if bytes.len() as u64 > MAX_I18N_BYTES {
            tracing::warn!(tag, "plugin translation file too large, ignored");
            return None;
        }
        parse_table(bytes, tag)
    })
}

/// Each chat pattern's translated description, falling back to the manifest's own.
fn pattern_descriptions(manifest: &Manifest, tables: &[BTreeMap<String, String>]) -> Vec<String> {
    manifest
        .chat_patterns
        .iter()
        .enumerate()
        .map(|(n, pattern)| {
            let key = format!("chat_patterns.{n}.description");
            tables
                .iter()
                .find_map(|t| clean(t.get(&key)?, MAX_PATTERN_DESCRIPTION_CHARS))
                .unwrap_or_else(|| pattern.description.clone())
        })
        .collect()
}

/// The translation tables for `language`, best first.
fn tables(
    language: &str,
    read: impl Fn(&str) -> Option<BTreeMap<String, String>>,
) -> Vec<BTreeMap<String, String>> {
    fallback_chain(language)
        .iter()
        .filter_map(|tag| read(tag))
        .collect()
}

/// `de-AT` → `de-AT`, `de`, then English. Only valid tags, so the file name stays inside `i18n/`.
fn fallback_chain(language: &str) -> Vec<String> {
    let base = language.split('-').next().unwrap_or_default();
    let mut chain: Vec<String> = Vec::new();
    for tag in [language, base, "en"] {
        if is_language_tag(tag) && !chain.iter().any(|c| c == tag) {
            chain.push(tag.to_owned());
        }
    }
    chain
}

fn read_table(path: &Path) -> Option<BTreeMap<String, String>> {
    let size = std::fs::metadata(path).ok()?.len();
    if size > MAX_I18N_BYTES {
        tracing::warn!(file = %path.display(), "plugin translation file too large, ignored");
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    parse_table(&bytes, &path.display().to_string())
}

fn parse_table(bytes: &[u8], file: &str) -> Option<BTreeMap<String, String>> {
    match serde_json::from_slice::<BTreeMap<String, serde_json::Value>>(bytes) {
        Ok(map) => Some(
            map.into_iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_owned())))
                .collect(),
        ),
        Err(e) => {
            tracing::warn!(file, error = %e, "plugin translation file is not valid JSON, ignored");
            None
        }
    }
}

/// Translations are untrusted text: no control characters, capped like the manifest fields.
fn clean(text: &str, max: usize) -> Option<String> {
    let text = text.trim();
    (!text.is_empty() && !text.chars().any(char::is_control))
        .then(|| text.chars().take(max).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> Manifest {
        let json = r#"{"manifest":1,"id":"pets","name":"Pets","version":"1.0.0","api":"^1.0",
            "authors":["A"],"description":"English text","categories":["fun"],"license":"MIT"}"#;
        Manifest::parse(json.as_bytes()).expect("valid")
    }

    #[test]
    fn apps_menu_labels_follow_the_language_and_keep_the_manifest_rules() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(dir.path().join("i18n")).expect("mkdir");
        let write = |tag: &str, label: &str| {
            let json = serde_json::json!({ "app_menu.start.label": label }).to_string();
            std::fs::write(dir.path().join(format!("i18n/{tag}.json")), json).expect("write");
        };
        let mut m = manifest();
        m.app_menu = vec![AppMenuItem {
            id: "start".into(),
            label: "Start pets".into(),
            icon: None,
        }];
        let label = |language: &str| app_menu_items(&m, dir.path(), language)[0].label.clone();

        assert_eq!(label("de"), "Start pets", "no translation");
        write("de", "Haustiere starten");
        assert_eq!(label("de-AT"), "Haustiere starten");
        assert_eq!(label("fr"), "Start pets");

        // Reserved, "Mumcord …" and too long labels are refused in the manifest, so here too.
        for refused in [
            "Settings",
            "Mumcord Pets",
            &"x".repeat(MAX_LABEL_CHARS + 1),
            "a\nb",
            " ",
        ] {
            write("de", refused);
            assert_eq!(label("de"), "Start pets", "{refused:?}");
        }
    }

    #[test]
    fn follows_the_app_language_with_english_fallback() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(dir.path().join("i18n")).expect("mkdir");
        std::fs::write(
            dir.path().join("i18n/en.json"),
            r#"{"manifest.name":"Pets EN"}"#,
        )
        .expect("write");
        std::fs::write(
            dir.path().join("i18n/de.json"),
            r#"{"manifest.name":"Haustiere","manifest.description":"Deutsch"}"#,
        )
        .expect("write");
        let m = manifest();

        let de = display_text(&m, dir.path(), "de-AT");
        assert_eq!(
            de,
            DisplayText {
                name: "Haustiere".into(),
                description: "Deutsch".into(),
                chat_patterns: Vec::new(),
            }
        );

        let fr = display_text(&m, dir.path(), "fr");
        assert_eq!(
            fr,
            DisplayText {
                name: "Pets EN".into(),
                description: "English text".into(),
                chat_patterns: Vec::new(),
            }
        );
    }

    fn package_with(translations: &[(&str, Vec<u8>)]) -> Package {
        use std::io::Write as _;
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        let manifest = br#"{"manifest":1,"id":"pets","name":"Pets","version":"1.0.0","api":"^1.0",
            "authors":["A"],"description":"English text","categories":["fun"],"license":"MIT"}"#;
        let mut files: Vec<(String, Vec<u8>)> = vec![
            ("manifest.json".into(), manifest.to_vec()),
            ("plugin.wasm".into(), b"\0asm".to_vec()),
            ("i18n/en.json".into(), b"{}".to_vec()),
        ];
        files.extend(
            translations
                .iter()
                .map(|(tag, bytes)| (format!("i18n/{tag}.json"), bytes.clone())),
        );
        for (name, data) in files {
            writer.start_file(name, options).expect("start file");
            writer.write_all(&data).expect("write");
        }
        let bytes = writer.finish().expect("finish").into_inner();
        Package::read(&bytes, crate::Source::Repo { repository_id: 1 }).expect("package")
    }

    #[test]
    fn purposes_of_a_package_not_installed_yet_follow_the_language() {
        let package = package_with(&[("de", br#"{"purpose.a":"Deutsch","purpose.n":5}"#.to_vec())]);
        let texts = PurposeTexts::from_package(&package, "de-AT");
        assert_eq!(texts.resolve("purpose.a"), "Deutsch");
        assert_eq!(texts.resolve("purpose.n"), "purpose.n", "non-text values");
        assert_eq!(
            PurposeTexts::from_package(&package, "fr").resolve("purpose.a"),
            "purpose.a"
        );
    }

    #[test]
    fn oversized_and_broken_translation_files_are_ignored() {
        let too_big = format!(
            r#"{{"purpose.a":"{}"}}"#,
            "x".repeat(MAX_I18N_BYTES as usize)
        );
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(dir.path().join("i18n")).expect("mkdir");
        std::fs::write(dir.path().join("i18n/de.json"), too_big).expect("write");
        std::fs::write(dir.path().join("i18n/fr.json"), "[1, 2").expect("write");
        for language in ["de", "fr"] {
            assert_eq!(
                PurposeTexts::from_dir(dir.path(), language).resolve("purpose.a"),
                "purpose.a"
            );
        }
    }

    #[test]
    fn ignores_missing_and_unsafe_translations() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(dir.path().join("i18n")).expect("mkdir");
        std::fs::write(dir.path().join("i18n/en.json"), "{}").expect("write");
        std::fs::write(
            dir.path().join("i18n/de.json"),
            "{\"manifest.name\":\"Bad\\u0007\"}",
        )
        .expect("write");
        let m = manifest();
        assert_eq!(display_text(&m, dir.path(), "es").name, "Pets");
        assert_eq!(display_text(&m, dir.path(), "../en").name, "Pets");
        assert_eq!(display_text(&m, dir.path(), "de").name, "Pets");
    }

    #[test]
    fn purposes_follow_the_language_then_english_then_the_key() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(dir.path().join("i18n")).expect("mkdir");
        std::fs::write(
            dir.path().join("i18n/en.json"),
            r#"{"origins.api":"Loads prices","origins.live":"Live scores"}"#,
        )
        .expect("write");
        std::fs::write(
            dir.path().join("i18n/de.json"),
            r#"{"origins.api":"Lädt Preise"}"#,
        )
        .expect("write");

        let de = PurposeTexts::from_dir(dir.path(), "de-AT");
        assert_eq!(de.resolve("origins.api"), "Lädt Preise");
        assert_eq!(de.resolve("origins.live"), "Live scores");
        assert_eq!(de.resolve("origins.missing"), "origins.missing");

        let fr = PurposeTexts::from_dir(dir.path(), "fr");
        assert_eq!(fr.resolve("origins.api"), "Loads prices");
    }

    #[test]
    fn unsafe_purpose_text_falls_back() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(dir.path().join("i18n")).expect("mkdir");
        std::fs::write(
            dir.path().join("i18n/en.json"),
            r#"{"origins.api":"Prices"}"#,
        )
        .expect("write");
        std::fs::write(
            dir.path().join("i18n/de.json"),
            "{\"origins.api\":\"Bad\\u0007\"}",
        )
        .expect("write");
        assert_eq!(
            PurposeTexts::from_dir(dir.path(), "de").resolve("origins.api"),
            "Prices"
        );
        assert_eq!(
            PurposeTexts::from_dir(dir.path(), "../en").resolve("origins.api"),
            "Prices"
        );
    }
}
