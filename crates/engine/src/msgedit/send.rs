//! Sending own change notices (spec 21 FR-21.25a, FR-21.26, FR-21.33 … FR-21.36): whom a
//! notice goes to, the queue behind the own rate limit, and the changes that wait for the
//! connection.

use std::time::Instant;

use mumble_client_protocol::CommandError;
use mumcord_store::{
    Conversation, PendingChange, PendingKind, ServerId, StoredMessage, UnixMillis,
};

use super::wire::{self, Change, Notice};
use super::{DATA_ID, FEATURE};
use crate::chat::changes::{self, Edit, MessageChange, Refusal};
use crate::chat::now_millis;
use crate::history_sync::images;
use crate::history_sync::v2::wire::MessageRef;
use crate::mumcord::ServerPeers;
use crate::session::{
    ConversationRef, Engine, EngineError, EngineResult, ErrorKind, SessionCtx, WeakEngine, lock,
    store_error,
};

/// The name a notice larger than a notice may be is kept under in
/// `chat_pending_change.last_error`.
const TOO_LARGE: &str = "messageTooLarge";
/// The name every other failure to hand a notice to the server is kept under.
const NOT_SENT: &str = "notSent";
/// How long an own private change waits for a partner who was offline (FR-21.32).
pub(crate) const PARTNER_WAIT_MS: UnixMillis = 30 * 24 * 60 * 60 * 1000;

/// Whose sessions a notice is for (FR-21.25a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    /// Everyone who receives the channel with this key.
    Channel(String),
    /// Every session with this certificate: the partner of a private chat.
    Private(String),
    /// A partner without a certificate.
    Session(u32),
}

/// An own change that is to be told to the others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outgoing {
    /// The state of a stored message. It is read when the notice goes out, so quick changes of
    /// one message that had to wait for the rate limit become one notice with the newest state
    /// and none is lost (FR-21.26).
    Stored(i64),
    /// A change of a message that is not stored; it lasts as long as the connection.
    Unstored { target: Target, notice: Notice },
}

