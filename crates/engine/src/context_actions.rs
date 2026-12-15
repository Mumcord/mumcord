//! Server-defined menu entries ("context actions", spec 24).
//!
//! A server's script can add entries to the person, channel and server menus of one connection
//! (`ContextActionModify`); a click goes back to the server as `ContextAction`. Everything the
//! server sends here is untrusted: labels are cleaned to one line of plain text and capped
//! (FR-24.5), identifiers are only stored and echoed back, never shown or logged (FR-24.6), and
//! the number of entries (FR-24.7), the UI update rate (FR-24.8) and the clicks sent
//! (FR-24.17) are limited. Nothing is kept across connections (FR-24.19).

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use mumble_client_protocol::{ContextActionChange, ContextActionTarget, context_action};
use serde::{Deserialize, Serialize};
use tokio::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation;

use crate::ServerId;
use crate::session::{Engine, EngineEvent, EngineResult, SessionCtx, lock};

/// Most entries one server connection may hold (FR-24.7).
pub const MAX_ENTRIES: usize = 30;
/// Longest label, in user-perceived characters, before it is cut with "…" (FR-24.5).
pub const MAX_LABEL_CHARS: usize = 100;
/// Longest action identifier, in bytes; longer ones are ignored (FR-24.6).
pub const MAX_ID_BYTES: usize = 256;
/// Least time between two updates of one server's entries to the UI: 4 per second (FR-24.8).
pub const UPDATE_GAP: Duration = Duration::from_millis(250);
/// Clicks sent per server within [`CLICK_WINDOW`] (FR-24.17).
pub const CLICK_LIMIT: usize = 5;
pub const CLICK_WINDOW: Duration = Duration::from_secs(10);

/// One entry as the UI sees it: the server's identifier never leaves the engine (section 7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextActionView {
    /// Mumcord's own number for the entry within the connection; a replaced entry gets a new one.
    pub key: u32,
    /// Cleaned plain text, at most [`MAX_LABEL_CHARS`] characters.
    pub label: String,
    pub server: bool,
    pub channel: bool,
    pub user: bool,
}

/// What a click is aimed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextTarget {
    Server,
    Channel(u32),
    Person(u32),
}

/// What became of a click (section 7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerOutcome {
    Sent,
    /// The entry, its place or the target no longer exists; nothing was sent (FR-24.15).
    Gone,
    /// Over the self-limit; nothing was sent or queued (FR-24.17).
    TooFast,
    /// The server is not connected (FR-24.18).
    NotConnected,
}

/// Cleans a server label into one line of plain text (FR-24.5). `None` when nothing is left.
pub fn clean_label(text: &str) -> Option<String> {
    let mut line = String::with_capacity(text.len().min(4 * MAX_LABEL_CHARS));
    for c in text.chars() {
        if is_hidden(c) {
            continue;
        }
        if c.is_control() || c.is_whitespace() {
            if !line.is_empty() && !line.ends_with(' ') {
                line.push(' ');
            }
        } else {
            line.push(c);
        }
    }
    let line = line.trim_end();
    if line.is_empty() {
        return None;
    }
    let mut graphemes = line.grapheme_indices(true);
    match graphemes.nth(MAX_LABEL_CHARS) {
        None => Some(line.to_owned()),
        Some((cut, _)) => Some(format!("{}…", line[..cut].trim_end())),
    }
}

/// Direction overrides and isolates, zero-width and other invisible format characters: they
/// could reorder or hide parts of the menu.
fn is_hidden(c: char) -> bool {
    matches!(
        c,
        '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{061C}'
            | '\u{FEFF}'
    )
}

struct Entry {
    key: u32,
    id: String,
    label: String,
    server: bool,
    channel: bool,
    user: bool,
}

impl Entry {
    fn view(&self) -> ContextActionView {
        ContextActionView {
            key: self.key,
            label: self.label.clone(),
            server: self.server,
            channel: self.channel,
            user: self.user,
        }
    }

    fn fits(&self, target: ContextTarget) -> bool {
        match target {
            ContextTarget::Server => self.server,
            ContextTarget::Channel(_) => self.channel,
            ContextTarget::Person(_) => self.user,
        }
    }
}

/// Why an announcement was not taken; only these words reach the log (FR-24.4, FR-24.20).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ignored {
    NoPlace,
    EmptyId,
    LongId,
    EmptyLabel,
    Full,
}

impl Ignored {
    fn reason(self) -> &'static str {
        match self {
            Ignored::NoPlace => "no known place",
            Ignored::EmptyId => "empty identifier",
            Ignored::LongId => "identifier too long",
            Ignored::EmptyLabel => "empty label",
            Ignored::Full => "entry limit reached",
        }
    }
}

