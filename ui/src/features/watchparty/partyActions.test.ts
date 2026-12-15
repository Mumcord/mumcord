/** Starting, joining and leaving a party and editing its playlist: results and failures. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { announce } from "../../a11y";
import type { MockApi, WatchParty } from "../../api";
import { connectedMock, resetAll } from "../channels/testUtils";
import { mediaView, openMedia, resetMediaView } from "../media/mediaView";
import {
  addToPlaylist,
  moveInPlaylist,
  playNext,
  playPrevious,
  removeFromPlaylist,
} from "./playlistActions";
import { joinWatchParty, leaveWatchParty, startWatchParty } from "./startParty";
import { resetWatchPartyStore } from "./watchPartyStore";

vi.mock("../../a11y", async (importOriginal) => {
  const original = await importOriginal<typeof import("../../a11y")>();
  return { ...original, announce: vi.fn() };
});

const VIDEO = "dQw4w9WgXcQ";

const PARTY: WatchParty = {
  channelId: 1,
  videoId: VIDEO,
  playing: false,
  positionMs: 0,
  participants: [1],
  lastAction: null,
  joined: true,
  currentEntry: 0,
  playlist: [],
  skippedBy: null,
  positions: [],
  host: 1,
  history: [],
};

let api: MockApi;
let log: ReturnType<typeof vi.spyOn>;

beforeEach(async () => {
  api = await connectedMock({ bindStore: true });
  log = vi.spyOn(console, "error").mockImplementation(() => undefined);
});
afterEach(() => {
  vi.restoreAllMocks();
  vi.mocked(announce).mockClear();
  resetWatchPartyStore();
  resetMediaView();
  resetAll();
});

/** Lets the rejected call's catch handler run. */
async function failure(text: string): Promise<void> {
  await vi.waitFor(() => {
    expect(announce).toHaveBeenCalledWith(text, "assertive");
  });
  expect(log).toHaveBeenCalled();
}

describe("party start, join and leave", () => {
  it("opens the cinema view once the party started or was joined", async () => {
    vi.spyOn(api, "watchPartyStart").mockResolvedValue(PARTY);
    startWatchParty(1, VIDEO, "start failed");
    await vi.waitFor(() => {
      expect(mediaView().cinema).toBe("watch");
    });
    resetMediaView();
    vi.spyOn(api, "watchPartyJoin").mockResolvedValue(PARTY);
    joinWatchParty(1, "join failed");
    await vi.waitFor(() => {
      expect(mediaView().cinema).toBe("watch");
    });
  });

  it("closes the party's view when leaving worked", async () => {
    openMedia("watch");
    vi.spyOn(api, "watchPartyLeave").mockResolvedValue(null);
    leaveWatchParty(1, "leave failed");
    await vi.waitFor(() => {
      expect(mediaView().cinema).toBeNull();
    });
  });

  it("announces each failure with the caller's text", async () => {
    vi.spyOn(api, "watchPartyStart").mockRejectedValue(new Error("x"));
    vi.spyOn(api, "watchPartyJoin").mockRejectedValue(new Error("x"));
    vi.spyOn(api, "watchPartyLeave").mockRejectedValue(new Error("x"));
    startWatchParty(1, VIDEO, "start failed");
    await failure("start failed");
    joinWatchParty(1, "join failed");
    await failure("join failed");
    leaveWatchParty(1, "leave failed");
    await failure("leave failed");
  });
});

describe("playlist edits", () => {
  it("send the edit to the engine", () => {
    const add = vi.spyOn(api, "watchPartyAdd").mockResolvedValue(1);
    const remove = vi.spyOn(api, "watchPartyRemove").mockResolvedValue(null);
    const move = vi.spyOn(api, "watchPartyMove").mockResolvedValue(null);
    const next = vi.spyOn(api, "watchPartyNext").mockResolvedValue(null);
    const previous = vi.spyOn(api, "watchPartyPrevious").mockResolvedValue(null);
    addToPlaylist(1, VIDEO, "x");
    removeFromPlaylist(1, 4, "x");
    moveInPlaylist(1, 4, 0, "x");
    playNext(1, 2, true, "x");
    playPrevious(1, "x");
    expect(add).toHaveBeenCalledWith(1, VIDEO);
    expect(remove).toHaveBeenCalledWith(1, 4);
    expect(move).toHaveBeenCalledWith(1, 4, 0);
    expect(next).toHaveBeenCalledWith(1, 2, true);
    expect(previous).toHaveBeenCalledWith(1);
  });

  it("log and announce a failed edit with the caller's text", async () => {
    vi.spyOn(api, "watchPartyRemove").mockRejectedValue(new Error("x"));
    vi.spyOn(api, "watchPartyMove").mockRejectedValue(new Error("x"));
    vi.spyOn(api, "watchPartyNext").mockRejectedValue(new Error("x"));
    vi.spyOn(api, "watchPartyPrevious").mockRejectedValue(new Error("x"));
    removeFromPlaylist(1, 4, "remove failed");
    await failure("remove failed");
    moveInPlaylist(1, 4, 0, "move failed");
    await failure("move failed");
    playNext(1, 2, false, "next failed");
    await failure("next failed");
    playPrevious(1, "previous failed");
    await failure("previous failed");
  });
});
