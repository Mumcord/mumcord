/** The root of a media pop-out window: what it shows for each kind, the look it takes over and the close shortcut. */
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  MediaPopoutKind,
  MediaPopoutTarget,
  MockApi,
  ScreenShare,
  WatchParty,
} from "../../api";
import { connectedMock, resetAll } from "../channels/testUtils";
import { resetScreenShareStore, sharesOf } from "../screenshare/sharesStore";
import { resetWatchPartyStore, watchPartyOf } from "../watchparty/watchPartyStore";
import { MediaPopoutWindow } from "./MediaPopoutWindow";
import { resetPopoutStore } from "./popoutStore";

// The views have their own tests; here only which one the window picks matters.
vi.mock("../watchparty/WatchTogetherView", () => ({
  WatchTogetherView: ({ serverId }: { serverId: number }) => <p>watch view {serverId}</p>,
}));
vi.mock("../screenshare/ScreenShareView", () => ({
  Viewer: ({ serverId, session }: { serverId: number; session: number }) => (
    <p>
      share view {serverId}/{session}
    </p>
  ),
}));
vi.mock("../camera/room/CameraRoom", () => ({
  CameraRoom: ({ serverId, onTurnOn }: { serverId: number; onTurnOn: unknown }) => (
    <p>
      camera room {serverId} {onTurnOn === null ? "without turn on" : "with turn on"}
    </p>
  ),
}));
vi.mock("../plugins/stage/PluginStage", () => ({
  PluginStage: ({ activity }: { activity: { plugin: string } }) => <p>stage {activity.plugin}</p>,
}));

const stageActivities = vi.hoisted(() => ({
  list: [] as { plugin: string; kind: string; joined: boolean }[],
}));
vi.mock("../plugins/stage/activityStore", () => ({
  useStageActivities: () => stageActivities.list,
}));

function target(overrides: Partial<MediaPopoutTarget> = {}): MediaPopoutTarget {
  return { serverId: 1, session: null, plugin: null, ...overrides };
}

describe("MediaPopoutWindow", () => {
  let api: MockApi;

  beforeEach(async () => {
    api = await connectedMock({ bindStore: true });
    resetPopoutStore();
    resetWatchPartyStore();
    resetScreenShareStore();
    stageActivities.list = [];
  });

  afterEach(() => {
    vi.restoreAllMocks();
    resetAll();
    delete document.documentElement.dataset.theme;
    document.documentElement.style.removeProperty("--color-bg");
  });

  async function open(kind: MediaPopoutKind, popped: MediaPopoutTarget | null): Promise<void> {
    if (popped === null) return;
    await act(async () => {
      await api.mediaPopoutOpen(kind, popped, "title", null);
    });
  }

  it("shows nothing while its slot has no target", () => {
    render(<MediaPopoutWindow kind="watch" />);
    expect(screen.queryByText(/watch view/u)).not.toBeInTheDocument();
  });

  it("shows the watch party and seeds it from the engine", async () => {
    const party: WatchParty = {
      channelId: 0,
      videoId: "dQw4w9WgXcQ",
      playing: true,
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
    vi.spyOn(api, "watchPartyGet").mockResolvedValue(party);
    await open("watch", target());
    render(<MediaPopoutWindow kind="watch" />);
    expect(await screen.findByText("watch view 1")).toBeInTheDocument();
    await waitFor(() => {
      expect(watchPartyOf(1)?.party.videoId).toBe("dQw4w9WgXcQ");
    });
  });

  it("shows the watched share and seeds the share list", async () => {
    const shared = {
      session: 2,
      paused: false,
      sound: false,
      soundAvailable: false,
      soundMode: "none",
      soundApp: null,
      soundReason: null,
      soundChoice: null,
      viewers: [],
      blocked: null,
      relayReason: null,
      kind: null,
      title: null,
      elapsedMs: 0,
    } satisfies ScreenShare;
    const list = vi.spyOn(api, "screenShareList").mockResolvedValue([shared]);
    await open("share", target({ session: 2 }));
    render(<MediaPopoutWindow kind="share" />);
    expect(await screen.findByText("share view 1/2")).toBeInTheDocument();
    await waitFor(() => {
      expect(list).toHaveBeenCalledWith(1);
    });
    await waitFor(() => {
      expect(sharesOf(1)).toEqual([shared]);
    });
  });

  it("shows the camera room without a way to turn the camera on", async () => {
    await open("camera", target());
    render(<MediaPopoutWindow kind="camera" />);
    expect(await screen.findByText("camera room 1 without turn on")).toBeInTheDocument();
  });

  it("shows the activity the user is in and nothing for another plugin", async () => {
    stageActivities.list = [
      { plugin: "other", kind: "activity", joined: true },
      { plugin: "quiz", kind: "activity", joined: false },
    ];
    await open("stage", target({ plugin: "quiz" }));
    const { rerender } = render(<MediaPopoutWindow kind="stage" />);
    expect(screen.queryByText(/^stage /u)).not.toBeInTheDocument();

    stageActivities.list = [{ plugin: "quiz", kind: "activity", joined: true }];
    rerender(<MediaPopoutWindow kind="stage" />);
    expect(await screen.findByText("stage quiz")).toBeInTheDocument();
  });

  it("takes over the look the main window shares", async () => {
    await api.windowLookShare({
      attributes: { theme: "light" },
      properties: { "--color-bg": "#ffffff" },
      language: "en",
    });
    render(<MediaPopoutWindow kind="watch" />);
    await waitFor(() => {
      expect(document.documentElement.dataset.theme).toBe("light");
    });
    expect(document.documentElement.style.getPropertyValue("--color-bg")).toBe("#ffffff");

    await act(async () => {
      await api.windowLookShare({ attributes: { theme: "dark" }, properties: {}, language: "en" });
    });
    expect(document.documentElement.dataset.theme).toBe("dark");
  });

  it("docks the view again on Ctrl+W only", () => {
    const close = vi.spyOn(api, "mediaPopoutClose");
    render(<MediaPopoutWindow kind="share" />);
    fireEvent.keyDown(window, { key: "w" });
    expect(close).not.toHaveBeenCalled();
    fireEvent.keyDown(window, { key: "w", ctrlKey: true });
    expect(close).toHaveBeenCalledWith("share");
  });

  it("reports a failed dock to the user", async () => {
    vi.spyOn(api, "mediaPopoutClose").mockRejectedValue(new Error("gone"));
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    render(<MediaPopoutWindow kind="share" />);
    fireEvent.keyDown(window, { key: "w", ctrlKey: true });
    await waitFor(() => {
      expect(console.error).toHaveBeenCalled();
    });
  });
});
