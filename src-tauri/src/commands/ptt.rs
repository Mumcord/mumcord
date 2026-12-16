//! Push-to-talk availability and key capture (FR-1.5, FR-1.21). Owned by the PTT task.

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::AppHandle;
#[cfg(target_os = "linux")]
use tauri::Manager;

use super::types::{ApiError, ApiResult, ErrorCode};
use crate::ptt;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PttUnavailableReason {
    /// Wayland session without the global-shortcuts portal.
    WaylandNoPortal,
    /// Global shortcuts could not be registered for another reason.
    RegistrationFailed,
    /// A mouse button is configured but "Allow mouse buttons" is off (Linux Wayland).
    MouseDisabled,
    /// Linux Wayland: the user is not in the `input` group, so mice cannot be read.
    MouseNeedsInputGroup,
    /// macOS: Mumcord lacks the Accessibility permission for the mouse event tap.
    MouseNeedsAccessibility,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum PttAvailability {
    Available,
    Unavailable { reason: PttUnavailableReason },
}

/// How mouse buttons reach push-to-talk on this system (FR-1.21, QA.4).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PttMouseSupport {
    /// Windows, macOS, X11: always available.
    Native,
    /// Linux Wayland: input devices are read directly, behind the opt-in setting.
    Evdev,
    None,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum PttMouseState {
    Ready,
    /// Wayland: mice exist but may not be read; show `sudo usermod -aG input $USER`.
    InputGroupMissing,
    /// macOS: the Accessibility permission is missing.
    AccessibilityMissing,
    /// Wayland: no mouse is connected (one plugged in later is picked up).
    NoDevice,
    /// No mouse backend on this platform.
    Unsupported,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PttMouseStatus {
    pub support: PttMouseSupport,
    /// On Wayland this is the device permission, also while `allowMouseButtons` is off.
    pub state: PttMouseState,
}

/// The desktop session as far as push-to-talk is concerned (FR-1.48).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct PttSession {
    /// Linux with a Wayland desktop: the compatibility mode switch applies.
    pub wayland_desktop: bool,
    /// Mumcord currently runs through XWayland and uses the X11 push-to-talk path.
    pub compatibility_active: bool,
    /// KDE Plasma: the settings can open KDE's Legacy X11 App Support page.
    pub kde: bool,
}

#[tauri::command]
pub async fn ptt_availability() -> ApiResult<PttAvailability> {
    Ok(ptt::availability().await)
}

/// Whether mouse buttons can be used for push-to-talk, and why not (FR-1.21, AC-1.37).
#[tauri::command]
pub async fn ptt_mouse_status() -> ApiResult<PttMouseStatus> {
    Ok(ptt::mouse_status())
}

/// Whether the compatibility mode switch applies and whether it is in effect right now; the
/// stored setting only takes effect after `app_restart`.
#[tauri::command]
pub fn ptt_session() -> ApiResult<PttSession> {
    Ok(session(&ptt::SessionEnv::current(), crate::kde::kde()))
}

fn session(env: &ptt::SessionEnv, kde: bool) -> PttSession {
    PttSession {
        wayland_desktop: env.wayland_desktop(),
        compatibility_active: env.compatibility_active(),
        kde,
    }
}

/// KDE only: opens System Settings → Legacy X11 App Support (`kcmshell6 kwinxwayland`, else
/// `systemsettings kcm_kwinxwayland`). `invalidInput` outside KDE, `io` if neither started.
#[tauri::command]
pub fn ptt_open_kde_x11_settings() -> ApiResult<()> {
    #[cfg(target_os = "linux")]
    if crate::kde::kde() {
        return crate::kde::open_kde_x11_settings().map_err(io_error);
    }
    Err(ApiError::new(ErrorCode::InvalidInput, "not KDE Plasma"))
}

/// KDE only: whether X11 apps may see mouse buttons now, and whether Mumcord can undo its change.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct KdeX11Access {
    pub allowed: bool,
    pub undo_available: bool,
}

