//! Own reactions (FR-27.23 … FR-27.29, FR-27.40, FR-27.46, FR-27.52): applying them here at
//! once, merging quick clicks, the queue behind the own rate limit, and the private reactions
//! that wait for an offline partner.

use std::time::Instant;

use mumble_client_protocol::CommandError;
use mumcord_store::{
    Conversation, ReactionOutcome, ReactionSource, ReactionState, ReactionTarget, ServerId,
};

use super::wire::{self, Action, Notice};
use super::{DATA_ID, FEATURE, Outgoing, ReactionView, emoji};
use crate::chat::now_millis;
use crate::history_sync::v2::wire::MessageRef;
use crate::msgedit::{Target, receivers};
use crate::session::{
    Engine, EngineError, EngineResult, ErrorKind, SessionCtx, WeakEngine, lock, store_error,
};

/// How long an own private reaction waits for a partner who was offline (FR-27.52).
pub(crate) const PARTNER_WAIT_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// Sends the settled and queued own reactions of one connection, until it ends.
pub(super) async fn drive(engine: WeakEngine, ctx: SessionCtx) {
    let mut tick = tokio::time::interval(super::TICK);
    loop {
        tick.tick().await;
        let Some(engine) = engine.upgrade() else {
            return;
        };
        engine.send_due_reactions(&ctx, Instant::now());
    }
}

/// The user's reactor key on the connected server of `ctx`, and the own name.
fn own_reactor(ctx: &SessionCtx) -> Option<(String, String)> {
    ctx.handle.with_state(|s| {
        s.own_user().map(|u| {
            let reactor = match &u.cert_hash {
                Some(cert) => format!("cert:{cert}"),
                None => format!("name:{}", u.name),
            };
            (reactor, u.name.clone())
        })
    })
}

fn limit_error(outcome: ReactionOutcome) -> Option<EngineError> {
    match outcome {
        ReactionOutcome::MessageFull => Some(EngineError::invalid(
            "this message already has 20 different reactions",
        )),
        ReactionOutcome::PersonFull => Some(EngineError::invalid(
            "up to 10 different reactions on one message",
        )),
        ReactionOutcome::Applied | ReactionOutcome::Unchanged => None,
    }
}

impl Engine {
    /// Adds (`add`) or removes the user's reaction `emoji` on the stored message `message_id`
    /// (FR-27.23 … FR-27.29). It shows here at once; the others learn the final state once no
    /// click followed for a second. Returns the message's chips. Fails with `notConnected`
    /// while the server is not connected, `notFound` for an unknown message or one that was
    /// not stored, and `invalidInput` for a deleted message, anything that is not one emoji
    /// and a reaction over the limits of FR-27.43 and FR-27.44.
    pub fn message_react(
        &self,
        server_id: ServerId,
        message_id: &str,
        emoji: &str,
        add: bool,
    ) -> EngineResult<Vec<ReactionView>> {
        let ctx = self.session_ctx_for(server_id)?;
        let id: i64 = message_id
            .parse()
            .map_err(|_| EngineError::new(ErrorKind::NotFound, "this message is not stored"))?;
        let emoji = emoji::qualified(emoji)
            .ok_or_else(|| EngineError::invalid("a reaction is exactly one emoji"))?;
        let (reactor, name) = own_reactor(&ctx)
            .ok_or_else(|| EngineError::new(ErrorKind::NotConnected, "not connected"))?;
        let now = now_millis();
        let mut applied = None;
        let target = {
            let handle = self.store_handle();
            let store = lock(&handle);
            let stored = store
                .message_for_change(server_id, id)
                .map_err(store_error)?
                .ok_or_else(|| EngineError::new(ErrorKind::NotFound, "unknown message"))?;
            if stored.change.deleted_at.is_some() {
                return Err(EngineError::invalid("the message is deleted"));
            }
            let ref_key = stored
                .original_ref_key()
                .ok_or_else(|| EngineError::invalid("the message cannot be referenced yet"))?;
            let target = ReactionTarget {
                conversation: stored.message.conversation,
                ref_key,
                sent_at: stored.message.sent_at,
            };
            let before = store
                .own_reaction_states(server_id, &target, &reactor)
                .map_err(store_error)?
                .get(&emoji)
                .copied()
                .unwrap_or(false);
            if before != add {
                let state = ReactionState {
                    reactor,
                    reactor_name: name,
                    emoji: emoji.clone(),
                    added: add,
                    at: now,
                    source: ReactionSource::Own,
                    reporter: None,
                };
                let outcome = store
                    .apply_reaction(server_id, &target, &state, now, false)
                    .map_err(store_error)?;
                if let Some(error) = limit_error(outcome) {
                    return Err(error);
                }
                if outcome == ReactionOutcome::Applied {
                    applied = Some(state);
                }
                let outgoing = Outgoing {
                    target: target.clone(),
                    emoji,
                    added: add,
                    at: now,
                };
                self.reactions()
                    .with(server_id, |c| c.settle(outgoing, before, Instant::now()));
            }
            target
        };
        if let Some(state) = applied {
            self.log_reaction(server_id, &target, &state);
        }
        self.emit_reactions(server_id, &target);
        Ok(self
            .reaction_chips(&ctx, &[id])
            .remove(&id)
            .unwrap_or_default())
    }

