//! Reactions on chat messages (spec 27 section 4.5 … 4.9, section 7). A reaction names its
//! message by the reference of the original text and the time it was sent (FR-27.30), never by
//! a row id, so it survives edits and can wait for a message that has not arrived yet
//! (FR-27.31). One row per message, reactor and emoji keeps the newest state of that reaction,
//! removed ones included, so an older "added" cannot bring a reaction back.

use std::collections::HashMap;

use rusqlite::{OptionalExtension, Transaction, params};

use crate::db::{Store, UnixMillis};
use crate::error::Result;
use crate::history::Conversation;
use crate::servers::ServerId;

/// How far apart two times of one message may lie and still name it (spec 16 FR-16.25).
const SKEW_MS: i64 = 5000;
/// Different emoji one message can carry at most (FR-27.43).
pub const MAX_REACTION_EMOJI: u32 = 20;
/// Different emoji one person can use on one message at most (FR-27.44).
pub const MAX_REACTIONS_PER_PERSON: u32 = 10;
/// How long a removed state, and a reaction whose message never arrived, is kept (section 7).
pub const REACTION_KEEP_MS: UnixMillis = 90 * 24 * 60 * 60 * 1000;

/// Where a reaction state was learned (section 7, FR-27.33, FR-27.34).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactionSource {
    /// The user's own reaction made on this device.
    Own = 0,
    /// From the reactor's own client: a live notice, or its change list.
    FirstHand = 1,
    /// Passed on by another holder.
    SecondHand = 2,
}

impl ReactionSource {
    fn from_column(value: i64) -> Self {
        match value {
            0 => Self::Own,
            1 => Self::FirstHand,
            _ => Self::SecondHand,
        }
    }
}

/// The message a reaction belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionTarget {
    pub conversation: Conversation,
    /// The reference key of the original text (FR-27.30).
    pub ref_key: [u8; 16],
    /// When the message was sent, by the own clock.
    pub sent_at: UnixMillis,
}

/// A state of one person's reaction with one emoji.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionState {
    /// `cert:<hash>`, or `name:<name>` for a guest.
    pub reactor: String,
    /// The reactor's name when the state was learned, for display (FR-27.61).
    pub reactor_name: String,
    /// The fully-qualified emoji (FR-27.27).
    pub emoji: String,
    pub added: bool,
    /// When the reaction was added or removed, by the own clock.
    pub at: UnixMillis,
    pub source: ReactionSource,
    /// The holder's name for a second-hand state.
    pub reporter: Option<String>,
}

/// A stored reaction as the chips show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredReaction {
    pub state: ReactionState,
    /// When this client first learned of it; orders the chips.
    pub first_seen: UnixMillis,
}

/// What became of a reaction state handed to [`Store::apply_reaction`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactionOutcome {
    /// Stored: the reaction changed.
    Applied,
    /// The held state is newer, the same, or first-hand against a second-hand one.
    Unchanged,
    /// It would be a 21st different emoji on the message (FR-27.43).
    MessageFull,
    /// It would be an 11th different emoji of this person on the message (FR-27.44).
    PersonFull,
}

/// An own private reaction that waits for the partner (FR-27.52).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingReaction {
    pub target: ReactionTarget,
    pub emoji: String,
    pub added: bool,
    pub at: UnixMillis,
}

/// The time under which reactions of the message sent near `sent_at` are kept: the one rows
/// already use, so every reaction of one message lands on one key.
fn settled_sent_at(tx: &Transaction<'_>, server: ServerId, target: &ReactionTarget) -> Result<i64> {
    let (kind, key) = target.conversation.parts();
    let held: Option<i64> = tx
        .query_row(
            "SELECT sent_at FROM chat_reaction
             WHERE server_id = ?1 AND conversation_kind = ?2 AND conversation_key = ?3
               AND ref_key = ?4 AND sent_at BETWEEN ?5 - ?6 AND ?5 + ?6
             ORDER BY abs(sent_at - ?5) LIMIT 1",
            params![
                server,
                kind,
                key,
                target.ref_key.as_slice(),
                target.sent_at,
                SKEW_MS
            ],
            |row| row.get(0),
        )
        .optional()?;
    Ok(held.unwrap_or(target.sent_at))
}

