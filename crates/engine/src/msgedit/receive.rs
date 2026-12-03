//! Carrying out the change notices of other people (spec 21 FR-21.17, FR-21.18, FR-21.22,
//! FR-21.23). Every notice is untrusted input: its size and shape are checked before it is
//! decoded, the sender check comes before any effect, and the new text is sanitized like an
//! incoming message. What is refused is counted and nothing else.

use std::time::Instant;

use mumble_client_protocol::PluginData;
use mumcord_store::{Conversation, ServerId, StoredMessage, UnixMillis};

use super::index::{Lookup, Scope};
use super::wire::{self, Assembled, Change, Notice, WireError};
use super::{Changes, DATA_ID, SenderKey};
use crate::chat::changes::{self, EDIT_TOLERANCE_MS, Edit, MessageChange, Refusal};
use crate::chat::{now_millis, sanitize_message_html};
use crate::history_sync::changes::Verified;
use crate::history_sync::{SKEW_MS, images};
use crate::session::{ConversationRef, Engine, SessionCtx, lock};

/// Why a notice was not carried out. It names a kind of reason and nothing of the notice, so
/// it can be logged (FR-21.46).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    /// The packet or the document is not what a notice looks like, or too large.
    Malformed,
    /// A packet or document of a newer layout.
    Version,
    /// A slice that continues no document of its sender.
    Slice,
    /// More notices than a sender may send (FR-21.26).
    RateLimit,
    /// The server does not know the sending session any more.
    UnknownSender,
    /// The sender did not write the message (FR-21.17, FR-21.22).
    NotAuthor,
    /// A revision of 0 or above the limit per message (FR-21.26).
    Revision,
    /// The edit would add or remove pictures or a file card (FR-21.5).
    Attachments,
    /// A rule of FR-21.18: already deleted, too old, a revision that is not newer, empty or
    /// too large text.
    Rule(Refusal),
    /// The message could not be read or written.
    Store,
}

impl From<WireError> for Why {
    fn from(error: WireError) -> Self {
        match error {
            WireError::Version(_) => Self::Version,
            WireError::TooLarge | WireError::Malformed => Self::Malformed,
        }
    }
}

/// What a notice came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    Applied,
    /// This client does not hold the message, which is not an error (FR-21.16).
    NotHeld,
    Refused(Why),
}

/// Who sent a notice, as the server reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Who {
    pub session: u32,
    /// The certificate hash the server reports for that session.
    pub cert: Option<String>,
    /// The user's own certificate hash on this server.
    pub own_cert: Option<String>,
}

/// What of a body an edit must leave alone (FR-21.5): its pictures, full-size picture markers
/// and file card.
fn attachments(
    body: &str,
    sent_at: UnixMillis,
) -> (Vec<images::ImageRef>, usize, usize, Option<String>) {
    let canonical = images::canonical(body);
    let offer = crate::files::offer::parse_offer_html(&canonical, (sent_at / 1000).unsigned_abs());
    (
        images::references(&canonical),
        canonical.to_ascii_lowercase().matches("<img").count(),
        canonical
            .matches(crate::full_image::wire::ATTRIBUTE)
            .count(),
        offer.map(|o| o.id),
    )
}

/// The body an edit notice gives a message whose stored body is `old`: sanitized like an
/// incoming message, and with the pictures of the receiver's own copy, because a notice names
/// pictures and never carries them. An edit changes the text only (FR-21.5): one that would
/// add or remove a picture or a file card is refused.
pub(crate) fn edited_body(new: &str, old: &str, sent_at: UnixMillis) -> Result<String, Why> {
    let body = sanitize_message_html(new);
    if attachments(&body, sent_at) != attachments(old, sent_at) {
        return Err(Why::Attachments);
    }
    let pictures = images::inline_images(old);
    let restored = images::restore(&body, |wanted| {
        pictures
            .iter()
            .find(|(held, _)| held == wanted)
            .map(|(_, bytes)| bytes.clone())
    });
    Ok(restored.into_owned())
}

