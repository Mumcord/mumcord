import { renderHook } from "@testing-library/react";
import i18next from "i18next";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { EventNoticed, MockApi, MumcordApi, NotifyEvent } from "../../api";
import { resetActivityThrottle } from "../activity/activityNotify";
import { connectedMock, resetAll } from "../channels/testUtils";
import { bindEventNotices, handleEventNotice } from "./eventNotices";
import {
  activeCount,
  ALL_EVENTS,
  choicesOf,
  defaultEvents,
  EVENT_GROUPS,
  eventOfNotice,
  outcomeOf,
} from "./events";
import { resetNotifications, useToasts } from "./notificationStore";

const SERVER = 1;
const ANNA = 2;

let api: MockApi;

function context() {
  return { t: i18next.getFixedT("en", "notifications"), serverName: () => "Night Owls" };
}

function notice(kind: EventNoticed["kind"], session: number | null = ANNA): EventNoticed {
  return { serverId: SERVER, kind, session };
}

/** Turns the notification of `events` on: people coming and going start on Sound only (#1144). */
async function notifyOn(...events: NotifyEvent[]) {
  const settings = await api.settingsGet();
  const choices = { ...settings.events };
  for (const event of events) choices[event] = { with: "both", system: false };
  await api.settingsUpdate({ ...settings, events: choices });
}

beforeEach(async () => {
  api = await connectedMock({ bindStore: true });
  resetNotifications();
  resetActivityThrottle();
});

afterEach(() => {
  resetAll();
  vi.restoreAllMocks();
});

describe("event notices of the sound hub (#1115)", () => {
  it("shows a toast with the person's name while the window has focus", async () => {
    await notifyOn("cameraStarted");
    api.mock.setWindowFocused(true);
    await handleEventNotice(notice("cameraStarted"), context());
    const { result } = renderHook(() => useToasts());
    expect(result.current).toEqual([
      expect.objectContaining({ title: "Night Owls", text: "Anna turned on their camera" }),
    ]);
  });

  it("asks the engine with the event of the notice and shows the system notification", async () => {
    const settings = await api.settingsGet();
    await api.settingsUpdate({
      ...settings,
      events: { ...settings.events, channelJoins: { with: "notification", system: true } },
    });
    api.mock.setWindowFocused(false);
    await handleEventNotice(notice("userJoined"), context());
    expect(api.mock.activityNotices()).toEqual([
      expect.objectContaining({
        event: "channelJoins",
        left: false,
        body: "Anna joined your channel",
      }),
    ]);
  });

  it("names someone it does not know, and writes own events without a name", async () => {
    await notifyOn("channelJoins", "ownCameraStopped");
    api.mock.setWindowFocused(true);
    await handleEventNotice(notice("userLeft", 999), context());
    await handleEventNotice(notice("ownCameraStopped", null), context());
    const { result } = renderHook(() => useToasts());
    expect(result.current.map((toast) => toast.text)).toEqual(
      expect.arrayContaining(["Someone left your channel", "You stopped sharing your camera"]),
    );
  });

  it("announces a person once per kind within the interval", async () => {
    await notifyOn("partyJoined", "partyLeft");
    api.mock.setWindowFocused(true);
    await handleEventNotice(notice("partyJoined"), context());
    await handleEventNotice(notice("partyJoined"), context());
    await handleEventNotice(notice("partyLeft"), context());
    const { result } = renderHook(() => useToasts());
    expect(result.current).toHaveLength(2);
  });

  it("shows nothing when the engine says so and logs a failed decision as a toast", async () => {
    api.mock.setWindowFocused(false);
    await handleEventNotice(notice("kicked", null), context());
    expect(api.mock.activityNotices()).toEqual([]);
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "notifyActivity").mockRejectedValue(new Error("gone"));
    await handleEventNotice(notice("banned", null), context());
    expect(error).toHaveBeenCalled();
    const { result } = renderHook(() => useToasts());
    expect(result.current).toEqual([
      expect.objectContaining({ text: "You were banned from the server" }),
    ]);
  });

  it("handles the notices while bound", () => {
    let handler: ((payload: EventNoticed) => void) | undefined;
    const unsubscribe = vi.fn();
    const fake = {
      on: (_event: string, listener: (payload: EventNoticed) => void) => {
        handler = listener;
        return unsubscribe;
      },
    } as unknown as MumcordApi;
    const spy = vi.spyOn(api, "notifyActivity");
    expect(bindEventNotices(fake, context)).toBe(unsubscribe);
    handler?.(notice("hangUp", null));
    expect(spy).toHaveBeenCalledWith(expect.objectContaining({ event: "hangUp" }));
  });
});

describe("the event list", () => {
  it("has every event once, in groups", () => {
    expect(ALL_EVENTS).toHaveLength(25);
    expect(new Set(ALL_EVENTS).size).toBe(25);
    expect(EVENT_GROUPS.map((group) => group.id)).toEqual([
      "messages",
      "people",
      "voice",
      "watchParty",
      "sharing",
      "plugins",
      "moderation",
    ]);
  });

  it("offers four choices, the own mute, deafen and quit two", () => {
    expect(choicesOf("message")).toEqual(["off", "notification", "sound", "both"]);
    for (const event of ["selfMute", "selfDeafen", "quit"] as const) {
      expect(choicesOf(event)).toEqual(["off", "sound"]);
    }
    const defaults = defaultEvents();
    expect(defaults.message).toEqual({ with: "both", system: false });
    expect(defaults.quit).toEqual({ with: "sound", system: false });
    // Your own actions and people coming and going start on Sound only (#1144).
    const both = Object.entries(defaults)
      .filter(([, choice]) => choice.with === "both")
      .map(([event]) => event)
      .sort();
    expect(both).toEqual(
      [
        "message",
        "mention",
        "serverPresence",
        "partyStarted",
        "shareStarted",
        "shareStopped",
        "pluginActivity",
        "pluginEvent",
        "kicked",
        "banned",
      ].sort(),
    );
    expect(activeCount(defaults)).toBe(25);
    expect(activeCount({ ...defaults, kicked: { with: "off", system: false } })).toBe(24);
  });

  it("maps the hub's notices to their events", () => {
    expect(eventOfNotice("userJoined")).toBe("channelJoins");
    expect(eventOfNotice("userLeft")).toBe("channelJoins");
    expect(eventOfNotice("ownCameraStarted")).toBe("ownCameraStarted");
  });

  it("decides like the engine: no notification, toast in front, system checkbox behind", () => {
    expect(outcomeOf({ with: "sound", system: true }, true)).toBe("none");
    expect(outcomeOf({ with: "both", system: false }, true)).toBe("toast");
    expect(outcomeOf({ with: "notification", system: false }, false)).toBe("none");
    expect(outcomeOf({ with: "both", system: true }, false)).toBe("desktop");
  });
});
