//! Edited and deleted chat messages (spec 21): the rules that decide whether a change is
//! carried out, and carrying it out.
//!
//! Everything here is pure logic over the store, with the time passed in (spec 21, section 8):
//! the own commands and the changes other people send go through the same functions, they run
//! in unit tests without a server, and the bot can port them. Who sent a change is checked by
//! the caller with [`is_author`]; this module never looks at a connection.

use mumcord_store::{
    ChangeState, Conversation, PRIVATE_REF_PART, PendingChange, PendingKind, Reported, Store,
    StoredMessage, UnixMillis,
};
use sha2::{Digest, Sha256};

use crate::history_sync::hash::normalize;
use crate::history_sync::images::canonical;
use crate::history_sync::{MAX_BODY, SKEW_MS};
use crate::session::ErrorKind;

/// How long after sending a message can be edited (FR-21.3).
pub const EDIT_LIMIT_MS: UnixMillis = 24 * 60 * 60 * 1000;
/// What receivers allow on top of [`EDIT_LIMIT_MS`], for clocks that disagree and a notice
/// that was on its way (FR-21.18).
pub const EDIT_TOLERANCE_MS: UnixMillis = 5 * 60 * 1000;
/// Prefix that versions the input of [`quote_key`].
const QUOTE_DOMAIN: &[u8] = b"mumcord-quote-v1";
/// Bytes of a reference key and of a quote key.
const KEY_LEN: usize = 16;

/// The names a refusal by the server is stored under in `chat_pending_change.last_error`, and
/// the error kinds they stand for.
const REFUSALS: &[(&str, ErrorKind)] = &[
    ("permissionDenied", ErrorKind::PermissionDenied),
    ("messageTooLarge", ErrorKind::MessageTooLarge),
];

/// What an own change that was not sent yet does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingChangeKind {
    Edit,
    Delete,
}

/// Where an own change that was not sent yet stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingChangeState {
    /// It waits for the connection to the server.
    Waiting,
    /// The server refused it; `error` says why.
    Refused,
    /// An edit that passed the 24-hour limit before it could be sent (FR-21.35). The original
    /// text is shown again until the user dismisses the line.
    Expired,
}

/// An own change that was not sent yet, as the UI shows it (FR-21.33).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingChangeView {
    pub kind: PendingChangeKind,
    pub state: PendingChangeState,
    pub error: Option<ErrorKind>,
}

/// What a change did to a message: the UI patches the message with this id in place. It
/// carries no conversation on purpose, so it also works while the server is not connected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageChange {
    pub message_id: String,
    /// The text to show: the new text while an edit waits to be sent, empty once deleted.
    pub body: String,
    pub edited_at: Option<UnixMillis>,
    pub deleted_at: Option<UnixMillis>,
    /// Quote keys of earlier versions as lower-case hex, at most 8 (FR-21.40).
    pub quote_keys: Vec<String>,
    pub pending: Option<PendingChangeView>,
    /// A change another holder passed on that the author has not confirmed yet (FR-21.19).
    /// A hidden message has `deleted_at` set and an empty `body` until the user shows it.
    pub reported: Option<Reported>,
}

/// A quote as a reply carries it: the quoted person's name and the quoted words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuoteRef {
    pub name: String,
    pub snippet: String,
}

/// Why a change is not carried out. Refused changes of other people are counted, never shown
/// (FR-21.18).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The message is already deleted; a deletion is final (FR-21.10).
    Deleted,
    /// An edit of a message older than the limit (FR-21.3).
    TooOld,
    /// The revision is not newer than the one already applied (FR-21.10, FR-21.23).
    StaleRevision,
    /// The new text is empty.
    Empty,
    /// The new text is larger than a stored message may be (FR-21.9).
    TooLarge,
    /// The message is gone or the write failed.
    Failed,
}

/// The conversation part of reference and quote keys: the channel key (FR-16.24), or the
/// fixed text for a private chat (FR-21.11).
pub fn conversation_part(conversation: &Conversation) -> &str {
    match conversation {
        Conversation::Channel(key) => key,
        Conversation::Private(_) => PRIVATE_REF_PART,
    }
}

