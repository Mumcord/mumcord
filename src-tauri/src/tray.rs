//! Tray icon and menu (FR-1.37, FR-1.45, FR-3.132): the state of every server, Mute, Deafen,
//! Do Not Disturb, Turn off camera, voice server and channel, recent chats, Open, Settings and
//! Quit; the icon shows talking, muted, unread, mentions and the camera on air (FR-8.22). On Linux it is our own StatusNotifierItem (see
//! `linux`), with the Tauri tray as fallback when no StatusNotifierWatcher runs; that one is a
//! StatusNotifierItem too (Tauri's `linux-ksni` feature) and appears once a watcher starts.
//! Without any tray (GNOME without the AppIndicator extension) there is no menu and closing the
//! window follows the close setting.

use std::sync::Mutex;

use mumcord_engine::{Engine, EngineEvent};
use serde::Deserialize;
use tauri::image::Image;
use tauri::menu::{
    CheckMenuItem, IconMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Manager, Runtime};
use tauri_specta::Event;

use crate::commands::dnd::DndState;
use crate::commands::notifications::NotificationActivated;
use crate::commands::tray::{TrayAttention, TraySettingsRequested};
use crate::commands::types::{Conversation, ServerId, to_engine_server_id};
use crate::window;
use icon::compose;
use menu::{Action, Entry, menu_model};
use state::{Change, Dnd, Look, TrayState};

mod icon;
#[cfg(target_os = "linux")]
mod linux;
mod menu;
mod state;

/// Side length of the dots in front of menu rows.
const DOT_SIZE: u32 = 16;

/// Tray texts, read from the UI's `tray` locale files so every language lives in one place (the
/// tray itself sits outside the web UI and its i18n). `{name}` placeholders are filled in.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Labels {
    show: String,
    settings: String,
    mute: String,
    deafen: String,
    dnd: String,
    dnd_system: String,
    quit: String,
    disconnected: String,
    connecting: String,
    reconnecting: String,
    connected: String,
    connected_in: String,
    server_state: String,
    talking: String,
    muted: String,
    voice_menu: String,
    voice_server: String,
    channels_of: String,
    more_channels: String,
    recent_chats: String,
    chat_unread: String,
    camera_on: String,
    turn_off_camera: String,
}
const LOCALES: [(&str, &str); 37] = [
    ("bg", include_str!("../../ui/src/locales/bg/tray.json")),
    ("bs", include_str!("../../ui/src/locales/bs/tray.json")),
    ("cs", include_str!("../../ui/src/locales/cs/tray.json")),
    ("da", include_str!("../../ui/src/locales/da/tray.json")),
    ("de", include_str!("../../ui/src/locales/de/tray.json")),
    ("el", include_str!("../../ui/src/locales/el/tray.json")),
    ("en", include_str!("../../ui/src/locales/en/tray.json")),
    ("es", include_str!("../../ui/src/locales/es/tray.json")),
    ("et", include_str!("../../ui/src/locales/et/tray.json")),
    ("fi", include_str!("../../ui/src/locales/fi/tray.json")),
    ("fr", include_str!("../../ui/src/locales/fr/tray.json")),
    ("ga", include_str!("../../ui/src/locales/ga/tray.json")),
    ("hi", include_str!("../../ui/src/locales/hi/tray.json")),
    ("hr", include_str!("../../ui/src/locales/hr/tray.json")),
    ("hu", include_str!("../../ui/src/locales/hu/tray.json")),
    ("is", include_str!("../../ui/src/locales/is/tray.json")),
    ("it", include_str!("../../ui/src/locales/it/tray.json")),
    ("ja", include_str!("../../ui/src/locales/ja/tray.json")),
    ("ko", include_str!("../../ui/src/locales/ko/tray.json")),
    ("lt", include_str!("../../ui/src/locales/lt/tray.json")),
    ("lv", include_str!("../../ui/src/locales/lv/tray.json")),
    ("mt", include_str!("../../ui/src/locales/mt/tray.json")),
    ("nb", include_str!("../../ui/src/locales/nb/tray.json")),
    ("nl", include_str!("../../ui/src/locales/nl/tray.json")),
    ("pl", include_str!("../../ui/src/locales/pl/tray.json")),
    ("pt", include_str!("../../ui/src/locales/pt/tray.json")),
    ("ro", include_str!("../../ui/src/locales/ro/tray.json")),
    ("sk", include_str!("../../ui/src/locales/sk/tray.json")),
    ("sl", include_str!("../../ui/src/locales/sl/tray.json")),
    ("sr", include_str!("../../ui/src/locales/sr/tray.json")),
    ("sv", include_str!("../../ui/src/locales/sv/tray.json")),
    ("tlh", include_str!("../../ui/src/locales/tlh/tray.json")),
    ("tr", include_str!("../../ui/src/locales/tr/tray.json")),
    ("uk", include_str!("../../ui/src/locales/uk/tray.json")),
    ("zh", include_str!("../../ui/src/locales/zh/tray.json")),
    (
        "zh-HK",
        include_str!("../../ui/src/locales/zh-HK/tray.json"),
    ),
    (
        "zh-TW",
        include_str!("../../ui/src/locales/zh-TW/tray.json"),
    ),
];

