//! Import from the official Mumble client (FR-3.93, FR-3.94, issue #66). Passwords and the
//! certificate stay in the engine; the UI only sees what was found and what was done.

use mumcord_engine::mumble_import::{KeyIssue, MumbleEnv, MumbleVersion};
use mumcord_engine::{Engine, MumbleImportChoice, MumbleImportPreview, MumbleImportResult, store};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;

use super::identity::Identity;
use super::servers::SavedServer;
use super::settings::TalkMode;
use super::types::ApiResult;

/// Which settings format of the official client was found.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum MumbleSettingsFormat {
    /// `mumble_settings.json`, Mumble 1.5 and later.
    Json,
    /// Mumble 1.4 and earlier (INI file, property list or registry).
    Legacy,
    /// Only the favourites database was found.
    DatabaseOnly,
}

/// Why Mumble's push-to-talk shortcut cannot be used in Mumcord.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum MumblePttIssue {
    ModifierOnly,
    TooManyKeys,
    Unknown,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MumbleFavourite {
    pub label: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub has_password: bool,
    /// Already in Mumcord; skipped by the import.
    pub duplicate: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MumbleCertificate {
    /// Common name; empty while locked by a password.
    pub name: String,
    /// End of validity, RFC 3339.
    pub valid_until: Option<String>,
    pub needs_password: bool,
    pub already_imported: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MumbleDevice {
    pub id: String,
    pub name: String,
}

/// What an installed official client offers for import.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MumbleImportFound {
    pub format: MumbleSettingsFormat,
    pub favourites: Vec<MumbleFavourite>,
    pub favourites_failed: bool,
    pub certificate: Option<MumbleCertificate>,
    pub input_device: Option<MumbleDevice>,
    pub output_device: Option<MumbleDevice>,
    pub devices_missing: bool,
    /// In the `pttKey` settings format.
    pub ptt_key: Option<String>,
    pub ptt_issue: Option<MumblePttIssue>,
    pub talk_mode: Option<TalkMode>,
    pub output_volume_percent: Option<u16>,
}

impl From<MumbleImportPreview> for MumbleImportFound {
    fn from(p: MumbleImportPreview) -> Self {
        Self {
            format: match p.version {
                MumbleVersion::Json => MumbleSettingsFormat::Json,
                MumbleVersion::Legacy => MumbleSettingsFormat::Legacy,
                MumbleVersion::DatabaseOnly => MumbleSettingsFormat::DatabaseOnly,
            },
            favourites: p
                .favourites
                .into_iter()
                .map(|f| MumbleFavourite {
                    label: f.label,
                    host: f.host,
                    port: f.port,
                    username: f.username,
                    has_password: f.has_password,
                    duplicate: f.duplicate,
                })
                .collect(),
            favourites_failed: p.favourites_failed,
            certificate: p.identity.map(|i| MumbleCertificate {
                name: i.name,
                valid_until: i.valid_until.map(super::chat::rfc3339),
                needs_password: i.needs_password,
                already_imported: i.already_imported,
            }),
            input_device: p.input_device.map(|d| MumbleDevice {
                id: d.id,
                name: d.name,
            }),
            output_device: p.output_device.map(|d| MumbleDevice {
                id: d.id,
                name: d.name,
            }),
            devices_missing: p.devices_missing,
            ptt_key: p.ptt_key,
            ptt_issue: p.ptt_issue.map(|i| match i {
                KeyIssue::ModifierOnly => MumblePttIssue::ModifierOnly,
                KeyIssue::TooManyKeys => MumblePttIssue::TooManyKeys,
                KeyIssue::Unknown => MumblePttIssue::Unknown,
            }),
            talk_mode: p.talk_mode.map(|m| match m {
                store::TalkMode::VoiceActivation => TalkMode::VoiceActivation,
                store::TalkMode::PushToTalk => TalkMode::PushToTalk,
                store::TalkMode::Continuous => TalkMode::Continuous,
            }),
            output_volume_percent: p.output_volume_percent,
        }
    }
}

/// A favourite chosen in the preview, by host and port.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MumbleServerKey {
    pub host: String,
    pub port: u16,
}

