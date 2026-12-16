//! `mumble://` link handling (FR-1.11): links from the OS, from a second app launch (forwarded
//! by the single-instance plugin) and the link the app was started with.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime, Url};
use tauri_plugin_deep_link::DeepLinkExt;
use tauri_specta::Event;

use mumcord_engine::{Engine, ServerId};

use crate::commands::servers::{DeepLinkOpened, LinkOutcome, MumbleLink, parse_link};
use crate::commands::types::{ApiError, to_api_server_id};
use crate::window;

/// URL schemes Mumcord handles (also declared in tauri.conf.json). macOS registers them through
/// Info.plist and Linux through the app's desktop entry (`desktop_entry`), so only Windows
/// uses them at runtime.
#[cfg(target_os = "windows")]
pub const SCHEMES: [&str; 2] = ["mumble", "mumcord"];

/// Holds links until the UI is ready for them. A link that launches the app arrives before the
/// web UI listens, so until the UI's first `deep_link_take_pending` links are only kept (the
/// newest wins); afterwards they are emitted right away. That way no link is lost or opened
/// twice.
#[derive(Debug, Default)]
struct LinkBuffer {
    ui_ready: bool,
    pending: Option<DeepLinkOpened>,
}

impl LinkBuffer {
    /// Accepts a link; returns it if it should be emitted now.
    fn offer(&mut self, link: DeepLinkOpened) -> Option<DeepLinkOpened> {
        if self.ui_ready {
            Some(link)
        } else {
            self.pending = Some(link);
            None
        }
    }

    /// Hands the kept link to the UI and switches to emitting.
    fn take(&mut self) -> Option<DeepLinkOpened> {
        self.ui_ready = true;
        self.pending.take()
    }
}

#[derive(Default)]
struct PendingLinks(Mutex<LinkBuffer>);

/// The newest `mumcord://plugins/<id>` id the UI has not taken yet. A link that launches the app
/// arrives before the web UI listens, so the live event alone would be lost.
#[derive(Debug, Default)]
struct PendingPluginLink(Option<String>);

impl PendingPluginLink {
    fn keep(&mut self, id: String) {
        self.0 = Some(id);
    }

    fn take(&mut self) -> Option<String> {
        self.0.take()
    }
}

#[derive(Default)]
struct PendingPluginLinks(Mutex<PendingPluginLink>);

/// Starts listening for links and picks up the one the app was launched with.
pub fn init(app: &AppHandle) {
    app.manage(PendingLinks::default());
    app.manage(PendingPluginLinks::default());
    let deep_link = app.deep_link();
    match deep_link.get_current() {
        Ok(Some(urls)) => open_urls(app, &urls),
        Ok(None) => {}
        Err(e) => tracing::warn!(error = %e, "reading the start link failed"),
    }
    // The deep-link plugin reads the command line on Windows and Linux only, so FreeBSD
    // applies the same rule itself: a browser's protocol handler starts the app with the URL
    // as its single argument.
    #[cfg(target_os = "freebsd")]
    if let Some(url) = start_link() {
        open_urls(app, &[url]);
    }
    let handle = app.clone();
    deep_link.on_open_url(move |event| open_urls(&handle, &event.urls()));
}

/// Handles the arguments of a later launch (FR-13.12): it passes links, nothing else.
#[cfg(target_os = "freebsd")]
pub(crate) fn open_arguments(app: &AppHandle, args: &[String]) {
    let urls: Vec<Url> = args
        .iter()
        .filter_map(|arg| arg.parse::<Url>().ok())
        .filter(|url| matches!(url.scheme(), "mumble" | "mumcord"))
        .collect();
    if urls.is_empty() {
        // A launch without a link: the user just wants the running window — unless it is a
        // login or hidden start, which must not pop it up (FR-23.33).
        if !crate::autostart::launched_at_login(args) && !crate::autostart::launched_hidden(args) {
            window::show(app);
        }
        return;
    }
    open_urls(app, &urls);
}

/// The URL the app was started with, when it is the only argument and one of our schemes.
/// Flags and file paths never parse as such a URL, so a normal start yields `None`.
#[cfg(target_os = "freebsd")]
fn start_link() -> Option<Url> {
    let mut args = std::env::args().skip(1);
    let arg = args.next()?;
    if args.next().is_some() {
        return None;
    }
    let url = arg.parse::<Url>().ok()?;
    matches!(url.scheme(), "mumble" | "mumcord").then_some(url)
}

