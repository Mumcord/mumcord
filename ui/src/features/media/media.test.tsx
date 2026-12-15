/** The media view store, the time and bitrate figures and the sync state of a player (issue #163). */
import { describe, expect, it } from "vitest";
import { behindSeconds, bitrate, clockTime, dimension } from "./format";
import { closeMedia, leaveCinema, mediaView, openMedia, resetMediaView, setTab } from "./mediaView";
import type { WatchParty } from "../../api";
import { STALE_MS, syncState, outOfSync } from "../watchparty/syncState";
import { positionAt } from "../watchparty/watchPartyStore";

describe("figures", () => {
  it("shows times as minutes and seconds", () => {
    expect(clockTime(432)).toBe("7:12");
    expect(clockTime(3723)).toBe("1:02:03");
    expect(clockTime(-1)).toBe("0:00");
  });

  it("shows a picture size as width × height", () => {
    expect(dimension(1920, 1080)).toBe("1920×1080");
    expect(dimension(0, 0)).toBe("0×0");
  });

  it("shows a bitrate in megabits when it is over a megabit", () => {
    expect(bitrate(42300)).toBe("42.3 Mbit/s");
    expect(bitrate(900)).toBe("900 kbit/s");
  });

  it("counts whole seconds between two players", () => {
    expect(behindSeconds(12000, 8000)).toBe(4);
    expect(behindSeconds(8000, 12000)).toBe(-4);
  });
});

describe("sync state", () => {
  const report = { session: 2, positionMs: 8000, ageMs: 1000, playing: true, buffering: false };

  it("is in sync within two seconds", () => {
    expect(syncState(report, 9500, 0, 0)).toEqual({ kind: "synced" });
  });

  it("names a player that is behind", () => {
    // The report is a second old, so that player is at 9 s now.
    expect(syncState(report, 12000, 0, 0)).toEqual({ kind: "behind", seconds: 3 });
    expect(syncState({ ...report, positionMs: 20000 }, 12000, 0, 0)).toEqual({
      kind: "ahead",
      seconds: 9,
    });
  });

  it("shows buffering first, and nothing for a report that is too old", () => {
    expect(syncState({ ...report, buffering: true }, 12000, 0, 0)).toEqual({ kind: "buffering" });
    expect(syncState({ ...report, ageMs: 60000 }, 12000, 0, 0)).toEqual({ kind: "unknown" });
  });

  it("keeps a player in sync between two reports (issue #1105)", () => {
    // The view was made at 0 with the party at 60 s; four seconds later the party is at 64 s.
    const party = { party: { playing: true, positionMs: 60_000 } as WatchParty, atMs: 0 };
    const partyNow = positionAt({ ...party, currentAdder: null }, 4000);
    const fresh = { ...report, positionMs: 60_000, ageMs: 0 };
    expect(syncState(fresh, partyNow, 0, 4000)).toEqual({ kind: "synced" });
    // A report sent five seconds before the view still runs on with the player.
    const older = { ...report, positionMs: 55_000, ageMs: 5000 };
    expect(syncState(older, partyNow, 0, 4000)).toEqual({ kind: "synced" });
  });

  it("finds a real drift between two reports", () => {
    const paused = { ...report, positionMs: 60_000, ageMs: 0, playing: false };
    expect(syncState(paused, 64_000, 0, 4000)).toEqual({ kind: "behind", seconds: 4 });
  });

  it("stays in sync with a paused party", () => {
    const paused = { ...report, positionMs: 60_000, ageMs: 3000, playing: false };
    expect(syncState(paused, 60_000, 0, 4000)).toEqual({ kind: "synced" });
  });

  it("sees a player as ahead after the party seeked back", () => {
    // The view after the seek: party at 30 s, the player's last report from before it.
    const before = { ...report, positionMs: 60_000, ageMs: 1000 };
    expect(syncState(before, 30_000, 0, 0)).toEqual({ kind: "ahead", seconds: 31 });
  });

  it("forgets a report that grew too old since the view was made", () => {
    const old = { ...report, ageMs: STALE_MS - 1000 };
    expect(syncState(old, 12000, 0, 2000)).toEqual({ kind: "unknown" });
  });

  it("counts the people the pill has to name", () => {
    expect(outOfSync([{ kind: "synced" }, { kind: "buffering" }, { kind: "unknown" }])).toBe(2);
  });
});

describe("media view", () => {
  it("opens the cinema view, and leaving it keeps the mini bar", () => {
    resetMediaView();
    openMedia("watch");
    expect(mediaView().cinema).toBe("watch");
    leaveCinema();
    expect(mediaView().cinema).toBeNull();
    expect(mediaView().mini.watch).toBe(true);
  });

  it("a view opened later never takes the main column (FR-9.44)", () => {
    resetMediaView();
    openMedia("watch");
    openMedia("share");
    expect(mediaView()).toMatchObject({ cinema: "watch", stage: ["watch", "share"] });
    expect(mediaView().unseen).toEqual(["share"]);
    closeMedia("watch");
    expect(mediaView()).toMatchObject({ cinema: "share", stage: ["share"], unseen: [] });
    closeMedia("share");
    expect(mediaView().cinema).toBeNull();
    setTab("viewers");
    expect(mediaView().tab).toBe("viewers");
  });
});
