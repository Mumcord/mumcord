//! Reference keys of chat messages (spec 16 FR-16.24, spec 21 FR-21.11): history sync v2 and
//! message changes point at a message by a 16-byte key over its conversation, sender and text
//! instead of an id. The engine owns the key's definition and registers the function here,
//! because this crate cannot depend on the engine; the store keeps the key next to each
//! message and finds messages by it. Private chats have a key only so their messages can be
//! edited and deleted; history sync never shares or references them.

use rusqlite::{OptionalExtension, params};

use crate::db::{Store, UnixMillis};
use crate::error::Result;
use crate::history::{ChatMessage, Conversation, NewChatMessage, message_from_row};
use crate::servers::ServerId;

/// What stands for the conversation in the reference key of a private message (FR-21.11):
/// which chat is meant follows from who sends a change and to whom.
pub const PRIVATE_REF_PART: &str = "private";

/// Computes the reference key of a message from its conversation part (the channel key, or
/// [`PRIVATE_REF_PART`]), sender and body.
pub type RefKeyFn = fn(
    conversation_part: &str,
    sender_name: &str,
    sender_cert_hash: Option<&str>,
    body: &str,
) -> [u8; 16];

/// A reference names one message; more copies than this in its time window are the same
/// person repeating the same text, which FR-16.26 treats as interchangeable.
const MAX_BY_REF: u32 = 8;

/// What the key of a stored row is computed from.
struct Unkeyed {
    id: i64,
    conversation: Conversation,
    sender_name: String,
    sender_cert_hash: Option<String>,
    body: String,
}

impl Store {
    /// Registers the function that computes reference keys. From then on every stored message
    /// gets its key; without it no keys are stored and nothing is filled.
    pub fn set_ref_key_fn(&self, f: RefKeyFn) {
        self.ref_key_fn.set(Some(f));
    }

    /// The reference key to store with `message`; `None` while no function is registered.
    pub(crate) fn ref_key_of(&self, message: &NewChatMessage) -> Option<[u8; 16]> {
        let f = self.ref_key_fn.get()?;
        Some(f(
            ref_part(&message.conversation),
            &message.sender_name,
            message.sender_cert_hash.as_deref(),
            &message.body,
        ))
    }

