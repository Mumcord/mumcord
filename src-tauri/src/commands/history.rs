//! Local chat history (FR-1.32, FR-1.33).

use mumcord_engine::Engine;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use super::chat::{ChatMessage, rfc3339};
use super::types::{ApiResult, ChannelId, Conversation, ServerId, to_engine_server_id};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HistoryScope {
    #[serde(rename_all = "camelCase")]
    Conversation {
        server_id: ServerId,
        conversation: Conversation,
    },
    #[serde(rename_all = "camelCase")]
    Server {
        server_id: ServerId,
    },
    All,
}

/// Stored messages of a conversation on the connected server, oldest first.
/// `before` is a message id to page backwards from; `null` loads the newest.
#[tauri::command]
pub fn history_load(
    engine: State<'_, Engine>,
    server_id: ServerId,
    conversation: Conversation,
    before: Option<String>,
    limit: u32,
) -> ApiResult<Vec<ChatMessage>> {
    Ok(engine
        .history_load(
            to_engine_server_id(server_id),
            conversation.into(),
            before.as_deref(),
            limit,
        )?
        .into_iter()
        .map(Into::into)
        .collect())
}

#[tauri::command]
pub fn history_clear(engine: State<'_, Engine>, scope: HistoryScope) -> ApiResult<()> {
    Ok(engine.history_clear(scope.into())?)
}

/// When the user last cleared the history of a channel (RFC 3339), for channel info (issue
/// #170); `null` if never.
#[tauri::command]
pub fn history_cleared_at(
    engine: State<'_, Engine>,
    server_id: ServerId,
    channel_id: ChannelId,
) -> ApiResult<Option<String>> {
    let conversation = Conversation::Channel { channel_id };
    Ok(engine
        .history_cleared_at(to_engine_server_id(server_id), &conversation.into())?
        .map(rfc3339))
}

impl From<HistoryScope> for mumcord_engine::HistoryScope {
    fn from(scope: HistoryScope) -> Self {
        match scope {
            HistoryScope::Conversation {
                server_id,
                conversation,
            } => Self::Conversation {
                server_id: to_engine_server_id(server_id),
                conversation: conversation.into(),
            },
            HistoryScope::Server { server_id } => Self::Server(to_engine_server_id(server_id)),
            HistoryScope::All => Self::All,
        }
    }
}

/// "Save history" switch per server (default on).
#[tauri::command]
pub fn history_set_saving(
    engine: State<'_, Engine>,
    server_id: ServerId,
    enabled: bool,
) -> ApiResult<()> {
    Ok(engine.set_save_history(to_engine_server_id(server_id), enabled)?)
}

/// Messages from another Mumcord user's history were added to a channel (FR-1.60), sorted
/// by `sentAt` (ties by hash), each with `syncedFrom` set. Insert them at their time position
/// and keep the reading position (FR-1.60b).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct HistorySynced {
    pub server_id: ServerId,
    pub channel_id: ChannelId,
    pub messages: Vec<ChatMessage>,
}

/// How a channel's history sync ended (spec 16, section 5.1).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum HistorySyncEnd {
    /// Holders have older messages still: "Load earlier messages" brings the next page.
    More,
    /// Nobody who is connected offers anything older.
    Exhausted,
    /// The automatic history deletion of this device keeps nothing older (`limitDays`).
    OwnLimit,
    /// The history bot `limitHolder` shares nothing older on this server and nobody else
    /// has more (its read-back limit, spec 16 FR-16.40).
    HolderLimit,
    /// Every holder refused or dropped out, or the page stayed incomplete.
    Failed,
}

impl From<&mumcord_engine::HistorySyncEnd> for HistorySyncEnd {
    fn from(end: &mumcord_engine::HistorySyncEnd) -> Self {
        match end {
            mumcord_engine::HistorySyncEnd::More => Self::More,
            mumcord_engine::HistorySyncEnd::Exhausted => Self::Exhausted,
            mumcord_engine::HistorySyncEnd::OwnLimit { .. } => Self::OwnLimit,
            mumcord_engine::HistorySyncEnd::HolderLimit { .. } => Self::HolderLimit,
            mumcord_engine::HistorySyncEnd::Failed => Self::Failed,
        }
    }
}