/// The entries of one connection.
#[derive(Default)]
struct Slot {
    entries: Vec<Entry>,
    next_key: u32,
    ignored: u32,
    full_logged: bool,
    last_update: Option<Instant>,
    pending: bool,
    clicks: VecDeque<Instant>,
}

impl Slot {
    /// Applies one change; `Ok(true)` when the list changed.
    fn apply(&mut self, change: &ContextActionChange) -> Result<bool, Ignored> {
        match change {
            ContextActionChange::Removed { action } => {
                let before = self.entries.len();
                self.entries.retain(|e| e.id != *action);
                Ok(self.entries.len() != before)
            }
            ContextActionChange::Added {
                action,
                text,
                context,
            } => {
                let server = context & context_action::SERVER != 0;
                let channel = context & context_action::CHANNEL != 0;
                let user = context & context_action::USER != 0;
                if !(server || channel || user) {
                    return Err(Ignored::NoPlace);
                }
                if action.is_empty() {
                    return Err(Ignored::EmptyId);
                }
                if action.len() > MAX_ID_BYTES {
                    return Err(Ignored::LongId);
                }
                let label = clean_label(text).ok_or(Ignored::EmptyLabel)?;
                let existing = self.entries.iter().position(|e| e.id == *action);
                match existing {
                    // A repeated identifier replaces the entry and moves it to the end (FR-24.2).
                    Some(index) => {
                        self.entries.remove(index);
                    }
                    None if self.entries.len() >= MAX_ENTRIES => return Err(Ignored::Full),
                    None => {}
                }
                let key = self.next_key;
                self.next_key = self.next_key.wrapping_add(1);
                self.entries.push(Entry {
                    key,
                    id: action.clone(),
                    label,
                    server,
                    channel,
                    user,
                });
                Ok(true)
            }
        }
    }

    fn views(&self) -> Vec<ContextActionView> {
        self.entries.iter().map(Entry::view).collect()
    }

    /// After a change: the list to hand to the UI now, or `None` when the last update is too
    /// recent and the change waits for [`Slot::deadline`] (FR-24.8).
    fn update_now(&mut self, now: Instant) -> Option<Vec<ContextActionView>> {
        match self.last_update {
            Some(last) if now < last + UPDATE_GAP => {
                self.pending = true;
                None
            }
            _ => Some(self.take_update(now)),
        }
    }

    fn take_update(&mut self, now: Instant) -> Vec<ContextActionView> {
        self.last_update = Some(now);
        self.pending = false;
        self.views()
    }

    fn deadline(&self) -> Option<Instant> {
        self.last_update
            .filter(|_| self.pending)
            .map(|last| last + UPDATE_GAP)
    }

    /// The checks of FR-24.15 and FR-24.17 before a click is sent; the identifier to send.
    fn check_click(
        &mut self,
        key: u32,
        target: ContextTarget,
        target_exists: bool,
        now: Instant,
    ) -> Result<String, TriggerOutcome> {
        let entry = self
            .entries
            .iter()
            .find(|e| e.key == key && e.fits(target))
            .filter(|_| target_exists)
            .ok_or(TriggerOutcome::Gone)?;
        while self
            .clicks
            .front()
            .is_some_and(|t| now.duration_since(*t) >= CLICK_WINDOW)
        {
            self.clicks.pop_front();
        }
        if self.clicks.len() >= CLICK_LIMIT {
            return Err(TriggerOutcome::TooFast);
        }
        self.clicks.push_back(now);
        Ok(entry.id.clone())
    }
}

/// The entries of every connected server, in memory only.
#[derive(Default)]
pub(crate) struct ContextActions {
    slots: HashMap<ServerId, Slot>,
}

impl ContextActions {
    /// When the next held-back update of the server is due, if one waits.
    pub(crate) fn deadline(&self, server_id: ServerId) -> Option<Instant> {
        self.slots.get(&server_id).and_then(Slot::deadline)
    }
}

/// A `ContextActionModify` from the server.
pub(crate) fn on_change(
    hub: &Mutex<ContextActions>,
    ctx: &SessionCtx,
    change: &ContextActionChange,
    now: Instant,
) {
    let server_id = ctx.server_id;
    let update = {
        let mut hub = lock(hub);
        let slot = hub.slots.entry(server_id).or_default();
        match slot.apply(change) {
            Ok(true) => slot.update_now(now),
            Ok(false) => None,
            Err(ignored) => {
                slot.ignored += 1;
                if ignored != Ignored::Full {
                    tracing::debug!(
                        server_id,
                        ignored = slot.ignored,
                        reason = ignored.reason(),
                        "context action ignored"
                    );
                } else if !slot.full_logged {
                    slot.full_logged = true;
                    tracing::info!(
                        server_id,
                        limit = MAX_ENTRIES,
                        "context action limit reached; further entries ignored"
                    );
                }
                None
            }
        }
    };
    if let Some(actions) = update {
        ctx.events.emit(EngineEvent::ContextActionsChanged(actions));
    }
}

