//! Installed Mumble plugins (spec 19 section 7): the approved fingerprint of each plugin's
//! library, its switches and why Mumcord last stopped it. The library itself lives in the
//! data directory; nothing a plugin stores by itself is kept here.
//!
//! Ids are plain text for this crate. Whoever installs a plugin derives and checks the id
//! (FR-19.12) before it gets here.

use rusqlite::{OptionalExtension, Row, params};

use crate::db::{Store, UnixMillis};
use crate::error::Result;

const MUMBLE_PLUGIN_COLUMNS: &str = "id, file_name, size, sha256, approved_at, bundle_name, \
     bundle_version, reported_name, reported_version, author, description, api_version, \
     enabled, allow_act, allow_messages, allow_keyboard, allow_positional, allow_audio, \
     audio_confirmed, last_problem, sandbox";

/// Why Mumcord stopped a Mumble plugin or refuses to start it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MumblePluginProblem {
    /// Its helper process ended unexpectedly (FR-19.54).
    Crash,
    /// A call or the helper did not answer in time (FR-19.55).
    NotResponding,
    /// The library file no longer has the approved fingerprint.
    Changed,
    /// The library could not be loaded or initialised.
    CannotLoad,
    /// The plugin needs an interface version Mumcord does not offer.
    Incompatible,
    /// Its audio callbacks took too long.
    AudioTooSlow,
}

impl MumblePluginProblem {
    fn as_str(self) -> &'static str {
        match self {
            Self::Crash => "crash",
            Self::NotResponding => "not_responding",
            Self::Changed => "changed",
            Self::CannotLoad => "cannot_load",
            Self::Incompatible => "incompatible",
            Self::AudioTooSlow => "audio_too_slow",
        }
    }

    /// `None` for a text this app does not know; the column's CHECK only lets the texts of
    /// [`Self::as_str`] in.
    fn from_db(value: &str) -> Option<Self> {
        match value {
            "crash" => Some(Self::Crash),
            "not_responding" => Some(Self::NotResponding),
            "changed" => Some(Self::Changed),
            "cannot_load" => Some(Self::CannotLoad),
            "incompatible" => Some(Self::Incompatible),
            "audio_too_slow" => Some(Self::AudioTooSlow),
            _ => None,
        }
    }
}

/// One installed Mumble plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MumblePluginRecord {
    pub id: String,
    /// File name of the installed library inside the plugin's folder.
    pub file_name: String,
    /// Size of the installed library in bytes (SQLite integers are signed).
    pub size: i64,
    /// Fingerprint of the library the user approved (FR-19.14).
    pub sha256: String,
    /// When the user approved this fingerprint.
    pub approved_at: UnixMillis,
    /// Name and version from the bundle's manifest; untrusted.
    pub bundle_name: Option<String>,
    pub bundle_version: Option<String>,
    /// What the plugin said about itself when it last started; untrusted.
    pub reported_name: Option<String>,
    pub reported_version: Option<String>,
    pub author: Option<String>,
    pub description: Option<String>,
    /// Interface version the plugin reports.
    pub api_version: Option<String>,
    pub enabled: bool,
    pub allow_act: bool,
    pub allow_messages: bool,
    pub allow_keyboard: bool,
    pub allow_positional: bool,
    pub allow_audio: bool,
    /// Whether the one-time audio confirmation (FR-19.51e) was shown.
    pub audio_confirmed: bool,
    pub last_problem: Option<MumblePluginProblem>,
    /// The plugin runs in the OS sandbox (#981). Off after install; a new file of the plugin
    /// keeps the choice.
    pub sandbox: bool,
}

impl MumblePluginRecord {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let last_problem: Option<String> = row.get(19)?;
        Ok(Self {
            id: row.get(0)?,
            file_name: row.get(1)?,
            size: row.get(2)?,
            sha256: row.get(3)?,
            approved_at: row.get(4)?,
            bundle_name: row.get(5)?,
            bundle_version: row.get(6)?,
            reported_name: row.get(7)?,
            reported_version: row.get(8)?,
            author: row.get(9)?,
            description: row.get(10)?,
            api_version: row.get(11)?,
            enabled: row.get(12)?,
            allow_act: row.get(13)?,
            allow_messages: row.get(14)?,
            allow_keyboard: row.get(15)?,
            allow_positional: row.get(16)?,
            allow_audio: row.get(17)?,
            audio_confirmed: row.get(18)?,
            last_problem: last_problem
                .as_deref()
                .and_then(MumblePluginProblem::from_db),
            sandbox: row.get(20)?,
        })
    }
}

