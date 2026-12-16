//! Global push-to-talk shortcut, including the Wayland portal (FR-1.5, FR-1.21, Q4.11).
//!
//! Backends:
//! - X11, Windows, macOS: `tauri-plugin-global-shortcut`, which reports key press and release.
//! - Wayland sessions: the XDG desktop portal `GlobalShortcuts` interface (via `ashpd`). X11
//!   key grabs through XWayland only fire for focused windows unless the desktop allows more,
//!   so the modern path always uses the portal.
//! - Compatibility mode (FR-1.48): Mumcord itself runs through XWayland (`GDK_BACKEND=x11`,
//!   see [`crate::display`]) and uses the X11 path; the desktop's legacy X11 setting decides
//!   which global keys and mouse buttons reach it.
//! - Mouse buttons (`MouseMiddle`, `Mouse4`, `Mouse5`): [`mouse`] with a native backend per
//!   platform, or evdev on Wayland behind the opt-in setting (QA.4). Keyboard keys never
//!   reach the mouse backend and mouse keys never reach the plugin or the portal.
//!
//! Engine hook: this module knows nothing about audio. The engine installs a sink with
//! [`set_handler`] (typically `move |pressed| controls.set_ptt_pressed(pressed)`) and turns
//! push-to-talk on or off with [`configure`]. The handler only sees real state changes and
//! always gets a final `false` when push-to-talk is switched off while the key is held.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tauri::{AppHandle, Runtime};

use crate::commands::ptt::{PttAvailability, PttMouseStatus, PttUnavailableReason};
use crate::commands::types::{ApiError, ApiResult, ErrorCode};

mod mouse;
#[cfg(target_os = "linux")]
mod mouse_evdev;
#[cfg(target_os = "macos")]
mod mouse_macos;
#[cfg(target_os = "windows")]
mod mouse_windows;
// XInput2 raw button events work on every X11 desktop, the BSDs included.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod mouse_x11;
pub mod whisper;

use mouse::MouseButton;

/// Sink for push-to-talk state changes (`true` = key held).
pub type PttHandler = dyn Fn(bool) + Send + Sync;

/// Which mechanism delivers global key events in this session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    GlobalShortcut,
    Portal,
}

#[derive(Debug, PartialEq, Eq)]
pub enum KeyError {
    Empty,
    /// Only modifiers were pressed; global shortcuts need a main key.
    ModifierOnly,
    UnknownKey(String),
    /// More than one main key, or a modifier after the main key (or with a mouse button).
    InvalidFormat,
    /// Left or right click: never usable as push-to-talk.
    PrimaryMouseButton,
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => f.write_str("empty key"),
            Self::ModifierOnly => f.write_str("a key other than a modifier is required"),
            Self::UnknownKey(key) => write!(f, "unsupported key: {key}"),
            Self::InvalidFormat => f.write_str("expected modifiers followed by one key"),
            Self::PrimaryMouseButton => {
                f.write_str("left and right click cannot be used for push-to-talk")
            }
        }
    }
}

struct State {
    handler: Option<Arc<PttHandler>>,
    /// Whether key events are forwarded to the handler (push-to-talk switched on).
    forwarding: bool,
    pressed: bool,
    last_failure: Option<PttUnavailableReason>,
    /// The configured key is a mouse button.
    mouse_key: bool,
    /// Shortcut currently registered with the global-shortcut plugin.
    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "windows",
        target_os = "macos"
    ))]
    registered: Option<String>,
    #[cfg(target_os = "linux")]
    portal: Option<portal::Binding>,
    #[cfg(target_os = "linux")]
    capture_cancel: Option<tokio::sync::oneshot::Sender<()>>,
}

static STATE: Mutex<State> = Mutex::new(State {
    handler: None,
    forwarding: false,
    pressed: false,
    last_failure: None,
    mouse_key: false,
    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "windows",
        target_os = "macos"
    ))]
    registered: None,
    #[cfg(target_os = "linux")]
    portal: None,
    #[cfg(target_os = "linux")]
    capture_cancel: None,
});

/// Serialises (re)binding so concurrent settings changes and captures cannot interleave.
static OPERATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Serialises the tests that share this module's state, the mouse backend's and the handler.
#[cfg(test)]
pub(crate) fn test_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

fn state() -> MutexGuard<'static, State> {
    // The state stays consistent even if a handler panicked while it was locked.
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// App ID the portal files the shortcut under; set once at start-up.
#[cfg(target_os = "linux")]
static HOST_APP_ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Registration with the portal's host registry; done once, before the first portal call.
#[cfg(target_os = "linux")]
static HOST_APP_REGISTERED: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();

/// Sets the app ID (the desktop entry name) the portal should see. Without it the portal guesses
/// the app from the process tree and files the shortcut under e.g. the terminal that started
/// Mumcord.
#[cfg(target_os = "linux")]
pub fn set_host_app_id(app_id: &str) {
    if HOST_APP_ID.set(app_id.to_owned()).is_err() {
        tracing::warn!("portal app ID was already set");
    }
}

/// Registers Mumcord with `org.freedesktop.host.portal.Registry`. The portal only accepts this
/// as the first call on the D-Bus connection, so every portal path awaits it first.
#[cfg(target_os = "linux")]
pub(crate) async fn register_host_app() {
    HOST_APP_REGISTERED
        .get_or_init(|| async {
            let Some(app_id) = HOST_APP_ID.get() else {
                tracing::warn!("portal app ID not set; skipping host registration");
                return;
            };
            let result = match ashpd::AppID::try_from(app_id.as_str()) {
                Ok(id) => ashpd::register_host_app(id).await,
                Err(e) => Err(e),
            };
            match result {
                Ok(()) => tracing::info!("registered with the portal host registry"),
                // Older portals lack the registry; they fall back to guessing the app.
                Err(e) => tracing::info!(error = %e, "portal host registration unavailable"),
            }
        })
        .await;
}

/// Installs the sink that receives push-to-talk state changes; replaces any previous one.
pub fn set_handler(handler: impl Fn(bool) + Send + Sync + 'static) {
    state().handler = Some(Arc::new(handler));
}

/// Forwards a key state change to the handler, dropping repeats and presses while switched off.
fn emit(pressed: bool) {
    let handler = {
        let mut state = state();
        if pressed == state.pressed || (pressed && !state.forwarding) {
            return;
        }
        state.pressed = pressed;
        state.handler.clone()
    };
    if let Some(handler) = handler {
        handler(pressed);
    }
}

/// Switches push-to-talk on with `key` (the stored `pttKey`) or off with `None`.
///
/// On Wayland this may show the portal's consent dialog if the binding is new or changed.
pub async fn configure<R: Runtime>(
    app: &AppHandle<R>,
    key: Option<&str>,
) -> Result<(), PttUnavailableReason> {
    configure_on(app, key, current_backend()).await
}

/// [`configure`] in a session whose keyboard keys arrive through `backend`.
async fn configure_on<R: Runtime>(
    app: &AppHandle<R>,
    key: Option<&str>,
    backend: Backend,
) -> Result<(), PttUnavailableReason> {
    let _guard = OPERATION.lock().await;
    let Some(key) = key else {
        deactivate(app);
        return Ok(());
    };
    let mouse_button = match parse_key(key) {
        Ok(PttKey::Mouse(button)) => Some(button),
        _ => None,
    };
    let result = if let Some(button) = mouse_button {
        // Only one trigger at a time: drop the keyboard shortcut first.
        unregister_global(app);
        close_portal();
        mouse::start(backend, button)
    } else {
        mouse::stop();
        match backend {
            Backend::GlobalShortcut => register_global(app, key),
            Backend::Portal => activate_portal(key).await,
        }
    };
    let mut state = state();
    state.mouse_key = mouse_button.is_some();
    state.last_failure = result.err();
    state.forwarding = result.is_ok();
    result
}

