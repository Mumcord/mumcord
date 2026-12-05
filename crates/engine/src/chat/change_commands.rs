//! Editing and deleting own chat messages (spec 21, FR-21.1 … FR-21.10, FR-21.33 … FR-21.36):
//! the commands the UI calls. A change of a stored message is carried out in the local store,
//! so the commands work the same whether the server is connected or not (FR-21.4). While it
//! is connected the other Mumcord clients are told with a change notice (`crate::msgedit`);
//! otherwise the change waits as a pending change until the connection is back.

use mumcord_store::{
    Conversation, MAX_QUOTE_KEYS, PendingChange, PendingKind, ServerId, Store, StoredMessage,
    UnixMillis,
};

use super::changes::{self, Edit, MessageChange, QuoteRef, Refusal};
use super::{
    TRANSIENT_PREFIX, check_text_size, counts_as_unread, lower_unread, now_millis,
    sanitize_message_html, stored_conversation, unread_count,
};
use crate::history_sync::changes::Verified;
use crate::history_sync::v2::refkeys::store_ref_key;
use crate::msgedit::Outgoing;
use crate::session::{
    ConversationRef, Engine, EngineError, EngineEvent, EngineResult, ErrorKind, lock, store_error,
};

/// The store id of a message the UI names. Messages that were shown but not stored (`tmp-`
/// ids) have no row a change could be carried out on.
fn stored_id(message_id: &str) -> EngineResult<i64> {
    if message_id.starts_with(TRANSIENT_PREFIX) {
        return Err(EngineError::new(
            ErrorKind::NotFound,
            "this message is not stored",
        ));
    }
    message_id
        .parse()
        .map_err(|_| EngineError::invalid("unknown message id"))
}

fn refusal_error(refusal: Refusal) -> EngineError {
    match refusal {
        Refusal::Deleted => EngineError::invalid("the message is deleted"),
        Refusal::TooOld => EngineError::invalid("the message is too old to edit"),
        Refusal::StaleRevision => EngineError::invalid("the message was changed meanwhile"),
        Refusal::Empty => EngineError::invalid("empty message"),
        Refusal::TooLarge => EngineError::new(
            ErrorKind::MessageTooLarge,
            "the message is larger than a stored message may be",
        ),
        Refusal::Failed => EngineError::internal("the change could not be saved"),
    }
}

/// The stored message `id` if the user wrote it: with the certificate `own_cert_hash`
/// (FR-21.1), or for a message written without a certificate when `sent_here` says that the
/// user's own session sent it on the current connection. A name proves nothing (FR-21.22).
fn own_stored(
    store: &Store,
    server_id: ServerId,
    id: i64,
    own_cert_hash: Option<&str>,
    sent_here: bool,
) -> EngineResult<StoredMessage> {
    let stored = store
        .message_for_change(server_id, id)
        .map_err(store_error)?
        .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown message"))?;
    let author = &stored.message.sender_cert_hash;
    let own = match author {
        Some(_) => changes::is_author(author.as_deref(), own_cert_hash),
        None => sent_here,
    };
    if !own {
        return Err(EngineError::new(
            ErrorKind::PermissionDenied,
            "only own messages can be changed",
        ));
    }
    Ok(stored)
}

fn reloaded(store: &Store, stored: &StoredMessage, now: UnixMillis) -> EngineResult<MessageChange> {
    store
        .message_for_change(stored.server_id, stored.message.id)
        .map_err(store_error)?
        .map(|after| changes::message_change(&after, now))
        .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown message"))
}

/// The quote key of the version a change replaces or removes, from the snippet the UI built.
fn snippet_key(stored: &StoredMessage, quote_snippet: Option<&str>) -> Option<[u8; 16]> {
    quote_snippet.map(|snippet| {
        changes::quote_key(
            changes::conversation_part(&stored.message.conversation),
            &stored.message.sender_name,
            snippet,
        )
    })
}

/// What an own edit comes to.
enum OwnEdit {
    /// The text is what the message already shows (FR-21.8): nothing happens.
    Unchanged(MessageChange),
    /// A pending edit took the new text, or was dropped because the text is the original
    /// again (FR-21.36).
    Pending(MessageChange),
    /// The edit is to be carried out with these quote keys.
    Apply(Vec<[u8; 16]>),
}

/// Decides what an own edit of `stored` to the sanitized `body` does at `now`.
fn own_edit(
    store: &Store,
    stored: &StoredMessage,
    body: &str,
    quote_snippet: Option<&str>,
    now: UnixMillis,
) -> EngineResult<OwnEdit> {
    changes::check_body(body).map_err(refusal_error)?;
    changes::check_deletion(stored).map_err(refusal_error)?;
    if changes::edit_limit_passed(stored.message.sent_at, now, 0) {
        return Err(refusal_error(Refusal::TooOld));
    }
    let pending = stored
        .change
        .pending
        .as_ref()
        .filter(|p| p.kind == PendingKind::Edit);
    let shown = pending
        .and_then(|p| p.new_body.as_deref())
        .unwrap_or(&stored.message.body);
    if changes::same_text(shown, body) {
        return Ok(OwnEdit::Unchanged(changes::message_change(stored, now)));
    }
    let Some(pending) = pending else {
        return Ok(OwnEdit::Apply(
            snippet_key(stored, quote_snippet).into_iter().collect(),
        ));
    };
    if changes::same_text(&stored.message.body, body) {
        // Back to the text other people still see: nothing is left to send.
        store
            .remove_pending_change(stored.message.id)
            .map_err(store_error)?;
    } else {
        // The pending edit keeps its revision and its quote key: both belong to the text other
        // people still see, not to the pending one nobody received.
        store
            .set_pending_change(&PendingChange {
                new_body: Some(body.to_owned()),
                created_at: now,
                last_error: None,
                ..pending.clone()
            })
            .map_err(store_error)?;
    }
    reloaded(store, stored, now).map(OwnEdit::Pending)
}