/// No `Debug`: it carries the certificate password.
#[derive(Serialize, Deserialize, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct MumbleImportRequest {
    pub favourites: Vec<MumbleServerKey>,
    pub passwords: bool,
    pub certificate: bool,
    /// Only for a certificate that needs one.
    pub certificate_password: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MumbleImportDone {
    pub added: Vec<SavedServer>,
    /// Labels of chosen servers that were already in Mumcord.
    pub skipped: Vec<String>,
    pub passwords_saved: u32,
    pub identity: Option<Identity>,
    pub identity_skipped: bool,
    /// End of validity of the imported certificate, RFC 3339.
    pub identity_valid_until: Option<String>,
}

impl From<MumbleImportResult> for MumbleImportDone {
    fn from(r: MumbleImportResult) -> Self {
        Self {
            added: r.added.into_iter().map(SavedServer::from).collect(),
            skipped: r.skipped,
            passwords_saved: r.passwords_saved,
            identity: r.identity.map(Identity::from),
            identity_skipped: r.identity_skipped,
            identity_valid_until: r.identity_valid_until.map(super::chat::rfc3339),
        }
    }
}

/// Looks for an installed official Mumble client; `null` when there is none.
#[tauri::command]
pub async fn mumble_import_scan(engine: State<'_, Engine>) -> ApiResult<Option<MumbleImportFound>> {
    scan(&engine, MumbleEnv::from_process()).await
}

/// What Mumble left in the folders of `env`.
async fn scan(engine: &Engine, env: MumbleEnv) -> ApiResult<Option<MumbleImportFound>> {
    Ok(engine
        .mumble_import_preview(env)
        .await?
        .map(MumbleImportFound::from))
}

/// Imports the chosen favourites, passwords and certificate into Mumcord. Settings are saved
/// by the UI with `settings_update`.
#[tauri::command]
pub async fn mumble_import_apply(
    engine: State<'_, Engine>,
    request: MumbleImportRequest,
) -> ApiResult<MumbleImportDone> {
    apply(&engine, MumbleEnv::from_process(), request).await
}

/// Imports what the user chose from the folders of `env`.
async fn apply(
    engine: &Engine,
    env: MumbleEnv,
    request: MumbleImportRequest,
) -> ApiResult<MumbleImportDone> {
    let choice = MumbleImportChoice {
        favourites: request
            .favourites
            .into_iter()
            .map(|k| (k.host, k.port))
            .collect(),
        passwords: request.passwords,
        identity: request.certificate,
        certificate_password: request.certificate_password,
    };
    Ok(engine.mumble_import_apply(env, choice).await?.into())
}

