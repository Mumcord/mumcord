//! Update notice for the optional companions Mumbot and Mumpeer (spec 18): the cached latest
//! stable release per companion (FR-18.10) and what an admin dismissed per server (FR-18.14).
//! The cache holds nothing about any server or person; a dismissal is a server reference and a
//! version.

use std::collections::HashMap;

use rusqlite::{OptionalExtension, params};

use crate::db::{Store, UnixMillis};
use crate::error::Result;
use crate::servers::ServerId;

/// A companion service a server admin runs next to the Mumble server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Companion {
    Mumbot,
    Mumpeer,
}

impl Companion {
    pub const ALL: [Self; 2] = [Self::Mumbot, Self::Mumpeer];

    /// The name stored in the database and used in the release addresses.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mumbot => "mumbot",
            Self::Mumpeer => "mumpeer",
        }
    }

    fn from_stored(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == text)
    }
}

/// The latest stable release of a companion, as the last successful check found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanionRelease {
    /// Highest stable version, without a leading `v`.
    pub latest_version: String,
    /// The release tag, for the release-notes link.
    pub tag: String,
    /// Stable versions that carry the security marker (FR-18.19).
    pub security_versions: Vec<String>,
    /// When the check succeeded.
    pub checked_at: UnixMillis,
}

/// What is remembered about checking one companion.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CompanionCache {
    /// `None` until a check succeeded.
    pub release: Option<CompanionRelease>,
    /// When the last request was made, successful or not, for the retry rule.
    pub last_attempt_at: Option<UnixMillis>,
}

