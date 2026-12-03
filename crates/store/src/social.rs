//! Per-server trust decisions, followed channels and per-person settings.

use rusqlite::{OptionalExtension, params};

use crate::db::{Store, UnixMillis};
use crate::error::{Error, Result};
use crate::servers::ServerId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowedChannel {
    pub channel_path: String,
    pub last_read_at: UnixMillis,
}

/// Highest listening volume of a channel, in percent (FR-17.18).
pub const MAX_LISTEN_VOLUME_PERCENT: u8 = 150;

/// A channel the user listens to, keyed by path like [`FollowedChannel`] (spec 17).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenedChannel {
    pub channel_path: String,
    /// Listening volume in percent, 0–150; 0 keeps the channel listened but silent.
    pub volume_percent: u8,
    /// Whether the channel gets quieter while someone in the own channel talks (FR-17.24).
    pub lower_while_talking: bool,
}

/// Local volume and mute for a person, keyed by (server, certificate hash) (FR-1.19).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PersonSetting {
    /// Voice volume in percent, 0–200.
    pub volume: u16,
    pub local_mute: bool,
    /// Volume of the person's screen share sound in percent, 0–200; independent of their
    /// voice (issue #333).
    pub share_volume: u16,
}

impl Default for PersonSetting {
    fn default() -> Self {
        Self {
            volume: 100,
            local_mute: false,
            share_volume: 100,
        }
    }
}

