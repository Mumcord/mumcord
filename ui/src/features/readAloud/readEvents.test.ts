import type { TFunction } from "i18next";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createMockApi,
  setApi,
  type ConnectionState,
  type MockApi,
  type ReadAloudSettings,
  type User,
} from "../../api";
import type { ActivityEvent } from "../activity/activityStore";
import type { ServerChange, ServerState } from "../channels/serverStore";
import phrases from "../../locales/en/speech.json";
import { bindReadAloudEvents, connectionEvent } from "./readEvents";
import { resetReadAloudStore, setReadAloudSettings, setReadAloudStatus } from "./readAloudStore";

type ServerListener = (serverId: number, change: ServerChange, state: ServerState) => void;

const world = vi.hoisted(() => ({
  voiceServer: null as number | null,
  serverListener: null as ServerListener | null,
  activityListener: null as ((event: ActivityEvent) => void) | null,
  state: null as unknown as ServerState,
}));

vi.mock("../channels/serverStore", () => ({
  getVoiceServerId: () => world.voiceServer,
  getServerStateOf: () => world.state,
  selfUser: (state: ServerState) =>
    state.selfSession === null ? undefined : state.users.get(state.selfSession),
  subscribeAllServerChanges: (listener: ServerListener) => {
    world.serverListener = listener;
    return () => {
      world.serverListener = null;
    };
  },
}));
vi.mock("../activity/activityStore", () => ({
  subscribeActivityAdded: (listener: (event: ActivityEvent) => void) => {
    world.activityListener = listener;
    return () => {
      world.activityListener = null;
    };
  },
}));
vi.mock("../servers/store", () => ({
  getServersState: () => ({ servers: [{ id: 1, label: "Game night" }] }),
}));

const t = ((key: keyof typeof phrases, values: Record<string, string> = {}) =>
  phrases[key].replace(
    /\{\{(\w+)\}\}/g,
    (_, name: string) => values[name] ?? "",
  )) as never as TFunction<"speech">;

const SETTINGS: ReadAloudSettings = {
  enabled: true,
  channelChat: true,
  privateMessages: true,
  mentionsOnly: false,
  joins: true,
  shares: false,
  systemMessages: false,
  voice: null,
  speedPercent: 100,
  volumePercent: 70,
  senderName: true,
  shortenLong: true,
};

function user(session: number, name: string, channelId: number): User {
  return { session, name, channelId } as User;
}

const SELF = user(1, "You", 10);
const MARA = user(2, "Mara", 10);

function serverState(connection: ConnectionState): ServerState {
  return {
    connection,
    selfSession: 1,
    users: new Map([
      [1, SELF],
      [2, MARA],
    ]),
    channels: new Map([
      [10, { id: 10, name: "Lobby" }],
      [11, { id: 11, name: "Strategy" }],
    ]),
  } as unknown as ServerState;
}

const CONNECTED: ConnectionState = { state: "connected", serverId: 1 };

let api: MockApi;
let unbind: () => void;

function lines(): string[] {
  return vi.mocked(api.readAloudSay).mock.calls.map(([line]) => line.line);
}

function change(serverId: number, next: ServerChange): void {
  world.serverListener?.(serverId, next, world.state);
}

function connection(next: ConnectionState): void {
  world.state = serverState(next);
  change(1, { kind: "connection" });
}

beforeEach(() => {
  api = createMockApi();
  setApi(api);
  vi.spyOn(api, "readAloudSay");
  world.voiceServer = 1;
  world.state = serverState(CONNECTED);
  setReadAloudSettings(SETTINGS);
  setReadAloudStatus({ availability: "available", silenced: null, speaking: null, waiting: [] });
  unbind = bindReadAloudEvents(api, () => t);
});

afterEach(() => {
  unbind();
  resetReadAloudStore();
  setApi(undefined);
});

describe("joins and leaves", () => {
  it("reads them in the own channel on the voice server, with the burst line", () => {
    change(1, { kind: "userUpserted", previous: user(2, "Mara", 11), user: MARA });
    change(1, { kind: "userUpserted", previous: MARA, user: user(2, "Mara", 11) });
    change(1, { kind: "userRemoved", user: MARA, removedBy: null });
    expect(lines()).toEqual(["Mara joined.", "Mara left.", "Mara left."]);
    expect(vi.mocked(api.readAloudSay).mock.calls[0]?.[0]).toMatchObject({
      serverId: 1,
      sender: null,
      id: null,
      burst: "Several people joined or left.",
    });
  });

  it("leaves out other channels, other servers, own moves and a switch that is off", () => {
    change(1, { kind: "userUpserted", previous: undefined, user: user(3, "Ben", 11) });
    change(2, { kind: "userUpserted", previous: undefined, user: user(3, "Ben", 10) });
    change(1, { kind: "userUpserted", previous: user(1, "You", 11), user: SELF });
    setReadAloudSettings({ ...SETTINGS, joins: false });
    change(1, { kind: "userUpserted", previous: undefined, user: user(3, "Ben", 10) });
    expect(lines()).toEqual([]);
  });
});

describe("screen shares and watch parties", () => {
  const share = (patch: Partial<ActivityEvent> = {}) =>
    ({
      kind: "screenShare",
      serverId: 1,
      at: 0,
      name: "Jonas",
      self: false,
      session: 2,
      started: true,
      channelName: "Lobby",
      ...patch,
    }) as ActivityEvent;

  it("reads a start in the own channel only with its switch", () => {
    world.activityListener?.(share());
    expect(lines()).toEqual([]);
    setReadAloudSettings({ ...SETTINGS, shares: true });
    world.activityListener?.(share());
    world.activityListener?.(share({ kind: "watchParty" }));
    world.activityListener?.(share({ started: false }));
    world.activityListener?.(share({ self: true }));
    expect(lines()).toEqual(["Jonas started a screen share.", "Jonas started a watch party."]);
  });
});

describe("server and system messages", () => {
  it("reads being moved, lost and back, and a kick, only with the switch", () => {
    connection({
      state: "reconnecting",
      serverId: 1,
      attempt: 1,
      maxAttempts: 5,
      nextRetrySecs: 1,
    });
    expect(lines()).toEqual([]);
    setReadAloudSettings({ ...SETTINGS, systemMessages: true });
    connection(CONNECTED);
    api.mock.emit("movedByOther", { serverId: 1, actor: 2, channelId: 11 });
    connection({
      state: "reconnecting",
      serverId: 1,
      attempt: 1,
      maxAttempts: 5,
      nextRetrySecs: 1,
    });
    connection(CONNECTED);
    world.voiceServer = null;
    connection({
      state: "disconnected",
      error: { code: "permissionDenied", message: "kicked: spam" },
    });
    expect(lines()).toEqual([
      "Connected to Game night again.",
      "You were moved to Strategy.",
      "Connection to Game night lost.",
      "Connected to Game night again.",
      "You were kicked from Game night.",
    ]);
  });
});

describe("connectionEvent", () => {
  const lost = {
    state: "disconnected",
    error: { code: "serverUnreachable", message: "x" },
  } as const;
  it("tells lost, back, kicked and banned apart and ignores a requested disconnect", () => {
    expect(connectionEvent("connected", lost as ConnectionState)).toBe("lost");
    expect(connectionEvent("connected", { state: "disconnected", error: null })).toBeNull();
    expect(
      connectionEvent("connected", {
        state: "disconnected",
        error: { code: "permissionDenied", message: "banned: bye" },
      }),
    ).toBe("banned");
    expect(connectionEvent(undefined, CONNECTED)).toBeNull();
    expect(connectionEvent("connecting", CONNECTED)).toBeNull();
  });
});
