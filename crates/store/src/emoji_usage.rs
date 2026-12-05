//! How often the person used each emoji (spec 27 FR-27.10, FR-27.24): "Recently used" in the
//! picker and the quick row of reactions. Local to the profile, never synced.

use rusqlite::params;

use crate::db::{Store, UnixMillis};
use crate::error::Result;

/// How many emoji are remembered; the least recently used are dropped beyond it.
pub const MAX_EMOJI_USAGE: usize = 200;

/// Where an emoji was used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmojiUse {
    Text,
    Reaction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmojiUsage {
    /// The emoji in its base form, without skin tone.
    pub emoji: String,
    pub text_uses: u32,
    pub reaction_uses: u32,
    pub last_used_at: UnixMillis,
}

impl Store {
    /// All remembered emoji, most recently used first.
    pub fn emoji_usage(&self) -> Result<Vec<EmojiUsage>> {
        let mut stmt = self.conn.prepare(
            "SELECT emoji, text_uses, reaction_uses, last_used_at FROM emoji_usage
             ORDER BY last_used_at DESC, emoji",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(EmojiUsage {
                emoji: row.get(0)?,
                text_uses: row.get(1)?,
                reaction_uses: row.get(2)?,
                last_used_at: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Counts one use of `emoji` (base form). Beyond [`MAX_EMOJI_USAGE`] the least recently
    /// used rows are dropped.
    pub fn record_emoji_use(&self, emoji: &str, kind: EmojiUse, now: UnixMillis) -> Result<()> {
        let (text, reaction) = match kind {
            EmojiUse::Text => (1, 0),
            EmojiUse::Reaction => (0, 1),
        };
        self.conn.execute(
            "INSERT INTO emoji_usage (emoji, text_uses, reaction_uses, last_used_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (emoji) DO UPDATE SET
                 text_uses = text_uses + excluded.text_uses,
                 reaction_uses = reaction_uses + excluded.reaction_uses,
                 last_used_at = excluded.last_used_at",
            params![emoji, text, reaction, now],
        )?;
        self.conn.execute(
            "DELETE FROM emoji_usage WHERE emoji NOT IN (
                 SELECT emoji FROM emoji_usage ORDER BY last_used_at DESC, emoji LIMIT ?1)",
            [MAX_EMOJI_USAGE as i64],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_uses_and_keeps_the_most_recent() {
        let dir = tempfile::tempdir().expect("store");
        let store = Store::open(dir.path()).expect("store");
        store
            .record_emoji_use("👍", EmojiUse::Reaction, 1)
            .expect("store");
        store
            .record_emoji_use("🍕", EmojiUse::Text, 2)
            .expect("store");
        store
            .record_emoji_use("👍", EmojiUse::Text, 3)
            .expect("store");
        let usage = store.emoji_usage().expect("store");
        assert_eq!(usage[0].emoji, "👍");
        assert_eq!((usage[0].text_uses, usage[0].reaction_uses), (1, 1));
        assert_eq!(usage[1].emoji, "🍕");
        for i in 0..MAX_EMOJI_USAGE as i64 + 5 {
            store
                .record_emoji_use(&format!("e{i}"), EmojiUse::Text, 10 + i)
                .expect("store");
        }
        let usage = store.emoji_usage().expect("store");
        assert_eq!(usage.len(), MAX_EMOJI_USAGE);
        assert!(usage.iter().all(|u| u.emoji != "👍"));
    }
}
