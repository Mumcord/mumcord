//! The changes list on the requester side (spec 16 FR-16.49, FR-16.50, amended by spec 21):
//! after a sync round, each holder with a certificate that speaks v2 is asked what changed
//! since the stored cursor, and every record goes through one function that decides what it
//! may do.
//!
//! A record is **author-verified** when the holder's certificate is the record's author
//! (`by`, spec 21 FR-21.17): it is carried out like a live notice from the author, with every
//! rule of spec 21, and a deletion leaves a deletion marker whether or not the message is here
//! (FR-21.16). Every other record is **second-hand** (FR-21.19) and is handled by what this
//! client holds: "hearsay may replace hearsay, never what you received yourself". A message
//! received first-hand is only hidden (deletion) or marked (edit) until the author's own
//! client confirms; a copy that came from someone's history is changed; for a message not here
//! only a deletion leaves a marker. Second-hand records are never logged or passed on
//! (FR-21.21).
//!
//! Also here: the own change log (FR-21.27), which only author-verified changes of channel
//! messages enter, and asking authors to confirm what a holder passed on (FR-21.29).

use mumcord_store::{
    ChangeKind, Conversation, LoggedChange, ReactionSource, ServerId, StoredMessage, SyncCursor,
    Tombstone, UnixMillis,
};

use super::core::ChangesAsk;
use super::images;
use super::search::Asked;
use super::v2::wire::{Answer, ChangeRecord, ChangeWhat, Request};
use crate::chat::changes::{self, EDIT_TOLERANCE_MS, Edit};
use crate::chat::{now_millis, sanitize_message_html};
use crate::history_sync::v2::refkeys::store_ref_key;
use crate::msgedit::receive::{Verdict, Who, edited_body};
use crate::msgedit::wire::{Change, Notice};
use crate::p2p::ConsentPrompt;
use crate::react::{Holder, ReactionRecord};
use crate::session::{Engine, lock};

/// Requests for one holder and channel in a row; the rest waits for the next round.
const MAX_ROUNDS: usize = 10;

/// What [`Engine::history_apply_change`] did with a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Applied {
    /// Carried out (or remembered as a deletion marker for a message not here).
    Done,
    /// Refused by the rules of spec 21, or nothing to do.
    Refused,
    /// From someone other than the author: a message received first-hand was hidden or
    /// marked, which its author is asked to confirm (FR-21.19, FR-21.29).
    Reported,
}

/// An author-verified change of a channel message for the own change log (FR-21.27).
pub(crate) struct Verified<'a> {
    pub channel_key: &'a str,
    pub author_cert: &'a str,
    /// The reference key of the text as originally sent.
    pub original: [u8; 16],
    /// When the message was sent, by the own clock.
    pub sent_at: UnixMillis,
    pub at: UnixMillis,
    pub rev: u32,
    pub quote_keys: &'a [[u8; 16]],
    /// The complete new body of an edit, with its pictures inline; `None` for a deletion.
    pub body: Option<&'a str>,
}

impl Engine {
    /// Reads the changes list of `ask.holder` from the stored cursor and applies it. Runs in
    /// the background: the direct-connection question is never shown (FR-16.9).
    pub(crate) async fn history_fetch_changes(&self, server_id: ServerId, ask: ChangesAsk) {
        let mut dropped = 0usize;
        let mut applied = 0usize;
        let mut reported = 0usize;
        for _ in 0..MAX_ROUNDS {
            let cursor = lock(&self.store_handle()).sync_cursor(server_id, &ask.cert, &ask.key);
            let cursor = match cursor {
                Ok(cursor) => cursor,
                Err(e) => {
                    tracing::warn!(error = %e, "history sync: reading a changes cursor failed");
                    return;
                }
            };
            let since = cursor.map(|c| (c.epoch, c.seq));
            let request = |limit: usize| Request::Changes {
                channel: ask.channel,
                since,
                limit: u32::try_from(limit).unwrap_or(u32::MAX),
            };
            let answers = match self
                .history_v2_ask(
                    server_id,
                    ask.holder,
                    ask.channel,
                    request,
                    ConsentPrompt::Never,
                )
                .await
            {
                Asked::Answers { answers, .. } => answers,
                Asked::Failed { .. } => {
                    tracing::debug!("history sync: a holder did not answer for changes");
                    return;
                }
            };
            let Some(Answer::Changes {
                epoch,
                next,
                more,
                reset,
                records,
            }) = answers.into_iter().next()
            else {
                tracing::debug!("history sync: a holder refused its changes list");
                return;
            };
            if reset {
                tracing::debug!("history sync: a holder's change log was recreated");
            }
            for record in &records {
                match self.history_apply_change(server_id, &ask, record) {
                    Applied::Done => applied += 1,
                    Applied::Reported => reported += 1,
                    Applied::Refused => dropped += 1,
                }
            }
            let stored = lock(&self.store_handle()).set_sync_cursor(
                server_id,
                &ask.cert,
                &ask.key,
                SyncCursor { epoch, seq: next },
                now_millis(),
            );
            if let Err(e) = stored {
                tracing::warn!(error = %e, "history sync: storing a changes cursor failed");
                return;
            }
            if !more {
                break;
            }
        }
        tracing::debug!(
            applied,
            reported,
            dropped,
            "history sync: changes list read"
        );
        if reported > 0 {
            self.history_ask_authors(server_id, None);
        }
    }

