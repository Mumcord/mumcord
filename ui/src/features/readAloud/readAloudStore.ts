/**
 * What the UI knows about read aloud (spec 22) without asking the engine each time: the
 * settings as last saved and the reader's status. The chat needs both synchronously to decide
 * whether a message is read aloud instead of being announced to the screen reader (FR-22.44).
 */
import { useSyncExternalStore } from "react";
import { getApi, type ReadAloudSettings, type ReadAloudStatus } from "../../api";

const UNKNOWN: ReadAloudStatus = {
  availability: "unknown",
  silenced: null,
  speaking: null,
  waiting: [],
};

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

/** How a chat message is marked while read aloud has it (section 5.3). */
export type ReadingMark =
  | { kind: "speaking" }
  /** `more`: items queued behind the last waiting message of its chat, else 0. */
  | { kind: "waiting"; more: number };

/** The key read aloud reports for a chat message: server, chat and message. */
export function readingKey(serverId: number, chat: string, messageId: string): string {
  return `${String(serverId)}|${chat}|${messageId}`;
}

function chatOf(key: string): string {
  return key.slice(0, key.lastIndexOf("|"));
}

/** The mark of the message with `key`, or `null` when read aloud does not have it. */
export function readingMark(current: ReadAloudStatus, key: string): ReadingMark | null {
  if (current.speaking === key) return { kind: "speaking" };
  const at = current.waiting.indexOf(key);
  if (at === -1) return null;
  const chat = chatOf(key);
  const behind = current.waiting.slice(at + 1);
  const lastOfChat = !behind.some((other) => other !== null && chatOf(other) === chat);
  return { kind: "waiting", more: lastOfChat ? behind.length : 0 };
}

function markText(mark: ReadingMark | null): string {
  if (mark === null) return "";
  return mark.kind === "speaking" ? "speaking" : `waiting:${String(mark.more)}`;
}

/**
 * The mark of one message. Each chat row asks for its own; the snapshot is a string, so a row
 * only renders again when its own mark changes.
 */
export function useReadingMark(key: string): ReadingMark | null {
  const text = useSyncExternalStore(subscribe, () =>
    markText(readingMark(getReadAloudStatus(), key)),
  );
  if (text === "") return null;
  if (text === "speaking") return { kind: "speaking" };
  return { kind: "waiting", more: Number(text.slice("waiting:".length)) };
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
