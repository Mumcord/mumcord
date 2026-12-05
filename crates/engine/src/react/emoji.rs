//! Which text is one emoji a reaction may carry (FR-27.27): exactly the fully-qualified emoji
//! Mumcord offers (FR-27.2), from the bundled emoji list, with the skin-tone variants the
//! picker offers. mumbot checks against the same list, generated from the same file.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use super::wire::MAX_EMOJI;

/// The bundled emoji list: `[sequence, category, shortcode, tone variants?]` per emoji.
const EMOJI_JSON: &str = include_str!("../../../../assets/emoji/emoji.json");

/// The variation selector that makes a character an emoji (U+FE0F).
const VS16: char = '\u{fe0f}';

struct Known {
    all: HashSet<String>,
    /// Sequences without their variation selectors, to the fully-qualified form.
    unqualified: HashMap<String, String>,
}

static KNOWN: LazyLock<Known> = LazyLock::new(|| {
    let mut all = HashSet::new();
    if let Ok(serde_json::Value::Object(doc)) = serde_json::from_str(EMOJI_JSON)
        && let Some(serde_json::Value::Array(list)) = doc.get("emoji")
    {
        for entry in list {
            let Some(row) = entry.as_array() else {
                continue;
            };
            let base = row.first().and_then(serde_json::Value::as_str);
            let tones = row.get(3).and_then(serde_json::Value::as_array);
            all.extend(
                base.into_iter()
                    .chain(tones.into_iter().flatten().filter_map(|t| t.as_str()))
                    .map(str::to_owned),
            );
        }
    }
    let unqualified = all
        .iter()
        .map(|e| (e.replace(VS16, ""), e.clone()))
        .collect();
    Known { all, unqualified }
});

/// Whether `text` is exactly one fully-qualified emoji: letters, two emoji, a form without its
/// variation selector or anything else is refused. Received notices are checked with this.
pub(crate) fn is_emoji(text: &str) -> bool {
    text.len() <= MAX_EMOJI && KNOWN.all.contains(text)
}

/// The fully-qualified form of the one emoji `text`, for an own reaction (FR-27.27): `❤` and
/// `❤️` are the same reaction. `None` for anything that is not one emoji.
pub(crate) fn qualified(text: &str) -> Option<String> {
    if is_emoji(text) {
        return Some(text.to_owned());
    }
    KNOWN.unqualified.get(&text.replace(VS16, "")).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_fully_qualified_emoji_is_an_emoji() {
        for good in [
            "👍",
            "👍🏽",
            "❤️",
            "🏳️‍🌈",
            "👩🏿‍💻",
            "🇩🇪",
            "#️⃣",
            "🏴\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}",
        ] {
            assert!(is_emoji(good), "{good}");
        }
        for bad in ["❤", "👍👍", "🏽", "ok", "👍 ", "", "a👍"] {
            assert!(!is_emoji(bad), "{bad}");
        }
        // The list mumbot checks against: every base form and its five tones.
        assert_eq!(KNOWN.all.len(), 3498);
    }

    #[test]
    fn an_own_reaction_is_normalized_to_its_fully_qualified_form() {
        assert_eq!(qualified("❤").as_deref(), Some("❤️"));
        assert_eq!(qualified("❤️").as_deref(), Some("❤️"));
        assert_eq!(qualified("👍🏽").as_deref(), Some("👍🏽"));
        assert_eq!(qualified("👍👍"), None);
        assert_eq!(qualified("x"), None);
    }
}
