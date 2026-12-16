//! KDE Plasma detection and the one settings page Mumcord opens for it (FR-1.48).

/// KDE Plasma, on any session type.
pub fn kde() -> bool {
    #[cfg(target_os = "linux")]
    return is_kde(std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref());
    #[cfg(not(target_os = "linux"))]
    false
}

/// Whether `XDG_CURRENT_DESKTOP` (a colon-separated list) names KDE.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn is_kde(current_desktop: Option<&str>) -> bool {
    current_desktop.is_some_and(|desktops| {
        desktops
            .split(':')
            .any(|d| d.trim().eq_ignore_ascii_case("KDE"))
    })
}

/// Commands that open KDE's Legacy X11 App Support page, tried in order.
#[cfg(target_os = "linux")]
const KDE_X11_SETTINGS_ARGV: [[&str; 2]; 2] = [
    ["kcmshell6", "kwinxwayland"],
    ["systemsettings", "kcm_kwinxwayland"],
];

/// Opens KDE's Legacy X11 App Support settings. Fixed argv, no shell; the first command that
/// exists wins.
#[cfg(target_os = "linux")]
pub fn open_kde_x11_settings() -> std::io::Result<()> {
    spawn_first(&KDE_X11_SETTINGS_ARGV)
}

/// Starts the first of `commands` that can be started; the error of the last one otherwise.
#[cfg(target_os = "linux")]
fn spawn_first(commands: &[[&str; 2]]) -> std::io::Result<()> {
    use std::process::Command;
    let mut last_error = None;
    for [program, arg] in commands {
        match Command::new(program).arg(arg).spawn() {
            Ok(mut child) => {
                // Reaped in the background so the finished settings window leaves no zombie.
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                return Ok(());
            }
            Err(e) => last_error = Some(e),
        }
    }
    Err(last_error.unwrap_or_else(|| std::io::Error::other("no command to start")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_kde_in_the_desktop_list() {
        assert!(is_kde(Some("KDE")));
        assert!(is_kde(Some("ubuntu: kde")));
        assert!(!is_kde(Some("GNOME")));
        assert!(!is_kde(Some("KDE-like")));
        assert!(!is_kde(Some("")));
        assert!(!is_kde(None));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_first_command_that_exists_is_started() {
        let missing = ["mumcord-test-no-such-program", "x"];
        assert!(spawn_first(&[missing, ["true", "x"]]).is_ok());
        let err = spawn_first(&[missing]).err().map(|e| e.kind());
        assert_eq!(err, Some(std::io::ErrorKind::NotFound));
        assert_eq!(
            spawn_first(&[]).err().map(|e| e.to_string()).as_deref(),
            Some("no command to start")
        );
    }
}