    /// One round of the sender: settled clicks join the queue, which goes out as far as the
    /// own rate limit allows (FR-27.46); the rest waits for the next round.
    pub(super) fn send_due_reactions(&self, ctx: &SessionCtx, now: Instant) {
        let reactions = self.reactions();
        if reactions.with(ctx.server_id, |c| c.settled(now)).is_none() {
            return;
        }
        while let Some(Some((outgoing, document))) =
            reactions.with(ctx.server_id, |c| c.next_due(now))
        {
            self.hand_over_reaction(ctx, &outgoing, document);
        }
    }

    /// Hands one own reaction to the server for those who can read it. There is no
    /// acknowledgement (FR-27.42); a private one that reaches no session of the partner waits
    /// for them (FR-27.52).
    fn hand_over_reaction(&self, ctx: &SessionCtx, outgoing: &Outgoing, document: u32) {
        let (target, channel) = match &outgoing.target.conversation {
            Conversation::Channel(key) => (Target::Channel(key.clone()), Some(key.clone())),
            Conversation::Private(cert) => (Target::Private(cert.clone()), None),
        };
        let to = receivers(ctx, self.mumcord_state(), &target, FEATURE);
        if let Target::Private(partner) = &target {
            let reached = ctx.handle.with_state(|s| {
                to.iter().any(|session| {
                    s.users.get(session).and_then(|u| u.cert_hash.as_deref())
                        == Some(partner.as_str())
                })
            });
            if let Some((reactor, _)) = own_reactor(ctx) {
                let written = lock(&self.store_handle()).set_reaction_pending(
                    ctx.server_id,
                    &outgoing.target,
                    &reactor,
                    &outgoing.emoji,
                    !reached,
                );
                if let Err(e) = written {
                    tracing::warn!(error = %e, "remembering a private reaction failed");
                }
            }
        }
        if to.is_empty() {
            return;
        }
        let notice = Notice {
            action: if outgoing.added {
                Action::Add
            } else {
                Action::Remove
            },
            channel,
            message: MessageRef {
                k: outgoing.target.ref_key,
                ts: outgoing.target.sent_at,
            },
            now: now_millis(),
            at: outgoing.at,
            emoji: outgoing.emoji.clone(),
        };
        let Some(bytes) = wire::encode(&notice) else {
            tracing::warn!("a reaction notice is larger than a notice may be");
            return;
        };
        for packet in wire::packets(document, &bytes) {
            // The connection paces plugin data below the server's limit, shared with every
            // other feature (FR-27.46).
            match ctx.handle.send_plugin_data(&to, DATA_ID, packet) {
                Ok(()) => {}
                Err(CommandError::NotConnected) => return,
                Err(CommandError::Unsupported { .. }) => {
                    tracing::debug!("the server forwards no plugin data");
                    return;
                }
            }
        }
    }

    /// Sends the own private reactions that wait for the partner whose session `session`
    /// just said hello with [`FEATURE`] (FR-27.52): the final state of each, once.
    pub(crate) fn resend_partner_reactions(&self, ctx: &SessionCtx, session: u32) {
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
        let waiting =
            lock(&self.store_handle()).pending_partner_reactions(ctx.server_id, &partner, since);
        let waiting = match waiting {
            Ok(waiting) => waiting,
            Err(e) => {
                tracing::warn!(error = %e, "reading private reactions for the partner failed");
                return;
            }
        };
        self.reactions().with(ctx.server_id, |c| {
            for pending in waiting {
                c.enqueue(Outgoing {
                    target: pending.target,
                    emoji: pending.emoji,
                    added: pending.added,
                    at: pending.at,
                });
            }
        });
    }
}
