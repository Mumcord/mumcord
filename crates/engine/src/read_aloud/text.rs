//! The engine's own gate for text that is about to be spoken (spec 22 section 8.4). The UI
//! builds the spoken line; whatever it sent, nothing longer than the hard limits and no
//! control or direction characters reach the speech service.

/// Longest name spoken (FR-22.20).
pub const MAX_NAME_CHARS: usize = 32;
/// Longest message text ever spoken (FR-22.19), plus room for the name and the phrase around
/// it ("…, private:", "and more").
pub const MAX_LINE_CHARS: usize = 1_000 + MAX_NAME_CHARS + 100;

/// Characters that are never spoken: control characters, invisible direction marks and
/// zero-width characters other than the joiner emoji need.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}'
                | '\u{200B}'
                | '\u{200E}'
                | '\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

/// Removes hidden characters and collapses whitespace to single spaces.
fn plain(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !hidden(*c))
        .collect::<String>()
        .split(' ')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A person's, channel's or server's name as it may be spoken.
pub fn name(name: &str) -> String {
    let name = plain(name);
    name.chars()
        .take(MAX_NAME_CHARS)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

/// The line as it may be spoken: plain, at most [`MAX_LINE_CHARS`], cut at a word boundary.
/// `names` are the names it contains; each is replaced by its limited form.
pub fn line(line: &str, names: &[&str]) -> String {
    let mut line = plain(line);
    for raw in names {
        let raw = plain(raw);
        let limited = name(&raw);
        if !raw.is_empty() && raw != limited {
            line = line.replace(&raw, &limited);
        }
    }
    if line.chars().count() <= MAX_LINE_CHARS {
        return line;
    }
    let cut: String = line.chars().take(MAX_LINE_CHARS).collect();
    match cut.rfind(' ') {
        Some(space) if space > 0 => cut[..space].to_owned(),
        _ => cut,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_and_direction_characters_are_removed() {
        assert_eq!(line("a\u{0007}b\u{202E}c\u{200F}\nd\te", &[]), "abc d e");
        // The zero-width joiner of emoji sequences stays.
        assert_eq!(line("👩\u{200D}💻", &[]), "👩\u{200D}💻");
    }

    #[test]
    fn names_are_limited_to_32_plain_characters() {
        let long = format!("{}\u{0001}{}", "N".repeat(40), "x".repeat(20));
        let limited = name(&long);
        assert_eq!(limited.chars().count(), MAX_NAME_CHARS);
        assert!(!limited.contains('\u{0001}'));
        let spoken = line(&format!("{long}: hi"), &[&long]);
        assert_eq!(spoken, format!("{limited}: hi"));
    }

    #[test]
    fn the_line_never_exceeds_the_hard_limit_and_ends_at_a_word() {
        let spoken = line(&"word ".repeat(1_000), &[]);
        assert!(spoken.chars().count() <= MAX_LINE_CHARS);
        assert!(spoken.ends_with("word"));
    }
}