/// The user's approval of one library file: what the install flow stores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MumblePluginApproval {
    pub id: String,
    pub file_name: String,
    pub size: i64,
    pub sha256: String,
    pub approved_at: UnixMillis,
    pub bundle_name: Option<String>,
    pub bundle_version: Option<String>,
}

impl Store {
    /// All installed Mumble plugins, ordered by id.
    pub fn mumble_plugins(&self) -> Result<Vec<MumblePluginRecord>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {MUMBLE_PLUGIN_COLUMNS} FROM mumble_plugin ORDER BY id"
        ))?;
        let rows = stmt.query_map([], MumblePluginRecord::from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn mumble_plugin(&self, id: &str) -> Result<Option<MumblePluginRecord>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {MUMBLE_PLUGIN_COLUMNS} FROM mumble_plugin WHERE id = ?1"),
                params![id],
                MumblePluginRecord::from_row,
            )
            .optional()?)
    }

    /// Stores the approval of a library: a first install, or a newly approved file for a
    /// plugin that is already installed. Either way the plugin is off afterwards and its
    /// last problem is forgotten, because both belonged to the file approved before. A fresh
    /// install has every switch off (FR-19.15); an installed plugin keeps its permission
    /// switches and what it reported about itself.
    pub fn upsert_mumble_plugin_approval(&self, approval: &MumblePluginApproval) -> Result<()> {
        self.conn.execute(
            "INSERT INTO mumble_plugin
                 (id, file_name, size, sha256, approved_at, bundle_name, bundle_version)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (id) DO UPDATE SET
                 file_name = excluded.file_name,
                 size = excluded.size,
                 sha256 = excluded.sha256,
                 approved_at = excluded.approved_at,
                 bundle_name = excluded.bundle_name,
                 bundle_version = excluded.bundle_version,
                 enabled = 0,
                 last_problem = NULL",
            params![
                approval.id,
                approval.file_name,
                approval.size,
                approval.sha256,
                approval.approved_at,
                approval.bundle_name,
                approval.bundle_version,
            ],
        )?;
        Ok(())
    }

    /// Turns a plugin on or off. Returns whether the plugin is installed.
    pub fn set_mumble_plugin_enabled(&self, id: &str, enabled: bool) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE mumble_plugin SET enabled = ?2 WHERE id = ?1",
            params![id, enabled],
        )?;
        Ok(changed > 0)
    }

    /// Stores what a plugin said about itself after it started. The texts are untrusted; the
    /// caller caps their lengths. Returns whether the plugin is installed.
    pub fn set_mumble_plugin_reported(
        &self,
        id: &str,
        name: Option<&str>,
        version: Option<&str>,
        author: Option<&str>,
        description: Option<&str>,
        api_version: Option<&str>,
    ) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE mumble_plugin SET reported_name = ?2, reported_version = ?3, author = ?4,
                 description = ?5, api_version = ?6
             WHERE id = ?1",
            params![id, name, version, author, description, api_version],
        )?;
        Ok(changed > 0)
    }

    /// Sets or clears the reason Mumcord shows for a stopped plugin. Returns whether the
    /// plugin is installed.
    pub fn set_mumble_plugin_last_problem(
        &self,
        id: &str,
        problem: Option<MumblePluginProblem>,
    ) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE mumble_plugin SET last_problem = ?2 WHERE id = ?1",
            params![id, problem.map(MumblePluginProblem::as_str)],
        )?;
        Ok(changed > 0)
    }

    /// Records that Mumcord stopped a plugin: off, with the reason, in one statement, so a
    /// crashed plugin can never be left stored as on (FR-19.54). Returns whether the plugin
    /// is installed.
    pub fn mark_mumble_plugin_stopped(
        &self,
        id: &str,
        problem: MumblePluginProblem,
    ) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE mumble_plugin SET enabled = 0, last_problem = ?2 WHERE id = ?1",
            params![id, problem.as_str()],
        )?;
        Ok(changed > 0)
    }

    /// Sets the permission switches of a plugin (section 3). "Audio access" on also records
    /// that its one-time confirmation was shown (FR-19.51e), as it is only turned on after it.
    /// Returns whether the plugin is installed.
    pub fn set_mumble_plugin_permissions(
        &self,
        id: &str,
        permissions: &MumblePluginPermissions,
    ) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE mumble_plugin
             SET allow_act = ?2, allow_messages = ?3, allow_keyboard = ?4, allow_positional = ?5,
                 allow_audio = ?6, audio_confirmed = audio_confirmed OR ?6
             WHERE id = ?1",
            params![
                id,
                permissions.act,
                permissions.messages,
                permissions.keyboard,
                permissions.positional,
                permissions.audio,
            ],
        )?;
        Ok(changed > 0)
    }

    /// Switches the OS sandbox of a plugin on or off (#981). Returns whether the plugin is
    /// installed.
    pub fn set_mumble_plugin_sandbox(&self, id: &str, on: bool) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE mumble_plugin SET sandbox = ?2 WHERE id = ?1",
            params![id, on],
        )?;
        Ok(changed > 0)
    }

    /// Forgets a plugin: its approval, switches and crash state (FR-19.16).
    pub fn delete_mumble_plugin(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM mumble_plugin WHERE id = ?1", params![id])?;
        Ok(())
    }
}