/// The quote keys an own deletion of `stored` leaves: of the version shown now, and of the
/// text other people still see when an edit was pending (FR-21.36).
fn deletion_keys(stored: &StoredMessage, quote_snippet: Option<&str>) -> Vec<[u8; 16]> {
    let pending = stored.change.pending.as_ref().and_then(|p| p.quote_key);
    pending
        .into_iter()
        .chain(snippet_key(stored, quote_snippet))
        .collect()
}

/// The quote keys a change leaves on `stored`: those it has, then `added`, the newest
/// [`MAX_QUOTE_KEYS`] of them (FR-21.40).
fn merged_keys(stored: &StoredMessage, added: &[[u8; 16]]) -> Vec<[u8; 16]> {
    let mut keys = stored.change.quote_keys.clone();
    for key in added {
        if !keys.contains(key) {
            keys.push(*key);
        }
    }
    let skip = keys.len().saturating_sub(MAX_QUOTE_KEYS);
    keys.split_off(skip)
}

impl Engine {
    /// Logs a change of the channel message `stored` that its author made, for history sync
    /// (FR-21.27). Changes of private messages and of messages without a certificate stay out
    /// of the log (FR-21.22).
    fn log_stored_change(
        &self,
        server_id: ServerId,
        stored: &StoredMessage,
        body: Option<&str>,
        at: UnixMillis,
        rev: u32,
        quote_keys: &[[u8; 16]],
    ) {
        let (Conversation::Channel(key), Some(cert), Some(original)) = (
            &stored.message.conversation,
            stored.message.sender_cert_hash.as_deref(),
            stored.original_ref_key(),
        ) else {
            return;
        };
        self.log_verified_change(
            server_id,
            &Verified {
                channel_key: key,
                author_cert: cert,
                original,
                sent_at: stored.message.sent_at,
                at,
                rev,
                quote_keys: &merged_keys(stored, quote_keys),
                body,
            },
        );
    }

    /// The certificate hash the user writes with on `server_id`: of the connected session, or
    /// of the identity saved for the server while it is not connected.
    fn own_cert_hash_on(&self, server_id: ServerId) -> Option<String> {
        match self.session_ctx_for(server_id) {
            Ok(ctx) => ctx
                .handle
                .with_state(|s| s.own_user().and_then(|u| u.cert_hash.clone())),
            Err(_) => self.server_identity_hash(server_id).ok(),
        }
    }

    pub(crate) fn emit_message_change(&self, server_id: ServerId, change: &MessageChange) {
        self.events()
            .for_server(server_id)
            .emit(EngineEvent::MessageChanged {
                server_id,
                change: change.clone(),
            });
    }

    /// Carries out an edit of a stored message and tells the UI: the one place both an own
    /// edit and a verified edit of its author go through, which therefore enters the change
    /// log (FR-21.27). `tolerance` is 0 for an own edit and [`changes::EDIT_TOLERANCE_MS`] for
    /// a received one. An edit never touches unread counts and never notifies (FR-21.41). An
    /// edit of a hidden message shows it again: its author did not delete it.
    pub(crate) fn edit_stored(
        &self,
        server_id: ServerId,
        stored: &StoredMessage,
        edit: &Edit<'_>,
        now: UnixMillis,
        tolerance: UnixMillis,
    ) -> Result<MessageChange, Refusal> {
        let change = {
            let handle = self.store_handle();
            let store = lock(&handle);
            changes::apply_edit(&store, stored, edit, store_ref_key, now, tolerance)?
        };
        if stored.change.is_hidden() {
            self.forget_report_marker(server_id, stored);
        }
        self.log_stored_change(
            server_id,
            stored,
            Some(edit.body),
            edit.at,
            edit.rev,
            edit.quote_keys,
        );
        self.emit_message_change(server_id, &change);
        Ok(change)
    }

    /// Drops the deletion marker a second-hand report left on `stored`, which turned out not
    /// to be deleted.
    pub(crate) fn forget_report_marker(&self, server_id: ServerId, stored: &StoredMessage) {
        let (Conversation::Channel(key), Some(original)) =
            (&stored.message.conversation, stored.original_ref_key())
        else {
            return;
        };
        let removed = lock(&self.store_handle()).remove_unverified_tombstone(
            server_id,
            key,
            &original,
            stored.message.sent_at,
        );
        if let Err(e) = removed {
            tracing::warn!(error = %e, "forgetting a deletion marker failed");
        }
    }

    /// Carries out the deletion of a stored message with everything that follows from it
    /// locally (FR-21.38, FR-21.41), and tells the UI: the one place both an own deletion and
    /// a verified deletion by its author go through, which therefore enters the change log and
    /// leaves an author-verified deletion marker (FR-21.27, FR-21.30). An own file offer in
    /// the message is withdrawn, and the unread count drops if the message still counted.
    pub(crate) fn delete_stored(
        &self,
        server_id: ServerId,
        stored: &StoredMessage,
        quote_keys: &[[u8; 16]],
        now: UnixMillis,
    ) -> Result<MessageChange, Refusal> {
        self.delete_stored_and(server_id, stored, quote_keys, now, false, true)
    }

    /// Erases a copy from someone's history on a deletion another holder passed on
    /// (FR-21.19): like [`Self::delete_stored`], but nothing enters the change log. Returns
    /// whether the copy was erased.
    pub(crate) fn delete_unlogged(
        &self,
        server_id: ServerId,
        stored: &StoredMessage,
        quote_keys: &[[u8; 16]],
        now: UnixMillis,
    ) -> bool {
        self.delete_stored_and(server_id, stored, quote_keys, now, false, false)
            .is_ok()
    }

