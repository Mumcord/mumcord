//! Carrying out the reaction notices of other people (FR-27.31 … FR-27.38). Every notice is
//! untrusted input: its size and shape are checked before it is decoded, and the reactor is
//! always the sending session as the server reports it (FR-27.32), so a notice can only add or
//! remove the sender's own reaction.

use std::time::Instant;

use mumble_client_protocol::PluginData;
use mumcord_store::{
    Conversation, ReactionOutcome, ReactionSource, ReactionState, ReactionTarget, ServerId,
    UnixMillis,
};

use super::wire::{self, Action, Assembled, Notice, WireError};
use super::{DATA_ID, Reactions, SenderKey, emoji};
use crate::chat::changes;
use crate::chat::now_millis;
use crate::session::{Engine, SessionCtx, lock};

/// Why a notice was not carried out: a kind of reason and nothing of the notice (FR-27.63).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    Malformed,
    Version,
    Slice,
    RateLimit,
    UnknownSender,
    /// Not exactly one emoji (FR-27.27).
    NotOneEmoji,
    /// A guest removing a reaction it did not make in this connection, or a guest's private
    /// reaction (FR-27.35).
    Guest,
    /// The message is deleted (FR-27.50).
    Deleted,
    /// Over the limits of FR-27.43 and FR-27.44.
    Limit,
    /// A private reaction from the own other device for a chat this client does not hold.
    NotHeld,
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

/// The sender of a notice, as the server reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sender {
    pub session: u32,
    pub name: String,
    pub cert: Option<String>,
    /// The user's own certificate hash on this server.
    pub own_cert: Option<String>,
}

impl Sender {
    /// The reactor a reaction of this sender is kept under (section 7).
    pub(crate) fn reactor(&self) -> String {
        match &self.cert {
            Some(cert) => format!("cert:{cert}"),
            None => format!("name:{}", self.name),
        }
    }
}

impl Reactions {
    /// Plugin data from another client (never from a blocked one: those are dropped before
    /// any feature sees them, FR-27.37).
    pub(crate) fn on_plugin_data(&self, ctx: &SessionCtx, data: &PluginData) {
        if data.data_id != DATA_ID {
            return;
        }
        let (Some(session), Some(engine)) = (data.sender, self.engine()) else {
            return;
        };
        let server_id = ctx.server_id;
        let sender = ctx.handle.with_state(|s| {
            if s.session == Some(session) {
                return None;
            }
            Some(s.users.get(&session).map(|user| Sender {
                session,
                name: user.name.clone(),
                cert: user.cert_hash.clone(),
                own_cert: s.own_user().and_then(|u| u.cert_hash.clone()),
            }))
        });
        let sender = match sender {
            None => return,
            Some(None) => return self.refuse(server_id, Why::UnknownSender),
            Some(Some(sender)) => sender,
        };
        let slice = match wire::decode_packet(&data.data) {
            Ok(slice) => slice,
            Err(e) => return self.refuse(server_id, e.into()),
        };
        let now = Instant::now();
        let key = sender
            .cert
            .clone()
            .map_or(SenderKey::Session(session), SenderKey::Cert);
        let assembled = self.with(server_id, |c| {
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
        if let Err(why) = engine.carry_out_reaction(server_id, &sender, &notice, now_millis()) {
            self.refuse(server_id, why);
        }
    }
}

impl Engine {
    /// Carries out the reaction notice `notice` that `sender` sent on `server_id`
    /// (FR-27.31 … FR-27.38). An applied reaction tells the UI and nothing else (FR-27.59).
    pub(crate) fn carry_out_reaction(
        &self,
        server_id: ServerId,
        sender: &Sender,
        notice: &Notice,
        now: UnixMillis,
    ) -> Result<(), Why> {
        if !emoji::is_emoji(&notice.emoji) {
            return Err(Why::NotOneEmoji);
        }
        let expected = changes::expected_time(now, notice.now, notice.message.ts);
        let at = changes::expected_time(now, notice.now, notice.at.min(notice.now));
        let conversation = match (&notice.channel, &sender.cert) {
            (Some(channel), _) => Conversation::Channel(channel.clone()),
            // A guest has no stored private chat (FR-27.35).
            (None, None) => return Err(Why::Guest),
            // The own other device: which chat follows from the message (FR-27.36).
            (None, Some(cert)) if sender.own_cert.as_deref() == Some(cert) => {
                self.own_private_chat(server_id, &notice.message.k, expected)?
            }
            (None, Some(cert)) => Conversation::Private(cert.clone()),
        };
        let target = ReactionTarget {
            conversation,
            ref_key: notice.message.k,
            sent_at: expected,
        };
        let added = notice.action == Action::Add;
        let guest_key = (sender.session, notice.message.k, notice.emoji.clone());
        if sender.cert.is_none() {
            let made_here = self
                .reactions()
                .with(server_id, |c| c.guest_reactions.contains(&guest_key))
                .unwrap_or(false);
            if !added && !made_here {
                return Err(Why::Guest);
            }
        }
        let state = ReactionState {
            reactor: sender.reactor(),
            reactor_name: sender.name.clone(),
            emoji: notice.emoji.clone(),
            added,
            at,
            source: ReactionSource::FirstHand,
            reporter: None,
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
                if sender.cert.is_none() && added {
                    self.reactions()
                        .with(server_id, |c| c.guest_reactions.insert(guest_key));
                }
                self.log_reaction(server_id, &target, &state);
                self.emit_reactions(server_id, &target);
                Ok(())
            }
            ReactionOutcome::Unchanged => Ok(()),
            ReactionOutcome::MessageFull | ReactionOutcome::PersonFull => Err(Why::Limit),
        }
    }

    /// The private chat of a message the user's other device reacted to.
    fn own_private_chat(
        &self,
        server_id: ServerId,
        key: &[u8; 16],
        expected: UnixMillis,
    ) -> Result<Conversation, Why> {
        lock(&self.store_handle())
            .private_chat_of(server_id, key, expected)
            .map_err(|_| Why::Store)?
            .ok_or(Why::NotHeld)
    }
}