impl Store {
    /// The server certificate fingerprint the user trusted, if any (FR-1.10).
    pub fn trusted_cert(&self, server: ServerId) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT fingerprint FROM trusted_cert WHERE server_id = ?1",
                [server],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Records (or replaces, after a certificate change was accepted) the trusted
    /// fingerprint of a server.
    pub fn set_trusted_cert(&self, server: ServerId, fingerprint: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO trusted_cert (server_id, fingerprint) VALUES (?1, ?2)
             ON CONFLICT (server_id) DO UPDATE SET fingerprint = excluded.fingerprint",
            params![server, fingerprint],
        )?;
        Ok(())
    }

    pub fn followed_channels(&self, server: ServerId) -> Result<Vec<FollowedChannel>> {
        let mut stmt = self.conn.prepare(
            "SELECT channel_path, last_read_at FROM followed_channel
             WHERE server_id = ?1 ORDER BY channel_path",
        )?;
        let rows = stmt.query_map([server], |row| {
            Ok(FollowedChannel {
                channel_path: row.get(0)?,
                last_read_at: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Follows a channel; following an already followed channel is a no-op.
    pub fn follow_channel(
        &self,
        server: ServerId,
        channel_path: &str,
        now: UnixMillis,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO followed_channel (server_id, channel_path, last_read_at)
             VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
            params![server, channel_path, now],
        )?;
        Ok(())
    }

    /// Follows several channels in one transaction ("Follow all channels", QA.13).
    pub fn follow_channels(
        &self,
        server: ServerId,
        channel_paths: &[String],
        now: UnixMillis,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO followed_channel (server_id, channel_path, last_read_at)
                 VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
            )?;
            for path in channel_paths {
                stmt.execute(params![server, path, now])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Unfollows every channel of a server ("Unfollow all channels", QA.13).
    pub fn unfollow_all_channels(&self, server: ServerId) -> Result<()> {
        self.conn.execute(
            "DELETE FROM followed_channel WHERE server_id = ?1",
            [server],
        )?;
        Ok(())
    }

    pub fn unfollow_channel(&self, server: ServerId, channel_path: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM followed_channel WHERE server_id = ?1 AND channel_path = ?2",
            params![server, channel_path],
        )?;
        Ok(())
    }

    /// The channels the user listens to on `server`, with each one's listen settings
    /// (spec 17, FR-17.14), ordered by path.
    pub fn listened_channels(&self, server: ServerId) -> Result<Vec<ListenedChannel>> {
        let mut stmt = self.conn.prepare(
            "SELECT channel_path, volume_percent, lower_while_talking FROM listened_channel
             WHERE server_id = ?1 AND listening = 1 ORDER BY channel_path",
        )?;
        let rows = stmt.query_map([server], |row| {
            Ok(ListenedChannel {
                channel_path: row.get(0)?,
                volume_percent: row.get(1)?,
                lower_while_talking: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Sets a channel's listening volume in percent; above [`MAX_LISTEN_VOLUME_PERCENT`]
    /// counts as that. Kept while the channel is not listened to (FR-17.23).
    pub fn set_listen_volume(
        &self,
        server: ServerId,
        channel_path: &str,
        percent: u8,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO listened_channel (server_id, channel_path, listening, volume_percent)
             VALUES (?1, ?2, 0, ?3)
             ON CONFLICT (server_id, channel_path)
             DO UPDATE SET volume_percent = excluded.volume_percent",
            params![server, channel_path, percent.min(MAX_LISTEN_VOLUME_PERCENT)],
        )?;
        Ok(())
    }

    /// Whether a listened channel gets quieter while the own channel talks (FR-17.24). Kept
    /// while the channel is not listened to (FR-17.23).
    pub fn set_listen_lowering(
        &self,
        server: ServerId,
        channel_path: &str,
        lower_while_talking: bool,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO listened_channel (server_id, channel_path, listening, lower_while_talking)
             VALUES (?1, ?2, 0, ?3)
             ON CONFLICT (server_id, channel_path)
             DO UPDATE SET lower_while_talking = excluded.lower_while_talking",
            params![server, channel_path, lower_while_talking],
        )?;
        Ok(())
    }

    /// Switches Listen on or off for a channel. Switching it off keeps the row, so the
    /// channel's other listen settings survive (FR-17.23).
    pub fn set_channel_listening(
        &self,
        server: ServerId,
        channel_path: &str,
        listening: bool,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO listened_channel (server_id, channel_path, listening)
             VALUES (?1, ?2, ?3)
             ON CONFLICT (server_id, channel_path) DO UPDATE SET listening = excluded.listening",
            params![server, channel_path, listening],
        )?;
        Ok(())
    }

    pub fn mark_channel_read(
        &self,
        server: ServerId,
        channel_path: &str,
        at: UnixMillis,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE followed_channel SET last_read_at = ?3
             WHERE server_id = ?1 AND channel_path = ?2",
            params![server, channel_path, at],
        )?;
        Ok(())
    }

    pub fn person_setting(
        &self,
        server: ServerId,
        cert_hash: &str,
    ) -> Result<Option<PersonSetting>> {
        Ok(self
            .conn
            .query_row(
                "SELECT volume, local_mute, share_volume FROM person_setting
                 WHERE server_id = ?1 AND person_cert_hash = ?2",
                params![server, cert_hash],
                |row| {
                    Ok(PersonSetting {
                        volume: row.get(0)?,
                        local_mute: row.get(1)?,
                        share_volume: row.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn set_person_setting(
        &self,
        server: ServerId,
        cert_hash: &str,
        setting: &PersonSetting,
    ) -> Result<()> {
        for volume in [setting.volume, setting.share_volume] {
            if volume > 200 {
                return Err(Error::InvalidVolume(volume));
            }
        }
        self.conn.execute(
            "INSERT INTO person_setting
                 (server_id, person_cert_hash, volume, local_mute, share_volume)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (server_id, person_cert_hash)
             DO UPDATE SET volume = excluded.volume, local_mute = excluded.local_mute,
                 share_volume = excluded.share_volume",
            params![
                server,
                cert_hash,
                setting.volume,
                setting.local_mute,
                setting.share_volume
            ],
        )?;
        Ok(())
    }

    /// Resets `local_mute` for every stored person on every server ("Forget local mutes when
    /// Mumcord starts", issue #872, FR-15.2). One transaction so a crash mid-sweep cannot
    /// leave a half-cleared database (FR-15.8); volume, share volume and all other tables are
    /// untouched. Returns the number of rows updated, for a debug-level count log.
    pub fn clear_local_mutes(&self) -> Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let cleared = tx.execute("UPDATE person_setting SET local_mute = 0", [])?;
        tx.commit()?;
        Ok(cleared)
    }

    /// The private note about a person; empty when there is none (FR-1.63).
    pub fn person_note(&self, server: ServerId, cert_hash: &str) -> Result<String> {
        Ok(self
            .conn
            .query_row(
                "SELECT note FROM person_note WHERE server_id = ?1 AND person_cert_hash = ?2",
                params![server, cert_hash],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or_default())
    }

    /// Stores the private note about a person; an empty note removes it.
    pub fn set_person_note(&self, server: ServerId, cert_hash: &str, note: &str) -> Result<()> {
        if note.is_empty() {
            self.conn.execute(
                "DELETE FROM person_note WHERE server_id = ?1 AND person_cert_hash = ?2",
                params![server, cert_hash],
            )?;
        } else {
            self.conn.execute(
                "INSERT INTO person_note (server_id, person_cert_hash, note) VALUES (?1, ?2, ?3)
                 ON CONFLICT (server_id, person_cert_hash) DO UPDATE SET note = excluded.note",
                params![server, cert_hash, note],
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NewServer;
    use crate::db::tests::temp_store;

    #[test]
    fn trust_is_stored_and_replaced() {
        let (_dir, store) = temp_store();
        let id = store
            .add_server(&NewServer::new("A", "a", "u"))
            .expect("add")
            .id;
        assert_eq!(store.trusted_cert(id).expect("get"), None);
        store.set_trusted_cert(id, "old").expect("set");
        store.set_trusted_cert(id, "new").expect("replace");
        assert_eq!(store.trusted_cert(id).expect("get").as_deref(), Some("new"));
    }

    #[test]
    fn follow_mark_read_unfollow() {
        let (_dir, store) = temp_store();
        let id = store
            .add_server(&NewServer::new("A", "a", "u"))
            .expect("add")
            .id;
        store.follow_channel(id, "Root/B", 10).expect("follow");
        store.follow_channel(id, "Root/A", 10).expect("follow");
        store
            .follow_channel(id, "Root/A", 99)
            .expect("follow again");
        store.mark_channel_read(id, "Root/B", 20).expect("read");
        assert_eq!(
            store.followed_channels(id).expect("list"),
            vec![
                FollowedChannel {
                    channel_path: "Root/A".into(),
                    last_read_at: 10
                },
                FollowedChannel {
                    channel_path: "Root/B".into(),
                    last_read_at: 20
                },
            ]
        );
        store.unfollow_channel(id, "Root/A").expect("unfollow");
        assert_eq!(store.followed_channels(id).expect("list").len(), 1);
    }

    fn listened_paths(store: &Store, server: ServerId) -> Vec<String> {
        store
            .listened_channels(server)
            .expect("list")
            .into_iter()
            .map(|c| c.channel_path)
            .collect()
    }

    #[test]
    fn listen_settings_default_and_survive_stopping_to_listen() {
        let (_dir, store) = temp_store();
        let a = store
            .add_server(&NewServer::new("A", "a", "u"))
            .expect("add")
            .id;
        store
            .set_channel_listening(a, "Raid", true)
            .expect("listen");
        assert_eq!(
            store.listened_channels(a).expect("list"),
            [ListenedChannel {
                channel_path: "Raid".into(),
                volume_percent: 100,
                lower_while_talking: true,
            }]
        );

        store.set_listen_volume(a, "Raid", 60).expect("volume");
        store.set_listen_lowering(a, "Raid", false).expect("lower");
        store
            .set_channel_listening(a, "Raid", false)
            .expect("stop listening");
        assert!(store.listened_channels(a).expect("list").is_empty());
        // FR-17.23: listening again finds the earlier level.
        store
            .set_channel_listening(a, "Raid", true)
            .expect("listen again");
        assert_eq!(
            store.listened_channels(a).expect("list"),
            [ListenedChannel {
                channel_path: "Raid".into(),
                volume_percent: 60,
                lower_while_talking: false,
            }]
        );

        // Settings of a channel that is not listened to are kept without switching Listen on.
        store.set_listen_volume(a, "AFK", 200).expect("volume");
        assert_eq!(listened_paths(&store, a), ["Raid"]);
        store.set_channel_listening(a, "AFK", true).expect("listen");
        assert_eq!(
            store.listened_channels(a).expect("list")[0].volume_percent,
            150
        );
    }

    #[test]
    fn listened_channels_are_kept_per_server_and_independent_of_follow() {
        let (_dir, store) = temp_store();
        let a = store
            .add_server(&NewServer::new("A", "a", "u"))
            .expect("add")
            .id;
        let b = store
            .add_server(&NewServer::new("B", "b", "u"))
            .expect("add")
            .id;
        store
            .set_channel_listening(a, "Raid", true)
            .expect("listen");
        store.set_channel_listening(a, "AFK", true).expect("listen");
        store
            .set_channel_listening(a, "Raid", true)
            .expect("listen again");
        store
            .set_channel_listening(b, "Raid", true)
            .expect("listen");
        store.follow_channel(a, "Raid", 1).expect("follow");
        assert_eq!(listened_paths(&store, a), ["AFK", "Raid"]);

        store.unfollow_channel(a, "Raid").expect("unfollow");
        store
            .set_channel_listening(a, "AFK", false)
            .expect("stop listening");
        assert_eq!(listened_paths(&store, a), ["Raid"]);
        assert_eq!(listened_paths(&store, b), ["Raid"]);
        // Stopping keeps the row for the channel's volume (FR-17.23).
        let rows: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM listened_channel", [], |r| r.get(0))
            .expect("count");
        assert_eq!(rows, 3);
    }

    #[test]
    fn follow_many_and_unfollow_all_per_server() {
        let (_dir, store) = temp_store();
        let a = store
            .add_server(&NewServer::new("A", "a", "u"))
            .expect("add")
            .id;
        let b = store
            .add_server(&NewServer::new("B", "b", "u"))
            .expect("add")
            .id;
        store.follow_channel(a, "Root/A", 5).expect("follow");
        store.follow_channel(b, "Root/A", 5).expect("follow");
        store
            .follow_channels(a, &["Root/A".into(), "Root/B".into(), "Root/C".into()], 10)
            .expect("follow many");
        let followed = store.followed_channels(a).expect("list");
        assert_eq!(followed.len(), 3);
        // Already followed channels keep their read marker.
        assert_eq!(followed[0].last_read_at, 5);
        store.unfollow_all_channels(a).expect("unfollow all");
        assert!(store.followed_channels(a).expect("list").is_empty());
        assert_eq!(store.followed_channels(b).expect("list").len(), 1);
    }

    #[test]
    fn person_settings_are_keyed_by_server_and_hash() {
        let (_dir, store) = temp_store();
        let a = store
            .add_server(&NewServer::new("A", "a", "u"))
            .expect("a")
            .id;
        let b = store
            .add_server(&NewServer::new("B", "b", "u"))
            .expect("b")
            .id;
        let loud = PersonSetting {
            volume: 200,
            local_mute: false,
            share_volume: 30,
        };
        store.set_person_setting(a, "h1", &loud).expect("set");
        assert_eq!(store.person_setting(a, "h1").expect("get"), Some(loud));
        assert_eq!(store.person_setting(b, "h1").expect("get"), None);

        let muted = PersonSetting {
            volume: 0,
            local_mute: true,
            share_volume: 30,
        };
        store.set_person_setting(a, "h1", &muted).expect("update");
        assert_eq!(store.person_setting(a, "h1").expect("get"), Some(muted));

        let too_loud = PersonSetting {
            volume: 201,
            ..PersonSetting::default()
        };
        assert!(matches!(
            store.set_person_setting(a, "h1", &too_loud),
            Err(Error::InvalidVolume(201))
        ));
        let share_too_loud = PersonSetting {
            share_volume: 201,
            ..PersonSetting::default()
        };
        assert!(matches!(
            store.set_person_setting(a, "h1", &share_too_loud),
            Err(Error::InvalidVolume(201))
        ));
    }

    #[test]
    fn clear_local_mutes_sweeps_all_servers_and_keeps_volumes() {
        let (_dir, store) = temp_store();
        let a = store
            .add_server(&NewServer::new("A", "a", "u"))
            .expect("a")
            .id;
        let b = store
            .add_server(&NewServer::new("B", "b", "u"))
            .expect("b")
            .id;
        let muted = PersonSetting {
            volume: 150,
            local_mute: true,
            share_volume: 40,
        };
        store.set_person_setting(a, "h1", &muted).expect("set");
        store.set_person_setting(a, "h2", &muted).expect("set");
        store.set_person_setting(b, "h1", &muted).expect("set");

        assert_eq!(store.clear_local_mutes().expect("sweep"), 3);
        let cleared = PersonSetting {
            local_mute: false,
            ..muted
        };
        for (server, hash) in [(a, "h1"), (a, "h2"), (b, "h1")] {
            assert_eq!(
                store.person_setting(server, hash).expect("get"),
                Some(cleared)
            );
        }
        // Sweeping again is harmless and reports every row it reset.
        assert_eq!(store.clear_local_mutes().expect("sweep again"), 3);
    }

    #[test]
    fn clear_local_mutes_on_empty_table_is_fine() {
        let (_dir, store) = temp_store();
        assert_eq!(store.clear_local_mutes().expect("sweep"), 0);
    }

    #[test]
    fn person_notes_are_keyed_by_server_and_hash_and_removed_when_empty() {
        let (_dir, store) = temp_store();
        let a = store
            .add_server(&NewServer::new("A", "a", "u"))
            .expect("a")
            .id;
        let b = store
            .add_server(&NewServer::new("B", "b", "u"))
            .expect("b")
            .id;
        assert_eq!(store.person_note(a, "h1").expect("get"), "");
        store.set_person_note(a, "h1", "plays bass").expect("set");
        store
            .set_person_note(a, "h1", "plays drums")
            .expect("update");
        assert_eq!(store.person_note(a, "h1").expect("get"), "plays drums");
        assert_eq!(store.person_note(b, "h1").expect("get"), "");
        store.set_person_note(a, "h1", "").expect("clear");
        assert_eq!(store.person_note(a, "h1").expect("get"), "");
    }
}
