//! Store side of the history sync between Mumcord clients (FR-1.60, QA.48): time-range
//! queries for summaries and hash lists, and inserting messages that came from another
//! person's history together with that person's name.

use std::collections::HashMap;

use rusqlite::{OptionalExtension, params};

use crate::db::{Store, UnixMillis};
use crate::error::Result;
use crate::history::{ChatMessage, Conversation, NewChatMessage, message_from_row};
use crate::servers::ServerId;

/// Count and time span of the stored messages of a conversation in a time range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RangeSummary {
    pub count: u64,
    /// `sent_at` of the oldest and newest message; `None` when the range is empty.
    pub oldest: Option<UnixMillis>,
    pub newest: Option<UnixMillis>,
}

/// Where a message from someone's history came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncedOrigin {
    /// Display name of the holder it came from.
    pub holder: String,
    /// The holder did not receive it live itself but had it from someone else's history
    /// (spec 16 FR-16.52).
    pub second_hand: bool,
}

impl Store {
    /// Stores a message from another person's history, remembering whose (`holder`) and
    /// whether that holder only had it from someone else (`second_hand`, FR-16.52). Like
    /// [`Store::insert_message`], nothing is stored while the server's "Save history" switch
    /// is off; returns the new id, or `None` when not stored.
    pub fn insert_synced_message(
        &self,
        server: ServerId,
        message: &NewChatMessage,
        holder: &str,
        second_hand: bool,
    ) -> Result<Option<i64>> {
        // Pending live messages hold ids ahead of `MAX(id)`; flush them first so the
        // auto-increment id cannot collide with a queued one.
        self.flush_pending()?;
        let (kind, key) = message.conversation.parts();
        let ref_key = self.ref_key_of(message);
        let inserted = self.conn.execute(
            "INSERT INTO chat_message
                 (server_id, conversation_kind, conversation_key, sender_name, sender_cert_hash,
                  sent_at, body, synced_from, ref_key, second_hand)
             SELECT id, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10 FROM saved_server
             WHERE id = ?1 AND save_history = 1",
            params![
                server,
                kind,
                key,
                message.sender_name,
                message.sender_cert_hash,
                message.sent_at,
                message.body,
                holder,
                ref_key.as_ref().map(<[u8; 16]>::as_slice),
                second_hand,
            ],
        )?;
        // This direct insert took an auto-increment id; forget the queued-message counter so
        // the next queued message re-derives from `MAX(id)` and cannot collide.
        *self.next_message_id.borrow_mut() = None;
        if inserted == 0 {
            return Ok(None);
        }
        let id = self.conn.last_insert_rowid();
        self.index_message(&self.conn, id, &message.body)?;
        Ok(Some(id))
    }

    /// When the user last cleared the history of the channel `channel_key` on `server`, by
    /// clearing that channel, the server or all history (issue #119). History sync takes
    /// nothing from before this moment, so deleted messages do not come back.
    pub fn history_cleared_at(
        &self,
        server: ServerId,
        channel_key: &str,
    ) -> Result<Option<UnixMillis>> {
        Ok(self.conn.query_row(
            "SELECT MAX(cleared_at) FROM history_cleared
             WHERE (server_id IS NULL OR server_id = ?1)
               AND (channel_key IS NULL OR channel_key = ?2)",
            params![server, channel_key],
            |row| row.get(0),
        )?)
    }

    /// Remembers a "clear history" (`None`: all servers or all channels). Older marks the new
    /// one covers are dropped, so the table stays as small as the number of clears.
    pub(crate) fn mark_cleared(
        &self,
        server: Option<ServerId>,
        channel_key: Option<&str>,
        at: UnixMillis,
    ) -> Result<()> {
        self.conn.execute(
            "DELETE FROM history_cleared
             WHERE (?1 IS NULL OR server_id = ?1) AND (?2 IS NULL OR channel_key = ?2)",
            params![server, channel_key],
        )?;
        self.conn.execute(
            "INSERT INTO history_cleared (server_id, channel_key, cleared_at)
             VALUES (?1, ?2, ?3)",
            params![server, channel_key, at],
        )?;
        Ok(())
    }

