//! Sending and receiving text messages (FR-1.28–1.30).

use mumcord_engine::{ChatMessageView, Engine, EngineError};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{State, WebviewWindow};
use tauri_specta::Event;

use super::file_dialog::{SaveDialog, pick_save_path};
use super::types::{
    ApiError, ApiResult, ChannelId, Conversation, ErrorCode, ServerId, SessionId,
    to_engine_server_id,
};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    /// Locally unique id; also the paging cursor for `history_load`.
    pub id: String,
    pub conversation: Conversation,
    pub sender_name: String,
    pub sender_cert_hash: Option<String>,
    /// Sender's session while still connected; `null` for history entries.
    pub sender_session: Option<SessionId>,
    /// True for messages the own user sent.
    pub own: bool,
    /// Local receive (or send) time, RFC 3339.
    pub sent_at: String,
    /// Sanitized HTML; the UI sanitizes again before rendering.
    pub body: String,
    /// Links whose preview card was dismissed by the user (`preview_dismiss`).
    pub dismissed_previews: Vec<String>,
    /// Name of the person whose history this message was synced from (FR-1.60); `null` for
    /// messages received or sent here. Show "from ‹name›'s history".
    pub synced_from: Option<String>,
    /// `synced_from` did not receive the message live but had it from someone else's history
    /// (spec 16 FR-16.52). Show "passed on by ‹name›" instead of "from ‹name›'s history".
    pub passed_on: bool,
    /// The file card of a file offer (spec 07); show it instead of the plain `body` line.
    pub file: Option<super::files::FileCard>,
    /// When the text was last edited (spec 21), RFC 3339; `null` for a message that never was.
    /// Show the "(edited)" marker.
    pub edited_at: Option<String>,
    /// When the message was deleted, RFC 3339. The message is then the placeholder "Message
    /// deleted": `body` is empty and `file` is `null`.
    pub deleted_at: Option<String>,
    /// Quote keys of earlier versions of the message (lower-case hex, at most 8). A reply whose
    /// quote has one of these keys (`quote_keys`) quotes this message (FR-21.40).
    pub quote_keys: Vec<String>,
    /// An own change that was not sent yet (FR-21.33). While an edit waits, `body` is the new
    /// text.
    pub pending: Option<PendingChange>,
    /// A change another person's history passed on that the author's Mumcord has not
    /// confirmed yet (spec 21 FR-21.19); `null` otherwise.
    pub reported: Option<ReportedChange>,
    /// The reaction chips under the message (spec 27), in the order to show them; empty for a
    /// deleted or hidden message.
    pub reactions: Vec<Reaction>,
}

/// One reaction chip: an emoji and who reacted with it (spec 27 section 5.3, 5.4).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct Reaction {
    /// The fully-qualified emoji.
    pub emoji: String,
    pub count: u32,
    /// Whether the user's own reaction is among them: tint the chip.
    pub own: bool,
    /// Who reacted: the user first (show "You"), then the others in the order they reacted.
    /// Names are plain text from the server.
    pub reactors: Vec<Reactor>,
    /// Holders whose history some of these reactions came from; show "Some reactions are
    /// from ‹first›'s history." when not empty.
    pub reporters: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct Reactor {
    pub name: String,
    pub own: bool,
}

impl From<mumcord_engine::react::ReactionView> for Reaction {
    fn from(v: mumcord_engine::react::ReactionView) -> Self {
        Self {
            emoji: v.emoji,
            count: v.count,
            own: v.own,
            reactors: v
                .reactors
                .into_iter()
                .map(|r| Reactor {
                    name: r.name,
                    own: r.own,
                })
                .collect(),
            reporters: v.reporters,
        }
    }
}

/// The reactions on a stored message changed (spec 27): replace its chips in every list that
/// shows it. Never notify, sound, count as unread or announce it (FR-27.59).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ReactionsChanged {
    pub server_id: ServerId,
    pub message_id: String,
    pub reactions: Vec<Reaction>,
}

/// Adds (`add` true) or removes the user's reaction `emoji` on a stored message (spec 27).
/// It shows at once; other Mumcord clients get the final state a second after the last click.
/// Returns the message's chips. Fails with `notConnected` while the server is not connected,
/// `notFound` for an unknown message or one that was not stored (`tmp-` id), and
/// `invalidInput` for a deleted message, anything that is not one emoji, and a reaction over
/// the limits (20 different emoji per message, 10 per person).
#[tauri::command]
pub async fn message_react(
    engine: State<'_, Engine>,
    server_id: ServerId,
    message_id: String,
    emoji: String,
    add: bool,
) -> ApiResult<Vec<Reaction>> {
    Ok(engine
        .message_react(to_engine_server_id(server_id), &message_id, &emoji, add)?
        .into_iter()
        .map(Into::into)
        .collect())
}