#[cfg(target_os = "linux")]
impl From<crate::kde_x11::Access> for KdeX11Access {
    fn from(a: crate::kde_x11::Access) -> Self {
        Self {
            allowed: a.allowed,
            undo_available: a.undo_available,
        }
    }
}

#[cfg(target_os = "linux")]
/// Where the values from before Mumcord's change are kept, so it can be undone.
fn kde_x11_undo_file(app: &AppHandle) -> ApiResult<std::path::PathBuf> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
    undo_file_in(&dir)
}

#[cfg(target_os = "linux")]
fn undo_file_in(dir: &std::path::Path) -> ApiResult<std::path::PathBuf> {
    std::fs::create_dir_all(dir).map_err(io_error)?;
    Ok(dir.join("kde-x11-mouse-undo"))
}

#[cfg(target_os = "linux")]
fn io_error(e: std::io::Error) -> ApiError {
    ApiError::new(ErrorCode::Io, e.to_string())
}

/// A missing undo file means Mumcord changed nothing that could be undone.
#[cfg(target_os = "linux")]
fn undo_error(e: std::io::Error) -> ApiError {
    match e.kind() {
        std::io::ErrorKind::NotFound => ApiError::new(ErrorCode::InvalidInput, "nothing to undo"),
        _ => io_error(e),
    }
}

/// Waits for KWin to reload the settings that led to `access`.
#[cfg(target_os = "linux")]
async fn reload_kwin(
    access: crate::kde_x11::Access,
    reconfigure: impl std::future::Future<Output = zbus::Result<()>>,
) -> ApiResult<KdeX11Access> {
    reconfigure
        .await
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
    Ok(access.into())
}

fn not_kde() -> ApiError {
    ApiError::new(ErrorCode::InvalidInput, "not KDE Plasma")
}

#[cfg(target_os = "linux")]
fn require_kde() -> ApiResult<()> {
    kde_only(crate::kde::kde())
}

#[cfg(target_os = "linux")]
fn kde_only(kde: bool) -> ApiResult<()> {
    if kde { Ok(()) } else { Err(not_kde()) }
}

/// KDE only: whether KWin lets X11 apps see mouse buttons. `invalidInput` outside KDE, `io`
/// if the KDE settings cannot be read.
#[tauri::command]
pub fn ptt_kde_x11_access(app: AppHandle) -> ApiResult<KdeX11Access> {
    #[cfg(target_os = "linux")]
    {
        require_kde()?;
        crate::kde_x11::access(&crate::kde_x11::Kde, &kde_x11_undo_file(&app)?)
            .map(Into::into)
            .map_err(io_error)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = app;
        Err(not_kde())
    }
}

/// KDE only: allows mouse buttons for X11 apps in KDE's settings and asks KWin to reload.
/// `io` if the settings cannot be written, `internal` if KWin cannot be reached (the setting
/// is written; it applies at the next login). A Mumcord restart is needed afterwards.
#[tauri::command]
pub async fn ptt_kde_x11_allow_mouse(app: AppHandle) -> ApiResult<KdeX11Access> {
    #[cfg(target_os = "linux")]
    {
        require_kde()?;
        let access = crate::kde_x11::allow_mouse(&crate::kde_x11::Kde, &kde_x11_undo_file(&app)?)
            .map_err(io_error)?;
        reload_kwin(access, crate::kde_x11::reconfigure()).await
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = app;
        Err(not_kde())
    }
}

/// KDE only: puts back the settings from before `ptt_kde_x11_allow_mouse`. `invalidInput` if
/// there is nothing to undo; other errors as for allowing.
#[tauri::command]
pub async fn ptt_kde_x11_undo(app: AppHandle) -> ApiResult<KdeX11Access> {
    #[cfg(target_os = "linux")]
    {
        require_kde()?;
        let access = crate::kde_x11::undo(&crate::kde_x11::Kde, &kde_x11_undo_file(&app)?)
            .map_err(undo_error)?;
        reload_kwin(access, crate::kde_x11::reconfigure()).await
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = app;
        Err(not_kde())
    }
}