fn deactivate<R: Runtime>(app: &AppHandle<R>) {
    state().forwarding = false;
    unregister_global(app);
    mouse::stop();
    // Never leave the engine transmitting because the key was held while switching off.
    emit(false);
}

/// Applies "Allow mouse buttons (requires input group)" (Linux Wayland only, FR-1.39). Call
/// [`configure`] afterwards so a configured mouse button starts or stops.
pub fn set_evdev_mouse_allowed(allowed: bool) {
    mouse::set_evdev_allowed(allowed);
}

/// Whether and how mouse buttons can be used for push-to-talk (AC-1.37).
pub fn mouse_status() -> PttMouseStatus {
    mouse::status()
}

/// Current availability for the UI (FR-1.5).
pub async fn availability() -> PttAvailability {
    availability_on(current_backend(), portal_reachable()).await
}

/// [`availability`] with keyboard keys arriving through `backend`; `portal_reachable` is only
/// awaited when the portal is needed.
async fn availability_on(
    backend: Backend,
    portal_reachable: impl std::future::Future<Output = bool>,
) -> PttAvailability {
    let (mouse_key, last_failure) = {
        let state = state();
        (state.mouse_key, state.last_failure)
    };
    // A mouse button does not need the portal.
    let uses_portal = backend == Backend::Portal && !mouse_key;
    let portal_reachable = uses_portal && portal_reachable.await;
    availability_from(uses_portal, portal_reachable, last_failure)
}

fn availability_from(
    uses_portal: bool,
    portal_reachable: bool,
    last_failure: Option<PttUnavailableReason>,
) -> PttAvailability {
    let reason = if uses_portal && !portal_reachable {
        Some(PttUnavailableReason::WaylandNoPortal)
    } else {
        last_failure
    };
    match reason {
        Some(reason) => PttAvailability::Unavailable { reason },
        None => PttAvailability::Available,
    }
}

/// Validates a key captured by the UI and returns the string to store as `pttKey`.
///
/// On Wayland the portal binds the shortcut with `key` as the preferred trigger; the user
/// confirms or changes it in the desktop's dialog and the chosen trigger is returned. If the
/// desktop already knows the shortcut but has no key for it, its shortcut settings open
/// instead. Desktop failures are `shortcutNotConfirmed`, never `invalidInput`.
pub async fn capture<R: Runtime>(app: &AppHandle<R>, key: &str) -> ApiResult<String> {
    capture_with(app, key, current_backend(), mouse::capturable()).await
}

/// [`capture`] with keyboard keys arriving through `backend`; `mouse_capturable` tells
/// whether mouse buttons can be used in this session.
async fn capture_with<R: Runtime>(
    app: &AppHandle<R>,
    key: &str,
    backend: Backend,
    mouse_capturable: bool,
) -> ApiResult<String> {
    let invalid = |err: KeyError| ApiError::new(ErrorCode::InvalidInput, err.to_string());
    match parse_key(key).map_err(invalid)? {
        PttKey::Mouse(button) if mouse_capturable => Ok(button.name().to_owned()),
        PttKey::Mouse(_) => Err(ApiError::new(
            ErrorCode::InvalidInput,
            "mouse buttons are not enabled for push-to-talk",
        )),
        PttKey::Keyboard(normalized) => match backend {
            Backend::GlobalShortcut => Ok(normalized),
            Backend::Portal => capture_portal(app, &normalized).await,
        },
    }
}

/// Aborts a pending portal capture, which then fails with `invalidInput`.
pub fn cancel_capture() {
    #[cfg(target_os = "linux")]
    if let Some(cancel) = state().capture_cancel.take() {
        // The capture may have finished in the meantime; then there is nothing to cancel.
        let _ = cancel.send(());
    }
}

pub(crate) fn current_backend() -> Backend {
    if SessionEnv::current().runs_on_wayland() {
        Backend::Portal
    } else {
        Backend::GlobalShortcut
    }
}

/// The window-system environment this process sees (Linux only; elsewhere always empty).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionEnv {
    pub session_type: Option<String>,
    pub wayland_display: Option<String>,
    pub gdk_backend: Option<String>,
}

impl SessionEnv {
    /// Reads `XDG_SESSION_TYPE`, `WAYLAND_DISPLAY` and `GDK_BACKEND` from the environment.
    pub fn current() -> Self {
        #[cfg(target_os = "linux")]
        {
            Self {
                session_type: std::env::var("XDG_SESSION_TYPE").ok(),
                wayland_display: std::env::var("WAYLAND_DISPLAY").ok(),
                gdk_backend: std::env::var("GDK_BACKEND").ok(),
            }
        }
        #[cfg(not(target_os = "linux"))]
        Self::default()
    }

    /// Whether the desktop session is Wayland; `XDG_SESSION_TYPE` wins when set.
    pub fn wayland_desktop(&self) -> bool {
        match self
            .session_type
            .as_deref()
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("wayland") => true,
            Some("x11") => false,
            _ => self
                .wayland_display
                .as_deref()
                .is_some_and(|display| !display.is_empty()),
        }
    }

    /// Whether GTK is told to use X11 first, i.e. Mumcord runs through XWayland on a Wayland
    /// desktop. `WAYLAND_DISPLAY` stays set then, so it alone says nothing about our windows.
    pub fn gdk_prefers_x11(&self) -> bool {
        self.gdk_backend
            .as_deref()
            .and_then(|list| list.split(',').next())
            .is_some_and(|first| first.trim().eq_ignore_ascii_case("x11"))
    }

    /// Whether our windows talk to the Wayland compositor directly (portal path).
    pub fn runs_on_wayland(&self) -> bool {
        self.wayland_desktop() && !self.gdk_prefers_x11()
    }

    /// Compatibility mode in effect: a Wayland desktop with Mumcord on XWayland (FR-1.48).
    pub fn compatibility_active(&self) -> bool {
        self.wayland_desktop() && self.gdk_prefers_x11()
    }
}

// ---------------------------------------------------------------------------------------------
// Key strings
// ---------------------------------------------------------------------------------------------

/// Modifiers in canonical order with their spellings (UI `KeyboardEvent`, plugin, portal).
const MODIFIERS: [(&str, &[&str]); 4] = [
    ("Ctrl", &["ctrl", "control"]),
    ("Alt", &["alt", "option"]),
    ("Shift", &["shift"]),
    ("Super", &["super", "meta", "cmd", "command", "logo", "win"]),
];

/// `KeyboardEvent.code` values of modifier keys pressed on their own.
const MODIFIER_CODES: [&str; 8] = [
    "ControlLeft",
    "ControlRight",
    "AltLeft",
    "AltRight",
    "ShiftLeft",
    "ShiftRight",
    "MetaLeft",
    "MetaRight",
];

