/**
 * Events read aloud (spec 22 section 4.4): joins and leaves in the own channel, a screen share or
 * watch party starting there, and server and system messages. Each has its own switch in the card;
 * all are only read for the server whose voice the user is in (FR-22.43). The engine then applies
 * the queue, the burst rule, Do Not Disturb and deafen.
 */
import type { TFunction } from "i18next";
import type { ConnectionState, MumcordApi, ReadAloudLine, Unsubscribe } from "../../api";
import { subscribeActivityAdded, type ActivityEvent } from "../activity/activityStore";
import { presenceOf } from "../channels/presence";
import {
  getServerStateOf,
  getVoiceServerId,
  selfUser,
  subscribeAllServerChanges,
} from "../channels/serverStore";
import { getServersState } from "../servers/store";
import { getReadAloudSettings, readAloudActive } from "./readAloudStore";
import { spokenName } from "./spokenLine";

/** The three event switches of the card. */
export type EventSwitch = "joins" | "shares" | "systemMessages";

/** Whether read aloud speaks the events of `kind` now. */
export function readsEventsAloud(kind: EventSwitch): boolean {
  const settings = getReadAloudSettings();
  return settings !== null && readAloudActive() && settings[kind];
}

/** What a change of a server's connection means for the user, if anything is read. */
export type ConnectionEvent = "lost" | "back" | "kicked" | "banned";

/**
 * Compares the connection before and after a change. A disconnect the user asked for has no
 * error and is not read; the engine marks kicks and bans in the error's text.
 */
export function connectionEvent(
  before: ConnectionState["state"] | undefined,
  after: ConnectionState,
): ConnectionEvent | null {
  if (before === "connected" && after.state === "reconnecting") return "lost";
  if (before === "reconnecting" && after.state === "connected") return "back";
  if (before !== "connected" || after.state !== "disconnected" || after.error === null) {
    return null;
  }
  if (after.error.message.startsWith("banned:")) return "banned";
  if (after.error.message.startsWith("kicked:")) return "kicked";
  return "lost";
}

/** The spoken line of a connection event on the server called `server`. */
export function connectionLine(
  event: ConnectionEvent,
  server: string,
  t: TFunction<"speech">,
): string {
  const key = event === "back" ? "connectionBack" : event === "lost" ? "connectionLost" : event;
  return t(key, { server: spokenName(server) });
}

/** The line of a started screen share or watch party in the own channel, else `null`. */
export function shareLine(event: ActivityEvent, t: TFunction<"speech">): string | null {
  if (event.kind !== "screenShare" && event.kind !== "watchParty") return null;
  if (event.self || !event.started || event.earlier === true || event.name === null) return null;
  const state = getServerStateOf(event.serverId);
  const self = selfUser(state);
  if (self === undefined) return null;
  const person =
    event.session === undefined || event.session === null
      ? undefined
      : state.users.get(event.session);
  const here =
    person === undefined
      ? event.channelName !== null && state.channels.get(self.channelId)?.name === event.channelName
      : person.channelId === self.channelId;
  if (!here) return null;
  return t(event.kind, { name: spokenName(event.name) });
}

function serverLabel(serverId: number): string {
  return getServersState().servers.find((s) => s.id === serverId)?.label ?? "";
}

function say(api: MumcordApi, line: ReadAloudLine): void {
  api.readAloudSay(line).catch((error: unknown) => {
    console.error("Handing an event to read aloud failed", error);
  });
}

/** An event line without a sender or message key. */
function eventLine(serverId: number | null, line: string, names: string[]): ReadAloudLine {
  return { serverId, sender: null, names, line, id: null, burst: null };
}

/**
 * Reads the switched-on events aloud while bound. `tr` gives the current translation, so a
 * changed app language takes effect for the next event.
 */
export function bindReadAloudEvents(api: MumcordApi, tr: () => TFunction<"speech">): Unsubscribe {
  const connections = new Map<number, ConnectionState["state"]>();
  // The voice server is gone by the time its connection is reported lost; remember it.
  let lastVoice: number | null = null;

  const offServers = subscribeAllServerChanges((serverId, change, state) => {
    const voice = getVoiceServerId();
    if (change.kind === "connection" || change.kind === "synced") {
      if (voice !== null) lastVoice = voice;
      const before = connections.get(serverId);
      connections.set(serverId, state.connection.state);
      const event = connectionEvent(before, state.connection);
      if (event === null || (voice ?? lastVoice) !== serverId) return;
      if (!readsEventsAloud("systemMessages")) return;
      const server = serverLabel(serverId);
      // Not tied to the server: its waiting items go when it disconnects (FR-22.37).
      say(api, eventLine(null, connectionLine(event, server, tr()), [server]));
      return;
    }
    lastVoice = voice;
    if (serverId !== voice || !readsEventsAloud("joins")) return;
    const self = selfUser(state);
    const presence = self === undefined ? null : presenceOf(change, self);
    if (presence === null) return;
    const t = tr();
    const name = spokenName(presence.name);
    say(api, {
      ...eventLine(serverId, t(presence.kind, { name }), [name]),
      burst: t("burst"),
    });
  });

  const offActivity = subscribeActivityAdded((event) => {
    if (event.serverId !== getVoiceServerId() || !readsEventsAloud("shares")) return;
    const line = shareLine(event, tr());
    if (line === null || event.kind === "pluginEvent") return;
    say(api, eventLine(event.serverId, line, [spokenName(event.name ?? "")]));
  });

  const offMoved = api.on("movedByOther", ({ serverId, channelId }) => {
    if (serverId !== getVoiceServerId() || !readsEventsAloud("systemMessages")) return;
    const channel = getServerStateOf(serverId).channels.get(channelId)?.name ?? "";
    const name = spokenName(channel);
    say(api, eventLine(serverId, tr()("moved", { channel: name }), [name]));
  });

  return () => {
    offServers();
    offActivity();
    offMoved();
  };
}