/// What a change passed on by someone else's history did (spec 21 FR-21.19).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum ReportedChangeKind {
    /// The message is hidden: it shows as deleted (`deletedAt` is set, `body` is empty), and
    /// "Show message" (`message_show_reported`) brings it back.
    Deletion,
    /// The message was edited while the user was away; it still shows the text the user
    /// received, with the "(edited)" marker.
    Edit,
}

/// A change passed on by someone else's history that the author has not confirmed yet.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReportedChange {
    pub kind: ReportedChangeKind,
    /// Display name of the person whose history passed it on.
    pub by: String,
}

impl From<mumcord_engine::store::Reported> for ReportedChange {
    fn from(v: mumcord_engine::store::Reported) -> Self {
        use mumcord_engine::store::ReportedKind;
        Self {
            kind: match v.kind {
                ReportedKind::Deletion => ReportedChangeKind::Deletion,
                ReportedKind::Edit => ReportedChangeKind::Edit,
            },
            by: v.by,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct MessageReceived {
    pub server_id: ServerId,
    pub message: ChatMessage,
}

/// What an own change that was not sent yet does.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PendingChangeKind {
    Edit,
    Delete,
}

/// Where an own change that was not sent yet stands.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PendingChangeState {
    /// It waits for the connection to the server and is sent without a click.
    Waiting,
    /// The server refused it; `error` says why. "Retry" sends it again.
    Refused,
    /// An edit that was not sent within 24 hours (FR-21.35): `body` is the original text again.
    /// Show "This edit was not sent in time. Others see the original text." until the user
    /// dismisses it with `message_change_discard`.
    Expired,
}

/// An own edit or deletion that was not sent yet (spec 21, section 4.6).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PendingChange {
    pub kind: PendingChangeKind,
    pub state: PendingChangeState,
    /// Why the server refused the change; `null` unless `state` is `refused`.
    pub error: Option<ErrorCode>,
}

/// What a change did to a message. Patch the message with this id in place, in every list
/// that shows it; a message that is not loaded needs nothing.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct MessageChange {
    pub message_id: String,
    /// The text to show: the new text while an edit waits to be sent, empty once deleted.
    pub body: String,
    pub edited_at: Option<String>,
    pub deleted_at: Option<String>,
    pub quote_keys: Vec<String>,
    pub pending: Option<PendingChange>,
    pub reported: Option<ReportedChange>,
}

/// A stored message was edited or deleted, or its pending change moved on (spec 21): by the
/// user, or by its author on another device. Never notify for it and never count it as unread
/// (FR-21.41).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct MessageChanged {
    pub server_id: ServerId,
    pub change: MessageChange,
}

/// A quote as a reply carries it: the quoted person's name and the quote text exactly as
/// `reply.ts` builds it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct QuoteRef {
    pub name: String,
    pub snippet: String,
}

impl From<mumcord_engine::PendingChangeView> for PendingChange {
    fn from(v: mumcord_engine::PendingChangeView) -> Self {
        use mumcord_engine::{PendingChangeKind as Kind, PendingChangeState as State};
        Self {
            kind: match v.kind {
                Kind::Edit => PendingChangeKind::Edit,
                Kind::Delete => PendingChangeKind::Delete,
            },
            state: match v.state {
                State::Waiting => PendingChangeState::Waiting,
                State::Refused => PendingChangeState::Refused,
                State::Expired => PendingChangeState::Expired,
            },
            error: v
                .error
                .map(|kind| ApiError::from(EngineError::new(kind, String::new())).code),
        }
    }
}

impl From<mumcord_engine::MessageChange> for MessageChange {
    fn from(v: mumcord_engine::MessageChange) -> Self {
        Self {
            message_id: v.message_id,
            body: v.body,
            edited_at: v.edited_at.map(rfc3339),
            deleted_at: v.deleted_at.map(rfc3339),
            quote_keys: v.quote_keys,
            pending: v.pending.map(Into::into),
            reported: v.reported.map(Into::into),
        }
    }
}