    /// The one function every received change record goes through (FR-16.50), also an edited
    /// copy a holder sent with a message (FR-16.28): author-verified records are carried out
    /// in full, all others by what this client holds (FR-21.19).
    pub(crate) fn history_apply_change(
        &self,
        server_id: ServerId,
        ask: &ChangesAsk,
        record: &ChangeRecord,
    ) -> Applied {
        // The rules are measured at the time of the change: an edit made within 24 hours
        // counts, however late it arrives. A change cannot be newer than the moment it is read.
        let now = now_millis();
        let at = record.at.min(now);
        if let ChangeWhat::React { emoji, on } = &record.what {
            return self.apply_reaction_record(server_id, ask, record, emoji, *on, at, now);
        }
        if record.by.eq_ignore_ascii_case(&ask.cert) {
            self.apply_authors_record(server_id, ask, record, at)
        } else {
            self.apply_second_hand(server_id, ask, record, at)
        }
    }

    /// A `react` record (spec 27 FR-27.33, FR-27.34): from the reactor's own client it is
    /// first-hand; from anyone else it is second-hand, shown with the holder's name, and the
    /// reactor's own client is asked about it (FR-27.56).
    #[allow(clippy::too_many_arguments)]
    fn apply_reaction_record(
        &self,
        server_id: ServerId,
        ask: &ChangesAsk,
        record: &ChangeRecord,
        emoji: &str,
        on: bool,
        at: UnixMillis,
        now: UnixMillis,
    ) -> Applied {
        let holder = Holder {
            cert: &ask.cert,
            name: &ask.name,
        };
        let reaction = ReactionRecord {
            channel_key: &ask.key,
            ref_key: record.m.k,
            sent_at: record.m.ts,
            at,
            by: &record.by,
            emoji,
            on,
        };
        match self.carry_out_reaction_record(server_id, &holder, &reaction, now) {
            Ok(Some(ReactionSource::SecondHand)) => Applied::Reported,
            Ok(Some(_)) => Applied::Done,
            Ok(None) | Err(_) => Applied::Refused,
        }
    }

    /// A record from the author's own client (FR-21.17): carried out like a live notice.
    fn apply_authors_record(
        &self,
        server_id: ServerId,
        ask: &ChangesAsk,
        record: &ChangeRecord,
        at: UnixMillis,
    ) -> Applied {
        let change = match &record.what {
            ChangeWhat::Edit { body: Some(body) } => Change::Edit { body: body.clone() },
            // Without its text an edit cannot be carried out.
            ChangeWhat::Edit { body: None } => return Applied::Refused,
            ChangeWhat::Delete => Change::Delete,
            ChangeWhat::React { .. } => return Applied::Refused,
        };
        let notice = Notice {
            change,
            channel: Some(ask.key.clone()),
            message: record.m,
            // Matched by reference and time as in FR-16.25, not by the age of a live notice.
            now: at,
            at: record.at,
            rev: record.rev,
            quote_keys: record.qk.clone(),
        };
        let who = Who {
            session: ask.holder,
            cert: Some(ask.cert.clone()),
            own_cert: self.session_ctx_for(server_id).ok().and_then(|ctx| {
                ctx.handle
                    .with_state(|s| s.own_user().and_then(|u| u.cert_hash.clone()))
            }),
        };
        match self.carry_out_notice(server_id, &who, &notice, at) {
            Verdict::Applied | Verdict::NotHeld => Applied::Done,
            Verdict::Refused(_) => Applied::Refused,
        }
    }

