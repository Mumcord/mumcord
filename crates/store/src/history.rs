use std::collections::HashMap;

use rusqlite::{OptionalExtension, Row, params};

use crate::db::{Store, UnixMillis};
use crate::error::Result;
use crate::servers::ServerId;

/// A chat conversation on one server.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Conversation {
    /// A channel (joined or followed), identified by its channel path.
    Channel(String),
    /// A private chat, identified by the other person's certificate hash.
    Private(String),
}

impl Conversation {
    pub(crate) fn parts(&self) -> (&'static str, &str) {
        match self {
            Self::Channel(path) => ("channel", path),
            Self::Private(cert_hash) => ("private", cert_hash),
        }
    }

    pub(crate) fn from_parts(kind: &str, key: String) -> rusqlite::Result<Self> {
        match kind {
            "channel" => Ok(Self::Channel(key)),
            "private" => Ok(Self::Private(key)),
            other => Err(rusqlite::Error::InvalidColumnType(
                0,
                format!("conversation_kind = {other}"),
                rusqlite::types::Type::Text,
            )),
        }
    }
}

/// A message to store. `body` must already be sanitized HTML. An empty `sender_name` marks a
/// message from the server itself (spec 24 FR-24.24); people always have a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewChatMessage {
    pub conversation: Conversation,
    pub sender_name: String,
    /// Missing for users without a certificate.
    pub sender_cert_hash: Option<String>,
    /// Local receive (or send) time.
    pub sent_at: UnixMillis,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub id: i64,
    pub conversation: Conversation,
    pub sender_name: String,
    pub sender_cert_hash: Option<String>,
    pub sent_at: UnixMillis,
    pub body: String,
}

/// A message queued for the next batch write (spec 12 FR-12.5), with the row id assigned up
/// front so callers receive a real id before the row reaches disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingMessage {
    pub(crate) server: ServerId,
    pub(crate) message: NewChatMessage,
    pub(crate) id: i64,
}

pub(crate) fn message_from_row(row: &Row<'_>) -> rusqlite::Result<ChatMessage> {
    Ok(ChatMessage {
        id: row.get(0)?,
        conversation: Conversation::from_parts(&row.get::<_, String>(1)?, row.get(2)?)?,
        sender_name: row.get(3)?,
        sender_cert_hash: row.get(4)?,
        sent_at: row.get(5)?,
        body: row.get(6)?,
    })
}

impl Store {
    /// Stores a message unless the server's "Save history" switch is off (or the
    /// server is unknown). Returns whether the message was stored.
    pub fn append_message(&self, server: ServerId, message: &NewChatMessage) -> Result<bool> {
        Ok(self.insert_message(server, message)?.is_some())
    }

    /// Like [`Store::append_message`], but returns the new message id (`None` when the
    /// message was not stored). The message is queued and written with the next batch
    /// (spec 12 FR-12.5); the id is a real row id assigned up front.
    pub fn insert_message(
        &self,
        server: ServerId,
        message: &NewChatMessage,
    ) -> Result<Option<i64>> {
        // The save-history check is serialized by the caller's lock, so it cannot race a toggle.
        let save: Option<bool> = self
            .conn
            .query_row(
                "SELECT save_history FROM saved_server WHERE id = ?1",
                [server],
                |row| row.get(0),
            )
            .optional()?;
        if !save.unwrap_or(false) {
            return Ok(None);
        }
        let id = self.next_message_id()?;
        self.pending_messages.borrow_mut().push(PendingMessage {
            server,
            message: message.clone(),
            id,
        });
        Ok(Some(id))
    }

    /// The next row id for a chat message, without inserting yet. Reads `MAX(id)` once and
    /// then counts the queued messages; the store mutex serializes every caller, so the ids
    /// stay unique.
    fn next_message_id(&self) -> Result<i64> {
        let mut next = self.next_message_id.borrow_mut();
        if let Some(id) = *next {
            *next = Some(id + 1);
            return Ok(id);
        }
        let max: i64 =
            self.conn
                .query_row("SELECT COALESCE(MAX(id), 0) FROM chat_message", [], |row| {
                    row.get(0)
                })?;
        *next = Some(max + 2);
        Ok(max + 1)
    }

