//! The changes list of history sync v2 (spec 16 FR-16.48 … FR-16.51, amended by spec 21):
//! deletion markers that keep a deleted message from coming back through sync, the own change
//! log served to others, and how far the change log of each holder was read.

use rusqlite::{OptionalExtension, params};

use crate::db::{Store, UnixMillis};
use crate::error::Result;
use crate::servers::ServerId;

/// Two times within this distance belong to the same message (spec 16 FR-16.25).
const SKEW_MS: i64 = 5000;
/// Change records and unused cursors are kept this long (spec 21 FR-21.27).
pub const CHANGE_LOG_KEEP_MS: i64 = 90 * 24 * 60 * 60 * 1000;
/// Bytes of one quote key.
const QUOTE_KEY_LEN: usize = 16;

/// A deletion marker: no text, no name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tombstone {
    pub channel_key: String,
    pub ref_key: [u8; 16],
    pub sent_at: UnixMillis,
    pub deleted_at: UnixMillis,
    pub quote_keys: Vec<[u8; 16]>,
    /// The deletion came from the author (spec 21 FR-21.17).
    pub verified: bool,
}

/// What a change record does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeKind {
    /// The newest body the holder knows.
    Edit {
        body: String,
    },
    Delete,
    /// A first-hand reaction (spec 27 FR-27.54); `by_cert` is the reactor's certificate.
    React {
        emoji: String,
        added: bool,
    },
}

/// One record of the own change log (spec 16 FR-16.31).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggedChange {
    /// Sequence number within the epoch; 0 for a record not yet written.
    pub seq: u64,
    pub channel_key: String,
    pub kind: ChangeKind,
    /// The message as originally sent.
    pub ref_key: [u8; 16],
    pub sent_at: UnixMillis,
    pub at: UnixMillis,
    /// The author's certificate hash; of a reaction, the reactor's.
    pub by_cert: String,
    /// Revision of an edit or deletion; 0 for a reaction, which has none.
    pub rev: u32,
    pub quote_keys: Vec<[u8; 16]>,
}

/// Where the change log of one holder was read up to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncCursor {
    pub epoch: u64,
    pub seq: u64,
}

fn quote_blob(keys: &[[u8; 16]]) -> Option<Vec<u8>> {
    (!keys.is_empty()).then(|| keys.concat())
}

fn quote_keys(blob: Option<Vec<u8>>) -> Vec<[u8; 16]> {
    blob.map(|b| b.as_chunks::<QUOTE_KEY_LEN>().0.to_vec())
        .unwrap_or_default()
}

fn key16(blob: Vec<u8>) -> rusqlite::Result<[u8; 16]> {
    blob.try_into().map_err(|_| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Blob,
            "reference key of the wrong length".into(),
        )
    })
}