/// The quote key of FR-21.40: a fingerprint of the conversation, the quoted author's name and
/// the quote snippet as a reply carries it. A reply whose quote has the key of a deleted or
/// edited message still finds that message once the quoted words themselves are gone.
pub fn quote_key(conversation_part: &str, author_name: &str, snippet: &str) -> [u8; KEY_LEN] {
    let mut sha = Sha256::new();
    for part in [
        QUOTE_DOMAIN,
        conversation_part.as_bytes(),
        author_name.as_bytes(),
        snippet.as_bytes(),
    ] {
        sha.update(part);
        // The zero byte ends each part, so two different splits never hash the same.
        sha.update([0]);
    }
    let digest = sha.finalize();
    let mut key = [0; KEY_LEN];
    key.copy_from_slice(&digest[..KEY_LEN]);
    key
}

/// A key as the UI gets it: lower-case hex.
pub fn key_hex(key: &[u8; KEY_LEN]) -> String {
    use std::fmt::Write as _;
    key.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// Whether two bodies say the same (FR-21.8): saving such an edit changes nothing.
pub fn same_text(a: &str, b: &str) -> bool {
    normalize(a) == normalize(b)
}

/// Whether the sender of a change is the author of a message (FR-21.17): the certificate
/// hash the server reports for the sender equals the stored one. Without a certificate on
/// either side this is never true; a name proves nothing (FR-21.22).
pub fn is_author(stored_cert_hash: Option<&str>, sender_cert_hash: Option<&str>) -> bool {
    matches!((stored_cert_hash, sender_cert_hash), (Some(a), Some(b)) if a == b)
}

/// When a message was sent by the receiver's own clock (FR-21.13). Every client stamps
/// messages with its own clock, so a notice says how old the message is by the author's
/// clock (`author_now - author_sent_at`) and the receiver counts that back from its own.
pub fn expected_time(
    local_now: UnixMillis,
    author_now: UnixMillis,
    author_sent_at: UnixMillis,
) -> UnixMillis {
    local_now.saturating_sub(author_now.saturating_sub(author_sent_at))
}

/// The candidate a change means (FR-21.13, FR-21.15): the one sent nearest to `expected`,
/// within [`SKEW_MS`]. Of two equally near the older one wins, and of two sent in the same
/// millisecond the first, so every client that lists them oldest first picks the same.
pub fn nearest<T>(
    candidates: impl IntoIterator<Item = T>,
    expected: UnixMillis,
    sent_at: impl Fn(&T) -> UnixMillis,
) -> Option<T> {
    candidates
        .into_iter()
        .filter(|c| sent_at(c).abs_diff(expected) <= SKEW_MS.unsigned_abs())
        .min_by_key(|c| (sent_at(c).abs_diff(expected), sent_at(c)))
}

/// The stored message a change names (FR-21.13, FR-21.15): in `conversation`, written with
/// the certificate `author_cert_hash`, with the reference key `key` for its text as originally
/// sent (FR-21.12), nearest to `expected`. `None` when this client does not hold it, which is
/// not an error (FR-21.16).
pub fn find_target(
    store: &Store,
    server: mumcord_store::ServerId,
    conversation: &Conversation,
    author_cert_hash: &str,
    key: &[u8; KEY_LEN],
    expected: UnixMillis,
) -> mumcord_store::Result<Option<StoredMessage>> {
    let candidates = store.messages_by_original_ref(
        server,
        conversation,
        key,
        expected.saturating_sub(SKEW_MS),
        expected.saturating_add(SKEW_MS + 1),
    )?;
    let by_author = candidates.into_iter().filter(|c| {
        is_author(
            c.message.sender_cert_hash.as_deref(),
            Some(author_cert_hash),
        )
    });
    Ok(nearest(by_author, expected, |c| c.message.sent_at))
}

/// What orders two changes of one message (FR-21.23): the higher revision wins, on a tie the
/// later change time, on a further tie the larger reference key of the new text. Every client
/// decides the same way, so two devices that edit at once end with the same text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Revision {
    pub rev: u32,
    pub at: UnixMillis,
    pub key: [u8; KEY_LEN],
}

impl Revision {
    /// The revision a stored message is at; a message that was never edited is at 0.
    pub fn applied(stored: &StoredMessage) -> Self {
        Self {
            rev: stored.change.edit_rev,
            at: stored.change.edited_at.unwrap_or(UnixMillis::MIN),
            key: stored.ref_key.unwrap_or_default(),
        }
    }
}

/// The next revision an own edit of `stored` is sent with.
pub fn next_rev(stored: &StoredMessage) -> u32 {
    stored.change.edit_rev.saturating_add(1)
}

