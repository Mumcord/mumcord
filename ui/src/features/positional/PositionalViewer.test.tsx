import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createMockApi,
  setApi,
  type MockApi,
  type PositionalViewer as Viewer,
  type PositionalPerson,
} from "../../api";
import "../../i18n";
import { axeViolations } from "../../test/axe";
import { setSettingsOpener } from "../settings/settingsOpener";
import { GAMES_WIKI_URL, PositionalViewerHost } from "./PositionalViewer";
import { ViewerList } from "./ViewerList";
import { normalizeViewer } from "./viewerModel";
import {
  closePositionalViewer,
  isPositionalViewerOpen,
  openPositionalViewer,
  togglePositionalViewer,
} from "./viewerStore";

let api: MockApi;

function person(
  name: string,
  session: number,
  overrides: Partial<PositionalPerson> = {},
): PositionalPerson {
  return {
    session,
    name,
    side: 0,
    ahead: 8,
    east: 0,
    north: 8,
    distance: 8,
    sector: "ahead",
    height: "level",
    inRange: true,
    secondsSinceHeard: 0,
    stale: false,
    ...overrides,
  };
}

const SCENE: Viewer = {
  enabled: true,
  source: "Mumble Link",
  game: "Fake Game",
  connected: true,
  minDistance: 1,
  maxDistance: 15,
  heading: 0,
  own: {
    avatar: { position: [1, 2, 3], front: [0, 0, 1] },
    camera: { position: [1, 3.5, 3], front: [0, 0, 1] },
    context: "fake context",
    identity: "player-1",
  },
  people: [
    person("Ahead", 11),
    person("Left", 12, { side: -3, ahead: 0, east: -3, north: 0, distance: 3, sector: "left" }),
    person("Far", 13, { ahead: 40, north: 40, distance: 40, inRange: false }),
  ],
};

function showViewer(viewer: Viewer) {
  vi.spyOn(api, "positionalViewerOpen").mockResolvedValue(viewer);
}

async function openViewer(): Promise<HTMLElement> {
  render(<PositionalViewerHost />);
  await act(async () => {
    openPositionalViewer();
    await Promise.resolve();
  });
  return screen.getByRole("dialog", { name: "Positional audio" });
}

beforeEach(() => {
  // jsdom has no modal dialogs.
  Object.assign(HTMLDialogElement.prototype, {
    showModal(this: HTMLDialogElement) {
      this.setAttribute("open", "");
    },
    close(this: HTMLDialogElement) {
      this.removeAttribute("open");
    },
  });
  api = createMockApi({ seed: "ready" });
  setApi(api);
});

afterEach(() => {
  act(() => {
    closePositionalViewer();
  });
  setSettingsOpener(null);
  setApi(undefined);
  vi.restoreAllMocks();
});