/// "Show message" (spec 21 FR-21.20): brings back a message that is hidden because someone
/// else's history reported it deleted (`reported.kind` is `deletion`). Fails with
/// `invalidInput` for a message that is not hidden and `notFound` for an unknown one.
#[tauri::command]
pub async fn message_show_reported(
    engine: State<'_, Engine>,
    server_id: ServerId,
    message_id: String,
) -> ApiResult<MessageChange> {
    Ok(engine
        .message_show_reported(to_engine_server_id(server_id), &message_id)?
        .into())
}

/// Replaces the text of an own message (spec 21). `html` is the complete new body: the kept
/// quote block and pictures plus the newly typed text, converted like a new message.
/// `quote_snippet` is the quote text a reply to the version being replaced carries (as
/// `reply.ts` builds it), or `null` if that version has no quotable text. Works on stored
/// messages also while the server is not connected. Text that says the same as before changes
/// nothing and returns the message as it is. Fails with `permissionDenied` for a message that
/// is not the user's own, `invalidInput` for empty text, a deleted message or one sent more
/// than 24 hours ago, `messageTooLarge` above the limits of a new message and `notFound` for
/// an unknown message or one that was not stored (`tmp-` id).
#[tauri::command]
pub async fn edit_message(
    engine: State<'_, Engine>,
    server_id: ServerId,
    message_id: String,
    html: String,
    quote_snippet: Option<String>,
) -> ApiResult<MessageChange> {
    Ok(engine
        .edit_message(
            to_engine_server_id(server_id),
            &message_id,
            &html,
            quote_snippet.as_deref(),
        )?
        .into())
}

/// Deletes an own message (spec 21), at any time: its text, pictures and file card are erased
/// here at once and the placeholder stays. `quote_snippet` is the quote text a reply to the
/// message carries, or `null`. Works on stored messages also while the server is not
/// connected. Fails like `edit_message`; a second deletion gives `invalidInput`.
#[tauri::command]
pub async fn delete_message(
    engine: State<'_, Engine>,
    server_id: ServerId,
    message_id: String,
    quote_snippet: Option<String>,
) -> ApiResult<MessageChange> {
    Ok(engine
        .delete_message(
            to_engine_server_id(server_id),
            &message_id,
            quote_snippet.as_deref(),
        )?
        .into())
}

/// "Retry": sends the pending change of a message again (FR-21.34). Fails with `notConnected`
/// while the server is not connected (the change keeps waiting), `notFound` without a pending
/// change and `invalidInput` for an edit that was not sent in time.
#[tauri::command]
pub async fn message_change_retry(
    engine: State<'_, Engine>,
    server_id: ServerId,
    message_id: String,
) -> ApiResult<MessageChange> {
    Ok(engine
        .message_change_retry(to_engine_server_id(server_id), &message_id)?
        .into())
}

/// "Discard edit": drops the pending edit of a message, which then shows the text other people
/// still see (FR-21.34); also dismisses an edit that was not sent in time (FR-21.35). Fails
/// with `notFound` without a pending change and `invalidInput` for a pending deletion, which
/// cannot be taken back.
#[tauri::command]
pub async fn message_change_discard(
    engine: State<'_, Engine>,
    server_id: ServerId,
    message_id: String,
) -> ApiResult<MessageChange> {
    Ok(engine
        .message_change_discard(to_engine_server_id(server_id), &message_id)?
        .into())
}

/// The quote key of each quote in `conversation` (lower-case hex), in the order given
/// (FR-21.40). Compare them with the `quoteKeys` of messages: a match is the message a reply
/// quotes, also once its text was edited or deleted. Fails with `notConnected` for a channel
/// while the server is not connected.
#[tauri::command]
pub async fn quote_keys(
    engine: State<'_, Engine>,
    server_id: ServerId,
    conversation: Conversation,
    quotes: Vec<QuoteRef>,
) -> ApiResult<Vec<String>> {
    let quotes: Vec<mumcord_engine::QuoteRef> = quotes
        .into_iter()
        .map(|q| mumcord_engine::QuoteRef {
            name: q.name,
            snippet: q.snippet,
        })
        .collect();
    Ok(engine.quote_keys(
        to_engine_server_id(server_id),
        &conversation.into(),
        &quotes,
    )?)
}