/// `plugins://open-details`: Browse opens the details of the named plugin.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[tauri_specta(event_name = "plugins://open-details")]
pub struct PluginsOpenDetails {
    pub id: String,
}

/// Plugin ids follow FR-6.11: `^[a-z][a-z0-9-]{2,31}$`.
fn is_plugin_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    (3..=32).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// Extracts the plugin id from `mumcord://plugins/<id>`; any other link yields `None`.
fn parse_plugin_link(url: &Url) -> Option<String> {
    if url.scheme() != "mumcord" || url.host_str() != Some("plugins") {
        return None;
    }
    let id = url.path().strip_prefix('/')?;
    is_plugin_id(id).then(|| id.to_owned())
}

fn open_plugin_details(app: &AppHandle, id: String) {
    window::show(app);
    app.state::<PendingPluginLinks>()
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .keep(id.clone());
    // Never installs: the UI only shows the details.
    if let Err(e) = (PluginsOpenDetails { id }).emit(app) {
        tracing::warn!(error = %e, "forwarding a mumcord:// link to the UI failed");
    }
}

fn open_urls(app: &AppHandle, urls: &[Url]) {
    for url in urls {
        match classify(url) {
            Opened::PluginDetails(id) => open_plugin_details(app, id),
            Opened::Server(link) => open(app, link),
            Opened::Ignored => {}
        }
    }
}

/// What a link sent to Mumcord opens.
#[derive(Debug, PartialEq)]
enum Opened {
    PluginDetails(String),
    Server(MumbleLink),
    Ignored,
}

fn classify(url: &Url) -> Opened {
    if url.scheme() == "mumcord" {
        return match parse_plugin_link(url) {
            Some(id) => Opened::PluginDetails(id),
            None => {
                tracing::info!("ignoring an unsupported mumcord:// link");
                Opened::Ignored
            }
        };
    }
    match parse_link(url.as_str()) {
        Ok(link) => Opened::Server(link),
        // The link itself may hold a password, so it is not logged.
        Err(e) => {
            tracing::warn!(code = ?e.code, "ignoring a malformed mumble:// link");
            Opened::Ignored
        }
    }
}

/// Opens a link sent by remote control (`mumcord rpc open`, D-Bus `OpenUrl`, FR-23.24) exactly
/// like a link from a later launch: saved servers connect and the window comes to the front.
pub(crate) fn open_link(app: &AppHandle, link: Url) {
    open_urls(app, &[link]);
}

/// What a link leads to, decided from the saved server it names and the running connections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinkPlan {
    UnknownServer,
    /// Already connected: only the channel path (if any) is joined.
    Show(ServerId),
    Connect(ServerId),
    LimitReached(ServerId),
}

fn plan(saved: Option<ServerId>, connected: &[ServerId], max: u8) -> LinkPlan {
    let Some(id) = saved else {
        return LinkPlan::UnknownServer;
    };
    if connected.contains(&id) {
        LinkPlan::Show(id)
    } else if connected.len() >= usize::from(max) {
        LinkPlan::LimitReached(id)
    } else {
        LinkPlan::Connect(id)
    }
}

fn open(app: &AppHandle, link: MumbleLink) {
    window::show(app);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let outcome = resolve(&app.state::<Engine>(), &link).await;
        tracing::info!(?outcome, "mumble:// link received");
        deliver(&app, DeepLinkOpened { link, outcome });
    });
}

/// Connects or joins as FR-2.13 says; the connection itself enforces the limit again.
pub(crate) async fn resolve(engine: &Engine, link: &MumbleLink) -> LinkOutcome {
    let (saved, max) = match (engine.servers().await, engine.settings()) {
        (Ok(servers), Ok(settings)) => (
            servers
                .iter()
                .find(|s| s.address.eq_ignore_ascii_case(&link.address) && s.port == link.port)
                .map(|s| s.id),
            settings.max_connected_servers,
        ),
        (Err(e), _) | (_, Err(e)) => {
            tracing::warn!(error = %e, "reading saved servers for a link failed");
            return LinkOutcome::UnknownServer;
        }
    };
    let connected: Vec<ServerId> = engine
        .connections()
        .iter()
        .filter_map(|c| c.server_id())
        .collect();
    let path = (!link.channel_path.is_empty()).then(|| link.channel_path.clone());
    let (id, shown) = match plan(saved, &connected, max) {
        LinkPlan::UnknownServer => return LinkOutcome::UnknownServer,
        LinkPlan::LimitReached(id) => {
            return LinkOutcome::LimitReached {
                server_id: to_api_server_id(id),
            };
        }
        LinkPlan::Show(id) => (id, true),
        LinkPlan::Connect(id) => (id, false),
    };
    let server_id = to_api_server_id(id);
    match engine.connect(id, path) {
        Ok(()) if shown => LinkOutcome::Shown { server_id },
        Ok(()) => LinkOutcome::Connecting { server_id },
        Err(e) => LinkOutcome::Failed {
            server_id,
            error: ApiError::from(e),
        },
    }
}

