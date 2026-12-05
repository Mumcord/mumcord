//! Reactions through history sync (FR-27.53 … FR-27.57): the own change log of first-hand
//! reactions in channels, and the `react` records of other holders' changes lists.
//!
//! A record from the reactor's own client (the holder's certificate is the record's `by`) is
//! first-hand and carried out like a live notice, and enters the own log. Every other record
//! is second-hand: the store applies it only over nothing or over other second-hand states
//! (FR-27.34), it is kept with the holder's name, and it is never logged, so this client never
//! passes it on.

use mumcord_store::{
    ChangeKind, Conversation, LoggedChange, ReactionOutcome, ReactionSource, ReactionState,
    ReactionTarget, ServerId, UnixMillis,
};

use super::emoji;
use super::receive::Why;
use crate::session::{Engine, lock};

/// What a `react` record of a changes list says.
pub(crate) struct ReactionRecord<'a> {
    pub channel_key: &'a str,
    pub ref_key: [u8; 16],
    /// When the message was sent, as the holder sent it.
    pub sent_at: UnixMillis,
    /// When the reaction was added or removed, never later than now.
    pub at: UnixMillis,
    /// The reactor's certificate hash.
    pub by: &'a str,
    pub emoji: &'a str,
    pub on: bool,
}

/// The holder a record came from.
pub(crate) struct Holder<'a> {
    pub cert: &'a str,
    pub name: &'a str,
}

impl Engine {
    /// Writes a first-hand reaction in a channel into the own change log (FR-27.53): the
    /// user's own and those received from the reactor. Guests (no certificate) and private
    /// chats never enter it.
    pub(crate) fn log_reaction(
        &self,
        server_id: ServerId,
        target: &ReactionTarget,
        state: &ReactionState,
    ) {
        let (Conversation::Channel(channel_key), Some(by_cert)) =
            (&target.conversation, state.reactor.strip_prefix("cert:"))
        else {
            return;
        };
        if state.source == ReactionSource::SecondHand {
            return;
        }
        let logged = lock(&self.store_handle()).log_change(
            server_id,
            &LoggedChange {
                seq: 0,
                channel_key: channel_key.clone(),
                kind: ChangeKind::React {
                    emoji: state.emoji.clone(),
                    added: state.added,
                },
                ref_key: target.ref_key,
                sent_at: target.sent_at,
                at: state.at,
                by_cert: by_cert.to_owned(),
                rev: 0,
                quote_keys: Vec::new(),
            },
        );
        if let Err(e) = logged {
            tracing::warn!(error = %e, "writing a reaction to the change log failed");
        }
    }

    /// Carries out a `react` record that `holder` listed (FR-27.33, FR-27.34). Returns
    /// whether the record changed a reaction, and whether that came second-hand.
    pub(crate) fn carry_out_reaction_record(
        &self,
        server_id: ServerId,
        holder: &Holder<'_>,
        record: &ReactionRecord<'_>,
        now: UnixMillis,
    ) -> Result<Option<ReactionSource>, Why> {
        // The same list of emoji as a live notice, with no normalisation (FR-27.27).
        if !emoji::is_emoji(record.emoji) {
            return Err(Why::NotOneEmoji);
        }
        let by = record.by.to_ascii_lowercase();
        let source = if by.eq_ignore_ascii_case(holder.cert) {
            ReactionSource::FirstHand
        } else {
            ReactionSource::SecondHand
        };
        let target = ReactionTarget {
            conversation: Conversation::Channel(record.channel_key.to_owned()),
            ref_key: record.ref_key,
            sent_at: record.sent_at,
        };
        let state = ReactionState {
            reactor_name: self.reactor_name(server_id, &by, holder),
            reactor: format!("cert:{by}"),
            emoji: record.emoji.to_owned(),
            added: record.on,
            at: record.at,
            source,
            reporter: (source == ReactionSource::SecondHand).then(|| holder.name.to_owned()),
        };
        let outcome = {
            let handle = self.store_handle();
            let store = lock(&handle);
            if store
                .reaction_target_deleted(server_id, &target)
                .map_err(|_| Why::Store)?
            {
                return Err(Why::Deleted);
            }
            store
                .apply_reaction(server_id, &target, &state, now, false)
                .map_err(|e| {
                    tracing::warn!(error = %e, "storing a reaction failed");
                    Why::Store
                })?
        };
        match outcome {
            ReactionOutcome::Applied => {
                self.log_reaction(server_id, &target, &state);
                self.emit_reactions(server_id, &target);
                Ok(Some(source))
            }
            ReactionOutcome::Unchanged => Ok(None),
            ReactionOutcome::MessageFull | ReactionOutcome::PersonFull => Err(Why::Limit),
        }
    }

    /// The name a reaction of the person with certificate `cert` is kept under (FR-27.61):
    /// the holder's own name for its own reaction, the name of an online session with that
    /// certificate, the last name seen here, or else the start of the certificate hash, since
    /// a record carries no name.
    fn reactor_name(&self, server_id: ServerId, cert: &str, holder: &Holder<'_>) -> String {
        if cert.eq_ignore_ascii_case(holder.cert) {
            return holder.name.to_owned();
        }
        let online = self.session_ctx_for(server_id).ok().and_then(|ctx| {
            ctx.handle.with_state(|s| {
                s.users
                    .values()
                    .find(|u| {
                        u.cert_hash
                            .as_deref()
                            .is_some_and(|c| c.eq_ignore_ascii_case(cert))
                    })
                    .map(|u| u.name.clone())
            })
        });
        if let Some(name) = online {
            return name;
        }
        match lock(&self.store_handle()).last_name_of(server_id, cert) {
            Ok(Some(name)) => name,
            Ok(None) => cert.chars().take(8).collect(),
            Err(e) => {
                tracing::warn!(error = %e, "reading a reactor's name failed");
                cert.chars().take(8).collect()
            }
        }
    }
}
