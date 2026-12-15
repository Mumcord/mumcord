//! Whether a screen reader is running (spec 22 section 8.5), only for the hint in the read-aloud
//! card (FR-22.45). Detection is incomplete by nature, so nothing else depends on it.
//!
//! - Windows: the system flag `SPI_GETSCREENREADER`, set by NVDA, JAWS and Narrator.
//! - macOS: `NSWorkspace.isVoiceOverEnabled`.
//! - Linux and FreeBSD: the `ScreenReaderEnabled` property of the desktop's accessibility bus
//!   (`org.a11y.Status`), which Orca sets. Unknown where the desktop runs no such bus.
//!
//! Debug builds take `MUMCORD_TEST_SCREEN_READER=1` (or `0`) instead, for the tests.

/// `Some(true)` while a screen reader runs, `None` when the system does not say.
pub async fn screen_reader_running() -> Option<bool> {
    if cfg!(debug_assertions)
        && let Some(forced) = forced(std::env::var("MUMCORD_TEST_SCREEN_READER").ok().as_deref())
    {
        return Some(forced);
    }
    system().await
}

/// The answer a test forces through the environment; only "1" means a screen reader runs.
fn forced(value: Option<&str>) -> Option<bool> {
    value.map(|value| value == "1")
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
#[zbus::proxy(
    interface = "org.a11y.Status",
    default_service = "org.a11y.Bus",
    default_path = "/org/a11y/bus"
)]
trait A11yStatus {
    #[zbus(property)]
    fn screen_reader_enabled(&self) -> zbus::Result<bool>;
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
async fn system() -> Option<bool> {
    let ask = async {
        let bus = zbus::Connection::session().await.ok()?;
        let status = A11yStatusProxy::new(&bus).await.ok()?;
        status.screen_reader_enabled().await.ok()
    };
    tokio::time::timeout(crate::CALL_TIMEOUT, ask)
        .await
        .ok()
        .flatten()
}

#[cfg(target_os = "windows")]
async fn system() -> Option<bool> {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETSCREENREADER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    use windows::core::BOOL;
    let mut running = BOOL(0);
    // SAFETY: SPI_GETSCREENREADER writes one BOOL to the pointer, which outlives the call.
    unsafe {
        SystemParametersInfoW(
            SPI_GETSCREENREADER,
            0,
            Some((&raw mut running).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .ok()?;
    Some(running.as_bool())
}

#[cfg(target_os = "macos")]
async fn system() -> Option<bool> {
    let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
    Some(workspace.isVoiceOverEnabled())
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "windows",
    target_os = "macos"
)))]
async fn system() -> Option<bool> {
    None
}

#[cfg(test)]
mod tests {
    use super::forced;

    #[test]
    fn the_test_hook_forces_the_answer_only_when_set() {
        assert_eq!(forced(None), None);
        assert_eq!(forced(Some("1")), Some(true));
        assert_eq!(forced(Some("0")), Some(false));
        assert_eq!(forced(Some("yes")), Some(false));
    }

    #[tokio::test]
    async fn the_environment_forces_the_answer_in_debug_builds() {
        // SAFETY: only this test reads or writes this variable.
        unsafe { std::env::set_var("MUMCORD_TEST_SCREEN_READER", "1") };
        assert_eq!(super::screen_reader_running().await, Some(true));
        // SAFETY: as above.
        unsafe { std::env::set_var("MUMCORD_TEST_SCREEN_READER", "0") };
        assert_eq!(super::screen_reader_running().await, Some(false));
        // SAFETY: as above.
        unsafe { std::env::remove_var("MUMCORD_TEST_SCREEN_READER") };
    }
}
