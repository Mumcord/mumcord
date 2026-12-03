//! Local full-text search over the chat history (spec 16 FR-16.32, section 7). Every
//! message of a channel or private chat has its plain text in `chat_message_fts`, an FTS5
//! table with the trigram tokenizer, so a query finds any substring of at least 3 characters
//! in every language, independent of case. The plain text is defined by the engine (the
//! normalization of the history hash), so the engine registers the function here, like the
//! reference key. While it is registered, every message write indexes the text; the rows
//! from before the index existed are added by a background build in small batches. Deleted
//! messages and messages without text are never in the index; the triggers of migration v36
//! drop an entry when its row goes or its text changes (spec 21 FR-21.42).

use rusqlite::{Connection, params};

use crate::db::{Store, UnixMillis};
use crate::error::Result;
use crate::history::{ChatMessage, Conversation};
use crate::servers::ServerId;

/// Computes the plain text the index holds for a stored body; empty when the body has no
/// text (only a picture, for example), and then the message is not indexed.
pub type SearchTextFn = fn(body: &str) -> String;

/// One message that contains every term, with the plain text the terms were found in, from
/// which the caller cuts the excerpt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub message: ChatMessage,
    pub text: String,
}

/// One page of hits, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchPage {
    pub hits: Vec<SearchHit>,
    /// `(sent_at, id)` of the last hit when more hits exist: pass it as `before` to get the
    /// next page. `None` when this page holds the last hit.
    pub next: Option<(UnixMillis, i64)>,
}

/// Adds `text` as the entry of message `id`, unless the message is deleted or already
/// indexed. Runs inside the caller's transaction, right after the row was written.
fn index_text(conn: &Connection, id: i64, text: &str) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO chat_message_fts (rowid, text)
         SELECT id, ?2 FROM chat_message
         WHERE id = ?1 AND deleted_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM chat_message_fts WHERE rowid = ?1)",
    )?
    .execute(params![id, text])?;
    Ok(())
}

/// The FTS5 query for `terms`: each term one phrase, so it matches as a substring, and all
/// of them required. Quotes inside a term are doubled, the FTS5 escape inside a phrase.
fn match_query(terms: &[String]) -> String {
    terms
        .iter()
        .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" AND ")
}

impl Store {
    /// Registers the function that gives the plain text of a body. From then on every
    /// stored, synced or edited message is indexed; without it nothing is indexed or built.
    pub fn set_search_text_fn(&self, f: SearchTextFn) {
        self.search_text_fn.set(Some(f));
    }

    /// Indexes the body of message `id` after it was written in `conn`'s transaction; does
    /// nothing while no function is registered or when the body has no text.
    pub(crate) fn index_message(&self, conn: &Connection, id: i64, body: &str) -> Result<()> {
        let Some(f) = self.search_text_fn.get() else {
            return Ok(());
        };
        let text = f(body);
        if !text.is_empty() {
            index_text(conn, id, &text)?;
        }
        Ok(())
    }

