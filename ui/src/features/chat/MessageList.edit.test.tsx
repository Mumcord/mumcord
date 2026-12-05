import { fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatMessage } from "../../api";
import { applyLanguage } from "../../i18n";
import { axeViolations } from "../../test/axe";
import { resetAll } from "../channels/testUtils";
import { MessageList, type MessageListProps } from "./MessageList";
import { ownActionsOf } from "./ownActions";

const NOW = new Date(2026, 5, 15, 12, 0, 0);

function message(
  id: string,
  sender: string,
  minutesAgo: number,
  body: string,
  patch: Partial<ChatMessage> = {},
): ChatMessage {
  return {
    id,
    conversation: { kind: "channel", channelId: 1 },
    senderName: sender,
    senderCertHash: `${sender}-hash`,
    senderSession: null,
    own: sender === "Alex",
    sentAt: new Date(NOW.getTime() - minutesAgo * 60_000).toISOString(),
    body,
    dismissedPreviews: [],
    syncedFrom: null,
    passedOn: false,
    editedAt: null,
    deletedAt: null,
    quoteKeys: [],
    pending: null,
    reported: null,
    reactions: [],
    file: null,
    ...patch,
  };
}

const PRIYA = message("1", "Priya", 30, "Anyone tried the Windows build?");
const ALEX = message("2", "Alex", 20, "Did anyone look into the crahs?");
const FOREIGN = message("3", "Alex", 10, "<u>from another program</u>");
const OLD = message("4", "Alex", 25 * 60, "yesterday's news");

function renderList(messages: ChatMessage[], props: Partial<MessageListProps> = {}) {
  const onEdit = vi.fn();
  const onDelete = vi.fn();
  const view = render(
    <main>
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
        ownActions={(m) => ownActionsOf(m, { selfSession: 7, allowHtml: true, now: NOW.getTime() })}
        onEdit={onEdit}
        onDelete={onDelete}
        {...props}
      />
    </main>,
  );
  const rows = screen.getAllByRole("listitem");
  return { ...view, rows, onEdit, onDelete };
}

function row(rows: HTMLElement[], index: number): HTMLElement {
  const found = rows[index];
  if (!found) throw new Error(`no row ${String(index)}`);
  return found;
}

beforeAll(async () => {
  await applyLanguage("en");
});

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(NOW);
});

afterEach(() => {
  vi.useRealTimers();
  resetAll();
});