/// Named keys (canonical = `KeyboardEvent.code`) with their XKB keysym for the portal.
/// Letters, digits and F1–F24 are handled separately.
const NAMED_KEYS: [(&str, &str); 52] = [
    ("Space", "space"),
    ("Enter", "Return"),
    ("Tab", "Tab"),
    ("Escape", "Escape"),
    ("Backspace", "BackSpace"),
    ("Delete", "Delete"),
    ("Insert", "Insert"),
    ("Home", "Home"),
    ("End", "End"),
    ("PageUp", "Prior"),
    ("PageDown", "Next"),
    ("ArrowUp", "Up"),
    ("ArrowDown", "Down"),
    ("ArrowLeft", "Left"),
    ("ArrowRight", "Right"),
    ("CapsLock", "Caps_Lock"),
    ("NumLock", "Num_Lock"),
    ("ScrollLock", "Scroll_Lock"),
    ("PrintScreen", "Print"),
    ("Pause", "Pause"),
    ("Backquote", "grave"),
    ("Minus", "minus"),
    ("Equal", "equal"),
    ("BracketLeft", "bracketleft"),
    ("BracketRight", "bracketright"),
    ("Backslash", "backslash"),
    ("Semicolon", "semicolon"),
    ("Quote", "apostrophe"),
    ("Comma", "comma"),
    ("Period", "period"),
    ("Slash", "slash"),
    ("Numpad0", "KP_0"),
    ("Numpad1", "KP_1"),
    ("Numpad2", "KP_2"),
    ("Numpad3", "KP_3"),
    ("Numpad4", "KP_4"),
    ("Numpad5", "KP_5"),
    ("Numpad6", "KP_6"),
    ("Numpad7", "KP_7"),
    ("Numpad8", "KP_8"),
    ("Numpad9", "KP_9"),
    ("NumpadAdd", "KP_Add"),
    ("NumpadSubtract", "KP_Subtract"),
    ("NumpadMultiply", "KP_Multiply"),
    ("NumpadDivide", "KP_Divide"),
    ("NumpadDecimal", "KP_Decimal"),
    ("NumpadEnter", "KP_Enter"),
    ("NumpadEqual", "KP_Equal"),
    ("AudioVolumeUp", "XF86AudioRaiseVolume"),
    ("AudioVolumeDown", "XF86AudioLowerVolume"),
    ("AudioVolumeMute", "XF86AudioMute"),
    ("MediaPlayPause", "XF86AudioPlay"),
];

/// A validated push-to-talk key.
#[derive(Debug, PartialEq, Eq)]
enum PttKey {
    /// Canonical keyboard shortcut, e.g. `"Ctrl+A"`.
    Keyboard(String),
    Mouse(MouseButton),
}

/// Parses a stored or captured key: mouse buttons (`"Mouse4"`) or keyboard shortcuts.
fn parse_key(raw: &str) -> Result<PttKey, KeyError> {
    match mouse::parse(raw) {
        Some(result) => result.map(PttKey::Mouse),
        None => normalize_key(raw).map(PttKey::Keyboard),
    }
}

/// Normalises a shortcut such as `"control+KeyA"` or `"Ctrl+F13"` to the canonical form
/// `"Ctrl+A"` (modifiers in the order Ctrl, Alt, Shift, Super; then exactly one key).
pub fn normalize_key(raw: &str) -> Result<String, KeyError> {
    let tokens: Vec<&str> = raw.split('+').map(str::trim).collect();
    if raw.trim().is_empty() {
        return Err(KeyError::Empty);
    }
    let (key, modifiers) = tokens.split_last().ok_or(KeyError::Empty)?;
    let mut held = [false; MODIFIERS.len()];
    for token in modifiers {
        let index = modifier_index(token).ok_or(KeyError::InvalidFormat)?;
        held[index] = true;
    }
    if key.is_empty() {
        return Err(KeyError::InvalidFormat);
    }
    if modifier_index(key).is_some() || MODIFIER_CODES.iter().any(|c| c.eq_ignore_ascii_case(key)) {
        return Err(KeyError::ModifierOnly);
    }
    let key = canonical_key(key).ok_or_else(|| KeyError::UnknownKey((*key).to_owned()))?;
    let mut parts: Vec<&str> = MODIFIERS
        .iter()
        .zip(held)
        .filter_map(|((name, _), on)| on.then_some(*name))
        .collect();
    parts.push(&key);
    Ok(parts.join("+"))
}

fn modifier_index(token: &str) -> Option<usize> {
    MODIFIERS
        .iter()
        .position(|(_, spellings)| spellings.iter().any(|s| s.eq_ignore_ascii_case(token)))
}

fn canonical_key(key: &str) -> Option<String> {
    let upper = key.to_ascii_uppercase();
    let single = upper
        .strip_prefix("KEY")
        .or_else(|| upper.strip_prefix("DIGIT"))
        .unwrap_or(&upper);
    if single.len() == 1 && single.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Some(single.to_owned());
    }
    if let Some(number) = upper.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()) {
        return (1..=24).contains(&number).then(|| format!("F{number}"));
    }
    NAMED_KEYS
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(key))
        .map(|(name, _)| (*name).to_owned())
}

/// Converts a canonical key to the XDG "shortcuts" format used as the portal's preferred
/// trigger, e.g. `"Ctrl+A"` → `"CTRL+a"`. `None` if the key has no known keysym.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub(crate) fn portal_trigger(canonical: &str) -> Option<String> {
    let (key, modifiers) = canonical
        .rsplit_once('+')
        .map_or((canonical, ""), |(m, k)| (k, m));
    let keysym = if key.len() == 1 {
        key.to_ascii_lowercase()
    } else if key.starts_with('F') && key[1..].parse::<u8>().is_ok() {
        key.to_owned()
    } else {
        let (_, keysym) = NAMED_KEYS.iter().find(|(name, _)| *name == key)?;
        (*keysym).to_owned()
    };
    let mut parts: Vec<&str> = modifiers
        .split('+')
        .filter(|m| !m.is_empty())
        .map(|m| match m {
            "Ctrl" => "CTRL",
            "Alt" => "ALT",
            "Shift" => "SHIFT",
            _ => "LOGO",
        })
        .collect();
    parts.push(&keysym);
    Some(parts.join("+"))
}

// ---------------------------------------------------------------------------------------------
// Global-shortcut plugin (X11, Windows, macOS)
// ---------------------------------------------------------------------------------------------

#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "windows",
    target_os = "macos"
))]
fn register_global<R: Runtime>(app: &AppHandle<R>, key: &str) -> Result<(), PttUnavailableReason> {
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

    let key = normalize_key(key).map_err(|err| {
        tracing::warn!("push-to-talk key rejected: {err}");
        PttUnavailableReason::RegistrationFailed
    })?;
    if state().registered.as_deref() == Some(key.as_str()) {
        return Ok(());
    }
    unregister_global(app);
    app.global_shortcut()
        .on_shortcut(key.as_str(), |_app, _shortcut, event| {
            emit(event.state == ShortcutState::Pressed);
        })
        .map_err(|err| {
            tracing::warn!("registering the push-to-talk shortcut failed: {err}");
            PttUnavailableReason::RegistrationFailed
        })?;
    state().registered = Some(key);
    Ok(())
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "windows",
    target_os = "macos"
)))]
fn register_global<R: Runtime>(
    _app: &AppHandle<R>,
    _key: &str,
) -> Result<(), PttUnavailableReason> {
    Err(PttUnavailableReason::RegistrationFailed)
}