/// Whether a message can no longer be edited at `now` (FR-21.3). The author's own client
/// passes no `tolerance`; receivers pass [`EDIT_TOLERANCE_MS`].
pub fn edit_limit_passed(sent_at: UnixMillis, now: UnixMillis, tolerance: UnixMillis) -> bool {
    now.saturating_sub(sent_at) >= EDIT_LIMIT_MS.saturating_add(tolerance)
}

/// Checks the new text of an edit (FR-21.9): not empty, and at most [`MAX_BODY`] in its
/// stored form without inline pictures. `body` must already be sanitized.
pub fn check_body(body: &str) -> Result<(), Refusal> {
    if body.trim().is_empty() {
        return Err(Refusal::Empty);
    }
    if canonical(body).len() > MAX_BODY {
        return Err(Refusal::TooLarge);
    }
    Ok(())
}

/// Whether the edit `new` of `stored` is carried out at `now` (FR-21.18): the message is not
/// deleted, not older than the limit, and the revision is newer than the applied one. A
/// message only hidden on a passed-on deletion takes its author's edit, which shows it again.
pub fn check_edit(
    stored: &StoredMessage,
    new: &Revision,
    now: UnixMillis,
    tolerance: UnixMillis,
) -> Result<(), Refusal> {
    if stored.change.is_erased() {
        return Err(Refusal::Deleted);
    }
    if edit_limit_passed(stored.message.sent_at, now, tolerance) {
        return Err(Refusal::TooOld);
    }
    if new.rev == 0 || *new <= Revision::applied(stored) {
        return Err(Refusal::StaleRevision);
    }
    Ok(())
}

/// Whether a deletion of `stored` is carried out: any time (FR-21.3), but only once. A message
/// only hidden on a passed-on deletion is not deleted yet (FR-21.19).
pub fn check_deletion(stored: &StoredMessage) -> Result<(), Refusal> {
    if stored.change.is_erased() {
        return Err(Refusal::Deleted);
    }
    Ok(())
}

/// An edit to carry out.
#[derive(Debug, Clone, Copy)]
pub struct Edit<'a> {
    /// The complete new body, already sanitized.
    pub body: &'a str,
    pub rev: u32,
    /// When the author made the change.
    pub at: UnixMillis,
    /// Quote keys of earlier versions to remember (FR-21.40).
    pub quote_keys: &'a [[u8; KEY_LEN]],
}

/// Carries out an edit of `stored` if the rules allow it (FR-21.9, FR-21.18, FR-21.39): the
/// text is replaced in the store and no earlier version is kept. `ref_key` computes the
/// reference key of the new text, which breaks a tie between two edits (FR-21.23).
pub fn apply_edit(
    store: &Store,
    stored: &StoredMessage,
    edit: &Edit<'_>,
    ref_key: mumcord_store::RefKeyFn,
    now: UnixMillis,
    tolerance: UnixMillis,
) -> Result<MessageChange, Refusal> {
    check_body(edit.body)?;
    let new = Revision {
        rev: edit.rev,
        at: edit.at,
        key: ref_key(
            conversation_part(&stored.message.conversation),
            &stored.message.sender_name,
            stored.message.sender_cert_hash.as_deref(),
            edit.body,
        ),
    };
    check_edit(stored, &new, now, tolerance)?;
    let written = store.apply_message_edit(
        stored.message.id,
        edit.body,
        edit.at,
        edit.rev,
        edit.quote_keys,
    );
    written_change(store, stored, written, now)
}

/// Carries out a deletion of `stored` (FR-21.38): the text and everything that depends on it
/// is erased from the store at once and the placeholder stays.
pub fn apply_deletion(
    store: &Store,
    stored: &StoredMessage,
    at: UnixMillis,
    quote_keys: &[[u8; KEY_LEN]],
    now: UnixMillis,
) -> Result<MessageChange, Refusal> {
    check_deletion(stored)?;
    let written = store.apply_message_deletion(stored.message.id, at, quote_keys);
    written_change(store, stored, written, now)
}

