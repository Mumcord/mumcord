/**
 * "Back to previous channel" (issue #871): the channel the own user was in before the current
 * one, remembered per server for the connection. Moves by others (an admin dragging the user)
 * count as well, since the server reports every move the same way. Nothing is stored; a new
 * connection starts without a previous channel.
 */
import { useCallback, useSyncExternalStore } from "react";
import { getApi, type MumcordApi, type Unsubscribe } from "../../api";
import { i18n } from "../../i18n";
import { noticeKey, showToast } from "../notifications/notificationStore";
import {
  getServerStateOf,
  selfUser,
  subscribeAllServerChanges,
  type ServerChange,
  type ServerState,
} from "./serverStore";

/** What "Back to previous channel" can do on a server right now. */
export type PreviousChannelTarget =
  | { kind: "join"; channelId: number }
  /** No move since connecting. */
  | { kind: "none" }
  /** The channel was deleted since. */
  | { kind: "gone" }
  /** The user may not enter it (any more). */
  | { kind: "notAllowed"; channelName: string };

let previous = new Map<number, number>();
let boundApi: MumcordApi | undefined;
let unsubscribers: Unsubscribe[] = [];
const listeners = new Set<() => void>();

/** The remembered channel after a change on that server. */
export function rememberPrevious(
  current: number | undefined,
  change: ServerChange,
  state: ServerState,
): number | undefined {
  if (change.kind === "connection" && !state.connected) return undefined;
  if (change.kind !== "userUpserted" || change.user.session !== state.selfSession) return current;
  const before = change.previous?.channelId;
  return before === undefined || before === change.user.channelId ? current : before;
}

/** Where "Back to previous channel" leads from `state`, given the remembered channel. */
export function previousTarget(
  state: ServerState,
  channelId: number | undefined,
): PreviousChannelTarget {
  if (channelId === undefined || !state.connected) return { kind: "none" };
  const channel = state.channels.get(channelId);
  if (channel === undefined) return { kind: "gone" };
  if (!channel.permissions.enter) return { kind: "notAllowed", channelName: channel.name };
  return { kind: "join", channelId };
}

function notify(): void {
  for (const listener of listeners) listener();
}

function bind(api: MumcordApi): void {
  for (const unsubscribe of unsubscribers) unsubscribe();
  boundApi = api;
  previous = new Map();
  unsubscribers = [
    subscribeAllServerChanges((serverId, change, state) => {
      const current = previous.get(serverId);
      const next = rememberPrevious(current, change, state);
      if (next === current) return;
      if (next === undefined) previous.delete(serverId);
      else previous.set(serverId, next);
      notify();
    }),
  ];
}

/** Starts listening for moves; call early, since moves before it are not seen. */
export function trackPreviousChannels(): void {
  const api = getApi();
  if (api !== boundApi) bind(api);
}

function subscribe(listener: () => void): () => void {
  trackPreviousChannels();
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** The remembered previous channel of a server, if any. */
export function previousChannelOf(serverId: number): number | undefined {
  trackPreviousChannels();
  return previous.get(serverId);
}

/** Whether a server has a previous channel remembered, for enabling the menu entry. */
export function useHasPreviousChannel(serverId: number): boolean {
  const get = useCallback(() => previousChannelOf(serverId) !== undefined, [serverId]);
  return useSyncExternalStore(subscribe, get);
}

function t(key: string, options: Record<string, unknown> = {}): string {
  return i18n.t(`servers:previousChannel.${key}`, options);
}

/**
 * Moves voice back to the previous channel of a server. When that is not possible the user gets
 * a toast saying why instead of nothing happening.
 */
export async function joinPreviousChannel(serverId: number): Promise<void> {
  const state = getServerStateOf(serverId);
  const target = previousTarget(state, previousChannelOf(serverId));
  if (target.kind === "join") {
    await getApi().channelJoin(serverId, target.channelId);
    return;
  }
  showToast({
    key: noticeKey(serverId, "previousChannel"),
    serverId,
    conversation: { kind: "channel", channelId: selfUser(state)?.channelId ?? 0 },
    title: t("title"),
    text:
      target.kind === "notAllowed"
        ? t("notAllowed", { channel: target.channelName })
        : t(target.kind),
    open: () => undefined,
    tone: target.kind === "none" ? undefined : "error",
  });
}

/** Test helper: forgets the binding and every remembered channel. */
export function resetPreviousChannels(): void {
  for (const unsubscribe of unsubscribers) unsubscribe();
  unsubscribers = [];
  boundApi = undefined;
  previous = new Map();
}