/// Sends Mumble-compatible HTML (the UI converts Markdown and scales images).
/// Waits briefly for the server's refusal (FR-2.47). Fails with `messageTooLarge` above the
/// server limit or `permissionDenied` (the message is then not stored).
#[tauri::command]
pub async fn send_channel_message(
    engine: State<'_, Engine>,
    server_id: ServerId,
    channel_id: ChannelId,
    html: String,
) -> ApiResult<ChatMessage> {
    Ok(engine
        .send_channel_message(to_engine_server_id(server_id), channel_id, &html)
        .await?
        .into())
}

#[tauri::command]
pub async fn send_private_message(
    engine: State<'_, Engine>,
    server_id: ServerId,
    session: SessionId,
    html: String,
) -> ApiResult<ChatMessage> {
    Ok(engine
        .send_private_message(to_engine_server_id(server_id), session, &html)
        .await?
        .into())
}

impl From<ChatMessageView> for ChatMessage {
    fn from(v: ChatMessageView) -> Self {
        Self {
            id: v.id,
            conversation: v.conversation.into(),
            sender_name: v.sender_name,
            sender_cert_hash: v.sender_cert_hash,
            sender_session: v.sender_session,
            own: v.own,
            sent_at: rfc3339(v.sent_at),
            body: v.body,
            dismissed_previews: v.dismissed_previews,
            synced_from: v.synced_from,
            passed_on: v.passed_on,
            file: v.file.map(Into::into),
            edited_at: v.edited_at.map(rfc3339),
            deleted_at: v.deleted_at.map(rfc3339),
            quote_keys: v.quote_keys,
            pending: v.pending.map(Into::into),
            reported: v.reported.map(Into::into),
            reactions: v.reactions.into_iter().map(Into::into).collect(),
        }
    }
}

/// Unix milliseconds as RFC 3339 in UTC, e.g. `2026-10-24T08:15:30.250Z`.
pub(crate) fn rfc3339(millis: i64) -> String {
    let secs = millis.div_euclid(1000);
    let ms = millis.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (H. Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        tod / 3600,
        tod % 3600 / 60,
        tod % 60
    )
}

/// Asks where to save the image of a `data:` URL and writes it there (the viewer's "Save image",
/// FR-1.56). The data is already in the UI, so nothing is fetched again. Returns false when the
/// user cancelled the save dialog.
#[tauri::command]
pub async fn save_image(
    window: WebviewWindow,
    dialog: SaveDialog,
    data_url: String,
) -> ApiResult<bool> {
    let bytes = limited_image_bytes(&data_url)?;
    write_picked(pick_save_path(&window, dialog).await?, &bytes)
}

/// Writes `contents` where the save dialog pointed; `None` (the dialog was cancelled) writes
/// nothing and gives false.
fn write_picked(path: Option<std::path::PathBuf>, contents: &[u8]) -> ApiResult<bool> {
    let Some(path) = path else {
        return Ok(false);
    };
    std::fs::write(&path, contents).map_err(|err| ApiError::new(ErrorCode::Io, err.to_string()))?;
    Ok(true)
}

/// Largest image "Copy image" and "Save image" take (issue #115): well above the largest
/// full-size image Mumcord users share, small enough that decoding stays quick.
pub(crate) const MAX_IMAGE_BYTES: usize = 50 * 1024 * 1024;

/// Width or height above which "Copy image" refuses to decode: the clipboard gets raw pixels.
const MAX_COPY_EDGE: u32 = 16_384;

/// Memory the decoder may use for one copied image.
const MAX_COPY_ALLOC: u64 = 512 * 1024 * 1024;

/// The bytes of an image `data:` URL, refused with `messageTooLarge` above `MAX_IMAGE_BYTES`.
fn limited_image_bytes(data_url: &str) -> Result<Vec<u8>, ApiError> {
    let too_large = || ApiError::new(ErrorCode::MessageTooLarge, "image too large");
    // Base64 needs 4 characters per 3 bytes; checked before decoding anything.
    if data_url.len() / 4 * 3 > MAX_IMAGE_BYTES + 3 {
        return Err(too_large());
    }
    let bytes = decode_image_data_url(data_url)?;
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(too_large());
    }
    Ok(bytes)
}

