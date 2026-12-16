//! Carries out the plugin host calls of API 1.1 (FR-9.103 … FR-9.108) once the service let them
//! through (permission and gesture checked): Mumcord's own save dialog and picture picker, and
//! posting a plugin's PNG into the chat.
//!
//! The plugin only ever hands over or receives bytes: it never learns a path, a folder or the
//! chat. Logs name the call, sizes and outcomes only, never contents, names or paths
//! (FR-9.108). The dialogs answer through callbacks and the file work runs on blocking threads,
//! so nothing here holds up the event pump; the plugin's own thread waits for the answer.

use std::io::Read;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use mumcord_engine::Engine;
use mumcord_engine::chat::IMAGE_SOFT_CAP;
use mumcord_engine::files::MAX_FILE_SIZE;
use mumcord_engine::files::sender::ChipState;
use mumcord_plugins::api::host_calls::{
    self, HostRequest, MAX_PICTURE_BYTES, Picture, PostOutcome, Reply,
};
use mumcord_plugins::test_hooks::{self, DialogAnswer};
use mumcord_plugins::wit::types::Error;
use tauri::{AppHandle, Runtime};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder};
use tauri_specta::Event;

use super::feed::{escape_html, post_line};
use super::{PluginNotice, PluginNotification};
use crate::commands::chat::MessageReceived;
use crate::commands::types::to_api_server_id;

/// File name of a picture that goes out as a file offer because it is too large for the chat.
const OFFER_NAME: &str = "image.png";

/// Starts one host call; its answer goes back through the request's reply.
pub fn handle(app: &AppHandle, engine: &Engine, plugin: String, request: HostRequest) {
    match request {
        HostRequest::Save { name, data, reply } => save(app, name, data, reply),
        HostRequest::ImportPicture { reply } => import_picture(app, plugin, reply),
        HostRequest::PostImage {
            server,
            line,
            png,
            reply,
        } => {
            let app = app.clone();
            let engine = engine.clone();
            tauri::async_runtime::spawn(async move {
                post_image(&app, &engine, server, &line, png, reply).await;
            });
        }
    }
}

/// A file dialog in front of the main window.
fn dialog(app: &AppHandle) -> FileDialogBuilder<tauri::Wry> {
    let builder = app.dialog().file();
    // Not `get_webview_window`: that finds nothing while a plugin frame's child web view sits in
    // the window (macOS), which is when a plugin usually asks for a file.
    match crate::window::find_main_window(app) {
        Some(window) => builder.set_parent(&window),
        None => builder,
    }
}

/// Runs `finish` with the dialog's path (`None`: cancelled) on a blocking thread. A test hook
/// answers instead of the native dialog in debug builds.
fn on_answer(
    hook: Option<DialogAnswer>,
    open: impl FnOnce(Box<dyn FnOnce(Option<PathBuf>) + Send>),
    finish: impl FnOnce(Option<PathBuf>) + Send + 'static,
) {
    let run = move |path: Option<PathBuf>| {
        tauri::async_runtime::spawn_blocking(move || finish(path));
    };
    match hook {
        Some(DialogAnswer::Cancel) => run(None),
        Some(DialogAnswer::Path(path)) => run(Some(path)),
        None => open(Box::new(run)),
    }
}

fn save(app: &AppHandle, name: String, data: Vec<u8>, reply: Reply<bool>) {
    let builder = dialog(app).set_file_name(name);
    on_answer(
        test_hooks::plugin_save_dialog(),
        move |run| {
            builder.save_file(move |picked| run(picked.and_then(|p| p.into_path().ok())));
        },
        move |path| {
            let saved = path.is_some_and(|path| write_saved(&path, &data, &reply));
            reply.send(saved);
        },
    );
}

/// Writes the plugin's bytes to the file the user chose, unless the plugin stopped waiting.
fn write_saved(path: &Path, data: &[u8], reply: &Reply<bool>) -> bool {
    if !reply.is_waiting() {
        tracing::info!("plugin files.save answered too late; nothing written");
        return false;
    }
    match std::fs::write(path, data) {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!(kind = ?e.kind(), "plugin files.save could not write the file");
            false
        }
    }
}

fn import_picture(app: &AppHandle, plugin: String, reply: Reply<Result<Option<Picture>, Error>>) {
    let builder = dialog(app).add_filter("Pictures", &["png", "jpg", "jpeg", "webp"]);
    let app = app.clone();
    on_answer(
        test_hooks::plugin_pick_dialog(),
        move |run| {
            builder.pick_file(move |picked| run(picked.and_then(|p| p.into_path().ok())));
        },
        move |path| {
            reply.send(picked_picture(&app, plugin, path));
        },
    );
}

