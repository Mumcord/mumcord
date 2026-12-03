//! The changes list on the requester side (spec 16 FR-16.49, FR-16.50, amended by spec 21):
//! after a sync round, each holder with a certificate that speaks v2 is asked what changed
//! since the stored cursor, and every record goes through one function that decides what it
//! may do.
//!
//! A record is **author-verified** when the holder's certificate is the record's author
//! (`by`, spec 21 FR-21.17): it is carried out like a live notice from the author, with every
//! rule of spec 21, and a deletion leaves a deletion marker whether or not the message is here
//! (FR-21.16). Every other record is **second-hand** (FR-21.19); how those mark or hide a
//! message is the next step of spec 21 (its phase B), so here they are counted and dropped.

use mumcord_store::{ServerId, SyncCursor, Tombstone};

use super::core::ChangesAsk;
use super::search::Asked;
use super::v2::wire::{Answer, ChangeRecord, ChangeWhat, Request};
use crate::chat::now_millis;
use crate::msgedit::receive::{Verdict, Who};
use crate::msgedit::wire::{Change, Notice};
use crate::p2p::ConsentPrompt;
use crate::session::{Engine, lock};

/// Requests for one holder and channel in a row; the rest waits for the next round.
const MAX_ROUNDS: usize = 10;

/// What [`Engine::history_apply_change`] did with a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Applied {
    /// Carried out (or remembered as a deletion marker for a message not here).
    Done,
    /// Author-verified but refused by the rules of spec 21, or nothing to do.
    Refused,
    /// From someone other than the author: not applied (spec 21 phase B).
    SecondHand,
}

impl Engine {
    /// Reads the changes list of `ask.holder` from the stored cursor and applies it. Runs in
    /// the background: the direct-connection question is never shown (FR-16.9).
    pub(crate) async fn history_fetch_changes(&self, server_id: ServerId, ask: ChangesAsk) {
        let mut dropped = 0usize;
        let mut applied = 0usize;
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
                    Applied::Refused | Applied::SecondHand => dropped += 1,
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
        tracing::debug!(applied, dropped, "history sync: changes list read");
    }

    /// The one function every received change record goes through (FR-16.50).
    pub(crate) fn history_apply_change(
        &self,
        server_id: ServerId,
        ask: &ChangesAsk,
        record: &ChangeRecord,
    ) -> Applied {
        if !record.by.eq_ignore_ascii_case(&ask.cert) {
            return Applied::SecondHand;
        }
        let change = match &record.what {
            ChangeWhat::Edit { body: Some(body) } => Change::Edit { body: body.clone() },
            // Without its text an edit cannot be carried out.
            ChangeWhat::Edit { body: None } => return Applied::Refused,
            ChangeWhat::Delete => Change::Delete,
        };
        let now = now_millis();
        let notice = Notice {
            change,
            channel: Some(ask.key.clone()),
            message: record.m,
            // Matched by reference and time as in FR-16.25, not by the age of a live notice.
            now,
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
        let verdict = self.carry_out_notice(server_id, &who, &notice, now);
        let carried = matches!(verdict, Verdict::Applied | Verdict::NotHeld);
        if carried && notice.change == Change::Delete {
            let tombstone = Tombstone {
                channel_key: ask.key.clone(),
                ref_key: record.m.k,
                sent_at: record.m.ts,
                deleted_at: record.at,
                quote_keys: record.qk.clone(),
                verified: true,
            };
            if let Err(e) = lock(&self.store_handle()).add_tombstone(server_id, &tombstone) {
                tracing::warn!(error = %e, "history sync: storing a deletion marker failed");
            }
        }
        if carried {
            Applied::Done
        } else {
            Applied::Refused
        }
    }
}