/// The pixels of an image `data:` URL for the clipboard. Clipboards rarely take animations, so
/// a GIF gives its first frame.
fn clipboard_pixels(data_url: &str) -> Result<tauri::image::Image<'static>, ApiError> {
    let bytes = limited_image_bytes(data_url)?;
    let invalid = || ApiError::new(ErrorCode::InvalidInput, "not a readable image");
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| invalid())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_COPY_EDGE);
    limits.max_image_height = Some(MAX_COPY_EDGE);
    limits.max_alloc = Some(MAX_COPY_ALLOC);
    reader.limits(limits);
    let decoded = reader.decode().map_err(|err| match err {
        image::ImageError::Limits(_) => {
            ApiError::new(ErrorCode::MessageTooLarge, "image too large")
        }
        _ => invalid(),
    })?;
    let rgba = decoded.into_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(tauri::image::Image::new_owned(
        rgba.into_raw(),
        width,
        height,
    ))
}

/// Puts the image of a `data:` URL on the system clipboard as image data ("Copy image", issue
/// #115). Fails with `messageTooLarge` above the size limits, `invalidInput` when the data is not
/// a readable image and `io` when the clipboard does not take it.
#[tauri::command]
pub async fn copy_image(app: tauri::AppHandle, data_url: String) -> ApiResult<()> {
    use tauri_plugin_clipboard_manager::ClipboardExt as _;
    let pixels = clipboard_pixels(&data_url).inspect_err(|e| {
        tracing::warn!(code = ?e.code, "copying an image failed");
    })?;
    app.clipboard().write_image(&pixels).map_err(|_| {
        tracing::warn!("the clipboard did not take the copied image");
        ApiError::new(ErrorCode::Io, "the clipboard did not take the image")
    })
}

/// Largest text `save_text` writes; matches the UI's limit for downloading a code block.
const MAX_TEXT_BYTES: usize = 1024 * 1024;

/// Refuses text above `MAX_TEXT_BYTES`; split out so the limit is testable without a dialog.
fn check_text_size(contents: &str) -> ApiResult<()> {
    if contents.len() > MAX_TEXT_BYTES {
        return Err(ApiError::new(
            ErrorCode::InvalidInput,
            "text too large to save",
        ));
    }
    Ok(())
}

/// Asks where to save text the UI already has and writes it there (a chat code block's
/// "Download", issue #111, or a plugin's data export). Returns false when the user cancelled the
/// save dialog.
#[tauri::command]
pub async fn save_text(
    window: WebviewWindow,
    dialog: SaveDialog,
    contents: String,
) -> ApiResult<bool> {
    check_text_size(&contents)?;
    write_picked(pick_save_path(&window, dialog).await?, contents.as_bytes())
}

/// Largest text `copy_text` puts on the clipboard: far more than a long chat selection.
const MAX_COPY_TEXT_BYTES: usize = 10 * 1024 * 1024;

/// Checks text for `copy_text`; split out so the limit is testable without a clipboard.
fn copyable_text(text: &str) -> Result<(), ApiError> {
    if text.len() > MAX_COPY_TEXT_BYTES {
        return Err(ApiError::new(
            ErrorCode::MessageTooLarge,
            "text too large to copy",
        ));
    }
    Ok(())
}

/// Puts plain text on the system clipboard (copying chat text, issue #114). The webview's own
/// clipboard access does not reach the desktop everywhere (WebKitGTK on Linux), so the copy
/// goes through the Tauri clipboard plugin instead. Fails with `messageTooLarge` above 10 MB and
/// `io` when the clipboard does not take the text.
#[tauri::command]
pub async fn copy_text(app: tauri::AppHandle, text: String) -> ApiResult<()> {
    use tauri_plugin_clipboard_manager::ClipboardExt as _;
    copyable_text(&text)?;
    app.clipboard().write_text(text).map_err(|error| {
        // The system's reason only; never the text (issue #634).
        tracing::warn!(%error, "the clipboard did not take the copied text");
        ApiError::new(ErrorCode::Io, "the clipboard did not take the text")
    })
}