describe("PositionalViewer", () => {
  it("shows the source, the people in a stable order and nothing more on the map", async () => {
    showViewer(SCENE);
    const dialog = await openViewer();
    expect(within(dialog).getByText("Mumble Link · Fake Game")).toBeInTheDocument();
    expect(within(dialog).getByRole("heading", { name: "Nearby · 2 of 3 in range" })).toBeVisible();
    const rows = within(dialog).getAllByRole("listitem");
    expect(rows.map((row) => row.getAttribute("aria-label"))).toEqual([
      "Ahead, 8 metres, ahead",
      "Left, 3 metres, left",
      "Far, out of range, more than 15 metres",
    ]);
    // The map is hidden from screen readers except for its summary.
    expect(dialog.querySelector("svg.pos-map__svg")).toHaveAttribute("aria-hidden", "true");
    expect(
      within(dialog).getByText("Map of 2 people around you. The list has the same information."),
    ).toBeInTheDocument();
    // Position updates are never announced on their own.
    expect(dialog.querySelector("[aria-live], [role=status], [role=alert]")).toBeNull();
    expect(await axeViolations(dialog)).toEqual([]);
  });

  it("follows updates while open and tells the backend when it closes", async () => {
    showViewer(SCENE);
    const close = vi.spyOn(api, "positionalViewerClose");
    const dialog = await openViewer();
    act(() => {
      api.mock.emit("positionalViewerUpdated", {
        viewer: {
          ...SCENE,
          people: [person("Left", 12, { stale: true, secondsSinceHeard: 4, sector: "left" })],
        },
      });
    });
    expect(within(dialog).getByText("left · Last heard 4 s ago")).toBeInTheDocument();
    act(() => {
      togglePositionalViewer();
    });
    expect(isPositionalViewerOpen()).toBe(false);
    expect(close).toHaveBeenCalledTimes(1);
  });

  it("closes with Escape and gives the focus back to the opener", async () => {
    showViewer(SCENE);
    render(
      <button type="button" data-testid="opener">
        Show viewer
      </button>,
    );
    const opener = screen.getByTestId("opener");
    opener.focus();
    const dialog = await openViewer();
    expect(within(dialog).getByRole("button", { name: "Close viewer" })).toBeVisible();
    act(() => {
      fireEvent(dialog, new Event("cancel", { cancelable: true }));
    });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(opener).toHaveFocus();
  });

  it("offers the orientation as a radio group and remembers the choice", async () => {
    showViewer(SCENE);
    const update = vi.spyOn(api, "settingsUpdate");
    const dialog = await openViewer();
    const group = within(dialog).getByRole("radiogroup", { name: "Map orientation" });
    expect(within(group).getByRole("radio", { name: "Facing up" })).toBeChecked();
    await act(async () => {
      fireEvent.click(within(group).getByRole("radio", { name: "North up" }));
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(within(group).getByRole("radio", { name: "North up" })).toBeChecked();
    expect(update).toHaveBeenCalledWith(
      expect.objectContaining({
        positional: expect.objectContaining({ viewerOrientation: "northUp" }) as unknown,
      }),
    );
  });

  it("shows the own raw data under Details", async () => {
    showViewer(SCENE);
    const dialog = await openViewer();
    fireEvent.click(within(dialog).getByRole("button", { name: "Details" }));
    const table = within(dialog).getByRole("table");
    expect(within(table).getByRole("rowheader", { name: "Camera position" })).toBeVisible();
    expect(within(table).getByText("1.0, 3.5, 3.0")).toBeVisible();
    expect(within(table).getByText("fake context")).toBeVisible();
    expect(within(table).getByText("player-1")).toBeVisible();
  });

  it("offers to turn positional audio on while it is off", async () => {
    showViewer({ ...SCENE, enabled: false, source: null, game: null, people: [], own: null });
    const update = vi.spyOn(api, "settingsUpdate");
    const dialog = await openViewer();
    expect(within(dialog).getByText("Positional audio is off")).toBeVisible();
    await act(async () => {
      fireEvent.click(within(dialog).getByRole("button", { name: "Turn on" }));
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(update).toHaveBeenCalledWith(
      expect.objectContaining({
        positional: expect.objectContaining({ enabled: true }) as unknown,
      }),
    );
  });

  it("waits for a game and links to the game plugins and the wiki", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout"] });
    showViewer({ ...SCENE, source: null, game: null, people: [], own: null, heading: null });
    const openLink = vi.spyOn(api, "openLink").mockResolvedValue(null);
    const opened: string[] = [];
    setSettingsOpener((section) => opened.push(section));
    const dialog = await openViewer();
    expect(within(dialog).getByText("Waiting for a game with Mumble Link")).toBeVisible();
    fireEvent.click(within(dialog).getByRole("button", { name: "Learn which games work" }));
    expect(openLink).toHaveBeenCalledWith(GAMES_WIKI_URL);
    fireEvent.click(within(dialog).getByRole("button", { name: "Game plugins…" }));
    expect(opened).toEqual(["gaming"]);
    expect(isPositionalViewerOpen()).toBe(false);
    vi.useRealTimers();
  });

  it("says when nobody has a position yet or no server is connected", async () => {
    showViewer({ ...SCENE, people: [] });
    const dialog = await openViewer();
    expect(
      within(dialog).getByText(
        "Nobody nearby has a position yet. Positions of others arrive while they talk.",
      ),
    ).toBeVisible();
    act(() => {
      api.mock.emit("positionalViewerUpdated", {
        viewer: { ...SCENE, people: [], connected: false },
      });
    });
    expect(within(dialog).getByText("Not connected to a voice server.")).toBeVisible();
    expect(within(dialog).getByRole("button", { name: "Details" })).toBeVisible();
  });

  it("opening again while open does nothing", async () => {
    showViewer(SCENE);
    await openViewer();
    act(() => {
      openPositionalViewer();
    });
    expect(screen.getAllByRole("dialog")).toHaveLength(1);
  });
});

describe("ViewerList", () => {
  it("shows talking in words, as a highlight and in the accessible name", () => {
    render(<ViewerList viewer={normalizeViewer(SCENE)} talking={new Set([12])} headingId="h" />);
    const row = screen.getByRole("listitem", { name: "Left, talking, 3 metres, left" });
    expect(row).toHaveAttribute("data-talking", "true");
    expect(within(row).getByText("Talking · left")).toBeInTheDocument();
  });
});