/// A channel's history sync is running (`added` messages so far; `holder` names the person
/// asked first once known) or ended with `added` new messages and `end`. An end
/// `more` also arrives without a sync when someone connected who may hold older messages.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct HistorySyncStatus {
    pub server_id: ServerId,
    pub channel_id: ChannelId,
    pub running: bool,
    pub added: u32,
    pub holder: Option<String>,
    /// The named holder is asked over a peer-to-peer link, not the slow path through the
    /// server (spec 16, section 5.1).
    pub fast: bool,
    pub end: Option<HistorySyncEnd>,
    /// With the end `ownLimit`: the days the automatic history deletion keeps.
    pub limit_days: Option<u32>,
    /// With the end `holderLimit`: the name of the history bot whose limit was reached.
    pub limit_holder: Option<String>,
}

/// Why a referenced image of a synced message is still a placeholder (FR-1.60f).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum HistoryImageState {
    /// Could not be loaded from the holder; retried on the next sync.
    Unavailable,
    /// "Load full-size images from others" is off: offer a manual load.
    Manual,
}

impl From<mumcord_engine::HistoryImageState> for HistoryImageState {
    fn from(state: mumcord_engine::HistoryImageState) -> Self {
        match state {
            mumcord_engine::HistoryImageState::Unavailable => Self::Unavailable,
            mumcord_engine::HistoryImageState::Manual => Self::Manual,
        }
    }
}

/// The placeholder of a referenced image in synced messages (`data-mumcord-image` equal to
/// `reference`) needs a hint. A loaded image arrives as an updated message in `historySynced`
/// (same id) instead.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct HistoryImageStatus {
    pub server_id: ServerId,
    pub reference: String,
    pub state: HistoryImageState,
}

/// "Load image" on the placeholder of a synced message (FR-1.60f): fetches the referenced
/// image from the person whose history it came from, also while "Load full-size images from
/// others" is off. `notFound` when nobody offers it any more. The outcome arrives as
/// `historySynced` (updated message) or `historyImageStatus`.
#[tauri::command]
pub fn history_image_load(
    engine: State<'_, Engine>,
    server_id: ServerId,
    reference: String,
) -> ApiResult<()> {
    Ok(engine.history_image_load(to_engine_server_id(server_id), &reference)?)
}

/// "Load earlier messages" (FR-1.60, spec 16 FR-16.16): asks other Mumcord users and history
/// bots for the next page of the channel's messages from before the user started receiving it
/// live; every call continues below the page before. The channel must be the own or a followed
/// one (`notFound` otherwise); `serverTooOld` on servers that cannot forward plugin data.
/// Progress arrives as `historySyncStatus`, messages as `historySynced`.
#[tauri::command]
pub fn history_sync_request(
    engine: State<'_, Engine>,
    server_id: ServerId,
    channel_id: ChannelId,
) -> ApiResult<()> {
    Ok(engine.history_sync_request(to_engine_server_id(server_id), channel_id, None)?)
}

/// A stored message that matches a search (spec 16 section 5.2).
#[derive(Serialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct LocalSearchHit {
    /// The id the chat list uses, for scrolling to the message.
    pub message_id: String,
    pub sender_name: String,
    pub sender_cert_hash: Option<String>,
    /// RFC 3339.
    pub sent_at: String,
    /// Plain text around the first match; render as text, never as HTML.
    pub excerpt: String,
    /// Reference key (hex) for removing remote duplicates.
    pub ref_key: String,
}

/// Where the next page of local hits starts.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchCursor {
    /// Unix ms; f64 so it fits a JavaScript number exactly.
    pub sent_at: f64,
    pub id: f64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct LocalSearchPage {
    pub hits: Vec<LocalSearchHit>,
    pub next: Option<SearchCursor>,
    /// `false` while the search index of older messages is still being built.
    pub index_complete: bool,
}

/// A history bot a remote search asks.
#[derive(Serialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchHolder {
    pub session: u32,
    pub name: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSearchHit {
    pub ref_key: String,
    /// RFC 3339.
    pub sent_at: String,
    /// Unix ms, to load the context and to page.
    pub sent_at_ms: f64,
    pub sender_name: String,
    pub sender_cert_hash: Option<String>,
    /// Plain text; render as text.
    pub excerpt: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RemoteSearchOutcome {
    Hits {
        hits: Vec<RemoteSearchHit>,
        more: bool,
    },
    Refused,
    Timeout,
}

#[derive(Serialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSearchResult {
    pub holder: SearchHolder,
    /// Answered over plugin data (slower).
    pub slow: bool,
    pub outcome: RemoteSearchOutcome,
}