/// Why a notice was not handed to the server.
enum Failure {
    NotConnected,
    /// The name the failure is kept under.
    Refused(&'static str),
}

/// The notice that tells the state of `stored`, and for whom; `None` for a message no change
/// ever touched. `body` of an edit carries pictures as references, never as data (FR-21.25).
fn notice_of(stored: &StoredMessage, now: UnixMillis) -> Option<(Target, Notice)> {
    let state = &stored.change;
    let (change, at, rev) = match state.deleted_at {
        Some(at) => (Change::Delete, at, state.edit_rev.saturating_add(1)),
        None if state.edit_rev > 0 => (
            Change::Edit {
                body: images::to_references(&stored.message.body, |_, _| true).0,
            },
            state.edited_at.unwrap_or(now),
            state.edit_rev,
        ),
        None => return None,
    };
    let (target, channel) = match &stored.message.conversation {
        Conversation::Channel(key) => (Target::Channel(key.clone()), Some(key.clone())),
        Conversation::Private(cert_hash) => (Target::Private(cert_hash.clone()), None),
    };
    let notice = Notice {
        change,
        channel,
        message: MessageRef {
            k: stored.original_ref_key()?,
            ts: stored.message.sent_at,
        },
        now,
        at,
        rev,
        quote_keys: state.quote_keys.clone(),
    };
    Some((target, notice))
}

/// The sessions a notice for `target` is addressed to (FR-21.25a): those that announced
/// `feature` ([`FEATURE`] for change notices) and receive the channel (are in it or listen to it) or belong to the partner of
/// the private chat, and the author's other sessions with the same certificate. Never anyone
/// else, so programs that do not know the notice see nothing (FR-21.45).
pub(crate) fn receivers(
    ctx: &SessionCtx,
    peers: &ServerPeers,
    target: &Target,
    feature: &str,
) -> Vec<u32> {
    let channel = match target {
        Target::Channel(key) => {
            match ctx.resolve_channel_path(&crate::session::convert::split_path(key)) {
                Some(id) => Some(id),
                // The channel is gone; nobody receives it any more.
                None => return Vec::new(),
            }
        }
        Target::Private(_) | Target::Session(_) => None,
    };
    let peers = lock(peers);
    let Some(known) = peers.get(&ctx.server_id) else {
        return Vec::new();
    };
    ctx.handle.with_state(|s| {
        let own_cert = s.own_user().and_then(|u| u.cert_hash.as_deref());
        s.users
            .values()
            .filter(|u| Some(u.session) != s.session)
            .filter(|u| {
                let holds = match target {
                    Target::Channel(_) => {
                        channel.is_some_and(|c| u.channel_id == c || u.listening.contains(&c))
                    }
                    Target::Private(cert) => u.cert_hash.as_deref() == Some(cert),
                    Target::Session(session) => u.session == *session,
                };
                holds || (own_cert.is_some() && u.cert_hash.as_deref() == own_cert)
            })
            .filter(|u| {
                known
                    .features(u.session)
                    .is_some_and(|f| f.iter().any(|f| f == feature))
            })
            .map(|u| u.session)
            .collect()
    })
}

/// Sends the queued notices of one connection within the own rate limit, until it ends.
pub(super) async fn drive(engine: WeakEngine, ctx: SessionCtx) {
    let mut tick = tokio::time::interval(super::TICK);
    loop {
        tick.tick().await;
        let Some(engine) = engine.upgrade() else {
            return;
        };
        engine.send_due_changes(&ctx, Instant::now());
    }
}

impl Engine {
    /// Queues the notice for an own change; it goes out within the own rate limit.
    pub(crate) fn enqueue_change(&self, server_id: ServerId, outgoing: Outgoing) {
        let mut servers = lock(&self.message_changes().servers);
        let Some(connection) = servers.get_mut(&server_id) else {
            drop(servers);
            // The connection ended meanwhile: the change waits for the next one.
            self.keep_unsent_changes(server_id, [outgoing], None);
            return;
        };
        connection.enqueue(outgoing);
        let ready = connection.flushed;
        drop(servers);
        // Within the rate limit a change goes out at once (section 9: other clients show it
        // within a second); the sender task only serves what had to wait.
        if ready && let Ok(ctx) = self.session_ctx_for(server_id) {
            self.send_due_changes(&ctx, Instant::now());
        }
    }

    /// One round of the sender: once the connection is ready, the changes that waited for it
    /// go first (FR-21.34), then the queue as far as the rate limit allows (FR-21.26).
    pub(super) fn send_due_changes(&self, ctx: &SessionCtx, now: Instant) {
        let server_id = ctx.server_id;
        let changes = self.message_changes();
        let first = changes.with(server_id, |c| {
            let ready = now >= c.ready_at;
            let first = ready && !c.flushed;
            c.flushed |= ready;
            (ready, first)
        });
        let Some((true, first)) = first else {
            return;
        };
        if first {
            self.send_pending_changes(server_id);
        }
        loop {
            let next = changes.with(server_id, |c| c.next_due(now));
            let Some(Some((outgoing, document))) = next else {
                return;
            };
            match self.hand_over(ctx, &outgoing, document) {
                Ok(()) => {}
                Err(Failure::NotConnected) => {
                    self.keep_unsent_changes(server_id, [outgoing], None);
                    return;
                }
                Err(Failure::Refused(name)) => {
                    self.keep_unsent_changes(server_id, [outgoing], Some(name));
                }
            }
        }
    }