/// The answer to `files.import-picture` for the picked `path` (`None`: cancelled). A refused
/// file is also shown to the user, since the plugin only learns that it was refused.
fn picked_picture<R: Runtime>(
    app: &AppHandle<R>,
    plugin: String,
    path: Option<PathBuf>,
) -> Result<Option<Picture>, Error> {
    let Some(path) = path else {
        return Ok(None);
    };
    let result = read_picture(&path);
    if let Err(error) = &result {
        tracing::info!(?error, "plugin files.import-picture refused a file");
        let notice = PluginNotification {
            plugin,
            notice: PluginNotice::PictureRefused,
        };
        if let Err(e) = notice.emit(app) {
            tracing::warn!(error = %e, "could not show the picture notice");
        }
    }
    result.map(Some)
}

/// Reads a picked picture: at most [`MAX_PICTURE_BYTES`] (checked before and while reading),
/// then checked by its content.
fn read_picture(path: &Path) -> Result<Picture, Error> {
    let file = std::fs::File::open(path).map_err(|_| Error::Invalid)?;
    let meta = file.metadata().map_err(|_| Error::Invalid)?;
    if !meta.is_file() {
        return Err(Error::Invalid);
    }
    if meta.len() > MAX_PICTURE_BYTES {
        return Err(Error::TooLarge);
    }
    let mut data = Vec::new();
    file.take(MAX_PICTURE_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|_| Error::Invalid)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    host_calls::check_picture(&name, data)
}

/// The chat message of a posted picture: the text line, then the image with it as description.
fn image_html(line: &str, png: &[u8]) -> String {
    let line = escape_html(line);
    let data = base64::engine::general_purpose::STANDARD.encode(png);
    format!("<p>{line}</p><img src=\"data:image/png;base64,{data}\" alt=\"{line}\" />")
}

/// The server's image message limit in characters, as the engine applies it.
fn image_limit(max_image_message_length: u32) -> usize {
    match max_image_message_length {
        0 => IMAGE_SOFT_CAP as usize,
        n => n as usize,
    }
}

/// How a picture of this size goes out: `None` when it is too large for file sharing too.
fn outcome_for(html_len: usize, limit: usize, png_len: usize) -> Option<PostOutcome> {
    if html_len <= limit {
        Some(PostOutcome::Image)
    } else if png_len as u64 <= MAX_FILE_SIZE {
        Some(PostOutcome::FileOffer)
    } else {
        None
    }
}

async fn post_image<R: Runtime>(
    app: &AppHandle<R>,
    engine: &Engine,
    server: mumcord_engine::ServerId,
    line: &str,
    png: Vec<u8>,
    reply: Reply<Result<PostOutcome, Error>>,
) {
    let Some(snapshot) = engine.snapshot_of(server) else {
        reply.send(Err(Error::NoRecipients));
        return;
    };
    let Some(channel) = snapshot
        .users
        .iter()
        .find(|u| u.session == snapshot.self_session)
        .map(|u| u.channel_id)
    else {
        reply.send(Err(Error::NoRecipients));
        return;
    };
    let html = image_html(line, &png);
    let limit = image_limit(snapshot.info.max_image_message_length);
    let outcome = outcome_for(html.encode_utf16().count(), limit, png.len());
    match outcome {
        None => {
            reply.send(Err(Error::TooLarge));
        }
        Some(PostOutcome::Image) => {
            reply.send(Ok(PostOutcome::Image));
            match engine.send_channel_message(server, channel, &html).await {
                Ok(message) => own_copy(app, server, message),
                Err(e) => tracing::info!(error = %e, "plugin image not posted"),
            }
        }
        Some(PostOutcome::FileOffer) => {
            if engine.files_availability(server).is_err() {
                reply.send(Err(Error::TooLarge));
                return;
            }
            let chip = {
                let engine = engine.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    engine.files_chip_add_owned(OFFER_NAME, &png)
                })
                .await
            };
            let chip = match chip {
                Ok(Ok(chip)) if chip.state == ChipState::Ready => chip,
                Ok(Ok(chip)) => {
                    engine.files_chip_remove(chip.id);
                    reply.send(Err(Error::TooLarge));
                    return;
                }
                Ok(Err(e)) => {
                    tracing::warn!(kind = ?e.kind(), "plugin image could not be prepared for sharing");
                    reply.send(Err(Error::TooLarge));
                    return;
                }
                Err(e) => {
                    tracing::warn!(error = %e, "plugin image could not be prepared for sharing");
                    reply.send(Err(Error::TooLarge));
                    return;
                }
            };
            reply.send(Ok(PostOutcome::FileOffer));
            // The line comes first so official clients see what the offer is about.
            match post_line(engine, server, line).await {
                Ok(message) => own_copy(app, server, message),
                Err(e) => tracing::info!(error = %e, "plugin image line not posted"),
            }
            match engine.files_send(server, channel, vec![chip.id]).await {
                Ok(posted) if !posted.is_empty() => {
                    for message in posted {
                        own_copy(app, server, message);
                    }
                }
                Ok(_) => {
                    tracing::info!("plugin image offer refused by the server");
                    engine.files_chip_remove(chip.id);
                }
                Err(e) => {
                    tracing::info!(error = %e, "plugin image offer not posted");
                    engine.files_chip_remove(chip.id);
                }
            }
        }
    }
}