    /// Writes all queued chat messages in one transaction (spec 12 FR-12.5). Called on a
    /// timer, on idle and on shutdown, and before any read or by-id write that must see them.
    pub fn flush_pending(&self) -> Result<()> {
        let pending = std::mem::take(&mut *self.pending_messages.borrow_mut());
        if pending.is_empty() {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO chat_message
                     (id, server_id, conversation_kind, conversation_key, sender_name,
                      sender_cert_hash, sent_at, body, ref_key)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for p in &pending {
                let (kind, key) = p.message.conversation.parts();
                let ref_key = self.ref_key_of(&p.message);
                stmt.execute(params![
                    p.id,
                    p.server,
                    kind,
                    key,
                    p.message.sender_name,
                    p.message.sender_cert_hash,
                    p.message.sent_at,
                    p.message.body,
                    ref_key.as_ref().map(<[u8; 16]>::as_slice),
                ])?;
                self.index_message(&tx, p.id, &p.message.body)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The server whose messages make up `conversation` on `server`; `None` for a private chat
    /// with a friend, which is linked across servers by certificate hash (FR-1.65).
    pub(crate) fn history_scope(
        &self,
        server: ServerId,
        conversation: &Conversation,
    ) -> Result<Option<ServerId>> {
        Ok(match conversation {
            Conversation::Private(cert_hash) if self.is_friend(cert_hash)? => None,
            _ => Some(server),
        })
    }

    /// The newest `limit` messages of a conversation, oldest first.
    pub fn messages(
        &self,
        server: ServerId,
        conversation: &Conversation,
        limit: u32,
    ) -> Result<Vec<ChatMessage>> {
        self.flush_pending()?;
        let (kind, key) = conversation.parts();
        let scope = self.history_scope(server, conversation)?;
        let mut stmt = self.conn.prepare(
            "SELECT * FROM (
                 SELECT id, conversation_kind, conversation_key, sender_name, sender_cert_hash,
                        sent_at, body
                 FROM chat_message
                 WHERE (?1 IS NULL OR server_id = ?1) AND conversation_kind = ?2
                   AND conversation_key = ?3
                 ORDER BY sent_at DESC, id DESC
                 LIMIT ?4)
             ORDER BY sent_at, id",
        )?;
        let rows = stmt.query_map(params![scope, kind, key, limit], message_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Up to `limit` messages of a conversation older than message `before` (by send time,
    /// then id), oldest first. Used to page backwards through history.
    pub fn messages_before(
        &self,
        server: ServerId,
        conversation: &Conversation,
        before: i64,
        limit: u32,
    ) -> Result<Vec<ChatMessage>> {
        self.flush_pending()?;
        let (kind, key) = conversation.parts();
        let scope = self.history_scope(server, conversation)?;
        let mut stmt = self.conn.prepare(
            "SELECT * FROM (
                 SELECT m.id, m.conversation_kind, m.conversation_key, m.sender_name,
                        m.sender_cert_hash, m.sent_at, m.body
                 FROM chat_message m, chat_message c
                 WHERE c.id = ?4 AND (?1 IS NULL OR m.server_id = ?1) AND m.conversation_kind = ?2
                   AND m.conversation_key = ?3
                   AND (m.sent_at < c.sent_at OR (m.sent_at = c.sent_at AND m.id < c.id))
                 ORDER BY m.sent_at DESC, m.id DESC
                 LIMIT ?5)
             ORDER BY sent_at, id",
        )?;
        let rows = stmt.query_map(params![scope, kind, key, before, limit], message_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The stored message `id`, if it belongs to `conversation` as seen from `server`.
    pub fn message(
        &self,
        server: ServerId,
        conversation: &Conversation,
        id: i64,
    ) -> Result<Option<ChatMessage>> {
        self.flush_pending()?;
        let (kind, key) = conversation.parts();
        let scope = self.history_scope(server, conversation)?;
        Ok(self
            .conn
            .query_row(
                "SELECT id, conversation_kind, conversation_key, sender_name, sender_cert_hash,
                        sent_at, body
                 FROM chat_message
                 WHERE id = ?4 AND (?1 IS NULL OR server_id = ?1) AND conversation_kind = ?2
                   AND conversation_key = ?3",
                params![scope, kind, key, id],
                message_from_row,
            )
            .optional()?)
    }

    /// Number of stored messages in a conversation newer than `since` (unread badges). A
    /// deleted message is not counted: its placeholder is nothing to read (FR-21.41).
    pub fn count_messages_since(
        &self,
        server: ServerId,
        conversation: &Conversation,
        since: UnixMillis,
    ) -> Result<u64> {
        self.flush_pending()?;
        let (kind, key) = conversation.parts();
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM chat_message
             WHERE server_id = ?1 AND conversation_kind = ?2 AND conversation_key = ?3
               AND sent_at > ?4 AND deleted_at IS NULL",
            params![server, kind, key, since],
            |row| row.get(0),
        )?;
        Ok(count.unsigned_abs())
    }

    /// Remembers that the preview card of `url` under message `message_id` was dismissed
    /// (QA.42). Unknown messages are ignored.
    pub fn dismiss_preview(&self, message_id: i64, url: &str) -> Result<()> {
        self.flush_pending()?;
        self.conn.execute(
            "INSERT OR IGNORE INTO dismissed_preview (message_id, url)
             SELECT id, ?2 FROM chat_message WHERE id = ?1",
            params![message_id, url],
        )?;
        Ok(())
    }

    /// The dismissed preview links of the given messages (messages without any are absent).
    pub fn dismissed_previews(&self, message_ids: &[i64]) -> Result<HashMap<i64, Vec<String>>> {
        self.flush_pending()?;
        let mut stmt = self
            .conn
            .prepare("SELECT url FROM dismissed_preview WHERE message_id = ?1 ORDER BY url")?;
        let mut found = HashMap::new();
        for &id in message_ids {
            let urls = stmt
                .query_map([id], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if !urls.is_empty() {
                found.insert(id, urls);
            }
        }
        Ok(found)
    }

    /// Deletes every message sent before `cutoff` on all servers, with its dismissed-preview
    /// flags (QA.42). Private chats with friends are kept (FR-1.65). Returns the number of
    /// deleted messages.
    pub fn delete_messages_before(&self, cutoff: UnixMillis) -> Result<usize> {
        self.flush_pending()?;
        // Foreign keys cascade to `dismissed_preview`; `sent_at` is indexed.
        Ok(self
            .conn
            .execute(
                "DELETE FROM chat_message
             WHERE sent_at < ?1
               AND NOT (conversation_kind = 'private'
                        AND conversation_key IN (SELECT cert_hash FROM friend))",
                [cutoff],
            )
            .and_then(|deleted| {
                // Their reactions go with them (FR-27.62).
                self.conn.execute(
                    "DELETE FROM chat_reaction
                 WHERE sent_at < ?1
                   AND NOT (conversation_kind = 'private'
                            AND conversation_key IN (SELECT cert_hash FROM friend))",
                    [cutoff],
                )?;
                Ok(deleted)
            })?)
    }

    /// "Clear history" for one channel or private chat (a friend's chat on all servers, as it
    /// is shown). A cleared channel remembers `at` (see [`Store::history_cleared_at`]).
    pub fn clear_conversation_history(
        &self,
        server: ServerId,
        conversation: &Conversation,
        at: UnixMillis,
    ) -> Result<()> {
        self.flush_pending()?;
        let (kind, key) = conversation.parts();
        let scope = self.history_scope(server, conversation)?;
        for table in ["chat_message", "chat_reaction"] {
            self.conn.execute(
                &format!(
                    "DELETE FROM {table}
                     WHERE (?1 IS NULL OR server_id = ?1) AND conversation_kind = ?2
                       AND conversation_key = ?3"
                ),
                params![scope, kind, key],
            )?;
        }
        if let Conversation::Channel(path) = conversation {
            self.mark_cleared(Some(server), Some(path), at)?;
            self.clear_tombstones(Some(server), Some(path))?;
        }
        Ok(())
    }

    /// "Clear history" for a whole server.
    pub fn clear_server_history(&self, server: ServerId, at: UnixMillis) -> Result<()> {
        self.flush_pending()?;
        self.conn
            .execute("DELETE FROM chat_message WHERE server_id = ?1", [server])?;
        self.conn
            .execute("DELETE FROM chat_reaction WHERE server_id = ?1", [server])?;
        self.clear_tombstones(Some(server), None)?;
        self.mark_cleared(Some(server), None, at)
    }

    /// "Clear all history".
    pub fn clear_all_history(&self, at: UnixMillis) -> Result<()> {
        self.flush_pending()?;
        self.conn.execute("DELETE FROM chat_message", [])?;
        self.conn.execute("DELETE FROM chat_reaction", [])?;
        self.clear_tombstones(None, None)?;
        self.mark_cleared(None, None, at)?;
        // Deleted chat contents must not linger in free pages of the file.
        self.conn.execute_batch("VACUUM")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NewServer;
    use crate::db::tests::temp_store;

    fn msg(conversation: &Conversation, sent_at: UnixMillis, body: &str) -> NewChatMessage {
        NewChatMessage {
            conversation: conversation.clone(),
            sender_name: "Alice".into(),
            sender_cert_hash: Some("aa".into()),
            sent_at,
            body: body.into(),
        }
    }

    #[test]
    fn messages_are_returned_newest_window_in_order() {
        let (_dir, store) = temp_store();
        let id = store
            .add_server(&NewServer::new("A", "a", "u"))
            .expect("add")
            .id;
        let lobby = Conversation::Channel("Root/Lobby".into());
        let private = Conversation::Private("bb".into());
        for t in 1..=5 {
            assert!(
                store
                    .append_message(id, &msg(&lobby, t, &format!("m{t}")))
                    .expect("append")
            );
        }
        store
            .append_message(id, &msg(&private, 3, "secret"))
            .expect("append");

        let last3 = store.messages(id, &lobby, 3).expect("messages");
        let bodies: Vec<_> = last3.iter().map(|m| m.body.as_str()).collect();
        assert_eq!(bodies, ["m3", "m4", "m5"]);
        assert_eq!(last3[0].conversation, lobby);
        assert_eq!(last3[0].sender_cert_hash.as_deref(), Some("aa"));
        assert_eq!(store.messages(id, &private, 10).expect("private").len(), 1);
        assert_eq!(store.count_messages_since(id, &lobby, 2).expect("count"), 3);
    }

    #[test]
    fn messages_wait_in_memory_until_flushed() {
        // FR-12.5: inserts are batched; ids are real row ids assigned up front.
        let (_dir, store) = temp_store();
        let id = store
            .add_server(&NewServer::new("A", "a", "u"))
            .expect("add")
            .id;
        let lobby = Conversation::Channel("Lobby".into());
        let first = store
            .insert_message(id, &msg(&lobby, 1, "a"))
            .expect("queue")
            .expect("stored");
        let second = store
            .insert_message(id, &msg(&lobby, 2, "b"))
            .expect("queue")
            .expect("stored");
        assert_eq!((first, second), (1, 2));
        let count = |s: &Store| -> i64 {
            s.conn
                .query_row("SELECT COUNT(*) FROM chat_message", [], |r| r.get(0))
                .expect("count")
        };
        assert_eq!(count(&store), 0, "nothing is written before the flush");
        store.flush_pending().expect("flush");
        assert_eq!(count(&store), 2);
    }

    #[test]
    fn paging_backwards_from_a_message() {
        let (_dir, store) = temp_store();
        let id = store
            .add_server(&NewServer::new("A", "a", "u"))
            .expect("add")
            .id;
        let lobby = Conversation::Channel("Lobby".into());
        let ids: Vec<i64> = (1..=5)
            .map(|t| {
                store
                    .insert_message(id, &msg(&lobby, t, &format!("m{t}")))
                    .expect("insert")
                    .expect("stored")
            })
            .collect();
        let page = store.messages_before(id, &lobby, ids[3], 2).expect("page");
        let bodies: Vec<_> = page.iter().map(|m| m.body.as_str()).collect();
        assert_eq!(bodies, ["m2", "m3"]);
        assert!(
            store
                .messages_before(id, &lobby, ids[0], 10)
                .expect("page")
                .is_empty()
        );
    }

    #[test]
    fn save_history_off_stores_nothing() {
        let (_dir, store) = temp_store();
        let id = store
            .add_server(&NewServer::new("A", "a", "u"))
            .expect("add")
            .id;
        let lobby = Conversation::Channel("Root".into());
        store.set_save_history(id, false).expect("toggle");
        assert!(
            !store
                .append_message(id, &msg(&lobby, 1, "x"))
                .expect("append")
        );
        assert!(store.messages(id, &lobby, 10).expect("messages").is_empty());
        store.set_save_history(id, true).expect("toggle");
        assert!(
            store
                .append_message(id, &msg(&lobby, 2, "y"))
                .expect("append")
        );
        assert!(
            !store
                .append_message(9999, &msg(&lobby, 3, "z"))
                .expect("unknown server")
        );
    }

    #[test]
    fn clearing_per_conversation_server_and_all() {
        let (_dir, store) = temp_store();
        let a = store
            .add_server(&NewServer::new("A", "a", "u"))
            .expect("a")
            .id;
        let b = store
            .add_server(&NewServer::new("B", "b", "u"))
            .expect("b")
            .id;
        let lobby = Conversation::Channel("Root/Lobby".into());
        let games = Conversation::Channel("Root/Games".into());
        for server in [a, b] {
            for conv in [&lobby, &games] {
                store
                    .append_message(server, &msg(conv, 1, "x"))
                    .expect("append");
            }
        }
        let count = |s: &Store| -> i64 {
            s.conn
                .query_row("SELECT COUNT(*) FROM chat_message", [], |r| r.get(0))
                .expect("count")
        };

        store
            .clear_conversation_history(a, &lobby, 1)
            .expect("clear conv");
        assert!(store.messages(a, &lobby, 10).expect("m").is_empty());
        assert_eq!(store.messages(a, &games, 10).expect("m").len(), 1);
        assert_eq!(store.messages(b, &lobby, 10).expect("m").len(), 1);
        assert_eq!(count(&store), 3);

        store.clear_server_history(b, 1).expect("clear server");
        assert_eq!(count(&store), 1);

        store.clear_all_history(1).expect("clear all");
        assert_eq!(count(&store), 0);
    }

    #[test]
    fn pruning_deletes_only_older_messages_and_their_dismissals() {
        let (_dir, store) = temp_store();
        let a = store
            .add_server(&NewServer::new("A", "a", "u"))
            .expect("a")
            .id;
        let b = store
            .add_server(&NewServer::new("B", "b", "u"))
            .expect("b")
            .id;
        let lobby = Conversation::Channel("Lobby".into());
        let insert = |server, at| {
            store
                .insert_message(server, &msg(&lobby, at, "x"))
                .expect("insert")
                .expect("stored")
        };
        let old_a = insert(a, 99);
        let old_b = insert(b, 50);
        let boundary = insert(a, 100);
        let newer = insert(b, 101);
        for id in [old_a, boundary] {
            store
                .dismiss_preview(id, "https://example.org/")
                .expect("dismiss");
        }

        assert_eq!(store.delete_messages_before(100).expect("prune"), 2);
        let left: Vec<i64> = store
            .messages(a, &lobby, 10)
            .expect("a")
            .into_iter()
            .chain(store.messages(b, &lobby, 10).expect("b"))
            .map(|m| m.id)
            .collect();
        assert_eq!(
            left,
            [boundary, newer],
            "a message exactly at the cutoff stays"
        );
        let flags = store
            .dismissed_previews(&[old_a, old_b, boundary])
            .expect("flags");
        assert_eq!(flags.keys().copied().collect::<Vec<_>>(), [boundary]);
        let orphans: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM dismissed_preview", [], |r| r.get(0))
            .expect("count");
        assert_eq!(orphans, 1, "flags of deleted messages are gone");
        assert_eq!(store.delete_messages_before(100).expect("again"), 0);
    }

    #[test]
    fn dismissed_previews_persist_per_message_and_link() {
        let dir = tempfile::tempdir().expect("dir");
        let (id, other) = {
            let store = Store::open(dir.path()).expect("open");
            let server = store
                .add_server(&NewServer::new("A", "a", "u"))
                .expect("add")
                .id;
            let lobby = Conversation::Channel("Lobby".into());
            let ids: Vec<i64> = (1..=2)
                .map(|t| {
                    store
                        .insert_message(server, &msg(&lobby, t, "x"))
                        .expect("insert")
                        .expect("stored")
                })
                .collect();
            store
                .dismiss_preview(ids[0], "https://b.example/")
                .expect("dismiss");
            store
                .dismiss_preview(ids[0], "https://a.example/")
                .expect("dismiss");
            store
                .dismiss_preview(ids[0], "https://a.example/")
                .expect("twice");
            store
                .dismiss_preview(9999, "https://a.example/")
                .expect("unknown message");
            (ids[0], ids[1])
        };
        let store = Store::open(dir.path()).expect("reopen");
        let flags = store.dismissed_previews(&[id, other]).expect("flags");
        assert_eq!(
            flags.get(&id).map(Vec::as_slice),
            Some(
                [
                    "https://a.example/".to_owned(),
                    "https://b.example/".to_owned()
                ]
                .as_slice()
            )
        );
        assert!(!flags.contains_key(&other));
    }
}