fn labels_for(code: &str) -> Labels {
    let find = |wanted: &str| LOCALES.iter().find(|(lang, _)| *lang == wanted);
    let (_, json) = find(code)
        .or_else(|| find("en"))
        .expect("English is bundled");
    serde_json::from_str(json).expect("tray locale files are valid (checked by tests)")
}

/// Picks the tray language: the app setting, else the system locale, else English.
fn labels(setting: Option<&str>, system: Option<&str>) -> Labels {
    // Klingon is only ever an explicit choice in the settings, never taken from the system.
    let system = system.map(system_language).filter(|code| code != "tlh");
    let lang = setting.map(str::to_owned).or(system);
    labels_for(lang.as_deref().unwrap_or("en"))
}

/// Traditional Chinese by region subtag: Hong Kong and Macau read the Hong Kong variant.
const TRADITIONAL_CHINESE_REGIONS: [(&str, &str); 3] =
    [("hk", "zh-HK"), ("mo", "zh-HK"), ("tw", "zh-TW")];

/// System languages served by a bundled sibling: generic Norwegian (`no`) and Nynorsk (`nn`)
/// readers get the Norwegian Bokmål translation rather than English.
const ALIASES: [(&str, &str); 2] = [("nn", "nb"), ("no", "nb")];

/// The bundled language code for a system locale such as `de_AT.UTF-8` → `de` or
/// `sr_RS@latin` → `sr`. Chinese picks Simplified for `Hans` (also `zh_Hans_HK`), its region's
/// Traditional variant (`zh_TW` → `zh-TW`, `zh_HK` and `zh_MO` → `zh-HK`), and Taiwanese
/// Traditional for a bare `Hant` script.
fn system_language(locale: &str) -> String {
    let locale = locale.to_ascii_lowercase();
    let tag = locale.split(['.', '@']).next().unwrap_or_default();
    let mut subtags = tag.split(['_', '-']);
    let base = subtags.next().unwrap_or_default();
    if base != "zh" {
        let alias = ALIASES.iter().find(|(from, _)| *from == base);
        return alias.map_or(base, |(_, to)| to).to_owned();
    }
    let subtags: Vec<&str> = subtags.collect();
    if subtags.contains(&"hans") {
        return "zh".to_owned();
    }
    if let Some((_, code)) = TRADITIONAL_CHINESE_REGIONS
        .iter()
        .find(|(region, _)| subtags.contains(region))
    {
        return (*code).to_owned();
    }
    if subtags.contains(&"hant") {
        return "zh-TW".to_owned();
    }
    "zh".to_owned()
}

impl Labels {
    /// The tooltip's status for the icon's look.
    fn status(&self, look: Look) -> &str {
        match look {
            Look::Disconnected => &self.disconnected,
            Look::Connecting => &self.connecting,
            Look::Idle => &self.connected,
            Look::Talking => &self.talking,
            Look::Muted => &self.muted,
        }
    }
}

/// Tooltip text shown when hovering the tray icon; `camera` is "Camera on" while the own camera
/// is on air (FR-8.22).
fn tooltip(status: &str, camera: Option<&str>) -> String {
    match camera {
        Some(camera) => format!("Mumcord – {status} · {camera}"),
        None => format!("Mumcord – {status}"),
    }
}

/// Everything a backend draws, taken from the state under one lock.
struct View {
    icon: Image<'static>,
    tooltip: String,
    /// Only built when the menu may have changed.
    menu: Option<Vec<Entry>>,
}

/// The tray's live state, kept in Tauri state.
pub struct Tray {
    backend: Backend,
    base: Image<'static>,
    state: Mutex<TrayState>,
}

enum Backend {
    Tauri(Box<TauriTray>),
    /// Our own StatusNotifierItem (FR-2.52).
    #[cfg(target_os = "linux")]
    Ksni(ksni::Handle<linux::KsniTray>),
}

impl Backend {
    /// The Tauri tray; the StatusNotifierItem runs its menu actions itself.
    fn tauri(&self) -> Option<&TauriTray> {
        match self {
            Self::Tauri(handles) => Some(handles),
            #[cfg(target_os = "linux")]
            Self::Ksni(_) => None,
        }
    }
}

/// The Tauri tray icon and the menu it shows. The menu is rebuilt only when its entries change;
/// the replaced menu is dropped with its items.
struct TauriTray {
    icon: TrayIcon,
    menu: Mutex<Shown>,
}

#[derive(Default)]
struct Shown {
    entries: Vec<Entry>,
    /// The action of each clickable item; item ids are indices into it.
    actions: Vec<Action>,
}

/// The flat, outlined tray mark (64 px; trays render at 16–32 px): the full-colour app icon's
/// cap details, colours and gradients turn to noise at tray size.
fn base_icon() -> Image<'static> {
    tauri::include_image!("icons/tray.png")
}

/// Creates the tray. Failing to create it is logged; the app works without one.
#[cfg(target_os = "linux")]
pub fn init(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        match linux::spawn(&app).await {
            Ok(handle) => {
                app.manage(Tray {
                    backend: Backend::Ksni(handle),
                    base: base_icon(),
                    state: Mutex::new(initial_state(&app)),
                });
                refresh(&app, Change::Menu);
            }
            Err(e) => {
                tracing::warn!(error = %e, "no StatusNotifierItem tray available; falling back to the Tauri tray");
                let main = app.clone();
                if let Err(e) = app.run_on_main_thread(move || init_tauri(&main)) {
                    tracing::warn!(error = %e, "creating the tray icon failed");
                }
            }
        }
    });
}