/// Shows the user's own copy of a posted message (the server never echoes it).
fn own_copy<R: Runtime>(
    app: &AppHandle<R>,
    server: mumcord_engine::ServerId,
    message: mumcord_engine::ChatMessageView,
) {
    let event = MessageReceived {
        server_id: to_api_server_id(server),
        message: message.into(),
    };
    if let Err(e) = event.emit(app) {
        tracing::warn!(error = %e, "could not show a posted plugin image");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_image_message_carries_the_line_as_text_and_description() {
        let html = image_html("[Board] <b>Sketch</b>", &[1, 2, 3]);
        assert_eq!(
            html,
            "<p>[Board] &lt;b&gt;Sketch&lt;/b&gt;</p>\
             <img src=\"data:image/png;base64,AQID\" alt=\"[Board] &lt;b&gt;Sketch&lt;/b&gt;\" />"
        );
    }

    #[test]
    fn too_large_images_become_file_offers() {
        assert_eq!(image_limit(0), IMAGE_SOFT_CAP as usize);
        assert_eq!(image_limit(5000), 5000);
        assert_eq!(outcome_for(5000, 5000, 10), Some(PostOutcome::Image));
        assert_eq!(outcome_for(5001, 5000, 10), Some(PostOutcome::FileOffer));
        let huge = usize::try_from(MAX_FILE_SIZE + 1).unwrap_or(usize::MAX);
        assert_eq!(outcome_for(huge, 5000, huge), None);
    }

    #[test]
    fn pictures_are_read_with_the_size_limit_and_without_their_folder() {
        let dir = tempfile::tempdir().expect("dir");
        let png = dir.path().join("sketch.png");
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(2, 2)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .expect("encode");
        std::fs::write(&png, bytes.get_ref()).expect("write");
        let picture = read_picture(&png).expect("picture");
        assert_eq!(picture.name, "sketch.png");
        assert_eq!(&picture.data, bytes.get_ref());

        let fake = dir.path().join("fake.png");
        std::fs::write(&fake, b"<svg/>").expect("write");
        assert_eq!(read_picture(&fake), Err(Error::Invalid));

        let big = dir.path().join("big.png");
        std::fs::File::create(&big)
            .and_then(|f| f.set_len(MAX_PICTURE_BYTES + 1))
            .expect("sparse");
        assert_eq!(read_picture(&big), Err(Error::TooLarge));
        assert_eq!(read_picture(dir.path()), Err(Error::Invalid));
    }

    #[test]
    fn a_save_after_the_plugin_gave_up_writes_nothing() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("board.png");
        let (reply, waiter) = host_calls::reply_channel::<bool>();
        assert_eq!(waiter.wait(std::time::Duration::from_millis(1)), None);
        assert!(!write_saved(&path, b"png", &reply));
        assert!(!path.exists());
        let (reply, _waiter) = host_calls::reply_channel::<bool>();
        assert!(write_saved(&path, b"png", &reply));
        assert_eq!(std::fs::read(&path).expect("read"), b"png");
    }

    #[test]
    fn dialog_answers_reach_the_finish_step_from_the_hook_or_the_dialog() {
        let answered = |hook: Option<DialogAnswer>, dialog_path: Option<PathBuf>| {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut opened = false;
            on_answer(
                hook,
                |run| {
                    opened = true;
                    run(dialog_path);
                },
                move |path| tx.send(path).expect("answer"),
            );
            (opened, rx.recv().expect("finished"))
        };
        let picked = PathBuf::from("/tmp/picked.png");
        assert_eq!(answered(Some(DialogAnswer::Cancel), None), (false, None));
        assert_eq!(
            answered(Some(DialogAnswer::Path(picked.clone())), None),
            (false, Some(picked.clone()))
        );
        assert_eq!(answered(None, Some(picked.clone())), (true, Some(picked)));
        assert_eq!(answered(None, None), (true, None));
    }

    #[test]
    fn an_image_for_a_server_without_a_connection_has_no_recipients() {
        let t = crate::test_support::TestApp::new();
        let (reply, waiter) = host_calls::reply_channel();
        t.block_on(post_image(
            t.app.handle(),
            &t.engine(),
            1,
            "[Board] Sketch",
            vec![1, 2, 3],
            reply,
        ));
        assert_eq!(
            waiter.wait(std::time::Duration::from_secs(5)),
            Some(Err(Error::NoRecipients))
        );
    }

    #[test]
    fn a_refused_picture_is_shown_to_the_user_and_a_cancel_is_no_picture() {
        use crate::plugins::testing::{capture, taken};
        let app = tauri::test::mock_app();
        let notices = capture::<PluginNotification>(&app);
        assert_eq!(picked_picture(app.handle(), "board".into(), None), Ok(None));
        assert!(taken(&notices).is_empty());

        let dir = tempfile::tempdir().expect("dir");
        let fake = dir.path().join("fake.png");
        std::fs::write(&fake, b"<svg/>").expect("write");
        assert_eq!(
            picked_picture(app.handle(), "board".into(), Some(fake)),
            Err(Error::Invalid)
        );
        assert_eq!(
            taken(&notices),
            [PluginNotification {
                plugin: "board".into(),
                notice: PluginNotice::PictureRefused,
            }]
        );
    }

    #[test]
    fn a_posted_message_shows_as_the_users_own_copy() {
        use crate::plugins::testing::{capture, taken};
        let app = tauri::test::mock_app();
        let received = capture::<MessageReceived>(&app);
        let channel = mumcord_engine::ConversationRef::Channel { channel_id: 3 };
        own_copy(
            app.handle(),
            5,
            crate::plugins::feed::tests::message("42", channel, Some(4)),
        );
        let shown = taken(&received);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].server_id, to_api_server_id(5));
        assert_eq!(shown[0].message.id, "42");
    }

    /// Posts `png` with the line "[Board] Sketch" on `server` and returns the plugin's answer and
    /// the own copies the UI was shown.
    fn post(
        t: &crate::test_support::TestApp,
        server: mumcord_engine::ServerId,
        png: Vec<u8>,
    ) -> (Option<Result<PostOutcome, Error>>, Vec<MessageReceived>) {
        use crate::plugins::testing::{capture, taken};
        let received = capture::<MessageReceived>(&t.app);
        let (reply, waiter) = host_calls::reply_channel();
        t.block_on(post_image(
            t.app.handle(),
            &t.engine(),
            server,
            "[Board] Sketch",
            png,
            reply,
        ));
        let answer = waiter.wait(std::time::Duration::from_secs(5));
        (answer, taken(&received))
    }

    /// A small picture goes into the user's channel as an image message, and the user sees their
    /// own copy; one too large for the chat needs file sharing, which a server without a relay
    /// does not offer, so the plugin hears it is too large and nothing is posted.
    fn pictures_on_a_connected_server(
        t: &crate::test_support::TestApp,
        server: mumcord_engine::ServerId,
    ) {
        let (answer, shown) = post(t, server, vec![0x89, b'P', b'N', b'G']);
        assert_eq!(answer, Some(Ok(PostOutcome::Image)));
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].server_id, to_api_server_id(server));
        assert!(shown[0].message.own);
        assert!(
            shown[0]
                .message
                .body
                .contains("data:image/png;base64,iVBORw==")
        );

        let too_large_for_chat = vec![7; IMAGE_SOFT_CAP as usize * 8];
        let (answer, shown) = post(t, server, too_large_for_chat);
        assert_eq!(answer, Some(Err(Error::TooLarge)));
        assert!(shown.is_empty());
    }

    #[test]
    fn pictures_go_into_the_users_channel_on_the_fake_server() {
        use mumble_client_protocol::framing::MessageType;
        use mumble_client_protocol::proto;
        use mumcord_engine::test_server::{FakeServer, Welcome};
        let server = FakeServer::start(Welcome::default().channel(1, 0, "Lobby"));
        let mut t = crate::test_support::TestApp::new();
        let id = t.connect(server.port, "Painter");
        pictures_on_a_connected_server(&t, id);
        let sent: proto::TextMessage = server.expect(MessageType::TextMessage);
        assert_eq!(sent.channel_id, vec![0], "the user's own channel");
        assert!(
            sent.message
                .starts_with("<p>[Board] Sketch</p><img src=\"data:image/png")
        );
        assert!(
            server
                .try_expect::<proto::TextMessage>(
                    MessageType::TextMessage,
                    std::time::Duration::from_millis(200)
                )
                .is_none(),
            "the refused picture was not posted"
        );
    }

    #[test]
    fn pictures_go_into_the_users_channel_on_the_local_test_server() {
        let Some(port) = crate::test_support::live_port() else {
            return;
        };
        let mut t = crate::test_support::TestApp::new();
        let id = t.connect(port, &crate::test_support::unique_name("painter"));
        pictures_on_a_connected_server(&t, id);
    }
}
