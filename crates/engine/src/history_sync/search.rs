//! Message search (spec 16 section 4.5, section 5.2): the local search over the own index,
//! and the remote search of a channel on history bots, over the fast link when it is there
//! within 5 s, else on the slow carrier `mumcord.history2`.
//!
//! A query is personal data: it goes to history bots only, never to another person's client
//! (QA-16.24), and it is never logged here (counts and errors only, FR-16.36). Remote hits and
//! the context loaded for them are returned to the caller and never stored (FR-16.37).

use mumcord_store::{ServerId, UnixMillis};

use super::core::RequestError;
use super::core::slow::{SLOW_CHANGES, SLOW_GET, SLOW_HITS, SLOW_LIST, SlowFailure};
use super::v2::refkeys::store_ref_key;
use super::v2::search::{self, QueryError};
use super::v2::wire::{
    Answer, DenyReason, Dir, MAX_CHANGES, MAX_HITS, MAX_LIST, Message, MessageRef, REF_KEY_LEN,
    Request,
};
use super::{CtxEnv, FEATURE_V2, link, lock};
use crate::chat::{now_millis, sanitize_message_html, stored_conversation};
use crate::p2p::ConsentPrompt;
use crate::session::{ConversationRef, Engine, EngineError, EngineResult, ErrorKind, store_error};

/// History bots asked by one search (FR-16.34).
const MAX_SEARCH_HOLDERS: usize = 2;
/// Local hits per page.
const LOCAL_PAGE: u32 = 50;
/// Messages shown before and after a remote hit (spec 16 section 5.2).
const CONTEXT: u32 = 20;
/// The bot module that keeps history.
pub(super) const HISTORY_MODULE: &str = "history";

/// A history bot that a remote search asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHolder {
    pub session: u32,
    pub name: String,
}

/// A stored message that matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalSearchHit {
    /// The message id the chat list uses.
    pub message_id: String,
    pub sender_name: String,
    pub sender_cert_hash: Option<String>,
    pub sent_at: UnixMillis,
    /// Plain text around the first match (render as text).
    pub excerpt: String,
    /// Reference key (hex) for removing duplicates of remote hits; `None` for a body without
    /// text.
    pub ref_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalSearchPage {
    pub hits: Vec<LocalSearchHit>,
    /// Pass back to get the next page; `None` when there is none.
    pub next: Option<(UnixMillis, i64)>,
    /// The first build of the index is done; while it runs, older messages may be missing.
    pub index_complete: bool,
}

/// A hit a history bot returned: an excerpt, not a whole message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteSearchHit {
    pub ref_key: String,
    pub sent_at: UnixMillis,
    pub sender_name: String,
    pub sender_cert_hash: Option<String>,
    pub excerpt: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteSearchOutcome {
    Hits {
        hits: Vec<RemoteSearchHit>,
        more: bool,
    },
    /// The bot refused or sent something unusable.
    Refused,
    /// No answer in time (20 s fast, 60 s slow).
    Timeout,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteSearchResult {
    pub holder: SearchHolder,
    /// Answered on the slow carrier.
    pub slow: bool,
    pub outcome: RemoteSearchOutcome,
}

/// One message around a remote hit, sanitized, never stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextMessage {
    pub sender_name: String,
    pub sender_cert_hash: Option<String>,
    pub sent_at: UnixMillis,
    pub body: String,
    /// The hit itself.
    pub hit: bool,
}

/// How one v2 request ended.
pub(super) enum Asked {
    Answers { answers: Vec<Answer>, slow: bool },
    Failed { timeout: bool, slow: bool },
}