describe("actions on own messages (spec 21, AC-21.1)", () => {
  it("shows Reply, Edit and Delete in that order on an own message, Reply only on others", () => {
    const { rows, onEdit, onDelete } = renderList([PRIYA, ALEX]);
    const own = within(row(rows, 1)).getAllByRole("button");
    expect(own.map((button) => button.getAttribute("aria-label"))).toEqual([
      "Reply to Alex",
      "Edit message",
      "Delete message",
    ]);
    expect(own[1]).toHaveAttribute("data-tooltip", "Edit");
    expect(own[2]).toHaveAttribute("data-tooltip", "Delete");
    const others = within(row(rows, 0)).getAllByRole("button");
    expect(others.map((button) => button.getAttribute("aria-label"))).toEqual(["Reply to Priya"]);

    fireEvent.click(within(row(rows, 1)).getByRole("button", { name: "Edit message" }));
    expect(onEdit).toHaveBeenCalledWith(ALEX);
    fireEvent.click(within(row(rows, 1)).getByRole("button", { name: "Delete message" }));
    expect(onDelete).toHaveBeenCalledWith(ALEX);
  });

  it("makes Edit and Delete Tab stops of the focused message, after the message itself", () => {
    const { rows } = renderList([ALEX, PRIYA, message("5", "Alex", 0, "just now")]);
    const stops = (item: HTMLElement) =>
      [item, ...within(item).getAllByRole("button")]
        .filter((element) => element.tabIndex === 0)
        .map((element) => element.getAttribute("aria-label") ?? element.tagName);
    // The newest message is the list's Tab stop; its buttons follow it in the Tab order.
    expect(stops(row(rows, 2))).toEqual(["LI", "Reply to Alex", "Edit message", "Delete message"]);
    expect(stops(row(rows, 0))).toEqual([]);
    // Arrow keys move the focus to another message, whose buttons become the Tab stops.
    row(rows, 2).focus();
    fireEvent.keyDown(row(rows, 2), { key: "Home" });
    expect(document.activeElement).toBe(row(rows, 0));
    expect(stops(row(rows, 0))).toEqual(["LI", "Reply to Alex", "Edit message", "Delete message"]);
    expect(stops(row(rows, 2))).toEqual([]);
  });

  it("shows the Up arrow chip only in the Edit tooltip of the message it edits", () => {
    const earlier = message("0", "Alex", 40, "earlier");
    const { rows } = renderList([earlier, PRIYA, ALEX], { editShortcutId: ALEX.id });
    expect(within(row(rows, 2)).getByRole("button", { name: "Edit message" })).toHaveAttribute(
      "data-tooltip-shortcut",
      "↑",
    );
    expect(within(row(rows, 0)).getByRole("button", { name: "Edit message" })).not.toHaveAttribute(
      "data-tooltip-shortcut",
    );
  });

  it("has no Edit after 24 hours and a disabled one with the reason for foreign HTML", () => {
    const { rows, onEdit } = renderList([OLD, FOREIGN]);
    expect(within(row(rows, 0)).queryByRole("button", { name: "Edit message" })).toBeNull();
    expect(within(row(rows, 0)).getByRole("button", { name: "Delete message" })).toBeVisible();
    const disabled = within(row(rows, 1)).getByRole("button", { name: "Edit message" });
    expect(disabled).toHaveAttribute("aria-disabled", "true");
    expect(disabled).toHaveAttribute("data-tooltip", "This message cannot be edited.");
    expect(disabled).not.toHaveAttribute("data-tooltip-shortcut");
    fireEvent.click(disabled);
    expect(onEdit).not.toHaveBeenCalled();
  });

  it("offers Delete only when someone handles it, and Edit only with a handler", () => {
    const { rows } = renderList([ALEX], { onDelete: undefined, onEdit: undefined });
    expect(
      within(row(rows, 0))
        .getAllByRole("button")
        .map((b) => b.getAttribute("aria-label")),
    ).toEqual(["Reply to Alex"]);
  });

  it("adds Edit message and Delete message to the context menu below Reply", () => {
    const { rows, onEdit, onDelete } = renderList([PRIYA, ALEX]);
    fireEvent.contextMenu(row(rows, 1));
    const menu = screen.getByRole("menu", { name: "Message from Alex" });
    expect(
      within(menu)
        .getAllByRole("menuitem")
        .map((item) => item.textContent),
    ).toEqual(["Reply", "Edit message", "Delete message"]);
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Edit message" }));
    expect(onEdit).toHaveBeenCalledWith(ALEX);

    fireEvent.contextMenu(row(rows, 1));
    fireEvent.click(screen.getByRole("menuitem", { name: "Delete message" }));
    expect(onDelete).toHaveBeenCalledWith(ALEX);

    fireEvent.contextMenu(row(rows, 0));
    expect(
      within(screen.getByRole("menu"))
        .getAllByRole("menuitem")
        .map((item) => item.textContent),
    ).toEqual(["Reply"]);
  });

  it("disables Edit message in the context menu with the reason", () => {
    const { rows, onEdit } = renderList([FOREIGN]);
    fireEvent.contextMenu(row(rows, 0));
    const item = screen.getByRole("menuitem", { name: "Edit message" });
    expect(item).toHaveAttribute("aria-disabled", "true");
    expect(item).toHaveAccessibleDescription("This message cannot be edited.");
    fireEvent.click(item);
    expect(onEdit).not.toHaveBeenCalled();
  });

  it("highlights the message being edited", () => {
    const { rows } = renderList([PRIYA, ALEX], { editingId: ALEX.id });
    expect(row(rows, 1)).toHaveClass("chat-message--editing");
    expect(row(rows, 0)).not.toHaveClass("chat-message--editing");
  });
});