/// Validates a key the UI captured (`KeyboardEvent.code` plus modifiers, e.g. "Ctrl+KeyA",
/// or a mouse button: "MouseMiddle", "Mouse4", "Mouse5") and returns the string to store as
/// `pttKey` (e.g. "Ctrl+A"). Mouse buttons never open a desktop dialog. On Wayland the
/// desktop's shortcut dialog opens with `key` preselected and the user's choice is returned.
/// Errors: `invalidInput` for unusable keys (incl. left/right click, or a mouse button on
/// Wayland while the mouse setting is off) or a cancelled capture; `shortcutNotConfirmed`
/// when the desktop did not confirm the shortcut (dialog dismissed, no key, portal failure).
#[tauri::command]
pub async fn ptt_capture_key(app: AppHandle, key: String) -> ApiResult<String> {
    ptt::capture(&app, &key).await
}

/// Aborts a pending `ptt_capture_key`, which then fails with `invalidInput`.
#[tauri::command]
pub fn ptt_capture_cancel() -> ApiResult<()> {
    ptt::cancel_capture();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(future)
    }

    #[test]
    fn session_reports_compatibility_mode_and_kde() {
        let env = ptt::SessionEnv {
            session_type: Some("wayland".into()),
            wayland_display: Some("wayland-0".into()),
            gdk_backend: Some("x11".into()),
        };
        assert_eq!(
            session(&env, true),
            PttSession {
                wayland_desktop: true,
                compatibility_active: true,
                kde: true,
            }
        );
        assert_eq!(
            session(&ptt::SessionEnv::default(), false),
            PttSession {
                wayland_desktop: false,
                compatibility_active: false,
                kde: false,
            }
        );
        assert_eq!(
            ptt_session().ok(),
            Some(session(&ptt::SessionEnv::current(), crate::kde::kde()))
        );
    }

    #[test]
    fn mouse_status_and_cancel_commands_answer() {
        let _guard = crate::ptt::test_lock();
        assert_eq!(block_on(ptt_mouse_status()).ok(), Some(ptt::mouse_status()));
        assert!(ptt_capture_cancel().is_ok());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn kde_commands_refuse_other_desktops() {
        assert!(kde_only(true).is_ok());
        assert_eq!(
            kde_only(false).err().map(|e| (e.code, e.message)),
            Some((ErrorCode::InvalidInput, "not KDE Plasma".to_owned()))
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn allowing_and_undoing_reload_kwin_and_report_the_access() {
        use crate::kde_x11::tests::Fake;

        let dir = tempfile::tempdir().expect("tempdir");
        let undo_file = undo_file_in(&dir.path().join("data")).expect("undo file");
        assert!(dir.path().join("data").is_dir());
        let config = Fake::with(&[("XwaylandEavesdrops", "None")]);

        let access = crate::kde_x11::allow_mouse(&config, &undo_file).expect("allow");
        assert_eq!(
            block_on(reload_kwin(access, async { Ok(()) })).ok(),
            Some(KdeX11Access {
                allowed: true,
                undo_available: true,
            })
        );
        let unreachable = block_on(reload_kwin(access, async {
            Err(zbus::Error::Failure("no KWin".into()))
        }));
        assert_eq!(unreachable.err().map(|e| e.code), Some(ErrorCode::Internal));

        let access = crate::kde_x11::undo(&config, &undo_file).map_err(undo_error);
        assert_eq!(
            access.map(KdeX11Access::from).ok(),
            Some(KdeX11Access {
                allowed: false,
                undo_available: false,
            })
        );
        let again = crate::kde_x11::undo(&config, &undo_file).map_err(undo_error);
        assert_eq!(
            again.err().map(|e| (e.code, e.message)),
            Some((ErrorCode::InvalidInput, "nothing to undo".to_owned()))
        );
        let denied = undo_error(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        assert_eq!(denied.code, ErrorCode::Io);
    }
}
