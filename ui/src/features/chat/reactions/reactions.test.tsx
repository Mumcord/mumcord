import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatMessage, Reaction } from "../../../api";
import { getApi } from "../../../api";
import { connectedMock, resetAll } from "../../channels/testUtils";
import { useServerState } from "../../channels/serverStore";
import { MessageList } from "../MessageList";
import {
  MAX_OWN_REACTIONS,
  openQuickRow,
  openReactionsDialog,
  reactionBlock,
} from "./reactionActions";

function reaction(emoji: string, names: string[], own = false): Reaction {
  return {
    emoji,
    count: names.length + (own ? 1 : 0),
    own,
    reactors: [
      ...(own ? [{ name: "Me", own: true }] : []),
      ...names.map((name) => ({ name, own: false })),
    ],
    reporters: [],
  };
}

function message(id: string, reactions: Reaction[] = [], deleted = false): ChatMessage {
  return {
    id,
    conversation: { kind: "channel", channelId: 1 },
    senderName: "Anna",
    senderCertHash: "anna-hash",
    senderSession: null,
    own: false,
    sentAt: new Date().toISOString(),
    body: deleted ? "" : "Raid moves to Thursday",
    dismissedPreviews: [],
    syncedFrom: null,
    passedOn: false,
    editedAt: null,
    deletedAt: deleted ? new Date().toISOString() : null,
    quoteKeys: [],
    pending: null,
    reported: null,
    reactions,
    file: null,
  };
}

/** Keeps the server store bound, so the list knows the server is connected. */
function Bound({ children }: { children: React.ReactNode }) {
  useServerState();
  return <>{children}</>;
}

function renderList(messages: ChatMessage[]) {
  return render(
    <Bound>
      <MessageList
        log={{
          messages,
          loaded: true,
          loading: false,
          hasMore: false,
          loadFailed: false,
          syncing: false,
          syncResult: null,
          syncFailed: false,
        }}
        label="Messages in #Lobby"
        onLoadOlder={() => undefined}
        onReply={() => undefined}
      />
    </Bound>,
  );
}

/** jsdom has no layout: give the picker a size and its anchor a place in the window. */
function pickerLayout(anchorClass: string, anchor: DOMRect) {
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(360);
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(400);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (
    this: HTMLElement,
  ) {
    return this.classList.contains(anchorClass) ? anchor : new DOMRect();
  });
}

beforeEach(async () => {
  // jsdom has no modal dialogs.
  Object.assign(HTMLDialogElement.prototype, {
    showModal(this: HTMLDialogElement) {
      this.setAttribute("open", "");
    },
    close(this: HTMLDialogElement) {
      this.removeAttribute("open");
    },
  });
  await connectedMock({ bindStore: true });
});