/// **The sender check** (FR-21.17): of the stored messages a notice may mean, the one written
/// with the certificate the server reports for the sender of the notice, nearest to the
/// expected time. Candidates that someone else wrote are never returned: a notice for another
/// person's message is refused whatever else it says.
pub(crate) fn authors_copy(
    candidates: Vec<StoredMessage>,
    sender_cert: Option<&str>,
    expected: UnixMillis,
) -> Result<StoredMessage, Verdict> {
    if candidates.is_empty() {
        return Err(Verdict::NotHeld);
    }
    let own = candidates
        .into_iter()
        .filter(|c| changes::is_author(c.message.sender_cert_hash.as_deref(), sender_cert));
    changes::nearest(own, expected, |c| c.message.sent_at).ok_or(Verdict::Refused(Why::NotAuthor))
}

/// What the index of the current connection says about a notice.
enum Indexed {
    Unknown,
    /// The message is stored under this id.
    Stored(i64),
    /// The notice was dealt with there.
    Done(Verdict, Option<Carried>),
}

/// An unstored message that was changed, for the UI.
struct Carried {
    change: MessageChange,
    /// Set for a deletion of a message that counted as unread: its conversation and where it
    /// stood among the counted ones.
    unread: Option<(ConversationRef, u32)>,
}

impl Changes {
    /// Plugin data from another client (never from a blocked one: those are dropped before
    /// any feature sees them, `session/dispatch.rs`).
    pub(crate) fn on_plugin_data(
        &self,
        ctx: &SessionCtx,
        requests: &crate::pm_rules::ServerRequests,
        data: &PluginData,
    ) {
        if data.data_id != DATA_ID {
            return;
        }
        let (Some(session), Some(engine)) = (data.sender, self.engine()) else {
            return;
        };
        let server_id = ctx.server_id;
        let who = ctx.handle.with_state(|s| {
            // A notice of the own session can only be an echo.
            if s.session == Some(session) {
                return None;
            }
            Some(s.users.get(&session).map(|user| Who {
                session,
                cert: user.cert_hash.clone(),
                own_cert: s.own_user().and_then(|u| u.cert_hash.clone()),
            }))
        });
        let who = match who {
            None => return,
            Some(None) => return self.refuse(server_id, Why::UnknownSender),
            Some(Some(who)) => who,
        };
        let slice = match wire::decode_packet(&data.data) {
            Ok(slice) => slice,
            Err(e) => return self.refuse(server_id, e.into()),
        };
        let now = Instant::now();
        let key = who
            .cert
            .clone()
            .map_or(SenderKey::Session(session), SenderKey::Cert);
        let assembled = self.with(server_id, |c| {
            // A notice counts once, with its first slice (FR-21.26).
            if slice.index == 0 && !c.admits(key, now) {
                c.assembler.forget(session);
                return Err(Why::RateLimit);
            }
            Ok(c.assembler.push(session, slice))
        });
        let document = match assembled {
            None | Some(Ok(Assembled::Waiting)) => return,
            Some(Err(why)) => return self.refuse(server_id, why),
            Some(Ok(Assembled::Refused)) => return self.refuse(server_id, Why::Slice),
            Some(Ok(Assembled::Document(document))) => document,
        };
        let notice = match wire::decode(&document) {
            Ok(notice) => notice,
            Err(e) => return self.refuse(server_id, e.into()),
        };
        let local_now = now_millis();
        match engine.carry_out_notice(server_id, &who, &notice, local_now) {
            Verdict::Applied => {}
            Verdict::Refused(why) => self.refuse(server_id, why),
            Verdict::NotHeld => {
                // A private message this client only holds as a message request goes with its
                // deletion (FR-21.38). Any other notice for a message this client does not hold
                // has no effect here: remembering it for a message that arrives later through
                // history sync is the deletion marker and change log of phase B (FR-21.16).
                if notice.channel.is_none() && notice.change == Change::Delete {
                    let expected = changes::expected_time(local_now, notice.now, notice.message.ts);
                    crate::pm_rules::drop_held(ctx, requests, &who, &notice.message.k, expected);
                }
            }
        }
    }
}

