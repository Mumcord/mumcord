//! The local search index (spec 16 FR-16.32, section 7): the store keeps the plain text of
//! every message in a full-text index. The plain text is the normalization of the history
//! hash, defined here in the engine, so the store gets the function from here; the messages
//! stored before the index existed are indexed in the background after start-up. Local
//! search works on what is indexed so far and says so while this build runs.

use std::sync::Mutex;
use std::time::Duration;

use mumcord_store::Store;

use crate::history_sync::hash;
use crate::session::{Engine, lock};

/// Rows per transaction of the background build: small enough that the store lock is free
/// again within a few milliseconds, so chat and sync never wait noticeably.
const FILL_BATCH: u32 = 500;
/// Pause between two batches, with the store lock released. A large history is spread over
/// many small writes instead of one long burst (spec 12 write rules).
const FILL_PAUSE: Duration = Duration::from_millis(250);

/// The search text function the store calls for every message it writes: the normalized
/// text, empty when the body has none (only a picture), so markup is never indexed.
pub(crate) fn store_search_text(body: &str) -> String {
    hash::plain_text(body)
}

/// One batch of the background build; the store lock is held only for this call.
fn fill_batch(store: &Mutex<Store>) -> mumcord_store::Result<usize> {
    lock(store).fill_search_index(FILL_BATCH)
}

impl Engine {
    /// Indexes the messages the search index does not have yet, in small batches with
    /// pauses. Runs once after start-up and ends when the newest message is reached; an
    /// error ends it too, and the next start picks up where it stopped.
    pub(crate) fn start_search_index_fill(&self) {
        let store = self.store_handle();
        self.runtime().spawn(async move {
            loop {
                let batch = store.clone();
                match tokio::task::spawn_blocking(move || fill_batch(&batch)).await {
                    Ok(Ok(0)) => break,
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => {
                        tracing::warn!(error = %e, "building the search index failed");
                        break;
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "building the search index stopped unexpectedly");
                        break;
                    }
                }
                tokio::time::sleep(FILL_PAUSE).await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use mumcord_store::{Conversation, NewChatMessage, NewServer};

    use super::*;

    #[test]
    fn the_search_text_is_plain_text_without_markup() {
        assert_eq!(store_search_text("<b>Hi</b> &amp; bye"), "Hi & bye");
        assert_eq!(
            store_search_text("<img src=\"data:image/png;base64,AAAA\">"),
            ""
        );
    }

    #[test]
    fn batches_index_old_rows_until_the_build_is_complete() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(dir.path()).expect("store");
        let server = store
            .add_server(&NewServer {
                label: "Test".into(),
                address: "localhost".into(),
                port: 64738,
                username: "Tester".into(),
                save_history: true,
                identity_id: None,
            })
            .expect("server")
            .id;
        let lobby = Conversation::Channel("Lobby".into());
        let count = FILL_BATCH as usize + 5;
        for t in 0..count {
            let message = NewChatMessage {
                conversation: lobby.clone(),
                sender_name: "Alice".into(),
                sender_cert_hash: Some("aa".into()),
                sent_at: t as i64,
                body: format!("<p>message {t}</p>"),
            };
            store.append_message(server, &message).expect("append");
        }
        // Written before the function is registered, like rows from before the update.
        store.flush_pending().expect("flush");
        store.set_search_text_fn(store_search_text);
        let store = Mutex::new(store);

        assert_eq!(fill_batch(&store).expect("first"), FILL_BATCH as usize);
        assert!(!lock(&store).search_index_complete());
        assert_eq!(fill_batch(&store).expect("second"), 5);
        assert_eq!(fill_batch(&store).expect("done"), 0);
        assert!(lock(&store).search_index_complete());
        let page = lock(&store)
            .search_messages(server, &lobby, &["message 3".into()], None, 200)
            .expect("search");
        // "message 3", "message 30".."message 39", "message 300".."message 399".
        assert_eq!(page.hits.len(), 111);
        assert_eq!(page.hits.last().expect("hit").text, "message 3");
    }
}