/// The state of `stored` after a write, read back from the store.
fn written_change(
    store: &Store,
    stored: &StoredMessage,
    written: mumcord_store::Result<bool>,
    now: UnixMillis,
) -> Result<MessageChange, Refusal> {
    let after = written
        .and_then(|done| {
            if done {
                store.message_for_change(stored.server_id, stored.message.id)
            } else {
                Ok(None)
            }
        })
        .map_err(|e| {
            // The reason only; never the text or who wrote it (FR-21.46).
            tracing::warn!(error = %e, "writing a message change failed");
            Refusal::Failed
        })?;
    after
        .map(|after| message_change(&after, now))
        .ok_or(Refusal::Failed)
}

/// How a pending change shows at `now`. An edit of a message past the edit limit can no
/// longer be sent, whatever kept it from being sent (FR-21.35).
pub fn pending_view(
    pending: &PendingChange,
    sent_at: UnixMillis,
    now: UnixMillis,
) -> PendingChangeView {
    let kind = match pending.kind {
        PendingKind::Edit => PendingChangeKind::Edit,
        PendingKind::Delete => PendingChangeKind::Delete,
    };
    let error = pending.last_error.as_deref().map(|name| {
        REFUSALS
            .iter()
            .find(|(known, _)| *known == name)
            .map_or(ErrorKind::Internal, |(_, kind)| *kind)
    });
    let state = if kind == PendingChangeKind::Edit && edit_limit_passed(sent_at, now, 0) {
        PendingChangeState::Expired
    } else if error.is_some() {
        PendingChangeState::Refused
    } else {
        PendingChangeState::Waiting
    };
    PendingChangeView { kind, state, error }
}

/// What the UI shows of a message with the change state `state`: its pending change, and the
/// text. While an edit waits to be sent the new text is shown; the original stays stored
/// until then, so discarding the edit brings it back. A hidden message shows no text: it is
/// not shown, quoted or shared until the user brings it back (FR-21.19).
pub fn shown(
    body: String,
    sent_at: UnixMillis,
    state: &ChangeState,
    now: UnixMillis,
) -> (String, Option<PendingChangeView>) {
    if state.is_hidden() {
        return (String::new(), None);
    }
    let pending = state
        .pending
        .as_ref()
        .map(|p| (p, pending_view(p, sent_at, now)));
    match pending {
        Some((change, view))
            if view.kind == PendingChangeKind::Edit
                && view.state != PendingChangeState::Expired =>
        {
            (change.new_body.clone().unwrap_or(body), Some(view))
        }
        Some((_, view)) => (body, Some(view)),
        None => (body, None),
    }
}

/// The current state of a stored message as the UI patches it in.
pub fn message_change(stored: &StoredMessage, now: UnixMillis) -> MessageChange {
    let (body, pending) = shown(
        stored.message.body.clone(),
        stored.message.sent_at,
        &stored.change,
        now,
    );
    MessageChange {
        message_id: stored.message.id.to_string(),
        body,
        edited_at: stored.change.edited_at,
        deleted_at: stored.change.deleted_at,
        quote_keys: stored.change.quote_keys.iter().map(key_hex).collect(),
        pending,
        reported: stored.change.reported.clone(),
    }
}

#[cfg(test)]
mod tests {
    use mumcord_store::{NewChatMessage, NewServer, ServerId};

    use super::*;
    use crate::history_sync::v2::refkeys::store_ref_key;

    const HOUR: UnixMillis = 60 * 60 * 1000;
    const MINUTE: UnixMillis = 60 * 1000;

    fn lobby() -> Conversation {
        Conversation::Channel("Lobby".into())
    }

