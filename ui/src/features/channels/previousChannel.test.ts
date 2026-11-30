import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { MockApi, User } from "../../api";
import { getToasts, resetNotifications } from "../notifications/notificationStore";
import {
  joinPreviousChannel,
  previousChannelOf,
  previousTarget,
  rememberPrevious,
  resetPreviousChannels,
  trackPreviousChannels,
} from "./previousChannel";
import { getServerStateOf, selfUser, type ServerState } from "./serverStore";
import { connectedMock, resetAll } from "./testUtils";

let api: MockApi;

/** The own user on the seeded server. */
function self(): User {
  const user = selfUser(getServerStateOf(1));
  if (user === undefined) throw new Error("not connected");
  return user;
}

/** A channel of the seeded server other than `except`. */
function otherChannel(except: number): number {
  const id = [...getServerStateOf(1).channels.keys()].find((c) => c !== except && c !== 0);
  if (id === undefined) throw new Error("no other channel");
  return id;
}

beforeEach(async () => {
  api = await connectedMock({ bindStore: true });
  trackPreviousChannels();
});

afterEach(() => {
  resetPreviousChannels();
  resetNotifications();
  resetAll();
});

describe("back to previous channel (#871)", () => {
  it("goes back after an own move, and forth again on the next use", async () => {
    const start = self().channelId;
    const other = otherChannel(start);
    await api.channelJoin(1, other);
    getServerStateOf(1);
    expect(previousChannelOf(1)).toBe(start);

    await joinPreviousChannel(1);
    expect(self().channelId).toBe(start);
    expect(previousChannelOf(1)).toBe(other);
  });

  it("remembers a move by someone else", () => {
    const start = self().channelId;
    const other = otherChannel(start);
    api.mock.emit("userUpserted", { serverId: 1, user: { ...self(), channelId: other } });
    getServerStateOf(1);
    expect(previousChannelOf(1)).toBe(start);
  });

  it("says so when there is no previous channel yet", async () => {
    await joinPreviousChannel(1);
    const [toast] = getToasts();
    expect(toast?.text).toMatch(/no previous channel/);
    expect(toast?.tone).toBeUndefined();
  });

  it("says so when the previous channel was deleted", async () => {
    const start = self().channelId;
    await api.channelJoin(1, otherChannel(start));
    api.mock.emit("channelRemoved", { serverId: 1, channelId: start });
    const current = self().channelId;

    await joinPreviousChannel(1);
    expect(self().channelId).toBe(current);
    const [toast] = getToasts();
    expect(toast?.text).toBe("The previous channel no longer exists.");
    expect(toast?.tone).toBe("error");
  });

  it("says so when the previous channel may not be entered any more", async () => {
    const start = self().channelId;
    await api.channelJoin(1, otherChannel(start));
    const channel = getServerStateOf(1).channels.get(start);
    if (channel === undefined) throw new Error("no channel");
    api.mock.emit("channelUpserted", {
      serverId: 1,
      channel: { ...channel, permissions: { ...channel.permissions, enter: false } },
    });

    await joinPreviousChannel(1);
    expect(self().channelId).not.toBe(start);
    expect(getToasts()[0]?.text).toBe(`You may not enter ${channel.name} any more.`);
  });
});

describe("previous channel logic", () => {
  const user = { session: 5, channelId: 3 } as User;
  const own: ServerState = {
    connection: { state: "connected", serverId: 1 },
    connected: true,
    serverId: 1,
    selfSession: 5,
    info: null,
    channels: new Map(),
    users: new Map(),
    talking: new Set(),
    readOnly: false,
    rejoinChannelId: null,
    syncChannels: 0,
  };

  it("records the channel the own user left, ignoring others and non-moves", () => {
    const moved = { kind: "userUpserted", previous: { ...user, channelId: 2 }, user } as const;
    expect(rememberPrevious(undefined, moved, own)).toBe(2);
    const other = { ...own, selfSession: 6 };
    expect(rememberPrevious(undefined, moved, other)).toBeUndefined();
    const same = { kind: "userUpserted", previous: user, user } as const;
    expect(rememberPrevious(7, same, own)).toBe(7);
    const joined = { kind: "userUpserted", previous: undefined, user } as const;
    expect(rememberPrevious(7, joined, own)).toBe(7);
  });

  it("forgets the channel when the connection ends", () => {
    const disconnected = { ...own, connected: false };
    expect(rememberPrevious(2, { kind: "connection" }, disconnected)).toBeUndefined();
    expect(rememberPrevious(2, { kind: "connection" }, own)).toBe(2);
  });

  it("leads nowhere without a connection or a remembered channel", () => {
    expect(previousTarget(own, undefined)).toEqual({ kind: "none" });
    expect(previousTarget({ ...own, connected: false }, 2)).toEqual({ kind: "none" });
  });
});
