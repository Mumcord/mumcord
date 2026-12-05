//! Edited and deleted chat messages (spec 21, section 7): the state a change leaves on a
//! message, finding the message a change names, the two writes that carry a change out, and
//! own changes that could not be sent yet.
//!
//! A change names its message by the reference key of the text **as originally sent**
//! (FR-21.12). After an edit `ref_key` is the key of the new text and `orig_ref_key` keeps the
//! original one, so changes are matched against `COALESCE(orig_ref_key, ref_key)`.

use std::collections::HashMap;

use rusqlite::{OptionalExtension, Row, params};

use crate::db::{Store, UnixMillis};
use crate::error::Result;
use crate::history::{ChatMessage, Conversation, NewChatMessage, message_from_row};
use crate::servers::ServerId;

/// Bytes of a reference key and of a quote key.
const KEY_LEN: usize = 16;
/// Quote keys kept per message (FR-21.40); the oldest go first.
pub const MAX_QUOTE_KEYS: usize = 8;

/// The columns of [`StoredMessage`], in the order [`stored_from_row`] reads them.
const STORED_COLUMNS: &str = "m.id, m.conversation_kind, m.conversation_key, m.sender_name,
    m.sender_cert_hash, m.sent_at, m.body, m.server_id, m.ref_key, m.orig_ref_key,
    m.synced_from IS NOT NULL, m.edited_at, m.deleted_at, m.edit_rev, m.quote_keys,
    p.kind, p.new_body, p.rev, p.created_at, p.quote_key, p.last_error, m.change_state,
    m.change_reporter";

/// What an own change that was not sent yet does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingKind {
    Edit,
    Delete,
}

/// An own change that could not be sent yet (FR-21.33). A pending edit leaves the message's
/// stored text alone until it was sent; a pending deletion has erased it already.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingChange {
    pub message_id: i64,
    pub kind: PendingKind,
    /// The new text of an edit; `None` for a deletion.
    pub new_body: Option<String>,
    /// The revision the change is sent with.
    pub rev: u32,
    pub created_at: UnixMillis,
    /// Quote key of the text an edit replaces (FR-21.40), added to the message once the edit
    /// was sent.
    pub quote_key: Option<[u8; KEY_LEN]>,
    /// Why the server refused the change; `None` while it only waits for the connection.
    pub last_error: Option<String>,
}

/// What a change someone other than the author passed on did to a message (spec 21 FR-21.19).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportedKind {
    /// A passed-on deletion hid the message: `deleted_at` is set, the text stays stored until
    /// the author's client confirms, and the viewer can show it again (FR-21.20).
    Deletion,
    /// A passed-on edit marked the message as edited; the original text stays (FR-21.19).
    Edit,
}

/// A change passed on by a holder that is not the author, and not confirmed by the author yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reported {
    pub kind: ReportedKind,
    /// Display name of the holder that passed it on.
    pub by: String,
}

/// `chat_message.change_state` of a hidden message.
const STATE_HIDDEN: i64 = 1;
/// `chat_message.change_state` of a message marked as edited second-hand.
const STATE_MARKED: i64 = 2;

fn reported_from(state: i64, by: Option<String>) -> Option<Reported> {
    let kind = match state {
        STATE_HIDDEN => ReportedKind::Deletion,
        STATE_MARKED => ReportedKind::Edit,
        _ => return None,
    };
    Some(Reported {
        kind,
        by: by.unwrap_or_default(),
    })
}

/// Of an edited message: the reference key of its original text, when it was last edited and
/// the revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditOrigin {
    pub original: [u8; KEY_LEN],
    pub edited_at: UnixMillis,
    pub rev: u32,
}

/// What changes left on a message.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChangeState {
    /// When the stored text was last edited.
    pub edited_at: Option<UnixMillis>,
    /// When the message was deleted; its body is empty then and the row is the placeholder.
    pub deleted_at: Option<UnixMillis>,
    /// Highest applied revision; 0 for a message that was never edited.
    pub edit_rev: u32,
    /// Quote keys of earlier versions, oldest first, at most [`MAX_QUOTE_KEYS`].
    pub quote_keys: Vec<[u8; KEY_LEN]>,
    pub pending: Option<PendingChange>,
    /// A change passed on second-hand that the author has not confirmed yet.
    pub reported: Option<Reported>,
}

impl ChangeState {
    /// Whether the message is hidden on a passed-on deletion: it shows as deleted, but its
    /// text is still stored and a change of its author still applies (FR-21.19, FR-21.20).
    pub fn is_hidden(&self) -> bool {
        self.reported
            .as_ref()
            .is_some_and(|r| r.kind == ReportedKind::Deletion)
    }

    /// Whether the message is deleted for good: erased, not merely hidden.
    pub fn is_erased(&self) -> bool {
        self.deleted_at.is_some() && !self.is_hidden()
    }
}

/// A stored message with everything a change needs to know about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredMessage {
    pub server_id: ServerId,
    pub message: ChatMessage,
    /// Reference key of the stored text; `None` for a deleted message and for a row the
    /// background fill has not reached yet.
    pub ref_key: Option<[u8; KEY_LEN]>,
    /// Reference key of the text as originally sent, once the message was edited or deleted.
    pub orig_ref_key: Option<[u8; KEY_LEN]>,
    /// Whether the message came from another person's history.
    pub synced: bool,
    pub change: ChangeState,
}

impl StoredMessage {
    /// The key a change names this message with (FR-21.12).
    pub fn original_ref_key(&self) -> Option<[u8; KEY_LEN]> {
        self.orig_ref_key.or(self.ref_key)
    }
}

fn key_from(bytes: Option<Vec<u8>>) -> Option<[u8; KEY_LEN]> {
    bytes.and_then(|b| b.try_into().ok())
}

fn keys_from(bytes: Option<Vec<u8>>) -> Vec<[u8; KEY_LEN]> {
    bytes.unwrap_or_default().as_chunks::<KEY_LEN>().0.to_vec()
}

/// `existing` plus the keys of `added` it does not hold yet, cut to the newest
/// [`MAX_QUOTE_KEYS`]; `None` when there are none, so an unchanged message keeps `NULL`.
fn merged_keys(existing: &[[u8; KEY_LEN]], added: &[[u8; KEY_LEN]]) -> Option<Vec<u8>> {
    let mut keys = existing.to_vec();
    for key in added {
        if !keys.contains(key) {
            keys.push(*key);
        }
    }
    let skip = keys.len().saturating_sub(MAX_QUOTE_KEYS);
    let kept = &keys[skip..];
    (!kept.is_empty()).then(|| kept.concat())
}

fn kind_from(kind: &str) -> rusqlite::Result<PendingKind> {
    match kind {
        "edit" => Ok(PendingKind::Edit),
        "delete" => Ok(PendingKind::Delete),
        other => Err(rusqlite::Error::InvalidColumnType(
            0,
            format!("pending change kind = {other}"),
            rusqlite::types::Type::Text,
        )),
    }
}

fn kind_name(kind: PendingKind) -> &'static str {
    match kind {
        PendingKind::Edit => "edit",
        PendingKind::Delete => "delete",
    }
}

