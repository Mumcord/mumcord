//! Mumcord's theme in plugin web pages (#691): the page tokens and the UI kit stylesheet.
//!
//! Every page gets Mumcord's design tokens as CSS variables on its root (`--mumcord-text`,
//! `--mumcord-accent`, …; the colour names are those of FR-6.23 `theme.current()`) and the mode in
//! `data-mumcord-theme`. The UI reads them from the app window and sends them here, so a page
//! that loads starts with them (see [`PageTheme::data_element`]); later changes reach open pages
//! over the bridge. The variables change nothing on their own: a page opts into the look by
//! linking the UI kit, which the app serves itself at [`UI_KIT_PATH`] (no remote code).
//!
//! Token names and the kit are part of the plugin API: stable within 1.x, additions only. A kit
//! that breaks pages would be `ui-kit-2.css` next to this one.

use std::collections::BTreeMap;

/// Where every page finds the UI kit, below the `mumcord-web` origin (the same for all plugins).
pub const UI_KIT_PATH: &str = "/.mumcord/ui-kit-1.css";
/// The folder of [`UI_KIT_PATH`]; pages may load styles from it (see the page CSP).
pub const UI_KIT_FOLDER: &str = "/.mumcord/";
/// The kit, generated from the app's own stylesheets by `scripts/gen-plugin-ui-kit.mjs`.
pub const UI_KIT: &str = include_str!("../../assets/ui-kit-1.css");

/// The modes a page sees in `data-mumcord-theme`.
pub const MODES: &[&str] = &["dark", "light", "high-contrast"];
/// Prefix of every page token.
pub const TOKEN_PREFIX: &str = "--mumcord-";

const MAX_TOKENS: usize = 96;
const MAX_NAME_BYTES: usize = 64;
const MAX_VALUE_BYTES: usize = 512;
/// The `id` of the data element in front of the bootstrap; the bootstrap reads and removes it.
const ELEMENT_ID: &str = "mumcord-page-theme";

/// The theme as the UI read it from the app window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageTheme {
    pub mode: String,
    /// Token name (with [`TOKEN_PREFIX`]) to CSS value.
    pub tokens: BTreeMap<String, String>,
}

impl PageTheme {
    /// The theme if it is well formed: a known mode, at most 96 `--mumcord-` names of lowercase
    /// letters, digits and dashes, and values that cannot end a declaration or a block. The UI
    /// is trusted; this only keeps a bug there from breaking every page.
    pub fn checked(self) -> Option<Self> {
        let names_ok = self.tokens.keys().all(|name| {
            name.len() <= MAX_NAME_BYTES
                && name.strip_prefix(TOKEN_PREFIX).is_some_and(|rest| {
                    !rest.is_empty()
                        && rest
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                })
        });
        let values_ok = self.tokens.values().all(|value| {
            value.len() <= MAX_VALUE_BYTES
                && !value
                    .chars()
                    .any(|c| c.is_control() || matches!(c, ';' | '{' | '}' | '<' | '>' | '\\'))
        });
        (MODES.contains(&self.mode.as_str())
            && self.tokens.len() <= MAX_TOKENS
            && names_ok
            && values_ok)
            .then_some(self)
    }

    /// The JSON data element that goes in front of the bootstrap. A data block never runs (the
    /// page CSP does not apply to it), and `<` is escaped so the text cannot end the element.
    pub fn data_element(&self) -> String {
        let json = serde_json::json!({ "mode": self.mode, "tokens": self.tokens })
            .to_string()
            .replace('<', "\\u003c");
        format!(r#"<script type="application/json" id="{ELEMENT_ID}">{json}</script>"#)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn theme(tokens: &[(&str, &str)]) -> PageTheme {
        PageTheme {
            mode: "dark".into(),
            tokens: tokens
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
        }
    }

    #[test]
    fn well_formed_themes_pass() {
        let ok = theme(&[
            ("--mumcord-accent", "#a78bff"),
            (
                "--mumcord-font-family",
                r#""Segoe UI", system-ui, sans-serif"#,
            ),
            (
                "--mumcord-shadow-raised",
                "0 1rem 2.5rem -0.75rem rgb(0 0 0 / 60%)",
            ),
        ]);
        assert_eq!(ok.clone().checked(), Some(ok));
    }

    #[test]
    fn bad_modes_names_and_values_are_refused() {
        let mut bad_mode = theme(&[]);
        bad_mode.mode = "sepia".into();
        assert_eq!(bad_mode.checked(), None);
        for (name, value) in [
            ("--color-text", "#fff"),
            ("--mumcord-", "#fff"),
            ("--mumcord-Text", "#fff"),
            ("--mumcord-text", "red; background: url(x)"),
            ("--mumcord-text", "red}html{color:red"),
            ("--mumcord-text", "</script><script>alert(1)"),
            ("--mumcord-text", "\\3c"),
        ] {
            assert_eq!(theme(&[(name, value)]).checked(), None, "{name}: {value}");
        }
        let long = "x".repeat(MAX_VALUE_BYTES + 1);
        assert_eq!(theme(&[("--mumcord-text", &long)]).checked(), None);
        let many: Vec<(String, String)> = (0..=MAX_TOKENS)
            .map(|n| (format!("--mumcord-t{n}"), "1".to_owned()))
            .collect();
        let many = PageTheme {
            mode: "light".into(),
            tokens: many.into_iter().collect(),
        };
        assert_eq!(many.checked(), None);
    }

    #[test]
    fn the_data_element_is_json_that_cannot_close_itself() {
        let element = theme(&[("--mumcord-font-family", r#""A<B", sans-serif"#)]).data_element();
        assert!(element.starts_with(r#"<script type="application/json" id="mumcord-page-theme">"#));
        let json = element
            .strip_prefix(r#"<script type="application/json" id="mumcord-page-theme">"#)
            .and_then(|rest| rest.strip_suffix("</script>"))
            .unwrap();
        assert!(!json.contains('<'));
        let parsed: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(parsed["mode"], "dark");
        assert_eq!(
            parsed["tokens"]["--mumcord-font-family"],
            r#""A<B", sans-serif"#
        );
    }

    #[test]
    fn the_kit_uses_only_page_tokens() {
        assert!(UI_KIT_PATH.starts_with(UI_KIT_FOLDER));
        assert!(UI_KIT.contains(".mc-button--primary"));
        assert!(UI_KIT.contains(r#"[role="switch"]"#));
        for var in UI_KIT.split("var(").skip(1) {
            assert!(
                var.starts_with(TOKEN_PREFIX),
                "{}",
                &var[..var.len().min(40)]
            );
        }
    }
}
