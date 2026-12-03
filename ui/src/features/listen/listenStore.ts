/**
 * Channels whose voices are played through listening (spec 17) and their volume, per connected
 * server. The engine only reports a channel once the server confirmed the listener, so the ear
 * never shows early.
 * One store for the app; it binds to the active engine client and re-binds when tests swap it.
 */
import { useSyncExternalStore } from "react";
import { getApi, type ListenedChannel, type MumcordApi, type Unsubscribe } from "../../api";
import { useShownServerId } from "../channels/serverStore";

const NONE: readonly ListenedChannel[] = [];

let listened: ReadonlyMap<number, readonly ListenedChannel[]> = new Map();
let boundApi: MumcordApi | undefined;
let unsubscribers: Unsubscribe[] = [];
let generation = 0;
const listeners = new Set<() => void>();

function set(serverId: number, channels: readonly ListenedChannel[]): void {
  const copy = new Map(listened);
  if (channels.length === 0) copy.delete(serverId);
  else copy.set(serverId, channels);
  listened = copy;
  for (const listener of listeners) listener();
}

function bind(api: MumcordApi): void {
  for (const unsubscribe of unsubscribers) unsubscribe();
  boundApi = api;
  listened = new Map();
  const mine = ++generation;
  unsubscribers = [
    api.on("serverSynced", ({ snapshot }) => {
      set(snapshot.serverId, snapshot.listenedChannels);
    }),
    api.on("connectionStateChanged", ({ serverId, state }) => {
      if (state.state === "disconnected" || state.state === "connecting") set(serverId, NONE);
    }),
    api.on("listenedChannelsChanged", ({ serverId, channels }) => {
      set(serverId, channels);
    }),
  ];
  // Read the engine's own list: the server store may not know the servers yet at this point.
  void api
    .connectionsList()
    .then((list) => Promise.all(list.map((entry) => api.sessionSnapshot(entry.serverId))))
    .then((snapshots) => {
      if (generation !== mine) return;
      for (const snapshot of snapshots) {
        if (snapshot && !listened.has(snapshot.serverId)) {
          set(snapshot.serverId, snapshot.listenedChannels);
        }
      }
    })
    .catch((error: unknown) => {
      console.error("Loading listened channels failed", error);
    });
}

function subscribe(listener: () => void): () => void {
  if (getApi() !== boundApi) bind(getApi());
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function getAll(): ReadonlyMap<number, readonly ListenedChannel[]> {
  if (getApi() !== boundApi) bind(getApi());
  return listened;
}

/** The channels heard through listening on `serverId`, by default the shown server. */
export function useListenedChannels(serverId?: number | null): readonly ListenedChannel[] {
  const shown = useShownServerId();
  const all = useSyncExternalStore(subscribe, getAll);
  const server = serverId === undefined ? shown : serverId;
  return (server === null ? undefined : all.get(server)) ?? NONE;
}

/** Test helper. */
export function resetListenStore(): void {
  for (const unsubscribe of unsubscribers) unsubscribe();
  unsubscribers = [];
  boundApi = undefined;
  generation += 1;
  listened = new Map();
}
