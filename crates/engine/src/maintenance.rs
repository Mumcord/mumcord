//! Automatic clean-up of local data (QA.42): cached link previews older than the configured
//! age and chat history older than the configured age. Runs at start, then periodically, and
//! right after the settings change; the file and database work stays off the UI thread.

use std::time::Duration;

use mumcord_store::UnixMillis;

use crate::chat::now_millis;
use crate::session::{Engine, EngineError, EngineResult, ErrorKind, lock};

const INTERVAL: Duration = Duration::from_secs(60 * 60);
/// History is pruned on every Nth round, so once a day with the hourly [`INTERVAL`].
const HISTORY_EVERY: u64 = 24;
const MILLIS_PER_DAY: i64 = 24 * 60 * 60 * 1000;
/// Queued chat messages are written in batches this often (spec 12 FR-12.5): short enough that a
/// normal restart does not lose messages, long enough that bursts coalesce into one transaction.
const CHAT_FLUSH_INTERVAL: Duration = Duration::from_secs(1);

/// Messages sent before this moment are older than `days` days.
pub(crate) fn history_cutoff(now: UnixMillis, days: u32) -> UnixMillis {
    now.saturating_sub(i64::from(days).saturating_mul(MILLIS_PER_DAY))
}

impl Engine {
    pub(crate) fn start_maintenance(&self) {
        let engine = self.clone();
        self.runtime().spawn(async move {
            let mut interval = tokio::time::interval(INTERVAL);
            let mut round = 0u64;
            loop {
                interval.tick().await;
                engine
                    .run_maintenance(round.is_multiple_of(HISTORY_EVERY))
                    .await;
                round += 1;
            }
        });
    }

    /// Flushes queued chat messages to disk (spec 12 FR-12.5). Called on a timer, on shutdown
    /// and from the app-exit path, so a clean exit never loses messages.
    pub fn flush_chat_pending(&self) {
        if let Err(e) = lock(&self.store_handle()).flush_pending() {
            tracing::warn!(error = %e, "flushing queued chat messages failed");
        }
    }

    pub(crate) fn start_chat_flush(&self) {
        let engine = self.clone();
        self.runtime().spawn(async move {
            let mut interval = tokio::time::interval(CHAT_FLUSH_INTERVAL);
            loop {
                interval.tick().await;
                engine.flush_chat_pending();
            }
        });
    }

    /// Runs a full clean-up without waiting for it (after the settings changed).
    pub(crate) fn run_maintenance_in_background(&self) {
        let engine = self.clone();
        self.runtime().spawn(async move {
            engine.run_maintenance(true).await;
        });
    }

    async fn run_maintenance(&self, history: bool) {
        let engine = self.clone();
        let done = tokio::task::spawn_blocking(move || engine.maintenance_blocking(history)).await;
        if let Err(e) = done {
            tracing::warn!(error = %e, "the automatic clean-up stopped unexpectedly");
        }
    }

    fn maintenance_blocking(&self, history: bool) {
        let settings = match self.settings() {
            Ok(settings) => settings,
            Err(e) => {
                tracing::warn!(error = %e, "reading the settings for the clean-up failed");
                return;
            }
        };
        let previews = self.link_previews();
        previews.set_max_age_days(settings.preview_cache_days);
        let freed = previews.prune_expired();
        if freed > 0 {
            tracing::debug!(bytes = freed, "deleted old cached link previews");
        }
        if let (true, Some(days)) = (history, settings.history_max_age_days) {
            let cutoff = history_cutoff(now_millis(), days);
            match lock(&self.store_handle()).delete_messages_before(cutoff) {
                Ok(0) => {}
                Ok(count) => tracing::debug!(count, "deleted old chat history"),
                Err(e) => tracing::warn!(error = %e, "deleting old chat history failed"),
            }
        }
        if history {
            // Deletion markers live as long as their message would have (FR-16.51); change
            // records and cursors 90 days.
            let now = now_millis();
            let cutoff = settings
                .history_max_age_days
                .map(|days| history_cutoff(now, days));
            if let Err(e) = lock(&self.store_handle()).prune_sync_changes(now, cutoff) {
                tracing::warn!(error = %e, "pruning the history sync changes failed");
            }
        }
        // Removed reactions and those whose message never arrived go after 90 days
        // (spec 27 section 7).
        let pruned =
            lock(&self.store_handle()).prune_reactions(now_millis(), crate::react::PARTNER_WAIT_MS);
        if let Err(e) = pruned {
            tracing::warn!(error = %e, "pruning reactions failed");
        }
    }