    /// Hands one notice to the server for those who can read it. With nobody there it counts
    /// as sent all the same (FR-21.26a).
    fn hand_over(
        &self,
        ctx: &SessionCtx,
        outgoing: &Outgoing,
        document: u32,
    ) -> Result<(), Failure> {
        let now = now_millis();
        let (target, notice) = match outgoing {
            Outgoing::Stored(id) => {
                let stored = lock(&self.store_handle())
                    .message_for_change(ctx.server_id, *id)
                    .map_err(|e| {
                        tracing::warn!(error = %e, "reading a changed message failed");
                        Failure::Refused(NOT_SENT)
                    })?;
                match stored.as_ref().and_then(|s| notice_of(s, now)) {
                    Some(found) => found,
                    // The message is gone (history cleared): nothing is left to tell.
                    None => return Ok(()),
                }
            }
            Outgoing::Unstored { target, notice } => (
                target.clone(),
                Notice {
                    now,
                    ..notice.clone()
                },
            ),
        };
        let to = receivers(ctx, self.mumcord_state(), &target, FEATURE);
        if let (Outgoing::Stored(id), Target::Private(partner)) = (outgoing, &target) {
            self.track_partner(ctx, *id, partner, &to, notice.at);
        }
        if to.is_empty() {
            return Ok(());
        }
        let bytes = wire::encode(&notice).ok_or(Failure::Refused(TOO_LARGE))?;
        for packet in wire::packets(document, &bytes) {
            // The connection paces plugin data below the server's limit, shared with every
            // other feature.
            match ctx.handle.send_plugin_data(&to, DATA_ID, packet) {
                Ok(()) => {}
                Err(CommandError::NotConnected) => return Err(Failure::NotConnected),
                // A server before 1.4 forwards no plugin data. Nobody there said hello, so
                // this is not reached in practice.
                Err(CommandError::Unsupported { .. }) => return Err(Failure::Refused(NOT_SENT)),
            }
        }
        Ok(())
    }

    /// Remembers an own private change that no session of the partner can receive now, so it
    /// is sent once more when the partner is back within 30 days (FR-21.32); a change the
    /// partner receives is not sent again. There is no acknowledgement: handing it to a
    /// session of the partner counts.
    fn track_partner(&self, ctx: &SessionCtx, id: i64, partner: &str, to: &[u32], at: UnixMillis) {
        let reached = ctx.handle.with_state(|s| {
            to.iter().any(|session| {
                s.users.get(session).and_then(|u| u.cert_hash.as_deref()) == Some(partner)
            })
        });
        let handle = self.store_handle();
        let store = lock(&handle);
        let written = if reached {
            store.partner_reached(id)
        } else {
            store.wait_for_partner(id, at)
        };
        if let Err(e) = written {
            tracing::warn!(error = %e, "remembering a private change for the partner failed");
        }
    }

    /// Sends the own private changes that wait for the partner whose session `session` just
    /// said hello with [`FEATURE`] (FR-21.32): each once, if made within the last 30 days.
    pub(crate) fn resend_partner_changes(&self, ctx: &SessionCtx, session: u32) {
        let partner = ctx
            .handle
            .with_state(|s| s.users.get(&session).and_then(|u| u.cert_hash.clone()));
        let Some(partner) = partner else {
            return;
        };
        let speaks = lock(self.mumcord_state())
            .get(&ctx.server_id)
            .and_then(|p| p.features(session))
            .is_some_and(|f| f.iter().any(|x| x == FEATURE));
        if !speaks {
            return;
        }
        let since = now_millis().saturating_sub(PARTNER_WAIT_MS);
        let waiting = lock(&self.store_handle()).partner_changes(ctx.server_id, &partner, since);
        match waiting {
            Ok(waiting) => {
                for id in waiting {
                    self.enqueue_change(ctx.server_id, Outgoing::Stored(id));
                }
            }
            Err(e) => tracing::warn!(error = %e, "reading private changes for the partner failed"),
        }
    }