pub(crate) fn deliver<R: Runtime>(app: &AppHandle<R>, opened: DeepLinkOpened) {
    let state = app.state::<PendingLinks>();
    let ready = state
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .offer(opened);
    if let Some(opened) = ready
        && let Err(e) = opened.emit(app)
    {
        tracing::warn!(error = %e, "forwarding a mumble:// link to the UI failed");
    }
}

/// Returns the link kept for the UI (if any); from now on links are emitted directly.
pub fn take_pending<R: Runtime>(app: &AppHandle<R>) -> Option<DeepLinkOpened> {
    let link = app
        .try_state::<PendingLinks>()?
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    tracing::info!(pending = link.is_some(), "UI is ready for mumble:// links");
    link
}

/// Returns the plugin id of a `mumcord://plugins/<id>` link not yet taken by the UI, once.
pub fn take_pending_plugin_link<R: Runtime>(app: &AppHandle<R>) -> Option<String> {
    app.try_state::<PendingPluginLinks>()?
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_plugin_link_keeps_the_newest_and_clears_on_take() {
        let mut pending = PendingPluginLink::default();
        assert_eq!(pending.take(), None);
        pending.keep("dice".to_owned());
        pending.keep("tarot".to_owned());
        assert_eq!(pending.take().as_deref(), Some("tarot"));
        assert_eq!(pending.take(), None);
    }

    fn opened(path: &str) -> DeepLinkOpened {
        DeepLinkOpened {
            link: link(path),
            outcome: LinkOutcome::UnknownServer,
        }
    }

    fn link(path: &str) -> MumbleLink {
        parse_link(&format!("mumble://localhost:64738/{path}")).expect("valid link")
    }

    #[test]
    fn links_before_the_ui_is_ready_are_kept_newest_first() {
        let mut buffer = LinkBuffer::default();
        assert_eq!(buffer.offer(opened("Lobby")), None);
        assert_eq!(buffer.offer(opened("Raid")), None);
        assert_eq!(buffer.take(), Some(opened("Raid")));
    }

    #[test]
    fn links_after_the_first_take_are_emitted_not_kept() {
        let mut buffer = LinkBuffer::default();
        assert_eq!(buffer.take(), None);
        assert_eq!(buffer.offer(opened("Raid")), Some(opened("Raid")));
        assert_eq!(buffer.take(), None);
    }

    fn plugin_link(link: &str) -> Option<String> {
        parse_plugin_link(&Url::parse(link).expect("valid url"))
    }

    #[test]
    fn plugin_link_yields_the_id() {
        assert_eq!(
            plugin_link("mumcord://plugins/dice").as_deref(),
            Some("dice")
        );
        // Query parameters never change what happens: the link only opens details.
        assert_eq!(
            plugin_link("mumcord://plugins/dice?install=1").as_deref(),
            Some("dice")
        );
    }

    #[test]
    fn other_links_are_ignored() {
        for link in [
            "mumcord://plugins",
            "mumcord://plugins/",
            "mumcord://other/dice",
            "mumcord://plugins/Dice",
            "mumcord://plugins/ab",
            "mumcord://plugins/dice/",
            "mumcord://plugins/dice/install",
            "mumble://plugins/dice",
        ] {
            assert_eq!(plugin_link(link), None, "{link}");
        }
    }

    #[test]
    fn links_open_plugin_details_or_a_server_and_others_are_ignored() {
        let classified = |link: &str| classify(&Url::parse(link).expect("url"));
        assert_eq!(
            classified("mumcord://plugins/dice-roller"),
            Opened::PluginDetails("dice-roller".into())
        );
        assert_eq!(classified("mumcord://settings/audio"), Opened::Ignored);
        assert_eq!(
            classified("mumble://localhost:64738/Lobby"),
            Opened::Server(link("Lobby"))
        );
        assert_eq!(classified("https://example.org/"), Opened::Ignored);
    }

    #[test]
    fn plugin_id_rules() {
        assert!(is_plugin_id("a-1"));
        assert!(is_plugin_id(&format!("a{}", "b".repeat(31))));
        assert!(!is_plugin_id(&format!("a{}", "b".repeat(32))));
        assert!(!is_plugin_id("1ab"));
        assert!(!is_plugin_id("ab_c"));
    }

    #[test]
    fn start_link_parses_with_channel_path() {
        let parsed = link("Raid/Team%201");
        assert_eq!(parsed.address, "localhost");
        assert_eq!(parsed.port, 64738);
        assert_eq!(parsed.channel_path, vec!["Raid", "Team 1"]);
    }

    #[test]
    fn link_to_an_unsaved_server_is_unknown() {
        assert_eq!(plan(None, &[], 3), LinkPlan::UnknownServer);
    }

    #[test]
    fn link_with_no_connection_connects() {
        assert_eq!(plan(Some(1), &[], 3), LinkPlan::Connect(1));
    }

    #[test]
    fn link_connects_next_to_an_existing_connection() {
        assert_eq!(plan(Some(2), &[1], 3), LinkPlan::Connect(2));
    }

    #[test]
    fn link_to_a_connected_server_shows_it_even_at_the_limit() {
        assert_eq!(plan(Some(1), &[1, 2], 2), LinkPlan::Show(1));
    }

    #[test]
    fn link_at_the_limit_is_refused() {
        assert_eq!(plan(Some(3), &[1, 2], 2), LinkPlan::LimitReached(3));
    }

    #[test]
    fn links_name_a_saved_server_by_address_and_port() {
        let t = crate::test_support::TestApp::new();
        // Nothing listens on port 9: the connection that starts fails without leaving the host.
        let to =
            |address: &str| parse_link(&format!("mumble://{address}:9/Lobby")).expect("valid link");
        let outcome = t.block_on(resolve(&t.engine(), &to("127.0.0.1")));
        assert_eq!(outcome, LinkOutcome::UnknownServer);

        let saved = t
            .block_on(crate::commands::servers::server_add(
                t.engine(),
                crate::commands::servers::ServerInput {
                    label: "Local".into(),
                    address: "127.0.0.1".into(),
                    port: 9,
                    username: "Anna".into(),
                    password: crate::commands::servers::PasswordUpdate::Keep,
                },
            ))
            .expect("add server");
        let other_port = parse_link("mumble://127.0.0.1:10/").expect("valid link");
        assert_eq!(
            t.block_on(resolve(&t.engine(), &other_port)),
            LinkOutcome::UnknownServer
        );
        assert_eq!(
            t.block_on(resolve(&t.engine(), &to("127.0.0.1"))),
            LinkOutcome::Connecting {
                server_id: saved.id
            }
        );
    }

    #[test]
    fn delivered_links_wait_for_the_ui_and_are_then_emitted() {
        let t = crate::test_support::TestApp::new();
        let handle = t.app.handle().clone();
        assert_eq!(take_pending(&handle), None, "before init nothing is kept");
        assert_eq!(take_pending_plugin_link(&handle), None);
        t.app.manage(PendingLinks::default());
        t.app.manage(PendingPluginLinks::default());
        tauri_specta::Builder::<tauri::test::MockRuntime>::new()
            .events(tauri_specta::collect_events![DeepLinkOpened])
            .mount_events(&handle)
            .expect("mount events");
        let (tx, emitted) = std::sync::mpsc::channel();
        // The listener lives as long as the app; its id is not needed.
        let _ = DeepLinkOpened::listen_any(&handle, move |event| {
            let _ = tx.send(event.payload);
        });

        deliver(&handle, opened("Lobby"));
        assert_eq!(emitted.try_iter().count(), 0, "the UI is not ready yet");
        assert_eq!(take_pending(&handle), Some(opened("Lobby")));
        assert_eq!(take_pending(&handle), None);
        deliver(&handle, opened("Raid"));
        assert_eq!(emitted.try_iter().collect::<Vec<_>>(), vec![opened("Raid")]);

        handle
            .state::<PendingPluginLinks>()
            .0
            .lock()
            .expect("lock")
            .keep("dice".into());
        assert_eq!(take_pending_plugin_link(&handle).as_deref(), Some("dice"));
        assert_eq!(take_pending_plugin_link(&handle), None);
    }
}