    /// Indexes up to `limit` messages the background build has not reached yet and returns
    /// how many rows it went through; 0 when the newest message is reached (the build is
    /// then complete) or no function is registered. Meant to be called in small batches
    /// (spec 12 write rules), each one a short transaction. The progress is kept, so the
    /// next start goes on from there; messages written in between are walked again but are
    /// already indexed and cost one lookup each.
    pub fn fill_search_index(&self, limit: u32) -> Result<usize> {
        let Some(f) = self.search_text_fn.get() else {
            return Ok(0);
        };
        let filled_to: i64 =
            self.conn
                .query_row("SELECT filled_to FROM chat_search_fill", [], |row| {
                    row.get(0)
                })?;
        let rows: Vec<(i64, String)> = self
            .conn
            .prepare(
                "SELECT id, body FROM chat_message
                 WHERE id > ?1 AND deleted_at IS NULL
                 ORDER BY id
                 LIMIT ?2",
            )?
            .query_map(params![filled_to, limit], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let Some(&(last, _)) = rows.last() else {
            self.search_fill_done.set(true);
            return Ok(0);
        };
        let tx = self.conn.unchecked_transaction()?;
        for (id, body) in &rows {
            let text = f(body);
            if !text.is_empty() {
                index_text(&tx, *id, &text)?;
            }
        }
        tx.execute("UPDATE chat_search_fill SET filled_to = ?1", [last])?;
        tx.commit()?;
        Ok(rows.len())
    }

    /// Whether the background build has reached the newest message, so a search covers the
    /// whole history. Until then a search finds only what is indexed so far, and the UI says
    /// so (spec 16 section 7).
    pub fn search_index_complete(&self) -> bool {
        self.search_fill_done.get()
    }

    /// The messages of a conversation whose plain text contains every one of `terms` as a
    /// substring, case folded (FR-16.32), newest first; at most `limit`, and only those sent
    /// before the `(sent_at, id)` cursor `before` when given. Callers pass 1 to 8 terms of at
    /// least 3 characters each; shorter terms find nothing. Deleted messages are never hits.
    pub fn search_messages(
        &self,
        server: ServerId,
        conversation: &Conversation,
        terms: &[String],
        before: Option<(UnixMillis, i64)>,
        limit: u32,
    ) -> Result<SearchPage> {
        if terms.is_empty() || limit == 0 {
            return Ok(SearchPage {
                hits: Vec::new(),
                next: None,
            });
        }
        self.flush_pending()?;
        let (kind, key) = conversation.parts();
        let scope = self.history_scope(server, conversation)?;
        let (before_at, before_id) = before.unwrap_or((UnixMillis::MAX, i64::MAX));
        // CROSS JOIN keeps the index first: otherwise SQLite may walk the conversation by
        // time and run the full-text match once per message, which takes seconds on a large
        // history. Index first, the slowest case (a term in every message) stays well under
        // the 200 ms of spec 16 section 9.
        let mut stmt = self.conn.prepare(
            "SELECT m.id, m.conversation_kind, m.conversation_key, m.sender_name,
                    m.sender_cert_hash, m.sent_at, m.body, f.text
             FROM chat_message_fts f
             CROSS JOIN chat_message m ON m.id = f.rowid
             WHERE chat_message_fts MATCH ?1
               AND (?2 IS NULL OR m.server_id = ?2) AND m.conversation_kind = ?3
               AND m.conversation_key = ?4 AND m.deleted_at IS NULL
               AND (m.sent_at < ?5 OR (m.sent_at = ?5 AND m.id < ?6))
             ORDER BY m.sent_at DESC, m.id DESC
             LIMIT ?7",
        )?;
        let mut hits = stmt
            .query_map(
                params![
                    match_query(terms),
                    scope,
                    kind,
                    key,
                    before_at,
                    before_id,
                    i64::from(limit) + 1
                ],
                |row| {
                    Ok(SearchHit {
                        message: crate::history::message_from_row(row)?,
                        text: row.get(7)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let more = hits.len() > limit as usize;
        hits.truncate(limit as usize);
        let next = more
            .then(|| hits.last().map(|hit| (hit.message.sent_at, hit.message.id)))
            .flatten();
        Ok(SearchPage { hits, next })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use rusqlite::Connection;

    use super::*;
    use crate::db::tests::temp_store;
    use crate::{NewChatMessage, NewServer};

    /// Stands in for the engine's plain text: drops tags, and is empty without text.
    fn test_text(body: &str) -> String {
        let mut text = String::new();
        let mut in_tag = false;
        for c in body.chars() {
            match c {
                '<' => in_tag = true,
                '>' => in_tag = false,
                c if !in_tag => text.push(c),
                _ => {}
            }
        }
        text.trim().to_owned()
    }

    fn lobby() -> Conversation {
        Conversation::Channel("Lobby".into())
    }

    fn msg(conversation: &Conversation, sent_at: UnixMillis, body: &str) -> NewChatMessage {
        NewChatMessage {
            conversation: conversation.clone(),
            sender_name: "Alice".into(),
            sender_cert_hash: Some("aa".into()),
            sent_at,
            body: body.into(),
        }
    }

    fn add_server(store: &Store, label: &str) -> ServerId {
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

    fn indexed_store() -> (tempfile::TempDir, Store, ServerId) {
        let (dir, store) = temp_store();
        store.set_search_text_fn(test_text);
        let server = add_server(&store, "Test");
        (dir, store, server)
    }

    fn insert(store: &Store, server: ServerId, message: &NewChatMessage) -> i64 {
        let id = store
            .insert_message(server, message)
            .expect("insert")
            .expect("stored");
        store.flush_pending().expect("flush");
        id
    }

    fn terms(query: &[&str]) -> Vec<String> {
        query.iter().map(|t| (*t).to_owned()).collect()
    }

    fn found(store: &Store, server: ServerId, query: &[&str]) -> Vec<String> {
        store
            .search_messages(server, &lobby(), &terms(query), None, 100)
            .expect("search")
            .hits
            .into_iter()
            .map(|hit| hit.text)
            .collect()
    }

    fn entries(store: &Store) -> i64 {
        store
            .conn
            .query_row("SELECT count(*) FROM chat_message_fts", [], |row| {
                row.get(0)
            })
            .expect("count")
    }

    fn entry(store: &Store, id: i64) -> Option<String> {
        store
            .conn
            .query_row(
                "SELECT text FROM chat_message_fts WHERE rowid = ?1",
                [id],
                |row| row.get(0),
            )
            .ok()
    }

    /// The bundled SQLite must offer FTS5 with the trigram tokenizer (spec 16 section 8):
    /// substring matches in any language, independent of case.
    #[test]
    fn the_bundled_sqlite_has_fts5_with_the_trigram_tokenizer() {
        let conn = Connection::open_in_memory().expect("open");
        conn.execute_batch(
            "CREATE VIRTUAL TABLE t USING fts5(text, tokenize = 'trigram');
             INSERT INTO t (rowid, text) VALUES (1, 'Hello Wonderful World');
             INSERT INTO t (rowid, text) VALUES (2, '今日は良い天気です');",
        )
        .expect("fts5 trigram");
        let hits = |query: &str| -> Vec<i64> {
            conn.prepare("SELECT rowid FROM t WHERE t MATCH ?1 ORDER BY rowid")
                .expect("prepare")
                .query_map([query], |row| row.get(0))
                .expect("query")
                .collect::<rusqlite::Result<_>>()
                .expect("rows")
        };
        assert_eq!(hits("\"nderf\""), vec![1], "substring inside a word");
        assert_eq!(hits("\"WONDER\""), vec![1], "case-insensitive");
        assert_eq!(hits("\"良い天\""), vec![2], "text without spaces");
        assert!(hits("\"absent\"").is_empty());
    }

    #[test]
    fn live_messages_are_indexed_as_plain_text_unless_they_have_none() {
        let (_dir, store, server) = indexed_store();
        let text = insert(&store, server, &msg(&lobby(), 1, "<b>Hello</b> there"));
        let picture = insert(&store, server, &msg(&lobby(), 2, "<img src=\"x\">"));
        let private = Conversation::Private("bb".into());
        let pm = insert(&store, server, &msg(&private, 3, "secret plan"));
        assert_eq!(entry(&store, text).as_deref(), Some("Hello there"));
        assert_eq!(entry(&store, picture), None, "no text, no entry");
        assert_eq!(entry(&store, pm).as_deref(), Some("secret plan"));
        let hits = store
            .search_messages(server, &private, &terms(&["plan"]), None, 10)
            .expect("search");
        assert_eq!(hits.hits.len(), 1, "private chats are searchable too");
    }

    #[test]
    fn nothing_is_indexed_without_a_registered_function() {
        let (_dir, store) = temp_store();
        let server = add_server(&store, "Test");
        insert(&store, server, &msg(&lobby(), 1, "hello"));
        assert_eq!(entries(&store), 0);
        assert_eq!(store.fill_search_index(10).expect("fill"), 0);
        assert!(!store.search_index_complete());
    }

    #[test]
    fn synced_messages_and_body_updates_are_indexed() {
        let (_dir, store, server) = indexed_store();
        let id = store
            .insert_synced_message(server, &msg(&lobby(), 1, "<img src=\"x\">"), "Bob", false)
            .expect("synced")
            .expect("stored");
        assert_eq!(entry(&store, id), None);
        store
            .set_message_body(id, "caption <img src=\"data:image/png;base64,AA==\">")
            .expect("body");
        assert_eq!(entry(&store, id).as_deref(), Some("caption"));
        store.set_message_body(id, "new words").expect("body");
        assert_eq!(entry(&store, id).as_deref(), Some("new words"));
        assert_eq!(found(&store, server, &["caption"]), Vec::<String>::new());
    }

    #[test]
    fn an_edit_reindexes_and_a_deletion_removes_the_entry() {
        let (_dir, store, server) = indexed_store();
        let id = insert(&store, server, &msg(&lobby(), 1, "first version"));
        assert!(
            store
                .apply_message_edit(id, "second version", 2, 1, &[])
                .expect("edit")
        );
        assert_eq!(entry(&store, id).as_deref(), Some("second version"));
        assert!(found(&store, server, &["first"]).is_empty());
        assert!(store.apply_message_deletion(id, 3, &[]).expect("delete"));
        assert_eq!(entry(&store, id), None);
        assert!(found(&store, server, &["second"]).is_empty());
    }

    #[test]
    fn clearing_removing_and_pruning_drop_the_entries() {
        let (_dir, store, server) = indexed_store();
        let other = Conversation::Channel("Other".into());
        insert(&store, server, &msg(&lobby(), 10, "lobby talk"));
        insert(&store, server, &msg(&other, 10, "other talk"));
        store
            .clear_conversation_history(server, &lobby(), 20)
            .expect("clear");
        assert_eq!(entries(&store), 1);
        store.clear_server_history(server, 20).expect("clear");
        assert_eq!(entries(&store), 0);

        insert(&store, server, &msg(&lobby(), 5, "old talk"));
        insert(&store, server, &msg(&lobby(), 50, "new talk"));
        assert_eq!(store.delete_messages_before(30).expect("prune"), 1);
        assert_eq!(found(&store, server, &["talk"]), ["new talk"]);

        let second = add_server(&store, "Second");
        insert(&store, second, &msg(&lobby(), 60, "second talk"));
        store
            .remove_server(second, &crate::SecretStore::in_memory())
            .expect("remove");
        assert_eq!(entries(&store), 1);
        store.clear_all_history(70).expect("clear all");
        assert_eq!(entries(&store), 0);
    }

    #[test]
    fn every_term_must_match_as_a_case_insensitive_substring() {
        let (_dir, store, server) = indexed_store();
        insert(&store, server, &msg(&lobby(), 1, "The Quick brown fox"));
        insert(&store, server, &msg(&lobby(), 2, "a quick reply"));
        insert(&store, server, &msg(&lobby(), 3, "東京タワーに行きました"));
        insert(
            &store,
            server,
            &msg(&lobby(), 4, "she said \"hello\" twice"),
        );
        assert_eq!(
            found(&store, server, &["QUICK"]),
            ["a quick reply", "The Quick brown fox"],
            "newest first"
        );
        assert_eq!(
            found(&store, server, &["uic", "row"]),
            ["The Quick brown fox"]
        );
        assert!(found(&store, server, &["quick", "absent"]).is_empty());
        assert_eq!(
            found(&store, server, &["タワー"]),
            ["東京タワーに行きました"]
        );
        assert_eq!(
            found(&store, server, &["\"hello\""]),
            ["she said \"hello\" twice"]
        );
        assert!(
            found(&store, server, &["AND", "OR*"]).is_empty(),
            "no operators"
        );
    }

    #[test]
    fn search_stays_in_its_conversation_and_pages_by_cursor() {
        let (_dir, store, server) = indexed_store();
        let other = Conversation::Channel("Other".into());
        insert(&store, server, &msg(&other, 1, "match elsewhere"));
        let ids: Vec<i64> = (0..5)
            .map(|t| insert(&store, server, &msg(&lobby(), 100, &format!("match {t}"))))
            .collect();
        let page = |before| {
            store
                .search_messages(server, &lobby(), &terms(&["match"]), before, 2)
                .expect("search")
        };
        let first = page(None);
        let first_ids: Vec<i64> = first.hits.iter().map(|h| h.message.id).collect();
        assert_eq!(first_ids, [ids[4], ids[3]], "same time: newest id first");
        assert_eq!(first.next, Some((100, ids[3])));
        let second = page(first.next);
        let second_ids: Vec<i64> = second.hits.iter().map(|h| h.message.id).collect();
        assert_eq!(second_ids, [ids[2], ids[1]]);
        let last = page(second.next);
        assert_eq!(last.hits.len(), 1);
        assert_eq!(last.hits[0].message.id, ids[0]);
        assert_eq!(last.hits[0].message.sender_cert_hash.as_deref(), Some("aa"));
        assert_eq!(last.next, None);
    }

    #[test]
    fn the_background_build_indexes_old_rows_in_batches() {
        let (_dir, store) = temp_store();
        let server = add_server(&store, "Test");
        for t in 0..5 {
            insert(&store, server, &msg(&lobby(), t, &format!("old {t}")));
        }
        let gone = insert(&store, server, &msg(&lobby(), 9, "to be deleted"));
        insert(&store, server, &msg(&lobby(), 10, "<img src=\"x\">"));
        assert!(store.apply_message_deletion(gone, 11, &[]).expect("delete"));
        // Written before the function is registered, like rows from before the update.
        store.set_search_text_fn(test_text);
        let live = insert(&store, server, &msg(&lobby(), 12, "old but live"));
        assert_eq!(entries(&store), 1);

        assert_eq!(store.fill_search_index(3).expect("first"), 3);
        assert!(!store.search_index_complete());
        assert_eq!(found(&store, server, &["old"]).len(), 4, "partial results");
        assert_eq!(store.fill_search_index(3).expect("second"), 3);
        assert_eq!(store.fill_search_index(3).expect("third"), 1);
        assert!(!store.search_index_complete());
        assert_eq!(store.fill_search_index(3).expect("done"), 0);
        assert!(store.search_index_complete());
        assert_eq!(entries(&store), 6, "5 old texts and the live one, once");
        assert_eq!(entry(&store, live).as_deref(), Some("old but live"));
        assert_eq!(entry(&store, gone), None);
    }

    /// Spec 16 section 9: local search within 200 ms on 100 000 messages. Run with
    /// `cargo test --release -p mumcord-store -- --ignored search_is_fast`.
    #[test]
    #[ignore = "timing test, run in release"]
    fn search_is_fast_on_100_000_messages() {
        let (_dir, store, server) = indexed_store();
        let words = [
            "hello", "world", "game", "tonight", "server", "music", "voice", "anyone", "ready",
            "match", "later", "thanks",
        ];
        for t in 0..100_000_i64 {
            let i = t as usize;
            let body = format!(
                "{} {} {} message number {t}",
                words[i % words.len()],
                words[(i / 7) % words.len()],
                words[(i / 13) % words.len()]
            );
            store
                .insert_message(server, &msg(&lobby(), t, &body))
                .expect("insert");
            if t % 1000 == 999 {
                store.flush_pending().expect("flush");
            }
        }
        store.flush_pending().expect("flush");
        // "mes" is in every message: the slowest case, every row matches and is sorted.
        let queries = [
            &["hello"][..],
            &["game", "tonight"],
            &["number 4242"],
            &["mes"],
            &["absent"],
        ];
        for query in queries {
            // The best of a few runs, so a busy test machine does not decide the result.
            let took = (0..5)
                .map(|_| {
                    let start = Instant::now();
                    store
                        .search_messages(server, &lobby(), &terms(query), None, 50)
                        .expect("search");
                    start.elapsed()
                })
                .min()
                .expect("runs");
            println!("{query:?}: {took:?}");
            assert!(took.as_millis() < 200, "{query:?} took {took:?}");
        }
    }
}