    /// A record passed on by a holder that is not its author (FR-21.19). It never puts new
    /// words under the author's name on a message received first-hand, and it is never logged.
    fn apply_second_hand(
        &self,
        server_id: ServerId,
        ask: &ChangesAsk,
        record: &ChangeRecord,
        at: UnixMillis,
    ) -> Applied {
        let found = changes::find_target(
            &lock(&self.store_handle()),
            server_id,
            &Conversation::Channel(ask.key.clone()),
            &record.by,
            &record.m.k,
            record.m.ts,
        );
        let held = match found {
            Ok(held) => held,
            Err(e) => {
                tracing::warn!(error = %e, "history sync: looking up a changed message failed");
                return Applied::Refused;
            }
        };
        match (&record.what, held) {
            (ChangeWhat::Delete, None) => {
                // Not here: it must not arrive later through sync (FR-21.30).
                self.add_marker(server_id, ask, record, at, false);
                Applied::Done
            }
            (ChangeWhat::Delete, Some(held)) if held.change.deleted_at.is_some() => {
                Applied::Refused
            }
            (ChangeWhat::Delete, Some(held)) if held.synced => {
                // Hearsay replaces hearsay: a copy from someone's history is erased.
                let erased = self.delete_unlogged(server_id, &held, &record.qk, at);
                self.add_marker(server_id, ask, record, at, false);
                if erased {
                    Applied::Done
                } else {
                    Applied::Refused
                }
            }
            (ChangeWhat::Delete, Some(held)) => {
                let hidden =
                    lock(&self.store_handle()).hide_message(held.message.id, at, &ask.name);
                self.add_marker(server_id, ask, record, at, false);
                self.after_report(server_id, &held, hidden)
            }
            (ChangeWhat::Edit { .. } | ChangeWhat::React { .. }, None) => Applied::Refused,
            (ChangeWhat::React { .. }, Some(_)) => Applied::Refused,
            (ChangeWhat::Edit { body }, Some(held)) => {
                if held.change.deleted_at.is_some()
                    || changes::edit_limit_passed(held.message.sent_at, at, EDIT_TOLERANCE_MS)
                    || record.rev <= held.change.edit_rev
                {
                    return Applied::Refused;
                }
                if held.synced {
                    return match body {
                        Some(body) => self.replace_synced(server_id, ask, record, &held, body, at),
                        None => Applied::Refused,
                    };
                }
                let unchanged = body.as_deref().is_some_and(|body| {
                    changes::same_text(&sanitize_message_html(body), &held.message.body)
                });
                if unchanged || held.change.reported.is_some() {
                    return Applied::Refused;
                }
                let marked =
                    lock(&self.store_handle()).mark_message_edited(held.message.id, &ask.name);
                self.after_report(server_id, &held, marked)
            }
        }
    }

    /// Tells the UI what a second-hand record left on a message received first-hand.
    fn after_report(
        &self,
        server_id: ServerId,
        held: &StoredMessage,
        written: mumcord_store::Result<bool>,
    ) -> Applied {
        let after = written.and_then(|done| {
            if done {
                lock(&self.store_handle()).message_for_change(server_id, held.message.id)
            } else {
                Ok(None)
            }
        });
        match after {
            Ok(Some(after)) => {
                self.emit_message_change(server_id, &changes::message_change(&after, now_millis()));
                Applied::Reported
            }
            Ok(None) => Applied::Refused,
            Err(e) => {
                tracing::warn!(error = %e, "history sync: marking a changed message failed");
                Applied::Refused
            }
        }
    }

    /// A passed-on edit of a copy that came from someone's history: the copy takes the new
    /// text and is labelled as coming from the history of the holder that passed it on.
    fn replace_synced(
        &self,
        server_id: ServerId,
        ask: &ChangesAsk,
        record: &ChangeRecord,
        held: &StoredMessage,
        body: &str,
        at: UnixMillis,
    ) -> Applied {
        let Ok(body) = edited_body(body, &held.message.body, held.message.sent_at) else {
            return Applied::Refused;
        };
        let edit = Edit {
            body: &body,
            rev: record.rev,
            at,
            quote_keys: &record.qk,
        };
        let change = {
            let handle = self.store_handle();
            let store = lock(&handle);
            changes::apply_edit(&store, held, &edit, store_ref_key, at, EDIT_TOLERANCE_MS).and_then(
                |change| {
                    store
                        .set_synced_from(held.message.id, &ask.name)
                        .map(|()| change)
                        .map_err(|_| changes::Refusal::Failed)
                },
            )
        };
        match change {
            Ok(change) => {
                self.emit_message_change(server_id, &change);
                Applied::Done
            }
            Err(_) => Applied::Refused,
        }
    }