    /// Gives up to `limit` messages from before the key existed their reference key
    /// and returns how many; 0 when none are left or no function is registered. Meant to be
    /// called in small batches (spec 12 write rules), each one a short transaction.
    pub fn fill_ref_keys(&self, limit: u32) -> Result<usize> {
        let Some(f) = self.ref_key_fn.get() else {
            return Ok(0);
        };
        // Walks the conversations with one index seek each and looks up their unkeyed rows in
        // the `ref_key` index, so a fully keyed history costs a few seeks, not a table scan.
        let mut next_conversation = self.conn.prepare(
            "SELECT server_id, conversation_kind, conversation_key FROM chat_message
             WHERE (server_id, conversation_kind, conversation_key) > (?1, ?2, ?3)
             ORDER BY server_id, conversation_kind, conversation_key
             LIMIT 1",
        )?;
        let mut unkeyed = self.conn.prepare(
            // A deleted message has no text and so no key (spec 21): it is never filled.
            "SELECT id, conversation_kind, conversation_key, sender_name, sender_cert_hash, body
             FROM chat_message
             WHERE server_id = ?1 AND conversation_kind = ?2 AND conversation_key = ?3
               AND ref_key IS NULL AND deleted_at IS NULL
             LIMIT ?4",
        )?;
        let mut rows: Vec<Unkeyed> = Vec::new();
        let mut after: (ServerId, String, String) = (ServerId::MIN, String::new(), String::new());
        while rows.len() < limit as usize {
            let found = next_conversation
                .query_row(params![after.0, after.1, after.2], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })
                .optional()?;
            let Some(conversation) = found else {
                break;
            };
            after = conversation;
            let left = limit as usize - rows.len();
            let batch =
                unkeyed.query_map(params![after.0, after.1, after.2, left as i64], unkeyed_row)?;
            rows.extend(batch.collect::<rusqlite::Result<Vec<_>>>()?);
        }
        self.store_keys(f, &rows)
    }

    /// Like [`Store::fill_ref_keys`] for one conversation and `from <= sent_at < to`, without
    /// a limit: a sync needs the keys of the range it is working on before the background
    /// fill gets there.
    pub fn fill_ref_keys_between(
        &self,
        server: ServerId,
        conversation: &Conversation,
        from: UnixMillis,
        to: UnixMillis,
    ) -> Result<usize> {
        let Some(f) = self.ref_key_fn.get() else {
            return Ok(0);
        };
        let (kind, key) = conversation.parts();
        let rows = self
            .conn
            .prepare(
                "SELECT id, conversation_kind, conversation_key, sender_name, sender_cert_hash,
                        body
                 FROM chat_message
                 WHERE server_id = ?1 AND conversation_kind = ?2
                   AND conversation_key = ?3 AND sent_at >= ?4 AND sent_at < ?5
                   AND ref_key IS NULL AND deleted_at IS NULL",
            )?
            .query_map(params![server, kind, key, from, to], unkeyed_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        self.store_keys(f, &rows)
    }

    fn store_keys(&self, f: RefKeyFn, rows: &[Unkeyed]) -> Result<usize> {
        if rows.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare("UPDATE chat_message SET ref_key = ?2 WHERE id = ?1")?;
            for row in rows {
                let key = f(
                    ref_part(&row.conversation),
                    &row.sender_name,
                    row.sender_cert_hash.as_deref(),
                    &row.body,
                );
                stmt.execute(params![row.id, key.as_slice()])?;
            }
        }
        tx.commit()?;
        Ok(rows.len())
    }

    /// The messages of a conversation with the reference key `key` sent in `[from, to)`,
    /// oldest first, at most 8 (FR-16.25, FR-16.26: the caller picks the nearest in time).
    pub fn messages_by_ref(
        &self,
        server: ServerId,
        conversation: &Conversation,
        key: &[u8; 16],
        from: UnixMillis,
        to: UnixMillis,
    ) -> Result<Vec<ChatMessage>> {
        self.flush_pending()?;
        let (kind, conversation_key) = conversation.parts();
        let mut stmt = self.conn.prepare(
            "SELECT id, conversation_kind, conversation_key, sender_name, sender_cert_hash,
                    sent_at, body
             FROM chat_message INDEXED BY chat_message_by_ref
             WHERE server_id = ?1 AND conversation_kind = ?2 AND conversation_key = ?3
               AND ref_key = ?4 AND sent_at >= ?5 AND sent_at < ?6
             ORDER BY sent_at, id
             LIMIT ?7",
        )?;
        let rows = stmt.query_map(
            params![
                server,
                kind,
                conversation_key,
                key.as_slice(),
                from,
                to,
                MAX_BY_REF
            ],
            message_from_row,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// The conversation part of a reference key.
pub(crate) fn ref_part(conversation: &Conversation) -> &str {
    match conversation {
        Conversation::Channel(key) => key,
        Conversation::Private(_) => PRIVATE_REF_PART,
    }
}

fn unkeyed_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Unkeyed> {
    Ok(Unkeyed {
        id: row.get(0)?,
        conversation: Conversation::from_parts(&row.get::<_, String>(1)?, row.get(2)?)?,
        sender_name: row.get(3)?,
        sender_cert_hash: row.get(4)?,
        body: row.get(5)?,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::NewServer;
    use crate::db::tests::temp_store;

    /// A stand-in for the engine's key: different for every channel, sender and body.
    pub(crate) fn test_key(channel: &str, name: &str, cert: Option<&str>, body: &str) -> [u8; 16] {
        let mut key = [0u8; 16];
        let parts = [channel, cert.unwrap_or(name), body];
        let bytes = parts.iter().flat_map(|part| part.bytes().chain([0]));
        for (i, byte) in bytes.enumerate() {
            key[i % 16] = key[i % 16].wrapping_mul(31).wrapping_add(byte);
        }
        key
    }

    fn other_key(_: &str, _: &str, _: Option<&str>, _: &str) -> [u8; 16] {
        [7; 16]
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

    fn key_of(message: &NewChatMessage) -> [u8; 16] {
        test_key(
            ref_part(&message.conversation),
            &message.sender_name,
            message.sender_cert_hash.as_deref(),
            &message.body,
        )
    }

    fn server(store: &Store, label: &str) -> ServerId {
        store
            .add_server(&NewServer {
                label: label.into(),
                address: "localhost".into(),
                port: 64738,
                username: "Tester".into(),
                save_history: true,
                identity_id: None,
            })
            .expect("server")
            .id
    }

    fn stored_key(store: &Store, id: i64) -> Option<Vec<u8>> {
        store.flush_pending().expect("flush");
        store
            .conn
            .query_row(
                "SELECT ref_key FROM chat_message WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .expect("row")
    }

    fn unkeyed_count(store: &Store) -> i64 {
        store
            .conn
            .query_row(
                "SELECT count(*) FROM chat_message WHERE ref_key IS NULL",
                [],
                |r| r.get(0),
            )
            .expect("count")
    }

    /// A store with messages from before the key function was registered.
    fn store_with_old_rows(
        rows: &[NewChatMessage],
    ) -> (tempfile::TempDir, Store, ServerId, Vec<i64>) {
        let (dir, store) = temp_store();
        let id = server(&store, "Test");
        let ids = rows
            .iter()
            .map(|m| store.insert_message(id, m).expect("insert").expect("id"))
            .collect();
        store.flush_pending().expect("flush");
        store.set_ref_key_fn(test_key);
        (dir, store, id, ids)
    }

    #[test]
    fn without_a_function_no_key_is_stored_and_nothing_is_filled() {
        let (_dir, store) = temp_store();
        let id = server(&store, "Test");
        let live = store.insert_message(id, &msg(lobby(), 1, "a")).expect("a");
        assert_eq!(stored_key(&store, live.expect("id")), None);
        assert_eq!(store.fill_ref_keys(10).expect("fill"), 0);
        assert_eq!(
            store
                .fill_ref_keys_between(id, &lobby(), 0, 10)
                .expect("fill"),
            0
        );
    }

    #[test]
    fn channel_messages_get_their_key_on_every_insert_path() {
        let (_dir, store) = temp_store();
        store.set_ref_key_fn(test_key);
        let id = server(&store, "Test");
        let live = msg(lobby(), 1, "live");
        let live_id = store.insert_message(id, &live).expect("live").expect("id");
        assert_eq!(stored_key(&store, live_id), Some(key_of(&live).to_vec()));
        let synced = msg(lobby(), 2, "synced");
        let synced_id = store
            .insert_synced_message(id, &synced, "Bob", false)
            .expect("synced")
            .expect("id");
        assert_eq!(
            stored_key(&store, synced_id),
            Some(key_of(&synced).to_vec())
        );
        assert!(store.append_message(id, &msg(lobby(), 3, "x")).expect("x"));
        assert_eq!(unkeyed_count(&store), 0);
    }

    #[test]
    fn private_messages_get_a_key_with_the_fixed_conversation_part() {
        let (_dir, store) = temp_store();
        store.set_ref_key_fn(test_key);
        let id = server(&store, "Test");
        let private = Conversation::Private("bb".into());
        let live = store
            .insert_message(id, &msg(private.clone(), 1, "hi"))
            .expect("live")
            .expect("id");
        let expected = test_key(PRIVATE_REF_PART, "Alice", Some("aa"), "hi");
        assert_eq!(stored_key(&store, live), Some(expected.to_vec()));
        // The partner is not part of the key: the same text to someone else has the same one.
        let other = store
            .insert_message(id, &msg(Conversation::Private("cc".into()), 1, "hi"))
            .expect("other")
            .expect("id");
        assert_eq!(stored_key(&store, other), Some(expected.to_vec()));
        store.set_message_body(live, "hi!").expect("body");
        assert_eq!(
            stored_key(&store, live),
            Some(test_key(PRIVATE_REF_PART, "Alice", Some("aa"), "hi!").to_vec())
        );
        let found = store
            .messages_by_ref(id, &private, &expected, 0, 10)
            .expect("by ref");
        assert!(found.is_empty(), "the edited row has a new key");
    }

    #[test]
    fn the_fills_cover_private_chats() {
        let private = Conversation::Private("bb".into());
        let rows = [
            msg(private.clone(), 1, "one"),
            msg(private.clone(), 5, "two"),
            msg(Conversation::Private("cc".into()), 1, "three"),
        ];
        let (_dir, store, id, ids) = store_with_old_rows(&rows);
        assert_eq!(
            store
                .fill_ref_keys_between(id, &private, 0, 5)
                .expect("range"),
            1
        );
        assert_eq!(stored_key(&store, ids[0]), Some(key_of(&rows[0]).to_vec()));
        assert_eq!(store.fill_ref_keys(10).expect("fill"), 2);
        assert_eq!(unkeyed_count(&store), 0);
    }

    #[test]
    fn a_new_body_gets_a_new_key() {
        let (_dir, store) = temp_store();
        store.set_ref_key_fn(test_key);
        let id = server(&store, "Test");
        let before = msg(lobby(), 1, "waiting for an image");
        let row = store.insert_message(id, &before).expect("a").expect("id");
        store.set_message_body(row, "with the image").expect("body");
        let after = msg(lobby(), 1, "with the image");
        assert_ne!(key_of(&before), key_of(&after));
        assert_eq!(stored_key(&store, row), Some(key_of(&after).to_vec()));
        store.set_message_body(row + 100, "nobody").expect("no row");
    }

    #[test]
    fn the_fill_works_in_batches_until_nothing_is_left() {
        let rows: Vec<_> = (0..3)
            .map(|t| msg(lobby(), t, &format!("lobby {t}")))
            .chain((0..2).map(|t| msg(Conversation::Channel("Games".into()), t, "games")))
            .chain([msg(Conversation::Private("bb".into()), 0, "private")])
            .collect();
        let (_dir, store, id, ids) = store_with_old_rows(&rows);
        let other = server(&store, "Other");
        store.ref_key_fn.set(None);
        let far = msg(lobby(), 9, "other server");
        let far_id = store.insert_message(other, &far).expect("far").expect("id");
        store.flush_pending().expect("flush");
        store.set_ref_key_fn(test_key);
        assert_eq!(unkeyed_count(&store), 7);

        assert_eq!(store.fill_ref_keys(4).expect("first"), 4);
        assert_eq!(unkeyed_count(&store), 3);
        assert_eq!(store.fill_ref_keys(4).expect("second"), 3);
        assert_eq!(store.fill_ref_keys(4).expect("done"), 0);
        for (row, message) in ids.iter().zip(&rows) {
            assert_eq!(stored_key(&store, *row), Some(key_of(message).to_vec()));
        }
        assert_eq!(stored_key(&store, far_id), Some(key_of(&far).to_vec()));
        assert_eq!(store.messages(id, &lobby(), 10).expect("kept").len(), 3);
    }

    #[test]
    fn the_fill_keeps_keys_that_are_already_there() {
        let rows = [msg(lobby(), 1, "old")];
        let (_dir, store, id, ids) = store_with_old_rows(&rows);
        let new = store
            .insert_message(id, &msg(lobby(), 2, "new"))
            .expect("new")
            .expect("id");
        store.flush_pending().expect("flush");
        // Only a row without a key is touched, so a different function shows what was filled.
        store.set_ref_key_fn(other_key);
        assert_eq!(store.fill_ref_keys(10).expect("fill"), 1);
        assert_eq!(stored_key(&store, ids[0]), Some(vec![7; 16]));
        assert_eq!(
            stored_key(&store, new),
            Some(key_of(&msg(lobby(), 2, "new")).to_vec())
        );
    }

    #[test]
    fn the_range_fill_covers_one_conversation_and_a_half_open_range() {
        let rows: Vec<_> = [10, 20, 30, 40]
            .into_iter()
            .map(|t| msg(lobby(), t, "x"))
            .chain([msg(Conversation::Channel("Games".into()), 20, "x")])
            .collect();
        let (_dir, store, id, ids) = store_with_old_rows(&rows);
        assert_eq!(
            store
                .fill_ref_keys_between(id, &lobby(), 20, 40)
                .expect("fill"),
            2
        );
        let filled: Vec<bool> = ids
            .iter()
            .map(|row| stored_key(&store, *row).is_some())
            .collect();
        assert_eq!(filled, [false, true, true, false, false]);
        assert_eq!(
            store
                .fill_ref_keys_between(id, &lobby(), 20, 40)
                .expect("again"),
            0
        );
        assert_eq!(
            store
                .fill_ref_keys_between(id + 1, &lobby(), 0, 100)
                .expect("other server"),
            0
        );
        assert_eq!(store.fill_ref_keys(10).expect("rest"), 3);
    }

    #[test]
    fn messages_are_found_by_reference_in_a_half_open_range_oldest_first() {
        let (_dir, store) = temp_store();
        store.set_ref_key_fn(test_key);
        let id = server(&store, "Test");
        let other = server(&store, "Other");
        let games = Conversation::Channel("Games".into());
        // Inserted out of order: the result is sorted by send time, not by id.
        for t in [30, 10, 40, 20] {
            store
                .append_message(id, &msg(lobby(), t, "ok"))
                .expect("ok");
        }
        store
            .append_message(id, &msg(lobby(), 25, "else"))
            .expect("else");
        store
            .append_message(other, &msg(lobby(), 20, "ok"))
            .expect("other server");
        // Not flushed: the query has to see queued messages too.
        let key = key_of(&msg(lobby(), 0, "ok"));
        let times = |server, conversation: &Conversation, key: &[u8; 16], from, to| {
            store
                .messages_by_ref(server, conversation, key, from, to)
                .expect("by ref")
                .iter()
                .map(|m| (m.sent_at, m.body.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            times(id, &lobby(), &key, 20, 40),
            [(20, "ok".to_owned()), (30, "ok".to_owned())]
        );
        assert_eq!(times(id, &lobby(), &key, 0, 100).len(), 4);
        assert_eq!(times(other, &lobby(), &key, 0, 100).len(), 1);
        assert!(times(id, &games, &key, 0, 100).is_empty());
        assert!(times(id, &lobby(), &[1; 16], 0, 100).is_empty());
        // The same text in another channel has another key and its own conversation.
        store
            .append_message(id, &msg(games.clone(), 20, "ok"))
            .expect("games");
        let games_key = key_of(&msg(games.clone(), 0, "ok"));
        assert_eq!(times(id, &games, &games_key, 0, 100).len(), 1);
        assert!(times(id, &lobby(), &games_key, 0, 100).is_empty());
    }

    #[test]
    fn at_most_eight_messages_come_back_for_one_reference() {
        let (_dir, store) = temp_store();
        store.set_ref_key_fn(test_key);
        let id = server(&store, "Test");
        for t in 0..12 {
            store
                .append_message(id, &msg(lobby(), t, "ok"))
                .expect("ok");
        }
        let key = key_of(&msg(lobby(), 0, "ok"));
        let found = store
            .messages_by_ref(id, &lobby(), &key, 0, 100)
            .expect("by ref");
        let times: Vec<_> = found.iter().map(|m| m.sent_at).collect();
        assert_eq!(times, [0, 1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn the_queries_use_the_reference_index() {
        let (_dir, store) = temp_store();
        let plan = |sql: &str| -> String {
            store
                .conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .expect("prepare")
                .query_map([], |row| row.get::<_, String>(3))
                .expect("plan")
                .collect::<rusqlite::Result<Vec<_>>>()
                .expect("rows")
                .join("; ")
        };
        let unkeyed = plan(
            "SELECT id FROM chat_message
             WHERE server_id = 1 AND conversation_kind = 'channel' AND conversation_key = 'a'
               AND ref_key IS NULL LIMIT 5",
        );
        assert!(unkeyed.contains("chat_message_by_ref"), "{unkeyed}");
        let conversations = plan(
            "SELECT server_id, conversation_kind, conversation_key FROM chat_message
             WHERE (server_id, conversation_kind, conversation_key) > (1, 'channel', 'a')
             ORDER BY server_id, conversation_kind, conversation_key LIMIT 1",
        );
        assert!(
            conversations.contains("USING COVERING INDEX"),
            "{conversations}"
        );
        assert!(!conversations.contains("TEMP B-TREE"), "{conversations}");
    }
}
