/**
 * Whether the positional audio viewer is open (FR-25.18), and its live snapshot while it is.
 * The open state is module-level so the settings, quick settings and the hotkey share it; the
 * dialog is mounted once in the main window.
 */
import { useEffect, useState, useSyncExternalStore } from "react";
import { getApi } from "../../api";
import { normalizeViewer, type ViewerData } from "./viewerModel";

let open = false;
/** Where the focus goes back to when the viewer closes. */
let opener: HTMLElement | null = null;
const listeners = new Set<() => void>();

function set(next: boolean): void {
  if (open === next) return;
  open = next;
  for (const listener of listeners) listener();
}

/**
 * Opens the viewer; opening it again while open does nothing. `from` is where the focus returns
 * on closing (default: the focused element), e.g. the quick settings button once its menu closed.
 */
export function openPositionalViewer(from?: HTMLElement | null): void {
  if (open) return;
  const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  opener = from ?? active;
  set(true);
}

/** Closes the viewer and returns the focus to where it was opened from. */
export function closePositionalViewer(): void {
  if (!open) return;
  set(false);
  const target = opener;
  opener = null;
  if (target?.isConnected) target.focus();
}

/** The hotkey of FR-25.22: opens the viewer, or closes it when open. */
export function togglePositionalViewer(): void {
  if (open) closePositionalViewer();
  else openPositionalViewer();
}

export function isPositionalViewerOpen(): boolean {
  return open;
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function usePositionalViewerOpen(): boolean {
  return useSyncExternalStore(subscribe, isPositionalViewerOpen);
}

/**
 * The snapshot while the calling component is mounted: tells the backend the viewer is open,
 * follows its updates (at most 10 per second) and tells it when the viewer closes, so nothing is
 * computed for a closed viewer (FR-25.16). `null` until the first snapshot arrives.
 */
export function usePositionalViewerSnapshot(): ViewerData | null {
  const [viewer, setViewer] = useState<ViewerData | null>(null);
  useEffect(() => {
    let active = true;
    const api = getApi();
    const unlisten = api.on("positionalViewerUpdated", (event) => {
      if (active) setViewer(normalizeViewer(event.viewer));
    });
    api.positionalViewerOpen().then(
      (first) => {
        if (active) setViewer((current) => current ?? normalizeViewer(first));
      },
      (error: unknown) => {
        console.error("Opening the positional audio viewer failed", error);
      },
    );
    return () => {
      active = false;
      unlisten();
      api.positionalViewerClose().catch((error: unknown) => {
        console.error("Closing the positional audio viewer failed", error);
      });
    };
  }, []);
  return viewer;
}