/// Whether `new` replaces the held state `(added, at, source)` of the same reactor and emoji:
/// first-hand always beats second-hand and never the other way round (FR-27.34); otherwise
/// the later time wins and "removed" wins a tie (FR-27.36).
fn replaces(held: (bool, UnixMillis, ReactionSource), new: &ReactionState) -> bool {
    let (added, at, source) = held;
    let held_first_hand = source != ReactionSource::SecondHand;
    let new_first_hand = new.source != ReactionSource::SecondHand;
    if held_first_hand != new_first_hand {
        return new_first_hand;
    }
    if added == new.added {
        return false;
    }
    new.at > at || (new.at == at && !new.added)
}

impl Store {
    /// Stores a reaction state for the message `target` if it is newer than the one held and
    /// within the limits of FR-27.43 and FR-27.44. `now` is when this client learned of it;
    /// `pending` marks an own private reaction the partner did not receive yet.
    pub fn apply_reaction(
        &self,
        server: ServerId,
        target: &ReactionTarget,
        state: &ReactionState,
        now: UnixMillis,
        pending: bool,
    ) -> Result<ReactionOutcome> {
        let tx = self.conn.unchecked_transaction()?;
        let sent_at = settled_sent_at(&tx, server, target)?;
        let (kind, key) = target.conversation.parts();
        let ref_key = target.ref_key.as_slice();
        let held: Option<(bool, i64, i64)> = tx
            .query_row(
                "SELECT added, at, source FROM chat_reaction
                 WHERE server_id = ?1 AND conversation_kind = ?2 AND conversation_key = ?3
                   AND ref_key = ?4 AND sent_at = ?5 AND reactor = ?6 AND emoji = ?7",
                params![
                    server,
                    kind,
                    key,
                    ref_key,
                    sent_at,
                    state.reactor,
                    state.emoji
                ],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        if let Some((added, at, source)) = held
            && !replaces((added, at, ReactionSource::from_column(source)), state)
        {
            return Ok(ReactionOutcome::Unchanged);
        }
        if held.is_none() && !state.added && state.source == ReactionSource::Own {
            // Removing what was never there changes nothing.
            return Ok(ReactionOutcome::Unchanged);
        }
        if state.added && !held.is_some_and(|(added, ..)| added) {
            let (emoji, own, has_emoji): (u32, u32, bool) = tx.query_row(
                "SELECT COUNT(DISTINCT emoji),
                        COUNT(DISTINCT CASE WHEN reactor = ?6 THEN emoji END),
                        COALESCE(MAX(emoji = ?7), 0)
                 FROM chat_reaction
                 WHERE server_id = ?1 AND conversation_kind = ?2 AND conversation_key = ?3
                   AND ref_key = ?4 AND sent_at = ?5 AND added = 1",
                params![
                    server,
                    kind,
                    key,
                    ref_key,
                    sent_at,
                    state.reactor,
                    state.emoji
                ],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            if !has_emoji && emoji >= MAX_REACTION_EMOJI {
                return Ok(ReactionOutcome::MessageFull);
            }
            if own >= MAX_REACTIONS_PER_PERSON {
                return Ok(ReactionOutcome::PersonFull);
            }
        }
        tx.execute(
            "INSERT INTO chat_reaction
                 (server_id, conversation_kind, conversation_key, ref_key, sent_at, reactor,
                  reactor_name, emoji, added, at, source, reporter, first_seen, pending)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT (server_id, conversation_kind, conversation_key, ref_key, sent_at,
                          reactor, emoji) DO UPDATE SET
                 reactor_name = excluded.reactor_name, added = excluded.added,
                 at = excluded.at, source = excluded.source, reporter = excluded.reporter,
                 pending = excluded.pending,
                 first_seen = CASE WHEN chat_reaction.added = 1 THEN chat_reaction.first_seen
                                   ELSE excluded.first_seen END",
            params![
                server,
                kind,
                key,
                ref_key,
                sent_at,
                state.reactor,
                state.reactor_name,
                state.emoji,
                state.added,
                state.at,
                state.source as i64,
                state.reporter,
                now,
                pending,
            ],
        )?;
        tx.commit()?;
        Ok(ReactionOutcome::Applied)
    }

    /// The reactions in place on each of the stored messages `ids`, oldest first by when this
    /// client learned of them. A deleted message, and one hidden on a passed-on deletion
    /// (FR-27.48, FR-27.51), has none to show.
    pub fn message_reactions(&self, ids: &[i64]) -> Result<HashMap<i64, Vec<StoredReaction>>> {
        self.flush_pending()?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT r.reactor, r.reactor_name, r.emoji, r.at, r.source, r.reporter, r.first_seen
             FROM chat_message m JOIN chat_reaction r
               ON r.server_id = m.server_id AND r.conversation_kind = m.conversation_kind
              AND r.conversation_key = m.conversation_key
              AND r.ref_key = COALESCE(m.orig_ref_key, m.ref_key)
              AND r.sent_at BETWEEN m.sent_at - ?2 AND m.sent_at + ?2
             WHERE m.id = ?1 AND m.deleted_at IS NULL AND r.added = 1
             ORDER BY r.first_seen, r.rowid",
        )?;
        let mut found = HashMap::new();
        for &id in ids {
            let rows = stmt
                .query_map(params![id, SKEW_MS], |row| {
                    Ok(StoredReaction {
                        state: ReactionState {
                            reactor: row.get(0)?,
                            reactor_name: row.get(1)?,
                            emoji: row.get(2)?,
                            added: true,
                            at: row.get(3)?,
                            source: ReactionSource::from_column(row.get(4)?),
                            reporter: row.get(5)?,
                        },
                        first_seen: row.get(6)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if !rows.is_empty() {
                found.insert(id, rows);
            }
        }
        Ok(found)
    }

    /// The stored messages a reaction to `target` shows on: those of its conversation with
    /// that original reference sent within the time window.
    pub fn messages_for_reaction(
        &self,
        server: ServerId,
        target: &ReactionTarget,
    ) -> Result<Vec<i64>> {
        self.flush_pending()?;
        let (kind, key) = target.conversation.parts();
        let mut stmt = self.conn.prepare_cached(
            "SELECT id FROM chat_message
             WHERE server_id = ?1 AND conversation_kind = ?2 AND conversation_key = ?3
               AND COALESCE(orig_ref_key, ref_key) = ?4
               AND sent_at BETWEEN ?5 - ?6 AND ?5 + ?6",
        )?;
        let rows = stmt.query_map(
            params![
                server,
                kind,
                key,
                target.ref_key.as_slice(),
                target.sent_at,
                SKEW_MS
            ],
            |row| row.get(0),
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Whether the message `target` was deleted here: a placeholder of a deleted message, or
    /// a deletion marker of history sync for a channel (FR-27.50).
    pub fn reaction_target_deleted(
        &self,
        server: ServerId,
        target: &ReactionTarget,
    ) -> Result<bool> {
        self.flush_pending()?;
        let (kind, key) = target.conversation.parts();
        let placeholder: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM chat_message
                 WHERE server_id = ?1 AND conversation_kind = ?2 AND conversation_key = ?3
                   AND orig_ref_key = ?4 AND deleted_at IS NOT NULL AND change_state = 0
                   AND sent_at BETWEEN ?5 - ?6 AND ?5 + ?6)",
            params![
                server,
                kind,
                key,
                target.ref_key.as_slice(),
                target.sent_at,
                SKEW_MS
            ],
            |row| row.get(0),
        )?;
        if placeholder {
            return Ok(true);
        }
        match &target.conversation {
            Conversation::Channel(channel) => {
                self.is_tombstoned(server, channel, &target.ref_key, target.sent_at)
            }
            Conversation::Private(_) => Ok(false),
        }
    }

    /// The private chat holding the message with the original reference `ref_key` sent near
    /// `sent_at`, whoever wrote it: where a reaction from the user's other device belongs,
    /// since a private notice does not name the partner (FR-27.36).
    pub fn private_chat_of(
        &self,
        server: ServerId,
        ref_key: &[u8; 16],
        sent_at: UnixMillis,
    ) -> Result<Option<Conversation>> {
        self.flush_pending()?;
        let key: Option<String> = self
            .conn
            .query_row(
                "SELECT conversation_key FROM chat_message
                 WHERE server_id = ?1 AND conversation_kind = 'private'
                   AND COALESCE(orig_ref_key, ref_key) = ?2
                   AND sent_at BETWEEN ?3 - ?4 AND ?3 + ?4
                 ORDER BY abs(sent_at - ?3) LIMIT 1",
                params![server, ref_key.as_slice(), sent_at, SKEW_MS],
                |row| row.get(0),
            )
            .optional()?;
        Ok(key.map(Conversation::Private))
    }

    /// Every state, removed ones included, the user's reactor `reactor` holds for `target`,
    /// by emoji.
    pub fn own_reaction_states(
        &self,
        server: ServerId,
        target: &ReactionTarget,
        reactor: &str,
    ) -> Result<HashMap<String, bool>> {
        let (kind, key) = target.conversation.parts();
        let mut stmt = self.conn.prepare_cached(
            "SELECT emoji, added FROM chat_reaction
             WHERE server_id = ?1 AND conversation_kind = ?2 AND conversation_key = ?3
               AND ref_key = ?4 AND sent_at BETWEEN ?5 - ?6 AND ?5 + ?6 AND reactor = ?7",
        )?;
        let rows = stmt.query_map(
            params![
                server,
                kind,
                key,
                target.ref_key.as_slice(),
                target.sent_at,
                SKEW_MS,
                reactor
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The people with a second-hand reaction state in a channel, as `(certificate hash,
    /// channel key)`: their own client is asked for its change log (FR-27.56).
    pub fn second_hand_reactors(&self, server: ServerId) -> Result<Vec<(String, String)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT DISTINCT substr(reactor, 6), conversation_key FROM chat_reaction
             WHERE server_id = ?1 AND source = 2 AND conversation_kind = 'channel'
               AND reactor LIKE 'cert:%'",
        )?;
        let rows = stmt.query_map([server], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The last name seen for the person with the certificate hash `cert`: on a reaction of
    /// theirs, else on a message they wrote (FR-27.61).
    pub fn last_name_of(&self, server: ServerId, cert: &str) -> Result<Option<String>> {
        self.flush_pending()?;
        Ok(self
            .conn
            .query_row(
                "SELECT name FROM (
                     SELECT reactor_name AS name, at AS seen, 1 AS rank FROM chat_reaction
                     WHERE server_id = ?1 AND reactor = 'cert:' || ?2 AND source <> 2
                     UNION ALL
                     SELECT sender_name, sent_at, 0 FROM chat_message
                     WHERE server_id = ?1 AND sender_cert_hash = ?2)
                 ORDER BY rank DESC, seen DESC LIMIT 1",
                params![server, cert],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The own private reactions that wait for the partner `partner` (FR-27.52), changed
    /// since `since`.
    pub fn pending_partner_reactions(
        &self,
        server: ServerId,
        partner: &str,
        since: UnixMillis,
    ) -> Result<Vec<PendingReaction>> {
        let mut stmt = self.conn.prepare(
            "SELECT ref_key, sent_at, emoji, added, at FROM chat_reaction
             WHERE server_id = ?1 AND conversation_key = ?2 AND pending = 1
               AND conversation_kind = 'private' AND at >= ?3",
        )?;
        let rows = stmt.query_map(params![server, partner, since], |row| {
            let key: Vec<u8> = row.get(0)?;
            Ok((key, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
        })?;
        let mut found = Vec::new();
        for row in rows {
            let (key, sent_at, emoji, added, at) = row?;
            let Ok(ref_key) = <[u8; 16]>::try_from(key.as_slice()) else {
                continue;
            };
            found.push(PendingReaction {
                target: ReactionTarget {
                    conversation: Conversation::Private(partner.to_owned()),
                    ref_key,
                    sent_at,
                },
                emoji,
                added,
                at,
            });
        }
        Ok(found)
    }

    /// Marks the own reactions with `emoji` on `target` as received by the partner, or as
    /// waiting for them (FR-27.52).
    pub fn set_reaction_pending(
        &self,
        server: ServerId,
        target: &ReactionTarget,
        reactor: &str,
        emoji: &str,
        pending: bool,
    ) -> Result<()> {
        let (kind, key) = target.conversation.parts();
        self.conn.execute(
            "UPDATE chat_reaction SET pending = ?8
             WHERE server_id = ?1 AND conversation_kind = ?2 AND conversation_key = ?3
               AND ref_key = ?4 AND sent_at BETWEEN ?5 - ?9 AND ?5 + ?9 AND reactor = ?6
               AND emoji = ?7",
            params![
                server,
                kind,
                key,
                target.ref_key.as_slice(),
                target.sent_at,
                reactor,
                emoji,
                pending,
                SKEW_MS
            ],
        )?;
        Ok(())
    }

    /// Drops removed states and reactions whose message never arrived once they are older
    /// than [`REACTION_KEEP_MS`], and own private reactions stop waiting for the partner after
    /// `partner_wait` (section 7, FR-27.52).
    pub fn prune_reactions(&self, now: UnixMillis, partner_wait: UnixMillis) -> Result<()> {
        self.flush_pending()?;
        let cutoff = now.saturating_sub(REACTION_KEEP_MS);
        self.conn.execute(
            "DELETE FROM chat_reaction AS r
             WHERE r.at < ?1 AND (r.added = 0 OR NOT EXISTS (
                 SELECT 1 FROM chat_message m
                 WHERE m.server_id = r.server_id AND m.conversation_kind = r.conversation_kind
                   AND m.conversation_key = r.conversation_key
                   AND COALESCE(m.orig_ref_key, m.ref_key) = r.ref_key
                   AND m.sent_at BETWEEN r.sent_at - ?2 AND r.sent_at + ?2))",
            params![cutoff, SKEW_MS],
        )?;
        self.conn.execute(
            "UPDATE chat_reaction SET pending = 0 WHERE pending = 1 AND at < ?1",
            [now.saturating_sub(partner_wait)],
        )?;
        Ok(())
    }
}

/// Erases the reactions of the message `id`, and their records in the own change log, inside
/// the transaction that deletes it (FR-27.49).
pub(crate) fn erase_message_reactions(tx: &Transaction<'_>, id: i64) -> Result<()> {
    tx.execute(
        "DELETE FROM history_reaction_change AS r WHERE EXISTS (
             SELECT 1 FROM chat_message m
             WHERE m.id = ?1 AND m.conversation_kind = 'channel' AND r.server_id = m.server_id
               AND r.channel_key = m.conversation_key
               AND r.ref_key = COALESCE(m.orig_ref_key, m.ref_key)
               AND r.sent_at BETWEEN m.sent_at - ?2 AND m.sent_at + ?2)",
        params![id, SKEW_MS],
    )?;
    tx.execute(
        "DELETE FROM chat_reaction AS r WHERE EXISTS (
             SELECT 1 FROM chat_message m
             WHERE m.id = ?1 AND r.server_id = m.server_id
               AND r.conversation_kind = m.conversation_kind
               AND r.conversation_key = m.conversation_key
               AND r.ref_key = COALESCE(m.orig_ref_key, m.ref_key)
               AND r.sent_at BETWEEN m.sent_at - ?2 AND m.sent_at + ?2)",
        params![id, SKEW_MS],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
