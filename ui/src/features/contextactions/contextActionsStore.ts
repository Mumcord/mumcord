/**
 * The menu entries each connected server announced for this connection (spec 24), from
 * `contextActionsChanged`. They belong to one connection: they are dropped as soon as the
 * connection is no longer up, and come back only when the server announces them again.
 */
import { useEffect, useSyncExternalStore } from "react";
import { getApi, type ContextAction, type MumcordApi, type Unsubscribe } from "../../api";

/** Where an entry can appear: the server, channel and person menus (FR-24.9). */
export type ContextActionPlace = "server" | "channel" | "user";

const EMPTY: readonly ContextAction[] = [];

let actions = new Map<number, readonly ContextAction[]>();
let boundApi: MumcordApi | undefined;
let unsubscribers: Unsubscribe[] = [];
const listeners = new Set<() => void>();
/** Filtered lists handed out, so a render gets the same array until the entries change. */
const filtered = new Map<
  string,
  { from: readonly ContextAction[]; list: readonly ContextAction[] }
>();

function set(serverId: number, next: readonly ContextAction[]): void {
  if (next.length === 0 && !actions.has(serverId)) return;
  actions = new Map(actions);
  if (next.length === 0) actions.delete(serverId);
  else actions.set(serverId, next);
  for (const listener of listeners) listener();
}

function bind(api: MumcordApi): void {
  for (const unsubscribe of unsubscribers) unsubscribe();
  boundApi = api;
  actions = new Map();
  filtered.clear();
  unsubscribers = [
    api.on("contextActionsChanged", ({ serverId, actions: next }) => {
      set(serverId, next);
    }),
    api.on("connectionStateChanged", ({ serverId, state }) => {
      if (state.state !== "connected") set(serverId, EMPTY);
    }),
  ];
}

function ensureBound(): void {
  const api = getApi();
  if (api !== boundApi) bind(api);
}

function subscribe(listener: () => void): () => void {
  ensureBound();
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** The server's entries for one place, in the server's order (FR-24.12). */
export function contextActionsFor(
  serverId: number | null,
  place: ContextActionPlace,
): readonly ContextAction[] {
  ensureBound();
  if (serverId === null) return EMPTY;
  const all = actions.get(serverId) ?? EMPTY;
  const cacheKey = `${String(serverId)}:${place}`;
  const cached = filtered.get(cacheKey);
  if (cached?.from === all) return cached.list;
  const list = all.filter((action) => action[place]);
  filtered.set(cacheKey, { from: all, list: list.length === 0 ? EMPTY : list });
  return list.length === 0 ? EMPTY : list;
}

/** The server's entries for one place; updates while a menu is open (FR-24.13). */
export function useContextActions(
  serverId: number | null,
  place: ContextActionPlace,
): readonly ContextAction[] {
  return useSyncExternalStore(subscribe, () => contextActionsFor(serverId, place));
}

/**
 * Listens from the start of the app: servers announce their entries right after connecting,
 * long before anyone opens a menu.
 */
export function useContextActionsListener(): void {
  useEffect(() => {
    ensureBound();
  }, []);
}