    /// Keeps own changes of stored messages that were not handed to the server as pending
    /// changes (FR-21.33), so they are sent when the connection is back. They are carried out
    /// locally already; the pending change repeats their state. Changes of unstored messages
    /// and of messages written without a certificate end with their connection (FR-21.22).
    pub(crate) fn keep_unsent_changes(
        &self,
        server_id: ServerId,
        unsent: impl IntoIterator<Item = Outgoing>,
        error: Option<&str>,
    ) {
        for outgoing in unsent {
            let Outgoing::Stored(id) = outgoing else {
                continue;
            };
            let kept = {
                let handle = self.store_handle();
                let store = lock(&handle);
                let Ok(Some(stored)) = store.message_for_change(server_id, id) else {
                    continue;
                };
                let state = &stored.change;
                let (kind, new_body, rev, at) = match state.deleted_at {
                    Some(at) => (
                        PendingKind::Delete,
                        None,
                        state.edit_rev.saturating_add(1),
                        at,
                    ),
                    None if state.edit_rev > 0 => (
                        PendingKind::Edit,
                        Some(stored.message.body.clone()),
                        state.edit_rev,
                        state.edited_at.unwrap_or_default(),
                    ),
                    None => continue,
                };
                if stored.message.sender_cert_hash.is_none() {
                    continue;
                }
                let pending = PendingChange {
                    message_id: id,
                    kind,
                    new_body,
                    rev,
                    created_at: at,
                    quote_key: None,
                    last_error: error.map(str::to_owned),
                };
                match store.set_pending_change(&pending) {
                    Ok(_) => store.message_for_change(server_id, id).ok().flatten(),
                    Err(e) => {
                        tracing::warn!(error = %e, "keeping an unsent message change failed");
                        None
                    }
                }
            };
            if let Some(after) = kept {
                self.emit_message_change(server_id, &changes::message_change(&after, now_millis()));
            }
        }
    }

    /// Sends the changes that waited for the connection to `server_id`, oldest first
    /// (FR-21.34). An edit that passed the 24-hour limit meanwhile stays where it is: the UI
    /// shows it as not sent in time until the user dismisses it (FR-21.35).
    pub(crate) fn send_pending_changes(&self, server_id: ServerId) {
        let pending = lock(&self.store_handle())
            .pending_changes(server_id)
            .unwrap_or_else(|e| {
                tracing::warn!(error = %e, "reading the pending message changes failed");
                Vec::new()
            });
        for change in pending {
            if let Err(e) = self.send_pending_change(server_id, change.message_id) {
                // The kind only; never the text or who wrote it (FR-21.46).
                tracing::debug!(kind = ?e.kind, "a pending message change was not sent");
            }
        }
    }

    /// Carries out the pending change of the stored message `id` and queues its notice: the
    /// one step both the automatic sending and "Retry" take (FR-21.34). Only while the server
    /// is connected.
    pub(crate) fn send_pending_change(
        &self,
        server_id: ServerId,
        id: i64,
    ) -> EngineResult<MessageChange> {
        if lock(&self.message_changes().servers)
            .get(&server_id)
            .is_none()
        {
            return Err(EngineError::not_connected());
        }
        let now = now_millis();
        let unknown = || EngineError::new(ErrorKind::NotFound, "no pending change");
        let stored = lock(&self.store_handle())
            .message_for_change(server_id, id)
            .map_err(store_error)?
            .ok_or_else(unknown)?;
        let pending = stored.change.pending.clone().ok_or_else(unknown)?;
        let new_body = pending.new_body.as_deref().unwrap_or_default();
        let change = match pending.kind {
            PendingKind::Edit if changes::edit_limit_passed(stored.message.sent_at, now, 0) => {
                return Err(EngineError::invalid("the message is too old to edit"));
            }
            // A deletion is carried out locally when it is made, and so is an edit that only
            // missed the connection on its way out: the notice is all that is left to do.
            PendingKind::Delete => self.settle_pending(server_id, &stored, now)?,
            PendingKind::Edit
                if stored.change.deleted_at.is_some()
                    || changes::same_text(&stored.message.body, new_body) =>
            {
                self.settle_pending(server_id, &stored, now)?
            }
            PendingKind::Edit => {
                let quote_keys: Vec<[u8; 16]> = pending.quote_key.into_iter().collect();
                let edit = Edit {
                    body: new_body,
                    rev: pending.rev.max(changes::next_rev(&stored)),
                    at: pending.created_at,
                    quote_keys: &quote_keys,
                };
                self.edit_stored(server_id, &stored, &edit, now, 0)
                    .map_err(|refusal| match refusal {
                        Refusal::TooLarge => EngineError::new(
                            ErrorKind::MessageTooLarge,
                            "the message is larger than a stored message may be",
                        ),
                        _ => EngineError::invalid("the change can no longer be carried out"),
                    })?
            }
        };
        self.enqueue_change(server_id, Outgoing::Stored(id));
        Ok(change)
    }

