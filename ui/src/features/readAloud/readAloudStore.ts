/**
 * What the UI knows about read aloud (spec 22) without asking the engine each time: the
 * settings as last saved and the reader's status. The chat needs both synchronously to decide
 * whether a message is read aloud instead of being announced to the screen reader (FR-22.44).
 */
import { useSyncExternalStore } from "react";
import { getApi, type ReadAloudSettings, type ReadAloudStatus } from "../../api";

const UNKNOWN: ReadAloudStatus = { availability: "unknown", silenced: null };

let settings: ReadAloudSettings | null = null;
let status: ReadAloudStatus = UNKNOWN;
/** Counts status changes, so a slower first read never overwrites a newer status. */
let version = 0;
let unbind: (() => void) | null = null;
const listeners = new Set<() => void>();

function changed(): void {
  for (const listener of listeners) listener();
}

function ensureBound(): void {
  if (unbind !== null) return;
  const api = getApi();
  let active = true;
  const off = api.on("readAloudChanged", (event) => {
    setReadAloudStatus(event.status);
  });
  const asked = version;
  api.readAloudStatus().then(
    (current) => {
      if (!active || version !== asked) return;
      setReadAloudStatus(current);
    },
    (error: unknown) => {
      console.error("Reading the read-aloud status failed", error);
    },
  );
  unbind = () => {
    active = false;
    off();
  };
}

/** Called with every loaded or saved settings record. */
export function setReadAloudSettings(next: ReadAloudSettings): void {
  ensureBound();
  settings = next;
  changed();
}

export function getReadAloudSettings(): ReadAloudSettings | null {
  return settings;
}

/** The status as a check or the engine reported it. */
export function setReadAloudStatus(next: ReadAloudStatus): void {
  version += 1;
  status = next;
  changed();
}

export function getReadAloudStatus(): ReadAloudStatus {
  ensureBound();
  return status;
}

function subscribe(listener: () => void): () => void {
  ensureBound();
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useReadAloudStatus(): ReadAloudStatus {
  return useSyncExternalStore(subscribe, getReadAloudStatus);
}

/** Read aloud is on and would speak now: not silenced and not known to be unavailable. */
export function readAloudActive(): boolean {
  const { availability, silenced } = getReadAloudStatus();
  return (
    settings?.enabled === true &&
    silenced === null &&
    availability !== "notInstalled" &&
    availability !== "noVoice"
  );
}

/** Forgets everything (tests). */
export function resetReadAloudStore(): void {
  unbind?.();
  unbind = null;
  settings = null;
  status = UNKNOWN;
  listeners.clear();
}
