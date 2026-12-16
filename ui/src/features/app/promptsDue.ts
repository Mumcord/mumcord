/**
 * Whether "Help improve Mumcord" (#908) is still open: for someone who finished the setup
 * before the question existed and has not answered it.
 */
export function helpImprovePending(settings: {
  wizardCompleted: boolean;
  telemetryAsked: boolean;
}) {
  return settings.wizardCompleted && !settings.telemetryAsked;
}

/**
 * Whether the one-time question is still open. A package install whose package manager owns it
 * (FreeBSD: `pkg upgrade`, see src-tauri/src/updater_freebsd.rs) never checks for new versions,
 * so nothing is asked there.
 */
export function updateCheckPending(
  settings: { wizardCompleted: boolean; updateCheck: string },
  install: string,
): boolean {
  return settings.wizardCompleted && settings.updateCheck === "unset" && install !== "pkg";
}