impl Engine {
    /// Carries out the notice `notice` that `who` sent on `server_id`, if the rules allow it
    /// (FR-21.17, FR-21.18, FR-21.22, FR-21.23). An applied change tells the UI and nothing
    /// else: no notification, no unread count raised, no mention triggered (FR-21.41).
    pub(crate) fn carry_out_notice(
        &self,
        server_id: ServerId,
        who: &Who,
        notice: &Notice,
        now: UnixMillis,
    ) -> Verdict {
        let edit = matches!(notice.change, Change::Edit { .. });
        if notice.rev == 0 || (edit && notice.rev > wire::MAX_REVISION) {
            return Verdict::Refused(Why::Revision);
        }
        let expected = changes::expected_time(now, notice.now, notice.message.ts);
        // Messages only this connection can vouch for: guests' and unstored ones (FR-21.22).
        let indexed = self
            .message_changes()
            .with(server_id, |c| {
                let scope = match &notice.channel {
                    Some(key) => Scope::Channel(key),
                    None => Scope::Private,
                };
                let found = c.index.find(
                    scope,
                    &notice.message.k,
                    expected,
                    who.session,
                    who.cert.as_deref(),
                );
                let at = match found {
                    Lookup::Unknown => return Indexed::Unknown,
                    Lookup::NotAuthor => {
                        return Indexed::Done(Verdict::Refused(Why::NotAuthor), None);
                    }
                    Lookup::Found(at) => at,
                };
                let unread = c.index.unread_position(at);
                let Some(entry) = c.index.get_mut(at) else {
                    return Indexed::Unknown;
                };
                if let Some(id) = entry.stored_id() {
                    return Indexed::Stored(id);
                }
                let sent_at = entry.message.message.sent_at;
                let carried = match &notice.change {
                    Change::Edit { body } => {
                        edited_body(body, &entry.message.message.body, sent_at).and_then(|body| {
                            let edit = Edit {
                                body: &body,
                                rev: notice.rev,
                                at: notice.at.min(notice.now),
                                quote_keys: &notice.quote_keys,
                            };
                            entry
                                .edit(&edit, now, EDIT_TOLERANCE_MS)
                                .map(|change| Carried {
                                    change,
                                    unread: None,
                                })
                                .map_err(Why::Rule)
                        })
                    }
                    Change::Delete => entry
                        .delete(&notice.quote_keys, now)
                        .map(|change| Carried {
                            change,
                            unread: unread.map(|at| (entry.conversation.clone(), at)),
                        })
                        .map_err(Why::Rule),
                };
                match carried {
                    Ok(carried) => Indexed::Done(Verdict::Applied, Some(carried)),
                    Err(why) => Indexed::Done(Verdict::Refused(why), None),
                }
            })
            .unwrap_or(Indexed::Unknown);
        let stored = match indexed {
            Indexed::Done(verdict, carried) => {
                if let Some(carried) = carried {
                    if let Some((conversation, position)) = carried.unread {
                        crate::chat::lower_unread_at(self, server_id, &conversation, position);
                    }
                    self.emit_message_change(server_id, &carried.change);
                    self.log_unstored(server_id, who, notice, expected, now);
                }
                return verdict;
            }
            Indexed::Stored(id) => lock(&self.store_handle())
                .message_for_change(server_id, id)
                .map_err(|_| Verdict::Refused(Why::Store))
                .and_then(|found| found.ok_or(Verdict::NotHeld)),
            Indexed::Unknown => self.stored_copy(server_id, who, notice, expected),
        };
        match stored {
            Ok(stored) => self.change_stored(server_id, &stored, notice, now),
            Err(Verdict::NotHeld) => {
                // Remembered all the same, so the message cannot come back unchanged through
                // history sync and others learn of the change from here (FR-21.16, FR-21.27).
                self.log_unstored(server_id, who, notice, expected, now);
                Verdict::NotHeld
            }
            Err(verdict) => verdict,
        }
    }

