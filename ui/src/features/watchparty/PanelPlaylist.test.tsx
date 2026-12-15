/** The playlist tab of the cinema panel: pasting links, keyboard reordering and adder names. */
import { act, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { MockApi, PlaylistEntry, WatchParty } from "../../api";
import { announce } from "../../a11y";
import { renderWithEmbeds as render } from "../../app/testPreferences";
import { clearPreviews } from "../chat/links";
import { getServerState } from "../channels/serverStore";
import { connectedMock, resetAll } from "../channels/testUtils";
import { openMedia, resetMediaView } from "../media/mediaView";
import { WatchPartyPanel } from "./WatchPartyPanel";
import { resetWatchPartyStore } from "./watchPartyStore";

vi.mock("../../a11y", async (importOriginal) => {
  const original = await importOriginal<typeof import("../../a11y")>();
  return { ...original, announce: vi.fn() };
});

const VIDEO = "dQw4w9WgXcQ";
const VIDEO_B = "a-b_c-d_e-f";
const VIDEO_C = "0123456789a";
const TITLES: Record<string, string> = {
  [VIDEO]: "First song",
  [VIDEO_B]: "Second song",
  [VIDEO_C]: "Third song",
};
const SELF = 1;
const GHOST = 999;

const entry = (id: number, videoId: string, addedBy: number, name: string | null = null) =>
  ({ id, videoId, addedBy, addedByName: name }) satisfies PlaylistEntry;

function party(patch: Partial<WatchParty>): WatchParty {
  return {
    channelId: 0,
    videoId: VIDEO,
    playing: true,
    positionMs: 0,
    participants: [SELF],
    lastAction: null,
    joined: true,
    currentEntry: 0,
    playlist: [],
    skippedBy: null,
    positions: [],
    host: SELF,
    history: [],
    ...patch,
  };
}

describe("playlist tab", () => {
  let api: MockApi;
  let channelId: number;

  beforeEach(async () => {
    api = await connectedMock({ bindStore: true });
    const { users, selfSession } = getServerState();
    channelId = users.get(selfSession ?? -1)?.channelId ?? -1;
    vi.spyOn(api, "linkPreview").mockImplementation((url) => {
      const id = new URL(url).searchParams.get("v") ?? "";
      return Promise.resolve({
        url,
        siteName: "YouTube",
        title: TITLES[id] ?? null,
        description: null,
        image: null,
        video: null,
        music: null,
        isImage: false,
        isAudio: false,
      });
    });
    resetMediaView();
    openMedia("watch");
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.mocked(announce).mockClear();
    clearPreviews();
    resetWatchPartyStore();
    resetMediaView();
    resetAll();
  });

  const show = (patch: Partial<WatchParty>) => {
    act(() => {
      api.mock.emit("watchPartyChanged", { serverId: 1, party: party({ channelId, ...patch }) });
    });
  };
  const pasteField = () => screen.getByRole("textbox", { name: "Paste a YouTube link" });
  const paste = (text: string) => {
    fireEvent.paste(pasteField(), { clipboardData: { getData: () => text } });
  };

  it("adds a pasted YouTube link at once and ignores other pasted text", async () => {
    const add = vi.spyOn(api, "watchPartyAdd").mockResolvedValue(9);
    render(<WatchPartyPanel serverId={1} channelId={channelId} />);
    show({});
    await screen.findByText("First song");
    paste("just some words");
    expect(add).not.toHaveBeenCalled();
    paste(`https://youtu.be/${VIDEO_B}`);
    expect(add).toHaveBeenCalledWith(1, VIDEO_B);
  });

  it("adds the typed link on Enter and clears the field", async () => {
    const add = vi.spyOn(api, "watchPartyAdd").mockResolvedValue(9);
    render(<WatchPartyPanel serverId={1} channelId={channelId} />);
    show({});
    await screen.findByText("First song");
    fireEvent.keyDown(pasteField(), { key: "Enter" });
    expect(add).not.toHaveBeenCalled();
    fireEvent.change(pasteField(), { target: { value: `https://youtu.be/${VIDEO_C}` } });
    fireEvent.keyDown(pasteField(), { key: "Enter" });
    expect(add).toHaveBeenCalledWith(1, VIDEO_C);
    expect(pasteField()).toHaveValue("");
  });

  it("tells the user when the typed text is not a YouTube link", async () => {
    const add = vi.spyOn(api, "watchPartyAdd").mockResolvedValue(9);
    render(<WatchPartyPanel serverId={1} channelId={channelId} />);
    show({});
    await screen.findByText("First song");
    fireEvent.change(pasteField(), { target: { value: "not a link" } });
    fireEvent.keyDown(pasteField(), { key: "Enter" });
    expect(add).not.toHaveBeenCalled();
    expect(announce).toHaveBeenCalledWith("That is not a YouTube link", "assertive");
    expect(pasteField()).toHaveValue("not a link");
  });

  it("reports a failed add in the log and to screen readers", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "watchPartyAdd").mockRejectedValue(new Error("full"));
    render(<WatchPartyPanel serverId={1} channelId={channelId} />);
    show({});
    await screen.findByText("First song");
    paste(`https://youtu.be/${VIDEO_B}`);
    await vi.waitFor(() => {
      expect(announce).toHaveBeenCalledWith(
        "The video could not be added to the playlist. It holds up to 50 videos.",
        "assertive",
      );
    });
    expect(error).toHaveBeenCalled();
  });

  it("names the adder: You, a known user, the stored name or Someone", async () => {
    render(<WatchPartyPanel serverId={1} channelId={channelId} />);
    show({
      host: SELF,
      playlist: [entry(4, VIDEO_B, SELF), entry(5, VIDEO_C, GHOST, "Gone"), entry(6, VIDEO, GHOST)],
    });
    await screen.findByText("Third song");
    expect(screen.getAllByText("Added by You")).toHaveLength(2);
    expect(screen.getByText("Added by Gone")).toBeVisible();
    expect(screen.getByText("Added by Someone")).toBeVisible();
  });

  it("moves an entry with Alt+Arrow, announces it and keeps the handle focused", async () => {
    const move = vi.spyOn(api, "watchPartyMove").mockResolvedValue(null);
    render(<WatchPartyPanel serverId={1} channelId={channelId} />);
    show({ playlist: [entry(4, VIDEO_B, SELF), entry(5, VIDEO_C, SELF)] });
    await screen.findByText("Third song");
    const handle = screen.getByRole("button", { name: "Move Second song" });
    fireEvent.keyDown(handle, { key: "ArrowUp", altKey: true });
    expect(move).not.toHaveBeenCalled();
    fireEvent.keyDown(handle, { key: "ArrowDown", altKey: true });
    expect(move).toHaveBeenCalledWith(1, 4, 1);
    expect(announce).toHaveBeenCalledWith("Moved to position 2", "polite");
    expect(handle).toHaveFocus();
  });

  it("marks the drop line before the row when dragging upwards and ignores drops on itself", async () => {
    const move = vi.spyOn(api, "watchPartyMove").mockResolvedValue(null);
    render(<WatchPartyPanel serverId={1} channelId={channelId} />);
    show({ playlist: [entry(4, VIDEO_B, SELF), entry(5, VIDEO_C, SELF)] });
    await screen.findByText("Third song");
    const [first, second] = document.querySelectorAll<HTMLElement>(".party-entry");
    if (first === undefined || second === undefined) throw new Error("two rows expected");
    const dataTransfer = { setData: vi.fn(), effectAllowed: "" };
    fireEvent.dragOver(first, { dataTransfer });
    expect(first).not.toHaveAttribute("data-drop");
    fireEvent.dragStart(second, { dataTransfer });
    expect(second).toHaveAttribute("data-dragged");
    fireEvent.dragOver(first, { dataTransfer });
    expect(first).toHaveAttribute("data-drop", "before");
    fireEvent.dragOver(second, { dataTransfer });
    expect(first).not.toHaveAttribute("data-drop");
    fireEvent.drop(second, { dataTransfer });
    expect(move).not.toHaveBeenCalled();
    expect(within(second).getByRole("button", { name: "More for Third song" })).toBeVisible();
  });
});