afterEach(() => {
  // The open row and dialog are module state keyed by message id; do not leak them.
  openQuickRow(null);
  openReactionsDialog(null);
  resetAll();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("reaction chips", () => {
  it("label the chips for screen readers and tint the own one", () => {
    renderList([message("1", [reaction("👍", ["Ben", "Carla"], true), reaction("🎉", ["Ben"])])]);
    const group = screen.getByRole("group", { name: /^Reactions: thumbs up 3, party popper 1$/ });
    const own = within(group).getByRole("button", {
      name: "thumbs up: 3, including you. Activate to remove your reaction.",
    });
    expect(own).toHaveAttribute("aria-pressed", "true");
    expect(
      within(group).getByRole("button", {
        name: "party popper: 1. Activate to add your reaction.",
      }),
    ).toHaveAttribute("aria-pressed", "false");
  });

  it("show ten chips, then +N, and fold them again", () => {
    const many = ["😀", "😃", "😄", "😁", "😆", "😅", "🤣", "😂", "🙂", "🙃", "🫠", "😉"].map((e) =>
      reaction(e, ["Ben"]),
    );
    renderList([message("1", many)]);
    const group = screen.getByRole("group", { name: /^Reactions:/ });
    expect(within(group).getAllByRole("button", { pressed: false })).toHaveLength(10);
    fireEvent.click(within(group).getByRole("button", { name: "Show more reactions (2)" }));
    expect(within(group).getAllByRole("button", { pressed: false })).toHaveLength(12);
    fireEvent.click(within(group).getByRole("button", { name: "Show fewer" }));
    expect(within(group).getAllByRole("button", { pressed: false })).toHaveLength(10);
  });

  it("show who reacted below the chip after a moment, the user first", () => {
    vi.useFakeTimers();
    const names = ["Ben", "Carla", "Dmitri", "Emre", "Finn", "Gus", "Hana"];
    renderList([message("1", [reaction("👍", names, true)])]);
    const chip = screen.getByRole("button", { name: /^thumbs up: 8/ });
    act(() => {
      chip.focus();
      vi.advanceTimersByTime(400);
    });
    const tip = screen.getByRole("tooltip");
    expect(tip).toHaveTextContent("thumbs up");
    expect(tip).toHaveTextContent(":thumbs_up:");
    expect(tip).toHaveTextContent("You, Ben, Carla, Dmitri, Emre and 3 more");
  });

  it("deleted messages show no chips and offer no React", () => {
    renderList([message("1", [reaction("👍", ["Ben"])], true)]);
    expect(screen.queryByRole("group", { name: /^Reactions:/ })).toBeNull();
    expect(screen.queryByRole("button", { name: "Add reaction" })).toBeNull();
  });
});

describe("reacting", () => {
  it("React opens the quick row and picking an emoji reacts", async () => {
    const api = getApi();
    const sent = await api.sendChannelMessage(1, 1, "Raid moves to Thursday");
    const react = vi.spyOn(api, "messageReact");
    renderList([{ ...sent, own: false }]);
    fireEvent.click(screen.getByRole("button", { name: "Add reaction" }));
    const row = screen.getByRole("toolbar", { name: "Quick reactions" });
    fireEvent.click(within(row).getByRole("button", { name: "thumbs up" }));
    await waitFor(() => {
      expect(react).toHaveBeenCalledWith(1, sent.id, "👍", true);
    });
  });

  it("a second press on Add reaction closes the quick row, a press elsewhere too (#1129)", async () => {
    const api = getApi();
    const sent = await api.sendChannelMessage(1, 1, "Raid moves to Thursday");
    renderList([{ ...sent, own: false }]);
    const opener = screen.getByRole("button", { name: "Add reaction" });
    // A real press sends pointerdown before click; the row must not take it for a press outside.
    fireEvent.pointerDown(opener);
    fireEvent.click(opener);
    expect(screen.getByRole("toolbar", { name: "Quick reactions" })).toBeTruthy();
    fireEvent.pointerDown(opener);
    fireEvent.click(opener);
    expect(screen.queryByRole("toolbar", { name: "Quick reactions" })).toBeNull();
    expect(opener.getAttribute("aria-expanded")).toBe("false");
    fireEvent.pointerDown(opener);
    fireEvent.click(opener);
    fireEvent.pointerDown(document.body);
    expect(screen.queryByRole("toolbar", { name: "Quick reactions" })).toBeNull();
  });

  it("More opens the picker as an overlay that leaves the message list alone (#1110)", async () => {
    const api = getApi();
    const sent = await api.sendChannelMessage(1, 1, "Raid moves to Thursday");
    // The quick row sits at the bottom of the window: the picker has to open upwards.
    pickerLayout("reaction-quick__anchor", new DOMRect(1000, 740, 0, 0));
    const { container } = renderList([{ ...sent, own: false }]);
    fireEvent.click(screen.getByRole("button", { name: "Add reaction" }));
    fireEvent.click(screen.getByRole("button", { name: "More reactions" }));
    const picker = screen.getByRole("dialog", { name: "Emoji" });
    expect(container.contains(picker)).toBe(false);
    const popover = picker.parentElement;
    expect(popover?.classList.contains("reaction-picker")).toBe(true);
    expect(popover?.style.top).toBe("334px");
    expect(popover?.style.left).toBe("640px");
    fireEvent.keyDown(screen.getByRole("searchbox", { name: "Search emoji" }), { key: "Escape" });
    expect(screen.queryByRole("dialog", { name: "Emoji" })).toBeNull();
  });

  it("the + chip opens the picker above itself as an overlay, closed by a press outside", () => {
    pickerLayout("reaction-chip-wrap", new DOMRect(50, 700, 30, 24));
    const { container } = renderList([message("1", [reaction("👍", ["Ben"])])]);
    const add = container.querySelector<HTMLButtonElement>(".reaction-chip--add");
    if (!add) throw new Error("no + chip");
    fireEvent.click(add);
    const picker = screen.getByRole("dialog", { name: "Emoji" });
    expect(container.contains(picker)).toBe(false);
    expect(picker.parentElement?.style.top).toBe("294px");
    expect(picker.parentElement?.style.left).toBe("50px");
    fireEvent.pointerDown(add);
    expect(screen.getByRole("dialog", { name: "Emoji" })).toBeTruthy();
    fireEvent.pointerDown(document.body);
    expect(screen.queryByRole("dialog", { name: "Emoji" })).toBeNull();
  });

  it("the own client offers no emoji over the limits", () => {
    const t = ((key: string) => key) as Parameters<typeof reactionBlock>[2];
    const full = Array.from({ length: 20 }, (_, i) =>
      reaction(String.fromCodePoint(0x1f600 + i), ["Ben"]),
    );
    expect(reactionBlock(full, "🎉", t)).toBe("reactions.messageFull");
    expect(reactionBlock(full, "😀", t)).toBeNull();
    const mine = Array.from({ length: MAX_OWN_REACTIONS }, (_, i) =>
      reaction(String.fromCodePoint(0x1f600 + i), [], true),
    );
    expect(reactionBlock(mine, "🎉", t)).toBe("reactions.personFull");
  });
});

/** Finds an emoji in the open picker by searching for it. */
async function findCell(name: string): Promise<HTMLElement> {
  fireEvent.change(await screen.findByRole("searchbox", { name: "Search emoji" }), {
    target: { value: name },
  });
  return screen.findByRole("gridcell", { name });
}

describe("reaction chips and pickers", () => {
  const plusChip = () =>
    within(screen.getByRole("group", { name: /^Reactions:/ })).getByRole("button", {
      name: "Add reaction",
    });

  async function stored(reactions: Reaction[]): Promise<ChatMessage> {
    const sent = await getApi().sendChannelMessage(1, 1, "Raid moves to Thursday");
    return { ...sent, own: false, reactions };
  }

  it("clicking the own chip removes the reaction", async () => {
    const react = vi.spyOn(getApi(), "messageReact").mockResolvedValue([]);
    const msg = await stored([reaction("👍", ["Ben"], true)]);
    renderList([msg]);
    fireEvent.click(screen.getByRole("button", { name: /^thumbs up: 2, including you/ }));
    await waitFor(() => {
      expect(react).toHaveBeenCalledWith(1, msg.id, "👍", false);
    });
  });

  it("opens the full list from the tooltip, switches tabs by arrow key and closes with Escape", async () => {
    vi.useFakeTimers();
    const names = ["Ben", "Carla", "Dmitri", "Emre", "Finn", "Gus"];
    const msg = await stored([reaction("👍", names, true), reaction("🎉", ["Hana"])]);
    renderList([msg]);
    const chip = screen.getByRole("button", { name: /^thumbs up: 7/ });
    act(() => {
      chip.focus();
      vi.advanceTimersByTime(400);
    });
    fireEvent.click(screen.getByRole("button", { name: /more/ }));
    vi.useRealTimers();
    const dialog = await screen.findByRole("dialog");
    const tabs = within(dialog).getAllByRole("tab");
    expect(tabs).toHaveLength(2);
    expect(within(dialog).getByRole("tabpanel")).toHaveTextContent("You");
    fireEvent.keyDown(tabs[0] as HTMLElement, { key: "ArrowRight" });
    expect(tabs[1]).toHaveAttribute("aria-selected", "true");
    expect(tabs[1]).toHaveFocus();
    expect(within(dialog).getByRole("tabpanel")).toHaveTextContent("Hana");
    fireEvent.keyDown(tabs[1] as HTMLElement, { key: "ArrowLeft" });
    expect(tabs[0]).toHaveAttribute("aria-selected", "true");
    fireEvent.click(tabs[1] as HTMLElement);
    expect(within(dialog).getByRole("tabpanel")).toHaveTextContent("Hana");
    fireEvent.keyDown(tabs[1] as HTMLElement, { key: "Enter" });
    expect(tabs[1]).toHaveAttribute("aria-selected", "true");
    fireEvent(dialog, new Event("cancel", { cancelable: true }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull();
    });
  });

  it("the plus chip opens the picker; picking an emoji reacts and closes it", async () => {
    const react = vi.spyOn(getApi(), "messageReact").mockResolvedValue([]);
    const msg = await stored([reaction("👍", ["Ben"])]);
    renderList([msg]);
    const plus = plusChip();
    fireEvent.click(plus);
    expect(plus).toHaveAttribute("aria-expanded", "true");
    fireEvent.click(await findCell("party popper"));
    await waitFor(() => {
      expect(react).toHaveBeenCalledWith(1, msg.id, "🎉", true);
    });
    expect(plus).toHaveAttribute("aria-expanded", "false");
  });

  it("picking an emoji the user already used adds nothing", async () => {
    const react = vi.spyOn(getApi(), "messageReact").mockResolvedValue([]);
    const msg = await stored([reaction("🎉", [], true)]);
    renderList([msg]);
    fireEvent.click(plusChip());
    fireEvent.click(await findCell("party popper"));
    await waitFor(() => {
      expect(plusChip()).toHaveAttribute("aria-expanded", "false");
    });
    expect(react).not.toHaveBeenCalled();
  });

  it("a click outside closes the picker", async () => {
    const msg = await stored([reaction("👍", ["Ben"])]);
    renderList([msg]);
    const plus = plusChip();
    fireEvent.click(plus);
    await findCell("party popper");
    fireEvent.pointerDown(document.body);
    await waitFor(() => {
      expect(plus).toHaveAttribute("aria-expanded", "false");
    });
  });
});

describe("quick reactions row", () => {
  async function openRow(reactions: Reaction[] = []) {
    const sent = await getApi().sendChannelMessage(1, 1, "Raid moves to Thursday");
    renderList([{ ...sent, own: false, reactions }]);
    const group = screen.queryByRole("group", { name: /^Reactions:/ });
    const action = screen
      .getAllByRole("button", { name: "Add reaction" })
      .find((button) => group === null || !group.contains(button));
    fireEvent.click(action as HTMLElement);
    return { sent, row: screen.getByRole("toolbar", { name: "Quick reactions" }) };
  }

  it("moves focus with the arrow keys, wrapping around", async () => {
    const { row } = await openRow();
    const buttons = within(row).getAllByRole("button");
    expect(buttons[0]).toHaveFocus();
    fireEvent.keyDown(row, { key: "ArrowLeft" });
    expect(buttons[buttons.length - 1]).toHaveFocus();
    fireEvent.keyDown(row, { key: "ArrowRight" });
    expect(buttons[0]).toHaveFocus();
  });

  it("closes with Escape", async () => {
    const { row } = await openRow();
    fireEvent.keyDown(row, { key: "Escape" });
    expect(screen.queryByRole("toolbar", { name: "Quick reactions" })).toBeNull();
  });

  it("closes on a click outside", async () => {
    await openRow();
    fireEvent.pointerDown(document.body);
    await waitFor(() => {
      expect(screen.queryByRole("toolbar", { name: "Quick reactions" })).toBeNull();
    });
  });

  it("More switches to the full picker", async () => {
    const { row } = await openRow();
    fireEvent.click(within(row).getByRole("button", { name: "More reactions" }));
    expect(screen.queryByRole("toolbar", { name: "Quick reactions" })).toBeNull();
    expect(await findCell("party popper")).toBeInTheDocument();
  });

  it("an emoji over the limit does nothing", async () => {
    const mine = Array.from({ length: MAX_OWN_REACTIONS }, (_, i) =>
      reaction(String.fromCodePoint(0x1f680 + i), [], true),
    );
    const react = vi.spyOn(getApi(), "messageReact").mockResolvedValue([]);
    const { row } = await openRow(mine);
    const first = within(row).getAllByRole("button")[0] as HTMLElement;
    expect(first).toHaveAttribute("aria-disabled", "true");
    fireEvent.click(first);
    expect(react).not.toHaveBeenCalled();
    expect(screen.getByRole("toolbar", { name: "Quick reactions" })).toBeInTheDocument();
  });
});
