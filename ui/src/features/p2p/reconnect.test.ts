import { beforeEach, describe, expect, it, vi } from "vitest";
import { reconnectKeepingChannel } from "./reconnect";

const state = vi.hoisted((): { value: unknown } => ({ value: null }));
vi.mock("../channels", () => ({ getServerStateOf: () => state.value }));
const disconnect = vi.hoisted(() => vi.fn());
const requestConnect = vi.hoisted(() => vi.fn());
vi.mock("../servers/store", () => ({ disconnect, requestConnect }));

beforeEach(() => {
  vi.clearAllMocks();
  disconnect.mockResolvedValue(undefined);
});

describe("reconnectKeepingChannel", () => {
  it("reconnects into the same channel, by its path below the root", async () => {
    state.value = {
      selfSession: 7,
      users: new Map([[7, { channelId: 2 }]]),
      channels: new Map([
        [0, { id: 0, parentId: null, name: "Root" }],
        [1, { id: 1, parentId: 0, name: "Lobby" }],
        [2, { id: 2, parentId: 1, name: "Games" }],
      ]),
    };
    await reconnectKeepingChannel(5);
    expect(disconnect).toHaveBeenCalledWith(5);
    expect(requestConnect).toHaveBeenCalledWith(5, ["Lobby", "Games"]);
  });

  it("reconnects without a channel when the own user is not known", async () => {
    state.value = { selfSession: null, users: new Map(), channels: new Map() };
    await reconnectKeepingChannel(5);
    expect(requestConnect).toHaveBeenCalledWith(5, null);
  });
});