/// The bytes of a base64 `data:image/...` URL; anything else is rejected.
pub(crate) fn decode_image_data_url(data_url: &str) -> Result<Vec<u8>, ApiError> {
    use base64::Engine as _;
    let invalid = || ApiError::new(ErrorCode::InvalidInput, "not an image data URL");
    let rest = data_url.strip_prefix("data:image/").ok_or_else(invalid)?;
    let (_, payload) = rest.split_once(";base64,").ok_or_else(invalid)?;
    base64::engine::general_purpose::STANDARD
        .decode(payload)
        .map_err(|_| invalid())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::{
        MAX_COPY_TEXT_BYTES, MAX_IMAGE_BYTES, MAX_TEXT_BYTES, check_text_size, clipboard_pixels,
        copyable_text, decode_image_data_url, limited_image_bytes, rfc3339,
    };
    use crate::test_support::TestApp;
    use base64::Engine as _;
    use mumcord_engine::store::{Reported, ReportedKind};

    #[test]
    fn own_stored_messages_are_changed_while_offline_and_wait_for_the_server() {
        use super::super::servers::{PasswordUpdate, ServerInput, server_add};
        use mumcord_engine::store::{Conversation as StoredConversation, NewChatMessage};
        let t = TestApp::new();
        t.block_on(t.engine().identity_create("Anna".into(), None))
            .expect("identity");
        let server = t
            .block_on(server_add(
                t.engine(),
                ServerInput {
                    label: "Local".into(),
                    address: "127.0.0.1".into(),
                    port: 64738,
                    username: "Anna".into(),
                    password: PasswordUpdate::Keep,
                },
            ))
            .expect("server")
            .id;
        let sent_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_millis() as i64;
        let message_id = {
            let handle = t.engine().store_handle();
            let store = handle.lock().expect("store");
            let own = store
                .default_identity()
                .expect("identity read")
                .expect("identity")
                .cert_hash;
            store
                .insert_message(
                    to_engine_server_id(server),
                    &NewChatMessage {
                        conversation: StoredConversation::Channel("Root".into()),
                        sender_name: "Anna".into(),
                        sender_cert_hash: Some(own),
                        sent_at,
                        body: "<p>Hello</p>".into(),
                    },
                )
                .expect("insert")
                .expect("history is saved")
                .to_string()
        };
        let waiting = |kind| {
            Some(PendingChange {
                kind,
                state: PendingChangeState::Waiting,
                error: None,
            })
        };

        let edited = t
            .block_on(edit_message(
                t.engine(),
                server,
                message_id.clone(),
                "<p>Hello all</p>".into(),
                None,
            ))
            .expect("edit");
        assert_eq!(edited.message_id, message_id);
        assert!(edited.body.contains("Hello all"));
        assert_eq!(edited.pending, waiting(PendingChangeKind::Edit));
        assert_eq!(
            t.block_on(message_change_retry(t.engine(), server, message_id.clone()))
                .expect_err("offline")
                .code,
            ErrorCode::NotConnected
        );

        let discarded = t
            .block_on(message_change_discard(
                t.engine(),
                server,
                message_id.clone(),
            ))
            .expect("discard");
        assert_eq!(discarded.pending, None);
        assert!(discarded.body.contains("Hello") && !discarded.body.contains("all"));

        let deleted = t
            .block_on(delete_message(t.engine(), server, message_id.clone(), None))
            .expect("delete");
        assert_eq!(deleted.pending, waiting(PendingChangeKind::Delete));
        assert_eq!(
            t.block_on(message_show_reported(t.engine(), server, message_id))
                .expect_err("not hidden")
                .code,
            ErrorCode::InvalidInput
        );
    }

    #[test]
    fn a_picked_path_gets_the_contents_and_a_cancelled_dialog_nothing() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("code.txt");
        assert!(!write_picked(None, b"x").expect("cancelled"));
        assert!(write_picked(Some(path.clone()), b"fn main() {}").expect("saved"));
        assert_eq!(std::fs::read(&path).expect("read"), b"fn main() {}");
        let missing = dir.path().join("gone").join("code.txt");
        assert_eq!(
            write_picked(Some(missing), b"x")
                .expect_err("no folder")
                .code,
            ErrorCode::Io
        );
    }

    #[test]
    fn formats_rfc3339() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(rfc3339(951_782_400_123), "2000-02-29T00:00:00.123Z");
        assert_eq!(rfc3339(1_792_829_730_250), "2026-10-24T08:15:30.250Z");
    }

    #[test]
    fn decodes_image_data_urls_only() {
        assert_eq!(
            decode_image_data_url("data:image/png;base64,AQID").expect("valid data URL"),
            vec![1, 2, 3]
        );
        assert!(decode_image_data_url("data:text/html;base64,AQID").is_err());
        assert!(decode_image_data_url("https://example.com/a.png").is_err());
        assert!(decode_image_data_url("data:image/png;base64,***").is_err());
    }

    #[test]
    fn saves_text_up_to_the_limit() {
        check_text_size(&"x".repeat(MAX_TEXT_BYTES)).expect("text at the limit is saved");
        assert!(check_text_size(&"x".repeat(MAX_TEXT_BYTES + 1)).is_err());
    }

    fn data_url(mime: &str, bytes: &[u8]) -> String {
        format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        )
    }

    fn encoded(image: &image::RgbaImage, format: image::ImageFormat) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image.write_to(&mut out, format).expect("encode test image");
        out.into_inner()
    }

    #[test]
    fn copies_the_pixels_of_png_and_jpeg() {
        let png = image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255]));
        let pixels = clipboard_pixels(&data_url(
            "image/png",
            &encoded(&png, image::ImageFormat::Png),
        ))
        .expect("png decodes");
        assert_eq!((pixels.width(), pixels.height()), (3, 2));
        assert_eq!(&pixels.rgba()[..4], &[10, 20, 30, 255]);
        let rgb = image::DynamicImage::ImageRgba8(png).into_rgb8();
        let mut jpeg = std::io::Cursor::new(Vec::new());
        rgb.write_to(&mut jpeg, image::ImageFormat::Jpeg)
            .expect("encode jpeg");
        let pixels =
            clipboard_pixels(&data_url("image/jpeg", &jpeg.into_inner())).expect("jpeg decodes");
        assert_eq!((pixels.width(), pixels.height()), (3, 2));
    }

    #[test]
    fn copies_the_first_frame_of_a_gif() {
        use image::codecs::gif::GifEncoder;
        let red = image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]));
        let blue = image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 0, 255, 255]));
        let mut gif = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut gif);
            encoder
                .encode_frames([image::Frame::new(red), image::Frame::new(blue)])
                .expect("encode gif");
        }
        let pixels = clipboard_pixels(&data_url("image/gif", &gif)).expect("gif decodes");
        assert_eq!(&pixels.rgba()[..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn refuses_unreadable_and_oversized_images() {
        let err = clipboard_pixels(&data_url("image/png", b"not a png")).expect_err("garbage");
        assert_eq!(err.code, ErrorCode::InvalidInput);
        let big = "A".repeat((MAX_IMAGE_BYTES + 6) / 3 * 4);
        let err =
            limited_image_bytes(&format!("data:image/png;base64,{big}")).expect_err("too large");
        assert_eq!(err.code, ErrorCode::MessageTooLarge);
        // A huge canvas in a tiny file must not make the decoder allocate gigabytes.
        let wide = image::RgbaImage::new(20_000, 1);
        let err = clipboard_pixels(&data_url(
            "image/png",
            &encoded(&wide, image::ImageFormat::Png),
        ))
        .expect_err("too wide");
        assert_eq!(err.code, ErrorCode::MessageTooLarge);
    }

    #[test]
    fn copies_text_up_to_the_limit() {
        assert!(copyable_text("hello\nworld").is_ok());
        assert!(copyable_text(&"x".repeat(MAX_COPY_TEXT_BYTES)).is_ok());
        assert!(copyable_text(&"x".repeat(MAX_COPY_TEXT_BYTES + 1)).is_err());
    }

    fn reaction() -> mumcord_engine::react::ReactionView {
        mumcord_engine::react::ReactionView {
            emoji: "👍".into(),
            count: 2,
            own: true,
            reactors: vec![mumcord_engine::react::ReactorView {
                name: "Anna".into(),
                own: true,
            }],
            reporters: vec!["Bo".into()],
        }
    }

    fn pending(
        kind: mumcord_engine::PendingChangeKind,
        state: mumcord_engine::PendingChangeState,
    ) -> mumcord_engine::PendingChangeView {
        mumcord_engine::PendingChangeView {
            kind,
            state,
            error: Some(mumcord_engine::ErrorKind::NotConnected),
        }
    }

    #[test]
    fn reactions_keep_who_reacted() {
        assert_eq!(
            Reaction::from(reaction()),
            Reaction {
                emoji: "👍".into(),
                count: 2,
                own: true,
                reactors: vec![Reactor {
                    name: "Anna".into(),
                    own: true,
                }],
                reporters: vec!["Bo".into()],
            }
        );
    }

    #[test]
    fn pending_changes_carry_their_state_and_error_code() {
        use mumcord_engine::{PendingChangeKind as K, PendingChangeState as S};
        for (kind, state, ui_kind, ui_state) in [
            (
                K::Edit,
                S::Waiting,
                PendingChangeKind::Edit,
                PendingChangeState::Waiting,
            ),
            (
                K::Delete,
                S::Refused,
                PendingChangeKind::Delete,
                PendingChangeState::Refused,
            ),
            (
                K::Edit,
                S::Expired,
                PendingChangeKind::Edit,
                PendingChangeState::Expired,
            ),
        ] {
            assert_eq!(
                PendingChange::from(pending(kind, state)),
                PendingChange {
                    kind: ui_kind,
                    state: ui_state,
                    error: Some(ErrorCode::NotConnected),
                }
            );
        }
    }

    #[test]
    fn a_message_change_shows_times_and_who_passed_it_on() {
        let change = MessageChange::from(mumcord_engine::MessageChange {
            message_id: "m1".into(),
            body: "fixed".into(),
            edited_at: Some(0),
            deleted_at: None,
            quote_keys: vec!["q".into()],
            pending: None,
            reported: Some(Reported {
                kind: ReportedKind::Edit,
                by: "Bo".into(),
            }),
        });
        assert_eq!(
            change,
            MessageChange {
                message_id: "m1".into(),
                body: "fixed".into(),
                edited_at: Some(rfc3339(0)),
                deleted_at: None,
                quote_keys: vec!["q".into()],
                pending: None,
                reported: Some(ReportedChange {
                    kind: ReportedChangeKind::Edit,
                    by: "Bo".into(),
                }),
            }
        );
        let deleted = ReportedChange::from(Reported {
            kind: ReportedKind::Deletion,
            by: "Bo".into(),
        });
        assert_eq!(deleted.kind, ReportedChangeKind::Deletion);
    }

    #[test]
    fn a_chat_message_reaches_the_ui_whole() {
        let message = ChatMessage::from(ChatMessageView {
            id: "m1".into(),
            conversation: mumcord_engine::ConversationRef::Channel { channel_id: 3 },
            sender_name: "Anna".into(),
            sender_cert_hash: Some("aa".into()),
            sender_session: Some(4),
            own: false,
            sent_at: 0,
            body: "<p>hi</p>".into(),
            dismissed_previews: vec!["https://example.org".into()],
            synced_from: Some("Bo".into()),
            passed_on: true,
            file: None,
            edited_at: None,
            deleted_at: Some(0),
            quote_keys: Vec::new(),
            pending: Some(pending(
                mumcord_engine::PendingChangeKind::Delete,
                mumcord_engine::PendingChangeState::Waiting,
            )),
            reported: None,
            reactions: vec![reaction()],
        });
        assert_eq!(
            message.conversation,
            Conversation::Channel { channel_id: 3 }
        );
        assert_eq!(message.sent_at, rfc3339(0));
        assert_eq!(message.deleted_at, Some(rfc3339(0)));
        assert_eq!(message.edited_at, None);
        assert_eq!(message.sender_session, Some(4));
        assert_eq!(message.synced_from.as_deref(), Some("Bo"));
        assert!(message.passed_on);
        assert_eq!(
            message.pending.map(|p| p.kind),
            Some(PendingChangeKind::Delete)
        );
        assert_eq!(message.reactions.len(), 1);
    }

    #[test]
    fn message_commands_need_a_known_message_and_a_connection() {
        let t = TestApp::new();
        let not_connected = Some(ErrorCode::NotConnected);
        let code = |e: ApiError| e.code;
        assert_eq!(
            t.block_on(message_react(t.engine(), 9, "m1".into(), "👍".into(), true))
                .err()
                .map(code),
            not_connected
        );
        assert_eq!(
            t.block_on(send_channel_message(t.engine(), 9, 1, "hi".into()))
                .err()
                .map(code),
            not_connected
        );
        assert_eq!(
            t.block_on(send_private_message(t.engine(), 9, 2, "hi".into()))
                .err()
                .map(code),
            not_connected
        );
        // Changes to a message the profile does not hold are refused before the server is asked.
        for refused in [
            t.block_on(edit_message(t.engine(), 9, "m1".into(), "x".into(), None)),
            t.block_on(delete_message(t.engine(), 9, "m1".into(), None)),
            t.block_on(message_change_retry(t.engine(), 9, "m1".into())),
            t.block_on(message_change_discard(t.engine(), 9, "m1".into())),
            t.block_on(message_show_reported(t.engine(), 9, "m1".into())),
        ] {
            assert!(refused.is_err());
        }
        let quotes = vec![QuoteRef {
            name: "Anna".into(),
            snippet: "hi".into(),
        }];
        let keys = t.block_on(quote_keys(
            t.engine(),
            9,
            Conversation::Channel { channel_id: 1 },
            quotes,
        ));
        assert!(keys.is_err());
    }
}