/// Reads the change columns that start at `at`: the four of the message, then the six of its
/// pending change (all `NULL` without one), then the two of a change passed on second-hand.
fn change_from_row(row: &Row<'_>, id: i64, at: usize) -> rusqlite::Result<ChangeState> {
    let pending = match row.get::<_, Option<String>>(at + 4)? {
        None => None,
        Some(kind) => Some(PendingChange {
            message_id: id,
            kind: kind_from(&kind)?,
            new_body: row.get(at + 5)?,
            rev: row.get(at + 6)?,
            created_at: row.get(at + 7)?,
            quote_key: key_from(row.get(at + 8)?),
            last_error: row.get(at + 9)?,
        }),
    };
    Ok(ChangeState {
        edited_at: row.get(at)?,
        deleted_at: row.get(at + 1)?,
        edit_rev: row.get(at + 2)?,
        quote_keys: keys_from(row.get(at + 3)?),
        pending,
        reported: reported_from(row.get(at + 10)?, row.get(at + 11)?),
    })
}

fn stored_from_row(row: &Row<'_>) -> rusqlite::Result<StoredMessage> {
    let message = message_from_row(row)?;
    let change = change_from_row(row, message.id, 11)?;
    Ok(StoredMessage {
        server_id: row.get(7)?,
        ref_key: key_from(row.get(8)?),
        orig_ref_key: key_from(row.get(9)?),
        synced: row.get(10)?,
        message,
        change,
    })
}