/// Removes the servers and the identity the last import added.
#[tauri::command]
pub async fn mumble_import_undo(engine: State<'_, Engine>) -> ApiResult<()> {
    Ok(engine.mumble_import_undo().await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mumcord_engine::mumble_import::Platform;
    use mumcord_engine::session::{ImportDevice, ImportFavouriteView, ImportIdentityView};

    /// A Linux profile below `root`, so no test reads the real Mumble settings.
    fn env(root: &std::path::Path) -> MumbleEnv {
        MumbleEnv {
            platform: Some(Platform::Linux),
            home: Some(root.join("home")),
            config_home: Some(root.join("config")),
            data_home: Some(root.join("data")),
            appdata: None,
            local_appdata: None,
            registry: false,
        }
    }

    #[test]
    fn mumble_settings_are_found_imported_and_undone() {
        let t = crate::test_support::TestApp::new();
        let root = tempfile::tempdir().expect("temp dir");
        assert_eq!(
            t.block_on(scan(&t.engine(), env(root.path())))
                .expect("scan"),
            None,
            "nothing found without Mumble"
        );
        let config = root.path().join("config/Mumble/Mumble");
        std::fs::create_dir_all(&config).expect("folder");
        std::fs::write(
            config.join("mumble_settings.json"),
            r#"{"audio": {"transmit_mode": "Continuous"}}"#,
        )
        .expect("settings");
        let found = t
            .block_on(scan(&t.engine(), env(root.path())))
            .expect("scan")
            .expect("found");
        assert_eq!(found.format, MumbleSettingsFormat::Json);
        assert_eq!(found.talk_mode, Some(TalkMode::Continuous));
        assert!(found.favourites.is_empty());
        assert_eq!(found.certificate, None);

        let done = t
            .block_on(apply(
                &t.engine(),
                env(root.path()),
                MumbleImportRequest {
                    favourites: Vec::new(),
                    passwords: false,
                    certificate: false,
                    certificate_password: None,
                },
            ))
            .expect("apply");
        assert!(done.added.is_empty());
        assert_eq!(done.passwords_saved, 0);
        assert_eq!(done.identity, None);
        t.block_on(mumble_import_undo(t.engine())).expect("undo");
    }

    #[test]
    fn everything_found_reaches_the_dialog() {
        let found = MumbleImportFound::from(MumbleImportPreview {
            version: MumbleVersion::Legacy,
            favourites: vec![ImportFavouriteView {
                label: "Home".into(),
                host: "voice.example.org".into(),
                port: 64738,
                username: "anna".into(),
                has_password: true,
                duplicate: false,
            }],
            favourites_failed: false,
            identity: Some(ImportIdentityView {
                name: "anna".into(),
                valid_until: Some(0),
                needs_password: true,
                already_imported: false,
            }),
            input_device: Some(ImportDevice {
                id: "in".into(),
                name: "Microphone".into(),
            }),
            output_device: Some(ImportDevice {
                id: "out".into(),
                name: "Speakers".into(),
            }),
            devices_missing: true,
            ptt_key: Some("F13".into()),
            ptt_issue: Some(KeyIssue::TooManyKeys),
            talk_mode: Some(store::TalkMode::PushToTalk),
            output_volume_percent: Some(80),
        });
        assert_eq!(found.format, MumbleSettingsFormat::Legacy);
        assert_eq!(
            found.favourites,
            [MumbleFavourite {
                label: "Home".into(),
                host: "voice.example.org".into(),
                port: 64738,
                username: "anna".into(),
                has_password: true,
                duplicate: false,
            }]
        );
        let certificate = found.certificate.expect("certificate");
        assert_eq!(
            certificate.valid_until,
            Some(super::super::chat::rfc3339(0))
        );
        assert!(certificate.needs_password);
        assert_eq!(found.input_device.expect("input").name, "Microphone");
        assert_eq!(found.output_device.expect("output").id, "out");
        assert_eq!(found.ptt_issue, Some(MumblePttIssue::TooManyKeys));
        assert_eq!(found.talk_mode, Some(TalkMode::PushToTalk));
        assert_eq!(found.output_volume_percent, Some(80));
    }

    #[test]
    fn every_format_key_issue_and_talk_mode_has_its_name() {
        let preview = |version, ptt_issue, talk_mode| MumbleImportPreview {
            version,
            favourites: Vec::new(),
            favourites_failed: true,
            identity: None,
            input_device: None,
            output_device: None,
            devices_missing: false,
            ptt_key: None,
            ptt_issue,
            talk_mode,
            output_volume_percent: None,
        };
        let a = MumbleImportFound::from(preview(
            MumbleVersion::DatabaseOnly,
            Some(KeyIssue::ModifierOnly),
            Some(store::TalkMode::VoiceActivation),
        ));
        assert_eq!(a.format, MumbleSettingsFormat::DatabaseOnly);
        assert_eq!(a.ptt_issue, Some(MumblePttIssue::ModifierOnly));
        assert_eq!(a.talk_mode, Some(TalkMode::VoiceActivation));
        assert!(a.favourites_failed);
        let b =
            MumbleImportFound::from(preview(MumbleVersion::Json, Some(KeyIssue::Unknown), None));
        assert_eq!(b.ptt_issue, Some(MumblePttIssue::Unknown));
        assert_eq!(b.talk_mode, None);
    }

    #[test]
    fn the_result_names_what_was_added_and_skipped() {
        let done = MumbleImportDone::from(MumbleImportResult {
            added: Vec::new(),
            skipped: vec!["Old server".into()],
            passwords_saved: 2,
            identity: None,
            identity_skipped: true,
            identity_valid_until: Some(0),
        });
        assert_eq!(done.skipped, ["Old server"]);
        assert_eq!(done.passwords_saved, 2);
        assert!(done.identity_skipped);
        assert_eq!(
            done.identity_valid_until,
            Some(super::super::chat::rfc3339(0))
        );
    }
}
