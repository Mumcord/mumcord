import { renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ReadAloudSettings, User } from "../../api";
import { applyLanguage } from "../../i18n";
import {
  resetReadAloudStore,
  setReadAloudSettings,
  setReadAloudStatus,
} from "../readAloud/readAloudStore";
import { useServerAnnouncements } from "./announcements";
import type { ServerChange, ServerState } from "./serverStore";

type Listener = (serverId: number, change: ServerChange, state: ServerState) => void;

const world = vi.hoisted(() => ({ listener: null as Listener | null, announce: vi.fn() }));

vi.mock("../../a11y", () => ({ announce: world.announce }));
vi.mock("./serverStore", () => ({
  getShownServerId: () => 1,
  getVoiceServerId: () => 1,
  selfUser: (state: ServerState) => state.users.get(1),
  subscribeAllServerChanges: (listener: Listener) => {
    world.listener = listener;
    return () => {
      world.listener = null;
    };
  },
}));

const SELF = { session: 1, name: "You", channelId: 10 } as User;
const MARA = { session: 2, name: "Mara", channelId: 10 } as User;
const STATE = { users: new Map([[1, SELF]]) } as unknown as ServerState;

const SETTINGS = { enabled: true, joins: true } as ReadAloudSettings;

function join(): void {
  world.listener?.(1, { kind: "userUpserted", previous: undefined, user: MARA }, STATE);
}

beforeEach(async () => {
  await applyLanguage("en");
  world.announce.mockClear();
  vi.useFakeTimers();
  vi.setSystemTime(0);
  setReadAloudStatus({ availability: "available", silenced: null, speaking: null, waiting: [] });
});

afterEach(() => {
  vi.useRealTimers();
  resetReadAloudStore();
});

describe("useServerAnnouncements", () => {
  it("announces a join while read aloud does not speak it", () => {
    renderHook(() => {
      useServerAnnouncements();
    });
    join();
    expect(world.announce).toHaveBeenCalledWith("Mara joined your channel", "polite");
  });

  it("leaves a join to read aloud when it speaks joins (FR-22.44)", () => {
    setReadAloudSettings(SETTINGS);
    renderHook(() => {
      useServerAnnouncements();
    });
    join();
    expect(world.announce).not.toHaveBeenCalled();
    setReadAloudSettings({ ...SETTINGS, joins: false });
    vi.setSystemTime(5_000);
    join();
    expect(world.announce).toHaveBeenCalledOnce();
  });
});