#[cfg(not(target_os = "linux"))]
pub fn init(app: &AppHandle) {
    init_tauri(app);
}

fn init_tauri(app: &AppHandle) {
    match build(app) {
        Ok(tray) => {
            app.manage(tray);
            refresh(app, Change::Menu);
        }
        Err(e) => tracing::warn!(error = %e, "creating the tray icon failed"),
    }
}

fn build(app: &AppHandle) -> tauri::Result<Tray> {
    let base = base_icon();
    let mut builder = TrayIconBuilder::with_id("main")
        .menu(&Menu::new(app)?)
        // A menu bar item opens its menu on click (macOS); elsewhere a click shows the window
        // and the menu is on right click.
        .show_menu_on_left_click(cfg!(target_os = "macos"))
        .on_menu_event(on_menu_event);
    #[cfg(not(target_os = "macos"))]
    {
        use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
        builder = builder.on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                window::show(tray.app_handle());
            }
        });
    }
    builder = builder.icon(compose(&base, TrayState::default().icon()));
    Ok(Tray {
        backend: Backend::Tauri(Box::new(TauriTray {
            icon: builder.build(app)?,
            menu: Mutex::new(Shown::default()),
        })),
        base,
        state: Mutex::new(initial_state(app)),
    })
}

/// A new tray starts disconnected, with the current Do Not Disturb state.
fn initial_state(app: &AppHandle) -> TrayState {
    let dnd = match app.state::<Engine>().settings() {
        Ok(settings) => Dnd::from(&crate::dnd::state_from(&settings, crate::dnd::system(app))),
        Err(e) => {
            tracing::warn!(error = %e, "reading the Do Not Disturb setting for the tray failed");
            Dnd::default()
        }
    };
    TrayState {
        dnd,
        ..TrayState::default()
    }
}

impl From<&DndState> for Dnd {
    fn from(state: &DndState) -> Self {
        Self {
            manual: state.manual,
            system: state.follow_system && state.system.on == Some(true),
        }
    }
}

fn on_menu_event(app: &AppHandle, event: MenuEvent) {
    let action = app.try_state::<Tray>().and_then(|tray| {
        let handles = tray.backend.tauri()?;
        let shown = handles.menu.lock().unwrap_or_else(|e| e.into_inner());
        shown.action(event.id().as_ref())
    });
    if let Some(action) = action {
        perform(app, action);
    }
    // A check item toggles itself on click; the engine's echo decides the real state.
    refresh(app, Change::Menu);
}

impl Shown {
    /// The action of the clicked item with this id.
    fn action(&self, id: &str) -> Option<Action> {
        let index: usize = id.parse().ok()?;
        self.actions.get(index).cloned()
    }
}

/// What a clicked menu action does, decided from the tray state at the time of the click.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Show,
    SetMute(bool),
    SetDeaf(bool),
    SetDnd(bool),
    TurnOffCamera(ServerId),
    Join {
        server_id: ServerId,
        channel_id: u32,
    },
    OpenChat {
        server_id: ServerId,
        conversation: Conversation,
    },
    Settings,
    Quit,
    /// The click has nothing to act on (any more).
    Nothing,
}

/// Mute, Deafen and Do Not Disturb flip what the state shows; the voice server item joins the
/// channel the user is in on that server.
fn plan(state: &TrayState, action: Action) -> Step {
    let target = state.voice_target();
    match action {
        Action::Show => Step::Show,
        Action::Mute => Step::SetMute(!target.is_some_and(|s| s.muted)),
        Action::Deafen => Step::SetDeaf(!target.is_some_and(|s| s.deafened)),
        Action::Dnd => Step::SetDnd(!state.dnd.manual),
        Action::TurnOffCamera(server_id) => Step::TurnOffCamera(server_id),
        Action::VoiceServer(server_id) => match state
            .connected()
            .find(|s| s.id == server_id)
            .and_then(|s| s.own_channel())
        {
            Some(channel_id) => Step::Join {
                server_id,
                channel_id,
            },
            None => Step::Nothing,
        },
        Action::Join {
            server_id,
            channel_id,
        } => Step::Join {
            server_id,
            channel_id,
        },
        Action::OpenChat {
            server_id,
            conversation,
        } => Step::OpenChat {
            server_id,
            conversation,
        },
        Action::Settings => Step::Settings,
        Action::Quit => Step::Quit,
    }
}

/// Runs a clicked menu action.
fn perform(app: &AppHandle, action: Action) {
    let Some(state) = app
        .try_state::<Tray>()
        .map(|tray| lock(&tray.state).clone())
    else {
        return;
    };
    let engine = app.state::<Engine>();
    let result = match plan(&state, action) {
        Step::Show => {
            window::show(app);
            Ok(())
        }
        Step::SetMute(on) => engine.set_self_mute(on),
        Step::SetDeaf(on) => engine.set_self_deaf(on),
        Step::SetDnd(on) => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = crate::dnd::set(&app, |s| s.do_not_disturb = on).await {
                    tracing::warn!(error = %e, "switching Do Not Disturb from the tray failed");
                }
            });
            Ok(())
        }
        Step::TurnOffCamera(server_id) => {
            engine.camera_turn_off(to_engine_server_id(server_id));
            Ok(())
        }
        Step::Join {
            server_id,
            channel_id,
        } => engine.join_channel(to_engine_server_id(server_id), channel_id),
        Step::OpenChat {
            server_id,
            conversation,
        } => {
            window::show(app);
            if let Err(e) = (NotificationActivated {
                server_id,
                conversation,
                message_id: None,
            })
            .emit(app)
            {
                tracing::warn!(error = %e, "telling the UI to open a chat from the tray failed");
            }
            Ok(())
        }
        Step::Settings => {
            window::show(app);
            if let Err(e) = (TraySettingsRequested {}).emit(app) {
                tracing::warn!(error = %e, "telling the UI to open the settings failed");
            }
            Ok(())
        }
        Step::Quit => {
            window::quit(app);
            Ok(())
        }
        Step::Nothing => Ok(()),
    };
    if let Err(e) = result {
        tracing::warn!(error = %e, "tray action failed");
    }
}

