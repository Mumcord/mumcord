//! Reference keys in the local history (spec 16 FR-16.24, section 7): the store keeps the key
//! of every message so a reference finds its message through an index. The key is defined
//! here in the engine, so the store gets the function from here, and the rows from before the
//! key existed are filled in the background after start-up. Private messages have a key too,
//! with a fixed conversation part, so they can be edited and deleted (spec 21 FR-21.11);
//! history sync itself only ever asks for the messages of a channel.

use std::sync::Mutex;
use std::time::Duration;

use mumcord_store::Store;

use crate::history_sync::SKEW_MS;
use crate::history_sync::hash::{self, Content};
use crate::session::{Engine, lock};

/// Rows per transaction of the background fill: small enough that the store lock is free
/// again within a few milliseconds, so chat and sync never wait noticeably.
const FILL_BATCH: u32 = 200;
/// Pause between two batches, with the store lock released. A large history is spread over
/// many small writes instead of one long burst (spec 12 write rules).
const FILL_PAUSE: Duration = Duration::from_millis(250);
/// The largest clock error of a holder that the one-time removal of duplicates from syncs before
/// 0.11.1 corrects: such a holder had its copies stored tens of seconds off before the sync
/// corrected that. Only an offset shown alike on many copies counts; otherwise copies pair
/// within the sync's own `SKEW_MS`.
const MAX_CLOCK_OFFSET_MS: i64 = 30_000;

/// The key function the store calls for every message it writes, with the channel key or the
/// fixed part of private chats. The key does not cover the send time (FR-16.24), so the time
/// stays empty.
pub(crate) fn store_ref_key(
    conversation_part: &str,
    sender_name: &str,
    sender_cert_hash: Option<&str>,
    body: &str,
) -> [u8; 16] {
    hash::ref_key(&Content {
        channel: conversation_part,
        sender_name,
        sender_cert_hash,
        sent_at: 0,
        body,
    })
}

/// One batch of the background fill; the store lock is held only for this call.
fn fill_batch(store: &Mutex<Store>) -> mumcord_store::Result<usize> {
    lock(store).fill_ref_keys(FILL_BATCH)
}

/// The one-time removal of duplicates from earlier syncs; it finds them by reference key, so
/// it runs once every row has one.
fn remove_duplicates(store: &Mutex<Store>) -> mumcord_store::Result<usize> {
    lock(store).remove_synced_duplicates_once(SKEW_MS, MAX_CLOCK_OFFSET_MS)
}

impl Engine {
    /// Gives the messages stored before the update their reference key, in small
    /// batches with pauses, then removes the duplicates earlier syncs stored (once). Runs once
    /// after start-up and ends when no row is left; an error ends it too, and the next start
    /// picks up where it stopped.
    pub(crate) fn start_ref_key_fill(&self) {
        let store = self.store_handle();
        self.runtime().spawn(async move {
            loop {
                let batch = store.clone();
                match tokio::task::spawn_blocking(move || fill_batch(&batch)).await {
                    Ok(Ok(0)) => {
                        let batch = store.clone();
                        match tokio::task::spawn_blocking(move || remove_duplicates(&batch)).await
                        {
                            Ok(Ok(0)) => {}
                            Ok(Ok(removed)) => tracing::info!(
                                removed,
                                "removed messages that earlier history syncs stored twice"
                            ),
                            Ok(Err(e)) => tracing::warn!(
                                error = %e,
                                "removing messages that history sync stored twice failed"
                            ),
                            Err(e) => tracing::warn!(
                                error = %e,
                                "removing messages that history sync stored twice stopped unexpectedly"
                            ),
                        }
                        break;
                    }
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => {
                        tracing::warn!(error = %e, "filling in message reference keys failed");
                        break;
                    }
                    Err(e) => {
                        tracing::warn!(
                            error = %e,
                            "filling in message reference keys stopped unexpectedly"
                        );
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
    fn the_store_function_gives_the_reference_key_whatever_the_time() {
        let content = Content {
            channel: "Root/Lobby",
            sender_name: "Alice",
            sender_cert_hash: Some("aa"),
            sent_at: 1_700_000_000_000,
            body: "hello",
        };
        let key = store_ref_key("Root/Lobby", "Alice", Some("aa"), "hello");
        assert_eq!(key, hash::ref_key(&content));
        assert_ne!(key, store_ref_key("Root/Lobby", "Alice", None, "hello"));
        assert_ne!(
            key,
            store_ref_key("Root/Other", "Alice", Some("aa"), "hello")
        );
    }

    #[test]
    fn batches_fill_old_rows_until_none_is_left() {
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
                body: format!("message {t}"),
            };
            store.append_message(server, &message).expect("append");
        }
        // Written before the function is registered, like rows from before the update.
        store.flush_pending().expect("flush");
        store.set_ref_key_fn(store_ref_key);
        let store = Mutex::new(store);

        assert_eq!(fill_batch(&store).expect("first"), FILL_BATCH as usize);
        assert_eq!(fill_batch(&store).expect("second"), 5);
        assert_eq!(fill_batch(&store).expect("done"), 0);
        let key = store_ref_key("Lobby", "Alice", Some("aa"), "message 3");
        let found = lock(&store)
            .messages_by_ref(server, &lobby, &key, 0, count as i64)
            .expect("by ref");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].body, "message 3");
    }

    /// Rows from before the update have no key yet: the removal finds their duplicates once
    /// the fill has given them one.
    #[test]
    fn duplicates_from_earlier_syncs_go_once_the_keys_are_filled() {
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
        let message = |sent_at| NewChatMessage {
            conversation: lobby.clone(),
            sender_name: "Alice".into(),
            sender_cert_hash: Some("aa".into()),
            sent_at,
            body: "brb".into(),
        };
        store
            .append_message(server, &message(100_000))
            .expect("live");
        store
            .insert_synced_message(server, &message(98_400), "Bob", false)
            .expect("synced");
        store.flush_pending().expect("flush");
        store.set_ref_key_fn(store_ref_key);
        let store = Mutex::new(store);

        while fill_batch(&store).expect("fill") > 0 {}
        assert_eq!(remove_duplicates(&store).expect("remove"), 1);
        let left = lock(&store)
            .messages_between(server, &lobby, 0, i64::MAX, 10)
            .expect("between");
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].sent_at, 100_000);
    }
}