    /// Drops the pending change of a message whose stored state already is the change.
    fn settle_pending(
        &self,
        server_id: ServerId,
        stored: &StoredMessage,
        now: UnixMillis,
    ) -> EngineResult<MessageChange> {
        let change = {
            let handle = self.store_handle();
            let store = lock(&handle);
            store
                .remove_pending_change(stored.message.id)
                .map_err(store_error)?;
            store
                .message_for_change(server_id, stored.message.id)
                .map_err(store_error)?
                .map(|after| changes::message_change(&after, now))
                .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown message"))?
        };
        self.emit_message_change(server_id, &change);
        Ok(change)
    }

    /// Whether the message `message_id` was sent by the user's own session on the current
    /// connection to `server_id`: what makes a message written without a certificate own
    /// (FR-21.22).
    pub(crate) fn sent_in_this_connection(&self, server_id: ServerId, message_id: &str) -> bool {
        let Ok(ctx) = self.session_ctx_for(server_id) else {
            return false;
        };
        let Some(own) = ctx.handle.with_state(|s| s.session) else {
            return false;
        };
        self.message_changes()
            .with(server_id, |c| {
                c.index
                    .position(message_id)
                    .and_then(|at| c.index.get(at))
                    .is_some_and(|entry| entry.sender_session == Some(own))
            })
            .unwrap_or(false)
    }

    /// Edits or deletes an own message that is not stored (a `tmp-` id); `body` is the
    /// sanitized new text of an edit, `None` deletes. Works only while the connection that
    /// sent the message lasts, and is never pending.
    pub(crate) fn change_unstored(
        &self,
        server_id: ServerId,
        message_id: &str,
        body: Option<&str>,
        quote_snippet: Option<&str>,
    ) -> EngineResult<MessageChange> {
        let ctx = self.session_ctx_for(server_id)?;
        let (own_session, own_cert) = ctx
            .handle
            .with_state(|s| (s.session, s.own_user().and_then(|u| u.cert_hash.clone())));
        let own_session = own_session.ok_or_else(EngineError::not_connected)?;
        let now = now_millis();
        let unknown = || EngineError::new(ErrorKind::NotFound, "this message is not stored");
        let done = self
            .message_changes()
            .with(server_id, |c| {
                let entry = c
                    .index
                    .position(message_id)
                    .and_then(|at| c.index.get_mut(at))
                    .ok_or_else(unknown)?;
                if !entry.written_by(own_session, own_cert.as_deref()) {
                    return Err(EngineError::new(
                        ErrorKind::PermissionDenied,
                        "only own messages can be changed",
                    ));
                }
                let message = &entry.message.message;
                let quote_keys: Vec<[u8; 16]> = quote_snippet
                    .map(|snippet| {
                        changes::quote_key(
                            changes::conversation_part(&message.conversation),
                            &message.sender_name,
                            snippet,
                        )
                    })
                    .into_iter()
                    .collect();
                if let Some(body) = body
                    && entry.message.change.deleted_at.is_none()
                    && changes::same_text(&message.body, body)
                {
                    // Unchanged text changes nothing and sends nothing (FR-21.8).
                    return Ok((None, changes::message_change(&entry.message, now)));
                }
                let offer = body.is_none().then(|| {
                    crate::files::offer::parse_offer_html(
                        &message.body,
                        (message.sent_at / 1000).unsigned_abs(),
                    )
                });
                let rev = changes::next_rev(&entry.message);
                let change = match body {
                    Some(_) if rev > wire::MAX_REVISION => {
                        return Err(EngineError::invalid("the message was edited too often"));
                    }
                    Some(body) => entry.edit(
                        &Edit {
                            body,
                            rev,
                            at: now,
                            quote_keys: &quote_keys,
                        },
                        now,
                        0,
                    ),
                    None => entry.delete(&quote_keys, now),
                }
                .map_err(|_| EngineError::invalid("the message cannot be changed"))?;
                let target = match &entry.conversation {
                    ConversationRef::Channel { .. } => Target::Channel(
                        changes::conversation_part(&entry.message.message.conversation).to_owned(),
                    ),
                    ConversationRef::Private { cert_hash } => Target::Private(cert_hash.clone()),
                    ConversationRef::PrivateSession { session } => Target::Session(*session),
                };
                let stored = &entry.message;
                let notice = Notice {
                    change: match body {
                        Some(body) => Change::Edit {
                            body: images::to_references(body, |_, _| true).0,
                        },
                        None => Change::Delete,
                    },
                    channel: match &target {
                        Target::Channel(key) => Some(key.clone()),
                        Target::Private(_) | Target::Session(_) => None,
                    },
                    message: MessageRef {
                        k: stored.original_ref_key().unwrap_or_default(),
                        ts: stored.message.sent_at,
                    },
                    now,
                    at: now,
                    rev,
                    quote_keys: stored.change.quote_keys.clone(),
                };
                Ok((
                    Some((Outgoing::Unstored { target, notice }, offer.flatten())),
                    MessageChange {
                        message_id: message_id.to_owned(),
                        ..change
                    },
                ))
            })
            .ok_or_else(unknown)??;
        let (outgoing, change) = done;
        if let Some((outgoing, offer)) = outgoing {
            if let Some(offer) = offer {
                // Recipients that wait or download get the existing `gone` answer (FR-21.38).
                self.files_stop(&offer.id);
            }
            self.emit_message_change(server_id, &change);
            self.enqueue_change(server_id, outgoing);
        }
        Ok(change)
    }
}

#[cfg(test)]
mod tests {
    use mumcord_store::{ChangeState, ChatMessage};

