//! The messages only the current connection can vouch for (spec 21 FR-21.22): messages of
//! people without a certificate, whose only identity is the session that sent them, and
//! messages that were shown but not stored (`tmp-` ids: history saving off, a private chat
//! with a guest). Changes to them work while the connection lasts and are never pending; the
//! index is bounded and dropped when the connection ends.

use std::collections::VecDeque;

use mumcord_store::{ChangeState, ChatMessage, Conversation, StoredMessage, UnixMillis};

use crate::chat::changes::{self, Edit, MessageChange, Refusal, Revision};
use crate::history_sync::v2::refkeys::store_ref_key;
use crate::session::ConversationRef;

/// Messages kept at most; the oldest go first.
const MAX_ENTRIES: usize = 512;
/// Bytes of text kept for unstored messages at most (they may hold inline pictures).
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
/// Quote keys kept per message (FR-21.40).
const MAX_QUOTE_KEYS: usize = mumcord_store::MAX_QUOTE_KEYS;

/// Which conversation a notice means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope<'a> {
    /// The channel with this key.
    Channel(&'a str),
    /// A private chat; which one follows from who sent the notice (FR-21.11).
    Private,
}

/// One message of the current connection.
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    /// The id the UI knows the message by: a store id, or `tmp-<n>`.
    pub id: String,
    pub conversation: ConversationRef,
    /// The session that sent it; `None` once that person left, so nobody who gets the same
    /// session number later can change it.
    pub sender_session: Option<u32>,
    /// Whether the message raised the unread count of its conversation.
    pub counted_unread: bool,
    /// The message as the rules of a change see it. For a stored message the store row holds
    /// the text and the change state; this copy then only says who sent it, when and with
    /// which reference key.
    pub message: StoredMessage,
}

impl Entry {
    /// A message as it was just sent or received. `part` is the conversation part of its
    /// reference key; `stored` is its store id when it was saved.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: String,
        conversation: ConversationRef,
        part: Conversation,
        sender_name: &str,
        sender_cert_hash: Option<&str>,
        sender_session: Option<u32>,
        sent_at: UnixMillis,
        body: &str,
        counted_unread: bool,
    ) -> Self {
        let key = store_ref_key(
            changes::conversation_part(&part),
            sender_name,
            sender_cert_hash,
            body,
        );
        let stored = id.parse::<i64>().ok();
        Self {
            conversation,
            sender_session,
            counted_unread,
            message: StoredMessage {
                server_id: 0,
                message: ChatMessage {
                    id: stored.unwrap_or_default(),
                    conversation: part,
                    sender_name: sender_name.to_owned(),
                    sender_cert_hash: sender_cert_hash.map(str::to_owned),
                    sent_at,
                    // A stored message has its text in the store.
                    body: if stored.is_some() {
                        String::new()
                    } else {
                        body.to_owned()
                    },
                },
                ref_key: Some(key),
                orig_ref_key: None,
                synced: false,
                change: ChangeState::default(),
            },
            id,
        }
    }

    /// The store id of a message that was saved.
    pub fn stored_id(&self) -> Option<i64> {
        self.id.parse().ok()
    }

    /// Whether a notice from `session`, for which the server reports the certificate `cert`,
    /// comes from the author (FR-21.17, FR-21.22): the same certificate, or for a message
    /// written without one the very session that sent it. A name proves nothing.
    pub fn written_by(&self, session: u32, cert: Option<&str>) -> bool {
        match self.message.message.sender_cert_hash.as_deref() {
            Some(author) => changes::is_author(Some(author), cert),
            None => self.sender_session == Some(session),
        }
    }

    fn in_scope(&self, scope: Scope<'_>) -> bool {
        match (&self.message.message.conversation, scope) {
            (Conversation::Channel(own), Scope::Channel(key)) => own == key,
            (Conversation::Private(_), Scope::Private) => true,
            _ => false,
        }
    }

    /// The message as the UI patches it in.
    fn change(&self, now: UnixMillis) -> MessageChange {
        MessageChange {
            message_id: self.id.clone(),
            ..changes::message_change(&self.message, now)
        }
    }

    fn remember_quotes(&mut self, added: &[[u8; 16]]) {
        let keys = &mut self.message.change.quote_keys;
        for key in added {
            if !keys.contains(key) {
                keys.push(*key);
            }
        }
        let extra = keys.len().saturating_sub(MAX_QUOTE_KEYS);
        keys.drain(..extra);
    }

    /// Carries out an edit of an unstored message by the rules of a stored one (FR-21.18).
    pub fn edit(
        &mut self,
        edit: &Edit<'_>,
        now: UnixMillis,
        tolerance: UnixMillis,
    ) -> Result<MessageChange, Refusal> {
        changes::check_body(edit.body)?;
        let message = &self.message.message;
        let key = store_ref_key(
            changes::conversation_part(&message.conversation),
            &message.sender_name,
            message.sender_cert_hash.as_deref(),
            edit.body,
        );
        let new = Revision {
            rev: edit.rev,
            at: edit.at,
            key,
        };
        changes::check_edit(&self.message, &new, now, tolerance)?;
        self.message.orig_ref_key = self.message.original_ref_key();
        self.message.ref_key = Some(key);
        self.message.message.body = edit.body.to_owned();
        self.message.change.edited_at = Some(edit.at);
        self.message.change.edit_rev = edit.rev;
        self.remember_quotes(edit.quote_keys);
        Ok(self.change(now))
    }

    /// Carries out the deletion of an unstored message: the text goes, the placeholder stays.
    pub fn delete(
        &mut self,
        quote_keys: &[[u8; 16]],
        now: UnixMillis,
    ) -> Result<MessageChange, Refusal> {
        changes::check_deletion(&self.message)?;
        self.message.orig_ref_key = self.message.original_ref_key();
        self.message.ref_key = None;
        self.message.message.body.clear();
        self.message.change.deleted_at = Some(now);
        self.remember_quotes(quote_keys);
        Ok(self.change(now))
    }
}

