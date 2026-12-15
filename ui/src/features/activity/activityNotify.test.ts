import { renderHook } from "@testing-library/react";
import i18next from "i18next";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi } from "../../api";
import { applyLanguage } from "../../i18n";
import { resetNotifications, useToasts } from "../notifications/notificationStore";
import {
  ACTIVITY_NOTICE_INTERVAL_MS,
  handleActivity,
  leftVerb,
  noticeBody,
  resetActivityThrottle,
  eventOf,
} from "./activityNotify";
import type { ActivityEvent } from "./activityStore";

const SERVER = 1;
const share: ActivityEvent = {
  serverId: SERVER,
  at: 1_000,
  kind: "screenShare",
  name: "Ben",
  self: false,
  started: true,
  channelName: null,
  live: { kind: "screenShare", session: 7 },
};
const join: ActivityEvent = {
  serverId: SERVER,
  at: 2_000,
  kind: "connected",
  name: "Ada",
  self: false,
};

let api: MockApi;
const t = () => i18next.getFixedT("en", "activity");
const context = () => ({ t: t(), openLabel: "Open", serverName: () => "Night Owls" });

beforeEach(async () => {
  await applyLanguage("en");
  resetNotifications();
  resetActivityThrottle();
  api = createMockApi();
  setApi(api);
});

afterEach(() => {
  vi.restoreAllMocks();
  setApi(undefined);
});