    /// [`Self::delete_stored`]; with `later` the deletion is also kept as a pending change,
    /// because the server is not connected and the others are told once it is (FR-21.34).
    /// `log` is false for a deletion its author did not make.
    fn delete_stored_and(
        &self,
        server_id: ServerId,
        stored: &StoredMessage,
        quote_keys: &[[u8; 16]],
        now: UnixMillis,
        later: bool,
        log: bool,
    ) -> Result<MessageChange, Refusal> {
        let own_cert_hash = self.own_cert_hash_on(server_id);
        let message = &stored.message;
        let own = changes::is_author(
            message.sender_cert_hash.as_deref(),
            own_cert_hash.as_deref(),
        );
        let offer = own
            .then(|| {
                crate::files::offer::parse_offer_html(
                    &message.body,
                    (message.sent_at / 1000).unsigned_abs(),
                )
            })
            .flatten();
        // Read before the store is locked: the unread lock is never taken inside the store's.
        let unread = unread_count(stored.server_id, &message.conversation);
        let (change, was_unread) = {
            let handle = self.store_handle();
            let store = lock(&handle);
            let was_unread = counts_as_unread(&store, stored, own_cert_hash.as_deref(), unread);
            let mut change = changes::apply_deletion(&store, stored, now, quote_keys, now)?;
            if later {
                let pending = PendingChange {
                    message_id: message.id,
                    kind: PendingKind::Delete,
                    new_body: None,
                    rev: changes::next_rev(stored),
                    created_at: now,
                    quote_key: None,
                    last_error: None,
                };
                change = store
                    .set_pending_change(&pending)
                    .and_then(|_| store.message_for_change(server_id, message.id))
                    .ok()
                    .flatten()
                    .map(|after| changes::message_change(&after, now))
                    .ok_or(Refusal::Failed)?;
            }
            (change, was_unread)
        };
        if let Some(offer) = offer {
            // Recipients that wait or download get the existing `gone` answer (FR-21.38).
            self.files_stop(&offer.id);
        }
        if was_unread {
            lower_unread(self, stored.server_id, &message.conversation);
        }
        if log {
            let rev = stored.change.edit_rev.saturating_add(1);
            self.log_stored_change(server_id, stored, None, now, rev, quote_keys);
        }
        self.emit_message_change(server_id, &change);
        Ok(change)
    }

    /// Replaces the text of an own message with `html`, the complete new body as the UI built
    /// it: the kept quote and pictures plus the newly typed text (FR-21.5, FR-21.7). Possible
    /// for 24 hours after sending (FR-21.3) and within the size limits of a new message
    /// (FR-21.9); text that says the same as before changes nothing (FR-21.8). `quote_snippet`
    /// is the quote a reply to the replaced version carries, so such replies still find the
    /// message (FR-21.40). Works on stored messages, also while the server is not connected.
    pub fn edit_message(
        &self,
        server_id: ServerId,
        message_id: &str,
        html: &str,
        quote_snippet: Option<&str>,
    ) -> EngineResult<MessageChange> {
        let connected = match self.session_ctx_for(server_id) {
            Ok(ctx) => {
                check_text_size(&ctx, html)?;
                true
            }
            Err(_) => false,
        };
        let body = sanitize_message_html(html);
        if message_id.starts_with(TRANSIENT_PREFIX) {
            changes::check_body(&body).map_err(refusal_error)?;
            return self.change_unstored(server_id, message_id, Some(&body), quote_snippet);
        }
        let id = stored_id(message_id)?;
        let own_cert_hash = self.own_cert_hash_on(server_id);
        let sent_here = self.sent_in_this_connection(server_id, message_id);
        let now = now_millis();
        let (stored, outcome) = {
            let handle = self.store_handle();
            let store = lock(&handle);
            let stored = own_stored(&store, server_id, id, own_cert_hash.as_deref(), sent_here)?;
            let outcome = own_edit(&store, &stored, &body, quote_snippet, now)?;
            (stored, outcome)
        };
        let ready = connected && self.message_changes().is_ready(server_id);
        match outcome {
            OwnEdit::Unchanged(change) => Ok(change),
            // A change that waits is sent with the others once the connection is ready; from
            // then on there is nothing to wait for.
            OwnEdit::Pending(change) if ready && change.pending.is_some() => {
                self.send_pending_change(server_id, id)
            }
            OwnEdit::Pending(change) => {
                self.emit_message_change(server_id, &change);
                Ok(change)
            }
            OwnEdit::Apply(quote_keys) => {
                let rev = changes::next_rev(&stored);
                if rev > crate::msgedit::wire::MAX_REVISION {
                    // Receivers take no more revisions of one message (FR-21.26).
                    return Err(EngineError::invalid("the message was edited too often"));
                }
                if !connected {
                    return self.edit_later(server_id, &stored, &body, rev, &quote_keys, now);
                }
                let edit = Edit {
                    body: &body,
                    rev,
                    at: now,
                    quote_keys: &quote_keys,
                };
                let change = self
                    .edit_stored(server_id, &stored, &edit, now, 0)
                    .map_err(refusal_error)?;
                self.enqueue_change(server_id, Outgoing::Stored(id));
                Ok(change)
            }
        }
    }