    /// Stores the deletion marker of a record (FR-21.30); `verified` when the author made it.
    fn add_marker(
        &self,
        server_id: ServerId,
        ask: &ChangesAsk,
        record: &ChangeRecord,
        at: UnixMillis,
        verified: bool,
    ) {
        let tombstone = Tombstone {
            channel_key: ask.key.clone(),
            ref_key: record.m.k,
            sent_at: record.m.ts,
            deleted_at: at,
            quote_keys: record.qk.clone(),
            verified,
        };
        if let Err(e) = lock(&self.store_handle()).add_tombstone(server_id, &tombstone) {
            tracing::warn!(error = %e, "history sync: storing a deletion marker failed");
        }
    }

    /// Writes an author-verified change of a channel message into the own change log, and
    /// for a deletion an author-verified deletion marker (FR-21.27, FR-21.30). Only changes
    /// this client verified itself get here, so it never passes on hearsay (FR-21.21). An
    /// edit goes in with its pictures as references, as a notice carries them (FR-21.25).
    pub(crate) fn log_verified_change(&self, server_id: ServerId, change: &Verified<'_>) {
        let kind = match change.body {
            Some(body) => ChangeKind::Edit {
                body: images::to_references(body, |_, _| true).0,
            },
            None => ChangeKind::Delete,
        };
        let handle = self.store_handle();
        let store = lock(&handle);
        if kind == ChangeKind::Delete {
            let tombstone = Tombstone {
                channel_key: change.channel_key.to_owned(),
                ref_key: change.original,
                sent_at: change.sent_at,
                deleted_at: change.at,
                quote_keys: change.quote_keys.to_vec(),
                verified: true,
            };
            if let Err(e) = store.add_tombstone(server_id, &tombstone) {
                tracing::warn!(error = %e, "storing a deletion marker failed");
            }
            // Its reactions go too, also where the message is not here (FR-27.49, FR-27.50).
            if let Err(e) = store.erase_channel_reactions(
                server_id,
                change.channel_key,
                &change.original,
                change.sent_at,
            ) {
                tracing::warn!(error = %e, "erasing the reactions of a deleted message failed");
            }
        }
        let logged = store.log_change(
            server_id,
            &LoggedChange {
                seq: 0,
                channel_key: change.channel_key.to_owned(),
                kind,
                ref_key: change.original,
                sent_at: change.sent_at,
                at: change.at,
                by_cert: change.author_cert.to_owned(),
                rev: change.rev.max(1),
                quote_keys: change.quote_keys.to_vec(),
            },
        );
        if let Err(e) = logged {
            tracing::warn!(error = %e, "writing the change log failed");
        }
    }

    /// Asks the authors of messages whose change a holder passed on and that their client has
    /// not confirmed yet for their own changes list (FR-21.29), and likewise the people whose
    /// reactions only a holder reported (spec 27 FR-27.56): every present one, or only the
    /// session `only` that just said hello. Only clients that speak history sync v2 have such
    /// a list, and only those that announced `react` list reactions.
    pub(crate) fn history_ask_authors(&self, server_id: ServerId, only: Option<u32>) {
        let wanted = {
            let handle = self.store_handle();
            let store = lock(&handle);
            store.unconfirmed_changes(server_id).and_then(|edits| {
                let reactions = store.second_hand_reactors(server_id)?;
                Ok(edits
                    .into_iter()
                    .map(|(cert, key)| (cert, key, false))
                    .chain(reactions.into_iter().map(|(cert, key)| (cert, key, true)))
                    .collect::<Vec<_>>())
            })
        };
        let wanted = match wanted {
            Ok(wanted) => wanted,
            Err(e) => {
                tracing::warn!(error = %e, "reading unconfirmed message changes failed");
                return;
            }
        };
        if wanted.is_empty() {
            return;
        }
        let Ok(ctx) = self.session_ctx_for(server_id) else {
            return;
        };
        let speaks = |session: u32, reactions: bool| {
            lock(self.mumcord_state())
                .get(&server_id)
                .and_then(|p| p.features(session))
                .is_some_and(|f| {
                    let has = |name: &str| f.iter().any(|x| x == name);
                    has(super::FEATURE_V2) && (!reactions || has(crate::react::FEATURE))
                })
        };
        let authors: Vec<(u32, String, String)> = ctx.handle.with_state(|s| {
            s.users
                .values()
                .filter(|u| Some(u.session) != s.session && only.is_none_or(|o| o == u.session))
                .filter_map(|u| Some((u.session, u.cert_hash.clone()?, u.name.clone())))
                .collect()
        });
        let mut asks: Vec<ChangesAsk> = Vec::new();
        for (cert, key, reactions) in wanted {
            let Some(channel) =
                ctx.resolve_channel_path(&crate::session::convert::split_path(&key))
            else {
                continue;
            };
            for (session, author, name) in &authors {
                let asked = asks.iter().any(|a| a.holder == *session && a.key == key);
                if author.eq_ignore_ascii_case(&cert) && !asked && speaks(*session, reactions) {
                    asks.push(ChangesAsk {
                        holder: *session,
                        cert: author.clone(),
                        name: name.clone(),
                        channel,
                        key: key.clone(),
                    });
                }
            }
        }
        if !asks.is_empty() {
            super::ask_changes(self.history_sync_state(), &ctx, asks);
        }
    }
}