fn lock(state: &Mutex<TrayState>) -> std::sync::MutexGuard<'_, TrayState> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

/// The tray texts in the current app language.
fn current_labels(app: &AppHandle) -> Labels {
    let setting = app
        .state::<Engine>()
        .settings()
        .ok()
        .and_then(|s| s.language);
    let system = std::env::var("LANG").ok();
    labels(setting.as_deref(), system.as_deref())
}

/// Updates the tray from an engine event of `server_id` (called for every forwarded event).
pub fn on_engine_event(app: &AppHandle, server_id: ServerId, event: &EngineEvent) {
    let Some(tray) = app.try_state::<Tray>() else {
        return;
    };
    let name = || {
        app.state::<Engine>()
            .server_name(to_engine_server_id(server_id))
            .unwrap_or_else(|e| {
                tracing::warn!(error = %e, "reading the server name for the tray failed");
                None
            })
            .unwrap_or_default()
    };
    let change = lock(&tray.state).apply(server_id, event, name);
    refresh(app, change);
}

/// The UI reported new unread counts, mentions or recent chats.
pub fn attention_changed(app: &AppHandle, attention: TrayAttention) {
    if let Some(tray) = app.try_state::<Tray>() {
        let mut state = lock(&tray.state);
        if state.attention == attention {
            return;
        }
        state.attention = attention;
    }
    refresh(app, Change::Menu);
}

/// Do Not Disturb was switched, or the system's state changed.
pub fn dnd_changed(app: &AppHandle, state: &DndState) {
    let dnd = Dnd::from(state);
    if let Some(tray) = app.try_state::<Tray>() {
        let mut state = lock(&tray.state);
        if state.dnd == dnd {
            return;
        }
        state.dnd = dnd;
    }
    refresh(app, Change::Menu);
}

/// The app language changed, so the menu texts follow it.
pub fn language_changed(app: &AppHandle) {
    refresh(app, Change::Menu);
}

fn view(app: &AppHandle, tray: &Tray, change: Change) -> View {
    let labels = current_labels(app);
    view_of(&tray.base, &lock(&tray.state), &labels, change)
}

fn view_of(base: &Image<'static>, state: &TrayState, labels: &Labels, change: Change) -> View {
    View {
        icon: compose(base, state.icon()),
        tooltip: tooltip(
            labels.status(state.look()),
            state.camera.map(|_| labels.camera_on.as_str()),
        ),
        menu: (change == Change::Menu).then(|| menu_model(state, labels)),
    }
}

/// Redraws what `change` touched: the icon and tooltip, and for [`Change::Menu`] the menu.
fn refresh(app: &AppHandle, change: Change) {
    if change == Change::None {
        return;
    }
    let Some(tray) = app.try_state::<Tray>() else {
        return;
    };
    let view = view(app, &tray, change);
    match &tray.backend {
        // Tauri's tray and menu calls wait for the main thread. Made from the engine event task
        // while holding the menu lock, they deadlock with a refresh the main thread makes itself
        // (a sync command or a menu click), freezing the window and all engine events. On the
        // main thread they run directly (and right away when already there).
        Backend::Tauri(_) => {
            let main = app.clone();
            let result = app.run_on_main_thread(move || {
                if let Some(tray) = main.try_state::<Tray>()
                    && let Some(handles) = tray.backend.tauri()
                {
                    refresh_tauri(&main, handles, view);
                }
            });
            if let Err(e) = result {
                tracing::warn!(error = %e, "updating the tray icon failed");
            }
        }
        #[cfg(target_os = "linux")]
        Backend::Ksni(handle) => {
            let handle = handle.clone();
            // Updates run in order of spawning per handle only loosely; each carries a whole
            // view, and the newest event refreshes again, so a late one is soon replaced.
            tauri::async_runtime::spawn(async move {
                handle.update(|t| t.show(view)).await;
            });
        }
    }
}

fn refresh_tauri(app: &AppHandle, handles: &TauriTray, view: View) {
    let mut result = handles.icon.set_tooltip(Some(view.tooltip));
    result = result.and_then(|()| handles.icon.set_icon(Some(view.icon)));
    if let Some(entries) = view.menu {
        let mut shown = handles.menu.lock().unwrap_or_else(|e| e.into_inner());
        if shown.entries != entries {
            let mut actions = Vec::new();
            result = result
                .and_then(|()| tauri_menu(app, &entries, &mut actions))
                .and_then(|menu| handles.icon.set_menu(Some(menu)));
            *shown = Shown { entries, actions };
        }
    }
    if let Err(e) = result {
        tracing::warn!(error = %e, "updating the tray icon failed");
    }
}