impl Store {
    /// The cache entry of `companion`, if a check was ever attempted.
    pub fn companion_cache(&self, companion: Companion) -> Result<Option<CompanionCache>> {
        Ok(self
            .conn
            .query_row(
                "SELECT latest_version, tag, security_versions, checked_at, last_attempt_at
                 FROM companion_release WHERE companion = ?1",
                [companion.as_str()],
                |row| {
                    let latest: Option<String> = row.get(0)?;
                    let tag: Option<String> = row.get(1)?;
                    let security: String = row.get(2)?;
                    let checked_at: Option<UnixMillis> = row.get(3)?;
                    let release = match (latest, tag, checked_at) {
                        (Some(latest_version), Some(tag), Some(checked_at)) => {
                            Some(CompanionRelease {
                                latest_version,
                                tag,
                                // An unreadable list only loses the security wording.
                                security_versions: serde_json::from_str(&security)
                                    .unwrap_or_default(),
                                checked_at,
                            })
                        }
                        _ => None,
                    };
                    Ok(CompanionCache {
                        release,
                        last_attempt_at: row.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    /// Replaces the cache entry of `companion`.
    pub fn set_companion_cache(&self, companion: Companion, cache: &CompanionCache) -> Result<()> {
        let release = cache.release.as_ref();
        let security = release.map_or_else(
            || "[]".to_string(),
            |r| serde_json::to_string(&r.security_versions).unwrap_or_else(|_| "[]".to_string()),
        );
        self.conn.execute(
            "INSERT INTO companion_release
                 (companion, latest_version, tag, security_versions, checked_at, last_attempt_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (companion) DO UPDATE SET
                 latest_version = excluded.latest_version,
                 tag = excluded.tag,
                 security_versions = excluded.security_versions,
                 checked_at = excluded.checked_at,
                 last_attempt_at = excluded.last_attempt_at",
            params![
                companion.as_str(),
                release.map(|r| r.latest_version.as_str()),
                release.map(|r| r.tag.as_str()),
                security,
                release.map(|r| r.checked_at),
                cache.last_attempt_at,
            ],
        )?;
        Ok(())
    }

    /// Deletes the whole cache: update checks were turned off (FR-18.25).
    pub fn clear_companion_cache(&self) -> Result<()> {
        self.conn.execute("DELETE FROM companion_release", [])?;
        Ok(())
    }

    /// The latest version dismissed per companion on `server`.
    pub fn companion_dismissals(&self, server: ServerId) -> Result<HashMap<Companion, String>> {
        let mut statement = self
            .conn
            .prepare("SELECT companion, version FROM companion_dismissal WHERE server_id = ?1")?;
        let rows = statement.query_map([server], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut dismissed = HashMap::new();
        for row in rows {
            let (companion, version) = row?;
            if let Some(companion) = Companion::from_stored(&companion) {
                dismissed.insert(companion, version);
            }
        }
        Ok(dismissed)
    }

    /// Remembers that the notice about `version` of `companion` was dismissed on `server`; a
    /// later dismissal replaces the earlier one.
    pub fn dismiss_companion(
        &self,
        server: ServerId,
        companion: Companion,
        version: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO companion_dismissal (server_id, companion, version) VALUES (?1, ?2, ?3)
             ON CONFLICT (server_id, companion) DO UPDATE SET version = excluded.version",
            params![server, companion.as_str(), version],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NewServer;
    use crate::db::tests::temp_store;

    fn release(version: &str, checked_at: UnixMillis) -> CompanionRelease {
        CompanionRelease {
            latest_version: version.to_string(),
            tag: format!("v{version}"),
            security_versions: vec!["0.6.0".to_string(), version.to_string()],
            checked_at,
        }
    }

    #[test]
    fn cache_is_kept_per_companion_and_cleared_as_a_whole() {
        let (_dir, store) = temp_store();
        assert_eq!(
            store.companion_cache(Companion::Mumbot).expect("read"),
            None
        );

        let failed = CompanionCache {
            release: None,
            last_attempt_at: Some(5),
        };
        store
            .set_companion_cache(Companion::Mumbot, &failed)
            .expect("save");
        assert_eq!(
            store.companion_cache(Companion::Mumbot).expect("read"),
            Some(failed)
        );

        let found = CompanionCache {
            release: Some(release("0.6.1", 10)),
            last_attempt_at: Some(10),
        };
        store
            .set_companion_cache(Companion::Mumbot, &found)
            .expect("replace");
        assert_eq!(
            store.companion_cache(Companion::Mumbot).expect("read"),
            Some(found)
        );
        assert_eq!(
            store.companion_cache(Companion::Mumpeer).expect("read"),
            None
        );

        store.clear_companion_cache().expect("clear");
        assert_eq!(
            store.companion_cache(Companion::Mumbot).expect("read"),
            None
        );
    }

    #[test]
    fn dismissal_is_per_server_and_companion_and_a_later_one_replaces_it() {
        let (_dir, store) = temp_store();
        let add = |name: &str| {
            store
                .add_server(&NewServer::new(name, "localhost", "Tester"))
                .expect("server")
                .id
        };
        let (a, b) = (add("A"), add("B"));
        store
            .dismiss_companion(a, Companion::Mumbot, "0.6.1")
            .expect("dismiss");
        store
            .dismiss_companion(a, Companion::Mumbot, "0.6.2")
            .expect("dismiss again");
        store
            .dismiss_companion(a, Companion::Mumpeer, "0.3.2")
            .expect("dismiss relay");

        let on_a = store.companion_dismissals(a).expect("read");
        assert_eq!(on_a.len(), 2);
        assert_eq!(on_a[&Companion::Mumbot], "0.6.2");
        assert_eq!(on_a[&Companion::Mumpeer], "0.3.2");
        assert!(store.companion_dismissals(b).expect("read").is_empty());
    }

    #[test]
    fn removing_a_server_removes_its_dismissals() {
        let (_dir, store) = temp_store();
        let id = store
            .add_server(&NewServer::new("A", "localhost", "Tester"))
            .expect("server")
            .id;
        store
            .dismiss_companion(id, Companion::Mumbot, "0.6.1")
            .expect("dismiss");
        store
            .remove_server(id, &crate::SecretStore::in_memory())
            .expect("remove");
        assert!(store.companion_dismissals(id).expect("read").is_empty());
        let rows: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM companion_dismissal", [], |row| {
                row.get(0)
            })
            .expect("count");
        assert_eq!(rows, 0);
    }
}