    fn store() -> (tempfile::TempDir, Store, ServerId) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(dir.path()).expect("store");
        store.set_ref_key_fn(store_ref_key);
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
        (dir, store, server)
    }

    fn insert(
        store: &Store,
        server: ServerId,
        conversation: Conversation,
        cert: Option<&str>,
        sent_at: UnixMillis,
        body: &str,
    ) -> StoredMessage {
        let id = store
            .insert_message(
                server,
                &NewChatMessage {
                    conversation,
                    sender_name: "Alice".into(),
                    sender_cert_hash: cert.map(Into::into),
                    sent_at,
                    body: body.into(),
                },
            )
            .expect("insert")
            .expect("id");
        reload(store, server, id)
    }

    fn reload(store: &Store, server: ServerId, id: i64) -> StoredMessage {
        store
            .message_for_change(server, id)
            .expect("read")
            .expect("row")
    }

    fn edit(body: &str, rev: u32, at: UnixMillis) -> Edit<'_> {
        Edit {
            body,
            rev,
            at,
            quote_keys: &[],
        }
    }

    fn key(body: &str) -> [u8; 16] {
        store_ref_key("Lobby", "Alice", Some("aa"), body)
    }

    #[test]
    fn quote_key_vectors() {
        // First 16 bytes of SHA-256 over the four parts, each followed by a zero byte.
        assert_eq!(
            key_hex(&quote_key("Root/Lobby", "Alice", "hello world")),
            "4517bbcbd72dbe1ce962e831e9803329"
        );
        assert_eq!(
            key_hex(&quote_key(PRIVATE_REF_PART, "Bob", "see you at 8")),
            "b4d794bce257adf96970be29e5489440"
        );
        assert_eq!(
            key_hex(&quote_key("", "", "")),
            "d044ad8cc754bf47c77be5b3ef57f55f"
        );
    }

    #[test]
    fn quote_keys_tell_conversation_author_and_words_apart() {
        let base = quote_key("Lobby", "Alice", "hello");
        assert_eq!(base, quote_key("Lobby", "Alice", "hello"));
        assert_ne!(base, quote_key("Games", "Alice", "hello"));
        assert_ne!(base, quote_key("Lobby", "Bob", "hello"));
        assert_ne!(base, quote_key("Lobby", "Alice", "hello!"));
        // The zero byte after each part keeps different splits apart.
        assert_ne!(
            quote_key("Lobby", "Al", "icehello"),
            quote_key("Lobby", "Alice", "hello")
        );
        assert_eq!(conversation_part(&lobby()), "Lobby");
        assert_eq!(
            conversation_part(&Conversation::Private("bb".into())),
            "private"
        );
    }

    #[test]
    fn the_private_reference_key_uses_the_fixed_conversation_part() {
        let (_dir, store, server) = store();
        let bob = Conversation::Private("bb".into());
        let stored = insert(&store, server, bob, Some("aa"), 1000, "hi");
        assert_eq!(
            stored.ref_key,
            Some(store_ref_key(PRIVATE_REF_PART, "Alice", Some("aa"), "hi"))
        );
    }

    #[test]
    fn unchanged_text_is_detected_after_normalizing() {
        assert!(same_text("hello  world", "<p>hello world</p>"));
        assert!(same_text("a &amp; b", "a & b"));
        assert!(!same_text("hello world", "hello world!"));
    }

    #[test]
    fn only_the_same_certificate_makes_an_author() {
        assert!(is_author(Some("aa"), Some("aa")));
        assert!(!is_author(Some("aa"), Some("bb")));
        // A guest is known by name only, and a name can be taken by someone else.
        assert!(!is_author(None, None));
        assert!(!is_author(None, Some("aa")));
        assert!(!is_author(Some("aa"), None));
    }

    #[test]
    fn the_expected_time_bridges_clocks_that_disagree() {
        // The author's clock is an hour ahead; the message is 93 seconds old.
        let author_now = 10 * HOUR;
        let author_sent = author_now - 93_000;
        let local_now = 9 * HOUR;
        assert_eq!(
            expected_time(local_now, author_now, author_sent),
            local_now - 93_000
        );
    }

    #[test]
    fn the_nearest_candidate_within_five_seconds_wins() {
        let times = [1000, 4000, 20_000];
        let pick = |expected| nearest(times, expected, |t| *t);
        assert_eq!(pick(1200), Some(1000));
        assert_eq!(pick(3000), Some(4000));
        // Equally near: the older one.
        assert_eq!(pick(2500), Some(1000));
        assert_eq!(pick(25_000), Some(20_000));
        assert_eq!(pick(25_001), None);
        assert_eq!(pick(12_000), None);
        // Sent in the same millisecond: the first listed.
        let twins = [("first", 500), ("second", 500)];
        assert_eq!(nearest(twins, 500, |t| t.1).map(|t| t.0), Some("first"));
    }

    #[test]
    fn the_same_text_sent_twice_is_told_apart_by_time() {
        let (_dir, store, server) = store();
        let now = 50 * HOUR;
        // More than five seconds apart.
        let early = insert(&store, server, lobby(), Some("aa"), now - 60_000, "ok");
        let late = insert(&store, server, lobby(), Some("aa"), now - 30_000, "ok");
        let find = |expected| {
            find_target(&store, server, &lobby(), "aa", &key("ok"), expected)
                .expect("find")
                .map(|m| m.message.id)
        };
        assert_eq!(find(now - 60_300), Some(early.message.id));
        assert_eq!(find(now - 29_000), Some(late.message.id));
        assert_eq!(find(now - 45_000), None, "more than five seconds from both");
        // The receiver's clock differs from the author's: only the age counts.
        let author_now = now + 7 * HOUR;
        let expected = expected_time(now, author_now, author_now - 30_400);
        assert_eq!(find(expected), Some(late.message.id));
    }

    #[test]
    fn twins_within_five_seconds_go_to_the_nearest_and_on_a_tie_to_the_older() {
        let (_dir, store, server) = store();
        let first = insert(&store, server, lobby(), Some("aa"), 100_000, "ok");
        let second = insert(&store, server, lobby(), Some("aa"), 102_000, "ok");
        let find = |expected| {
            find_target(&store, server, &lobby(), "aa", &key("ok"), expected)
                .expect("find")
                .map(|m| m.message.id)
        };
        assert_eq!(find(100_400), Some(first.message.id));
        assert_eq!(find(101_900), Some(second.message.id));
        assert_eq!(find(101_000), Some(first.message.id), "tie: the older");
    }

    #[test]
    fn a_change_finds_only_the_authors_message_in_that_conversation() {
        let (_dir, store, server) = store();
        let games = Conversation::Channel("Games".into());
        let own = insert(&store, server, lobby(), Some("aa"), 1000, "ok");
        insert(&store, server, lobby(), Some("bb"), 1001, "ok");
        insert(&store, server, lobby(), None, 1002, "ok");
        insert(&store, server, games.clone(), Some("aa"), 1000, "ok");
        let find = |conversation: &Conversation, cert: &str, k: [u8; 16]| {
            find_target(&store, server, conversation, cert, &k, 1000)
                .expect("find")
                .map(|m| m.message.id)
        };
        assert_eq!(find(&lobby(), "aa", key("ok")), Some(own.message.id));
        // Another person's notice names its key with its own certificate: it finds only its
        // own message, never someone else's with the same words.
        let others = store_ref_key("Lobby", "Alice", Some("bb"), "ok");
        assert_ne!(find(&lobby(), "bb", others), Some(own.message.id));
        assert_eq!(find(&lobby(), "bb", key("ok")), None, "not the author");
        assert_eq!(find(&lobby(), "cc", key("ok")), None);
        // A guest's key is found for nobody: there is no certificate to check.
        let guest = store_ref_key("Lobby", "Alice", None, "ok");
        assert_eq!(find(&lobby(), "aa", guest), None);
        assert_eq!(
            find(&games, "aa", key("ok")),
            None,
            "the key covers the channel"
        );
    }

    #[test]
    fn a_change_names_the_original_text_also_after_edits() {
        let (_dir, store, server) = store();
        let now = 1000 + MINUTE;
        let stored = insert(&store, server, lobby(), Some("aa"), 1000, "first");
        apply_edit(
            &store,
            &stored,
            &edit("second", 1, now),
            store_ref_key,
            now,
            0,
        )
        .expect("edit");
        let found = find_target(&store, server, &lobby(), "aa", &key("first"), 1000)
            .expect("find")
            .expect("target");
        assert_eq!(found.message.body, "second");
        assert_eq!(
            find_target(&store, server, &lobby(), "aa", &key("second"), 1000).expect("find"),
            None
        );
    }

    #[test]
    fn edits_stop_after_24_hours_and_receivers_allow_five_minutes_more() {
        let sent = 1_000_000;
        assert!(!edit_limit_passed(sent, sent + 24 * HOUR - 1, 0));
        assert!(edit_limit_passed(sent, sent + 24 * HOUR, 0));
        let tolerance = EDIT_TOLERANCE_MS;
        assert!(!edit_limit_passed(
            sent,
            sent + 24 * HOUR + 5 * MINUTE - 1,
            tolerance
        ));
        assert!(edit_limit_passed(
            sent,
            sent + 24 * HOUR + 5 * MINUTE,
            tolerance
        ));
        // A clock set back does not lock a message.
        assert!(!edit_limit_passed(sent, sent - HOUR, 0));

        let (_dir, store, server) = store();
        let stored = insert(&store, server, lobby(), Some("aa"), sent, "old");
        let late = sent + 24 * HOUR + MINUTE;
        assert_eq!(
            apply_edit(
                &store,
                &stored,
                &edit("new", 1, late),
                store_ref_key,
                late,
                0
            ),
            Err(Refusal::TooOld)
        );
        assert!(
            apply_edit(
                &store,
                &stored,
                &edit("new", 1, late),
                store_ref_key,
                late,
                EDIT_TOLERANCE_MS
            )
            .is_ok()
        );
        // Deleting has no limit.
        let stored = reload(&store, server, stored.message.id);
        assert!(apply_deletion(&store, &stored, late * 9, &[], late * 9).is_ok());
    }

    #[test]
    fn the_higher_revision_wins_then_the_later_time_then_the_larger_key() {
        let rev = |rev, at, key: u8| Revision {
            rev,
            at,
            key: [key; 16],
        };
        assert!(rev(2, 10, 0) > rev(1, 99, 9));
        assert!(rev(2, 11, 0) > rev(2, 10, 9));
        assert!(rev(2, 10, 5) > rev(2, 10, 4));
        assert!(
            rev(2, 10, 5) <= rev(2, 10, 5),
            "the same change twice is not newer"
        );
    }

    #[test]
    fn revision_rules_decide_which_edit_is_applied() {
        let (_dir, store, server) = store();
        let now = 1000 + MINUTE;
        let id = insert(&store, server, lobby(), Some("aa"), 1000, "v0")
            .message
            .id;
        let try_edit = |body: &str, rev: u32, at: UnixMillis| {
            let stored = reload(&store, server, id);
            apply_edit(&store, &stored, &edit(body, rev, at), store_ref_key, now, 0)
                .map(|change| change.body)
        };
        assert_eq!(
            try_edit("v?", 0, 2000),
            Err(Refusal::StaleRevision),
            "revisions start at 1"
        );
        assert_eq!(try_edit("v2", 2, 2000), Ok("v2".into()));
        assert_eq!(try_edit("v1", 1, 3000), Err(Refusal::StaleRevision));
        assert_eq!(
            try_edit("v2", 2, 2000),
            Err(Refusal::StaleRevision),
            "a repeat"
        );
        assert_eq!(try_edit("v2 earlier", 2, 1999), Err(Refusal::StaleRevision));
        assert_eq!(try_edit("v2 later", 2, 2001), Ok("v2 later".into()));
        // Same revision and time on two devices: the larger key of the new text wins.
        let (small, large) = if key("tie a") < key("tie b") {
            ("tie a", "tie b")
        } else {
            ("tie b", "tie a")
        };
        assert_eq!(try_edit(small, 3, 5000), Ok(small.into()));
        assert_eq!(try_edit(large, 3, 5000), Ok(large.into()));
        assert_eq!(try_edit(small, 3, 5000), Err(Refusal::StaleRevision));
        let stored = reload(&store, server, id);
        assert_eq!(stored.change.edit_rev, 3);
        assert_eq!(next_rev(&stored), 4);
        assert_eq!(stored.change.edited_at, Some(5000));
    }

    #[test]
    fn an_edit_must_have_text_within_the_size_limit() {
        assert_eq!(check_body("  \n"), Err(Refusal::Empty));
        assert_eq!(check_body(&"x".repeat(MAX_BODY)), Ok(()));
        assert_eq!(
            check_body(&"x".repeat(MAX_BODY + 1)),
            Err(Refusal::TooLarge)
        );
        // Inline pictures do not count: they travel and are compared as references.
        let mut png =
            crate::people::base64_decode(crate::history_sync::images::TEST_PNG).expect("png");
        png.resize(png.len() + 2 * MAX_BODY, 0);
        let picture = format!(
            r#"caption <img src="data:image/png;base64,{}">"#,
            crate::people::base64(&png)
        );
        assert!(picture.len() > MAX_BODY);
        assert_eq!(check_body(&picture), Ok(()));

        let (_dir, store, server) = store();
        let stored = insert(&store, server, lobby(), Some("aa"), 1000, "text");
        assert_eq!(
            apply_edit(&store, &stored, &edit("", 1, 2000), store_ref_key, 2000, 0),
            Err(Refusal::Empty)
        );
        assert_eq!(
            reload(&store, server, stored.message.id).message.body,
            "text"
        );
    }

    #[test]
    fn a_deleted_message_takes_no_more_changes() {
        let (_dir, store, server) = store();
        let stored = insert(&store, server, lobby(), Some("aa"), 1000, "secret");
        let quote = quote_key("Lobby", "Alice", "secret");
        let change = apply_deletion(&store, &stored, 2000, &[quote], 2000).expect("delete");
        assert_eq!(
            change,
            MessageChange {
                message_id: stored.message.id.to_string(),
                body: String::new(),
                edited_at: None,
                deleted_at: Some(2000),
                quote_keys: vec![key_hex(&quote)],
                pending: None,
                reported: None,
            }
        );
        let deleted = reload(&store, server, stored.message.id);
        assert_eq!(
            apply_edit(
                &store,
                &deleted,
                &edit("back", 9, 3000),
                store_ref_key,
                3000,
                0
            ),
            Err(Refusal::Deleted)
        );
        assert_eq!(
            apply_deletion(&store, &deleted, 3000, &[], 3000),
            Err(Refusal::Deleted)
        );
        // A caller that still holds the row from before the deletion writes nothing either.
        assert_eq!(
            apply_deletion(&store, &stored, 3000, &[], 3000),
            Err(Refusal::Failed)
        );
        // The deleted message is still found, so a repeated notice is recognised as such.
        let found = find_target(&store, server, &lobby(), "aa", &key("secret"), 1000)
            .expect("find")
            .expect("placeholder");
        assert_eq!(found.change.deleted_at, Some(2000));
    }

    fn pending(kind: PendingKind, last_error: Option<&str>) -> PendingChange {
        PendingChange {
            message_id: 1,
            kind,
            new_body: (kind == PendingKind::Edit).then(|| "new".into()),
            rev: 1,
            created_at: 5,
            quote_key: None,
            last_error: last_error.map(Into::into),
        }
    }

    #[test]
    fn a_pending_change_waits_is_refused_or_expires() {
        let sent = 1000;
        let soon = sent + HOUR;
        let view = |kind, error, now| pending_view(&pending(kind, error), sent, now);
        assert_eq!(
            view(PendingKind::Edit, None, soon),
            PendingChangeView {
                kind: PendingChangeKind::Edit,
                state: PendingChangeState::Waiting,
                error: None,
            }
        );
        assert_eq!(
            view(PendingKind::Edit, Some("permissionDenied"), soon),
            PendingChangeView {
                kind: PendingChangeKind::Edit,
                state: PendingChangeState::Refused,
                error: Some(ErrorKind::PermissionDenied),
            }
        );
        assert_eq!(
            view(PendingKind::Delete, Some("something new"), soon).error,
            Some(ErrorKind::Internal)
        );
        // FR-21.35: an edit that was not sent within 24 hours is over, refused or not.
        let late = sent + 24 * HOUR;
        assert_eq!(
            view(PendingKind::Edit, None, late - 1).state,
            PendingChangeState::Waiting
        );
        assert_eq!(
            view(PendingKind::Edit, None, late).state,
            PendingChangeState::Expired
        );
        assert_eq!(
            view(PendingKind::Edit, Some("messageTooLarge"), late).state,
            PendingChangeState::Expired
        );
        // A deletion has no time limit and keeps waiting.
        assert_eq!(
            view(PendingKind::Delete, None, late * 9).state,
            PendingChangeState::Waiting
        );
    }

    #[test]
    fn a_pending_edit_shows_the_new_text_until_it_expires() {
        let state = |change| ChangeState {
            pending: Some(change),
            ..ChangeState::default()
        };
        let sent = 1000;
        let (body, view) = shown(
            "old".into(),
            sent,
            &state(pending(PendingKind::Edit, None)),
            sent + HOUR,
        );
        assert_eq!(body, "new");
        assert_eq!(view.map(|v| v.state), Some(PendingChangeState::Waiting));
        let (body, view) = shown(
            "old".into(),
            sent,
            &state(pending(PendingKind::Edit, None)),
            sent + 24 * HOUR,
        );
        assert_eq!(body, "old", "others see the original text");
        assert_eq!(view.map(|v| v.state), Some(PendingChangeState::Expired));
        let (body, view) = shown(
            String::new(),
            sent,
            &state(pending(PendingKind::Delete, None)),
            sent + HOUR,
        );
        assert_eq!(body, "");
        assert_eq!(view.map(|v| v.kind), Some(PendingChangeKind::Delete));
        assert_eq!(
            shown("old".into(), sent, &ChangeState::default(), sent),
            ("old".into(), None)
        );
    }
}