/// The per-plugin switches of phases B and C (spec 19, section 3); all off after install.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MumblePluginPermissions {
    pub act: bool,
    pub messages: bool,
    pub keyboard: bool,
    pub positional: bool,
    /// "Audio access" (phase C).
    pub audio: bool,
}

impl MumblePluginRecord {
    /// The permission switches of this plugin.
    pub fn permissions(&self) -> MumblePluginPermissions {
        MumblePluginPermissions {
            act: self.allow_act,
            messages: self.allow_messages,
            keyboard: self.allow_keyboard,
            positional: self.allow_positional,
            audio: self.allow_audio,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_store;

    const ALL_PROBLEMS: [MumblePluginProblem; 6] = [
        MumblePluginProblem::Crash,
        MumblePluginProblem::NotResponding,
        MumblePluginProblem::Changed,
        MumblePluginProblem::CannotLoad,
        MumblePluginProblem::Incompatible,
        MumblePluginProblem::AudioTooSlow,
    ];

    fn approval(id: &str, sha256: &str) -> MumblePluginApproval {
        MumblePluginApproval {
            id: id.into(),
            file_name: format!("{id}.so"),
            size: 4096,
            sha256: sha256.into(),
            approved_at: 1_000,
            bundle_name: Some("Bundle".into()),
            bundle_version: Some("1.2.0".into()),
        }
    }

    fn installed(store: &Store, id: &str) -> MumblePluginRecord {
        store
            .mumble_plugin(id)
            .expect("load")
            .expect("plugin is installed")
    }

    #[test]
    fn a_fresh_install_is_off_with_every_switch_off() {
        let (_dir, store) = temp_store();
        store
            .upsert_mumble_plugin_approval(&approval("demo", "aa"))
            .expect("install");
        assert_eq!(
            installed(&store, "demo"),
            MumblePluginRecord {
                id: "demo".into(),
                file_name: "demo.so".into(),
                size: 4096,
                sha256: "aa".into(),
                approved_at: 1_000,
                bundle_name: Some("Bundle".into()),
                bundle_version: Some("1.2.0".into()),
                reported_name: None,
                reported_version: None,
                author: None,
                description: None,
                api_version: None,
                enabled: false,
                allow_act: false,
                allow_messages: false,
                allow_keyboard: false,
                allow_positional: false,
                allow_audio: false,
                audio_confirmed: false,
                last_problem: None,
                sandbox: false,
            }
        );
    }

    #[test]
    fn plugins_round_trip_and_are_listed_by_id() {
        let (_dir, store) = temp_store();
        assert_eq!(store.mumble_plugins().expect("empty"), []);
        assert_eq!(store.mumble_plugin("demo").expect("missing"), None);
        store
            .upsert_mumble_plugin_approval(&approval("zeta", "bb"))
            .expect("install");
        store
            .upsert_mumble_plugin_approval(&MumblePluginApproval {
                bundle_name: None,
                bundle_version: None,
                ..approval("demo", "aa")
            })
            .expect("install");
        assert!(
            store
                .set_mumble_plugin_enabled("demo", true)
                .expect("enable")
        );
        assert!(
            store
                .set_mumble_plugin_reported(
                    "demo",
                    Some("Demo"),
                    Some("2.0"),
                    Some("Someone"),
                    None,
                    Some("1.2.0"),
                )
                .expect("reported")
        );

        let plugins = store.mumble_plugins().expect("list");
        let ids: Vec<&str> = plugins.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["demo", "zeta"]);
        let demo = &plugins[0];
        assert_eq!(demo, &installed(&store, "demo"));
        assert!(demo.enabled);
        assert_eq!(demo.bundle_name, None);
        assert_eq!(demo.bundle_version, None);
        assert_eq!(demo.reported_name.as_deref(), Some("Demo"));
        assert_eq!(demo.reported_version.as_deref(), Some("2.0"));
        assert_eq!(demo.author.as_deref(), Some("Someone"));
        assert_eq!(demo.description, None);
        assert_eq!(demo.api_version.as_deref(), Some("1.2.0"));
        assert!(!plugins[1].enabled, "the other plugin is untouched");
    }

    #[test]
    fn approving_a_new_fingerprint_turns_the_plugin_off_and_clears_the_problem() {
        let (_dir, store) = temp_store();
        store
            .upsert_mumble_plugin_approval(&approval("demo", "aa"))
            .expect("install");
        store
            .set_mumble_plugin_enabled("demo", true)
            .expect("enable");
        store
            .set_mumble_plugin_last_problem("demo", Some(MumblePluginProblem::Changed))
            .expect("problem");
        store
            .set_mumble_plugin_reported("demo", Some("Demo"), None, None, None, None)
            .expect("reported");
        // Phase A has no setters for the permission switches yet.
        store
            .conn
            .execute(
                "UPDATE mumble_plugin SET allow_act = 1, audio_confirmed = 1",
                [],
            )
            .expect("switches");

        store
            .upsert_mumble_plugin_approval(&MumblePluginApproval {
                file_name: "demo2.so".into(),
                size: 8192,
                approved_at: 2_000,
                bundle_name: None,
                bundle_version: Some("1.3.0".into()),
                ..approval("demo", "bb")
            })
            .expect("approve again");

        let plugin = installed(&store, "demo");
        assert_eq!(store.mumble_plugins().expect("list").len(), 1);
        assert_eq!(plugin.sha256, "bb");
        assert_eq!(plugin.file_name, "demo2.so");
        assert_eq!(plugin.size, 8192);
        assert_eq!(plugin.approved_at, 2_000);
        assert_eq!(plugin.bundle_name, None);
        assert_eq!(plugin.bundle_version.as_deref(), Some("1.3.0"));
        assert!(!plugin.enabled);
        assert_eq!(plugin.last_problem, None);
        assert!(plugin.allow_act, "permission switches are kept");
        assert!(plugin.audio_confirmed);
        assert_eq!(plugin.reported_name.as_deref(), Some("Demo"));
    }

    #[test]
    fn a_stopped_plugin_is_off_with_its_problem() {
        let (_dir, store) = temp_store();
        store
            .upsert_mumble_plugin_approval(&approval("demo", "aa"))
            .expect("install");
        store
            .upsert_mumble_plugin_approval(&approval("other", "bb"))
            .expect("install");
        for id in ["demo", "other"] {
            store.set_mumble_plugin_enabled(id, true).expect("enable");
        }

        assert!(
            store
                .mark_mumble_plugin_stopped("demo", MumblePluginProblem::Crash)
                .expect("stopped")
        );
        let demo = installed(&store, "demo");
        assert!(!demo.enabled);
        assert_eq!(demo.last_problem, Some(MumblePluginProblem::Crash));
        let other = installed(&store, "other");
        assert!(other.enabled, "only the crashed plugin is turned off");
        assert_eq!(other.last_problem, None);
    }

    #[test]
    fn every_problem_round_trips_and_can_be_cleared() {
        let (_dir, store) = temp_store();
        store
            .upsert_mumble_plugin_approval(&approval("demo", "aa"))
            .expect("install");
        for problem in ALL_PROBLEMS {
            store
                .set_mumble_plugin_last_problem("demo", Some(problem))
                .expect("set");
            assert_eq!(installed(&store, "demo").last_problem, Some(problem));
        }
        store
            .set_mumble_plugin_last_problem("demo", None)
            .expect("clear");
        assert_eq!(installed(&store, "demo").last_problem, None);
    }

    #[test]
    fn changes_to_a_plugin_that_is_not_installed_report_it() {
        let (_dir, store) = temp_store();
        assert!(!store.set_mumble_plugin_enabled("gone", true).expect("set"));
        assert!(
            !store
                .set_mumble_plugin_reported("gone", Some("x"), None, None, None, None)
                .expect("set")
        );
        assert!(
            !store
                .set_mumble_plugin_last_problem("gone", None)
                .expect("set")
        );
        assert!(
            !store
                .mark_mumble_plugin_stopped("gone", MumblePluginProblem::NotResponding)
                .expect("set")
        );
        assert_eq!(store.mumble_plugins().expect("list"), []);
    }

    #[test]
    fn deleting_a_plugin_forgets_its_approval_and_state() {
        let (_dir, store) = temp_store();
        store
            .upsert_mumble_plugin_approval(&approval("demo", "aa"))
            .expect("install");
        store
            .upsert_mumble_plugin_approval(&approval("other", "bb"))
            .expect("install");
        store
            .mark_mumble_plugin_stopped("demo", MumblePluginProblem::Crash)
            .expect("stopped");

        store.delete_mumble_plugin("demo").expect("delete");
        store.delete_mumble_plugin("demo").expect("delete again");
        assert_eq!(store.mumble_plugin("demo").expect("load"), None);
        assert_eq!(store.mumble_plugins().expect("list").len(), 1);

        // A reinstall starts from nothing: no problem carried over.
        store
            .upsert_mumble_plugin_approval(&approval("demo", "aa"))
            .expect("reinstall");
        assert_eq!(installed(&store, "demo").last_problem, None);
    }

    #[test]
    fn the_sandbox_is_off_after_install_and_survives_a_new_file() {
        let (_dir, store) = temp_store();
        store
            .upsert_mumble_plugin_approval(&approval("demo", "aa"))
            .expect("install");
        assert!(!installed(&store, "demo").sandbox);
        assert!(store.set_mumble_plugin_sandbox("demo", true).expect("set"));
        assert!(installed(&store, "demo").sandbox);
        store
            .upsert_mumble_plugin_approval(&approval("demo", "bb"))
            .expect("approve a new file");
        assert!(installed(&store, "demo").sandbox);
        assert!(store.set_mumble_plugin_sandbox("demo", false).expect("set"));
        assert!(!installed(&store, "demo").sandbox);
        assert!(!store.set_mumble_plugin_sandbox("gone", true).expect("set"));
    }

    #[test]
    fn permission_switches_are_stored_and_audio_access_is_confirmed_once() {
        let (_dir, store) = temp_store();
        store
            .upsert_mumble_plugin_approval(&approval("radio", &"a".repeat(64)))
            .expect("approve");
        let on = MumblePluginPermissions {
            act: true,
            messages: false,
            keyboard: true,
            positional: true,
            audio: false,
        };
        assert!(
            store
                .set_mumble_plugin_permissions("radio", &on)
                .expect("set")
        );
        let record = store.mumble_plugin("radio").expect("read").expect("there");
        assert_eq!(record.permissions(), on);
        assert!(!record.audio_confirmed);

        // Audio access is only turned on after its confirmation (FR-19.51e), which stays
        // recorded when it is turned off again.
        let audio = MumblePluginPermissions { audio: true, ..on };
        store
            .set_mumble_plugin_permissions("radio", &audio)
            .expect("set");
        let record = store.mumble_plugin("radio").expect("read").expect("there");
        assert_eq!(record.permissions(), audio);
        assert!(record.audio_confirmed);
        store
            .set_mumble_plugin_permissions("radio", &on)
            .expect("set");
        let record = store.mumble_plugin("radio").expect("read").expect("there");
        assert!(!record.allow_audio && record.audio_confirmed);
        assert!(
            !store
                .set_mumble_plugin_permissions("nothing", &on)
                .expect("set")
        );
    }
}
