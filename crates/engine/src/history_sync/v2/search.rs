//! The query rules of message search (spec 16 FR-16.32), the same for the local search and for
//! a query sent to a history bot: split at whitespace, at most 8 terms of at least 3
//! characters, at most 128 bytes; a message matches when its plain text contains every term,
//! ignoring case. No operators, no wildcards.

use super::wire::{MAX_EXCERPT, MAX_QUERY};

/// Most terms of one query.
pub const MAX_TERMS: usize = 8;
/// Fewest characters of one term.
pub const MIN_TERM_CHARS: usize = 3;

/// Why a query cannot be searched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryError {
    /// No term of at least 3 characters: nothing is searched and nothing is sent.
    TooShort,
    /// More than 8 terms or more than 128 bytes.
    TooLong,
}

/// The terms of what the user typed. Words shorter than 3 characters are left out instead of
/// refusing the whole query, so "I am here" searches "here".
pub fn terms(input: &str) -> Result<Vec<String>, QueryError> {
    let terms: Vec<String> = input
        .split_whitespace()
        .filter(|term| term.chars().count() >= MIN_TERM_CHARS)
        .map(str::to_owned)
        .collect();
    if terms.is_empty() {
        return Err(QueryError::TooShort);
    }
    if terms.len() > MAX_TERMS || query(&terms).len() > MAX_QUERY {
        return Err(QueryError::TooLong);
    }
    Ok(terms)
}

/// The query as it travels: the terms separated by one space.
pub fn query(terms: &[String]) -> String {
    terms.join(" ")
}

/// Plain text around the first match of any term, at most [`MAX_EXCERPT`] bytes, cut on
/// character boundaries; "…" marks a cut.
pub fn excerpt(text: &str, terms: &[String]) -> String {
    if text.len() <= MAX_EXCERPT {
        return text.to_owned();
    }
    let lower = text.to_lowercase();
    // Lowercasing can change byte lengths; positions are only usable when it did not.
    let first = (lower.len() == text.len())
        .then(|| {
            terms
                .iter()
                .filter_map(|term| lower.find(&term.to_lowercase()))
                .min()
        })
        .flatten()
        .unwrap_or(0);
    const MARK: &str = "…";
    let room = MAX_EXCERPT - 2 * MARK.len();
    let mut start = first.saturating_sub(room / 3);
    while !text.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = (start + room).min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = String::with_capacity(MAX_EXCERPT);
    if start > 0 {
        out.push_str(MARK);
    }
    out.push_str(&text[start..end]);
    if end < text.len() {
        out.push_str(MARK);
    }
    out
}

/// Whether `text` contains every term, ignoring case: the check a holder's hits must pass.
pub fn matches(text: &str, terms: &[String]) -> bool {
    let lower = text.to_lowercase();
    terms
        .iter()
        .all(|term| lower.contains(&term.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_words_are_left_out_and_nothing_left_is_too_short() {
        assert_eq!(terms("I am here"), Ok(vec!["here".to_owned()]));
        assert_eq!(terms("  hi  to "), Err(QueryError::TooShort));
        assert_eq!(terms(""), Err(QueryError::TooShort));
        assert_eq!(terms("東京都"), Ok(vec!["東京都".to_owned()]));
    }

    #[test]
    fn more_than_eight_terms_or_128_bytes_are_too_long() {
        let nine = "one two six ten red big old new hot";
        assert_eq!(terms(nine), Err(QueryError::TooLong));
        assert_eq!(terms(&"x".repeat(129)), Err(QueryError::TooLong));
        assert_eq!(terms(&"x".repeat(128)).map(|t| t.len()), Ok(1));
    }

    #[test]
    fn every_term_must_match_ignoring_case() {
        let terms = vec!["PIZZA".to_owned(), "night".to_owned()];
        assert!(matches("Pizza night tomorrow", &terms));
        assert!(!matches("pizza tomorrow", &terms));
    }

    #[test]
    fn an_excerpt_stays_within_its_limit_around_the_match() {
        let text = format!("{} needle {}", "ä".repeat(400), "b".repeat(400));
        let cut = excerpt(&text, &["NEEDLE".to_owned()]);
        assert!(cut.len() <= MAX_EXCERPT, "{}", cut.len());
        assert!(cut.contains("needle"));
        assert!(cut.starts_with('…') && cut.ends_with('…'));
        assert_eq!(excerpt("short text", &["text".to_owned()]), "short text");
    }
}
