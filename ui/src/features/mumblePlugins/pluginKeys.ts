/**
 * Key presses for Mumble plugins (spec 19, section 17): which plugins receive them and which
 * keys of the main window may go to them.
 */
import type { MumblePlugin } from "../../api";
import { pluginName } from "./format";

/** The names of the running plugins with "Keyboard" on (FR-19.105, FR-19.107). */
export function keyListenerNames(plugins: readonly MumblePlugin[]): string[] {
  return plugins
    .filter((plugin) => plugin.status === "running" && plugin.permissions.keyboard)
    .map(pluginName);
}

/** Input types that take no typed text, so keys pressed on them may go to plugins. */
const NON_TEXT_INPUTS = new Set([
  "checkbox",
  "radio",
  "button",
  "submit",
  "reset",
  "range",
  "color",
  "file",
  "image",
]);

/**
 * Whether `target` is a field the user types into: a text-like input, a textarea, a select or
 * editable content. Keys pressed there never go to plugins (FR-19.105).
 */
export function isTextField(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target instanceof HTMLInputElement) return !NON_TEXT_INPUTS.has(target.type);
  if (target instanceof HTMLTextAreaElement || target instanceof HTMLSelectElement) return true;
  return (
    target.isContentEditable ||
    target.closest("[contenteditable]:not([contenteditable='false'])") !== null
  );
}

/** Whether a key event of the main window may go to the plugins (FR-19.105). */
export function forwardable(event: KeyboardEvent): boolean {
  return !event.repeat && !event.isComposing && !isTextField(event.target);
}