    use super::*;

    fn stored(conversation: Conversation, body: &str) -> StoredMessage {
        StoredMessage {
            server_id: 1,
            message: ChatMessage {
                id: 5,
                conversation,
                sender_name: "Alex".into(),
                sender_cert_hash: Some("aa11".into()),
                sent_at: 1_000,
                body: body.into(),
            },
            ref_key: Some([2; 16]),
            orig_ref_key: Some([1; 16]),
            synced: false,
            change: ChangeState::default(),
        }
    }

    #[test]
    fn a_message_no_change_touched_has_nothing_to_tell() {
        let lobby = Conversation::Channel("Lobby".into());
        assert_eq!(notice_of(&stored(lobby, "hi"), 9_000), None);
    }

    #[test]
    fn the_notice_of_an_edit_names_the_original_and_carries_no_picture_data() {
        let picture = format!("<img src=\"data:image/png;base64,{}\">", images::TEST_PNG);
        let mut message = stored(
            Conversation::Channel("Lobby".into()),
            &format!("{picture} new caption"),
        );
        message.change.edit_rev = 2;
        message.change.edited_at = Some(5_000);
        message.change.quote_keys = vec![[7; 16]];
        let (target, notice) = notice_of(&message, 9_000).expect("notice");
        assert_eq!(target, Target::Channel("Lobby".into()));
        assert_eq!(notice.channel.as_deref(), Some("Lobby"));
        // The key of the text as originally sent, with the author's send time (FR-21.12).
        assert_eq!(
            notice.message,
            MessageRef {
                k: [1; 16],
                ts: 1_000
            }
        );
        assert_eq!((notice.now, notice.at, notice.rev), (9_000, 5_000, 2));
        assert_eq!(notice.quote_keys, [[7; 16]]);
        let Change::Edit { body } = &notice.change else {
            panic!("an edit");
        };
        assert!(!body.contains("base64"));
        assert!(body.contains(images::ATTRIBUTE) && body.contains("new caption"));
        assert!(wire::encode(&notice).is_some());
    }

    #[test]
    fn the_notice_of_a_deletion_goes_to_the_partner_of_a_private_chat() {
        let mut message = stored(Conversation::Private("bb22".into()), "");
        message.change.edit_rev = 1;
        message.change.deleted_at = Some(7_000);
        let (target, notice) = notice_of(&message, 9_000).expect("notice");
        assert_eq!(target, Target::Private("bb22".into()));
        assert_eq!(notice.channel, None);
        assert_eq!(notice.change, Change::Delete);
        assert_eq!((notice.at, notice.rev), (7_000, 2));
    }
}
