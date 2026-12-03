import type { SectionId } from "./sectionIds";
import type { SettingEntry } from "./settingsIndex";

let opener: ((section: SectionId) => void) | null = null;

/**
 * Registers the app shell's settings opener. Kept as a module-level hook so features deep in the
 * tree (e.g. the server identity dialog) need no view context in their tests.
 */
export function setSettingsOpener(fn: ((section: SectionId) => void) | null): void {
  opener = fn;
}

/**
 * Opens Settings on `section`, e.g. "Manage identities…" in the server identity dialog or
 * "Notification settings" in the notification centre.
 */
export function openSettingsSection(section: SectionId): void {
  if (opener === null) {
    console.warn("Settings could not be opened: the app shell is not mounted");
    return;
  }
  opener(section);
}

let pendingJump: SettingEntry | null = null;
const jumpListeners = new Set<() => void>();

/** Takes the jump `openSettingsAt` asked for, if it was not taken yet. */
function takePendingJump(): SettingEntry | null {
  const entry = pendingJump;
  pendingJump = null;
  return entry;
}

/**
 * Opens Settings at a control, like a search pick, from outside the settings screen, e.g.
 * "Game plugins…" in the positional audio viewer. A settings screen that mounts for it takes the
 * jump on mounting; one that stays open takes it right after.
 */
export function openSettingsAt(entry: SettingEntry): void {
  pendingJump = entry;
  openSettingsSection(entry.section);
  window.setTimeout(() => {
    for (const listener of jumpListeners) listener();
  }, 0);
}

/** The settings screen follows jumps asked for from outside; returns the unsubscriber. */
export function onSettingsJump(jump: (entry: SettingEntry) => void): () => void {
  const listener = () => {
    const entry = takePendingJump();
    if (entry !== null) jump(entry);
  };
  jumpListeners.add(listener);
  listener();
  return () => {
    jumpListeners.delete(listener);
  };
}
