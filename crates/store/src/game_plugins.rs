//! Approvals of Game plugin files (spec 19 section 16.8): the fingerprint the user approved for
//! each Game plugin, how it came to be approved, and what the plugin reported at its first
//! start with that fingerprint. Which Game plugins are turned on stays in the settings
//! (`enabled_plugins`); the files stay where Mumcord found them.
//!
//! Removing a plugin file removes nothing here: if the same bytes come back, the approval
//! still fits.

use rusqlite::{OptionalExtension, Row, params};

use crate::db::{Store, UnixMillis};
use crate::error::Result;

const COLUMNS: &str = "id, path, sha256, origin, approved_at, reported_name, reported_version, \
     api_version, last_problem";

/// How a Game plugin file came to be approved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamePluginOrigin {
    /// The user confirmed the file in the consent dialog (FR-19.88).
    Confirmed,
    /// The plugin was turned on before Game plugins needed an approval (FR-19.100).
    CarriedOver,
    /// A protected Mumble installation replaced an approved file (FR-19.87).
    FollowedProtectedUpdate,
}

impl GamePluginOrigin {
    fn as_str(self) -> &'static str {
        match self {
            Self::Confirmed => "confirmed",
            Self::CarriedOver => "carried_over",
            Self::FollowedProtectedUpdate => "followed_protected_update",
        }
    }

    fn from_db(value: &str) -> Self {
        match value {
            "carried_over" => Self::CarriedOver,
            "followed_protected_update" => Self::FollowedProtectedUpdate,
            // The column's CHECK lets only the three texts in.
            _ => Self::Confirmed,
        }
    }
}

/// Why a Game plugin stopped or never started (FR-19.84, FR-19.94).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamePluginProblem {
    /// It wants a plugin interface version Mumcord does not offer.
    Incompatible,
    /// Its library could not be loaded or `mumble_init` failed.
    CannotLoad,
    /// Its helper process ended unexpectedly.
    Crash,
    /// It did not answer in time and its helper was ended.
    NotResponding,
}

impl GamePluginProblem {
    fn as_str(self) -> &'static str {
        match self {
            Self::Incompatible => "incompatible",
            Self::CannotLoad => "cannot_load",
            Self::Crash => "crash",
            Self::NotResponding => "not_responding",
        }
    }

    fn from_db(value: &str) -> Option<Self> {
        match value {
            "incompatible" => Some(Self::Incompatible),
            "cannot_load" => Some(Self::CannotLoad),
            "crash" => Some(Self::Crash),
            "not_responding" => Some(Self::NotResponding),
            _ => None,
        }
    }
}

/// The approval of one Game plugin file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamePluginApproval {
    /// The plugin id (FR-19.12 rule).
    pub id: String,
    /// The file the approval was given for.
    pub path: String,
    /// The approved fingerprint: SHA-256 as 64 lower-case hex digits.
    pub sha256: String,
    pub origin: GamePluginOrigin,
    pub approved_at: UnixMillis,
    /// What the plugin reported at its first start with this fingerprint; untrusted text
    /// that the caller caps (FR-19.22).
    pub reported_name: Option<String>,
    pub reported_version: Option<String>,
    pub api_version: Option<String>,
    pub last_problem: Option<GamePluginProblem>,
}

impl GamePluginApproval {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let origin: String = row.get(3)?;
        let last_problem: Option<String> = row.get(8)?;
        Ok(Self {
            id: row.get(0)?,
            path: row.get(1)?,
            sha256: row.get(2)?,
            origin: GamePluginOrigin::from_db(&origin),
            approved_at: row.get(4)?,
            reported_name: row.get(5)?,
            reported_version: row.get(6)?,
            api_version: row.get(7)?,
            last_problem: last_problem.as_deref().and_then(GamePluginProblem::from_db),
        })
    }
}