#[cfg(test)]
mod tests {
    use mumcord_store::{NewChatMessage, NewServer, ReportedKind};

    use super::*;
    use crate::history_sync::v2::wire::MessageRef;
    use crate::session::{EngineEvent, EventReceiver};

    /// The author of the messages, and a holder that is someone else.
    const AUTHOR: &str = "a1a1";
    const HOLDER: &str = "b2b2";
    const HOUR: UnixMillis = 60 * 60 * 1000;

    struct Fixture {
        _dir: tempfile::TempDir,
        engine: Engine,
        events: EventReceiver,
        server: ServerId,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().expect("tempdir");
        let (engine, events) = Engine::new(
            dir.path(),
            crate::SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        let server = lock(&engine.store_handle())
            .add_server(&NewServer {
                label: "Test".into(),
                address: "localhost".into(),
                port: 64738,
                username: "Me".into(),
                save_history: true,
                identity_id: None,
            })
            .expect("server")
            .id;
        Fixture {
            _dir: dir,
            engine,
            events,
            server,
        }
    }

    fn lobby() -> Conversation {
        Conversation::Channel("Lobby".into())
    }

    impl Fixture {
        /// Stores a lobby message of the author, received live or (`from`) from someone's
        /// history; returns its id and the record reference that names it.
        fn hold(&self, sent_at: UnixMillis, body: &str, from: Option<&str>) -> (i64, MessageRef) {
            let message = NewChatMessage {
                conversation: lobby(),
                sender_name: "Alex".into(),
                sender_cert_hash: Some(AUTHOR.into()),
                sent_at,
                body: body.into(),
            };
            let handle = self.engine.store_handle();
            let store = lock(&handle);
            let id = match from {
                Some(holder) => store.insert_synced_message(self.server, &message, holder, false),
                None => store.insert_message(self.server, &message),
            }
            .expect("insert")
            .expect("id");
            let stored = store
                .message_for_change(self.server, id)
                .expect("read")
                .expect("row");
            let k = stored.original_ref_key().expect("reference key");
            (id, MessageRef { k, ts: sent_at })
        }

        fn stored(&self, id: i64) -> StoredMessage {
            lock(&self.engine.store_handle())
                .message_for_change(self.server, id)
                .expect("read")
                .expect("row")
        }

        /// A changes list of `holder` with one record.
        fn apply(&self, holder: &str, record: &ChangeRecord) -> Applied {
            let ask = ChangesAsk {
                holder: 7,
                cert: holder.into(),
                name: "Casey".into(),
                channel: 1,
                key: "Lobby".into(),
            };
            self.engine.history_apply_change(self.server, &ask, record)
        }

        fn logged(&self) -> Vec<LoggedChange> {
            lock(&self.engine.store_handle())
                .changes_from(self.server, "Lobby", 0, 100, false)
                .expect("log")
                .0
        }

        fn marked(&self, m: &MessageRef) -> bool {
            lock(&self.engine.store_handle())
                .is_tombstoned(self.server, "Lobby", &m.k, m.ts)
                .expect("marker")
        }

        fn changed(&mut self) -> Vec<changes::MessageChange> {
            let mut changed = Vec::new();
            while let Ok(event) = self.events.try_recv() {
                if let EngineEvent::MessageChanged { change, .. } = event {
                    changed.push(change);
                }
            }
            changed
        }
    }

    fn record(what: ChangeWhat, m: MessageRef, at: UnixMillis, rev: u32) -> ChangeRecord {
        ChangeRecord {
            q: 1,
            what,
            m,
            at,
            by: AUTHOR.into(),
            rev,
            qk: vec![[4; 16]],
        }
    }

    fn edit(body: &str) -> ChangeWhat {
        ChangeWhat::Edit {
            body: Some(body.into()),
        }
    }