    /// "Clear now": deletes all cached link previews, thumbnails and images; returns the
    /// bytes freed.
    pub async fn preview_cache_clear(&self) -> EngineResult<u64> {
        let engine = self.clone();
        tokio::task::spawn_blocking(move || engine.link_previews().clear_cache())
            .await
            .map_err(|e| EngineError::new(ErrorKind::Internal, e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutoff_counts_whole_days_back() {
        let now = 100 * MILLIS_PER_DAY;
        assert_eq!(history_cutoff(now, 30), 70 * MILLIS_PER_DAY);
        assert_eq!(history_cutoff(5, 7), 5 - 7 * MILLIS_PER_DAY);
        assert_eq!(history_cutoff(i64::MIN, u32::MAX), i64::MIN);
    }

    use mumcord_store::{Conversation, NewChatMessage, NewServer, ServerId};

    use crate::web::FullImage;

    fn engine(dir: &std::path::Path) -> Engine {
        Engine::new(
            dir,
            crate::SecretStore::in_memory(),
            tokio::runtime::Handle::current(),
        )
        .expect("engine")
        .0
    }

    fn add_server(engine: &Engine) -> ServerId {
        lock(&engine.store_handle())
            .add_server(&NewServer {
                label: "Test".into(),
                address: "localhost".into(),
                port: 64738,
                username: "Me".into(),
                save_history: true,
                identity_id: None,
            })
            .expect("server")
            .id
    }

    fn say(engine: &Engine, server: ServerId, body: &str, sent_at: UnixMillis) {
        let message = NewChatMessage {
            conversation: Conversation::Channel("Lobby".into()),
            sender_name: "Alex".into(),
            sender_cert_hash: None,
            sent_at,
            body: body.into(),
        };
        assert!(
            lock(&engine.store_handle())
                .append_message(server, &message)
                .expect("append")
        );
    }

    fn bodies(engine: &Engine, server: ServerId) -> Vec<String> {
        engine.flush_chat_pending();
        lock(&engine.store_handle())
            .messages(server, &Conversation::Channel("Lobby".into()), 10)
            .expect("messages")
            .into_iter()
            .map(|m| m.body)
            .collect()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn history_older_than_the_maximum_age_is_deleted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let engine = engine(dir.path());
        let server = add_server(&engine);
        // Straight into the store: changing the setting through the engine would start a
        // clean-up of its own. The round the engine runs at start may still come before or
        // after this one; either way only the old message goes.
        let mut settings = engine.settings().expect("settings");
        settings.history_max_age_days = Some(2);
        lock(&engine.store_handle())
            .save_settings(&settings)
            .expect("settings");
        let now = now_millis();
        say(&engine, server, "three days old", now - 3 * MILLIS_PER_DAY);
        say(&engine, server, "one day old", now - MILLIS_PER_DAY);

        engine.run_maintenance(true).await;
        assert_eq!(bodies(&engine, server), ["one day old"]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn history_without_a_maximum_age_is_kept() {
        let dir = tempfile::tempdir().expect("tempdir");
        let engine = engine(dir.path());
        let server = add_server(&engine);
        say(
            &engine,
            server,
            "a year old",
            now_millis() - 365 * MILLIS_PER_DAY,
        );
        engine.run_maintenance(true).await;
        assert_eq!(bodies(&engine, server), ["a year old"]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn clearing_the_preview_cache_reports_the_bytes_freed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let engine = engine(dir.path());
        assert_eq!(engine.preview_cache_clear().await.expect("clear"), 0);
        engine.link_previews().keep_full_image(
            "ab12",
            FullImage {
                data_url: "data:image/png;base64,AAAA".into(),
                own: true,
            },
        );
        assert!(engine.preview_cache_clear().await.expect("clear") > 0);
        assert!(engine.link_previews().full_image("ab12").is_none());
    }
}