fn unregister_global<R: Runtime>(app: &AppHandle<R>) {
    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "windows",
        target_os = "macos"
    ))]
    {
        use tauri_plugin_global_shortcut::GlobalShortcutExt;

        let Some(key) = state().registered.take() else {
            return;
        };
        if let Err(err) = app.global_shortcut().unregister(key.as_str()) {
            tracing::warn!("unregistering the push-to-talk shortcut failed: {err}");
        }
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "windows",
        target_os = "macos"
    )))]
    let _ = app;
}

// ---------------------------------------------------------------------------------------------
// XDG desktop portal (Wayland)
// ---------------------------------------------------------------------------------------------

#[cfg(target_os = "linux")]
pub(crate) async fn portal_reachable() -> bool {
    register_host_app().await;
    match ashpd::desktop::global_shortcuts::GlobalShortcuts::new().await {
        Ok(_) => true,
        Err(err) => {
            tracing::info!("global shortcuts portal unavailable: {err}");
            false
        }
    }
}

#[cfg(target_os = "linux")]
async fn activate_portal(key: &str) -> Result<(), PttUnavailableReason> {
    let bound = state().portal.as_ref().map(|binding| binding.key.clone());
    if bound.as_deref() == Some(key) {
        return Ok(());
    }
    let preferred = normalize_key(key).ok().and_then(|k| portal_trigger(&k));
    match bind_ptt(preferred.as_deref()).await {
        // Keep the user's stored key: it is what `configure` is called with next time.
        Ok((binding, trigger)) => {
            if trigger.is_none() {
                // The session is live; a key assigned later in the desktop settings works.
                tracing::warn!("the desktop has no key assigned to the push-to-talk shortcut");
            }
            replace_portal_binding(binding.with_key(key.to_owned()));
            Ok(())
        }
        Err(err) => Err(activation_failure(&err)),
    }
}

/// Why binding push-to-talk through the portal failed, for the UI.
#[cfg(target_os = "linux")]
fn activation_failure(err: &portal::BindError) -> PttUnavailableReason {
    if let portal::BindError::Unavailable(err) = err {
        tracing::warn!("global shortcuts portal unavailable: {err}");
        PttUnavailableReason::WaylandNoPortal
    } else {
        tracing::warn!("binding the push-to-talk shortcut via the portal failed: {err}");
        PttUnavailableReason::RegistrationFailed
    }
}

/// Push-to-talk's id and description in the portal session.
#[cfg(target_os = "linux")]
const PTT_SHORTCUT_ID: &str = "push-to-talk";
#[cfg(target_os = "linux")]
const PTT_SHORTCUT_DESCRIPTION: &str = "Push to talk";

/// Binds the push-to-talk shortcut in its own portal session; returns its trigger, if any.
#[cfg(target_os = "linux")]
async fn bind_ptt(
    preferred: Option<&str>,
) -> Result<(portal::Binding, Option<String>), portal::BindError> {
    let request = portal::Request {
        id: PTT_SHORTCUT_ID,
        description: PTT_SHORTCUT_DESCRIPTION,
        preferred_trigger: preferred,
    };
    let (binding, shortcuts) = portal::bind(&[request], ptt_sink()).await?;
    Ok((binding, portal::trigger_of(&shortcuts, PTT_SHORTCUT_ID)))
}

/// Forwards the push-to-talk shortcut's events; the portal also reports other sessions' ids.
#[cfg(target_os = "linux")]
fn ptt_sink() -> portal::Sink {
    Arc::new(|id, pressed| {
        if id == PTT_SHORTCUT_ID {
            emit(pressed);
        }
    })
}

/// How long the desktop's shortcut settings stay open for the user to assign a key.
#[cfg(target_os = "linux")]
const ASSIGN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

#[cfg(target_os = "linux")]
async fn capture_portal<R: Runtime>(app: &AppHandle<R>, normalized: &str) -> ApiResult<String> {
    let _guard = OPERATION.lock().await;
    let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
    state().capture_cancel = Some(cancel_tx);
    let preferred = portal_trigger(normalized);
    tracing::info!(
        "binding the push-to-talk shortcut via the portal (preferred trigger {preferred:?})"
    );
    let result = tokio::select! {
        result = bind_and_assign(app, preferred.as_deref()) => Some(result),
        _ = cancel_rx => None,
    };
    state().capture_cancel = None;
    match result {
        Some(Ok((binding, trigger))) => {
            tracing::info!("push-to-talk shortcut bound to {trigger:?}");
            replace_portal_binding(binding.with_key(trigger.clone()));
            Ok(trigger)
        }
        Some(Err(err)) => Err(capture_failure(Some(err))),
        None => Err(capture_failure(None)),
    }
}

/// The error of a portal capture that failed with `err`, or was cancelled (`None`).
#[cfg(target_os = "linux")]
fn capture_failure(err: Option<portal::BindError>) -> ApiError {
    let detail = match err {
        None => return ApiError::new(ErrorCode::InvalidInput, "key capture cancelled"),
        Some(portal::BindError::Cancelled) => "the shortcut dialog was dismissed".to_owned(),
        Some(portal::BindError::NoTrigger) => "no key was assigned to the shortcut".to_owned(),
        Some(err) => err.to_string(),
    };
    tracing::warn!("the desktop did not confirm the push-to-talk shortcut: {detail}");
    ApiError::new(ErrorCode::ShortcutNotConfirmed, detail)
}

/// Binds the shortcut; if the desktop returns it without a key (KDE does this, without any
/// dialog, for a shortcut it already knows), opens the desktop's shortcut settings and waits
/// until the user assigns one.
#[cfg(target_os = "linux")]
async fn bind_and_assign<R: Runtime>(
    app: &AppHandle<R>,
    preferred: Option<&str>,
) -> Result<(portal::Binding, String), portal::BindError> {
    let (binding, trigger) = bind_ptt(preferred).await?;
    if let Some(trigger) = trigger {
        return Ok((binding, trigger));
    }
    tracing::info!(
        "the desktop knows the push-to-talk shortcut but has no key assigned; \
         opening its shortcut settings"
    );
    let token = activation_token(app).await;
    if token.is_none() {
        tracing::warn!(
            "no activation token from the compositor; the desktop may keep its shortcut \
             settings in the background"
        );
    }
    match tokio::time::timeout(
        ASSIGN_TIMEOUT,
        portal::assign(&binding, PTT_SHORTCUT_ID, token),
    )
    .await
    {
        Ok(Ok(trigger)) => Ok((binding, trigger)),
        Ok(Err(err)) => {
            binding.close();
            Err(err)
        }
        Err(_elapsed) => {
            binding.close();
            Err(portal::BindError::NoTrigger)
        }
    }
}

/// Asks the compositor (through GTK) for an XDG activation token for our focused window.
///
/// The portal opens the shortcut settings as a separate app (on KDE: System Settings, often
/// already running). Wayland compositors only bring another app's window to the front with
/// a token tied to the user's latest input in our window; without one KDE merely flags
/// System Settings in the task bar and the user never sees it. Must run while our window
/// still has focus, right after the user's key press.
#[cfg(target_os = "linux")]
async fn activation_token<R: Runtime>(app: &AppHandle<R>) -> Option<String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // GTK may only be used on its main thread.
    if let Err(err) = app.run_on_main_thread(move || {
        // The receiver only goes away if the capture was cancelled meanwhile.
        let _ = tx.send(gtk_activation_token());
    }) {
        tracing::warn!("requesting an activation token failed: {err}");
        return None;
    }
    rx.await.ok().flatten()
}