impl Store {
    /// The stored message `id` as seen from `server`, for a change: a message of that server,
    /// or one of a private chat with a friend, which is shown on every server (FR-1.65).
    pub fn message_for_change(&self, server: ServerId, id: i64) -> Result<Option<StoredMessage>> {
        self.flush_pending()?;
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {STORED_COLUMNS}
                     FROM chat_message m
                     LEFT JOIN chat_pending_change p ON p.message_id = m.id
                     WHERE m.id = ?2
                       AND (m.server_id = ?1
                            OR (m.conversation_kind = 'private'
                                AND m.conversation_key IN (SELECT cert_hash FROM friend)))"
                ),
                params![server, id],
                stored_from_row,
            )
            .optional()?)
    }

    /// The change state of the given messages; messages no change ever touched are absent.
    pub fn change_states(&self, message_ids: &[i64]) -> Result<HashMap<i64, ChangeState>> {
        self.flush_pending()?;
        let mut stmt = self.conn.prepare(
            "SELECT m.edited_at, m.deleted_at, m.edit_rev, m.quote_keys,
                    p.kind, p.new_body, p.rev, p.created_at, p.quote_key, p.last_error,
                    m.change_state, m.change_reporter
             FROM chat_message m
             LEFT JOIN chat_pending_change p ON p.message_id = m.id
             WHERE m.id = ?1
               AND (m.edited_at IS NOT NULL OR m.deleted_at IS NOT NULL
                    OR m.quote_keys IS NOT NULL OR p.message_id IS NOT NULL
                    OR m.change_state <> 0)",
        )?;
        let mut found = HashMap::new();
        for &id in message_ids {
            let state = stmt
                .query_row([id], |row| change_from_row(row, id, 0))
                .optional()?;
            if let Some(state) = state {
                found.insert(id, state);
            }
        }
        Ok(found)
    }

    /// The messages of a conversation whose text as originally sent has the reference key
    /// `key` and that were sent in `[from, to)`, oldest first (FR-21.13): the candidates a
    /// change may mean. Deleted messages are among them, so a repeated change is recognised.
    /// Rows the background fill has not reached yet get their key first.
    pub fn messages_by_original_ref(
        &self,
        server: ServerId,
        conversation: &Conversation,
        key: &[u8; KEY_LEN],
        from: UnixMillis,
        to: UnixMillis,
    ) -> Result<Vec<StoredMessage>> {
        self.flush_pending()?;
        self.fill_ref_keys_between(server, conversation, from, to)?;
        let (kind, conversation_key) = conversation.parts();
        let scope = self.history_scope(server, conversation)?;
        // The time range is a few seconds wide, so the conversation's time index narrows the
        // search to a handful of rows before the keys are compared.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {STORED_COLUMNS}
             FROM chat_message m
             LEFT JOIN chat_pending_change p ON p.message_id = m.id
             WHERE (?1 IS NULL OR m.server_id = ?1) AND m.conversation_kind = ?2
               AND m.conversation_key = ?3 AND m.sent_at >= ?5 AND m.sent_at < ?6
               AND COALESCE(m.orig_ref_key, m.ref_key) = ?4
             ORDER BY m.sent_at, m.id"
        ))?;
        let rows = stmt.query_map(
            params![scope, kind, conversation_key, key.as_slice(), from, to],
            stored_from_row,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The private messages written with the certificate `author_cert_hash` whose text as
    /// originally sent has the reference key `key` and that were sent in `[from, to)`, oldest
    /// first, in whichever private chat they are: the candidates for a change the author made
    /// on another device (FR-21.23), which does not say who the partner is. Only rows that
    /// already have their key are found; the background fill gives old rows theirs.
    pub fn private_messages_by_original_ref(
        &self,
        server: ServerId,
        author_cert_hash: &str,
        key: &[u8; KEY_LEN],
        from: UnixMillis,
        to: UnixMillis,
    ) -> Result<Vec<StoredMessage>> {
        self.flush_pending()?;
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {STORED_COLUMNS}
             FROM chat_message m
             LEFT JOIN chat_pending_change p ON p.message_id = m.id
             WHERE m.conversation_kind = 'private' AND m.sender_cert_hash = ?2
               AND m.sent_at >= ?4 AND m.sent_at < ?5
               AND COALESCE(m.orig_ref_key, m.ref_key) = ?3
               AND (m.server_id = ?1
                    OR m.conversation_key IN (SELECT cert_hash FROM friend))
             ORDER BY m.sent_at, m.id"
        ))?;
        let rows = stmt.query_map(
            params![server, author_cert_hash, key.as_slice(), from, to],
            stored_from_row,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// How many messages of a conversation were received from other people at or after the
    /// message `id` sent at `sent_at`, that message included: not deleted, not synced and not
    /// written with the certificate `own_cert_hash`. A message counts as unread when this is
    /// at most the conversation's unread count (FR-21.41).
    pub fn received_messages_from(
        &self,
        server: ServerId,
        conversation: &Conversation,
        own_cert_hash: Option<&str>,
        sent_at: UnixMillis,
        id: i64,
    ) -> Result<u64> {
        self.flush_pending()?;
        let (kind, key) = conversation.parts();
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM chat_message
             WHERE server_id = ?1 AND conversation_kind = ?2 AND conversation_key = ?3
               AND deleted_at IS NULL AND synced_from IS NULL
               AND (?4 IS NULL OR sender_cert_hash IS NOT ?4)
               AND (sent_at > ?5 OR (sent_at = ?5 AND id >= ?6))",
            params![server, kind, key, own_cert_hash, sent_at, id],
            |row| row.get(0),
        )?;
        Ok(count.unsigned_abs())
    }

    /// The reference key of the text `message` holds now, also when the row has none yet.
    fn current_ref_key(&self, stored: &StoredMessage) -> Option<[u8; KEY_LEN]> {
        stored.ref_key.or_else(|| {
            self.ref_key_of(&NewChatMessage {
                conversation: stored.message.conversation.clone(),
                sender_name: stored.message.sender_name.clone(),
                sender_cert_hash: stored.message.sender_cert_hash.clone(),
                sent_at: stored.message.sent_at,
                body: stored.message.body.clone(),
            })
        })
    }

    fn stored_by_id(&self, id: i64) -> Result<Option<StoredMessage>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {STORED_COLUMNS}
                     FROM chat_message m
                     LEFT JOIN chat_pending_change p ON p.message_id = m.id
                     WHERE m.id = ?1"
                ),
                [id],
                stored_from_row,
            )
            .optional()?)
    }

    /// Carries out an edit (FR-21.39): the text is replaced and no earlier version is kept.
    /// `body` must already be sanitized HTML. The reference key follows the new text while
    /// the key of the original stays in `orig_ref_key`; `quote_keys` are the quote keys of
    /// earlier versions to remember. Preview dismissals of links the new text no longer has
    /// are dropped (FR-21.43), and so is a pending change of the message, which this edit
    /// settles. An edit also ends a state a change passed on second-hand left (a hidden
    /// message shows again, an edit mark goes): it carries the newest text. Returns false for
    /// an unknown or deleted message.
    pub fn apply_message_edit(
        &self,
        id: i64,
        body: &str,
        edited_at: UnixMillis,
        rev: u32,
        quote_keys: &[[u8; KEY_LEN]],
    ) -> Result<bool> {
        self.flush_pending()?;
        let Some(stored) = self.stored_by_id(id)? else {
            return Ok(false);
        };
        if stored.change.is_erased() {
            return Ok(false);
        }
        let original = stored
            .orig_ref_key
            .or_else(|| self.current_ref_key(&stored));
        let new_key = self.ref_key_of(&NewChatMessage {
            conversation: stored.message.conversation.clone(),
            sender_name: stored.message.sender_name.clone(),
            sender_cert_hash: stored.message.sender_cert_hash.clone(),
            sent_at: stored.message.sent_at,
            body: body.to_owned(),
        });
        let gone_links: Vec<String> = self
            .dismissed_previews(&[id])?
            .remove(&id)
            .unwrap_or_default()
            .into_iter()
            // The body holds links HTML-escaped; a dismissal names them as the UI saw them.
            .filter(|url| {
                !body.contains(url.as_str()) && !body.contains(&url.replace('&', "&amp;"))
            })
            .collect();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE chat_message
             SET body = ?2, ref_key = ?3, orig_ref_key = ?4, edited_at = ?5, edit_rev = ?6,
                 quote_keys = ?7, deleted_at = NULL, change_state = 0, change_reporter = NULL
             WHERE id = ?1",
            params![
                id,
                body,
                new_key.as_ref().map(<[u8; KEY_LEN]>::as_slice),
                original.as_ref().map(<[u8; KEY_LEN]>::as_slice),
                edited_at,
                rev,
                merged_keys(&stored.change.quote_keys, quote_keys),
            ],
        )?;
        // The update dropped the old search entry (trigger of v36), so search follows the
        // new text only (spec 21 FR-21.42).
        self.index_message(&tx, id, body)?;
        tx.execute(
            "DELETE FROM chat_pending_change WHERE message_id = ?1",
            [id],
        )?;
        for url in &gone_links {
            tx.execute(
                "DELETE FROM dismissed_preview WHERE message_id = ?1 AND url = ?2",
                params![id, url],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Carries out a deletion (FR-21.38): empties the text and removes the rows that depend on
    /// it (dismissed previews, the file card, a pending change) in one transaction. The row
    /// stays as the placeholder with its author and time, and keeps the reference key of the
    /// original so a repeated change still finds it. Unlike new messages this is written at
    /// once, with the freed bytes overwritten and the write-ahead log emptied, so the text
    /// does not linger in the database files. A message hidden on a passed-on deletion is
    /// erased now. Returns false for an unknown or already deleted message.
    pub fn apply_message_deletion(
        &self,
        id: i64,
        deleted_at: UnixMillis,
        quote_keys: &[[u8; KEY_LEN]],
    ) -> Result<bool> {
        self.flush_pending()?;
        let Some(stored) = self.stored_by_id(id)? else {
            return Ok(false);
        };
        if stored.change.is_erased() {
            return Ok(false);
        }
        let original = stored
            .orig_ref_key
            .or_else(|| self.current_ref_key(&stored));
        self.conn.pragma_update(None, "secure_delete", true)?;
        let written = self.write_deletion(
            id,
            deleted_at,
            original,
            merged_keys(&stored.change.quote_keys, quote_keys),
        );
        self.conn.pragma_update(None, "secure_delete", false)?;
        written?;
        // The old text is still in the write-ahead log until that is folded into the database.
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(true)
    }

    fn write_deletion(
        &self,
        id: i64,
        deleted_at: UnixMillis,
        original: Option<[u8; KEY_LEN]>,
        quote_keys: Option<Vec<u8>>,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        crate::reactions::erase_message_reactions(&tx, id)?;
        tx.execute(
            "UPDATE chat_message
             SET body = '', ref_key = NULL, orig_ref_key = ?2, deleted_at = ?3, quote_keys = ?4,
                 change_state = 0, change_reporter = NULL
             WHERE id = ?1",
            params![
                id,
                original.as_ref().map(<[u8; KEY_LEN]>::as_slice),
                deleted_at,
                quote_keys,
            ],
        )?;
        tx.execute("DELETE FROM dismissed_preview WHERE message_id = ?1", [id])?;
        tx.execute("DELETE FROM file_card WHERE message_id = ?1", [id])?;
        tx.execute(
            "DELETE FROM chat_pending_change WHERE message_id = ?1",
            [id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Remembers an own change that could not be sent yet. A newer change replaces a pending
    /// one (FR-21.36): an edit replaces a pending edit, a deletion replaces a pending edit or
    /// deletion. The quote key of a replaced edit is kept, because it belongs to the text
    /// other people still see. Returns false when nothing was stored: the message is unknown,
    /// or an edit meets a pending deletion, which is final.
    pub fn set_pending_change(&self, change: &PendingChange) -> Result<bool> {
        self.flush_pending()?;
        let changed = self.conn.execute(
            // An upsert, not `INSERT OR REPLACE`: replacing deletes the row and would lose
            // columns a newer Mumcord added (issue #521).
            "INSERT INTO chat_pending_change
                 (message_id, kind, new_body, rev, created_at, quote_key, last_error)
             SELECT id, ?2, ?3, ?4, ?5, ?6, ?7 FROM chat_message WHERE id = ?1
             ON CONFLICT (message_id) DO UPDATE SET
                 kind = excluded.kind, new_body = excluded.new_body, rev = excluded.rev,
                 created_at = excluded.created_at,
                 quote_key = COALESCE(chat_pending_change.quote_key, excluded.quote_key),
                 last_error = excluded.last_error
             WHERE NOT (chat_pending_change.kind = 'delete' AND excluded.kind = 'edit')",
            params![
                change.message_id,
                kind_name(change.kind),
                change.new_body,
                change.rev,
                change.created_at,
                change.quote_key.as_ref().map(<[u8; KEY_LEN]>::as_slice),
                change.last_error,
            ],
        )?;
        Ok(changed == 1)
    }

    /// The pending changes of the messages stored for `server`, oldest first: the order they
    /// are sent in once the connection is back (FR-21.34).
    pub fn pending_changes(&self, server: ServerId) -> Result<Vec<PendingChange>> {
        self.flush_pending()?;
        let mut stmt = self.conn.prepare(
            "SELECT p.message_id, p.kind, p.new_body, p.rev, p.created_at, p.quote_key,
                    p.last_error
             FROM chat_pending_change p
             JOIN chat_message m ON m.id = p.message_id
             WHERE m.server_id = ?1
             ORDER BY p.created_at, p.message_id",
        )?;
        let rows = stmt.query_map([server], |row| {
            Ok(PendingChange {
                message_id: row.get(0)?,
                kind: kind_from(&row.get::<_, String>(1)?)?,
                new_body: row.get(2)?,
                rev: row.get(3)?,
                created_at: row.get(4)?,
                quote_key: key_from(row.get(5)?),
                last_error: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Drops the pending change of a message; returns whether there was one.
    pub fn remove_pending_change(&self, message_id: i64) -> Result<bool> {
        let removed = self.conn.execute(
            "DELETE FROM chat_pending_change WHERE message_id = ?1",
            [message_id],
        )?;
        Ok(removed == 1)
    }

    /// Hides a message on a deletion that a holder other than the author passed on (spec 21
    /// FR-21.19): it shows as deleted from `at` on and leaves the search index, but its text
    /// stays stored, so the author's client can still confirm the deletion and the viewer can
    /// show it again (FR-21.20). `reporter` is the holder's display name. Returns false for an
    /// unknown or already deleted message.
    pub fn hide_message(&self, id: i64, at: UnixMillis, reporter: &str) -> Result<bool> {
        self.flush_pending()?;
        let tx = self.conn.unchecked_transaction()?;
        let changed = tx.execute(
            "UPDATE chat_message
             SET deleted_at = ?2, change_state = ?3, change_reporter = ?4
             WHERE id = ?1 AND deleted_at IS NULL",
            params![id, at, STATE_HIDDEN, reporter],
        )?;
        if changed == 1 {
            tx.execute("DELETE FROM chat_message_fts WHERE rowid = ?1", [id])?;
        }
        tx.commit()?;
        Ok(changed == 1)
    }

    /// Marks a message as edited on an edit that a holder other than the author passed on
    /// (FR-21.19): the text stays what was received. Returns false for an unknown, deleted or
    /// hidden message.
    pub fn mark_message_edited(&self, id: i64, reporter: &str) -> Result<bool> {
        self.flush_pending()?;
        let changed = self.conn.execute(
            "UPDATE chat_message SET change_state = ?2, change_reporter = ?3
             WHERE id = ?1 AND deleted_at IS NULL",
            params![id, STATE_MARKED, reporter],
        )?;
        Ok(changed == 1)
    }

    /// "Show message" (FR-21.20): a message hidden on a passed-on deletion shows again with its
    /// text and is found by search again. Returns false when the message is not hidden.
    pub fn show_hidden_message(&self, id: i64) -> Result<bool> {
        self.flush_pending()?;
        let tx = self.conn.unchecked_transaction()?;
        let changed = tx.execute(
            "UPDATE chat_message SET deleted_at = NULL, change_state = 0, change_reporter = NULL
             WHERE id = ?1 AND change_state = ?2",
            params![id, STATE_HIDDEN],
        )?;
        if changed == 1 {
            let body: String =
                tx.query_row("SELECT body FROM chat_message WHERE id = ?1", [id], |row| {
                    row.get(0)
                })?;
            self.index_message(&tx, id, &body)?;
        }
        tx.commit()?;
        Ok(changed == 1)
    }

    /// Relabels a message synced from someone's history as coming from `holder`, whose
    /// passed-on edit replaced its text (FR-21.19, second row). A holder lists only changes
    /// it witnessed from the author itself (FR-21.21), so the new text is no longer
    /// second-hand (FR-16.52).
    pub fn set_synced_from(&self, id: i64, holder: &str) -> Result<()> {
        self.flush_pending()?;
        self.conn.execute(
            "UPDATE chat_message SET synced_from = ?2, second_hand = 0
             WHERE id = ?1 AND synced_from IS NOT NULL",
            params![id, holder],
        )?;
        Ok(())
    }

    /// Records on a message that arrived through history sync in its edited form what an
    /// edit leaves (FR-16.28, FR-21.30): the reference key of the original text, which changes
    /// name it by, when it was last edited and the revision.
    pub fn set_synced_edit(
        &self,
        id: i64,
        original: &[u8; KEY_LEN],
        edited_at: UnixMillis,
        rev: u32,
    ) -> Result<()> {
        self.flush_pending()?;
        self.conn.execute(
            "UPDATE chat_message SET orig_ref_key = ?2, edited_at = ?3, edit_rev = ?4
             WHERE id = ?1",
            params![id, original.as_slice(), edited_at, rev],
        )?;
        Ok(())
    }

    /// For the given messages that were edited: what a history holder sends along with them
    /// (FR-16.28).
    pub fn edit_origins(&self, message_ids: &[i64]) -> Result<HashMap<i64, EditOrigin>> {
        self.flush_pending()?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT orig_ref_key, edited_at, edit_rev FROM chat_message
             WHERE id = ?1 AND orig_ref_key IS NOT NULL AND edited_at IS NOT NULL",
        )?;
        let mut found = HashMap::new();
        for &id in message_ids {
            let row = stmt
                .query_row([id], |row| {
                    Ok((
                        key_from(row.get(0)?),
                        row.get::<_, UnixMillis>(1)?,
                        row.get::<_, u32>(2)?,
                    ))
                })
                .optional()?;
            if let Some((Some(original), edited_at, rev)) = row {
                found.insert(
                    id,
                    EditOrigin {
                        original,
                        edited_at,
                        rev: rev.max(1),
                    },
                );
            }
        }
        Ok(found)
    }

    /// The authors and channels of messages whose state a holder other than the author passed
    /// on and that the author's client has not confirmed yet (FR-21.29): certificate hash and
    /// channel key, each pair once.
    pub fn unconfirmed_changes(&self, server: ServerId) -> Result<Vec<(String, String)>> {
        self.flush_pending()?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT DISTINCT sender_cert_hash, conversation_key FROM chat_message
             WHERE server_id = ?1 AND change_state <> 0 AND sender_cert_hash IS NOT NULL
               AND conversation_kind = 'channel'",
        )?;
        let rows = stmt.query_map([server], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Remembers that the own change of the private message `id` was sent while no session of
    /// the partner could receive it (FR-21.32). A newer change of the same message replaces
    /// the time.
    pub fn wait_for_partner(&self, id: i64, changed_at: UnixMillis) -> Result<()> {
        self.flush_pending()?;
        self.conn.execute(
            "INSERT INTO chat_partner_change (message_id, changed_at)
             SELECT id, ?2 FROM chat_message WHERE id = ?1
             ON CONFLICT (message_id) DO UPDATE SET changed_at = excluded.changed_at",
            params![id, changed_at],
        )?;
        Ok(())
    }

    /// The own private messages whose change waits for the partner with the certificate
    /// `partner_cert_hash`, as seen from `server`, oldest change first. Changes made before
    /// `since` are dropped: they are not sent any more (FR-21.32).
    pub fn partner_changes(
        &self,
        server: ServerId,
        partner_cert_hash: &str,
        since: UnixMillis,
    ) -> Result<Vec<i64>> {
        self.flush_pending()?;
        self.conn.execute(
            "DELETE FROM chat_partner_change WHERE changed_at < ?1",
            [since],
        )?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT w.message_id FROM chat_partner_change w
             JOIN chat_message m ON m.id = w.message_id
             WHERE m.conversation_kind = 'private' AND m.conversation_key = ?2
               AND (m.server_id = ?1 OR m.conversation_key IN (SELECT cert_hash FROM friend))
             ORDER BY w.changed_at, w.message_id",
        )?;
        let rows = stmt.query_map(params![server, partner_cert_hash], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The partner received the change of message `id`: it is not sent again.
    pub fn partner_reached(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM chat_partner_change WHERE message_id = ?1",
            [id],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_store;
    use crate::{FileCardRecord, NewServer};

    /// A stand-in for the engine's key: different for every conversation part, sender and body.
    fn test_key(part: &str, name: &str, cert: Option<&str>, body: &str) -> [u8; 16] {
        let mut key = [0u8; 16];
        let parts = [part, cert.unwrap_or(name), body];
        let bytes = parts.iter().flat_map(|part| part.bytes().chain([0]));
        for (i, byte) in bytes.enumerate() {
            key[i % 16] = key[i % 16].wrapping_mul(31).wrapping_add(byte);
        }
        key
    }

    fn lobby() -> Conversation {
        Conversation::Channel("Lobby".into())
    }

    fn msg(conversation: Conversation, sent_at: UnixMillis, body: &str) -> NewChatMessage {
        NewChatMessage {
            conversation,
            sender_name: "Alice".into(),
            sender_cert_hash: Some("aa".into()),
            sent_at,
            body: body.into(),
        }
    }

    fn store_with_server() -> (tempfile::TempDir, Store, ServerId) {
        let (dir, store) = temp_store();
        store.set_ref_key_fn(test_key);
        let id = store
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
        (dir, store, id)
    }

    fn insert(store: &Store, server: ServerId, message: &NewChatMessage) -> i64 {
        store
            .insert_message(server, message)
            .expect("insert")
            .expect("id")
    }

    fn pending_edit(id: i64, body: &str) -> PendingChange {
        PendingChange {
            message_id: id,
            kind: PendingKind::Edit,
            new_body: Some(body.into()),
            rev: 1,
            created_at: 50,
            quote_key: Some([1; 16]),
            last_error: None,
        }
    }

    fn count(store: &Store, sql: &str) -> i64 {
        store.conn.query_row(sql, [], |r| r.get(0)).expect("count")
    }

    #[test]
    fn an_untouched_message_has_no_change_state() {
        let (_dir, store, server) = store_with_server();
        let id = insert(&store, server, &msg(lobby(), 1, "hi"));
        assert!(
            store
                .change_states(&[id, id + 9])
                .expect("states")
                .is_empty()
        );
        let stored = store
            .message_for_change(server, id)
            .expect("read")
            .expect("row");
        assert_eq!(stored.server_id, server);
        assert_eq!(stored.message.body, "hi");
        assert_eq!(
            stored.ref_key,
            Some(test_key("Lobby", "Alice", Some("aa"), "hi"))
        );
        assert_eq!(stored.orig_ref_key, None);
        assert_eq!(stored.original_ref_key(), stored.ref_key);
        assert!(!stored.synced);
        assert_eq!(stored.change, ChangeState::default());
        assert_eq!(
            store.message_for_change(server + 1, id).expect("read"),
            None
        );
    }

    #[test]
    fn a_friends_private_message_is_found_from_every_server() {
        let (_dir, store, server) = store_with_server();
        let private = Conversation::Private("bb".into());
        let id = insert(&store, server, &msg(private, 1, "hi"));
        assert_eq!(
            store.message_for_change(server + 1, id).expect("read"),
            None
        );
        store.add_friend("bb", "Bob", 1).expect("friend");
        assert!(
            store
                .message_for_change(server + 1, id)
                .expect("read")
                .is_some()
        );
    }

    #[test]
    fn an_edit_replaces_the_text_and_keeps_the_original_key() {
        let (_dir, store, server) = store_with_server();
        let id = insert(&store, server, &msg(lobby(), 1, "first"));
        let first = test_key("Lobby", "Alice", Some("aa"), "first");
        assert!(
            store
                .apply_message_edit(id, "second", 10, 1, &[[1; 16]])
                .expect("edit")
        );
        assert!(
            store
                .apply_message_edit(id, "third", 20, 2, &[[2; 16]])
                .expect("edit")
        );
        let stored = store
            .message_for_change(server, id)
            .expect("read")
            .expect("row");
        assert_eq!(stored.message.body, "third");
        assert_eq!(
            stored.ref_key,
            Some(test_key("Lobby", "Alice", Some("aa"), "third"))
        );
        assert_eq!(stored.orig_ref_key, Some(first));
        assert_eq!(stored.original_ref_key(), Some(first));
        assert_eq!(stored.change.edited_at, Some(20));
        assert_eq!(stored.change.edit_rev, 2);
        assert_eq!(stored.change.quote_keys, [[1; 16], [2; 16]]);
        assert_eq!(
            store.change_states(&[id]).expect("states")[&id],
            stored.change
        );
        // No earlier version is left anywhere in the row.
        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM chat_message WHERE instr(body, 'first') > 0"
            ),
            0
        );
        assert!(
            !store
                .apply_message_edit(id + 9, "x", 1, 1, &[])
                .expect("none")
        );
    }

    #[test]
    fn an_edit_gives_a_row_without_a_key_its_original_key_first() {
        let (_dir, store) = temp_store();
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
        let id = insert(&store, server, &msg(lobby(), 1, "old"));
        store.flush_pending().expect("flush");
        store.set_ref_key_fn(test_key);
        store
            .apply_message_edit(id, "new", 10, 1, &[])
            .expect("edit");
        let stored = store
            .message_for_change(server, id)
            .expect("read")
            .expect("row");
        assert_eq!(
            stored.orig_ref_key,
            Some(test_key("Lobby", "Alice", Some("aa"), "old"))
        );
    }

    #[test]
    fn at_most_eight_quote_keys_are_kept_and_none_twice() {
        let (_dir, store, server) = store_with_server();
        let id = insert(&store, server, &msg(lobby(), 1, "0"));
        for rev in 1..=10u8 {
            store
                .apply_message_edit(id, &rev.to_string(), 10, u32::from(rev), &[[rev; 16]])
                .expect("edit");
        }
        store
            .apply_message_edit(id, "again", 10, 11, &[[10; 16], [9; 16]])
            .expect("edit");
        let keys = store.change_states(&[id]).expect("states")[&id]
            .quote_keys
            .clone();
        let expected: Vec<[u8; 16]> = (3..=10u8).map(|k| [k; 16]).collect();
        assert_eq!(keys, expected);
    }

    #[test]
    fn an_edit_drops_dismissals_of_links_that_are_gone() {
        let (_dir, store, server) = store_with_server();
        let body = r#"<a href="https://a.example/?x=1&amp;y=2">a</a> https://b.example/"#;
        let id = insert(&store, server, &msg(lobby(), 1, body));
        for url in [
            "https://a.example/?x=1&y=2",
            "https://b.example/",
            "https://c.example/",
        ] {
            store.dismiss_preview(id, url).expect("dismiss");
        }
        let new = r#"<a href="https://a.example/?x=1&amp;y=2">a</a> https://b.example/ more"#;
        store.apply_message_edit(id, new, 10, 1, &[]).expect("edit");
        assert_eq!(
            store.dismissed_previews(&[id]).expect("flags")[&id],
            ["https://a.example/?x=1&y=2", "https://b.example/"]
        );
        store
            .apply_message_edit(id, "no links", 20, 2, &[])
            .expect("edit");
        assert!(store.dismissed_previews(&[id]).expect("flags").is_empty());
    }

    #[test]
    fn a_deletion_erases_the_text_and_everything_that_depends_on_it() {
        let (dir, store, server) = store_with_server();
        let secret = "the secret plan 4711";
        let id = insert(&store, server, &msg(lobby(), 5, secret));
        let other = insert(&store, server, &msg(lobby(), 6, "stays"));
        store
            .dismiss_preview(id, "https://a.example/")
            .expect("flag");
        store
            .dismiss_preview(other, "https://a.example/")
            .expect("flag");
        store
            .save_file_card(
                id,
                &FileCardRecord::Done {
                    path: "/tmp/a".into(),
                },
            )
            .expect("card");
        assert!(
            store
                .set_pending_change(&pending_edit(id, "the secret plan 4712"))
                .expect("pending")
        );
        let key = test_key("Lobby", "Alice", Some("aa"), secret);

        assert!(
            store
                .apply_message_deletion(id, 99, &[[3; 16]])
                .expect("delete")
        );

        // AC-21.5: the text is gone from the database, the placeholder stays.
        type Placeholder = (String, String, i64, Option<i64>, Option<Vec<u8>>);
        let row: Placeholder = store
            .conn
            .query_row(
                "SELECT body, sender_name, sent_at, deleted_at, ref_key FROM chat_message
                 WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .expect("row");
        assert_eq!(row, (String::new(), "Alice".into(), 5, Some(99), None));
        for sql in [
            "SELECT count(*) FROM chat_message WHERE instr(body, 'secret') > 0",
            "SELECT count(*) FROM chat_pending_change",
            "SELECT count(*) FROM file_card",
        ] {
            assert_eq!(count(&store, sql), 0, "{sql}");
        }
        assert_eq!(count(&store, "SELECT count(*) FROM dismissed_preview"), 1);
        let stored = store
            .message_for_change(server, id)
            .expect("read")
            .expect("row");
        assert_eq!(stored.original_ref_key(), Some(key));
        assert_eq!(stored.change.deleted_at, Some(99));
        assert_eq!(stored.change.quote_keys, [[3; 16]]);
        assert_eq!(stored.change.pending, None);
        assert_eq!(store.messages(server, &lobby(), 10).expect("rows").len(), 2);

        // Final: neither a second deletion nor an edit changes the placeholder.
        assert!(!store.apply_message_deletion(id, 100, &[]).expect("again"));
        assert!(
            !store
                .apply_message_edit(id, "back", 100, 2, &[])
                .expect("edit")
        );
        assert!(
            !store
                .apply_message_deletion(id + 9, 1, &[])
                .expect("unknown")
        );

        // Written at once: the text is in neither database file any more.
        drop(store);
        for file in std::fs::read_dir(dir.path()).expect("dir") {
            let bytes = std::fs::read(file.expect("entry").path()).expect("read");
            let found = bytes.windows(secret.len()).any(|w| w == secret.as_bytes());
            assert!(!found, "the deleted text is still on disk");
        }
    }

    #[test]
    fn a_deleted_message_is_no_longer_counted_filled_or_handed_to_history_sync() {
        let (_dir, store, server) = store_with_server();
        let id = insert(&store, server, &msg(lobby(), 5, "gone"));
        insert(&store, server, &msg(lobby(), 6, "stays"));
        store.apply_message_deletion(id, 99, &[]).expect("delete");
        assert_eq!(
            store.count_messages_since(server, &lobby(), 0).expect("n"),
            1
        );
        assert_eq!(store.fill_ref_keys(10).expect("fill"), 0);
        assert_eq!(
            store
                .fill_ref_keys_between(server, &lobby(), 0, 10)
                .expect("fill"),
            0
        );
        let bodies =
            |rows: Vec<ChatMessage>| -> Vec<String> { rows.into_iter().map(|m| m.body).collect() };
        assert_eq!(
            bodies(
                store
                    .messages_between(server, &lobby(), 0, 10, 10)
                    .expect("rows")
            ),
            ["stays"]
        );
        assert_eq!(
            bodies(
                store
                    .messages_from(server, &lobby(), 0, 10, 10)
                    .expect("rows")
            ),
            ["stays"]
        );
        let summary = store
            .range_summary(server, &lobby(), 0, 10)
            .expect("summary");
        assert_eq!((summary.count, summary.oldest), (1, Some(6)));
    }

    #[test]
    fn candidates_are_found_by_the_original_key_in_a_time_window() {
        let (_dir, store, server) = store_with_server();
        let other = store
            .add_server(&NewServer {
                label: "Other".into(),
                address: "localhost".into(),
                port: 64738,
                username: "Tester".into(),
                save_history: true,
                identity_id: None,
            })
            .expect("server")
            .id;
        let key = test_key("Lobby", "Alice", Some("aa"), "same");
        let ids: Vec<i64> = [100, 200, 300]
            .into_iter()
            .map(|t| insert(&store, server, &msg(lobby(), t, "same")))
            .collect();
        insert(&store, server, &msg(lobby(), 150, "different"));
        insert(&store, other, &msg(lobby(), 150, "same"));
        insert(
            &store,
            server,
            &msg(Conversation::Channel("Games".into()), 150, "same"),
        );
        // An edited and a deleted copy are still found by what they said first.
        store
            .apply_message_edit(ids[0], "edited", 400, 1, &[])
            .expect("edit");
        store
            .apply_message_deletion(ids[1], 400, &[])
            .expect("delete");

        let found = |from, to| -> Vec<i64> {
            store
                .messages_by_original_ref(server, &lobby(), &key, from, to)
                .expect("candidates")
                .into_iter()
                .map(|m| m.message.id)
                .collect()
        };
        assert_eq!(found(0, 1000), ids);
        assert_eq!(found(100, 300), ids[..2]);
        assert_eq!(found(101, 200), Vec::<i64>::new());
        let new_key = test_key("Lobby", "Alice", Some("aa"), "edited");
        assert!(
            store
                .messages_by_original_ref(server, &lobby(), &new_key, 0, 1000)
                .expect("candidates")
                .is_empty(),
            "a change never names the edited text"
        );
    }

    #[test]
    fn private_candidates_are_scoped_to_their_chat() {
        let (_dir, store, server) = store_with_server();
        let bob = Conversation::Private("bb".into());
        let carol = Conversation::Private("cc".into());
        let id = insert(&store, server, &msg(bob.clone(), 100, "hi"));
        insert(&store, server, &msg(carol, 100, "hi"));
        let key = test_key(crate::PRIVATE_REF_PART, "Alice", Some("aa"), "hi");
        let found = store
            .messages_by_original_ref(server, &bob, &key, 0, 1000)
            .expect("candidates");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].message.id, id);
    }

    #[test]
    fn pending_changes_round_trip_oldest_first() {
        let (_dir, store, server) = store_with_server();
        let first = insert(&store, server, &msg(lobby(), 1, "one"));
        let second = insert(&store, server, &msg(lobby(), 2, "two"));
        let late = PendingChange {
            created_at: 90,
            last_error: Some("permissionDenied".into()),
            ..pending_edit(first, "one!")
        };
        let early = PendingChange {
            message_id: second,
            kind: PendingKind::Delete,
            new_body: None,
            rev: 3,
            created_at: 80,
            quote_key: None,
            last_error: None,
        };
        assert!(store.set_pending_change(&late).expect("late"));
        assert!(store.set_pending_change(&early).expect("early"));
        assert_eq!(
            store.pending_changes(server).expect("list"),
            [early.clone(), late.clone()]
        );
        assert!(store.pending_changes(server + 1).expect("list").is_empty());
        assert_eq!(
            store.change_states(&[first]).expect("states")[&first].pending,
            Some(late)
        );
        // The original text stays stored while an edit waits.
        assert_eq!(
            store
                .message_for_change(server, first)
                .expect("read")
                .expect("row")
                .message
                .body,
            "one"
        );
        assert!(store.remove_pending_change(first).expect("remove"));
        assert!(!store.remove_pending_change(first).expect("again"));
        assert_eq!(store.pending_changes(server).expect("list"), [early]);
        assert!(
            !store
                .set_pending_change(&pending_edit(second + 9, "x"))
                .expect("unknown message")
        );
    }

    #[test]
    fn a_newer_change_replaces_a_pending_one() {
        let (_dir, store, server) = store_with_server();
        let id = insert(&store, server, &msg(lobby(), 1, "one"));
        assert!(
            store
                .set_pending_change(&pending_edit(id, "two"))
                .expect("first")
        );
        let again = PendingChange {
            created_at: 60,
            quote_key: Some([2; 16]),
            ..pending_edit(id, "three")
        };
        assert!(store.set_pending_change(&again).expect("second"));
        let pending = store.pending_changes(server).expect("list");
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].new_body.as_deref(), Some("three"));
        assert_eq!(pending[0].created_at, 60);
        assert_eq!(
            pending[0].quote_key,
            Some([1; 16]),
            "the key of the text other people still see"
        );
        let deletion = PendingChange {
            kind: PendingKind::Delete,
            new_body: None,
            created_at: 70,
            quote_key: None,
            ..pending_edit(id, "")
        };
        assert!(store.set_pending_change(&deletion).expect("delete"));
        let pending = store.pending_changes(server).expect("list");
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].kind, PendingKind::Delete);
        assert_eq!(pending[0].new_body, None);
        assert!(
            !store
                .set_pending_change(&pending_edit(id, "back"))
                .expect("edit after delete"),
            "a deletion is final"
        );
        assert_eq!(
            store.pending_changes(server).expect("list")[0].kind,
            PendingKind::Delete
        );
    }

    #[test]
    fn an_applied_edit_settles_the_pending_change() {
        let (_dir, store, server) = store_with_server();
        let id = insert(&store, server, &msg(lobby(), 1, "one"));
        store
            .set_pending_change(&pending_edit(id, "two"))
            .expect("pending");
        store
            .apply_message_edit(id, "two", 10, 1, &[[1; 16]])
            .expect("edit");
        assert!(store.pending_changes(server).expect("list").is_empty());
    }

    #[test]
    fn received_messages_count_from_a_message_on() {
        let (_dir, store, server) = store_with_server();
        let from = |name: &str, cert: Option<&str>, sent_at| NewChatMessage {
            sender_name: name.into(),
            sender_cert_hash: cert.map(Into::into),
            ..msg(lobby(), sent_at, "x")
        };
        let first = insert(&store, server, &from("Bob", Some("bb"), 10));
        insert(&store, server, &from("Me", Some("aa"), 20));
        let third = insert(&store, server, &from("Guest", None, 30));
        let fourth = insert(&store, server, &from("Bob", Some("bb"), 30));
        store
            .insert_synced_message(server, &from("Bob", Some("bb"), 40), "Carol", false)
            .expect("synced");
        let n = |sent_at, id| {
            store
                .received_messages_from(server, &lobby(), Some("aa"), sent_at, id)
                .expect("count")
        };
        assert_eq!(n(10, first), 3);
        assert_eq!(n(30, third), 2);
        assert_eq!(n(30, fourth), 1);
        store
            .apply_message_deletion(fourth, 50, &[])
            .expect("delete");
        assert_eq!(n(10, first), 2);
    }

    fn indexed(store: &Store, id: i64) -> bool {
        store.flush_pending().expect("flush");
        count(
            store,
            &format!("SELECT count(*) FROM chat_message_fts WHERE rowid = {id}"),
        ) == 1
    }

    fn reported(store: &Store, id: i64) -> Option<Reported> {
        store
            .change_states(&[id])
            .expect("states")
            .remove(&id)
            .and_then(|s| s.reported)
    }

    #[test]
    fn a_passed_on_deletion_hides_and_keeps_the_text_until_confirmed() {
        let (_dir, store, server) = store_with_server();
        store.set_search_text_fn(|body| body.to_owned());
        let id = insert(&store, server, &msg(lobby(), 1, "keep me"));
        assert!(indexed(&store, id));
        assert!(store.hide_message(id, 40, "Carol").expect("hide"));
        let stored = store
            .message_for_change(server, id)
            .expect("read")
            .expect("row");
        assert_eq!(stored.message.body, "keep me");
        assert_eq!(stored.change.deleted_at, Some(40));
        assert!(stored.change.is_hidden() && !stored.change.is_erased());
        assert_eq!(
            reported(&store, id),
            Some(Reported {
                kind: ReportedKind::Deletion,
                by: "Carol".into()
            })
        );
        // Not searched and not offered to others while hidden (FR-21.30, FR-21.42).
        assert!(!indexed(&store, id));
        assert!(
            store
                .messages_between(server, &lobby(), 0, 100, 10)
                .expect("between")
                .is_empty()
        );
        // Hidden once: a second report changes nothing.
        assert!(!store.hide_message(id, 50, "Dave").expect("again"));
        // The author's client confirms: erased, the state is gone.
        assert!(store.apply_message_deletion(id, 60, &[]).expect("erase"));
        let erased = store
            .message_for_change(server, id)
            .expect("read")
            .expect("row");
        assert_eq!(erased.message.body, "");
        assert_eq!(erased.change.deleted_at, Some(60));
        assert!(erased.change.is_erased());
        assert_eq!(erased.change.reported, None);
        assert!(!store.apply_message_deletion(id, 70, &[]).expect("final"));
        assert!(!store.show_hidden_message(id).expect("not hidden"));
    }

    #[test]
    fn show_message_brings_a_hidden_message_back_with_its_text() {
        let (_dir, store, server) = store_with_server();
        store.set_search_text_fn(|body| body.to_owned());
        let id = insert(&store, server, &msg(lobby(), 1, "still here"));
        store.hide_message(id, 40, "Carol").expect("hide");
        assert!(store.show_hidden_message(id).expect("show"));
        let stored = store
            .message_for_change(server, id)
            .expect("read")
            .expect("row");
        assert_eq!(stored.message.body, "still here");
        assert_eq!(stored.change.deleted_at, None);
        assert_eq!(stored.change.reported, None);
        assert!(indexed(&store, id));
        assert_eq!(
            store
                .messages_between(server, &lobby(), 0, 100, 10)
                .expect("between")
                .len(),
            1
        );
    }

    #[test]
    fn a_passed_on_edit_only_marks_and_the_authors_edit_replaces_the_text() {
        let (_dir, store, server) = store_with_server();
        let id = insert(&store, server, &msg(lobby(), 1, "original"));
        assert!(store.mark_message_edited(id, "Carol").expect("mark"));
        let stored = store
            .message_for_change(server, id)
            .expect("read")
            .expect("row");
        assert_eq!(stored.message.body, "original");
        assert_eq!(stored.change.edited_at, None);
        assert_eq!(
            stored.change.reported,
            Some(Reported {
                kind: ReportedKind::Edit,
                by: "Carol".into()
            })
        );
        assert!(
            store
                .apply_message_edit(id, "new", 30, 1, &[])
                .expect("edit")
        );
        let edited = store
            .message_for_change(server, id)
            .expect("read")
            .expect("row");
        assert_eq!(edited.message.body, "new");
        assert_eq!(edited.change.reported, None);
        // A deleted message takes no mark.
        store.apply_message_deletion(id, 40, &[]).expect("delete");
        assert!(!store.mark_message_edited(id, "Carol").expect("deleted"));
    }

    #[test]
    fn an_edit_of_its_author_shows_a_hidden_message_again() {
        let (_dir, store, server) = store_with_server();
        let id = insert(&store, server, &msg(lobby(), 1, "original"));
        store.hide_message(id, 40, "Carol").expect("hide");
        assert!(
            store
                .apply_message_edit(id, "fixed", 50, 1, &[])
                .expect("edit")
        );
        let stored = store
            .message_for_change(server, id)
            .expect("read")
            .expect("row");
        assert_eq!(stored.message.body, "fixed");
        assert_eq!(stored.change.deleted_at, None);
        assert_eq!(stored.change.reported, None);
    }

    #[test]
    fn unconfirmed_changes_name_author_and_channel_once() {
        let (_dir, store, server) = store_with_server();
        let a = insert(&store, server, &msg(lobby(), 1, "one"));
        let b = insert(&store, server, &msg(lobby(), 2, "two"));
        insert(&store, server, &msg(lobby(), 3, "three"));
        assert!(store.unconfirmed_changes(server).expect("none").is_empty());
        store.hide_message(a, 10, "Carol").expect("hide");
        store.mark_message_edited(b, "Carol").expect("mark");
        assert_eq!(
            store.unconfirmed_changes(server).expect("q"),
            vec![("aa".to_owned(), "Lobby".to_owned())]
        );
    }

    #[test]
    fn a_synced_edited_copy_keeps_its_original_reference() {
        let (_dir, store, server) = store_with_server();
        let id = store
            .insert_synced_message(server, &msg(lobby(), 1, "edited"), "Carol", true)
            .expect("insert")
            .expect("id");
        assert!(store.edit_origins(&[id]).expect("none").is_empty());
        store.set_synced_edit(id, &[7; 16], 20, 2).expect("set");
        assert_eq!(
            store.edit_origins(&[id]).expect("q")[&id],
            EditOrigin {
                original: [7; 16],
                edited_at: 20,
                rev: 2
            }
        );
        let stored = store
            .message_for_change(server, id)
            .expect("read")
            .expect("row");
        assert_eq!(stored.original_ref_key(), Some([7; 16]));
        assert!(stored.synced);
        let found = store
            .messages_by_original_ref(server, &lobby(), &[7; 16], 0, 10)
            .expect("found");
        assert_eq!(found.len(), 1);
        store.set_synced_from(id, "Dave").expect("relabel");
        // Dave witnessed the edit from the author: the text is no longer passed on.
        assert_eq!(
            store.synced_origins(&[id]).expect("origins")[&id],
            crate::SyncedOrigin {
                holder: "Dave".into(),
                second_hand: false
            }
        );
    }

    #[test]
    fn a_private_change_waits_for_the_partner_for_a_limited_time() {
        let (_dir, store, server) = store_with_server();
        let private = |at, body| msg(Conversation::Private("bb".into()), at, body);
        let old = insert(&store, server, &private(1, "old"));
        let first = insert(&store, server, &private(2, "first"));
        let second = insert(&store, server, &private(3, "second"));
        let other = insert(
            &store,
            server,
            &msg(Conversation::Private("cc".into()), 4, "x"),
        );
        store.wait_for_partner(old, 10).expect("wait");
        store.wait_for_partner(second, 300).expect("wait");
        store.wait_for_partner(first, 200).expect("wait");
        store.wait_for_partner(other, 200).expect("wait");
        assert_eq!(
            store.partner_changes(server, "bb", 100).expect("q"),
            vec![first, second]
        );
        // The change older than the limit was dropped for good.
        assert_eq!(
            store.partner_changes(server, "bb", 0).expect("q"),
            vec![first, second]
        );
        assert_eq!(
            store.partner_changes(server, "cc", 0).expect("q"),
            vec![other]
        );
        store.partner_reached(first).expect("reached");
        assert_eq!(
            store.partner_changes(server, "bb", 0).expect("q"),
            vec![second]
        );
        // A newer change of the same message only moves its time.
        store.wait_for_partner(second, 400).expect("again");
        assert_eq!(
            store.partner_changes(server, "bb", 350).expect("q"),
            vec![second]
        );
    }
}
