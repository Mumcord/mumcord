/**
 * In-app toasts and the per-chat count of messages that arrived while the chat was not on
 * screen (shared by toasts and system notifications for "5 new messages in #Raid").
 */
import { useSyncExternalStore } from "react";
import type { Conversation } from "../../api";
import { useShownServerId } from "../channels/serverStore";

/** At most this many toasts are visible; older ones make room. */
export const MAX_VISIBLE = 3;

/** Key of a chat across servers: the same channel id or person can exist on several. */
export function noticeKey(serverId: number, conversationKey: string): string {
  return `${String(serverId)}/${conversationKey}`;
}

export interface Toast {
  /** `noticeKey` of the chat. */
  key: string;
  /** The server the chat belongs to (FR-2.10). */
  serverId: number;
  conversation: Conversation;
  /** "‹server› · #Raid" or "‹server› · ‹sender›" for a private chat. */
  title: string;
  /** Plain, already translated summary line ("Alice: hi" or "5 new messages in #Raid"). */
  text: string;
  /** The message whose text the toast shows; it goes when that message is deleted (FR-21.38). */
  messageId?: string | undefined;
  /** Grows with every update, so the toast restarts its timer. */
  version: number;
  /** Replaces opening the chat, for toasts that are not about a message (#600). */
  open?: (() => void) | undefined;
  /** Buttons below the text, e.g. "Trust new relay" and "Details" (#600). */
  actions?: readonly ToastAction[] | undefined;
  /** "error" marks something that did not work, e.g. a refused channel move (#676). */
  tone?: "error" | undefined;
  /** Shows the whole text: an app notice the user must read to the end, not a chat preview. */
  full?: boolean | undefined;
}

export interface ToastAction {
  label: string;
  primary?: boolean;
  run: () => void;
}

let toasts: readonly Toast[] = [];
let counts = new Map<string, number>();
let version = 0;
/** Chats with an unseen message that mentions the user. */
let mentions: ReadonlySet<string> = new Set();
/**
 * The messages counted since their chat was last seen, with the chat's key and whether they
 * marked a mention, so a deleted one can be taken back out (FR-21.38, FR-21.41).
 */
let noticed = new Map<string, { key: string; mention: boolean }>();
const listeners = new Set<() => void>();

function setToasts(next: readonly Toast[]): void {
  toasts = next;
  for (const listener of listeners) listener();
}

/** One more message for this chat; returns the new count. */
export function bumpCount(key: string, messageId: string): number {
  const count = (counts.get(key) ?? 0) + 1;
  counts.set(key, count);
  noticed.set(messageId, { key, mention: false });
  return count;
}

/** An unseen message in this chat mentions the user. */
export function markMention(key: string, messageId: string): void {
  if (noticed.has(messageId)) noticed.set(messageId, { key, mention: true });
  if (mentions.has(key)) return;
  mentions = new Set(mentions).add(key);
  for (const listener of listeners) listener();
}

/**
 * True while the chat has an unseen mention (for the "@" on its unread badge). `key` is the
 * conversation key; `serverId` defaults to the shown server.
 */
export function useHasMention(key: string | undefined, serverId?: number): boolean {
  const shown = useShownServerId();
  const server = serverId ?? shown;
  return useSyncExternalStore(
    subscribe,
    () => key !== undefined && server !== null && mentions.has(noticeKey(server, key)),
  );
}

function forgetMention(key: string): void {
  if (!mentions.has(key)) return;
  const next = new Set(mentions);
  next.delete(key);
  mentions = next;
  for (const listener of listeners) listener();
}

function forgetNoticed(match: (key: string) => boolean): void {
  for (const [messageId, entry] of noticed) if (match(entry.key)) noticed.delete(messageId);
}

/**
 * A message was deleted before its chat was seen: it no longer counts, its mention mark goes
 * unless another unseen message mentions the user, and a toast showing its text is removed.
 * Returns the key of its chat when it was the newest counted message there, the one a system
 * notification shows; `null` otherwise.
 */
export function forgetMessage(messageId: string): string | null {
  const entry = noticed.get(messageId);
  if (entry === undefined) return null;
  // The map keeps the order the messages arrived in.
  let newest: string | undefined;
  for (const [id, other] of noticed) if (other.key === entry.key) newest = id;
  noticed.delete(messageId);
  const count = (counts.get(entry.key) ?? 0) - 1;
  if (count > 0) counts.set(entry.key, count);
  else counts.delete(entry.key);
  if (entry.mention && ![...noticed.values()].some((n) => n.key === entry.key && n.mention)) {
    forgetMention(entry.key);
  }
  if (toasts.some((toast) => toast.messageId === messageId)) {
    setToasts(toasts.filter((toast) => toast.messageId !== messageId));
  }
  return newest === messageId ? entry.key : null;
}

/** The chat was seen: start counting from zero and drop its toast. */
export function markSeen(key: string): void {
  counts.delete(key);
  forgetNoticed((entry) => entry === key);
  forgetMention(key);
  removeToast(key);
}

/** Shows or updates the chat's toast; it moves to the newest position. */
export function showToast(toast: Omit<Toast, "version">): void {
  version += 1;
  const rest = toasts.filter((t) => t.key !== toast.key);
  setToasts([...rest, { ...toast, version }].slice(-MAX_VISIBLE));
}

export function removeToast(key: string): void {
  if (toasts.some((t) => t.key === key)) setToasts(toasts.filter((t) => t.key !== key));
}

/** A server disconnected: its counts, mentions and toasts are gone. */
export function clearServerNotifications(serverId: number): void {
  const prefix = noticeKey(serverId, "");
  for (const key of [...counts.keys()]) if (key.startsWith(prefix)) counts.delete(key);
  forgetNoticed((key) => key.startsWith(prefix));
  if ([...mentions].some((key) => key.startsWith(prefix))) {
    mentions = new Set([...mentions].filter((key) => !key.startsWith(prefix)));
    for (const listener of listeners) listener();
  }
  if (toasts.some((toast) => toast.serverId === serverId)) {
    setToasts(toasts.filter((toast) => toast.serverId !== serverId));
  }
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Visible toasts, oldest first. */
/** The toasts shown now, outside React (tests and the relay notices). */
export function getToasts(): readonly Toast[] {
  return toasts;
}

export function useToasts(): readonly Toast[] {
  return useSyncExternalStore(subscribe, () => toasts);
}

/** Test helper. */
export function resetNotifications(): void {
  toasts = [];
  counts = new Map();
  noticed = new Map();
  mentions = new Set();
  version = 0;
}
