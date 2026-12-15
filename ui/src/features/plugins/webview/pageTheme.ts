/**
 * Mumcord's theme for plugin web pages (#691). Every page gets the app's design tokens as CSS
 * variables on its root (`--mumcord-text`, `--mumcord-accent`, …; the colour names are those of
 * FR-6.23 `theme.current()`, the full list is pageTokens.json) and the mode in
 * `data-mumcord-theme`. Nothing here changes a page's look: a page opts into Mumcord's controls
 * by linking the UI kit (`/.mumcord/ui-kit-1.css`, docs/plugins/ui-kit.md).
 *
 * The values are read from the app window as it shows right now (preset, custom or server theme,
 * forced colours), so pages always match it. Each change goes to the backend, which puts the
 * theme in front of pages that load later, and to the open frames over their bridges.
 */
import { getApi, toEngineError } from "../../../api";
import pageTokens from "./pageTokens.json";

export type PageMode = "dark" | "light" | "high-contrast";

export interface PageTheme {
  readonly mode: PageMode;
  /** Token name (`--mumcord-…`) to CSS value. */
  readonly tokens: Readonly<Record<string, string>>;
}

export const TOKEN_PREFIX = "--mumcord-";
const FORCED_COLORS = "(forced-colors: active)";
const REDUCED_MOTION = "(prefers-reduced-motion: reduce)";

function matches(query: string): boolean {
  return typeof window.matchMedia === "function" && window.matchMedia(query).matches;
}

/** The theme `root` (the app's `<html>`) shows right now. */
export function readPageTheme(root: HTMLElement = document.documentElement): PageTheme {
  const style = getComputedStyle(root);
  const tokens: Record<string, string> = {};
  for (const [name, appVar] of Object.entries(pageTokens)) {
    const value = style.getPropertyValue(appVar).trim();
    if (value !== "") tokens[TOKEN_PREFIX + name] = value;
  }
  const variant = root.dataset.theme === "light" ? "light" : "dark";
  tokens[`${TOKEN_PREFIX}color-scheme`] = variant;
  // The app's rem, so a page sized in rem scales with the app (system font size).
  if (style.fontSize !== "") tokens[`${TOKEN_PREFIX}root-font-size`] = style.fontSize;
  return { mode: matches(FORCED_COLORS) ? "high-contrast" : variant, tokens };
}

let current: PageTheme | null = null;
let currentKey = "";
const listeners = new Set<(theme: PageTheme) => void>();

/** The theme last read by {@link followAppTheme}; `null` before it started. */
export function currentPageTheme(): PageTheme | null {
  return current;
}

/** Calls `listener` with every change of the page theme; returns the unsubscribe function. */
export function subscribePageTheme(listener: (theme: PageTheme) => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function update(): void {
  const next = readPageTheme();
  const key = JSON.stringify(next);
  if (key === currentKey) return;
  currentKey = key;
  current = next;
  getApi()
    .pluginsSetPageTheme(next)
    .catch((error: unknown) => {
      console.error("Sending the theme for plugin pages failed", toEngineError(error).code);
    });
  for (const listener of listeners) listener(next);
}

/**
 * Follows the app window's theme: the `data-theme` and inline variables on `<html>` (presets,
 * custom and server themes, the editor's live preview), forced colours and reduced motion (the
 * durations). Mount once; returns the function that stops following.
 */
export function followAppTheme(): () => void {
  update();
  const observer = new MutationObserver(update);
  observer.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme", "style"],
  });
  const queries =
    typeof window.matchMedia === "function"
      ? [FORCED_COLORS, REDUCED_MOTION].map((query) => window.matchMedia(query))
      : [];
  for (const query of queries) query.addEventListener("change", update);
  return () => {
    observer.disconnect();
    for (const query of queries) query.removeEventListener("change", update);
  };
}

/** Forgets the followed theme; for tests. */
export function resetPageTheme(): void {
  current = null;
  currentKey = "";
  listeners.clear();
}