/// The session loop's timer for a held-back update fired.
pub(crate) fn flush(hub: &Mutex<ContextActions>, ctx: &SessionCtx, now: Instant) {
    let update = {
        let mut hub = lock(hub);
        hub.slots
            .get_mut(&ctx.server_id)
            .filter(|slot| slot.pending)
            .map(|slot| slot.take_update(now))
    };
    if let Some(actions) = update {
        ctx.events.emit(EngineEvent::ContextActionsChanged(actions));
    }
}

/// The connection ended: every entry is dropped (FR-24.19). `true` when the server had any, so
/// the caller tells the UI.
pub(crate) fn on_disconnect(hub: &Mutex<ContextActions>, server_id: ServerId) -> bool {
    lock(hub)
        .slots
        .remove(&server_id)
        .is_some_and(|slot| !slot.entries.is_empty())
}

impl Engine {
    /// Sends a click on entry `key` of the server for `target`, after the checks of FR-24.15
    /// and the self-limit of FR-24.17. Only the identifier and the one target are sent.
    pub fn trigger_context_action(
        &self,
        server_id: ServerId,
        key: u32,
        target: ContextTarget,
    ) -> EngineResult<TriggerOutcome> {
        let Ok(ctx) = self.session_ctx_for(server_id) else {
            return Ok(TriggerOutcome::NotConnected);
        };
        let target_exists = ctx.handle.with_state(|s| match target {
            ContextTarget::Server => true,
            ContextTarget::Channel(id) => s.channels.contains_key(&id),
            ContextTarget::Person(session) => s.users.contains_key(&session),
        });
        let checked = lock(self.context_actions_state())
            .slots
            .get_mut(&server_id)
            .ok_or(TriggerOutcome::Gone)
            .and_then(|slot| slot.check_click(key, target, target_exists, Instant::now()));
        let id = match checked {
            Ok(id) => id,
            Err(outcome) => return Ok(outcome),
        };
        let target = match target {
            ContextTarget::Server => ContextActionTarget::Server,
            ContextTarget::Channel(id) => ContextActionTarget::Channel(id),
            ContextTarget::Person(session) => ContextActionTarget::User(session),
        };
        match ctx.handle.send_context_action(&id, target) {
            Ok(()) => Ok(TriggerOutcome::Sent),
            Err(_) => {
                tracing::info!(server_id, "context action not sent: connection closed");
                Ok(TriggerOutcome::NotConnected)
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod engine_tests;

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: u32 = context_action::SERVER | context_action::CHANNEL | context_action::USER;

    fn add(action: &str, text: &str, context: u32) -> ContextActionChange {
        ContextActionChange::Added {
            action: action.into(),
            text: text.into(),
            context,
        }
    }

    fn remove(action: &str) -> ContextActionChange {
        ContextActionChange::Removed {
            action: action.into(),
        }
    }

    fn labels(slot: &Slot) -> Vec<String> {
        slot.views().into_iter().map(|v| v.label).collect()
    }

    #[test]
    fn plain_labels_pass_unchanged() {
        assert_eq!(clean_label("Show stats").as_deref(), Some("Show stats"));
        assert_eq!(clean_label("Q&A && more").as_deref(), Some("Q&A && more"));
    }

    #[test]
    fn html_stays_literal_text() {
        let html = r#"<b>Bold</b> <a href="https://example.org">link</a> <img src="x.png">"#;
        assert_eq!(clean_label(html).as_deref(), Some(html));
        assert_eq!(clean_label("&amp;").as_deref(), Some("&amp;"));
    }

    #[test]
    fn breaks_tabs_and_controls_become_one_space() {
        assert_eq!(clean_label("a\nb\tc\r\nd").as_deref(), Some("a b c d"));
        assert_eq!(clean_label("a\u{7}\u{1b}b").as_deref(), Some("a b"));
        assert_eq!(clean_label("  a    b  ").as_deref(), Some("a b"));
    }

    #[test]
    fn direction_and_zero_width_characters_are_removed() {
        assert_eq!(clean_label("abc\u{202E}def").as_deref(), Some("abcdef"));
        assert_eq!(
            clean_label("\u{2066}x\u{2069}\u{200B}y\u{FEFF}\u{200F}").as_deref(),
            Some("xy")
        );
    }

    #[test]
    fn empty_labels_are_none() {
        assert_eq!(clean_label(""), None);
        assert_eq!(clean_label(" \n\t "), None);
        assert_eq!(clean_label("\u{202E}\u{200B}"), None);
    }

    #[test]
    fn long_labels_are_cut_at_100_characters() {
        let long = "x".repeat(300);
        let cut = clean_label(&long).expect("label");
        assert_eq!(cut, format!("{}…", "x".repeat(100)));
        let exact = "y".repeat(100);
        assert_eq!(clean_label(&exact).as_deref(), Some(exact.as_str()));
    }

    #[test]
    fn cutting_never_splits_a_user_perceived_character() {
        // "e" plus a combining accent is one character on screen.
        let accented = "e\u{301}".repeat(150);
        let cut = clean_label(&accented).expect("label");
        assert_eq!(cut, format!("{}…", "e\u{301}".repeat(100)));
        let family = "👨‍👩‍👧".repeat(120);
        assert_eq!(
            clean_label(&family).expect("label").graphemes(true).count(),
            101
        );
    }

    #[test]
    fn cut_labels_lose_trailing_spaces_before_the_ellipsis() {
        let text = format!("{} tail", "z".repeat(99));
        assert_eq!(
            clean_label(&text).expect("label"),
            format!("{}…", "z".repeat(99))
        );
    }

    #[test]
    fn entries_keep_the_server_order() {
        let mut slot = Slot::default();
        for (id, label) in [("z", "Zebra"), ("a", "Alpha"), ("m", "Mango")] {
            assert_eq!(slot.apply(&add(id, label, context_action::USER)), Ok(true));
        }
        assert_eq!(labels(&slot), ["Zebra", "Alpha", "Mango"]);
    }

    #[test]
    fn places_follow_the_context_bits() {
        let mut slot = Slot::default();
        slot.apply(&add("p", "Ping", ALL | 0x80)).expect("applied");
        let view = &slot.views()[0];
        assert!(view.server && view.channel && view.user);
        slot.apply(&add("c", "Chan", context_action::CHANNEL))
            .expect("applied");
        let view = &slot.views()[1];
        assert!(!view.server && view.channel && !view.user);
    }

    #[test]
    fn a_repeated_identifier_replaces_and_moves_to_the_end() {
        let mut slot = Slot::default();
        slot.apply(&add("s", "Show stats", context_action::USER))
            .expect("applied");
        slot.apply(&add("p", "Ping", ALL)).expect("applied");
        let old_key = slot.views()[0].key;
        slot.apply(&add("s", "Show statistics", context_action::CHANNEL))
            .expect("applied");
        let views = slot.views();
        assert_eq!(labels(&slot), ["Ping", "Show statistics"]);
        assert_ne!(views[1].key, old_key);
        assert!(views[1].channel && !views[1].user);
    }

    #[test]
    fn removal_drops_the_entry_and_unknown_ones_change_nothing() {
        let mut slot = Slot::default();
        slot.apply(&add("s", "Show stats", ALL)).expect("applied");
        assert_eq!(slot.apply(&remove("nope")), Ok(false));
        assert_eq!(slot.apply(&remove("s")), Ok(true));
        assert!(slot.views().is_empty());
    }

    #[test]
    fn invalid_announcements_are_ignored() {
        let mut slot = Slot::default();
        assert_eq!(slot.apply(&add("a", "Label", 0)), Err(Ignored::NoPlace));
        assert_eq!(slot.apply(&add("a", "Label", 0x80)), Err(Ignored::NoPlace));
        assert_eq!(slot.apply(&add("", "Label", ALL)), Err(Ignored::EmptyId));
        assert_eq!(slot.apply(&add("a", " \n ", ALL)), Err(Ignored::EmptyLabel));
        let long_id = "i".repeat(MAX_ID_BYTES + 1);
        assert_eq!(slot.apply(&add(&long_id, "L", ALL)), Err(Ignored::LongId));
        let max_id = "i".repeat(MAX_ID_BYTES);
        assert_eq!(slot.apply(&add(&max_id, "L", ALL)), Ok(true));
        assert_eq!(slot.views().len(), 1);
    }

    #[test]
    fn at_most_30_entries_but_replacing_and_removing_still_work() {
        let mut slot = Slot::default();
        for n in 0..40 {
            let result = slot.apply(&add(&format!("id{n}"), &format!("Entry {n}"), ALL));
            assert_eq!(result.is_ok(), n < 30, "entry {n}");
        }
        assert_eq!(slot.views().len(), MAX_ENTRIES);
        assert_eq!(slot.views()[29].label, "Entry 29");
        assert_eq!(slot.apply(&add("id3", "Renamed", ALL)), Ok(true));
        assert_eq!(slot.views().len(), MAX_ENTRIES);
        assert_eq!(slot.apply(&remove("id0")), Ok(true));
        assert_eq!(slot.apply(&add("new", "New", ALL)), Ok(true));
        assert_eq!(slot.apply(&add("newer", "Newer", ALL)), Err(Ignored::Full));
    }

    #[test]
    fn updates_reach_the_ui_at_most_four_times_a_second() {
        let start = Instant::now();
        let mut slot = Slot::default();
        slot.apply(&add("a", "A", ALL)).expect("applied");
        assert!(slot.update_now(start).is_some());
        assert_eq!(slot.deadline(), None);
        // A flood within the gap is merged into one later update.
        for n in 0..2000 {
            let at = start + Duration::from_micros(n * 100);
            let change = if n % 2 == 0 {
                add("b", "B", ALL)
            } else {
                remove("b")
            };
            slot.apply(&change).expect("applied");
            if at < start + UPDATE_GAP {
                assert!(slot.update_now(at).is_none());
            }
        }
        assert_eq!(slot.deadline(), Some(start + UPDATE_GAP));
        let update = slot.take_update(start + UPDATE_GAP);
        assert_eq!(update.len(), 1, "the final state: B removed");
        assert_eq!(slot.deadline(), None);
        assert!(slot.update_now(start + UPDATE_GAP * 2).is_some());
    }

    #[test]
    fn a_click_needs_a_living_entry_in_the_right_place() {
        let now = Instant::now();
        let mut slot = Slot::default();
        slot.apply(&add("stats", "Show stats", context_action::USER))
            .expect("applied");
        let key = slot.views()[0].key;
        assert_eq!(
            slot.check_click(key, ContextTarget::Person(7), true, now),
            Ok("stats".to_owned())
        );
        assert_eq!(
            slot.check_click(key, ContextTarget::Channel(1), true, now),
            Err(TriggerOutcome::Gone)
        );
        assert_eq!(
            slot.check_click(key, ContextTarget::Person(8), false, now),
            Err(TriggerOutcome::Gone)
        );
        assert_eq!(
            slot.check_click(key + 1, ContextTarget::Person(7), true, now),
            Err(TriggerOutcome::Gone)
        );
        slot.apply(&remove("stats")).expect("applied");
        assert_eq!(
            slot.check_click(key, ContextTarget::Person(7), true, now),
            Err(TriggerOutcome::Gone)
        );
    }

    #[test]
    fn at_most_five_clicks_in_ten_seconds() {
        let start = Instant::now();
        let mut slot = Slot::default();
        slot.apply(&add("ping", "Ping", ALL)).expect("applied");
        let key = slot.views()[0].key;
        let click = |slot: &mut Slot, at: Duration| {
            slot.check_click(key, ContextTarget::Server, true, start + at)
        };
        for n in 0..5 {
            assert!(
                click(&mut slot, Duration::from_secs(n)).is_ok(),
                "click {n}"
            );
        }
        assert_eq!(
            click(&mut slot, Duration::from_secs(5)),
            Err(TriggerOutcome::TooFast)
        );
        assert_eq!(
            click(&mut slot, Duration::from_millis(9_999)),
            Err(TriggerOutcome::TooFast)
        );
        // The first click leaves the window after ten seconds.
        assert!(click(&mut slot, Duration::from_secs(10)).is_ok());
        assert_eq!(
            click(&mut slot, Duration::from_millis(10_500)),
            Err(TriggerOutcome::TooFast)
        );
    }

    #[test]
    fn gone_clicks_do_not_count_against_the_limit() {
        let now = Instant::now();
        let mut slot = Slot::default();
        slot.apply(&add("ping", "Ping", context_action::SERVER))
            .expect("applied");
        let key = slot.views()[0].key;
        for _ in 0..10 {
            let _ = slot.check_click(key, ContextTarget::Channel(0), true, now);
        }
        assert!(
            slot.check_click(key, ContextTarget::Server, true, now)
                .is_ok()
        );
    }

    #[test]
    fn disconnect_drops_everything() {
        let hub = Mutex::new(ContextActions::default());
        lock(&hub)
            .slots
            .entry(1)
            .or_default()
            .apply(&add("a", "A", ALL))
            .expect("applied");
        assert!(on_disconnect(&hub, 1));
        assert!(lock(&hub).slots.is_empty());
        assert!(!on_disconnect(&hub, 1));
    }
}