fn tauri_menu<R: Runtime>(
    app: &AppHandle<R>,
    entries: &[Entry],
    actions: &mut Vec<Action>,
) -> tauri::Result<Menu<R>> {
    let menu = Menu::new(app)?;
    for entry in entries {
        menu.append(&*tauri_item(app, entry, actions)?)?;
    }
    Ok(menu)
}

/// One Tauri menu item; clickable items get the index of their action as id.
fn tauri_item<R: Runtime>(
    app: &AppHandle<R>,
    entry: &Entry,
    actions: &mut Vec<Action>,
) -> tauri::Result<Box<dyn IsMenuItem<R>>> {
    fn id(actions: &mut Vec<Action>, action: &Action) -> String {
        actions.push(action.clone());
        (actions.len() - 1).to_string()
    }
    let dot = |dot: Option<menu::Dot>| dot.map(|d| icon::dot(d.colour(), DOT_SIZE));
    Ok(match entry {
        Entry::Info { label, dot: d } => match dot(*d) {
            Some(image) => Box::new(IconMenuItem::new(
                app,
                label,
                false,
                Some(image),
                None::<&str>,
            )?),
            None => Box::new(MenuItem::new(app, label, false, None::<&str>)?),
        },
        Entry::Separator => Box::new(PredefinedMenuItem::separator(app)?),
        Entry::Button {
            action,
            label,
            dot: d,
        } => {
            let id = id(actions, action);
            match dot(*d) {
                Some(image) => Box::new(IconMenuItem::with_id(
                    app,
                    id,
                    label,
                    true,
                    Some(image),
                    None::<&str>,
                )?),
                None => Box::new(MenuItem::with_id(app, id, label, true, None::<&str>)?),
            }
        }
        Entry::Toggle {
            action,
            label,
            enabled,
            checked,
        } => Box::new(CheckMenuItem::with_id(
            app,
            id(actions, action),
            label,
            *enabled,
            *checked,
            None::<&str>,
        )?),
        Entry::Submenu { label, entries } => {
            let submenu = Submenu::new(app, label, !entries.is_empty())?;
            for entry in entries {
                submenu.append(&*tauri_item(app, entry, actions)?)?;
            }
            Box::new(submenu)
        }
    })
}

/// Whether a tray icon is actually on screen to bring a hidden window back.
pub async fn is_visible(app: &AppHandle) -> bool {
    if app.try_state::<Tray>().is_none() {
        return false;
    }
    host_present().await
}

/// On Linux the tray icon is a StatusNotifierItem; without a watcher (e.g. GNOME without
/// the AppIndicator extension) it is invisible even though creating it succeeded.
#[cfg(target_os = "linux")]
async fn host_present() -> bool {
    use ashpd::zbus;
    let check = async {
        let conn = zbus::Connection::session().await?;
        let proxy = zbus::fdo::DBusProxy::new(&conn).await?;
        let name = zbus::names::BusName::try_from("org.kde.StatusNotifierWatcher")?;
        Ok::<bool, zbus::Error>(proxy.name_has_owner(name).await?)
    };
    check.await.unwrap_or_else(|e| {
        tracing::warn!(error = %e, "checking for a system tray failed");
        false
    })
}