#[cfg(target_os = "linux")]
fn gtk_activation_token() -> Option<String> {
    use gdk::gio::prelude::AppLaunchContextExt;

    let context = gdk::Display::default()?.app_launch_context()?;
    // GDK's Wayland backend ignores the app info; GIO's API merely requires one.
    let info = match gdk::gio::AppInfo::create_from_commandline(
        "true",
        None,
        gdk::gio::AppInfoCreateFlags::SUPPORTS_STARTUP_NOTIFICATION,
    ) {
        Ok(info) => info,
        Err(err) => {
            tracing::warn!("preparing the activation token request failed: {err}");
            return None;
        }
    };
    usable_token(context.startup_notify_id(Some(&info), &[]).as_deref())
}

/// An empty startup id means the display has no way to hand out tokens.
#[cfg(target_os = "linux")]
fn usable_token(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_owned)
}

/// Closes the live portal session, if any (a mouse button replaces the keyboard shortcut).
#[cfg(target_os = "linux")]
fn close_portal() {
    if let Some(old) = state().portal.take() {
        old.close();
    }
}

#[cfg(not(target_os = "linux"))]
fn close_portal() {}

/// Makes `binding` the live portal session and closes the previous one.
#[cfg(target_os = "linux")]
fn replace_portal_binding(binding: portal::Binding) {
    if let Some(old) = state().portal.replace(binding) {
        old.close();
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) async fn portal_reachable() -> bool {
    false
}

#[cfg(not(target_os = "linux"))]
async fn activate_portal(_key: &str) -> Result<(), PttUnavailableReason> {
    Err(PttUnavailableReason::WaylandNoPortal)
}

#[cfg(not(target_os = "linux"))]
async fn capture_portal<R: Runtime>(_app: &AppHandle<R>, normalized: &str) -> ApiResult<String> {
    Ok(normalized.to_owned())
}

/// The XDG `GlobalShortcuts` portal: one session per set of shortcuts (push-to-talk, the
/// global hotkeys of [`crate::hotkeys`]).
#[cfg(target_os = "linux")]
pub(crate) mod portal {
    use std::pin::Pin;
    use std::sync::Arc;

    use ashpd::ActivationToken;
    use ashpd::desktop::global_shortcuts::{
        BindShortcutsOptions, ConfigureShortcutsOptions, GlobalShortcuts, NewShortcut, Shortcut,
    };
    use ashpd::desktop::{CreateSessionOptions, ResponseError, Session};
    use ashpd::zbus::export::futures_core::Stream;
    use tauri::async_runtime::{self, JoinHandle};

    /// A shortcut to bind: a stable id, the description the desktop shows, and the trigger
    /// proposed to the user in the XDG "shortcuts" format.
    pub struct Request<'a> {
        pub id: &'a str,
        pub description: &'a str,
        pub preferred_trigger: Option<&'a str>,
    }

    /// Receives `(shortcut id, pressed)` for every activation and deactivation.
    pub type Sink = Arc<dyn Fn(&str, bool) + Send + Sync>;

    /// A live portal session with its shortcuts and the task listening to them.
    pub struct Binding {
        /// The key this binding was made for (push-to-talk's `pttKey`).
        pub key: String,
        session: Arc<Session<GlobalShortcuts>>,
        listener: JoinHandle<()>,
    }

    impl Binding {
        pub fn with_key(self, key: String) -> Self {
            Self { key, ..self }
        }

        pub fn close(self) {
            self.listener.abort();
            async_runtime::spawn(async move {
                if let Err(err) = self.session.close().await {
                    tracing::debug!("closing the old portal session failed: {err}");
                }
            });
        }
    }

    #[derive(Debug)]
    pub enum BindError {
        /// The portal or its GlobalShortcuts interface is missing.
        Unavailable(ashpd::Error),
        /// The user dismissed the consent dialog.
        Cancelled,
        /// No key was assigned to the shortcut.
        NoTrigger,
        Failed(ashpd::Error),
    }

    impl std::fmt::Display for BindError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Unavailable(err) => write!(f, "portal unavailable: {err}"),
                Self::Cancelled => f.write_str("dialog cancelled"),
                Self::NoTrigger => f.write_str("no trigger assigned"),
                Self::Failed(err) => write!(f, "{err}"),
            }
        }
    }

    /// Opens a new session and binds `shortcuts`; `sink` receives their key events. The
    /// desktop shows its consent dialog unless it remembers an earlier binding. Returns the
    /// binding (with an empty `key`) and the shortcuts as bound; [`trigger_of`] tells whether
    /// one has a key (the session stays live, so a key assigned later still works).
    ///
    /// KDE only shows its dialog for shortcuts it has never seen for this app; for a known
    /// one it answers at once with the stored key and ignores `preferred_trigger`.
    pub async fn bind(
        shortcuts: &[Request<'_>],
        sink: Sink,
    ) -> Result<(Binding, Vec<Shortcut>), BindError> {
        super::register_host_app().await;
        let portal = GlobalShortcuts::new()
            .await
            .map_err(BindError::Unavailable)?;
        // Subscribe before binding so no early press is lost.
        let activated = portal
            .receive_activated()
            .await
            .map_err(BindError::Failed)?;
        let deactivated = portal
            .receive_deactivated()
            .await
            .map_err(BindError::Failed)?;
        let session = portal
            .create_session(CreateSessionOptions::default())
            .await
            .map_err(BindError::Failed)?;
        let requested: Vec<NewShortcut> = shortcuts
            .iter()
            .map(|s| NewShortcut::new(s.id, s.description).preferred_trigger(s.preferred_trigger))
            .collect();
        let response = portal
            .bind_shortcuts(&session, &requested, None, BindShortcutsOptions::default())
            .await
            .and_then(|request| request.response());
        let bound = match response {
            Ok(bound) => bound,
            Err(err) => {
                close_quietly(&session).await;
                return Err(match err {
                    ashpd::Error::Response(ResponseError::Cancelled) => BindError::Cancelled,
                    err => BindError::Failed(err),
                });
            }
        };
        let bound = bound.shortcuts().to_vec();
        let listener = async_runtime::spawn(async move {
            // The proxy must outlive the signal streams.
            let _portal = portal;
            listen(Box::pin(activated), Box::pin(deactivated), sink).await;
        });
        let binding = Binding {
            key: String::new(),
            session: Arc::new(session),
            listener,
        };
        Ok((binding, bound))
    }

    /// Opens the desktop's settings for this session's shortcuts (portal version 2) and waits
    /// until shortcut `id` has a key; returns its trigger description.
    /// `activation_token` lets the desktop bring those settings to the front.
    pub async fn assign(
        binding: &Binding,
        id: &str,
        activation_token: Option<String>,
    ) -> Result<String, BindError> {
        super::register_host_app().await;
        let portal = GlobalShortcuts::new()
            .await
            .map_err(BindError::Unavailable)?;
        // The portal only sends our own sessions' signals; any session of this app sees the
        // same shortcut, so the session handle need not be compared.
        let mut changed = Box::pin(
            portal
                .receive_shortcuts_changed()
                .await
                .map_err(BindError::Failed)?,
        );
        let options = ConfigureShortcutsOptions::default()
            .set_activation_token(activation_token.map(ActivationToken::from));
        portal
            .configure_shortcuts(&binding.session, None, options)
            .await
            .map_err(BindError::Failed)?;
        while let Some(event) = next(&mut changed).await {
            if let Some(trigger) = trigger_of(event.shortcuts(), id) {
                return Ok(trigger);
            }
        }
        Err(BindError::NoTrigger)
    }

    /// The trigger description of shortcut `id` in `shortcuts`, if it has a key.
    pub fn trigger_of(shortcuts: &[Shortcut], id: &str) -> Option<String> {
        shortcuts
            .iter()
            .find(|s| s.id() == id)
            .map(|s| s.trigger_description().trim().to_owned())
            .filter(|t| !t.is_empty())
    }

    async fn close_quietly(session: &Session<GlobalShortcuts>) {
        if let Err(err) = session.close().await {
            tracing::debug!("closing the portal session failed: {err}");
        }
    }

    async fn listen(
        mut activated: Pin<Box<impl Stream<Item = ashpd::desktop::global_shortcuts::Activated>>>,
        mut deactivated: Pin<
            Box<impl Stream<Item = ashpd::desktop::global_shortcuts::Deactivated>>,
        >,
        sink: Sink,
    ) {
        // The portal sends the signals of all our sessions to every listener; each sink only
        // reacts to its own shortcut ids.
        loop {
            tokio::select! {
                Some(event) = next(&mut activated) => sink(event.shortcut_id(), true),
                Some(event) = next(&mut deactivated) => sink(event.shortcut_id(), false),
                else => break,
            }
        }
        tracing::warn!("global shortcuts portal signal streams ended");
    }

    async fn next<S: Stream>(stream: &mut Pin<Box<S>>) -> Option<S::Item> {
        std::future::poll_fn(|cx| stream.as_mut().poll_next(cx)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(session: Option<&str>, display: Option<&str>, gdk: Option<&str>) -> SessionEnv {
        SessionEnv {
            session_type: session.map(str::to_owned),
            wayland_display: display.map(str::to_owned),
            gdk_backend: gdk.map(str::to_owned),
        }
    }

    #[test]
    fn wayland_session_uses_portal() {
        assert!(env(Some("wayland"), None, None).runs_on_wayland());
        assert!(env(Some("Wayland"), Some(""), None).runs_on_wayland());
        assert!(env(None, Some("wayland-0"), None).runs_on_wayland());
        assert!(env(Some("tty"), Some("wayland-0"), None).runs_on_wayland());
        // GTK still picks Wayland first, so the portal stays in charge.
        assert!(env(Some("wayland"), Some("wayland-0"), Some("wayland,x11")).runs_on_wayland());
        assert!(env(Some("wayland"), Some("wayland-0"), Some("*")).runs_on_wayland());
    }

    #[test]
    fn x11_or_unknown_session_uses_global_shortcut() {
        assert!(!env(Some("x11"), None, None).runs_on_wayland());
        // An explicit X11 session wins over a nested Wayland display.
        assert!(!env(Some("x11"), Some("wayland-0"), None).runs_on_wayland());
        assert!(!env(None, None, None).runs_on_wayland());
        assert!(!env(None, Some(""), None).runs_on_wayland());
    }

    #[test]
    fn xwayland_uses_the_x11_path_although_wayland_display_is_set() {
        for gdk in ["x11", "X11", " x11 ,wayland"] {
            let session = env(Some("wayland"), Some("wayland-0"), Some(gdk));
            assert!(session.wayland_desktop());
            assert!(!session.runs_on_wayland(), "GDK_BACKEND={gdk}");
            assert!(session.compatibility_active(), "GDK_BACKEND={gdk}");
        }
        // Forcing X11 on a real X11 session is not compatibility mode.
        assert!(!env(Some("x11"), None, Some("x11")).compatibility_active());
        assert!(!env(Some("wayland"), Some("wayland-0"), None).compatibility_active());
    }

    #[test]
    fn availability_reports_missing_portal() {
        assert_eq!(
            availability_from(true, false, None),
            PttAvailability::Unavailable {
                reason: PttUnavailableReason::WaylandNoPortal
            }
        );
        // A missing portal explains more than an earlier failed bind.
        assert_eq!(
            availability_from(true, false, Some(PttUnavailableReason::RegistrationFailed)),
            PttAvailability::Unavailable {
                reason: PttUnavailableReason::WaylandNoPortal
            }
        );
        assert_eq!(
            availability_from(true, true, None),
            PttAvailability::Available
        );
    }

    #[test]
    fn availability_reports_failed_registration() {
        assert_eq!(
            availability_from(false, false, None),
            PttAvailability::Available
        );
        assert_eq!(
            availability_from(false, false, Some(PttUnavailableReason::RegistrationFailed)),
            PttAvailability::Unavailable {
                reason: PttUnavailableReason::RegistrationFailed
            }
        );
        assert_eq!(
            availability_from(true, true, Some(PttUnavailableReason::RegistrationFailed)),
            PttAvailability::Unavailable {
                reason: PttUnavailableReason::RegistrationFailed
            }
        );
    }

    #[test]
    fn normalizes_ui_key_codes() {
        assert_eq!(normalize_key("KeyA").as_deref(), Ok("A"));
        assert_eq!(normalize_key("Digit5").as_deref(), Ok("5"));
        assert_eq!(normalize_key("F13").as_deref(), Ok("F13"));
        assert_eq!(
            normalize_key("control+shift+KeyV").as_deref(),
            Ok("Ctrl+Shift+V")
        );
        assert_eq!(
            normalize_key("Meta+Alt+Ctrl+Space").as_deref(),
            Ok("Ctrl+Alt+Super+Space")
        );
        assert_eq!(normalize_key(" ctrl + f13 ").as_deref(), Ok("Ctrl+F13"));
        assert_eq!(normalize_key("numpad0").as_deref(), Ok("Numpad0"));
        assert_eq!(
            normalize_key("Ctrl+Ctrl+Backquote").as_deref(),
            Ok("Ctrl+Backquote")
        );
    }

    #[test]
    fn rejects_invalid_keys() {
        assert_eq!(normalize_key(""), Err(KeyError::Empty));
        assert_eq!(normalize_key("  "), Err(KeyError::Empty));
        assert_eq!(normalize_key("ControlLeft"), Err(KeyError::ModifierOnly));
        assert_eq!(
            normalize_key("Ctrl+ShiftRight"),
            Err(KeyError::ModifierOnly)
        );
        assert_eq!(normalize_key("Ctrl"), Err(KeyError::ModifierOnly));
        assert_eq!(
            normalize_key("F25"),
            Err(KeyError::UnknownKey("F25".into()))
        );
        assert_eq!(
            normalize_key("IntlRo"),
            Err(KeyError::UnknownKey("IntlRo".into()))
        );
        assert_eq!(normalize_key("A+B"), Err(KeyError::InvalidFormat));
        assert_eq!(normalize_key("Ctrl+"), Err(KeyError::InvalidFormat));
    }

    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "windows",
        target_os = "macos"
    ))]
    #[test]
    fn canonical_keys_are_accepted_by_the_plugin() {
        use tauri_plugin_global_shortcut::Shortcut;

        let letters = ('A'..='Z').chain('0'..='9').map(String::from);
        let functions = (1..=24).map(|n| format!("F{n}"));
        let named = NAMED_KEYS.iter().map(|(name, _)| (*name).to_owned());
        for key in letters.chain(functions).chain(named) {
            let shortcut = format!("Ctrl+Alt+Shift+Super+{key}");
            assert_eq!(normalize_key(&shortcut).as_deref(), Ok(shortcut.as_str()));
            assert!(
                shortcut.parse::<Shortcut>().is_ok(),
                "plugin rejects {shortcut}"
            );
        }
    }

    #[test]
    fn converts_to_portal_triggers() {
        assert_eq!(portal_trigger("A").as_deref(), Some("a"));
        assert_eq!(portal_trigger("Ctrl+F13").as_deref(), Some("CTRL+F13"));
        assert_eq!(
            portal_trigger("Ctrl+Alt+Shift+Super+5").as_deref(),
            Some("CTRL+ALT+SHIFT+LOGO+5")
        );
        assert_eq!(
            portal_trigger("Shift+PageUp").as_deref(),
            Some("SHIFT+Prior")
        );
        assert_eq!(portal_trigger("Backquote").as_deref(), Some("grave"));
        assert_eq!(portal_trigger("Unknown"), None);
    }

    /// Strings exactly as the wizard and settings build them from `KeyboardEvent`, through
    /// normalisation to the portal trigger (these reached KDE correctly in the field).
    #[test]
    fn ui_key_strings_reach_the_portal() {
        let cases = [
            ("KeyA", "a"),
            ("Ctrl+KeyZ", "CTRL+z"),
            ("Ctrl+Shift+KeyZ", "CTRL+SHIFT+z"),
            ("Alt+KeyE", "ALT+e"),
            ("Ctrl+Digit1", "CTRL+1"),
            ("Digit1", "1"),
            ("End", "End"),
            ("Ctrl+End", "CTRL+End"),
            ("F8", "F8"),
            ("Shift+F9", "SHIFT+F9"),
            ("Space", "space"),
            ("Meta+KeyQ", "LOGO+q"),
            ("Super+KeyQ", "LOGO+q"),
        ];
        for (ui, trigger) in cases {
            let canonical = normalize_key(ui).unwrap_or_else(|err| panic!("{ui}: {err}"));
            assert_eq!(portal_trigger(&canonical).as_deref(), Some(trigger), "{ui}");
        }
    }

    #[test]
    fn mouse_key_needs_no_portal() {
        // `availability` passes `uses_portal = false` for a mouse key, even on Wayland.
        assert_eq!(
            availability_from(false, false, None),
            PttAvailability::Available
        );
        assert_eq!(
            availability_from(
                false,
                false,
                Some(PttUnavailableReason::MouseNeedsInputGroup)
            ),
            PttAvailability::Unavailable {
                reason: PttUnavailableReason::MouseNeedsInputGroup
            }
        );
    }

    #[test]
    fn routes_mouse_and_keyboard_keys() {
        assert_eq!(parse_key("Mouse4"), Ok(PttKey::Mouse(MouseButton::Back)));
        assert_eq!(parse_key("Mouse5"), Ok(PttKey::Mouse(MouseButton::Forward)));
        assert_eq!(
            parse_key("MouseMiddle"),
            Ok(PttKey::Mouse(MouseButton::Middle))
        );
        assert_eq!(
            parse_key("Ctrl+KeyA"),
            Ok(PttKey::Keyboard("Ctrl+A".into()))
        );
        assert_eq!(parse_key("F13"), Ok(PttKey::Keyboard("F13".into())));
        assert_eq!(parse_key("MouseLeft"), Err(KeyError::PrimaryMouseButton));
        assert_eq!(parse_key("Shift+Mouse4"), Err(KeyError::InvalidFormat));
        // Mouse keys never reach the keyboard path (plugin or portal).
        assert!(normalize_key("Mouse4").is_err());
    }

    #[test]
    fn mouse_capture_returns_the_stored_name_without_the_portal() {
        let _guard = test_lock();
        let app = tauri::test::mock_app();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        // Native backends (X11, Windows, macOS) always accept mouse buttons.
        if current_backend() == Backend::GlobalShortcut {
            assert_eq!(
                runtime
                    .block_on(capture(app.handle(), "Mouse4"))
                    .ok()
                    .as_deref(),
                Some("Mouse4")
            );
        }
        let err = runtime.block_on(capture(app.handle(), "MouseRight")).err();
        assert_eq!(err.map(|e| e.code), Some(ErrorCode::InvalidInput));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn empty_activation_tokens_are_dropped() {
        assert_eq!(usable_token(None), None);
        assert_eq!(usable_token(Some("")), None);
        assert_eq!(usable_token(Some("  ")), None);
        assert_eq!(usable_token(Some("kwin-7")).as_deref(), Some("kwin-7"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn wayland_mouse_capture_needs_the_opt_in() {
        let _guard = test_lock();
        if current_backend() != Backend::Portal {
            return;
        }
        let app = tauri::test::mock_app();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        set_evdev_mouse_allowed(false);
        let err = runtime.block_on(capture(app.handle(), "Mouse5")).err();
        assert_eq!(err.map(|e| e.code), Some(ErrorCode::InvalidInput));
        assert_eq!(
            mouse_status().support,
            crate::commands::ptt::PttMouseSupport::Evdev
        );
        set_evdev_mouse_allowed(true);
        assert_eq!(
            runtime
                .block_on(capture(app.handle(), "Mouse5"))
                .ok()
                .as_deref(),
            Some("Mouse5")
        );
        set_evdev_mouse_allowed(false);
    }

    #[test]
    fn emit_forwards_only_changes_while_active() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        static CALLS: AtomicUsize = AtomicUsize::new(0);
        let _guard = test_lock();
        set_handler(|_| {
            CALLS.fetch_add(1, Ordering::SeqCst);
        });
        state().forwarding = false;
        emit(true);
        assert_eq!(CALLS.load(Ordering::SeqCst), 0, "press while switched off");
        state().forwarding = true;
        emit(true);
        emit(true);
        assert_eq!(CALLS.load(Ordering::SeqCst), 1, "repeat press is dropped");
        state().forwarding = false;
        emit(false);
        assert_eq!(
            CALLS.load(Ordering::SeqCst),
            2,
            "release always reaches the engine"
        );
    }

    static EMITTED: Mutex<Vec<bool>> = Mutex::new(Vec::new());

    /// Records what reaches the engine; push-to-talk starts switched on with the key up.
    fn record_emitted() {
        EMITTED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        set_handler(|pressed| {
            EMITTED
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(pressed);
        });
        let mut state = state();
        state.forwarding = true;
        state.pressed = false;
    }

    fn emitted() -> Vec<bool> {
        EMITTED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(future)
    }

    #[test]
    fn key_errors_explain_themselves() {
        assert_eq!(KeyError::Empty.to_string(), "empty key");
        assert_eq!(
            KeyError::ModifierOnly.to_string(),
            "a key other than a modifier is required"
        );
        assert_eq!(
            KeyError::UnknownKey("Hyper".into()).to_string(),
            "unsupported key: Hyper"
        );
        assert_eq!(
            KeyError::InvalidFormat.to_string(),
            "expected modifiers followed by one key"
        );
        assert_eq!(
            KeyError::PrimaryMouseButton.to_string(),
            "left and right click cannot be used for push-to-talk"
        );
    }

    #[test]
    fn switching_off_releases_a_held_key() {
        let _guard = test_lock();
        let app = tauri::test::mock_app();
        record_emitted();
        emit(true);
        assert_eq!(block_on(configure(app.handle(), None)), Ok(()));
        assert_eq!(emitted(), [true, false]);
        assert!(!state().forwarding);
        emit(true);
        assert_eq!(
            emitted(),
            [true, false],
            "presses are dropped while switched off"
        );
    }

    #[test]
    fn an_unusable_keyboard_key_is_reported_as_failed_registration() {
        let _guard = test_lock();
        let app = tauri::test::mock_app();
        record_emitted();
        assert_eq!(
            block_on(configure_on(
                app.handle(),
                Some("Ctrl"),
                Backend::GlobalShortcut
            )),
            Err(PttUnavailableReason::RegistrationFailed)
        );
        let state = state();
        assert!(!state.forwarding);
        assert!(!state.mouse_key);
        assert_eq!(
            state.last_failure,
            Some(PttUnavailableReason::RegistrationFailed)
        );
    }

    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "windows",
        target_os = "macos"
    ))]
    #[test]
    fn the_registered_key_is_kept_when_configured_again() {
        let _guard = test_lock();
        let app = tauri::test::mock_app();
        record_emitted();
        state().registered = Some("Ctrl+F9".to_owned());
        state().last_failure = Some(PttUnavailableReason::RegistrationFailed);
        // Without the plugin in the mock app, any (un)registration would panic.
        assert_eq!(
            block_on(configure_on(
                app.handle(),
                Some("control+F9"),
                Backend::GlobalShortcut
            )),
            Ok(())
        );
        let mut state = state();
        assert!(state.forwarding);
        assert_eq!(state.last_failure, None);
        state.registered = None;
        state.forwarding = false;
    }

    async fn portal_not_asked() -> bool {
        panic!("the portal must not be asked here")
    }

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    #[test]
    fn a_mouse_key_replaces_the_keyboard_shortcut() {
        let _guard = test_lock();
        let app = tauri::test::mock_app();
        record_emitted();
        // Wayland without the opt-in: refused before any device is opened.
        set_evdev_mouse_allowed(false);
        let backend = Backend::Portal;
        assert_eq!(
            block_on(configure_on(app.handle(), Some("Mouse4"), backend)),
            Err(PttUnavailableReason::MouseDisabled)
        );
        {
            let state = state();
            assert!(state.mouse_key);
            assert!(!state.forwarding);
        }
        assert_eq!(
            block_on(availability_on(backend, portal_not_asked())),
            PttAvailability::Unavailable {
                reason: PttUnavailableReason::MouseDisabled
            }
        );
        state().mouse_key = false;
        state().last_failure = None;
    }

    #[test]
    fn availability_asks_the_portal_only_for_keyboard_keys_on_wayland() {
        let _guard = test_lock();
        {
            let mut state = state();
            state.mouse_key = false;
            state.last_failure = None;
        }
        assert_eq!(
            block_on(availability_on(Backend::GlobalShortcut, portal_not_asked())),
            PttAvailability::Available
        );
        assert_eq!(
            block_on(availability_on(Backend::Portal, async { false })),
            PttAvailability::Unavailable {
                reason: PttUnavailableReason::WaylandNoPortal
            }
        );
        assert_eq!(
            block_on(availability_on(Backend::Portal, async { true })),
            PttAvailability::Available
        );
    }

    #[test]
    fn capture_validates_keys_per_session() {
        let app = tauri::test::mock_app();
        let capture =
            |key, backend, mouse| block_on(capture_with(app.handle(), key, backend, mouse));
        assert_eq!(
            capture("control+KeyA", Backend::GlobalShortcut, false)
                .ok()
                .as_deref(),
            Some("Ctrl+A")
        );
        assert_eq!(
            capture("mouse5", Backend::Portal, true).ok().as_deref(),
            Some("Mouse5")
        );
        let disabled = capture("Mouse4", Backend::Portal, false).err();
        assert_eq!(
            disabled.map(|e| (e.code, e.message)),
            Some((
                ErrorCode::InvalidInput,
                "mouse buttons are not enabled for push-to-talk".to_owned()
            ))
        );
        let modifier = capture("ShiftLeft", Backend::GlobalShortcut, true).err();
        assert_eq!(
            modifier.map(|e| (e.code, e.message)),
            Some((ErrorCode::InvalidInput, KeyError::ModifierOnly.to_string()))
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn cancel_capture_stops_a_pending_capture_once() {
        let _guard = test_lock();
        let (tx, mut rx) = tokio::sync::oneshot::channel();
        state().capture_cancel = Some(tx);
        cancel_capture();
        assert_eq!(rx.try_recv(), Ok(()));
        assert!(state().capture_cancel.is_none());
        // Nothing pending: a no-op.
        cancel_capture();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn portal_failures_map_to_reasons_and_errors() {
        use portal::BindError;

        assert_eq!(
            activation_failure(&BindError::Unavailable(ashpd::Error::NoResponse)),
            PttUnavailableReason::WaylandNoPortal
        );
        for err in [
            BindError::Cancelled,
            BindError::NoTrigger,
            BindError::Failed(ashpd::Error::NoResponse),
        ] {
            assert_eq!(
                activation_failure(&err),
                PttUnavailableReason::RegistrationFailed
            );
        }

        let cancelled = capture_failure(None);
        assert_eq!(cancelled.code, ErrorCode::InvalidInput);
        let not_confirmed = |err| {
            let error = capture_failure(Some(err));
            assert_eq!(error.code, ErrorCode::ShortcutNotConfirmed);
            error.message
        };
        assert_eq!(
            not_confirmed(BindError::Cancelled),
            "the shortcut dialog was dismissed"
        );
        assert_eq!(
            not_confirmed(BindError::NoTrigger),
            "no key was assigned to the shortcut"
        );
        assert!(
            not_confirmed(BindError::Unavailable(ashpd::Error::NoResponse))
                .starts_with("portal unavailable: ")
        );
        assert_eq!(
            not_confirmed(BindError::Failed(ashpd::Error::NoResponse)),
            ashpd::Error::NoResponse.to_string()
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_portal_sink_only_forwards_push_to_talk() {
        let _guard = test_lock();
        record_emitted();
        let sink = ptt_sink();
        sink("hotkey-mute", true);
        assert!(emitted().is_empty(), "other shortcuts of the app");
        sink(PTT_SHORTCUT_ID, true);
        sink(PTT_SHORTCUT_ID, false);
        assert_eq!(emitted(), [true, false]);
        state().forwarding = false;
    }

    /// X11 end-to-end: needs an X server on `DISPLAY` and `xdotool`. Use a private server
    /// (Xvfb, or `Xwayland :57` inside a Wayland session): the session's own XWayland forwards
    /// synthetic input to the compositor, so xdotool presses never reach the grab there. Run with
    /// `DISPLAY=:57 cargo test -p mumcord ptt::tests::x11_press_and_release -- --ignored`.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "needs an X11 display and xdotool"]
    fn x11_press_and_release() {
        let _guard = test_lock();
        use std::sync::mpsc;
        use std::time::Duration;

        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_global_shortcut::Builder::new().build())
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("mock app");
        let (tx, rx) = mpsc::channel();
        set_handler(move |pressed| tx.send(pressed).expect("test receiver alive"));
        register_global(app.handle(), "F9").expect("register F9");
        state().forwarding = true;

        let xdotool = |action: &str| {
            let status = std::process::Command::new("xdotool")
                .args([action, "F9"])
                .status()
                .expect("run xdotool");
            assert!(status.success());
        };
        xdotool("keydown");
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(true));
        xdotool("keyup");
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(false));

        state().forwarding = false;
        unregister_global(app.handle());
    }
}
