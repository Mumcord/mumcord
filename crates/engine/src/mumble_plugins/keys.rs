//! Key names of Mumcord's main window converted to upstream's `mumble_keycode_t` (spec 19,
//! FR-19.106), the way upstream converts Qt's keys (`API::qtKeyCodeToAPIKeyCode`): by the
//! key's meaning in the active layout, letters as upper case. Keys upstream does not map are
//! not sent at all.

// Upstream's named codes (`MumblePlugin.h`, `Mumble_KeyCode`).
const END: u32 = 1;
const LEFT: u32 = 2;
const RIGHT: u32 = 4;
const UP: u32 = 5;
const DOWN: u32 = 6;
const DELETE: u32 = 7;
const BACKSPACE: u32 = 8;
const TAB: u32 = 9;
const ENTER: u32 = 10;
const PAGE_UP: u32 = 11;
const PAGE_DOWN: u32 = 12;
const SHIFT: u32 = 13;
const CONTROL: u32 = 14;
const ALT: u32 = 16;
const ALT_GR: u32 = 17;
const CAPSLOCK: u32 = 18;
const NUMLOCK: u32 = 19;
const SUPER: u32 = 20;
const HOME: u32 = 21;
const PRINT: u32 = 22;
const SCROLLLOCK: u32 = 23;
const ESCAPE: u32 = 27;
const DEGREE_SIGN: u32 = 176;
const F1: u32 = 256;
/// Upstream maps F1 to F19 only.
const LAST_F_KEY: u32 = 19;

/// Upstream's code for `key`, a key name as the web's `KeyboardEvent.key` spells it ("a",
/// "Escape", "F5", "AltGraph" …), or `None` if upstream has no code for it.
pub fn mumble_key_code(key: &str) -> Option<u32> {
    let named = match key {
        "Escape" => ESCAPE,
        "Tab" => TAB,
        "Backspace" => BACKSPACE,
        "Enter" => ENTER,
        "Delete" => DELETE,
        "PrintScreen" => PRINT,
        "Home" => HOME,
        "End" => END,
        "ArrowUp" => UP,
        "ArrowDown" => DOWN,
        "ArrowLeft" => LEFT,
        "ArrowRight" => RIGHT,
        "PageUp" => PAGE_UP,
        "PageDown" => PAGE_DOWN,
        "Shift" => SHIFT,
        "Control" => CONTROL,
        "Alt" => ALT,
        "AltGraph" => ALT_GR,
        "CapsLock" => CAPSLOCK,
        "NumLock" => NUMLOCK,
        "ScrollLock" => SCROLLLOCK,
        // The Windows, Super or Command key; upstream reports Qt's Super keys as SUPER.
        "Meta" | "OS" | "Super" => SUPER,
        _ => return function_key(key).or_else(|| character(key)),
    };
    Some(named)
}

fn function_key(key: &str) -> Option<u32> {
    let n: u32 = key.strip_prefix('F')?.parse().ok()?;
    (1..=LAST_F_KEY).contains(&n).then(|| F1 + n - 1)
}

fn character(key: &str) -> Option<u32> {
    let mut chars = key.chars();
    let c = chars.next()?.to_ascii_uppercase();
    if chars.next().is_some() {
        return None;
    }
    match c {
        // Upstream maps every printable ASCII character except the grave accent and the
        // lower-case letters (which are sent upper case).
        ' '..='_' | '{'..='~' => Some(u32::from(c)),
        '°' => Some(DEGREE_SIGN),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_sent_upper_case() {
        assert_eq!(mumble_key_code("a"), Some(u32::from(b'A')));
        assert_eq!(mumble_key_code("A"), Some(u32::from(b'A')));
        assert_eq!(mumble_key_code("z"), Some(u32::from(b'Z')));
    }

    #[test]
    fn printable_characters_keep_their_code() {
        for c in (' '..='@').chain('['..='_').chain('{'..='~') {
            assert_eq!(mumble_key_code(&c.to_string()), Some(u32::from(c)), "{c:?}");
        }
        assert_eq!(mumble_key_code("°"), Some(176));
    }

    #[test]
    fn named_keys_use_upstream_codes() {
        let cases = [
            ("Escape", 27),
            ("Tab", 9),
            ("Backspace", 8),
            ("Enter", 10),
            ("Delete", 7),
            ("PrintScreen", 22),
            ("Home", 21),
            ("End", 1),
            ("ArrowLeft", 2),
            ("ArrowRight", 4),
            ("ArrowUp", 5),
            ("ArrowDown", 6),
            ("PageUp", 11),
            ("PageDown", 12),
            ("Shift", 13),
            ("Control", 14),
            ("Alt", 16),
            ("AltGraph", 17),
            ("CapsLock", 18),
            ("NumLock", 19),
            ("Meta", 20),
            ("ScrollLock", 23),
            ("F1", 256),
            ("F5", 260),
            ("F19", 274),
        ];
        for (key, code) in cases {
            assert_eq!(mumble_key_code(key), Some(code), "{key}");
        }
    }

    #[test]
    fn unmapped_keys_are_dropped() {
        for key in [
            "`",
            "ä",
            "é",
            "€",
            "F20",
            "F0",
            "Fx",
            "AudioVolumeUp",
            "Dead",
            "Unidentified",
            "",
            "ab",
            "Insert",
        ] {
            assert_eq!(mumble_key_code(key), None, "{key:?}");
        }
    }
}