    /// Keeps an edit made while the server is not connected as a pending change (FR-21.33):
    /// the message shows the new text at once, the stored text stays what other people still
    /// see until the edit was sent.
    fn edit_later(
        &self,
        server_id: ServerId,
        stored: &StoredMessage,
        body: &str,
        rev: u32,
        quote_keys: &[[u8; 16]],
        now: UnixMillis,
    ) -> EngineResult<MessageChange> {
        let change = {
            let handle = self.store_handle();
            let store = lock(&handle);
            store
                .set_pending_change(&PendingChange {
                    message_id: stored.message.id,
                    kind: PendingKind::Edit,
                    new_body: Some(body.to_owned()),
                    rev,
                    created_at: now,
                    quote_key: quote_keys.first().copied(),
                    last_error: None,
                })
                .map_err(store_error)?;
            reloaded(&store, stored, now)?
        };
        self.emit_message_change(server_id, &change);
        Ok(change)
    }

    /// Deletes an own message, at any time (FR-21.3): the text and everything that depends on
    /// it is erased from the local store at once and the placeholder stays (FR-21.37,
    /// FR-21.38). A pending edit of the message is dropped with it (FR-21.36).
    /// `quote_snippet` is the quote a reply to the removed version carries (FR-21.40). Works
    /// on stored messages, also while the server is not connected.
    pub fn delete_message(
        &self,
        server_id: ServerId,
        message_id: &str,
        quote_snippet: Option<&str>,
    ) -> EngineResult<MessageChange> {
        if message_id.starts_with(TRANSIENT_PREFIX) {
            return self.change_unstored(server_id, message_id, None, quote_snippet);
        }
        let id = stored_id(message_id)?;
        let connected = self.session_ctx_for(server_id).is_ok();
        let own_cert_hash = self.own_cert_hash_on(server_id);
        let stored = own_stored(
            &lock(&self.store_handle()),
            server_id,
            id,
            own_cert_hash.as_deref(),
            self.sent_in_this_connection(server_id, message_id),
        )?;
        let quote_keys = deletion_keys(&stored, quote_snippet);
        // The text is erased at once either way (FR-21.34); without a connection telling the
        // others waits for it.
        let change = self
            .delete_stored_and(
                server_id,
                &stored,
                &quote_keys,
                now_millis(),
                !connected,
                true,
            )
            .map_err(refusal_error)?;
        if connected {
            self.enqueue_change(server_id, Outgoing::Stored(id));
        }
        Ok(change)
    }