impl Store {
    /// All Game plugin approvals, ordered by id.
    pub fn game_plugin_approvals(&self) -> Result<Vec<GamePluginApproval>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM game_plugin_approval ORDER BY id"
        ))?;
        let rows = stmt.query_map([], GamePluginApproval::from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn game_plugin_approval(&self, id: &str) -> Result<Option<GamePluginApproval>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM game_plugin_approval WHERE id = ?1"),
                params![id],
                GamePluginApproval::from_row,
            )
            .optional()?)
    }

    /// Approves `sha256` for the Game plugin `id`, replacing an earlier approval. The last
    /// problem is forgotten, as it belonged to the earlier start. What the plugin reported is
    /// kept only if the fingerprint stays the same: it was reported by that file.
    pub fn approve_game_plugin(
        &self,
        id: &str,
        path: &str,
        sha256: &str,
        origin: GamePluginOrigin,
        approved_at: UnixMillis,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO game_plugin_approval (id, path, sha256, origin, approved_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (id) DO UPDATE SET
                 reported_name = CASE WHEN sha256 = excluded.sha256
                     THEN reported_name ELSE NULL END,
                 reported_version = CASE WHEN sha256 = excluded.sha256
                     THEN reported_version ELSE NULL END,
                 api_version = CASE WHEN sha256 = excluded.sha256
                     THEN api_version ELSE NULL END,
                 path = excluded.path,
                 sha256 = excluded.sha256,
                 origin = excluded.origin,
                 approved_at = excluded.approved_at,
                 last_problem = NULL",
            params![id, path, sha256, origin.as_str(), approved_at],
        )?;
        Ok(())
    }

    /// Stores what a Game plugin reported at its start, if `sha256` is still the approved
    /// fingerprint. Returns whether it was stored.
    pub fn set_game_plugin_reported(
        &self,
        id: &str,
        sha256: &str,
        name: &str,
        version: Option<&str>,
        api_version: &str,
    ) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE game_plugin_approval
             SET reported_name = ?3, reported_version = ?4, api_version = ?5
             WHERE id = ?1 AND sha256 = ?2",
            params![id, sha256, name, version, api_version],
        )?;
        Ok(changed > 0)
    }

    /// The Game plugins that were turned on before approvals existed and still wait for the
    /// one-time carry over (FR-19.100), ordered by id. Filled by the migration to schema v40.
    pub fn game_plugin_carry_over(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM game_plugin_carry_over ORDER BY id")?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Replaces the list of Game plugins waiting for the carry over; empty once it is done.
    pub fn set_game_plugin_carry_over(&self, ids: &[String]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM game_plugin_carry_over", [])?;
        for id in ids {
            tx.execute(
                "INSERT OR IGNORE INTO game_plugin_carry_over (id) VALUES (?1)",
                params![id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Sets or clears why a Game plugin stopped. Returns whether the plugin has an approval.
    pub fn set_game_plugin_problem(
        &self,
        id: &str,
        problem: Option<GamePluginProblem>,
    ) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE game_plugin_approval SET last_problem = ?2 WHERE id = ?1",
            params![id, problem.map(GamePluginProblem::as_str)],
        )?;
        Ok(changed > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_store;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    #[test]
    fn an_approval_keeps_what_its_own_fingerprint_reported() {
        let (_dir, store) = temp_store();
        assert_eq!(store.game_plugin_approval("gtav").expect("read"), None);
        store
            .approve_game_plugin("gtav", "/p/libgtav.so", A, GamePluginOrigin::Confirmed, 1)
            .expect("approve");
        assert!(
            store
                .set_game_plugin_reported("gtav", A, "GTA V", Some("1.2.3"), "1.0.3")
                .expect("report")
        );
        // A report of another file is not stored.
        assert!(
            !store
                .set_game_plugin_reported("gtav", B, "Other", None, "1.0.3")
                .expect("report")
        );
        store
            .set_game_plugin_problem("gtav", Some(GamePluginProblem::Crash))
            .expect("problem");
        let stored = store
            .game_plugin_approval("gtav")
            .expect("read")
            .expect("row");
        assert_eq!(stored.reported_name.as_deref(), Some("GTA V"));
        assert_eq!(stored.last_problem, Some(GamePluginProblem::Crash));

        // The same file approved again keeps the report, forgets the problem.
        store
            .approve_game_plugin("gtav", "/p/libgtav.so", A, GamePluginOrigin::Confirmed, 2)
            .expect("approve");
        let stored = store
            .game_plugin_approval("gtav")
            .expect("read")
            .expect("row");
        assert_eq!(stored.reported_version.as_deref(), Some("1.2.3"));
        assert_eq!(stored.last_problem, None);

        // Another file starts without one.
        store
            .approve_game_plugin(
                "gtav",
                "/p/libgtav.so",
                B,
                GamePluginOrigin::FollowedProtectedUpdate,
                3,
            )
            .expect("approve");
        let stored = store
            .game_plugin_approval("gtav")
            .expect("read")
            .expect("row");
        assert_eq!(stored.sha256, B);
        assert_eq!(stored.origin, GamePluginOrigin::FollowedProtectedUpdate);
        assert_eq!((stored.reported_name, stored.api_version), (None, None));
        assert_eq!(store.game_plugin_approvals().expect("all").len(), 1);
    }
}