impl Store {
    /// Remembers that a channel message was deleted (spec 16 FR-16.51). A marker for the same
    /// message (same key, time within 5 s) is kept; an author-verified one wins.
    pub fn add_tombstone(&self, server: ServerId, tombstone: &Tombstone) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let existing: Option<UnixMillis> = tx
            .query_row(
                "SELECT sent_at FROM history_tombstone
                 WHERE server_id = ?1 AND channel_key = ?2 AND ref_key = ?3
                   AND sent_at BETWEEN ?4 - ?5 AND ?4 + ?5
                 ORDER BY abs(sent_at - ?4) LIMIT 1",
                params![
                    server,
                    tombstone.channel_key,
                    tombstone.ref_key.as_slice(),
                    tombstone.sent_at,
                    SKEW_MS
                ],
                |row| row.get(0),
            )
            .optional()?;
        match existing {
            Some(sent_at) => {
                tx.execute(
                    "UPDATE history_tombstone SET verified = max(verified, ?5)
                     WHERE server_id = ?1 AND channel_key = ?2 AND ref_key = ?3
                       AND sent_at = ?4",
                    params![
                        server,
                        tombstone.channel_key,
                        tombstone.ref_key.as_slice(),
                        sent_at,
                        tombstone.verified
                    ],
                )?;
            }
            None => {
                tx.execute(
                    "INSERT INTO history_tombstone
                         (server_id, channel_key, ref_key, sent_at, deleted_at, quote_keys,
                          verified)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        server,
                        tombstone.channel_key,
                        tombstone.ref_key.as_slice(),
                        tombstone.sent_at,
                        tombstone.deleted_at,
                        quote_blob(&tombstone.quote_keys),
                        tombstone.verified
                    ],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The deletion markers of a channel for messages sent in `[from, to)`, widened by 5 s on
    /// both sides so a holder's clock difference cannot slip a message past its marker.
    pub fn tombstones_between(
        &self,
        server: ServerId,
        channel_key: &str,
        from: UnixMillis,
        to: UnixMillis,
    ) -> Result<Vec<([u8; 16], UnixMillis)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT ref_key, sent_at FROM history_tombstone
             WHERE server_id = ?1 AND channel_key = ?2
               AND sent_at >= ?3 - ?5 AND sent_at < ?4 + ?5",
        )?;
        let rows = stmt
            .query_map(params![server, channel_key, from, to, SKEW_MS], |row| {
                Ok((key16(row.get(0)?)?, row.get(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Whether a deletion marker covers the message with `ref_key` sent at `sent_at`.
    pub fn is_tombstoned(
        &self,
        server: ServerId,
        channel_key: &str,
        ref_key: &[u8; 16],
        sent_at: UnixMillis,
    ) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM history_tombstone
                 WHERE server_id = ?1 AND channel_key = ?2 AND ref_key = ?3
                   AND sent_at BETWEEN ?4 - ?5 AND ?4 + ?5)",
            params![server, channel_key, ref_key.as_slice(), sent_at, SKEW_MS],
            |row| row.get(0),
        )?)
    }

    /// The epoch of the own change log, created on first use as a random value.
    pub fn change_log_epoch(&self) -> Result<u64> {
        let found: Option<i64> = self
            .conn
            .query_row("SELECT epoch FROM history_change_epoch", [], |row| {
                row.get(0)
            })
            .optional()?;
        if let Some(epoch) = found {
            return Ok(epoch as u64);
        }
        // Positive and never 0, so it fits SQLite's integer and a fresh cursor never matches.
        let epoch = (rand::random::<u64>() >> 1).max(1);
        self.conn.execute(
            "INSERT OR IGNORE INTO history_change_epoch (id, epoch, next_seq) VALUES (1, ?1, 1)",
            [epoch as i64],
        )?;
        self.change_log_epoch()
    }

    /// Writes a record into the own change log and returns its sequence number, or `None`
    /// when the log already says as much. The log holds one record per message (spec 21
    /// FR-21.28): an edit replaces an older edit record and is dropped when a record of a
    /// newer revision or a deletion is there; a deletion replaces the message's edit record,
    /// so the log never serves the text of a deleted message, and is written once.
    pub fn log_change(&self, server: ServerId, change: &LoggedChange) -> Result<Option<u64>> {
        self.change_log_epoch()?;
        if let ChangeKind::React { emoji, added } = &change.kind {
            return self.write_reaction_change(server, change, emoji, *added);
        }
        if change.kind != ChangeKind::Delete {
            return self.write_change(server, change);
        }
        // The edit record a deletion replaces holds the message's text: its bytes are
        // overwritten and the write-ahead log emptied, as for the message itself.
        self.conn.pragma_update(None, "secure_delete", true)?;
        let written = self.write_change(server, change);
        self.conn.pragma_update(None, "secure_delete", false)?;
        let written = written?;
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(written)
    }

    fn write_change(&self, server: ServerId, change: &LoggedChange) -> Result<Option<u64>> {
        let tx = self.conn.unchecked_transaction()?;
        let same = "server_id = ?1 AND channel_key = ?2 AND ref_key = ?3
                    AND sent_at BETWEEN ?4 - ?5 AND ?4 + ?5";
        let message = params![
            server,
            change.channel_key,
            change.ref_key.as_slice(),
            change.sent_at,
            SKEW_MS
        ];
        let logged: Vec<(String, u32, UnixMillis)> = tx
            .prepare(&format!(
                "SELECT kind, rev, at FROM history_change WHERE {same}"
            ))?
            .query_map(message, |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        // Of two edits the higher revision wins, on a tie the later one (FR-21.23).
        let superseded = logged.iter().any(|(kind, rev, at)| match &change.kind {
            ChangeKind::Delete | ChangeKind::React { .. } => kind == "del",
            ChangeKind::Edit { .. } => kind == "del" || (*rev, *at) >= (change.rev, change.at),
        });
        if superseded {
            return Ok(None);
        }
        tx.execute(
            &format!("DELETE FROM history_change WHERE kind = 'edit' AND {same}"),
            message,
        )?;
        let seq: i64 = tx.query_row("SELECT next_seq FROM history_change_epoch", [], |row| {
            row.get(0)
        })?;
        tx.execute("UPDATE history_change_epoch SET next_seq = ?1", [seq + 1])?;
        let body = match &change.kind {
            ChangeKind::Edit { body } => Some(body.as_str()),
            ChangeKind::Delete | ChangeKind::React { .. } => None,
        };
        tx.execute(
            "INSERT INTO history_change
                 (seq, server_id, channel_key, kind, ref_key, sent_at, at, by_cert, body, rev,
                  quote_keys)
             VALUES (?11, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                server,
                change.channel_key,
                if body.is_some() { "edit" } else { "del" },
                change.ref_key.as_slice(),
                change.sent_at,
                change.at,
                change.by_cert,
                body,
                change.rev,
                quote_blob(&change.quote_keys),
                seq
            ],
        )?;
        tx.commit()?;
        Ok(Some(seq as u64))
    }

    /// A reaction record (FR-27.53): one per message, reactor and emoji. A newer state
    /// replaces the older record under a new sequence number; an older one, or the same state
    /// again, is dropped. On equal times "removed" wins (FR-27.36).
    fn write_reaction_change(
        &self,
        server: ServerId,
        change: &LoggedChange,
        emoji: &str,
        added: bool,
    ) -> Result<Option<u64>> {
        let tx = self.conn.unchecked_transaction()?;
        let same = "server_id = ?1 AND channel_key = ?2 AND ref_key = ?3
                    AND sent_at BETWEEN ?4 - ?5 AND ?4 + ?5 AND by_cert = ?6 AND emoji = ?7";
        let reaction = params![
            server,
            change.channel_key,
            change.ref_key.as_slice(),
            change.sent_at,
            SKEW_MS,
            change.by_cert,
            emoji
        ];
        let logged: Vec<(bool, UnixMillis)> = tx
            .prepare(&format!(
                "SELECT added, at FROM history_reaction_change WHERE {same}"
            ))?
            .query_map(reaction, |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let superseded = logged
            .iter()
            .any(|&(held, at)| held == added || at > change.at || (at == change.at && !held));
        if superseded {
            return Ok(None);
        }
        tx.execute(
            &format!("DELETE FROM history_reaction_change WHERE {same}"),
            reaction,
        )?;
        let seq: i64 = tx.query_row("SELECT next_seq FROM history_change_epoch", [], |row| {
            row.get(0)
        })?;
        tx.execute("UPDATE history_change_epoch SET next_seq = ?1", [seq + 1])?;
        tx.execute(
            "INSERT INTO history_reaction_change
                 (seq, server_id, channel_key, ref_key, sent_at, by_cert, emoji, added, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                seq,
                server,
                change.channel_key,
                change.ref_key.as_slice(),
                change.sent_at,
                change.by_cert,
                emoji,
                added,
                change.at
            ],
        )?;
        tx.commit()?;
        Ok(Some(seq as u64))
    }

    /// Erases every reaction of the channel message with the original reference `ref_key`
    /// sent at `sent_at` (within 5 s), and their records in the own change log: the message
    /// was deleted by its author, also where it is not held here (FR-27.49, FR-27.50).
    pub fn erase_channel_reactions(
        &self,
        server: ServerId,
        channel_key: &str,
        ref_key: &[u8; 16],
        sent_at: UnixMillis,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let message = params![server, channel_key, ref_key.as_slice(), sent_at, SKEW_MS];
        tx.execute(
            "DELETE FROM history_reaction_change
             WHERE server_id = ?1 AND channel_key = ?2 AND ref_key = ?3
               AND sent_at BETWEEN ?4 - ?5 AND ?4 + ?5",
            message,
        )?;
        tx.execute(
            "DELETE FROM chat_reaction
             WHERE server_id = ?1 AND conversation_kind = 'channel' AND conversation_key = ?2
               AND ref_key = ?3 AND sent_at BETWEEN ?4 - ?5 AND ?4 + ?5",
            message,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The edit record of the own change log for the channel message with the original
    /// reference key `ref_key` sent at `sent_at` (within 5 s): a copy of the original that
    /// arrives through history sync is stored in this edited form (spec 21 FR-21.30).
    pub fn logged_edit(
        &self,
        server: ServerId,
        channel_key: &str,
        ref_key: &[u8; 16],
        sent_at: UnixMillis,
    ) -> Result<Option<LoggedChange>> {
        Ok(self
            .conn
            .query_row(
                "SELECT seq, at, by_cert, body, rev, quote_keys FROM history_change
                 WHERE server_id = ?1 AND channel_key = ?2 AND ref_key = ?3 AND kind = 'edit'
                   AND body IS NOT NULL AND sent_at BETWEEN ?4 - ?5 AND ?4 + ?5
                 ORDER BY abs(sent_at - ?4) LIMIT 1",
                params![server, channel_key, ref_key.as_slice(), sent_at, SKEW_MS],
                |row| {
                    Ok(LoggedChange {
                        seq: row.get::<_, i64>(0)? as u64,
                        channel_key: channel_key.to_owned(),
                        kind: ChangeKind::Edit { body: row.get(3)? },
                        ref_key: *ref_key,
                        sent_at,
                        at: row.get(1)?,
                        by_cert: row.get(2)?,
                        rev: row.get(4)?,
                        quote_keys: quote_keys(row.get(5)?),
                    })
                },
            )
            .optional()?)
    }

    /// Forgets the deletion marker of a message that was only reported as deleted by someone
    /// other than its author, once the viewer showed it again (spec 21 FR-21.20). A marker the
    /// author confirmed stays.
    pub fn remove_unverified_tombstone(
        &self,
        server: ServerId,
        channel_key: &str,
        ref_key: &[u8; 16],
        sent_at: UnixMillis,
    ) -> Result<()> {
        self.conn.execute(
            "DELETE FROM history_tombstone
             WHERE server_id = ?1 AND channel_key = ?2 AND ref_key = ?3 AND verified = 0
               AND sent_at BETWEEN ?4 - ?5 AND ?4 + ?5",
            params![server, channel_key, ref_key.as_slice(), sent_at, SKEW_MS],
        )?;
        Ok(())
    }

    /// Up to `limit` records of the own change log of a channel from sequence number `from`
    /// on, oldest first, and whether more follow. Reaction records are listed only with
    /// `reactions` (FR-27.55).
    pub fn changes_from(
        &self,
        server: ServerId,
        channel_key: &str,
        from: u64,
        limit: u32,
        reactions: bool,
    ) -> Result<(Vec<LoggedChange>, bool)> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT seq, kind, ref_key, sent_at, at, by_cert, body, rev, quote_keys, NULL, NULL
             FROM history_change
             WHERE server_id = ?1 AND channel_key = ?2 AND seq >= ?3
             UNION ALL
             SELECT seq, 'react', ref_key, sent_at, at, by_cert, NULL, 0, NULL, emoji, added
             FROM history_reaction_change
             WHERE ?5 AND server_id = ?1 AND channel_key = ?2 AND seq >= ?3
             ORDER BY seq LIMIT ?4",
        )?;
        let mut rows = stmt
            .query_map(
                params![
                    server,
                    channel_key,
                    i64::try_from(from).unwrap_or(i64::MAX),
                    i64::from(limit) + 1,
                    reactions
                ],
                |row| {
                    let kind: String = row.get(1)?;
                    Ok(LoggedChange {
                        seq: row.get::<_, i64>(0)? as u64,
                        channel_key: channel_key.to_owned(),
                        kind: match kind.as_str() {
                            "edit" => ChangeKind::Edit {
                                body: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
                            },
                            "react" => ChangeKind::React {
                                emoji: row.get(9)?,
                                added: row.get(10)?,
                            },
                            _ => ChangeKind::Delete,
                        },
                        ref_key: key16(row.get(2)?)?,
                        sent_at: row.get(3)?,
                        at: row.get(4)?,
                        by_cert: row.get(5)?,
                        rev: row.get(7)?,
                        quote_keys: quote_keys(row.get(8)?),
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        Ok((rows, more))
    }

    /// Where the change log of the holder with `holder_cert` was read up to for a channel.
    pub fn sync_cursor(
        &self,
        server: ServerId,
        holder_cert: &str,
        channel_key: &str,
    ) -> Result<Option<SyncCursor>> {
        Ok(self
            .conn
            .query_row(
                "SELECT epoch, seq FROM history_sync_cursor
                 WHERE server_id = ?1 AND holder_cert_hash = ?2 AND channel_key = ?3",
                params![server, holder_cert, channel_key],
                |row| {
                    Ok(SyncCursor {
                        epoch: row.get::<_, i64>(0)? as u64,
                        seq: row.get::<_, i64>(1)? as u64,
                    })
                },
            )
            .optional()?)
    }

    pub fn set_sync_cursor(
        &self,
        server: ServerId,
        holder_cert: &str,
        channel_key: &str,
        cursor: SyncCursor,
        now: UnixMillis,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO history_sync_cursor
                 (server_id, holder_cert_hash, channel_key, epoch, seq, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (server_id, holder_cert_hash, channel_key)
             DO UPDATE SET epoch = ?4, seq = ?5, updated_at = ?6",
            params![
                server,
                holder_cert,
                channel_key,
                cursor.epoch as i64,
                i64::try_from(cursor.seq).unwrap_or(i64::MAX),
                now
            ],
        )?;
        Ok(())
    }

    /// Drops change records and cursors older than 90 days, and deletion markers of messages
    /// the automatic deletion window has passed (`cutoff`; `None` keeps history without
    /// limit). A reaction record "added" stays as long as its message may be kept, a
    /// "removed" one 90 days (FR-27.53).
    pub fn prune_sync_changes(&self, now: UnixMillis, cutoff: Option<UnixMillis>) -> Result<()> {
        let old = now.saturating_sub(CHANGE_LOG_KEEP_MS);
        self.conn
            .execute("DELETE FROM history_change WHERE at < ?1", [old])?;
        self.conn.execute(
            "DELETE FROM history_reaction_change
             WHERE (added = 0 AND at < ?1) OR sent_at < ?2",
            params![old, cutoff],
        )?;
        self.conn.execute(
            "DELETE FROM history_sync_cursor WHERE updated_at < ?1",
            [old],
        )?;
        if let Some(cutoff) = cutoff {
            self.conn
                .execute("DELETE FROM history_tombstone WHERE sent_at < ?1", [cutoff])?;
        }
        Ok(())
    }

    /// "Clear history" of a channel (`Some`), a server or everything also forgets the
    /// deletion markers there (spec 16 section 7) and the reaction records of the own change
    /// log, whose messages are gone (FR-27.62).
    pub(crate) fn clear_tombstones(
        &self,
        server: Option<ServerId>,
        channel_key: Option<&str>,
    ) -> Result<()> {
        for table in ["history_tombstone", "history_reaction_change"] {
            self.conn.execute(
                &format!(
                    "DELETE FROM {table}
                     WHERE (?1 IS NULL OR server_id = ?1) AND (?2 IS NULL OR channel_key = ?2)"
                ),
                params![server, channel_key],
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

    fn store() -> (tempfile::TempDir, Store, ServerId) {
        let (dir, store) = temp_store();
        let server = store
            .add_server(&NewServer {
                label: "Test".into(),
                address: "localhost".into(),
                port: 64738,
                username: "Tester".into(),
                save_history: true,
                identity_id: None,
            })
            .expect("server")
            .id;
        (dir, store, server)
    }

    fn tombstone(sent_at: UnixMillis, verified: bool) -> Tombstone {
        Tombstone {
            channel_key: "Lobby".into(),
            ref_key: [3; 16],
            sent_at,
            deleted_at: sent_at + 100,
            quote_keys: vec![[9; 16]],
            verified,
        }
    }

    fn change(kind: ChangeKind, at: UnixMillis) -> LoggedChange {
        LoggedChange {
            seq: 0,
            channel_key: "Lobby".into(),
            kind,
            ref_key: [5; 16],
            sent_at: 1_000,
            at,
            by_cert: "ab".into(),
            rev: 1,
            quote_keys: vec![[1; 16]],
        }
    }

    #[test]
    fn a_tombstone_covers_its_message_within_five_seconds() {
        let (_dir, store, server) = store();
        store
            .add_tombstone(server, &tombstone(10_000, false))
            .expect("add");
        store
            .add_tombstone(server, &tombstone(12_000, true))
            .expect("same");
        assert!(
            store
                .is_tombstoned(server, "Lobby", &[3; 16], 14_900)
                .expect("q")
        );
        assert!(
            !store
                .is_tombstoned(server, "Lobby", &[3; 16], 15_100)
                .expect("q")
        );
        assert!(
            !store
                .is_tombstoned(server, "Raid", &[3; 16], 10_000)
                .expect("q")
        );
        assert_eq!(
            store
                .tombstones_between(server, "Lobby", 0, 20_000)
                .expect("list"),
            vec![([3; 16], 10_000)]
        );
        let verified: bool = store
            .conn
            .query_row("SELECT verified FROM history_tombstone", [], |r| r.get(0))
            .expect("row");
        assert!(verified, "the author-verified deletion wins");
    }

    #[test]
    fn clearing_and_the_deletion_window_remove_tombstones() {
        let (_dir, store, server) = store();
        store
            .add_tombstone(server, &tombstone(10_000, true))
            .expect("add");
        store
            .prune_sync_changes(20_000, Some(5_000))
            .expect("prune");
        assert!(
            store
                .is_tombstoned(server, "Lobby", &[3; 16], 10_000)
                .expect("q")
        );
        store
            .prune_sync_changes(20_000, Some(11_000))
            .expect("prune");
        assert!(
            !store
                .is_tombstoned(server, "Lobby", &[3; 16], 10_000)
                .expect("q")
        );
        store
            .add_tombstone(server, &tombstone(10_000, true))
            .expect("add");
        store
            .clear_conversation_history(
                server,
                &crate::Conversation::Channel("Lobby".into()),
                30_000,
            )
            .expect("clear");
        assert!(
            !store
                .is_tombstoned(server, "Lobby", &[3; 16], 10_000)
                .expect("q")
        );
    }

    #[test]
    fn the_log_keeps_the_newest_edit_and_lists_from_a_sequence_number() {
        let (_dir, store, server) = store();
        let first = store
            .log_change(
                server,
                &change(ChangeKind::Edit { body: "v1".into() }, 2_000),
            )
            .expect("log");
        let second = store
            .log_change(
                server,
                &change(ChangeKind::Edit { body: "v2".into() }, 3_000),
            )
            .expect("log");
        assert!(first < second);
        let (all, more) = store
            .changes_from(server, "Lobby", 0, 10, false)
            .expect("list");
        assert!(!more);
        assert_eq!(
            all.iter().map(|c| c.kind.clone()).collect::<Vec<_>>(),
            [ChangeKind::Edit { body: "v2".into() }]
        );
        assert_eq!(all[0].quote_keys, vec![[1; 16]]);
        // An older edit coming in late does not replace the newer one.
        assert_eq!(
            store
                .log_change(
                    server,
                    &change(ChangeKind::Edit { body: "v0".into() }, 1_000),
                )
                .expect("log"),
            None
        );
        let other = LoggedChange {
            ref_key: [9; 16],
            ..change(ChangeKind::Edit { body: "x".into() }, 2_500)
        };
        store.log_change(server, &other).expect("log");
        let (rest, more) = store
            .changes_from(server, "Lobby", second.expect("seq") + 1, 10, false)
            .expect("q");
        assert_eq!((rest.len(), more), (1, false));
        let (one, more) = store.changes_from(server, "Lobby", 0, 1, false).expect("q");
        assert_eq!((one.len(), more), (1, true));
        store
            .prune_sync_changes(3_000 + CHANGE_LOG_KEEP_MS, None)
            .expect("prune");
        assert_eq!(
            store
                .changes_from(server, "Lobby", 0, 10, false)
                .expect("q")
                .0
                .len(),
            1
        );
    }

    #[test]
    fn a_deletion_replaces_the_edit_record_and_is_logged_once() {
        let (_dir, store, server) = store();
        store
            .log_change(
                server,
                &change(
                    ChangeKind::Edit {
                        body: "secret".into(),
                    },
                    2_000,
                ),
            )
            .expect("log");
        let deletion = store
            .log_change(server, &change(ChangeKind::Delete, 4_000))
            .expect("log");
        assert!(deletion.is_some());
        assert_eq!(
            store
                .log_change(server, &change(ChangeKind::Delete, 5_000))
                .expect("again"),
            None
        );
        assert_eq!(
            store
                .log_change(
                    server,
                    &change(
                        ChangeKind::Edit {
                            body: "later".into()
                        },
                        6_000
                    ),
                )
                .expect("edit after deletion"),
            None
        );
        let (all, _) = store
            .changes_from(server, "Lobby", 0, 10, false)
            .expect("list");
        assert_eq!(
            all.iter().map(|c| c.kind.clone()).collect::<Vec<_>>(),
            [ChangeKind::Delete]
        );
        assert_eq!(
            store
                .logged_edit(server, "Lobby", &all[0].ref_key, all[0].sent_at)
                .expect("q"),
            None
        );
    }

    #[test]
    fn the_logged_edit_of_a_message_is_found_by_its_original_reference() {
        let (_dir, store, server) = store();
        let logged = change(ChangeKind::Edit { body: "v2".into() }, 2_000);
        store.log_change(server, &logged).expect("log");
        let found = store
            .logged_edit(server, "Lobby", &logged.ref_key, logged.sent_at + 3_000)
            .expect("q")
            .expect("found");
        assert_eq!(found.kind, ChangeKind::Edit { body: "v2".into() });
        assert_eq!(found.by_cert, logged.by_cert);
        assert_eq!(
            store
                .logged_edit(server, "Lobby", &logged.ref_key, logged.sent_at + 9_000)
                .expect("q"),
            None
        );
        assert_eq!(
            store
                .logged_edit(server, "Raid", &logged.ref_key, logged.sent_at)
                .expect("q"),
            None
        );
    }

    #[test]
    fn showing_a_hidden_message_forgets_only_an_unverified_marker() {
        let (_dir, store, server) = store();
        let mut marker = tombstone(10_000, false);
        store.add_tombstone(server, &marker).expect("add");
        store
            .remove_unverified_tombstone(server, "Lobby", &marker.ref_key, 10_002)
            .expect("remove");
        assert!(
            !store
                .is_tombstoned(server, "Lobby", &marker.ref_key, 10_000)
                .expect("q")
        );
        marker.verified = true;
        store.add_tombstone(server, &marker).expect("add");
        store
            .remove_unverified_tombstone(server, "Lobby", &marker.ref_key, 10_000)
            .expect("remove");
        assert!(
            store
                .is_tombstoned(server, "Lobby", &marker.ref_key, 10_000)
                .expect("q")
        );
    }

    #[test]
    fn the_epoch_is_created_once_and_cursors_are_kept_per_holder_and_channel() {
        let (_dir, store, server) = store();
        let epoch = store.change_log_epoch().expect("epoch");
        assert_ne!(epoch, 0);
        assert_eq!(store.change_log_epoch().expect("again"), epoch);
        assert_eq!(
            store.sync_cursor(server, "aa", "Lobby").expect("none"),
            None
        );
        let cursor = SyncCursor { epoch: 7, seq: 12 };
        store
            .set_sync_cursor(server, "aa", "Lobby", cursor, 100)
            .expect("set");
        assert_eq!(
            store.sync_cursor(server, "aa", "Lobby").expect("q"),
            Some(cursor)
        );
        assert_eq!(store.sync_cursor(server, "bb", "Lobby").expect("q"), None);
    }

    fn react(emoji: &str, added: bool, at: UnixMillis) -> LoggedChange {
        LoggedChange {
            rev: 0,
            quote_keys: Vec::new(),
            ..change(
                ChangeKind::React {
                    emoji: emoji.into(),
                    added,
                },
                at,
            )
        }
    }

    fn kinds(store: &Store, server: ServerId, reactions: bool) -> Vec<(u64, ChangeKind)> {
        store
            .changes_from(server, "Lobby", 0, 10, reactions)
            .expect("list")
            .0
            .into_iter()
            .map(|c| (c.seq, c.kind))
            .collect()
    }

    #[test]
    fn reaction_records_share_the_sequence_and_are_listed_only_on_request() {
        let (_dir, store, server) = store();
        let edit = store
            .log_change(
                server,
                &change(ChangeKind::Edit { body: "v2".into() }, 2_000),
            )
            .expect("edit")
            .expect("seq");
        let added = store
            .log_change(server, &react("👍", true, 3_000))
            .expect("react")
            .expect("seq");
        assert_eq!(added, edit + 1);
        let listed = kinds(&store, server, true);
        assert_eq!(listed.len(), 2);
        assert_eq!(
            listed[1],
            (
                added,
                ChangeKind::React {
                    emoji: "👍".into(),
                    added: true
                }
            )
        );
        let (records, _) = store
            .changes_from(server, "Lobby", added, 10, true)
            .expect("list");
        assert_eq!((records[0].rev, records[0].quote_keys.len()), (0, 0));
        assert_eq!(kinds(&store, server, false).len(), 1);
    }

    #[test]
    fn a_newer_reaction_state_replaces_the_record_under_a_new_number() {
        let (_dir, store, server) = store();
        store
            .log_change(server, &react("👍", true, 3_000))
            .expect("react");
        assert_eq!(
            store
                .log_change(server, &react("👍", true, 4_000))
                .expect("same state"),
            None
        );
        assert_eq!(
            store
                .log_change(server, &react("👍", false, 2_000))
                .expect("older"),
            None
        );
        let removed = store
            .log_change(server, &react("👍", false, 3_000))
            .expect("removed on a tie")
            .expect("seq");
        assert_eq!(
            kinds(&store, server, true),
            [(
                removed,
                ChangeKind::React {
                    emoji: "👍".into(),
                    added: false
                }
            )]
        );
        assert_eq!(
            store
                .log_change(server, &react("👍", true, 3_000))
                .expect("added on a tie"),
            None
        );
        store
            .log_change(server, &react("🎉", true, 3_000))
            .expect("other emoji");
        assert_eq!(kinds(&store, server, true).len(), 2);
    }

    #[test]
    fn reaction_records_go_with_their_message_and_removed_ones_after_90_days() {
        let (_dir, store, server) = store();
        store
            .log_change(server, &react("👍", true, 3_000))
            .expect("react");
        store
            .log_change(server, &react("🎉", false, 3_000))
            .expect("react");
        store
            .prune_sync_changes(3_001 + CHANGE_LOG_KEEP_MS, None)
            .expect("prune");
        assert_eq!(
            kinds(&store, server, true)
                .into_iter()
                .map(|(_, k)| k)
                .collect::<Vec<_>>(),
            [ChangeKind::React {
                emoji: "👍".into(),
                added: true
            }]
        );
        store.prune_sync_changes(4_000, Some(1_001)).expect("prune");
        assert!(kinds(&store, server, true).is_empty());
        store
            .log_change(server, &react("👍", true, 3_000))
            .expect("react");
        store
            .erase_channel_reactions(server, "Lobby", &[5; 16], 4_000)
            .expect("erase");
        assert!(kinds(&store, server, true).is_empty());
        store
            .log_change(server, &react("👍", true, 3_000))
            .expect("react");
        store
            .clear_conversation_history(server, &crate::Conversation::Channel("Lobby".into()), 5)
            .expect("clear");
        assert!(kinds(&store, server, true).is_empty());
    }
}