    /// Sends a pending change again by hand (FR-21.34). A change can only be sent while the
    /// server is connected; until then it keeps waiting and this fails with `NotConnected`.
    /// An edit past the 24-hour limit can no longer be sent (FR-21.35).
    pub fn message_change_retry(
        &self,
        server_id: ServerId,
        message_id: &str,
    ) -> EngineResult<MessageChange> {
        let id = stored_id(message_id)?;
        let own_cert_hash = self.own_cert_hash_on(server_id);
        let stored = own_stored(
            &lock(&self.store_handle()),
            server_id,
            id,
            own_cert_hash.as_deref(),
            false,
        )?;
        let pending = stored
            .change
            .pending
            .as_ref()
            .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "no pending change"))?;
        if pending.kind == PendingKind::Edit
            && changes::edit_limit_passed(stored.message.sent_at, now_millis(), 0)
        {
            return Err(refusal_error(Refusal::TooOld));
        }
        self.session_ctx_for(server_id)?;
        self.send_pending_change(server_id, id)
    }

    /// "Discard edit" (FR-21.34): drops a pending edit, so the message shows the text other
    /// people still see; also dismisses an edit that was not sent in time (FR-21.35). A
    /// pending deletion has erased the text already and cannot be discarded.
    pub fn message_change_discard(
        &self,
        server_id: ServerId,
        message_id: &str,
    ) -> EngineResult<MessageChange> {
        let id = stored_id(message_id)?;
        let own_cert_hash = self.own_cert_hash_on(server_id);
        let change = {
            let handle = self.store_handle();
            let store = lock(&handle);
            let stored = own_stored(&store, server_id, id, own_cert_hash.as_deref(), false)?;
            match stored.change.pending.as_ref().map(|p| p.kind) {
                None => return Err(EngineError::new(ErrorKind::NotFound, "no pending change")),
                Some(PendingKind::Delete) => {
                    return Err(EngineError::invalid(
                        "a pending deletion cannot be discarded",
                    ));
                }
                Some(PendingKind::Edit) => {}
            }
            store.remove_pending_change(id).map_err(store_error)?;
            reloaded(&store, &stored, now_millis())?
        };
        self.emit_message_change(server_id, &change);
        Ok(change)
    }

    /// "Show message" (FR-21.20): brings back a message that was hidden because a holder
    /// other than its author reported it deleted. The viewer received it first-hand, so
    /// nothing new is disclosed; it is shown, searched and shared again like before. Fails
    /// with `invalidInput` for a message that is not hidden.
    pub fn message_show_reported(
        &self,
        server_id: ServerId,
        message_id: &str,
    ) -> EngineResult<MessageChange> {
        let id = stored_id(message_id)?;
        let stored = {
            let handle = self.store_handle();
            let store = lock(&handle);
            let stored = store
                .message_for_change(server_id, id)
                .map_err(store_error)?
                .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown message"))?;
            if !stored.change.is_hidden() || !store.show_hidden_message(id).map_err(store_error)? {
                return Err(EngineError::invalid("the message is not hidden"));
            }
            stored
        };
        self.forget_report_marker(server_id, &stored);
        let change = reloaded(&lock(&self.store_handle()), &stored, now_millis())?;
        self.emit_message_change(server_id, &change);
        Ok(change)
    }

    /// The quote key (FR-21.40) of each quote in `conversation` as lower-case hex, in the
    /// order given. The UI compares them with the `quote_keys` of messages to find the message
    /// a reply quotes once the quoted words are edited or gone. The snippet is built only in
    /// the UI and the key only here, so both sides of a comparison come from the same code.
    pub fn quote_keys(
        &self,
        server_id: ServerId,
        conversation: &ConversationRef,
        quotes: &[QuoteRef],
    ) -> EngineResult<Vec<String>> {
        let stored = match conversation {
            ConversationRef::Channel { .. } => {
                stored_conversation(&self.session_ctx_for(server_id)?, conversation)?
            }
            ConversationRef::Private { .. } | ConversationRef::PrivateSession { .. } => None,
        };
        let part = stored
            .as_ref()
            .map_or(mumcord_store::PRIVATE_REF_PART, changes::conversation_part);
        Ok(quotes
            .iter()
            .map(|quote| changes::key_hex(&changes::quote_key(part, &quote.name, &quote.snippet)))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use mumcord_store::{Conversation, NewChatMessage, NewIdentity, NewServer};

    use super::*;
    use crate::chat::changes::{PendingChangeKind, PendingChangeState};
    use crate::chat::{UNREAD, UnreadKey};
    use crate::session::EventReceiver;

    const OWN: &str = "aa11";
    const HOUR: UnixMillis = 60 * 60 * 1000;

    struct Fixture {
        _dir: tempfile::TempDir,
        engine: Engine,
        events: EventReceiver,
        server: ServerId,
    }

    /// An engine with one saved server that is not connected, and the identity `OWN`.
    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().expect("tempdir");
        let (engine, events) = Engine::new(
            dir.path(),
            crate::SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine");
        let server = {
            let handle = engine.store_handle();
            let store = lock(&handle);
            store
                .add_identity(&NewIdentity {
                    label: "Me".into(),
                    cert_name: "Me".into(),
                    cert_hash: OWN.into(),
                    added_at: 0,
                })
                .expect("identity");
            store
                .add_server(&NewServer {
                    label: "Test".into(),
                    address: "localhost".into(),
                    port: 64738,
                    username: "Me".into(),
                    save_history: true,
                    identity_id: None,
                })
                .expect("server")
                .id
        };
        Fixture {
            _dir: dir,
            engine,
            events,
            server,
        }
    }

    impl Fixture {
        fn insert(
            &self,
            conversation: Conversation,
            cert: Option<&str>,
            sent_at: UnixMillis,
            body: &str,
        ) -> String {
            lock(&self.engine.store_handle())
                .insert_message(
                    self.server,
                    &NewChatMessage {
                        conversation,
                        sender_name: "Me".into(),
                        sender_cert_hash: cert.map(Into::into),
                        sent_at,
                        body: body.into(),
                    },
                )
                .expect("insert")
                .expect("id")
                .to_string()
        }

        fn own(&self, body: &str) -> String {
            self.insert(lobby(), Some(OWN), now_millis() - 1000, body)
        }

        fn stored(&self, id: &str) -> StoredMessage {
            lock(&self.engine.store_handle())
                .message_for_change(self.server, id.parse().expect("id"))
                .expect("read")
                .expect("row")
        }

        fn set_pending(&self, id: &str, kind: PendingKind, new_body: Option<&str>) {
            let stored = lock(&self.engine.store_handle())
                .set_pending_change(&PendingChange {
                    message_id: id.parse().expect("id"),
                    kind,
                    new_body: new_body.map(Into::into),
                    rev: 1,
                    created_at: 5,
                    quote_key: Some([7; 16]),
                    last_error: None,
                })
                .expect("pending");
            assert!(stored);
        }

        /// The changes announced since the last call.
        fn changed(&mut self) -> Vec<MessageChange> {
            let mut changes = Vec::new();
            while let Ok(event) = self.events.try_recv() {
                if let EngineEvent::MessageChanged { server_id, change } = event {
                    assert_eq!(server_id, self.server);
                    changes.push(change);
                }
            }
            changes
        }
    }

    fn lobby() -> Conversation {
        Conversation::Channel("Lobby".into())
    }

    fn kind(result: EngineResult<MessageChange>) -> ErrorKind {
        result.expect_err("refused").kind
    }

    #[tokio::test]
    async fn an_edit_made_while_not_connected_waits_as_a_pending_change() {
        let mut f = fixture();
        let id = f.own("helo world");
        let change = f
            .engine
            .edit_message(f.server, &id, "hello <b>world</b>", Some("helo world"))
            .expect("edit");
        assert_eq!(change.message_id, id);
        // The new text shows at once; nothing was sent, so there is no marker yet (FR-21.33).
        assert_eq!(change.body, "hello <b>world</b>");
        assert_eq!((change.edited_at, change.deleted_at), (None, None));
        assert!(change.quote_keys.is_empty());
        let pending = change.pending.clone().expect("pending");
        assert_eq!(pending.kind, PendingChangeKind::Edit);
        assert_eq!(pending.state, PendingChangeState::Waiting);
        assert_eq!(f.changed(), [change]);
        // The stored text stays what other people still see.
        let stored = f.stored(&id);
        assert_eq!(stored.message.body, "helo world");
        assert_eq!(stored.change.edit_rev, 0);
        let kept = stored.change.pending.expect("row");
        assert_eq!(kept.new_body.as_deref(), Some("hello <b>world</b>"));
        assert_eq!(kept.rev, 1);
        assert_eq!(
            kept.quote_key,
            Some(changes::quote_key("Lobby", "Me", "helo world"))
        );
        // A second edit replaces the one that waits (FR-21.36).
        f.engine
            .edit_message(f.server, &id, "hello world!", None)
            .expect("second");
        let kept = f.stored(&id).change.pending.expect("row");
        assert_eq!(kept.new_body.as_deref(), Some("hello world!"));
        assert_eq!(kept.rev, 1);
    }

    #[tokio::test]
    async fn an_applied_edit_keeps_the_key_of_the_original_and_raises_the_revision() {
        let mut f = fixture();
        let id = f.own("helo world");
        let quote = [changes::quote_key("Lobby", "Me", "helo world")];
        let edit = Edit {
            body: "hello",
            rev: 1,
            at: now_millis(),
            quote_keys: &quote,
        };
        let change = f
            .engine
            .edit_stored(f.server, &f.stored(&id), &edit, now_millis(), 0)
            .expect("edit");
        assert_eq!(change.body, "hello");
        assert!(change.edited_at.is_some());
        assert_eq!(change.pending, None);
        assert_eq!(change.quote_keys, [changes::key_hex(&quote[0])]);
        assert_eq!(f.changed(), [change]);
        let stored = f.stored(&id);
        assert_eq!(stored.change.edit_rev, 1);
        assert_eq!(
            stored.orig_ref_key,
            Some(store_ref_key("Lobby", "Me", Some(OWN), "helo world"))
        );
        assert_eq!(changes::next_rev(&stored), 2);
    }

    #[tokio::test]
    async fn a_message_takes_at_most_a_hundred_revisions() {
        let f = fixture();
        let id = f.own("first");
        let edit = Edit {
            body: "the hundredth",
            rev: crate::msgedit::wire::MAX_REVISION,
            at: now_millis(),
            quote_keys: &[],
        };
        f.engine
            .edit_stored(f.server, &f.stored(&id), &edit, now_millis(), 0)
            .expect("edit");
        let refused = f.engine.edit_message(f.server, &id, "one more", None);
        assert_eq!(kind(refused), ErrorKind::InvalidInput);
        assert_eq!(f.stored(&id).change.pending, None);
        // Taking it back stays possible.
        f.engine
            .delete_message(f.server, &id, None)
            .expect("delete");
    }

    #[tokio::test]
    async fn the_new_text_is_sanitized_like_any_message() {
        let f = fixture();
        let id = f.own("hi");
        let change = f
            .engine
            .edit_message(f.server, &id, "ho<script>alert(1)</script>", None)
            .expect("edit");
        assert!(!change.body.contains("script"));
    }

    #[tokio::test]
    async fn unchanged_text_changes_nothing() {
        let mut f = fixture();
        let id = f.own("hello world");
        let change = f
            .engine
            .edit_message(f.server, &id, "<p>hello  world</p>", Some("hello world"))
            .expect("unchanged");
        assert_eq!(change.body, "hello world");
        assert_eq!(change.edited_at, None);
        assert!(change.quote_keys.is_empty());
        assert!(f.changed().is_empty(), "no marker, no notice");
        assert_eq!(f.stored(&id).change.edit_rev, 0);
    }

    #[tokio::test]
    async fn edits_are_refused_where_the_rules_say_so() {
        let f = fixture();
        let edit = |id: &str, html: &str| f.engine.edit_message(f.server, id, html, None);
        let id = f.own("mine");
        assert_eq!(kind(edit(&id, "  ")), ErrorKind::InvalidInput);
        // A message that was not stored can only be changed while its connection lasts.
        assert_eq!(kind(edit("tmp-3", "x")), ErrorKind::NotConnected);
        assert_eq!(kind(edit("999", "x")), ErrorKind::NotFound);
        assert_eq!(kind(edit("nonsense", "x")), ErrorKind::InvalidInput);
        let large = "x".repeat(crate::history_sync::MAX_BODY + 1);
        assert_eq!(kind(edit(&id, &large)), ErrorKind::MessageTooLarge);
        // Other people's messages, and messages written without a certificate.
        let theirs = f.insert(lobby(), Some("bb22"), now_millis(), "theirs");
        assert_eq!(kind(edit(&theirs, "x")), ErrorKind::PermissionDenied);
        let guest = f.insert(lobby(), None, now_millis(), "as a guest");
        assert_eq!(kind(edit(&guest, "x")), ErrorKind::PermissionDenied);
        // Older than 24 hours: no edit, but still a deletion.
        let old = f.insert(lobby(), Some(OWN), now_millis() - 24 * HOUR - 1000, "old");
        assert_eq!(kind(edit(&old, "new")), ErrorKind::InvalidInput);
        assert_eq!(f.stored(&old).message.body, "old");
        f.engine
            .delete_message(f.server, &old, None)
            .expect("delete");
        assert_eq!(kind(edit(&old, "back")), ErrorKind::InvalidInput);
        assert_eq!(
            kind(f.engine.delete_message(f.server, &old, None)),
            ErrorKind::InvalidInput
        );
        assert_eq!(
            kind(f.engine.delete_message(f.server, &theirs, None)),
            ErrorKind::PermissionDenied
        );
        assert_eq!(f.stored(&theirs).message.body, "theirs");
    }

    #[tokio::test]
    async fn a_deletion_leaves_the_placeholder_and_no_text() {
        let mut f = fixture();
        let id = f.own("my password is hunter2");
        lock(&f.engine.store_handle())
            .dismiss_preview(id.parse().expect("id"), "https://a.example/")
            .expect("dismissal");
        let change = f
            .engine
            .delete_message(f.server, &id, Some("my password is hunter2"))
            .expect("delete");
        assert_eq!(change.body, "");
        assert!(change.deleted_at.is_some());
        assert_eq!(change.edited_at, None);
        assert_eq!(
            change.quote_keys,
            [changes::key_hex(&changes::quote_key(
                "Lobby",
                "Me",
                "my password is hunter2"
            ))]
        );
        // Not connected: the others are told later (FR-21.34).
        let pending = change.pending.clone().expect("pending");
        assert_eq!(pending.kind, PendingChangeKind::Delete);
        assert_eq!(pending.state, PendingChangeState::Waiting);
        assert_eq!(f.changed(), [change]);
        let handle = f.engine.store_handle();
        let store = lock(&handle);
        let rows = store.messages(f.server, &lobby(), 10).expect("rows");
        assert_eq!(rows.len(), 1, "the row stays as the placeholder");
        assert_eq!(rows[0].body, "");
        assert_eq!(rows[0].sender_name, "Me");
        assert!(
            store
                .dismissed_previews(&[rows[0].id])
                .expect("dismissals")
                .is_empty()
        );
    }

    #[tokio::test]
    async fn own_changes_of_channel_messages_are_logged_for_history_sync() {
        let f = fixture();
        let id = f.own("take this back");
        let original = f.stored(&id).original_ref_key().expect("key");
        let private = f.insert(
            Conversation::Private("bb22".into()),
            Some(OWN),
            now_millis() - 1000,
            "private words",
        );
        f.engine
            .delete_message(f.server, &id, None)
            .expect("delete");
        f.engine
            .delete_message(f.server, &private, None)
            .expect("delete private");
        let handle = f.engine.store_handle();
        let store = lock(&handle);
        let (logged, _) = store
            .changes_from(f.server, "Lobby", 0, 10, false)
            .expect("log");
        assert_eq!(logged.len(), 1, "private chats are never logged");
        assert_eq!(logged[0].kind, mumcord_store::ChangeKind::Delete);
        assert_eq!(logged[0].by_cert, OWN);
        assert_eq!(logged[0].ref_key, original);
        assert!(
            store
                .is_tombstoned(f.server, "Lobby", &original, logged[0].sent_at)
                .expect("marker")
        );
    }

    #[tokio::test]
    async fn a_new_edit_replaces_a_pending_edit() {
        let mut f = fixture();
        let id = f.own("original");
        f.set_pending(&id, PendingKind::Edit, Some("first try"));
        let change = f
            .engine
            .edit_message(f.server, &id, "second try", Some("first try"))
            .expect("edit");
        assert_eq!(change.body, "second try");
        assert_eq!(change.edited_at, None, "nothing was sent yet");
        let pending = change.pending.clone().expect("pending");
        assert_eq!(pending.kind, PendingChangeKind::Edit);
        assert_eq!(pending.state, PendingChangeState::Waiting);
        assert_eq!(f.changed(), [change]);
        let stored = f.stored(&id);
        assert_eq!(
            stored.message.body, "original",
            "kept until the edit was sent"
        );
        let kept = stored.change.pending.expect("row");
        assert_eq!(kept.new_body.as_deref(), Some("second try"));
        assert_eq!((kept.rev, kept.quote_key), (1, Some([7; 16])));
        // The pending text again: nothing happens.
        f.engine
            .edit_message(f.server, &id, "second try", None)
            .expect("same");
        assert!(f.changed().is_empty());
        // Back to the original: nothing is left to send.
        let change = f
            .engine
            .edit_message(f.server, &id, "original", None)
            .expect("back");
        assert_eq!((change.body.as_str(), &change.pending), ("original", &None));
        assert_eq!(f.stored(&id).change.pending, None);
    }

    #[tokio::test]
    async fn a_deletion_replaces_a_pending_edit() {
        let f = fixture();
        let id = f.own("original");
        f.set_pending(&id, PendingKind::Edit, Some("never sent"));
        let change = f
            .engine
            .delete_message(f.server, &id, Some("never sent"))
            .expect("delete");
        assert_eq!(
            change.pending.map(|p| p.kind),
            Some(PendingChangeKind::Delete)
        );
        assert_eq!(
            change.quote_keys,
            [
                changes::key_hex(&[7; 16]),
                changes::key_hex(&changes::quote_key("Lobby", "Me", "never sent")),
            ],
            "the key of the text other people still see comes first"
        );
        let stored = f.stored(&id);
        assert_eq!(stored.message.body, "");
        let kept = stored.change.pending.expect("the deletion waits");
        assert_eq!((kept.kind, kept.new_body), (PendingKind::Delete, None));
    }

    #[tokio::test]
    async fn discarding_a_pending_edit_brings_the_original_back() {
        let mut f = fixture();
        let id = f.own("original");
        f.set_pending(&id, PendingKind::Edit, Some("changed"));
        let change = f
            .engine
            .message_change_discard(f.server, &id)
            .expect("discard");
        assert_eq!(change.body, "original");
        assert_eq!(change.pending, None);
        assert_eq!(change.edited_at, None);
        assert_eq!(f.changed(), [change]);
        assert_eq!(
            kind(f.engine.message_change_discard(f.server, &id)),
            ErrorKind::NotFound
        );
    }

    #[tokio::test]
    async fn an_edit_that_was_not_sent_in_time_expires_and_is_dismissed() {
        let f = fixture();
        let id = f.insert(lobby(), Some(OWN), now_millis() - 25 * HOUR, "original");
        f.set_pending(&id, PendingKind::Edit, Some("too late"));
        let shown = changes::message_change(&f.stored(&id), now_millis());
        assert_eq!(shown.body, "original");
        assert_eq!(
            shown.pending.map(|p| p.state),
            Some(PendingChangeState::Expired)
        );
        assert_eq!(
            kind(f.engine.message_change_retry(f.server, &id)),
            ErrorKind::InvalidInput
        );
        let change = f
            .engine
            .message_change_discard(f.server, &id)
            .expect("dismiss");
        assert_eq!((change.body.as_str(), change.pending), ("original", None));
    }

    #[tokio::test]
    async fn a_pending_deletion_cannot_be_discarded_and_retry_needs_the_connection() {
        let f = fixture();
        let id = f.own("original");
        assert_eq!(
            kind(f.engine.message_change_retry(f.server, &id)),
            ErrorKind::NotFound
        );
        f.set_pending(&id, PendingKind::Delete, None);
        assert_eq!(
            kind(f.engine.message_change_discard(f.server, &id)),
            ErrorKind::InvalidInput
        );
        assert_eq!(
            kind(f.engine.message_change_retry(f.server, &id)),
            ErrorKind::NotConnected
        );
        assert!(f.stored(&id).change.pending.is_some(), "it keeps waiting");
    }

    #[tokio::test]
    async fn deleting_an_unread_message_lowers_the_unread_count() {
        let f = fixture();
        // The unread counts are shared by all tests of this binary: a channel of its own.
        let channel = Conversation::Channel("unread after a deletion".into());
        let key = (f.server, UnreadKey::Stored(channel.clone()));
        let now = now_millis();
        let read = f.insert(channel.clone(), Some("bb22"), now - 4000, "read");
        let unread = f.insert(channel.clone(), Some("bb22"), now - 3000, "unread");
        f.insert(channel.clone(), Some(OWN), now - 2000, "own");
        f.insert(channel.clone(), Some("bb22"), now - 1000, "unread too");
        lock(&UNREAD).insert(key.clone(), 2);
        let delete = |id: &str| {
            let stored = f.stored(id);
            f.engine
                .delete_stored(f.server, &stored, &[], now_millis())
                .expect("delete");
            unread_count(f.server, &channel)
        };
        assert_eq!(delete(&read), 2, "it was read already");
        assert_eq!(delete(&unread), 1);
        lock(&UNREAD).remove(&key);
    }

    #[tokio::test]
    async fn an_edit_never_touches_the_unread_count() {
        let f = fixture();
        let channel = Conversation::Channel("unread after an edit".into());
        let key = (f.server, UnreadKey::Stored(channel.clone()));
        let id = f.insert(channel.clone(), Some("bb22"), now_millis() - 1000, "unread");
        lock(&UNREAD).insert(key.clone(), 1);
        let stored = f.stored(&id);
        let edit = Edit {
            body: "unread, edited",
            rev: 1,
            at: now_millis(),
            quote_keys: &[],
        };
        f.engine
            .edit_stored(
                f.server,
                &stored,
                &edit,
                now_millis(),
                changes::EDIT_TOLERANCE_MS,
            )
            .expect("edit");
        assert_eq!(unread_count(f.server, &channel), 1);
        lock(&UNREAD).remove(&key);
    }

    #[tokio::test]
    async fn quote_keys_follow_the_conversation() {
        let f = fixture();
        let quotes = [
            QuoteRef {
                name: "Bob".into(),
                snippet: "see you at 8".into(),
            },
            QuoteRef {
                name: "Me".into(),
                snippet: "ok".into(),
            },
        ];
        let private = ConversationRef::Private {
            cert_hash: "bb22".into(),
        };
        let keys = f
            .engine
            .quote_keys(f.server, &private, &quotes)
            .expect("keys");
        assert_eq!(
            keys,
            [
                "b4d794bce257adf96970be29e5489440".to_owned(),
                changes::key_hex(&changes::quote_key("private", "Me", "ok")),
            ]
        );
        let session = ConversationRef::PrivateSession { session: 4 };
        assert_eq!(
            f.engine
                .quote_keys(f.server, &session, &quotes)
                .expect("keys"),
            keys
        );
        // A channel's key needs its path, which only a connected session knows.
        let channel = ConversationRef::Channel { channel_id: 1 };
        let refused = f.engine.quote_keys(f.server, &channel, &quotes);
        assert_eq!(
            refused.expect_err("not connected").kind,
            ErrorKind::NotConnected
        );
    }

    #[tokio::test]
    async fn history_views_carry_the_change_state() {
        let f = fixture();
        let edited = f.own("first");
        let waiting = f.own("original");
        let deleted = f.own("gone");
        let edit = Edit {
            body: "second",
            rev: 1,
            at: now_millis(),
            quote_keys: &[[3; 16]],
        };
        f.engine
            .edit_stored(f.server, &f.stored(&edited), &edit, now_millis(), 0)
            .expect("edit");
        f.set_pending(&waiting, PendingKind::Edit, Some("changed"));
        f.engine
            .delete_message(f.server, &deleted, None)
            .expect("delete");
        let conversation = ConversationRef::Channel { channel_id: 1 };
        let handle = f.engine.store_handle();
        let store = lock(&handle);
        let mut views: Vec<_> = store
            .messages(f.server, &lobby(), 10)
            .expect("rows")
            .into_iter()
            .map(|m| crate::chat::history_view(m, &conversation, Some(OWN), Vec::new(), None))
            .collect();
        crate::chat::with_changes(&store, &mut views, now_millis());
        let view = |id: &str| views.iter().find(|v| v.id == id).expect("view");
        assert_eq!(view(&edited).body, "second");
        assert!(view(&edited).edited_at.is_some());
        assert_eq!(view(&edited).quote_keys.len(), 1);
        assert_eq!(view(&waiting).body, "changed");
        assert_eq!(
            view(&waiting).pending.as_ref().map(|p| p.state),
            Some(PendingChangeState::Waiting)
        );
        assert_eq!(view(&deleted).body, "");
        assert!(view(&deleted).deleted_at.is_some());
        assert_eq!(view(&deleted).file, None);
    }
}