/// A message around a remote hit: sanitized HTML, shown read-only, never stored.
#[derive(Serialize, Clone, Debug, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchContextMessage {
    pub sender_name: String,
    pub sender_cert_hash: Option<String>,
    /// RFC 3339.
    pub sent_at: String,
    pub body: String,
    pub hit: bool,
}

impl From<mumcord_engine::history_sync::search::SearchHolder> for SearchHolder {
    fn from(h: mumcord_engine::history_sync::search::SearchHolder) -> Self {
        Self {
            session: h.session,
            name: h.name,
        }
    }
}

/// Searches a conversation on this device, newest first (spec 16 FR-16.32). Words shorter
/// than 3 characters are left out; `invalid` when none is left or the query is longer than 8
/// words or 128 bytes. `before` is the `next` of the page before.
#[tauri::command]
pub fn history_search_local(
    engine: State<'_, Engine>,
    server_id: ServerId,
    conversation: Conversation,
    query: String,
    before: Option<SearchCursor>,
) -> ApiResult<LocalSearchPage> {
    Ok(engine
        .history_search_local(
            to_engine_server_id(server_id),
            conversation.into(),
            &query,
            before.map(|c| (c.sent_at as i64, c.id as i64)),
        )?
        .into())
}

impl From<mumcord_engine::history_sync::search::LocalSearchPage> for LocalSearchPage {
    fn from(page: mumcord_engine::history_sync::search::LocalSearchPage) -> Self {
        Self {
            hits: page
                .hits
                .into_iter()
                .map(|h| LocalSearchHit {
                    message_id: h.message_id,
                    sender_name: h.sender_name,
                    sender_cert_hash: h.sender_cert_hash,
                    sent_at: rfc3339(h.sent_at),
                    excerpt: h.excerpt,
                    ref_key: h.ref_key,
                })
                .collect(),
            next: page.next.map(|(sent_at, id)| SearchCursor {
                sent_at: sent_at as f64,
                id: id as f64,
            }),
            index_complete: page.index_complete,
        }
    }
}

/// The history bots a remote search of the channel would ask (at most 2); empty when there is
/// none or the channel's history cannot be read from others.
#[tauri::command]
pub fn history_search_holders(
    engine: State<'_, Engine>,
    server_id: ServerId,
    channel_id: ChannelId,
) -> ApiResult<Vec<SearchHolder>> {
    Ok(engine
        .history_search_holders(to_engine_server_id(server_id), channel_id)?
        .into_iter()
        .map(Into::into)
        .collect())
}

/// Searches the channel on the history bots (spec 16 FR-16.33 … 16.35); one result per bot.
/// The query never goes to other people's clients. Hits are never stored.
#[tauri::command]
pub async fn history_search_remote(
    engine: State<'_, Engine>,
    server_id: ServerId,
    channel_id: ChannelId,
    query: String,
    before_ms: Option<f64>,
) -> ApiResult<Vec<RemoteSearchResult>> {
    let results = engine
        .history_search_remote(
            to_engine_server_id(server_id),
            channel_id,
            &query,
            before_ms.map(|ms| ms as i64),
        )
        .await?;
    Ok(results.into_iter().map(Into::into).collect())
}

impl From<mumcord_engine::history_sync::search::RemoteSearchResult> for RemoteSearchResult {
    fn from(r: mumcord_engine::history_sync::search::RemoteSearchResult) -> Self {
        use mumcord_engine::history_sync::search::RemoteSearchOutcome as Outcome;
        Self {
            holder: r.holder.into(),
            slow: r.slow,
            outcome: match r.outcome {
                Outcome::Hits { hits, more } => RemoteSearchOutcome::Hits {
                    hits: hits
                        .into_iter()
                        .map(|h| RemoteSearchHit {
                            ref_key: h.ref_key,
                            sent_at: rfc3339(h.sent_at),
                            sent_at_ms: h.sent_at as f64,
                            sender_name: h.sender_name,
                            sender_cert_hash: h.sender_cert_hash,
                            excerpt: h.excerpt,
                        })
                        .collect(),
                    more,
                },
                Outcome::Refused => RemoteSearchOutcome::Refused,
                Outcome::Timeout => RemoteSearchOutcome::Timeout,
            },
        }
    }
}