describe("activity notifications (#597)", () => {
  it("never notifies own, earlier or stopped events", () => {
    expect(eventOf(share)).toBe("shareStarted");
    expect(eventOf({ ...share, self: true })).toBeNull();
    expect(eventOf({ ...share, started: false })).toBeNull();
    expect(eventOf({ ...share, earlier: true })).toBeNull();
    expect(eventOf(join)).toBe("serverPresence");
  });

  it("writes who did what, and where", () => {
    expect(noticeBody(share, t())).toBe("Ben started a screen share");
    expect(noticeBody({ ...share, channelName: "Lobby" }, t())).toBe(
      "Ben started a screen share in #Lobby",
    );
  });

  it("shows a toast while the window has focus", async () => {
    api.mock.setWindowFocused(true);
    await handleActivity(share, context());
    const { result } = renderHook(() => useToasts());
    expect(result.current).toEqual([
      expect.objectContaining({ title: "Night Owls", text: "Ben started a screen share" }),
    ]);
  });

  it("shows a system notification in the background", async () => {
    const settings = await api.settingsGet();
    await api.settingsUpdate({
      ...settings,
      events: { ...settings.events, shareStarted: { with: "both", system: true } },
    });
    api.mock.setWindowFocused(false);
    await handleActivity(share, context());
    expect(api.mock.activityNotices()).toEqual([
      expect.objectContaining({ serverId: SERVER, body: "Ben started a screen share" }),
    ]);
  });

  it("follows the event's choice (#1115): off is quiet, the system checkbox notifies", async () => {
    api.mock.setWindowFocused(false);
    const settings = await api.settingsGet();
    const set = (with_: "off" | "notification", system: boolean) =>
      api.settingsUpdate({
        ...settings,
        events: { ...settings.events, serverPresence: { with: with_, system } },
      });
    await set("off", true);
    await handleActivity(join, context());
    await set("notification", false);
    await handleActivity({ ...join, at: 1 + ACTIVITY_NOTICE_INTERVAL_MS * 2 }, context());
    expect(api.mock.activityNotices()).toEqual([]);
    await set("notification", true);
    await handleActivity({ ...join, at: 1 + ACTIVITY_NOTICE_INTERVAL_MS * 4 }, context());
    expect(api.mock.activityNotices()).toEqual([
      expect.objectContaining({ event: "serverPresence", left: false }),
    ]);
  });

  it("maps every activity to its event; own-channel moves are the engine's", () => {
    expect(eventOf(join)).toBe("serverPresence");
    expect(eventOf({ ...join, ownChannel: true })).toBeNull();
    expect(eventOf({ ...join, self: true })).toBeNull();
    expect(eventOf(share)).toBe("shareStarted");
    expect(eventOf({ ...share, started: false })).toBeNull();
    expect(eventOf({ ...share, kind: "watchParty", live: { kind: "watchParty" } })).toBe(
      "partyStarted",
    );
    expect(
      eventOf({
        ...share,
        kind: "pluginActivity",
        pluginName: "Dice",
        live: { kind: "pluginActivity", id: "a" },
      }),
    ).toBe("pluginActivity");
    expect(
      eventOf({
        kind: "pluginEvent",
        serverId: SERVER,
        at: 1,
        plugin: { pluginId: "p", text: "Hi", actionLabel: null, actionId: null },
      }),
    ).toBe("pluginEvent");
    expect(eventOf({ ...join, earlier: true })).toBeNull();
  });

  it("tells the engine that someone left, for the leave sound", async () => {
    api.mock.setWindowFocused(false);
    const settings = await api.settingsGet();
    await api.settingsUpdate({
      ...settings,
      events: { ...settings.events, serverPresence: { with: "both", system: true } },
    });
    await handleActivity({ ...join, kind: "disconnected" }, context());
    expect(api.mock.activityNotices()).toEqual([expect.objectContaining({ left: true })]);
  });

  it("stays quiet during Do Not Disturb", async () => {
    api.mock.setWindowFocused(false);
    await api.dndSet(true);
    await handleActivity(share, context());
    expect(api.mock.activityNotices()).toEqual([]);
  });

  it("never notifies for a blocked person", async () => {
    expect(eventOf({ ...join, blocked: true })).toBeNull();
    expect(eventOf({ ...join, kind: "moved", channelName: "Raid", blocked: true })).toBeNull();
    api.mock.setWindowFocused(false);
    const settings = await api.settingsGet();
    await api.settingsUpdate({
      ...settings,
      events: { ...settings.events, serverPresence: { with: "notification", system: true } },
    });
    await handleActivity({ ...join, blocked: true }, context());
    expect(api.mock.activityNotices()).toEqual([]);
  });

  it("notifies once per person within the interval, others still notify", async () => {
    api.mock.setWindowFocused(false);
    const settings = await api.settingsGet();
    await api.settingsUpdate({
      ...settings,
      events: { ...settings.events, serverPresence: { with: "notification", system: true } },
    });
    for (let i = 0; i < 5; i++) {
      await handleActivity(
        { ...join, kind: "moved", channelName: `Room ${String(i)}`, at: 2_000 + i * 100 },
        context(),
      );
    }
    expect(api.mock.activityNotices()).toHaveLength(1);
    await handleActivity({ ...join, name: "Ben", at: 2_500 }, context());
    expect(api.mock.activityNotices()).toHaveLength(2);
    await handleActivity({ ...join, at: 2_000 + ACTIVITY_NOTICE_INTERVAL_MS + 1 }, context());
    expect(api.mock.activityNotices()).toHaveLength(3);
  });

  it("names how someone left, and who removed them", () => {
    const left: Extract<ActivityEvent, { kind: "disconnected" }> = {
      ...join,
      kind: "disconnected",
    };
    expect(leftVerb(left, t())).toBe("disconnected");
    expect(leftVerb({ ...left, removedBy: { name: null, ban: false } }, t())).toBe("was kicked");
    expect(leftVerb({ ...left, removedBy: { name: null, ban: true } }, t())).toBe("was banned");
    expect(leftVerb({ ...left, removedBy: { name: "Mod", ban: false } }, t())).toBe(
      "was kicked by Mod",
    );
    expect(leftVerb({ ...left, removedBy: { name: "Mod", ban: true } }, t())).toBe(
      "was banned by Mod",
    );
  });

  it("writes plugin and watch party events and uses a placeholder for an unnamed person", () => {
    expect(noticeBody({ ...share, kind: "watchParty", name: null }, t())).toBe(
      "someone started a watch party",
    );
    expect(
      noticeBody(
        {
          ...share,
          kind: "pluginActivity",
          pluginName: "Karaoke",
          live: { kind: "pluginActivity", id: "k" },
        },
        t(),
      ),
    ).toContain("Karaoke");
    expect(
      noticeBody(
        {
          serverId: SERVER,
          at: 1,
          kind: "pluginEvent",
          plugin: { pluginId: "p", text: "Round over", actionLabel: null, actionId: null },
        },
        t(),
      ),
    ).toContain("Round over");
  });

  it("notifies for a plugin event whatever the person, without throttling", () => {
    const event: ActivityEvent = {
      serverId: SERVER,
      at: 1,
      kind: "pluginEvent",
      plugin: { pluginId: "p", text: "Round over", actionLabel: null, actionId: null },
    };
    expect(switchOf(event)).toBe("pluginEvent");
    expect(switchOf({ ...event, earlier: true })).toBeNull();
  });

  it("falls back to an in-app toast when the engine cannot decide", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "notifyActivity").mockRejectedValue(new Error("no"));
    await handleActivity(share, context());
    const { result } = renderHook(() => useToasts());
    expect(result.current.map((toast) => toast.text)).toContain("Ben started a screen share");
  });

  it("stays quiet when the notification settings cannot be read", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "settingsGet").mockRejectedValue(new Error("no"));
    const notify = vi.spyOn(api, "notifyActivity");
    await handleActivity(share, context());
    expect(notify).not.toHaveBeenCalled();
  });
});