fn query_error(e: QueryError) -> EngineError {
    match e {
        QueryError::TooShort => EngineError::invalid("type at least 3 characters"),
        QueryError::TooLong => EngineError::invalid("at most 8 words and 128 bytes"),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn ref_key_of_hex(text: &str) -> Option<[u8; REF_KEY_LEN]> {
    if text.len() != 2 * REF_KEY_LEN {
        return None;
    }
    let mut key = [0u8; REF_KEY_LEN];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(key)
}

impl Engine {
    /// Searches the stored messages of a conversation (channel or private chat) on this
    /// device, newest first (FR-16.32). `before` is the `next` of the page before.
    pub fn history_search_local(
        &self,
        server_id: ServerId,
        conversation: ConversationRef,
        query: &str,
        before: Option<(UnixMillis, i64)>,
    ) -> EngineResult<LocalSearchPage> {
        let terms = search::terms(query).map_err(query_error)?;
        let ctx = self.session_ctx_for(server_id)?;
        let Some(stored) = stored_conversation(&ctx, &conversation)? else {
            return Ok(LocalSearchPage {
                hits: Vec::new(),
                next: None,
                index_complete: true,
            });
        };
        let part = match &stored {
            mumcord_store::Conversation::Channel(key) => key.clone(),
            mumcord_store::Conversation::Private(_) => mumcord_store::PRIVATE_REF_PART.to_owned(),
        };
        let store = ctx.store();
        let page = store
            .search_messages(ctx.server_id, &stored, &terms, before, LOCAL_PAGE)
            .map_err(store_error)?;
        let index_complete = store.search_index_complete();
        drop(store);
        tracing::debug!(count = page.hits.len(), "local message search");
        Ok(LocalSearchPage {
            hits: page
                .hits
                .into_iter()
                .map(|hit| {
                    let m = hit.message;
                    LocalSearchHit {
                        ref_key: hex(&store_ref_key(
                            &part,
                            &m.sender_name,
                            m.sender_cert_hash.as_deref(),
                            &m.body,
                        )),
                        message_id: m.id.to_string(),
                        sender_name: m.sender_name,
                        sender_cert_hash: m.sender_cert_hash,
                        sent_at: m.sent_at,
                        excerpt: search::excerpt(&hit.text, &terms),
                    }
                })
                .collect(),
            next: page.next,
            index_complete,
        })
    }

    /// The history bots a search of `channel_id` would ask (FR-16.34): bots with the history
    /// module that speak v2, at most 2. Empty when the own user may not read the channel from
    /// others.
    pub fn history_search_holders(
        &self,
        server_id: ServerId,
        channel_id: u32,
    ) -> EngineResult<Vec<SearchHolder>> {
        let ctx = self.session_ctx_for(server_id)?;
        let mut holders = Vec::new();
        // The history state is let go before the peers are read: elsewhere the peers are read
        // while the history state is held.
        let others = {
            let mut state = lock(self.history_sync_state());
            let Some(core) = state.get_mut(&server_id).and_then(|c| c.core.as_mut()) else {
                return Ok(holders);
            };
            if core.may_read(&CtxEnv(&ctx, None), channel_id).is_err() {
                return Ok(holders);
            }
            core.others()
        };
        let peers = lock(self.mumcord_state());
        let Some(peers) = peers.get(&server_id) else {
            return Ok(holders);
        };
        for (session, name) in others {
            let v2 = peers
                .features(session)
                .is_some_and(|f| f.iter().any(|x| x == FEATURE_V2));
            let history_bot = peers
                .bot(session)
                .is_some_and(|b| b.modules.iter().any(|m| m == HISTORY_MODULE));
            if v2 && history_bot {
                holders.push(SearchHolder { session, name });
            }
            if holders.len() == MAX_SEARCH_HOLDERS {
                break;
            }
        }
        Ok(holders)
    }

    /// Searches `channel_id` on the history bots of [`Engine::history_search_holders`]
    /// (FR-16.33 … 16.35), all at once. Never stored, never logged.
    pub async fn history_search_remote(
        &self,
        server_id: ServerId,
        channel_id: u32,
        query: &str,
        before: Option<UnixMillis>,
    ) -> EngineResult<Vec<RemoteSearchResult>> {
        let terms = search::terms(query).map_err(query_error)?;
        self.may_read_channel(server_id, channel_id)?;
        let holders = self.history_search_holders(server_id, channel_id)?;
        let asks = holders.into_iter().map(|holder| {
            let query = search::query(&terms);
            async move {
                let request = |limit: usize| Request::Search {
                    channel: channel_id,
                    query: query.clone(),
                    before,
                    limit: u32::try_from(limit).unwrap_or(u32::MAX),
                };
                let asked = self
                    .history_v2_ask(
                        server_id,
                        holder.session,
                        channel_id,
                        request,
                        ConsentPrompt::Allowed,
                    )
                    .await;
                let (slow, outcome) = match asked {
                    Asked::Failed { timeout, slow } => (
                        slow,
                        if timeout {
                            RemoteSearchOutcome::Timeout
                        } else {
                            RemoteSearchOutcome::Refused
                        },
                    ),
                    Asked::Answers { answers, slow } => (
                        slow,
                        self.without_deleted(server_id, channel_id, hits_of(answers, slow)),
                    ),
                };
                if let RemoteSearchOutcome::Hits { hits, .. } = &outcome {
                    tracing::debug!(count = hits.len(), slow, "remote message search answered");
                }
                RemoteSearchResult {
                    holder,
                    slow,
                    outcome,
                }
            }
        });
        Ok(futures_util::future::join_all(asks).await)
    }

    /// The messages around a remote hit from the bot `holder`: up to 20 before and 20 after,
    /// loaded with `list` and `get` (FR-16.30), sanitized and returned, never stored.
    pub async fn history_search_context(
        &self,
        server_id: ServerId,
        channel_id: u32,
        holder: u32,
        ref_key: &str,
        sent_at: UnixMillis,
    ) -> EngineResult<Vec<ContextMessage>> {
        let key = ref_key_of_hex(ref_key).ok_or_else(|| EngineError::invalid("bad reference"))?;
        self.may_read_channel(server_id, channel_id)?;
        let bots = self.history_search_holders(server_id, channel_id)?;
        if !bots.iter().any(|b| b.session == holder) {
            return Err(EngineError::new(ErrorKind::NotFound, "no such history bot"));
        }
        let list = |dir: Dir| {
            move |limit: usize| Request::List {
                channel: channel_id,
                before: match dir {
                    Dir::Back => sent_at.saturating_add(1),
                    Dir::Fwd => i64::MAX,
                },
                after: (dir == Dir::Fwd).then(|| sent_at.saturating_add(1)),
                limit: match dir {
                    Dir::Back => CONTEXT + 1,
                    Dir::Fwd => CONTEXT,
                }
                .min(u32::try_from(limit).unwrap_or(u32::MAX)),
                dir,
            }
        };
        let mut refs: Vec<MessageRef> = Vec::new();
        let mut slow = false;
        for dir in [Dir::Back, Dir::Fwd] {
            match self
                .history_v2_ask(
                    server_id,
                    holder,
                    channel_id,
                    list(dir),
                    ConsentPrompt::Allowed,
                )
                .await
            {
                Asked::Answers { answers, slow: s } => {
                    slow |= s;
                    for answer in answers {
                        match answer {
                            Answer::Refs { refs: listed, .. } => refs.extend(listed),
                            _ => return Err(refused()),
                        }
                    }
                }
                Asked::Failed { .. } => return Err(refused()),
            }
        }
        refs.sort_by_key(|r| r.ts);
        refs.dedup();
        let mut messages: Vec<Message> = Vec::new();
        let chunk = if slow { SLOW_GET } else { MAX_LIST };
        for wanted in refs.chunks(chunk) {
            let wanted = wanted.to_vec();
            let get = move |_: usize| Request::Get {
                channel: channel_id,
                refs: wanted.clone(),
            };
            match self
                .history_v2_ask(server_id, holder, channel_id, get, ConsentPrompt::Allowed)
                .await
            {
                Asked::Answers { answers, .. } => {
                    for answer in answers {
                        match answer {
                            Answer::Msgs { messages: got } => messages.extend(got),
                            _ => return Err(refused()),
                        }
                    }
                }
                Asked::Failed { .. } => return Err(refused()),
            }
        }
        messages.sort_by_key(|m| m.ts);
        let key_part = self
            .session_ctx_for(server_id)?
            .channel_path(channel_id)
            .map(|p| crate::session::convert::join_path(&p))
            .unwrap_or_default();
        Ok(messages
            .into_iter()
            .map(|m| {
                let hit = (m.ts - sent_at).abs() <= super::SKEW_MS
                    && store_ref_key(&key_part, &m.n, m.h.as_deref(), &m.b) == key;
                ContextMessage {
                    body: sanitize_message_html(&m.b),
                    sender_name: m.n,
                    sender_cert_hash: m.h,
                    sent_at: m.ts,
                    hit,
                }
            })
            .collect())
    }

    /// Hits of messages deleted here are not shown (spec 21 FR-21.42).
    fn without_deleted(
        &self,
        server_id: ServerId,
        channel_id: u32,
        outcome: RemoteSearchOutcome,
    ) -> RemoteSearchOutcome {
        let RemoteSearchOutcome::Hits { mut hits, more } = outcome else {
            return outcome;
        };
        let Some(key) = self
            .session_ctx_for(server_id)
            .ok()
            .and_then(|ctx| ctx.channel_path(channel_id))
            .map(|p| crate::session::convert::join_path(&p))
        else {
            return RemoteSearchOutcome::Hits { hits, more };
        };
        let handle = self.store_handle();
        let store = lock(&handle);
        hits.retain(|hit| {
            ref_key_of_hex(&hit.ref_key).is_none_or(|k| {
                !store
                    .is_tombstoned(server_id, &key, &k, hit.sent_at)
                    .unwrap_or(false)
            })
        });
        RemoteSearchOutcome::Hits { hits, more }
    }

    fn may_read_channel(&self, server_id: ServerId, channel_id: u32) -> EngineResult<()> {
        let ctx = self.session_ctx_for(server_id)?;
        let mut state = lock(self.history_sync_state());
        let core = state
            .get_mut(&server_id)
            .and_then(|c| c.core.as_mut())
            .ok_or_else(|| {
                EngineError::new(
                    ErrorKind::ServerTooOld,
                    "history sync needs a Mumble 1.4+ server",
                )
            })?;
        core.may_read(&CtxEnv(&ctx, None), channel_id)
            .map_err(|e| match e {
                RequestError::NotLive => EngineError::new(
                    ErrorKind::NotFound,
                    "channel is neither joined nor followed",
                ),
                RequestError::Locked => EngineError::new(
                    ErrorKind::PermissionDenied,
                    "the history of a locked channel is shared only with people inside it",
                ),
            })
    }

    /// One v2 request to `holder`: over the fast link if it comes up within 5 s (`prompt`
    /// says whether the consent question may be asked, FR-16.9), else on the slow carrier.
    /// The request is cut to the limits of its carrier. Never switches carrier once sent.
    pub(super) async fn history_v2_ask(
        &self,
        server_id: ServerId,
        holder: u32,
        channel: u32,
        request: impl Fn(usize) -> Request,
        prompt: ConsentPrompt,
    ) -> Asked {
        let fast_request = clamp_fast(request(usize::MAX));
        if let Some(outcome) =
            link::request(self, server_id, holder, channel, &fast_request, prompt).await
        {
            return match outcome {
                Ok(answers) => Asked::Answers {
                    answers,
                    slow: false,
                },
                Err(()) => Asked::Failed {
                    timeout: false,
                    slow: false,
                },
            };
        }
        let slow_request = clamp_slow(request(usize::MAX));
        let now = now_millis();
        let receiver = {
            let mut state = lock(self.history_sync_state());
            state
                .get_mut(&server_id)
                .and_then(|c| c.core.as_mut())
                .and_then(|core| core.slow_ask(holder, channel, &slow_request, now))
        };
        let Some(receiver) = receiver else {
            return Asked::Failed {
                timeout: false,
                slow: true,
            };
        };
        match receiver.await {
            Ok(Ok(answer)) => Asked::Answers {
                answers: vec![answer],
                slow: true,
            },
            Ok(Err(SlowFailure::Timeout)) => Asked::Failed {
                timeout: true,
                slow: true,
            },
            Ok(Err(SlowFailure::Gone)) | Err(_) => Asked::Failed {
                timeout: false,
                slow: true,
            },
        }
    }
}

fn refused() -> EngineError {
    EngineError::new(ErrorKind::NotFound, "the history bot did not answer")
}

/// The limits of the fast link (FR-16.43).
fn clamp_fast(request: Request) -> Request {
    clamp(request, MAX_HITS, MAX_LIST)
}

/// The limits of the slow carrier (FR-16.46).
fn clamp_slow(request: Request) -> Request {
    clamp(request, SLOW_HITS, SLOW_LIST)
}

fn clamp(request: Request, hits: usize, list: usize) -> Request {
    let changes = if hits == MAX_HITS {
        MAX_CHANGES
    } else {
        SLOW_CHANGES
    };
    let cap = |limit: u32, max: usize| limit.min(u32::try_from(max).unwrap_or(u32::MAX));
    match request {
        Request::Search {
            channel,
            query,
            before,
            limit,
        } => Request::Search {
            channel,
            query,
            before,
            limit: cap(limit, hits),
        },
        Request::List {
            channel,
            before,
            after,
            limit,
            dir,
        } => Request::List {
            channel,
            before,
            after,
            limit: cap(limit, list),
            dir,
        },
        Request::Changes {
            channel,
            since,
            limit,
        } => Request::Changes {
            channel,
            since,
            limit: cap(limit, changes),
        },
        other => other,
    }
}

/// The hits of a search answer, newest first, within the carrier's limit.
fn hits_of(answers: Vec<Answer>, slow: bool) -> RemoteSearchOutcome {
    let max = if slow { SLOW_HITS } else { MAX_HITS };
    let mut hits = Vec::new();
    let mut more = false;
    for answer in answers {
        match answer {
            Answer::Hits { more: m, hits: got } => {
                more |= m;
                hits.extend(got);
            }
            Answer::Deny { why } => {
                if why != DenyReason::Unsupported {
                    tracing::debug!(?why, "a history bot refused a search");
                }
                return RemoteSearchOutcome::Refused;
            }
            _ => return RemoteSearchOutcome::Refused,
        }
    }
    if hits.len() > max {
        return RemoteSearchOutcome::Refused;
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.m.ts));
    RemoteSearchOutcome::Hits {
        hits: hits
            .into_iter()
            .map(|h| RemoteSearchHit {
                ref_key: hex(&h.m.k),
                sent_at: h.m.ts,
                sender_name: h.n,
                sender_cert_hash: h.h,
                excerpt: h.s,
            })
            .collect(),
        more,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history_sync::v2::wire::Hit;

    fn hit(ts: i64) -> Hit {
        Hit {
            m: MessageRef { k: [1; 16], ts },
            n: "bot".into(),
            h: None,
            s: "pizza".into(),
        }
    }

    #[test]
    fn hits_come_newest_first_and_a_deny_is_a_refusal() {
        let answers = vec![Answer::Hits {
            more: true,
            hits: vec![hit(1), hit(3), hit(2)],
        }];
        let RemoteSearchOutcome::Hits { hits, more } = hits_of(answers, false) else {
            panic!("hits expected");
        };
        assert!(more);
        assert_eq!(
            hits.iter().map(|h| h.sent_at).collect::<Vec<_>>(),
            [3, 2, 1]
        );
        assert_eq!(
            hits_of(
                vec![Answer::Deny {
                    why: DenyReason::NotAllowed
                }],
                false
            ),
            RemoteSearchOutcome::Refused
        );
    }

    #[test]
    fn more_hits_than_the_slow_carrier_allows_are_refused() {
        let answers = vec![Answer::Hits {
            more: false,
            hits: (0..=SLOW_HITS as i64).map(hit).collect(),
        }];
        assert_eq!(hits_of(answers, true), RemoteSearchOutcome::Refused);
    }

    #[test]
    fn requests_are_cut_to_the_limits_of_their_carrier() {
        let search = Request::Search {
            channel: 1,
            query: "pizza".into(),
            before: None,
            limit: 1000,
        };
        assert!(matches!(
            clamp_slow(search.clone()),
            Request::Search { limit: 20, .. }
        ));
        assert!(matches!(
            clamp_fast(search),
            Request::Search { limit: 50, .. }
        ));
    }

    #[test]
    fn a_reference_key_round_trips_through_hex() {
        let key = [0xab; REF_KEY_LEN];
        assert_eq!(ref_key_of_hex(&hex(&key)), Some(key));
        assert_eq!(ref_key_of_hex("zz"), None);
    }
}
