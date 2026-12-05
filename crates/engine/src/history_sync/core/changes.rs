//! The changes list on the holder side (spec 16 FR-16.31, FR-16.42, FR-16.48, amended by
//! spec 21): the own change log of a channel, read from the requester's cursor, on both
//! carriers. Who may ask follows the rules of `list`; deletion records carry no text and are
//! listed whatever the 7-day limit, edit records outside it without their body. Reaction
//! records go only to requesters that announced `react`, and only for messages inside the
//! range the requester may read (spec 27 FR-27.55).

use mumcord_store::{ChangeKind, UnixMillis};

use super::{Core, Env};
use crate::history_sync::v2::wire::{
    Answer, ChangeRecord, ChangeWhat, DenyReason, MAX_QUOTE_KEYS, MessageRef,
};

impl Core {
    /// The answer to a `changes` request of `requester` for `channel`, within `budget` bytes
    /// of the encoded answer (its frame on the fast link, the 64 KiB of the slow carrier).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn serve_changes(
        &self,
        env: &impl Env,
        requester: u32,
        channel: u32,
        since: Option<(u64, u64)>,
        limit: u32,
        budget: usize,
        now: UnixMillis,
    ) -> Answer {
        let Some((key, from, to)) = self.answer_range(env, requester, channel, 0, i64::MAX, now)
        else {
            return Answer::Deny {
                why: self.fast_refusal(env, requester, channel),
            };
        };
        // A locked channel needs the password proof of a `list` moments before; a request for
        // changes alone never opens it.
        if !self.fast_proven(env, requester, channel, now) {
            return Answer::Deny {
                why: DenyReason::Locked,
            };
        }
        let reactions = env.reacts(requester);
        let store = env.store();
        let listed = store.change_log_epoch().and_then(|epoch| {
            let known = since.filter(|(e, _)| *e == epoch);
            let start = known.map_or(1, |(_, seq)| seq.max(1));
            store
                .changes_from(env.server_id(), &key, start, limit, reactions)
                .map(|(records, more)| {
                    (
                        epoch,
                        start,
                        since.is_some() && known.is_none(),
                        records,
                        more,
                    )
                })
        });
        let (epoch, start, reset, records, mut more) = match listed {
            Ok(listed) => listed,
            Err(e) => {
                tracing::warn!(error = %e, "history sync: reading the change log failed");
                return Answer::Deny {
                    why: DenyReason::Busy,
                };
            }
        };
        // Every byte of a body may be escaped once; the rest of a record is small.
        let mut used = 256;
        let mut next = start;
        let mut listed = Vec::new();
        for r in records {
            let readable = r.sent_at >= from && r.sent_at < to;
            let what = match r.kind {
                // Outside what the requester may read, an edit goes without its text.
                ChangeKind::Edit { body } => ChangeWhat::Edit {
                    body: readable.then_some(body),
                },
                ChangeKind::Delete => ChangeWhat::Delete,
                // A reaction says something about a person, so it follows its message's
                // visibility (FR-27.55): the record is left out, the cursor moves past it.
                ChangeKind::React { .. } if !readable => {
                    next = r.seq + 1;
                    continue;
                }
                ChangeKind::React { emoji, added } => ChangeWhat::React { emoji, on: added },
            };
            used += 512
                + match &what {
                    ChangeWhat::Edit { body: Some(body) } => 2 * body.len(),
                    _ => 0,
                };
            if used > budget {
                more = true;
                break;
            }
            next = r.seq + 1;
            listed.push(ChangeRecord {
                q: r.seq,
                rev: match what {
                    ChangeWhat::React { .. } => 0,
                    _ => r.rev.max(1),
                },
                what,
                m: MessageRef {
                    k: r.ref_key,
                    ts: r.sent_at,
                },
                at: r.at,
                by: r.by_cert,
                qk: r.quote_keys.into_iter().take(MAX_QUOTE_KEYS).collect(),
            });
        }
        tracing::debug!(count = listed.len(), "history sync: sending changes");
        Answer::Changes {
            epoch,
            next,
            more,
            reset,
            records: listed,
        }
    }
}