    #[tokio::test]
    async fn a_passed_on_deletion_only_hides_what_was_received_first_hand() {
        let mut f = fixture();
        let sent = now_millis() - HOUR;
        let (id, m) = f.hold(sent, "received live", None);
        let applied = f.apply(HOLDER, &record(ChangeWhat::Delete, m, sent + 1000, 1));
        assert_eq!(applied, Applied::Reported);
        let stored = f.stored(id);
        // The text stays stored until the author confirms; it is not shown.
        assert_eq!(stored.message.body, "received live");
        assert!(stored.change.is_hidden());
        let reported = stored.change.reported.clone().expect("reported");
        assert_eq!(
            (reported.kind, reported.by.as_str()),
            (ReportedKind::Deletion, "Casey")
        );
        let changed = f.changed();
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].body, "");
        assert!(changed[0].deleted_at.is_some());
        // It does not come back through sync, and the hearsay is never passed on (FR-21.21).
        assert!(f.marked(&m));
        assert!(f.logged().is_empty());
    }

    #[tokio::test]
    async fn a_passed_on_edit_never_puts_new_words_on_a_message_received_first_hand() {
        let mut f = fixture();
        let sent = now_millis() - HOUR;
        let (id, m) = f.hold(sent, "what I said", None);
        let applied = f.apply(
            HOLDER,
            &record(edit("what I never said"), m, sent + 1000, 1),
        );
        assert_eq!(applied, Applied::Reported);
        let stored = f.stored(id);
        assert_eq!(stored.message.body, "what I said");
        assert_eq!(stored.change.edited_at, None);
        assert_eq!(
            stored.change.reported.as_ref().map(|r| r.kind),
            Some(ReportedKind::Edit)
        );
        assert_eq!(f.changed()[0].body, "what I said");
        assert!(f.logged().is_empty());
        // A second report changes nothing more.
        assert_eq!(
            f.apply(HOLDER, &record(edit("again"), m, sent + 2000, 2)),
            Applied::Refused
        );
    }

    #[tokio::test]
    async fn hearsay_replaces_hearsay() {
        let mut f = fixture();
        let sent = now_millis() - HOUR;
        let (edited, m1) = f.hold(sent, "old words", Some("Dana"));
        let (deleted, m2) = f.hold(sent + 60_000, "gone soon", Some("Dana"));
        assert_eq!(
            f.apply(HOLDER, &record(edit("new words"), m1, sent + 1000, 1)),
            Applied::Done
        );
        let after = f.stored(edited);
        assert_eq!(after.message.body, "new words");
        assert_eq!(after.change.reported, None);
        // Labelled as coming from the history of the holder that passed it on.
        assert_eq!(
            lock(&f.engine.store_handle())
                .synced_origins(&[edited])
                .expect("origins")[&edited]
                .holder,
            "Casey"
        );
        assert_eq!(
            f.apply(HOLDER, &record(ChangeWhat::Delete, m2, sent + 61_000, 1)),
            Applied::Done
        );
        let erased = f.stored(deleted);
        assert_eq!(erased.message.body, "");
        assert!(erased.change.is_erased());
        assert_eq!(f.changed().len(), 2);
        assert!(
            f.logged().is_empty(),
            "second-hand changes are never logged"
        );
    }

    #[tokio::test]
    async fn for_a_message_not_here_only_a_passed_on_deletion_leaves_a_marker() {
        let f = fixture();
        let sent = now_millis() - HOUR;
        let m = MessageRef {
            k: [9; 16],
            ts: sent,
        };
        assert_eq!(
            f.apply(HOLDER, &record(edit("x"), m, sent + 1000, 1)),
            Applied::Refused
        );
        assert!(!f.marked(&m));
        assert_eq!(
            f.apply(HOLDER, &record(ChangeWhat::Delete, m, sent + 1000, 1)),
            Applied::Done
        );
        assert!(f.marked(&m));
        assert!(f.logged().is_empty());
    }

    #[tokio::test]
    async fn the_authors_own_client_confirms_what_was_passed_on() {
        let mut f = fixture();
        let sent = now_millis() - HOUR;
        let (hidden, m1) = f.hold(sent, "delete me", None);
        let (marked, m2) = f.hold(sent + 60_000, "fix me", None);
        f.apply(HOLDER, &record(ChangeWhat::Delete, m1, sent + 1000, 1));
        f.apply(HOLDER, &record(edit("fixed"), m2, sent + 61_000, 1));
        f.changed();
        // The author's records: carried out in full, without a click.
        assert_eq!(
            f.apply(AUTHOR, &record(ChangeWhat::Delete, m1, sent + 1000, 1)),
            Applied::Done
        );
        assert_eq!(
            f.apply(AUTHOR, &record(edit("fixed"), m2, sent + 61_000, 1)),
            Applied::Done
        );
        let erased = f.stored(hidden);
        assert_eq!(erased.message.body, "");
        assert!(erased.change.is_erased());
        assert_eq!(erased.change.reported, None);
        let replaced = f.stored(marked);
        assert_eq!(replaced.message.body, "fixed");
        assert_eq!(replaced.change.reported, None);
        assert_eq!(replaced.change.edit_rev, 1);
        assert_eq!(f.changed().len(), 2);
        // What the author confirmed is passed on from here, with the author as `by`.
        let logged = f.logged();
        assert_eq!(logged.len(), 2);
        assert!(logged.iter().all(|c| c.by_cert == AUTHOR));
        assert!(f.marked(&m1));
    }

    #[tokio::test]
    async fn an_edit_made_in_time_counts_however_late_it_arrives() {
        let f = fixture();
        let sent = now_millis() - 72 * HOUR;
        let (id, m) = f.hold(sent, "typo", None);
        assert_eq!(
            f.apply(AUTHOR, &record(edit("type"), m, sent + HOUR, 1)),
            Applied::Done
        );
        assert_eq!(f.stored(id).message.body, "type");
        // One made after the limit is refused, from the author too.
        let (late, m) = f.hold(sent + 1000, "later", None);
        assert_eq!(
            f.apply(AUTHOR, &record(edit("too late"), m, sent + 48 * HOUR, 1)),
            Applied::Refused
        );
        assert_eq!(f.stored(late).message.body, "later");
    }

    #[tokio::test]
    async fn a_deleted_message_takes_no_edit_and_shows_no_text_again() {
        let f = fixture();
        let sent = now_millis() - HOUR;
        let (id, m) = f.hold(sent, "gone", None);
        f.apply(AUTHOR, &record(ChangeWhat::Delete, m, sent + 1000, 2));
        for holder in [AUTHOR, HOLDER] {
            assert_eq!(
                f.apply(holder, &record(edit("back"), m, sent + 2000, 3)),
                Applied::Refused
            );
        }
        assert_eq!(
            f.apply(HOLDER, &record(ChangeWhat::Delete, m, sent + 2000, 3)),
            Applied::Refused
        );
        let stored = f.stored(id);
        assert_eq!(stored.message.body, "");
        assert_eq!(stored.change.reported, None);
    }

    #[tokio::test]
    async fn show_message_brings_back_a_hidden_message_and_forgets_its_marker() {
        let mut f = fixture();
        let sent = now_millis() - HOUR;
        let (id, m) = f.hold(sent, "not deleted at all", None);
        f.apply(HOLDER, &record(ChangeWhat::Delete, m, sent + 1000, 1));
        f.changed();
        let shown = f
            .engine
            .message_show_reported(f.server, &id.to_string())
            .expect("show");
        assert_eq!(shown.body, "not deleted at all");
        assert_eq!(shown.deleted_at, None);
        assert_eq!(shown.reported, None);
        assert_eq!(f.changed(), [shown]);
        assert!(!f.marked(&m));
        assert!(
            f.engine
                .message_show_reported(f.server, &id.to_string())
                .is_err()
        );
    }

    fn react(emoji: &str, on: bool, m: MessageRef, at: UnixMillis, by: &str) -> ChangeRecord {
        ChangeRecord {
            q: 1,
            what: ChangeWhat::React {
                emoji: emoji.into(),
                on,
            },
            m,
            at,
            by: by.into(),
            rev: 0,
            qk: Vec::new(),
        }
    }

    impl Fixture {
        /// The reactions in place on the message `id`, as (reactor, emoji, holder named).
        fn reactions(&self, id: i64) -> Vec<(String, String, Option<String>)> {
            lock(&self.engine.store_handle())
                .message_reactions(&[id])
                .expect("reactions")
                .remove(&id)
                .unwrap_or_default()
                .into_iter()
                .map(|r| (r.state.reactor, r.state.emoji, r.state.reporter))
                .collect()
        }

        fn logged_reactions(&self) -> Vec<(String, ChangeKind)> {
            lock(&self.engine.store_handle())
                .changes_from(self.server, "Lobby", 0, 100, true)
                .expect("log")
                .0
                .into_iter()
                .filter(|c| matches!(c.kind, ChangeKind::React { .. }))
                .map(|c| (c.by_cert, c.kind))
                .collect()
        }
    }

    const REACTOR: &str = "c3c3";

    #[tokio::test]
    async fn a_reaction_from_the_reactors_own_client_is_first_hand_and_logged() {
        let f = fixture();
        let sent = now_millis() - HOUR;
        let (id, m) = f.hold(sent, "hello", None);
        let applied = f.apply(REACTOR, &react("👍", true, m, sent + 1000, REACTOR));
        assert_eq!(applied, Applied::Done);
        assert_eq!(
            f.reactions(id),
            [(format!("cert:{REACTOR}"), "👍".into(), None)]
        );
        assert_eq!(
            f.logged_reactions(),
            [(
                REACTOR.into(),
                ChangeKind::React {
                    emoji: "👍".into(),
                    added: true
                }
            )]
        );
        // Not one emoji of the list: refused, and nothing is normalised.
        let refused = f.apply(REACTOR, &react("👍👍", true, m, sent + 2000, REACTOR));
        assert_eq!(refused, Applied::Refused);
    }

    #[tokio::test]
    async fn a_passed_on_reaction_is_shown_with_the_holder_and_never_passed_on() {
        let f = fixture();
        let sent = now_millis() - HOUR;
        let (id, m) = f.hold(sent, "hello", None);
        let applied = f.apply(HOLDER, &react("👎", true, m, sent + 1000, REACTOR));
        assert_eq!(applied, Applied::Reported);
        assert_eq!(
            f.reactions(id),
            [(format!("cert:{REACTOR}"), "👎".into(), Some("Casey".into()))]
        );
        assert!(f.logged_reactions().is_empty());
        // The reactor's own client says otherwise: its state replaces the hearsay.
        let applied = f.apply(REACTOR, &react("👎", false, m, sent + 500, REACTOR));
        assert_eq!(applied, Applied::Done);
        assert!(f.reactions(id).is_empty());
        assert_eq!(f.logged_reactions().len(), 1);
        // Later hearsay cannot change what came first-hand.
        let applied = f.apply(HOLDER, &react("👎", true, m, sent + 9000, REACTOR));
        assert_eq!(applied, Applied::Refused);
        assert!(f.reactions(id).is_empty());
    }

    #[tokio::test]
    async fn hearsay_never_removes_a_reaction_seen_first_hand_and_first_hand_takes_over() {
        let f = fixture();
        let sent = now_millis() - HOUR;
        let (id, m) = f.hold(sent, "hello", None);
        f.apply(REACTOR, &react("👍", true, m, sent + 1000, REACTOR));
        let applied = f.apply(HOLDER, &react("👍", false, m, sent + 5000, REACTOR));
        assert_eq!(applied, Applied::Refused);
        assert_eq!(f.reactions(id).len(), 1);
        // A second-hand state becomes first-hand when the reactor's client confirms it.
        f.apply(HOLDER, &react("🎉", true, m, sent + 1000, REACTOR));
        assert_eq!(
            f.reactions(id)[1],
            (format!("cert:{REACTOR}"), "🎉".into(), Some("Casey".into()))
        );
        assert_eq!(
            f.apply(REACTOR, &react("🎉", true, m, sent + 1000, REACTOR)),
            Applied::Done
        );
        assert_eq!(
            f.reactions(id)[1],
            (format!("cert:{REACTOR}"), "🎉".into(), None)
        );
    }

    #[tokio::test]
    async fn a_passed_on_removal_keeps_an_older_passed_on_reaction_away() {
        let f = fixture();
        let sent = now_millis() - HOUR;
        let (id, m) = f.hold(sent, "hello", None);
        f.apply(HOLDER, &react("👍", false, m, sent + 5000, REACTOR));
        let applied = f.apply("d4d4", &react("👍", true, m, sent + 1000, REACTOR));
        assert_eq!(applied, Applied::Refused);
        assert!(f.reactions(id).is_empty());
        // A newer passed-on state replaces the older one.
        f.apply("d4d4", &react("👍", true, m, sent + 6000, REACTOR));
        assert_eq!(f.reactions(id).len(), 1);
    }

    #[tokio::test]
    async fn reactions_of_a_deleted_message_are_dropped_and_erased_from_the_log() {
        let f = fixture();
        let sent = now_millis() - HOUR;
        let (_, m) = f.hold(sent, "hello", None);
        f.apply(REACTOR, &react("👍", true, m, sent + 1000, REACTOR));
        assert_eq!(f.logged_reactions().len(), 1);
        let applied = f.apply(AUTHOR, &record(ChangeWhat::Delete, m, sent + 2000, 1));
        assert_eq!(applied, Applied::Done);
        assert!(f.logged_reactions().is_empty());
        let applied = f.apply(REACTOR, &react("🎉", true, m, sent + 3000, REACTOR));
        assert_eq!(applied, Applied::Refused);
        // Also for a message never held here: the author's deletion marker drops them.
        let gone = MessageRef {
            k: [9; 16],
            ts: sent,
        };
        f.apply(REACTOR, &react("👍", true, gone, sent + 1000, REACTOR));
        f.apply(AUTHOR, &record(ChangeWhat::Delete, gone, sent + 2000, 1));
        assert!(f.logged_reactions().is_empty());
        assert_eq!(
            f.apply(REACTOR, &react("👍", true, gone, sent + 3000, REACTOR)),
            Applied::Refused
        );
    }
}