    /// Logs the change of a channel message that is not stored here, which its author sent
    /// (the caller made sure of that). `expected` is when the message was sent by the own
    /// clock. Guests' changes are never logged (FR-21.22), and neither is an edit the rules
    /// refuse.
    fn log_unstored(
        &self,
        server_id: ServerId,
        who: &Who,
        notice: &Notice,
        expected: UnixMillis,
        now: UnixMillis,
    ) {
        let (Some(key), Some(cert)) = (&notice.channel, who.cert.as_deref()) else {
            return;
        };
        let body = match &notice.change {
            Change::Delete => None,
            Change::Edit { body } => {
                let body = sanitize_message_html(body);
                if changes::check_body(&body).is_err()
                    || changes::edit_limit_passed(expected, now, EDIT_TOLERANCE_MS)
                {
                    return;
                }
                Some(body)
            }
        };
        self.log_verified_change(
            server_id,
            &Verified {
                channel_key: key,
                author_cert: cert,
                original: notice.message.k,
                sent_at: expected,
                at: changes::expected_time(now, notice.now, notice.at.min(notice.now)),
                rev: notice.rev,
                quote_keys: &notice.quote_keys,
                body: body.as_deref(),
            },
        );
    }

    /// The stored message a notice of `who` means, after the sender check.
    fn stored_copy(
        &self,
        server_id: ServerId,
        who: &Who,
        notice: &Notice,
        expected: UnixMillis,
    ) -> Result<StoredMessage, Verdict> {
        // Stored messages are told apart by certificate; a sender without one can only change
        // what the index of this connection knows (FR-21.22), and has no private chat that is
        // stored.
        let cert = who.cert.as_deref();
        let (from, to) = (
            expected.saturating_sub(SKEW_MS),
            expected.saturating_add(SKEW_MS + 1),
        );
        let key = &notice.message.k;
        let candidates = {
            let handle = self.store_handle();
            let store = lock(&handle);
            match (&notice.channel, cert) {
                (Some(channel), _) => store.messages_by_original_ref(
                    server_id,
                    &Conversation::Channel(channel.clone()),
                    key,
                    from,
                    to,
                ),
                (None, None) => return Err(Verdict::NotHeld),
                // The author's other device: the chat is one of the user's own, whichever
                // partner it is with (FR-21.23).
                (None, Some(cert)) if who.own_cert.as_deref() == Some(cert) => {
                    store.private_messages_by_original_ref(server_id, cert, key, from, to)
                }
                // Which private chat is meant follows from who sends the notice (FR-21.11).
                (None, Some(cert)) => store.messages_by_original_ref(
                    server_id,
                    &Conversation::Private(cert.to_owned()),
                    key,
                    from,
                    to,
                ),
            }
        }
        .map_err(|e| {
            tracing::warn!(error = %e, "looking up a changed message failed");
            Verdict::Refused(Why::Store)
        })?;
        authors_copy(candidates, cert, expected)
    }

    /// Carries out a notice on the stored message its author sent it for.
    fn change_stored(
        &self,
        server_id: ServerId,
        stored: &StoredMessage,
        notice: &Notice,
        now: UnixMillis,
    ) -> Verdict {
        let done = match &notice.change {
            Change::Edit { body } => {
                let body = match edited_body(body, &stored.message.body, stored.message.sent_at) {
                    Ok(body) => body,
                    Err(why) => return Verdict::Refused(why),
                };
                let edit = Edit {
                    body: &body,
                    rev: notice.rev,
                    // A change cannot be newer than the notice that tells of it.
                    at: notice.at.min(notice.now),
                    quote_keys: &notice.quote_keys,
                };
                self.edit_stored(server_id, stored, &edit, now, EDIT_TOLERANCE_MS)
            }
            Change::Delete => self
                .delete_stored(server_id, stored, &notice.quote_keys, now)
                .inspect(|_| self.files_forget_message(server_id, stored.message.id)),
        };
        match done {
            Ok(_) => Verdict::Applied,
            Err(refusal) => Verdict::Refused(Why::Rule(refusal)),
        }
    }
}