describe("edited marker (spec 21, section 5.3)", () => {
  const editedAt = new Date(NOW.getTime() - 5 * 60_000).toISOString();

  it("follows the time in the header and tells when in its tooltip", async () => {
    const { rows, container } = renderList([
      message("1", "Priya", 30, "I can test tonight.", { editedAt }),
    ]);
    const marker = within(row(rows, 0)).getByText("(edited)");
    expect(marker.previousElementSibling?.tagName).toBe("TIME");
    expect(marker).toHaveAttribute("data-tooltip", "Edited today at 11:55 AM");
    expect(marker).not.toHaveAttribute("data-tooltip-detail");
    // Reachable by keyboard once its message is the active one.
    expect(marker).toHaveAttribute("tabindex", "0");
    expect(await axeViolations(container)).toEqual([]);
  });

  it("tells the author what people on Mumble see", () => {
    const { rows } = renderList([message("2", "Alex", 20, "the crash", { editedAt })]);
    expect(within(row(rows, 0)).getByText("(edited)")).toHaveAttribute(
      "data-tooltip-detail",
      "People on the original Mumble client still see the first version.",
    );
  });

  it("sits at the end of the text in a grouped message without a header", () => {
    const { rows } = renderList([
      message("1", "Priya", 30, "first"),
      message("2", "Priya", 29, "second", { editedAt }),
    ]);
    const marker = within(row(rows, 1)).getByText("(edited)");
    expect(marker.previousElementSibling).toHaveClass("chat-message__body");
    expect(within(row(rows, 0)).queryByText("(edited)")).toBeNull();
  });

  it("words older edits like the day separators and other timestamps", () => {
    const yesterday = new Date(NOW.getTime() - 24 * 60 * 60_000).toISOString();
    const older = new Date(2026, 5, 1, 9, 30).toISOString();
    const { rows } = renderList([
      message("1", "Priya", 3 * 24 * 60, "a", { editedAt: yesterday }),
      message("2", "Jonas", 20 * 24 * 60, "b", { editedAt: older }),
    ]);
    expect(within(row(rows, 0)).getByText("(edited)")).toHaveAttribute(
      "data-tooltip",
      "Edited yesterday at 12:00 PM",
    );
    expect(within(row(rows, 1)).getByText("(edited)")).toHaveAttribute(
      "data-tooltip",
      "Edited Monday, June 1, 2026 at 9:30 AM",
    );
  });

  it("shows no marker on a deleted message", () => {
    const deletedAt = new Date(NOW).toISOString();
    renderList([message("1", "Priya", 30, "", { editedAt, deletedAt })]);
    expect(screen.queryByText("(edited)")).toBeNull();
  });
});

describe("changes passed on by someone else's history (spec 21, FR-21.19, FR-21.20)", () => {
  const deletedAt = new Date(NOW.getTime() - 60_000).toISOString();

  it("marks an edit known only second-hand and says the original stays until the author is on", async () => {
    const { rows, container } = renderList([
      message("1", "Priya", 30, "Raid at eight.", {
        reported: { kind: "edit", by: "Jonas" },
      }),
    ]);
    const marker = within(row(rows, 0)).getByText("(edited)");
    expect(marker).toHaveAttribute(
      "data-tooltip",
      "Priya edited this message while you were away. You see the original until Priya’s Mumcord is online with you.",
    );
    expect(marker).not.toHaveAttribute("data-tooltip-detail");
    // The text received first-hand stays.
    expect(within(row(rows, 0)).getByText("Raid at eight.")).toBeInTheDocument();
    expect(await axeViolations(container)).toEqual([]);
  });

  it("hides a message reported deleted behind the placeholder that names who reported it", async () => {
    const { rows, container } = renderList([
      message("1", "Priya", 30, "", { deletedAt, reported: { kind: "deletion", by: "Jonas" } }),
    ]);
    const placeholder = within(row(rows, 0)).getByText("Message deleted");
    expect(placeholder).toHaveAttribute(
      "data-tooltip",
      "Reported as deleted by Jonas’s history. Priya’s Mumcord has not confirmed it yet.",
    );
    expect(placeholder).toHaveAttribute("tabindex");
    expect(await axeViolations(container)).toEqual([]);
  });

  it("offers Show message only on a message hidden on a passed-on deletion", () => {
    const { rows } = renderList([
      message("1", "Priya", 30, "", { deletedAt, reported: { kind: "deletion", by: "Jonas" } }),
      message("2", "Jonas", 20, "", { deletedAt }),
    ]);
    fireEvent.contextMenu(row(rows, 0));
    expect(
      within(screen.getByRole("menu"))
        .getAllByRole("menuitem")
        .map((item) => item.textContent),
    ).toEqual(["Show message"]);
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    fireEvent.contextMenu(row(rows, 1));
    expect(screen.queryByRole("menuitem", { name: "Show message" })).toBeNull();
    // A deletion its author made has no tooltip about a report.
    expect(within(row(rows, 1)).getByText("Message deleted")).not.toHaveAttribute("data-tooltip");
  });
});