/// Up to 20 messages before and after a remote hit, from the bot that returned it (spec 16
/// FR-16.30); shown read-only in the search panel and never stored.
#[tauri::command]
pub async fn history_search_context(
    engine: State<'_, Engine>,
    server_id: ServerId,
    channel_id: ChannelId,
    holder: u32,
    ref_key: String,
    sent_at_ms: f64,
) -> ApiResult<Vec<SearchContextMessage>> {
    Ok(engine
        .history_search_context(
            to_engine_server_id(server_id),
            channel_id,
            holder,
            &ref_key,
            sent_at_ms as i64,
        )
        .await?
        .into_iter()
        .map(Into::into)
        .collect())
}

impl From<mumcord_engine::history_sync::search::ContextMessage> for SearchContextMessage {
    fn from(m: mumcord_engine::history_sync::search::ContextMessage) -> Self {
        Self {
            sender_name: m.sender_name,
            sender_cert_hash: m.sender_cert_hash,
            sent_at: rfc3339(m.sent_at),
            body: m.body,
            hit: m.hit,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::types::ErrorCode;
    use crate::test_support::TestApp;
    use mumcord_engine::history_sync::search as engine;

    fn channel() -> Conversation {
        Conversation::Channel { channel_id: 3 }
    }

    #[test]
    fn reading_and_searching_history_needs_a_connection_to_the_server() {
        let t = TestApp::new();
        let codes = [
            history_load(t.engine(), 1, channel(), None, 50)
                .expect_err("load")
                .code,
            history_cleared_at(t.engine(), 1, 3)
                .expect_err("cleared at")
                .code,
            history_search_local(t.engine(), 1, channel(), "hello world".into(), None)
                .expect_err("local search")
                .code,
            history_search_holders(t.engine(), 1, 3)
                .expect_err("holders")
                .code,
            t.block_on(history_search_remote(
                t.engine(),
                1,
                3,
                "hello".into(),
                None,
            ))
            .expect_err("remote search")
            .code,
            history_sync_request(t.engine(), 1, 3)
                .expect_err("sync")
                .code,
        ];
        assert!(
            codes.iter().all(|c| *c == ErrorCode::NotConnected),
            "{codes:?}"
        );
    }

    #[test]
    fn a_malformed_reference_is_refused_before_anything_is_asked() {
        let t = TestApp::new();
        let context = t
            .block_on(history_search_context(
                t.engine(),
                1,
                3,
                9,
                "not hex".into(),
                0.0,
            ))
            .expect_err("context");
        assert_eq!(context.code, ErrorCode::InvalidInput);
        let image = history_image_load(t.engine(), 1, "ref".into()).expect_err("image");
        assert_eq!(image.code, ErrorCode::InvalidInput);
    }

    #[test]
    fn a_search_without_a_usable_word_is_invalid() {
        let t = TestApp::new();
        let refused = history_search_local(t.engine(), 1, channel(), "a b".into(), None)
            .expect_err("too short");
        assert_eq!(refused.code, ErrorCode::InvalidInput);
    }

    #[test]
    fn history_is_cleared_and_saving_switched_without_a_connection() {
        let t = TestApp::new();
        history_clear(t.engine(), HistoryScope::All).expect("clear all");
        let server = t
            .block_on(super::super::servers::server_add(
                t.engine(),
                super::super::servers::ServerInput {
                    label: "Home".into(),
                    address: "voice.example.org".into(),
                    port: 64738,
                    username: "Anna".into(),
                    password: super::super::servers::PasswordUpdate::Keep,
                },
            ))
            .expect("server");
        history_clear(
            t.engine(),
            HistoryScope::Server {
                server_id: server.id,
            },
        )
        .expect("clear server");
        history_set_saving(t.engine(), server.id, false).expect("saving off");
        history_clear(
            t.engine(),
            HistoryScope::Conversation {
                server_id: server.id,
                conversation: Conversation::Private {
                    cert_hash: "aa".into(),
                },
            },
        )
        .expect("clear a private chat");
        let unknown = history_set_saving(t.engine(), 99, false).expect_err("unknown server");
        assert_eq!(unknown.code, ErrorCode::NotFound);
    }

    #[test]
    fn every_scope_reaches_the_engine() {
        assert_eq!(
            mumcord_engine::HistoryScope::from(HistoryScope::All),
            mumcord_engine::HistoryScope::All
        );
        assert_eq!(
            mumcord_engine::HistoryScope::from(HistoryScope::Server { server_id: 4 }),
            mumcord_engine::HistoryScope::Server(4)
        );
        assert!(matches!(
            mumcord_engine::HistoryScope::from(HistoryScope::Conversation {
                server_id: 4,
                conversation: channel(),
            }),
            mumcord_engine::HistoryScope::Conversation { server_id: 4, .. }
        ));
    }

    #[test]
    fn sync_ends_and_image_states_keep_their_meaning() {
        use mumcord_engine::HistorySyncEnd as End;
        let ends: Vec<HistorySyncEnd> = [
            End::More,
            End::Exhausted,
            End::OwnLimit { days: 30 },
            End::HolderLimit {
                holder: "Archivist".into(),
            },
            End::Failed,
        ]
        .iter()
        .map(Into::into)
        .collect();
        assert_eq!(
            ends,
            [
                HistorySyncEnd::More,
                HistorySyncEnd::Exhausted,
                HistorySyncEnd::OwnLimit,
                HistorySyncEnd::HolderLimit,
                HistorySyncEnd::Failed,
            ]
        );
        assert_eq!(
            HistoryImageState::from(mumcord_engine::HistoryImageState::Unavailable),
            HistoryImageState::Unavailable
        );
        assert_eq!(
            HistoryImageState::from(mumcord_engine::HistoryImageState::Manual),
            HistoryImageState::Manual
        );
    }

    #[test]
    fn a_local_page_carries_its_hits_and_where_the_next_starts() {
        let page = LocalSearchPage::from(engine::LocalSearchPage {
            hits: vec![engine::LocalSearchHit {
                message_id: "12".into(),
                sender_name: "Anna".into(),
                sender_cert_hash: None,
                sent_at: 0,
                excerpt: "hello <there>".into(),
                ref_key: "ab".into(),
            }],
            next: Some((5_000, 12)),
            index_complete: false,
        });
        assert_eq!(page.hits.len(), 1);
        assert_eq!(page.hits[0].sent_at, rfc3339(0));
        assert_eq!(page.hits[0].excerpt, "hello <there>");
        assert_eq!(
            page.next,
            Some(SearchCursor {
                sent_at: 5_000.0,
                id: 12.0,
            })
        );
        assert!(!page.index_complete);
    }

    #[test]
    fn remote_results_keep_hits_refusals_and_timeouts() {
        let holder = || engine::SearchHolder {
            session: 8,
            name: "Archivist".into(),
        };
        let results: Vec<RemoteSearchResult> = [
            engine::RemoteSearchResult {
                holder: holder(),
                slow: true,
                outcome: engine::RemoteSearchOutcome::Hits {
                    hits: vec![engine::RemoteSearchHit {
                        ref_key: "cd".into(),
                        sent_at: 2_000,
                        sender_name: "Ben".into(),
                        sender_cert_hash: Some("bb".into()),
                        excerpt: "found".into(),
                    }],
                    more: true,
                },
            },
            engine::RemoteSearchResult {
                holder: holder(),
                slow: false,
                outcome: engine::RemoteSearchOutcome::Refused,
            },
            engine::RemoteSearchResult {
                holder: holder(),
                slow: false,
                outcome: engine::RemoteSearchOutcome::Timeout,
            },
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        assert_eq!(
            results[0].holder,
            SearchHolder {
                session: 8,
                name: "Archivist".into(),
            }
        );
        assert!(results[0].slow);
        let RemoteSearchOutcome::Hits { hits, more } = &results[0].outcome else {
            panic!("hits expected");
        };
        assert!(*more);
        assert_eq!(hits[0].sent_at, rfc3339(2_000));
        assert_eq!(hits[0].sent_at_ms, 2_000.0);
        assert_eq!(hits[0].sender_cert_hash.as_deref(), Some("bb"));
        assert_eq!(results[1].outcome, RemoteSearchOutcome::Refused);
        assert_eq!(results[2].outcome, RemoteSearchOutcome::Timeout);
    }

    #[test]
    fn a_context_message_marks_the_hit() {
        let message = SearchContextMessage::from(engine::ContextMessage {
            sender_name: "Ben".into(),
            sender_cert_hash: None,
            sent_at: 0,
            body: "<p>hi</p>".into(),
            hit: true,
        });
        assert_eq!(message.sent_at, rfc3339(0));
        assert_eq!(message.body, "<p>hi</p>");
        assert!(message.hit);
    }
}