#[cfg(not(target_os = "linux"))]
async fn host_present() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_every_tray_text() {
        for (code, json) in LOCALES {
            let parsed: Labels = serde_json::from_str(json)
                .unwrap_or_else(|e| panic!("tray texts for {code} are incomplete: {e}"));
            assert!(
                !parsed.quit.is_empty() && !parsed.talking.is_empty(),
                "{code}"
            );
            for (text, placeholders) in [
                (&parsed.connected_in, &["{channel}"][..]),
                (&parsed.server_state, &["{server}", "{state}"]),
                (&parsed.channels_of, &["{server}"]),
                (&parsed.chat_unread, &["{name}", "{count}"]),
            ] {
                for placeholder in placeholders {
                    assert!(
                        text.contains(placeholder),
                        "{code}: {text} lacks {placeholder}"
                    );
                }
            }
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/src/locales");
        let folders = std::fs::read_dir(dir)
            .expect("locales folder exists")
            // GLOSSARY.md lives next to the language folders.
            .filter(|entry| entry.as_ref().is_ok_and(|e| e.path().is_dir()))
            .count();
        assert_eq!(
            folders,
            LOCALES.len(),
            "a language folder is missing from LOCALES"
        );
    }

    #[test]
    fn tray_language_follows_setting_then_system() {
        assert_eq!(labels(Some("de"), Some("es_ES.UTF-8")).quit, "Beenden");
        assert_eq!(labels(None, Some("es_ES.UTF-8")).quit, "Salir");
        assert_eq!(labels(None, Some("fr_FR.UTF-8")).quit, "Quitter");
        assert_eq!(labels(None, Some("xx_XX")).quit, "Quit");
        assert_eq!(labels(None, None).quit, "Quit");
    }

    #[test]
    fn tray_uses_klingon_only_when_chosen_in_the_settings() {
        let klingon = labels(Some("tlh"), None).quit;
        assert_ne!(klingon, "Quit");
        assert_eq!(labels(None, Some("tlh")).quit, "Quit");
        assert_eq!(labels(None, Some("tlh_001.UTF-8")).quit, "Quit");
        assert_eq!(labels(Some("tlh"), Some("de_DE.UTF-8")).quit, klingon);
    }

    #[test]
    fn tray_uses_turkish_from_the_setting_or_the_system() {
        let turkish = labels(Some("tr"), None).quit;
        assert_ne!(turkish, "Quit");
        assert_eq!(labels(None, Some("tr_TR.UTF-8")).quit, turkish);
        assert_eq!(labels(None, Some("tr")).quit, turkish);
        assert_eq!(labels(Some("tr"), Some("de_DE.UTF-8")).quit, turkish);
    }

    #[test]
    fn tray_uses_bosnian_from_the_setting_or_the_system() {
        let bosnian = labels(Some("bs"), None).quit;
        assert_ne!(bosnian, "Quit");
        assert_eq!(labels(None, Some("bs_BA.UTF-8")).quit, bosnian);
        assert_eq!(labels(None, Some("bs")).quit, bosnian);
        assert_eq!(labels(Some("bs"), Some("de_DE.UTF-8")).quit, bosnian);
    }

    #[test]
    fn tray_uses_hindi_from_the_setting_or_the_system() {
        let hindi = labels(Some("hi"), None).quit;
        assert_ne!(hindi, "Quit");
        assert_eq!(labels(None, Some("hi_IN.UTF-8")).quit, hindi);
        assert_eq!(labels(None, Some("hi")).quit, hindi);
        assert_eq!(labels(Some("hi"), Some("de_DE.UTF-8")).quit, hindi);
    }

    #[test]
    fn tray_uses_ukrainian_from_the_setting_or_the_system() {
        let ukrainian = labels(Some("uk"), None).quit;
        assert_ne!(ukrainian, "Quit");
        assert_eq!(labels(None, Some("uk_UA.UTF-8")).quit, ukrainian);
        assert_eq!(labels(None, Some("uk")).quit, ukrainian);
        assert_eq!(labels(Some("uk"), Some("de_DE.UTF-8")).quit, ukrainian);
        assert_eq!(labels(None, Some("ru_RU.UTF-8")).quit, "Quit");
    }

    #[test]
    fn tray_uses_norwegian_bokmal_from_the_setting_or_the_system() {
        let bokmal = labels(Some("nb"), None).quit;
        assert_ne!(bokmal, "Quit");
        assert_eq!(labels(None, Some("nb_NO.UTF-8")).quit, bokmal);
        assert_eq!(labels(None, Some("no_NO.UTF-8")).quit, bokmal);
        assert_eq!(labels(None, Some("nn_NO.UTF-8")).quit, bokmal);
        assert_eq!(labels(Some("nb"), Some("de_DE.UTF-8")).quit, bokmal);
    }

    #[test]
    fn tray_uses_icelandic_from_the_setting_or_the_system() {
        let icelandic = labels(Some("is"), None).quit;
        assert_ne!(icelandic, "Quit");
        assert_eq!(labels(None, Some("is_IS.UTF-8")).quit, icelandic);
        assert_eq!(labels(None, Some("is")).quit, icelandic);
        assert_eq!(labels(Some("is"), Some("de_DE.UTF-8")).quit, icelandic);
    }

    #[test]
    fn tray_uses_serbian_for_every_serbian_system_locale() {
        let serbian = labels(Some("sr"), None).quit;
        assert_ne!(serbian, "Quit");
        assert_eq!(labels(None, Some("sr_RS.UTF-8")).quit, serbian);
        assert_eq!(labels(None, Some("sr_RS@latin")).quit, serbian);
        assert_eq!(labels(None, Some("sr-Cyrl-RS")).quit, serbian);
        assert_eq!(labels(Some("sr"), Some("de_DE.UTF-8")).quit, serbian);
    }

    #[test]
    fn tray_uses_japanese_from_the_setting_or_the_system() {
        let japanese = labels(Some("ja"), None).quit;
        assert_ne!(japanese, "Quit");
        assert_eq!(labels(None, Some("ja_JP.UTF-8")).quit, japanese);
        assert_eq!(labels(None, Some("ja")).quit, japanese);
        assert_eq!(labels(Some("ja"), Some("de_DE.UTF-8")).quit, japanese);
    }

    #[test]
    fn tray_uses_korean_from_the_setting_or_the_system() {
        let korean = labels(Some("ko"), None).quit;
        assert_ne!(korean, "Quit");
        assert_eq!(labels(None, Some("ko_KR.UTF-8")).quit, korean);
        assert_eq!(labels(None, Some("ko")).quit, korean);
        assert_eq!(labels(Some("ko"), Some("de_DE.UTF-8")).quit, korean);
    }

    #[test]
    fn tray_uses_simplified_chinese_only_for_simplified_locales() {
        let chinese = labels(Some("zh"), None).quit;
        assert_ne!(chinese, "Quit");
        assert_eq!(labels(None, Some("zh_CN.UTF-8")).quit, chinese);
        assert_eq!(labels(None, Some("zh_SG.UTF-8")).quit, chinese);
        assert_eq!(labels(None, Some("zh_Hans_TW.UTF-8")).quit, chinese);
        assert_eq!(labels(None, Some("zh_Hans_HK.UTF-8")).quit, chinese);
        assert_ne!(labels(None, Some("zh_HK.UTF-8")).quit, chinese);
        assert_ne!(labels(None, Some("zh_TW.UTF-8")).quit, chinese);
    }

    #[test]
    fn tray_uses_traditional_chinese_for_taiwan_and_hant() {
        let taiwan = labels(Some("zh-TW"), None).quit;
        assert_ne!(taiwan, "Quit");
        assert_ne!(taiwan, labels(Some("zh"), None).quit);
        assert_eq!(labels(None, Some("zh_TW.UTF-8")).quit, taiwan);
        assert_eq!(labels(None, Some("zh-Hant-TW")).quit, taiwan);
        assert_eq!(labels(None, Some("zh-Hant")).quit, taiwan);
        assert_eq!(labels(Some("zh-TW"), Some("de_DE.UTF-8")).quit, taiwan);
    }

    #[test]
    fn system_locales_map_to_bundled_codes() {
        for (locale, code) in [
            ("zh_TW.UTF-8", "zh-TW"),
            ("zh-Hant", "zh-TW"),
            ("zh_HK.UTF-8", "zh-HK"),
            ("zh_MO.UTF-8", "zh-HK"),
            ("zh-Hant-MO", "zh-HK"),
            ("zh_Hans_HK.UTF-8", "zh"),
            ("zh_CN.UTF-8", "zh"),
            ("no_NO.UTF-8", "nb"),
            ("nn_NO.UTF-8", "nb"),
            ("sr_RS@latin", "sr"),
            ("bs_BA.UTF-8", "bs"),
            ("ru_RU.UTF-8", "ru"),
        ] {
            assert_eq!(system_language(locale), code, "{locale}");
        }
    }

    #[test]
    fn tray_uses_hong_kong_chinese_for_hong_kong_and_macau() {
        let hong_kong = labels(Some("zh-HK"), None).quit;
        assert_ne!(hong_kong, "Quit");
        assert_ne!(hong_kong, labels(Some("zh"), None).quit);
        assert_eq!(labels(None, Some("zh_HK.UTF-8")).quit, hong_kong);
        assert_eq!(labels(None, Some("zh_MO.UTF-8")).quit, hong_kong);
        assert_eq!(labels(None, Some("zh-Hant-HK")).quit, hong_kong);
        assert_eq!(labels(None, Some("zh-Hant-MO")).quit, hong_kong);
        assert_eq!(labels(Some("zh-HK"), Some("de_DE.UTF-8")).quit, hong_kong);
        assert_ne!(labels(None, Some("zh_CN.UTF-8")).quit, hong_kong);
    }

    #[test]
    fn tooltip_names_app_and_status() {
        assert_eq!(tooltip("Connected", None), "Mumcord – Connected");
        assert_eq!(
            tooltip("Connected", Some("Camera on")),
            "Mumcord – Connected · Camera on"
        );
    }

    /// Two servers, both synced into their Lobby (channel 1); voice on server 2.
    fn two_servers() -> TrayState {
        let mut state = TrayState::default();
        state::fixtures::synced(&mut state, 1);
        state::fixtures::synced(&mut state, 2);
        state.voice = Some(2);
        state
    }

    #[test]
    fn mute_deafen_and_dnd_flip_what_the_tray_shows() {
        let mut state = two_servers();
        assert_eq!(plan(&state, Action::Mute), Step::SetMute(true));
        assert_eq!(plan(&state, Action::Deafen), Step::SetDeaf(true));
        assert_eq!(plan(&state, Action::Dnd), Step::SetDnd(true));

        let voice = state
            .servers
            .iter_mut()
            .find(|s| s.id == 2)
            .expect("server 2");
        voice.muted = true;
        voice.deafened = true;
        state.dnd.manual = true;
        assert_eq!(plan(&state, Action::Mute), Step::SetMute(false));
        assert_eq!(plan(&state, Action::Deafen), Step::SetDeaf(false));
        assert_eq!(plan(&state, Action::Dnd), Step::SetDnd(false));
    }

    #[test]
    fn mute_without_a_voice_target_mutes() {
        let mut state = two_servers();
        state.voice = None;
        state.servers.iter_mut().for_each(|s| s.muted = true);
        // Two servers and none holds the voice: there is nothing to read the state from.
        assert_eq!(plan(&state, Action::Mute), Step::SetMute(true));
    }

    #[test]
    fn the_voice_server_item_joins_the_own_channel_there() {
        let state = two_servers();
        assert_eq!(
            plan(&state, Action::VoiceServer(1)),
            Step::Join {
                server_id: 1,
                channel_id: 1
            }
        );
        assert_eq!(plan(&state, Action::VoiceServer(7)), Step::Nothing);
    }

    #[test]
    fn other_actions_pass_through() {
        let state = TrayState::default();
        let conversation = Conversation::Channel { channel_id: 3 };
        assert_eq!(plan(&state, Action::Show), Step::Show);
        assert_eq!(plan(&state, Action::Settings), Step::Settings);
        assert_eq!(plan(&state, Action::Quit), Step::Quit);
        assert_eq!(
            plan(&state, Action::TurnOffCamera(4)),
            Step::TurnOffCamera(4)
        );
        assert_eq!(
            plan(
                &state,
                Action::Join {
                    server_id: 4,
                    channel_id: 9
                }
            ),
            Step::Join {
                server_id: 4,
                channel_id: 9
            }
        );
        assert_eq!(
            plan(
                &state,
                Action::OpenChat {
                    server_id: 4,
                    conversation: conversation.clone()
                }
            ),
            Step::OpenChat {
                server_id: 4,
                conversation
            }
        );
    }

    #[test]
    fn menu_ids_find_their_action() {
        let shown = Shown {
            entries: Vec::new(),
            actions: vec![Action::Show, Action::Quit],
        };
        assert_eq!(shown.action("1"), Some(Action::Quit));
        assert_eq!(shown.action("2"), None);
        assert_eq!(shown.action("quit"), None);
    }

    #[test]
    fn view_names_the_state_and_builds_the_menu_only_when_it_changed() {
        let labels = labels_for("en");
        let mut state = two_servers();
        let view = view_of(&base_icon(), &state, &labels, Change::Icon);
        assert_eq!(view.tooltip, tooltip(&labels.connected, None));
        assert!(view.menu.is_none());

        state.camera = Some(2);
        let view = view_of(&base_icon(), &state, &labels, Change::Menu);
        assert_eq!(
            view.tooltip,
            tooltip(&labels.connected, Some(&labels.camera_on))
        );
        assert_eq!(view.menu, Some(menu_model(&state, &labels)));
        assert_eq!(view.icon.rgba(), compose(&base_icon(), state.icon()).rgba());

        let offline = view_of(&base_icon(), &TrayState::default(), &labels, Change::Icon);
        assert_eq!(offline.tooltip, tooltip(&labels.disconnected, None));
    }

    #[test]
    fn every_look_has_its_status_text() {
        let labels = labels_for("en");
        assert_eq!(labels.status(Look::Connecting), labels.connecting);
        assert_eq!(labels.status(Look::Talking), labels.talking);
        assert_eq!(labels.status(Look::Muted), labels.muted);
        assert_eq!(labels.status(Look::Idle), labels.connected);
    }

    #[test]
    fn system_dnd_counts_only_when_followed_and_on() {
        let state = |follow_system, on| DndState {
            manual: false,
            follow_system,
            system: crate::commands::dnd::SystemDnd { desktop: None, on },
        };
        assert!(Dnd::from(&state(true, Some(true))).system);
        assert!(!Dnd::from(&state(false, Some(true))).system);
        assert!(!Dnd::from(&state(true, None)).system);
        let manual = DndState {
            manual: true,
            ..state(false, None)
        };
        assert!(Dnd::from(&manual).manual);
    }

    // macOS only builds menus on the main thread, and test threads are never the main thread.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_tauri_menu_gives_clickable_items_the_index_of_their_action() {
        let app = tauri::test::mock_app();
        let entries = vec![
            Entry::Info {
                label: "Server".into(),
                dot: Some(menu::Dot::Connected),
            },
            Entry::Info {
                label: "Recent".into(),
                dot: None,
            },
            Entry::Separator,
            Entry::Toggle {
                action: Action::Mute,
                label: "Mute".into(),
                enabled: true,
                checked: true,
            },
            Entry::Submenu {
                label: "Voice".into(),
                entries: vec![
                    Entry::Button {
                        action: Action::VoiceServer(2),
                        label: "S2".into(),
                        dot: Some(menu::Dot::Connected),
                    },
                    Entry::Button {
                        action: Action::Join {
                            server_id: 2,
                            channel_id: 1,
                        },
                        label: "Lobby".into(),
                        dot: None,
                    },
                ],
            },
            Entry::Submenu {
                label: "Chats".into(),
                entries: Vec::new(),
            },
            Entry::Button {
                action: Action::Quit,
                label: "Quit".into(),
                dot: None,
            },
        ];
        let mut actions = Vec::new();
        let menu = tauri_menu(app.handle(), &entries, &mut actions).expect("menu");
        assert_eq!(
            actions,
            vec![
                Action::Mute,
                Action::VoiceServer(2),
                Action::Join {
                    server_id: 2,
                    channel_id: 1
                },
                Action::Quit
            ]
        );

        let items = menu.items().expect("items");
        assert_eq!(items.len(), 7);
        let server = items[0].as_icon_menuitem().expect("dot row");
        assert_eq!(server.text().expect("menu item state"), "Server");
        assert!(!server.is_enabled().expect("menu item state"));
        assert!(
            !items[1]
                .as_menuitem()
                .expect("plain row")
                .is_enabled()
                .expect("menu item state")
        );
        assert!(items[2].as_predefined_menuitem().is_some());
        let mute = items[3].as_check_menuitem().expect("toggle");
        assert_eq!(mute.id().as_ref(), "0");
        assert!(mute.is_checked().expect("menu item state"));
        let voice = items[4].as_submenu().expect("submenu");
        assert!(voice.is_enabled().expect("menu item state"));
        let voice_items = voice.items().expect("menu item state");
        assert_eq!(voice_items[0].id().as_ref(), "1");
        assert!(voice_items[0].as_icon_menuitem().is_some());
        assert_eq!(voice_items[1].id().as_ref(), "2");
        assert!(
            !items[5]
                .as_submenu()
                .expect("submenu")
                .is_enabled()
                .expect("menu item state")
        );
        let quit = items[6].as_menuitem().expect("button");
        assert_eq!(quit.id().as_ref(), "3");
        assert!(quit.is_enabled().expect("menu item state"));
    }
}