/// What looking a notice's message up came to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Lookup {
    /// No message of this connection has that reference.
    Unknown,
    /// There is such a message, but the sender of the notice did not write it.
    NotAuthor,
    /// The position of the message the notice means.
    Found(usize),
}

/// The index of one connection.
#[derive(Default)]
pub(crate) struct Index {
    entries: VecDeque<Entry>,
}

impl Index {
    pub fn record(&mut self, entry: Entry) {
        self.entries.push_back(entry);
        let bytes = |entries: &VecDeque<Entry>| -> usize {
            entries.iter().map(|e| e.message.message.body.len()).sum()
        };
        while self.entries.len() > MAX_ENTRIES
            || (self.entries.len() > 1 && bytes(&self.entries) > MAX_BODY_BYTES)
        {
            self.entries.pop_front();
        }
    }

    /// The message with the reference key `key` for its text as originally sent, written by
    /// the sender of the notice and sent nearest to `expected` (FR-21.13, FR-21.15).
    pub fn find(
        &self,
        scope: Scope<'_>,
        key: &[u8; 16],
        expected: UnixMillis,
        session: u32,
        cert: Option<&str>,
    ) -> Lookup {
        let candidates: Vec<(usize, &Entry)> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.in_scope(scope) && e.message.original_ref_key() == Some(*key))
            .collect();
        let by_author = candidates
            .iter()
            .filter(|(_, e)| e.written_by(session, cert))
            .copied();
        match changes::nearest(by_author, expected, |(_, e)| e.message.message.sent_at) {
            Some((at, _)) => Lookup::Found(at),
            None if changes::nearest(candidates, expected, |(_, e)| e.message.message.sent_at)
                .is_some() =>
            {
                Lookup::NotAuthor
            }
            None => Lookup::Unknown,
        }
    }

    pub fn position(&self, id: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.id == id)
    }

    pub fn get(&self, at: usize) -> Option<&Entry> {
        self.entries.get(at)
    }

    pub fn get_mut(&mut self, at: usize) -> Option<&mut Entry> {
        self.entries.get_mut(at)
    }

    /// `session` left: the messages it wrote without a certificate can no longer be changed
    /// by anyone, whoever gets that session number next (FR-21.22).
    pub fn forget_session(&mut self, session: u32) {
        for entry in &mut self.entries {
            if entry.sender_session == Some(session) {
                entry.sender_session = None;
            }
        }
    }

    /// Where the message at `at` stands among the messages of its conversation that raised
    /// the unread count, counted from the newest (1 = the newest). It still counts as unread
    /// when this is at most the conversation's unread count (FR-21.41). `None` for a message
    /// that never counted.
    pub fn unread_position(&self, at: usize) -> Option<u32> {
        let entry = self.entries.get(at).filter(|e| e.counted_unread)?;
        let later = self
            .entries
            .iter()
            .skip(at + 1)
            .filter(|e| {
                e.counted_unread
                    && e.conversation == entry.conversation
                    && e.message.change.deleted_at.is_none()
            })
            .count();
        Some(u32::try_from(later).unwrap_or(u32::MAX).saturating_add(1))
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::changes::EDIT_TOLERANCE_MS;

    const NOW: UnixMillis = 1_700_000_000_000;

    fn lobby() -> Conversation {
        Conversation::Channel("Lobby".into())
    }

    fn guest(id: &str, session: u32, sent_at: UnixMillis, body: &str) -> Entry {
        Entry::new(
            id.to_owned(),
            ConversationRef::Channel { channel_id: 1 },
            lobby(),
            "Gast",
            None,
            Some(session),
            sent_at,
            body,
            true,
        )
    }

    fn key(body: &str) -> [u8; 16] {
        store_ref_key("Lobby", "Gast", None, body)
    }

    #[test]
    fn a_guests_message_is_found_only_for_the_session_that_sent_it() {
        let mut index = Index::default();
        index.record(guest("tmp-1", 7, NOW, "hello"));
        let find = |index: &Index, session, cert| {
            index.find(Scope::Channel("Lobby"), &key("hello"), NOW, session, cert)
        };
        assert_eq!(find(&index, 7, None), Lookup::Found(0));
        // Another guest, also one who took the same name, and someone with a certificate.
        assert_eq!(find(&index, 8, None), Lookup::NotAuthor);
        assert_eq!(find(&index, 8, Some("aa")), Lookup::NotAuthor);
        // Another channel, a private chat, another text, another time.
        let other = |scope, body: &str, at| index.find(scope, &key(body), at, 7, None);
        assert_eq!(other(Scope::Channel("Raid"), "hello", NOW), Lookup::Unknown);
        assert_eq!(other(Scope::Private, "hello", NOW), Lookup::Unknown);
        assert_eq!(other(Scope::Channel("Lobby"), "bye", NOW), Lookup::Unknown);
        assert_eq!(
            other(Scope::Channel("Lobby"), "hello", NOW + 60_000),
            Lookup::Unknown
        );
        // The guest left; whoever gets session 7 next is not the author.
        index.forget_session(7);
        assert_eq!(find(&index, 7, None), Lookup::NotAuthor);
    }

    #[test]
    fn an_unstored_message_with_a_certificate_follows_the_certificate() {
        let mut index = Index::default();
        index.record(Entry::new(
            "tmp-1".into(),
            ConversationRef::PrivateSession { session: 3 },
            Conversation::Private(String::new()),
            "Alex",
            Some("aa11"),
            Some(5),
            NOW,
            "hi",
            false,
        ));
        let key = store_ref_key("private", "Alex", Some("aa11"), "hi");
        let find = |session, cert| index.find(Scope::Private, &key, NOW, session, cert);
        // Any session with the author's certificate (FR-21.23), nobody else.
        assert_eq!(find(5, Some("aa11")), Lookup::Found(0));
        assert_eq!(find(9, Some("aa11")), Lookup::Found(0));
        assert_eq!(find(5, Some("bb22")), Lookup::NotAuthor);
        assert_eq!(find(5, None), Lookup::NotAuthor);
    }

    #[test]
    fn edits_of_an_unstored_message_follow_the_rules_of_a_stored_one() {
        let mut entry = guest("tmp-1", 7, NOW, "crahs");
        let original = entry.message.original_ref_key();
        let edit = |body, rev, at| Edit {
            body,
            rev,
            at,
            quote_keys: &[[9; 16]],
        };
        let change = entry
            .edit(&edit("crash", 1, NOW + 10), NOW + 20, EDIT_TOLERANCE_MS)
            .expect("edit");
        assert_eq!(change.message_id, "tmp-1");
        assert_eq!(change.body, "crash");
        assert_eq!(change.edited_at, Some(NOW + 10));
        assert_eq!(change.quote_keys.len(), 1);
        // The reference still names the text as originally sent (FR-21.12).
        assert_eq!(entry.message.original_ref_key(), original);
        // An older or repeated revision, an empty text, a message past the limit.
        assert_eq!(
            entry.edit(&edit("again", 1, NOW + 5), NOW + 30, EDIT_TOLERANCE_MS),
            Err(Refusal::StaleRevision)
        );
        assert_eq!(
            entry.edit(&edit(" ", 2, NOW + 40), NOW + 40, EDIT_TOLERANCE_MS),
            Err(Refusal::Empty)
        );
        let late = NOW + changes::EDIT_LIMIT_MS + EDIT_TOLERANCE_MS;
        assert_eq!(
            entry.edit(&edit("late", 2, late), late, EDIT_TOLERANCE_MS),
            Err(Refusal::TooOld)
        );
        // A deletion is final.
        let gone = entry.delete(&[[8; 16]], NOW + 50).expect("delete");
        assert_eq!(gone.body, "");
        assert_eq!(gone.deleted_at, Some(NOW + 50));
        assert_eq!(gone.quote_keys.len(), 2);
        assert_eq!(entry.message.original_ref_key(), original);
        assert_eq!(entry.delete(&[], NOW + 60), Err(Refusal::Deleted));
        assert_eq!(
            entry.edit(&edit("back", 3, NOW + 70), NOW + 70, EDIT_TOLERANCE_MS),
            Err(Refusal::Deleted)
        );
    }

    #[test]
    fn the_index_is_bounded_in_count_and_in_bytes() {
        let mut index = Index::default();
        for n in 0..(MAX_ENTRIES + 20) {
            index.record(guest(&format!("tmp-{n}"), 7, NOW, "x"));
        }
        assert_eq!(index.len(), MAX_ENTRIES);
        assert_eq!(index.position("tmp-0"), None);
        let big = "x".repeat(MAX_BODY_BYTES / 2 + 1);
        index.record(guest("tmp-a", 7, NOW, &big));
        index.record(guest("tmp-b", 7, NOW, &big));
        assert_eq!(index.len(), 1);
        // A stored message keeps no text here.
        index.record(guest("12", 7, NOW, &big));
        assert_eq!(index.len(), 2);
    }

    #[test]
    fn the_newest_counted_messages_of_a_conversation_are_the_unread_ones() {
        let mut index = Index::default();
        index.record(guest("tmp-1", 7, NOW, "one"));
        index.record(guest("tmp-2", 7, NOW + 1, "two"));
        let mut own = guest("tmp-3", 7, NOW + 2, "own");
        own.counted_unread = false;
        index.record(own);
        index.record(guest("tmp-4", 7, NOW + 3, "three"));
        assert_eq!(index.unread_position(0), Some(3));
        assert_eq!(index.unread_position(1), Some(2));
        assert_eq!(index.unread_position(2), None);
        assert_eq!(index.unread_position(3), Some(1));
        // A deleted message no longer counts for the ones before it.
        let newest = index.get_mut(3).expect("entry");
        newest.delete(&[], NOW + 9).expect("delete");
        assert_eq!(index.unread_position(1), Some(1));
    }
}