    /// The newest `limit` messages of a conversation sent in `[from, to)`, oldest first.
    /// History sync reads what it holds and shares through this and the two queries below. Left
    /// out of all three, so they are never offered to others: a deleted message's placeholder,
    /// and a message from the server itself (empty sender name, spec 24 FR-24.24), which others
    /// would otherwise receive as written by a person.
    pub fn messages_between(
        &self,
        server: ServerId,
        conversation: &Conversation,
        from: UnixMillis,
        to: UnixMillis,
        limit: u32,
    ) -> Result<Vec<ChatMessage>> {
        self.flush_pending()?;
        let (kind, key) = conversation.parts();
        let mut stmt = self.conn.prepare(
            "SELECT * FROM (
                 SELECT id, conversation_kind, conversation_key, sender_name, sender_cert_hash,
                        sent_at, body
                 FROM chat_message
                 WHERE server_id = ?1 AND conversation_kind = ?2 AND conversation_key = ?3
                   AND sent_at >= ?4 AND sent_at < ?5 AND deleted_at IS NULL AND sender_name <> ''
                 ORDER BY sent_at DESC, id DESC
                 LIMIT ?6)
             ORDER BY sent_at, id",
        )?;
        let rows = stmt.query_map(
            params![server, kind, key, from, to, limit],
            message_from_row,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The oldest `limit` messages of a conversation sent in `[from, to)`, oldest first: the
    /// forward direction of a history `list` (spec 16, FR-16.27).
    pub fn messages_from(
        &self,
        server: ServerId,
        conversation: &Conversation,
        from: UnixMillis,
        to: UnixMillis,
        limit: u32,
    ) -> Result<Vec<ChatMessage>> {
        self.flush_pending()?;
        let (kind, key) = conversation.parts();
        let mut stmt = self.conn.prepare(
            "SELECT id, conversation_kind, conversation_key, sender_name, sender_cert_hash,
                    sent_at, body
             FROM chat_message
             WHERE server_id = ?1 AND conversation_kind = ?2 AND conversation_key = ?3
               AND sent_at >= ?4 AND sent_at < ?5 AND deleted_at IS NULL AND sender_name <> ''
             ORDER BY sent_at, id
             LIMIT ?6",
        )?;
        let rows = stmt.query_map(
            params![server, kind, key, from, to, limit],
            message_from_row,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The newest `limit` messages of a conversation whose body contains `needle` (plain
    /// text, no patterns), oldest first. Finds synced messages still waiting for an image
    /// (spec 01, FR-1.60f).
    pub fn messages_containing(
        &self,
        server: ServerId,
        conversation: &Conversation,
        needle: &str,
        limit: u32,
    ) -> Result<Vec<ChatMessage>> {
        self.flush_pending()?;
        let (kind, key) = conversation.parts();
        let mut stmt = self.conn.prepare(
            "SELECT * FROM (
                 SELECT id, conversation_kind, conversation_key, sender_name, sender_cert_hash,
                        sent_at, body
                 FROM chat_message
                 WHERE server_id = ?1 AND conversation_kind = ?2 AND conversation_key = ?3
                   AND instr(body, ?4) > 0
                 ORDER BY sent_at DESC, id DESC
                 LIMIT ?5)
             ORDER BY sent_at, id",
        )?;
        let rows = stmt.query_map(params![server, kind, key, needle, limit], message_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Replaces the body of a stored message (a synced message whose images arrived). The
    /// reference key covers the body (spec 16 FR-16.24), so it is recomputed with it.
    pub fn set_message_body(&self, id: i64, body: &str) -> Result<()> {
        self.flush_pending()?;
        let stored = self
            .conn
            .query_row(
                "SELECT conversation_kind, conversation_key, sender_name, sender_cert_hash,
                        sent_at
                 FROM chat_message WHERE id = ?1",
                [id],
                |row| {
                    Ok(NewChatMessage {
                        conversation: Conversation::from_parts(
                            &row.get::<_, String>(0)?,
                            row.get(1)?,
                        )?,
                        sender_name: row.get(2)?,
                        sender_cert_hash: row.get(3)?,
                        sent_at: row.get(4)?,
                        body: body.to_owned(),
                    })
                },
            )
            .optional()?;
        let Some(message) = stored else {
            return Ok(());
        };
        let ref_key = self.ref_key_of(&message);
        // The update drops the search entry (trigger of v36); the new text replaces it in
        // the same transaction.
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE chat_message SET body = ?2, ref_key = ?3 WHERE id = ?1",
            params![id, body, ref_key.as_ref().map(<[u8; 16]>::as_slice)],
        )?;
        self.index_message(&tx, id, body)?;
        tx.commit()?;
        Ok(())
    }

    /// Count and time span of a conversation's messages sent in `[from, to)`.
    pub fn range_summary(
        &self,
        server: ServerId,
        conversation: &Conversation,
        from: UnixMillis,
        to: UnixMillis,
    ) -> Result<RangeSummary> {
        self.flush_pending()?;
        let (kind, key) = conversation.parts();
        let (count, oldest, newest): (i64, Option<i64>, Option<i64>) = self.conn.query_row(
            "SELECT COUNT(*), MIN(sent_at), MAX(sent_at) FROM chat_message
             WHERE server_id = ?1 AND conversation_kind = ?2 AND conversation_key = ?3
               AND sent_at >= ?4 AND sent_at < ?5 AND deleted_at IS NULL AND sender_name <> ''",
            params![server, kind, key, from, to],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        Ok(RangeSummary {
            count: count.unsigned_abs(),
            oldest,
            newest,
        })
    }

    /// Whose history the given messages came from; messages received live are absent.
    pub fn synced_origins(&self, message_ids: &[i64]) -> Result<HashMap<i64, SyncedOrigin>> {
        self.flush_pending()?;
        let mut stmt = self.conn.prepare(
            "SELECT synced_from, second_hand FROM chat_message
             WHERE id = ?1 AND synced_from IS NOT NULL",
        )?;
        let mut found = HashMap::new();
        for &id in message_ids {
            let mut rows = stmt.query_map([id], |row| {
                Ok(SyncedOrigin {
                    holder: row.get(0)?,
                    second_hand: row.get(1)?,
                })
            })?;
            if let Some(origin) = rows.next().transpose()? {
                found.insert(id, origin);
            }
        }
        Ok(found)
    }

    /// Removes, once, the channel messages that history sync stored twice before 0.11.1
    /// (migration v41) and returns how many; 0 once done. Needs the reference keys, so it runs
    /// after [`Store::fill_ref_keys`] has filled all of them.
    ///
    /// Copies of one message share the reference key (channel, sender and text). They are paired
    /// one to one: going from the best copy (received live, else one its holder received live,
    /// else the oldest stored), each kept copy takes at most one copy from each other source,
    /// the nearest in time within `tolerance` (the sync's own `SKEW_MS`). A source is "received
    /// live here" or one holder's first-hand or passed-on copies; two copies from the same
    /// source never pair, because that source had the message twice, so it was sent twice.
    ///
    /// Copies received live are never removed, and neither are copies with an edit, a deletion
    /// or a change report of their own. The dismissed link previews and the download state of a
    /// removed copy move to the copy it paired with; nothing else refers to a message.
    ///
    /// A holder whose clock ran wrong had its copies stored that far off. Its offset counts only
    /// when it shows on many copies alike: see [`holder_clock_offsets`]; then its first-hand
    /// copies are compared at their corrected time, still within `tolerance`.
    pub fn remove_synced_duplicates_once(
        &self,
        tolerance: UnixMillis,
        max_clock_offset: UnixMillis,
    ) -> Result<usize> {
        self.flush_pending()?;
        let tx = self.conn.unchecked_transaction()?;
        let pending: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM history_duplicate_cleanup)",
            [],
            |row| row.get(0),
        )?;
        if !pending {
            return Ok(0);
        }
        let groups = {
            let mut stmt = tx.prepare(
                "SELECT m.id, m.server_id, m.sent_at, m.synced_from, m.second_hand,
                        m.synced_from IS NOT NULL
                          AND m.edited_at IS NULL AND m.edit_rev = 0 AND m.change_state = 0
                          AND NOT EXISTS (SELECT 1 FROM chat_pending_change p
                                          WHERE p.message_id = m.id)
                          AND NOT EXISTS (SELECT 1 FROM chat_partner_change c
                                          WHERE c.message_id = m.id),
                        m.conversation_key, m.ref_key
                 FROM chat_message AS m
                 JOIN (SELECT server_id, conversation_key, ref_key FROM chat_message
                       WHERE conversation_kind = 'channel' AND ref_key IS NOT NULL
                         AND deleted_at IS NULL
                       GROUP BY server_id, conversation_key, ref_key
                       HAVING count(*) > 1) AS g
                   ON g.server_id = m.server_id AND g.conversation_key = m.conversation_key
                  AND g.ref_key = m.ref_key
                 WHERE m.conversation_kind = 'channel' AND m.deleted_at IS NULL
                 ORDER BY m.server_id, m.conversation_key, m.ref_key,
                          m.synced_from IS NOT NULL, m.second_hand, m.id",
            )?;
            let mut groups: Vec<Vec<StoredCopy>> = Vec::new();
            let mut last: Option<(ServerId, String, Vec<u8>)> = None;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let copy = StoredCopy {
                    id: row.get(0)?,
                    server: row.get(1)?,
                    sent_at: row.get(2)?,
                    source: match row.get::<_, Option<String>>(3)? {
                        None => Source::Live,
                        Some(holder) => Source::Holder {
                            holder,
                            second_hand: row.get(4)?,
                        },
                    },
                    removable: row.get(5)?,
                };
                let key = (copy.server, row.get(6)?, row.get(7)?);
                if last.as_ref() != Some(&key) {
                    groups.push(Vec::new());
                    last = Some(key);
                }
                if let Some(group) = groups.last_mut() {
                    group.push(copy);
                }
            }
            groups
        };

        let offsets = holder_clock_offsets(&groups, tolerance, max_clock_offset);
        let mut removed = 0;
        for group in &groups {
            for (copy, kept) in pair_copies(group, tolerance, &offsets) {
                tx.execute(
                    "INSERT OR IGNORE INTO dismissed_preview (message_id, url)
                     SELECT ?2, url FROM dismissed_preview WHERE message_id = ?1",
                    [copy, kept],
                )?;
                tx.execute(
                    "INSERT OR IGNORE INTO file_card (message_id, state, path)
                     SELECT ?2, state, path FROM file_card WHERE message_id = ?1",
                    [copy, kept],
                )?;
                removed += tx.execute("DELETE FROM chat_message WHERE id = ?1", [copy])?;
            }
        }
        tx.execute("DELETE FROM history_duplicate_cleanup", [])?;
        tx.commit()?;
        Ok(removed)
    }
}

/// How many copies a holder's clock offset must show on before it counts.
const MIN_OFFSET_PAIRS: usize = 5;
/// How close to their median the offsets of those copies must lie: a wrong clock is off by
/// the same amount every time, give or take the way through the server.
const OFFSET_SPREAD_MS: UnixMillis = 1_000;

/// Where a stored copy came from; copies from the same source never pair.
#[derive(Debug, PartialEq, Eq, Hash)]
enum Source {
    Live,
    Holder { holder: String, second_hand: bool },
}

/// One stored copy of a message that has more than one, for the one-time cleanup.
#[derive(Debug)]
struct StoredCopy {
    id: i64,
    server: ServerId,
    sent_at: UnixMillis,
    source: Source,
    /// From someone's history and without changes of its own.
    removable: bool,
}

/// The clock offset of every holder whose clock was shown to run wrong, per server and
/// holder. Evidence are the messages with exactly one copy received live here and exactly one
/// first-hand copy from the holder, at most `max_offset` apart. The offset counts when at least
/// [`MIN_OFFSET_PAIRS`] of them and four in five of all of them lie within
/// [`OFFSET_SPREAD_MS`] of their median, and that median is beyond `tolerance`. A holder with
/// a right clock leaves no such copies, as the sync did not store them; what it leaves are real
/// repeats, which lie at scattered distances.
fn holder_clock_offsets(
    groups: &[Vec<StoredCopy>],
    tolerance: UnixMillis,
    max_offset: UnixMillis,
) -> HashMap<(ServerId, &str), UnixMillis> {
    let mut seen: HashMap<(ServerId, &str), Vec<UnixMillis>> = HashMap::new();
    for group in groups {
        let mut live = group.iter().filter(|c| c.source == Source::Live);
        let (Some(live), None) = (live.next(), live.next()) else {
            continue;
        };
        let mut per_holder: HashMap<&str, Vec<&StoredCopy>> = HashMap::new();
        for copy in group {
            if let Source::Holder {
                holder,
                second_hand: false,
            } = &copy.source
            {
                per_holder.entry(holder).or_default().push(copy);
            }
        }
        for (holder, copies) in per_holder {
            if let [copy] = copies[..] {
                let offset = copy.sent_at - live.sent_at;
                if offset.abs() <= max_offset {
                    seen.entry((copy.server, holder)).or_default().push(offset);
                }
            }
        }
    }
    seen.into_iter()
        .filter_map(|(holder, mut offsets)| {
            offsets.sort_unstable();
            let median = offsets[offsets.len() / 2];
            let agree = offsets
                .iter()
                .filter(|o| (*o - median).abs() <= OFFSET_SPREAD_MS)
                .count();
            (agree >= MIN_OFFSET_PAIRS
                && agree * 5 >= offsets.len() * 4
                && median.abs() > tolerance)
                .then_some((holder, median))
        })
        .collect()
}

/// Pairs the copies of one message (best first) and returns `(removed copy, kept copy)`.
fn pair_copies(
    group: &[StoredCopy],
    tolerance: UnixMillis,
    offsets: &HashMap<(ServerId, &str), UnixMillis>,
) -> Vec<(i64, i64)> {
    let at = |copy: &StoredCopy| match &copy.source {
        Source::Holder {
            holder,
            second_hand: false,
        } => copy.sent_at - offsets.get(&(copy.server, holder.as_str())).unwrap_or(&0),
        _ => copy.sent_at,
    };
    let mut removed = vec![false; group.len()];
    let mut pairs = Vec::new();
    for (i, kept) in group.iter().enumerate() {
        if removed[i] {
            continue;
        }
        let mut near: Vec<(UnixMillis, usize)> = group
            .iter()
            .enumerate()
            .skip(i + 1)
            .filter(|(j, copy)| copy.removable && !removed[*j] && copy.source != kept.source)
            .map(|(j, copy)| ((at(copy) - at(kept)).abs(), j))
            .filter(|(distance, _)| *distance <= tolerance)
            .collect();
        near.sort_unstable();
        let mut absorbed: Vec<&Source> = Vec::new();
        for (_, j) in near {
            if !absorbed.contains(&&group[j].source) {
                absorbed.push(&group[j].source);
                removed[j] = true;
                pairs.push((group[j].id, kept.id));
            }
        }
    }
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NewServer;
    use crate::db::tests::temp_store;
    use crate::ref_keys::tests::test_key;

    fn msg(sent_at: UnixMillis, body: &str) -> NewChatMessage {
        NewChatMessage {
            conversation: Conversation::Channel("Lobby".into()),
            sender_name: "Alice".into(),
            sender_cert_hash: Some("aa".into()),
            sent_at,
            body: body.into(),
        }
    }

    fn server(store: &Store) -> ServerId {
        store
            .add_server(&NewServer {
                label: "Test".into(),
                address: "localhost".into(),
                port: 64738,
                username: "Tester".into(),
                save_history: true,
                identity_id: None,
            })
            .expect("server")
            .id
    }

    fn from(sender: &str, sent_at: UnixMillis, body: &str) -> NewChatMessage {
        NewChatMessage {
            sender_name: sender.into(),
            sender_cert_hash: Some(sender.to_lowercase()),
            ..msg(sent_at, body)
        }
    }

    /// Send time, body and holder of what is left in the Lobby, oldest first.
    fn lobby(store: &Store, id: ServerId) -> Vec<(UnixMillis, String, Option<String>)> {
        let lobby = Conversation::Channel("Lobby".into());
        let rows = store
            .messages_between(id, &lobby, 0, i64::MAX, 100)
            .expect("between");
        let ids: Vec<i64> = rows.iter().map(|m| m.id).collect();
        let origins = store.synced_origins(&ids).expect("origins");
        rows.into_iter()
            .map(|m| {
                (
                    m.sent_at,
                    m.body,
                    origins.get(&m.id).map(|o| o.holder.clone()),
                )
            })
            .collect()
    }

    /// The duplicates of one real history: a holder's copy of a message received live, 3 s off,
    /// and an image-only message three times.
    #[test]
    fn duplicates_from_sync_are_removed_once_and_real_repeats_stay() {
        let (_dir, store) = temp_store();
        store.set_ref_key_fn(test_key);
        let id = server(&store);
        let synced = |m: &NewChatMessage, holder: &str, second_hand: bool| {
            store
                .insert_synced_message(id, m, holder, second_hand)
                .expect("insert")
                .expect("stored");
        };
        // Seen live, and the holder's copy stamped 3 s earlier.
        store
            .append_message(id, &from("Sam", 100_000, "yo"))
            .expect("live");
        synced(&from("Sam", 97_000, "yo"), "Robin", false);
        // Missed live: Mumbot's copy, and Robin's copies, one seen live and one passed on.
        synced(&from("Jo", 200_000, "<img>"), "Mumbot", false);
        synced(&from("Jo", 202_070, "<img>"), "Robin", false);
        synced(&from("Jo", 200_150, "<img>"), "Robin", true);
        // Real repeats: twice live, twice from the same holder, and a copy too far apart.
        for t in [300_000, 302_000] {
            store
                .append_message(id, &from("Al", t, "ok"))
                .expect("live");
        }
        for t in [400_000, 402_000] {
            synced(&from("Al", t, "brb"), "Robin", false);
        }
        synced(&from("Al", 460_000, "brb"), "Mumbot", false);

        assert_eq!(
            store
                .remove_synced_duplicates_once(5_000, 30_000)
                .expect("clean"),
            3
        );
        let s = |t: UnixMillis, b: &str, h: Option<&str>| (t, b.to_owned(), h.map(str::to_owned));
        assert_eq!(
            lobby(&store, id),
            [
                s(100_000, "yo", None),
                s(200_000, "<img>", Some("Mumbot")),
                s(300_000, "ok", None),
                s(302_000, "ok", None),
                s(400_000, "brb", Some("Robin")),
                s(402_000, "brb", Some("Robin")),
                s(460_000, "brb", Some("Mumbot")),
            ]
        );
        // Only once: later copies are the sync's own business.
        synced(&from("Sam", 97_000, "yo"), "Robin", false);
        assert_eq!(
            store
                .remove_synced_duplicates_once(5_000, 30_000)
                .expect("again"),
            0
        );
        assert_eq!(lobby(&store, id).len(), 8);
    }

    /// Runs the one-time cleanup with the sync's own tolerance and the widest clock offset the
    /// engine allows.
    fn clean(store: &Store) -> usize {
        store
            .remove_synced_duplicates_once(5_000, 30_000)
            .expect("clean")
    }

    fn synced_copy(store: &Store, id: ServerId, m: &NewChatMessage, holder: &str) -> i64 {
        store
            .insert_synced_message(id, m, holder, false)
            .expect("insert")
            .expect("stored")
    }

    fn holders(store: &Store, id: ServerId) -> Vec<(UnixMillis, Option<String>)> {
        lobby(store, id)
            .into_iter()
            .map(|(t, _, h)| (t, h))
            .collect()
    }

    /// Alice says "brb" at 0 s (received live), the user drops off, she says it again at 20 s
    /// and an earlier sync stored Robin's copy of that second one. Both are real messages.
    #[test]
    fn a_repeat_received_live_and_from_a_holder_stays() {
        let (_dir, store) = temp_store();
        store.set_ref_key_fn(test_key);
        let id = server(&store);
        store
            .append_message(id, &from("Alice", 0, "brb"))
            .expect("live");
        synced_copy(&store, id, &from("Alice", 20_000, "brb"), "Robin");

        assert_eq!(clean(&store), 0);
        assert_eq!(
            holders(&store, id),
            [(0, None), (20_000, Some("Robin".into()))]
        );
    }

    /// Robin holds only the first "brb", Mumbot holds both: only Mumbot's copy of the first goes.
    #[test]
    fn a_repeat_held_by_a_bot_stays_when_another_holder_had_only_the_first() {
        let (_dir, store) = temp_store();
        store.set_ref_key_fn(test_key);
        let id = server(&store);
        synced_copy(&store, id, &from("Alice", 0, "brb"), "Robin");
        synced_copy(&store, id, &from("Alice", 300, "brb"), "Mumbot");
        synced_copy(&store, id, &from("Alice", 20_000, "brb"), "Mumbot");

        assert_eq!(clean(&store), 1);
        assert_eq!(
            holders(&store, id),
            [(0, Some("Robin".into())), (20_000, Some("Mumbot".into()))]
        );
    }

    /// "ok" sent twice three seconds apart and received live both times; Robin's copies of
    /// both go, one for each, and both live copies stay.
    #[test]
    fn a_message_sent_twice_stays_twice() {
        let (_dir, store) = temp_store();
        store.set_ref_key_fn(test_key);
        let id = server(&store);
        for t in [0, 3_000] {
            store
                .append_message(id, &from("Al", t, "ok"))
                .expect("live");
        }
        synced_copy(&store, id, &from("Al", 2_900, "ok"), "Robin");
        synced_copy(&store, id, &from("Al", 200, "ok"), "Robin");
        // Mumbot holds only one of them: it pairs with one live copy, never with both.
        synced_copy(&store, id, &from("Al", 1_400, "ok"), "Mumbot");

        assert_eq!(clean(&store), 3);
        assert_eq!(holders(&store, id), [(0, None), (3_000, None)]);
    }

    /// A holder whose clock ran 19.6 s behind: its copies of five messages received live all
    /// lie the same 19.6 s off, so they go; its copy of a message the user missed stays, and so
    /// does a real repeat that lies a different distance off.
    #[test]
    fn copies_of_a_holder_with_a_consistently_wrong_clock_are_removed() {
        let (_dir, store) = temp_store();
        store.set_ref_key_fn(test_key);
        let id = server(&store);
        const SLOW: UnixMillis = -19_600;
        for (i, body) in ["a", "b", "c", "d", "e"].iter().enumerate() {
            let t = 100_000 * (i as UnixMillis + 1);
            store
                .append_message(id, &from("Sam", t, body))
                .expect("live");
            synced_copy(
                &store,
                id,
                &from("Sam", t + SLOW + 150 * i as UnixMillis, body),
                "Robin",
            );
        }
        synced_copy(&store, id, &from("Sam", 700_000, "missed"), "Robin");
        store
            .append_message(id, &from("Sam", 800_000, "brb"))
            .expect("live");
        synced_copy(&store, id, &from("Sam", 812_000, "brb"), "Robin");

        assert_eq!(clean(&store), 5);
        let left = lobby(&store, id);
        let from_robin: Vec<&str> = left
            .iter()
            .filter(|(_, _, h)| h.is_some())
            .map(|(_, b, _)| b.as_str())
            .collect();
        assert_eq!(from_robin, ["missed", "brb"]);
        assert_eq!(left.len(), 8);
    }

    /// Two or three copies off by the same amount prove nothing: they may be real repeats.
    #[test]
    fn a_few_copies_the_same_distance_off_stay() {
        let (_dir, store) = temp_store();
        store.set_ref_key_fn(test_key);
        let id = server(&store);
        for (i, body) in ["ok", "lol", "+1"].iter().enumerate() {
            let t = 100_000 * (i as UnixMillis + 1);
            store
                .append_message(id, &from("Sam", t, body))
                .expect("live");
            synced_copy(&store, id, &from("Sam", t + 20_000, body), "Robin");
        }

        assert_eq!(clean(&store), 0);
        assert_eq!(lobby(&store, id).len(), 6);
    }

    /// Live copies are never removed, even two of them with nothing else around.
    #[test]
    fn live_copies_are_never_removed() {
        let (_dir, store) = temp_store();
        store.set_ref_key_fn(test_key);
        let id = server(&store);
        for t in [0, 0, 1_000] {
            store
                .append_message(id, &from("Al", t, "hi"))
                .expect("live");
        }
        synced_copy(&store, id, &from("Al", 500, "hi"), "Robin");

        assert_eq!(clean(&store), 1);
        assert_eq!(holders(&store, id), [(0, None), (0, None), (1_000, None)]);
    }

    /// What the user set on a removed copy moves to the kept one; an edited copy stays.
    #[test]
    fn data_of_a_removed_copy_moves_to_the_kept_one() {
        let (_dir, store) = temp_store();
        store.set_ref_key_fn(test_key);
        let id = server(&store);
        store
            .append_message(id, &from("Al", 0, "see https://a.example"))
            .expect("live");
        let copy = synced_copy(
            &store,
            id,
            &from("Al", 400, "see https://a.example"),
            "Robin",
        );
        store
            .dismiss_preview(copy, "https://a.example")
            .expect("dismiss");
        store
            .save_file_card(
                copy,
                &crate::FileCardRecord::Done {
                    path: "/tmp/a".into(),
                },
            )
            .expect("card");
        store
            .append_message(id, &from("Al", 10_000, "news"))
            .expect("live");
        let edited = synced_copy(&store, id, &from("Al", 10_300, "news"), "Robin");
        store
            .conn
            .execute(
                "UPDATE chat_message SET edited_at = 11, edit_rev = 1 WHERE id = ?1",
                [edited],
            )
            .expect("edit");

        assert_eq!(clean(&store), 1);
        let kept = lobby(&store, id);
        assert_eq!(kept.len(), 3);
        let rows = store
            .messages_between(id, &Conversation::Channel("Lobby".into()), 0, 1, 10)
            .expect("between");
        let flags = store.dismissed_previews(&[rows[0].id]).expect("flags");
        assert_eq!(flags[&rows[0].id], ["https://a.example"]);
        let cards: i64 = store
            .conn
            .query_row(
                "SELECT count(*) FROM file_card WHERE message_id = ?1",
                [rows[0].id],
                |row| row.get(0),
            )
            .expect("cards");
        assert_eq!(cards, 1);
    }

    /// Running the cleanup again over its own result removes nothing more.
    #[test]
    fn the_cleanup_changes_nothing_when_run_again() {
        let (_dir, store) = temp_store();
        store.set_ref_key_fn(test_key);
        let id = server(&store);
        store
            .append_message(id, &from("Al", 0, "ok"))
            .expect("live");
        synced_copy(&store, id, &from("Al", 300, "ok"), "Robin");
        synced_copy(&store, id, &from("Al", 600, "ok"), "Mumbot");
        synced_copy(&store, id, &from("Al", 20_000, "ok"), "Mumbot");
        assert_eq!(clean(&store), 2);
        let after_first = lobby(&store, id);

        store
            .conn
            .execute(
                "INSERT INTO history_duplicate_cleanup (pending) VALUES (1)",
                [],
            )
            .expect("pending again");
        assert_eq!(clean(&store), 0);
        assert_eq!(lobby(&store, id), after_first);
    }

    #[test]
    fn range_queries_cover_half_open_ranges_newest_first_window() {
        let (_dir, store) = temp_store();
        let id = server(&store);
        for t in [10, 20, 30, 40] {
            store.append_message(id, &msg(t, "x")).expect("append");
        }
        let lobby = Conversation::Channel("Lobby".into());
        let window = store
            .messages_between(id, &lobby, 10, 40, 2)
            .expect("between");
        let times: Vec<_> = window.iter().map(|m| m.sent_at).collect();
        assert_eq!(times, [20, 30], "newest two before 40, oldest first");
        assert_eq!(
            store.range_summary(id, &lobby, 10, 40).expect("summary"),
            RangeSummary {
                count: 3,
                oldest: Some(10),
                newest: Some(30)
            }
        );
        let empty = store.range_summary(id, &lobby, 50, 60).expect("empty");
        assert_eq!((empty.count, empty.oldest), (0, None));
        let private = Conversation::Private("aa".into());
        assert!(
            store
                .messages_between(id, &private, 0, 100, 10)
                .expect("private")
                .is_empty()
        );
    }

    #[test]
    fn server_messages_are_never_offered_for_sync() {
        let (_dir, store) = temp_store();
        let id = server(&store);
        store
            .append_message(id, &msg(10, "person"))
            .expect("person");
        let from_server = NewChatMessage {
            sender_name: String::new(),
            sender_cert_hash: None,
            ..msg(20, "Stats: 3 kills")
        };
        store.append_message(id, &from_server).expect("server");
        let lobby = Conversation::Channel("Lobby".into());
        let bodies = |rows: Vec<ChatMessage>| rows.into_iter().map(|m| m.body).collect::<Vec<_>>();
        let between = store
            .messages_between(id, &lobby, 0, 100, 10)
            .expect("between");
        assert_eq!(bodies(between), ["person"]);
        let from = store.messages_from(id, &lobby, 0, 100, 10).expect("from");
        assert_eq!(bodies(from), ["person"]);
        let summary = store.range_summary(id, &lobby, 0, 100).expect("summary");
        assert_eq!((summary.count, summary.newest), (1, Some(10)));
        // The user's own history still shows it.
        let shown = store.messages(id, &lobby, 10).expect("history");
        assert_eq!(shown.len(), 2);
    }

    #[test]
    fn synced_messages_remember_the_holder_and_respect_save_history() {
        let (_dir, store) = temp_store();
        let id = server(&store);
        let live = store.insert_message(id, &msg(5, "live")).expect("live");
        let synced = store
            .insert_synced_message(id, &msg(1, "old"), "Bob", false)
            .expect("synced")
            .expect("stored");
        let passed_on = store
            .insert_synced_message(id, &msg(2, "older"), "Bot", true)
            .expect("synced")
            .expect("stored");
        let origins = store
            .synced_origins(&[live.expect("stored"), synced, passed_on])
            .expect("origins");
        assert_eq!(origins.len(), 2);
        assert_eq!(
            origins[&synced],
            SyncedOrigin {
                holder: "Bob".into(),
                second_hand: false
            }
        );
        assert_eq!(
            origins[&passed_on],
            SyncedOrigin {
                holder: "Bot".into(),
                second_hand: true
            }
        );
        let lobby = Conversation::Channel("Lobby".into());
        let all = store.messages(id, &lobby, 10).expect("all");
        assert_eq!(all[0].body, "old", "ordered by send time");

        store.set_save_history(id, false).expect("off");
        assert_eq!(
            store
                .insert_synced_message(id, &msg(2, "skipped"), "Bob", false)
                .expect("insert"),
            None
        );
    }

    #[test]
    fn queued_and_synced_ids_do_not_collide() {
        let (_dir, store) = temp_store();
        let id = server(&store);
        let lobby = Conversation::Channel("Lobby".into());
        let first = store
            .insert_message(id, &msg(1, "a"))
            .expect("queue")
            .expect("stored");
        let synced = store
            .insert_synced_message(id, &msg(2, "old"), "Bob", false)
            .expect("synced")
            .expect("stored");
        let second = store
            .insert_message(id, &msg(3, "b"))
            .expect("queue")
            .expect("stored");
        store.flush_pending().expect("flush");
        let mut ids = vec![first, synced, second];
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 3, "the three ids are unique");
        assert_eq!(store.messages(id, &lobby, 10).expect("read").len(), 3);
    }

    #[test]
    fn messages_waiting_for_an_image_are_found_and_updated() {
        let (_dir, store) = temp_store();
        let id = server(&store);
        let waiting = store
            .insert_synced_message(
                id,
                &msg(1, "<img data-mumcord-image=\"ab%_\">"),
                "Bob",
                false,
            )
            .expect("synced")
            .expect("stored");
        store
            .append_message(id, &msg(2, "<img data-mumcord-image=\"abx\">"))
            .expect("other");
        let lobby = Conversation::Channel("Lobby".into());
        let found = store
            .messages_containing(id, &lobby, "\"ab%_\"", 10)
            .expect("containing");
        assert_eq!(found.iter().map(|m| m.id).collect::<Vec<_>>(), [waiting]);
        store
            .set_message_body(waiting, "<img src=\"data:image/png;base64,AA==\">")
            .expect("update");
        assert!(
            store
                .messages_containing(id, &lobby, "\"ab%_\"", 10)
                .expect("containing")
                .is_empty()
        );
        let private = Conversation::Private("aa".into());
        assert!(
            store
                .messages_containing(id, &private, "abx", 10)
                .expect("private")
                .is_empty()
        );
    }

    #[test]
    fn clearing_history_remembers_when_per_channel_server_and_all() {
        let (_dir, store) = temp_store();
        let a = server(&store);
        let b = server(&store);
        let lobby = Conversation::Channel("Lobby".into());
        assert_eq!(store.history_cleared_at(a, "Lobby").expect("none"), None);

        store
            .clear_conversation_history(a, &lobby, 100)
            .expect("channel");
        assert_eq!(store.history_cleared_at(a, "Lobby").expect("a"), Some(100));
        assert_eq!(
            store.history_cleared_at(a, "Raid").expect("other channel"),
            None
        );
        assert_eq!(
            store.history_cleared_at(b, "Lobby").expect("other server"),
            None
        );
        // Private chats are never synced, so clearing one marks nothing.
        store
            .clear_conversation_history(a, &Conversation::Private("aa".into()), 150)
            .expect("private");
        assert_eq!(store.history_cleared_at(a, "Lobby").expect("a"), Some(100));

        store.clear_server_history(a, 200).expect("server");
        assert_eq!(
            store.history_cleared_at(a, "Raid").expect("raid"),
            Some(200)
        );
        assert_eq!(store.history_cleared_at(b, "Raid").expect("b"), None);

        store.clear_all_history(300).expect("all");
        assert_eq!(store.history_cleared_at(b, "Raid").expect("b"), Some(300));
        store
            .clear_conversation_history(a, &lobby, 400)
            .expect("again");
        assert_eq!(
            store.history_cleared_at(a, "Lobby").expect("newest"),
            Some(400)
        );
        assert_eq!(store.history_cleared_at(a, "Raid").expect("all"), Some(300));
        let rows: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM history_cleared", [], |r| r.get(0))
            .expect("count");
        assert_eq!(rows, 2, "covered marks are dropped");
    }
}
