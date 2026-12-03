import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { subscribeAnnouncements } from "../../a11y/announcer";
import { EngineError, type ChatMessage, type MockApi } from "../../api";
import { axeViolations } from "../../test/axe";
import { connectedMock, resetAll, stubDialog } from "../channels/testUtils";
import { resetFriendsStore } from "../friends";
import { addSentMessage, resetChatStore } from "./chatStore";
import { ChatView } from "./ChatView";

const LOBBY = { kind: "channel", channelId: 1 } as const;
const IMG = '<img src="data:image/png;base64,iVBORw0KGgo=">';

async function renderChat(onDeleteMessage?: (message: ChatMessage) => void): Promise<MockApi> {
  const api = await connectedMock();
  resetChatStore();
  stubDialog();
  render(
    <main>
      <ChatView onDeleteMessage={onDeleteMessage} />
    </main>,
  );
  await screen.findByText(/No messages yet/);
  return api;
}

function field(): HTMLTextAreaElement {
  return screen.getByRole("textbox", { name: "Message #Lobby" });
}

function type(text: string): void {
  fireEvent.change(field(), { target: { value: text } });
}

/** An own message as the engine stored it, shown in the list. */
async function own(api: MockApi, html: string): Promise<ChatMessage> {
  const message = await api.sendChannelMessage(1, 1, html);
  act(() => {
    addSentMessage(message);
  });
  return message;
}

function rowOf(text: string): HTMLElement {
  const list = screen.getByRole("list", { name: "Messages in #Lobby" });
  const row = within(list).getByText(text).closest("li");
  if (row === null) throw new Error(`no message "${text}"`);
  return row;
}

function replyStrip(): HTMLElement | null {
  return screen.queryByText(/^Replying to/);
}

function strip(): HTMLElement | null {
  return screen.queryByText("Editing message")?.closest("div") ?? null;
}

afterEach(() => {
  resetChatStore();
  resetFriendsStore();
  resetAll();
  vi.restoreAllMocks();
});

describe("editing an own message (spec 21, section 5.2)", () => {
  it("loads the last own message with the Up arrow in the empty field (AC-21.3)", async () => {
    const api = await renderChat();
    await own(api, "an older one");
    await own(api, "Did anyone look into the crahs?");
    act(() => {
      api.mock.receiveMessage(LOBBY, "Not yet.", 2);
    });
    await screen.findByText("Not yet.");

    expect(fireEvent.keyDown(field(), { key: "ArrowUp" })).toBe(false);
    expect(field()).toHaveValue("Did anyone look into the crahs?");
    expect(document.activeElement).toBe(field());
    expect(field().selectionStart).toBe(field().value.length);
    expect(strip()).toHaveTextContent("Editing message: Did anyone look into the crahs?");
    expect(rowOf("Did anyone look into the crahs?")).toHaveClass("chat-message--editing");
    expect(screen.getByRole("button", { name: "Save changes" })).toHaveTextContent("Save");
    expect(screen.getAllByRole("button", { name: "Cancel editing" })).toHaveLength(2);
    expect(screen.queryByRole("button", { name: "Send" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Add image" })).toBeNull();
    expect(field()).toHaveAccessibleDescription(
      "Press Enter to save, Shift+Enter for a new line and Escape to cancel.",
    );
    expect(document.querySelector(".chat-composer__keys")).toHaveTextContent(
      "Esc to cancel · Enter to save",
    );
    expect(document.querySelectorAll(".chat-composer__keys kbd")).toHaveLength(2);
    expect(await axeViolations(document.body)).toEqual([]);

    fireEvent.keyDown(field(), { key: "Escape" });
    expect(field()).toHaveValue("");
    expect(strip()).toBeNull();
    expect(screen.getByRole("button", { name: "Send" })).toBeInTheDocument();
    expect(document.querySelector(".chat-message--editing")).toBeNull();
  });

  it("leaves the Up arrow alone while there is text or nothing to edit", async () => {
    const api = await renderChat();
    expect(fireEvent.keyDown(field(), { key: "ArrowUp" })).toBe(true);
    expect(strip()).toBeNull();
    await own(api, "mine");
    type("draft");
    expect(fireEvent.keyDown(field(), { key: "ArrowUp" })).toBe(true);
    expect(field()).toHaveValue("draft");
    type("");
    expect(fireEvent.keyDown(field(), { key: "ArrowUp", shiftKey: true })).toBe(true);
    expect(strip()).toBeNull();
  });

  it("skips messages that cannot be edited with the Up arrow (AC-21.8)", async () => {
    const api = await renderChat();
    await own(api, "editable text");
    await own(api, IMG);
    await own(api, "<u>from another program</u>");
    fireEvent.keyDown(field(), { key: "ArrowUp" });
    expect(field()).toHaveValue("editable text");
    // The key is shown in the Edit tooltip of exactly that message.
    expect(
      within(rowOf("editable text")).getByRole("button", { name: "Edit message" }),
    ).toHaveAttribute("data-tooltip-shortcut", "↑");
    expect(
      within(rowOf("from another program")).getByRole("button", { name: "Edit message" }),
    ).not.toHaveAttribute("data-tooltip-shortcut");
  });

  it("puts typed text aside and brings it back on Cancel", async () => {
    const api = await renderChat();
    await own(api, "first");
    await own(api, "second");
    type("a draft");
    fireEvent.click(within(rowOf("first")).getByRole("button", { name: "Edit message" }));
    expect(field()).toHaveValue("first");
    // Moving on to another message keeps the same draft aside.
    fireEvent.click(within(rowOf("second")).getByRole("button", { name: "Edit message" }));
    expect(field()).toHaveValue("second");
    type("second, changed");
    const cancel = screen.getAllByRole("button", { name: "Cancel editing" }).at(-1);
    if (cancel) fireEvent.click(cancel);
    expect(field()).toHaveValue("a draft");
    expect(document.activeElement).toBe(field());
    expect(strip()).toBeNull();
  });

  it("ends a reply when editing starts, and editing when a reply starts", async () => {
    const api = await renderChat();
    await own(api, "mine");
    act(() => {
      api.mock.receiveMessage(LOBBY, "theirs", 2);
    });
    await screen.findByText("theirs");
    fireEvent.click(within(rowOf("theirs")).getByRole("button", { name: /^Reply to/ }));
    expect(replyStrip()).not.toBeNull();
    fireEvent.keyDown(field(), { key: "ArrowUp" });
    expect(replyStrip()).toBeNull();
    expect(field()).toHaveValue("mine");

    fireEvent.click(within(rowOf("theirs")).getByRole("button", { name: /^Reply to/ }));
    expect(strip()).toBeNull();
    expect(replyStrip()).not.toBeNull();
    expect(field()).toHaveValue("");
  });

  it("saves with Enter, shows the marker and confirms politely (AC-21.2)", async () => {
    const api = await renderChat();
    const message = await own(api, "the crahs");
    const edit = vi.spyOn(api, "editMessage");
    const spoken: string[] = [];
    const stop = subscribeAnnouncements(({ message: text, politeness }) => {
      if (politeness === "polite") spoken.push(text);
    });
    type("for later");
    fireEvent.click(screen.getByRole("button", { name: "Edit message" }));
    type("the **crash**");
    // Shift+Enter is a new line, never a save.
    fireEvent.keyDown(field(), { key: "Enter", shiftKey: true });
    expect(edit).not.toHaveBeenCalled();
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(edit).toHaveBeenCalledWith(1, message.id, "the <strong>crash</strong>", "the crahs");
    await waitFor(() => {
      expect(strip()).toBeNull();
    });
    stop();
    const row = rowOf("(edited)");
    expect(row).toHaveTextContent("the crash");
    expect(within(row).getByText("(edited)")).toHaveAttribute(
      "data-tooltip-detail",
      "People on the original Mumble client still see the first version.",
    );
    expect(field()).toHaveValue("for later");
    expect(spoken).toEqual(["Message edited"]);
  });

  it("saves with the Save button, once", async () => {
    const api = await renderChat();
    await own(api, "helo");
    const edit = vi.spyOn(api, "editMessage");
    fireEvent.keyDown(field(), { key: "ArrowUp" });
    type("hello");
    const save = screen.getByRole("button", { name: "Save changes" });
    fireEvent.click(save);
    fireEvent.click(save);
    await waitFor(() => {
      expect(strip()).toBeNull();
    });
    expect(edit).toHaveBeenCalledTimes(1);
  });

  it("ends silently when nothing changed: nothing is sent, no marker (AC-21.4)", async () => {
    const api = await renderChat();
    await own(api, "all <strong>good</strong>");
    const edit = vi.spyOn(api, "editMessage");
    fireEvent.keyDown(field(), { key: "ArrowUp" });
    expect(field()).toHaveValue("all **good**");
    type("all **good**  ");
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(strip()).toBeNull();
    expect(edit).not.toHaveBeenCalled();
    expect(screen.queryByText("(edited)")).toBeNull();
  });

  it("asks to delete when the text is emptied, and stays in editing (AC-21.4)", async () => {
    const onDelete = vi.fn();
    const api = await renderChat(onDelete);
    const message = await own(api, "oops");
    const edit = vi.spyOn(api, "editMessage");
    const remove = vi.spyOn(api, "deleteMessage");
    fireEvent.keyDown(field(), { key: "ArrowUp" });
    type("  ");
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(onDelete).toHaveBeenCalledTimes(1);
    expect(onDelete).toHaveBeenCalledWith(expect.objectContaining({ id: message.id }));
    // Nothing is deleted or sent by this alone; cancelling the question is back in editing.
    expect(edit).not.toHaveBeenCalled();
    expect(remove).not.toHaveBeenCalled();
    expect(strip()).not.toBeNull();
  });

  it("cannot save empty text while nobody handles the deletion", async () => {
    const api = await renderChat();
    await own(api, "oops");
    const edit = vi.spyOn(api, "editMessage");
    fireEvent.keyDown(field(), { key: "ArrowUp" });
    expect(screen.getByRole("button", { name: "Save changes" })).not.toHaveAttribute(
      "aria-disabled",
    );
    type("");
    expect(screen.getByRole("button", { name: "Save changes" })).toHaveAttribute(
      "aria-disabled",
      "true",
    );
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(edit).not.toHaveBeenCalled();
    expect(strip()).not.toBeNull();
    expect(screen.queryByRole("button", { name: "Delete message" })).toBeNull();
  });

  it("keeps the picture and saves without a caption when the text is emptied (AC-21.9)", async () => {
    const api = await renderChat();
    const message = await own(api, `a caption<br>${IMG}`);
    const edit = vi.spyOn(api, "editMessage");
    fireEvent.keyDown(field(), { key: "ArrowUp" });
    expect(field()).toHaveValue("a caption");
    type("a better caption");
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(edit).toHaveBeenLastCalledWith(1, message.id, `a better caption<br>${IMG}`, "a caption");
    await waitFor(() => {
      expect(strip()).toBeNull();
    });
    fireEvent.keyDown(field(), { key: "ArrowUp" });
    type("");
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(edit).toHaveBeenLastCalledWith(1, message.id, `<br>${IMG}`, "a better caption");
  });

  it("keeps the quote of a reply and loads only the typed part (FR-21.7)", async () => {
    const api = await renderChat();
    const quote = "<blockquote><b>Priya</b>: Anyone tried it?</blockquote>";
    const message = await own(api, `${quote}not yte`);
    const edit = vi.spyOn(api, "editMessage");
    fireEvent.keyDown(field(), { key: "ArrowUp" });
    expect(field()).toHaveValue("not yte");
    expect(strip()).toHaveTextContent("Editing message: not yte");
    type("not yet");
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(edit).toHaveBeenCalledWith(1, message.id, `${quote}not yet`, "not yte");
  });

  it("ends editing and brings the draft back when the message is deleted meanwhile", async () => {
    const api = await renderChat();
    const message = await own(api, "going away");
    type("my draft");
    fireEvent.click(screen.getByRole("button", { name: "Edit message" }));
    type("going away soon");
    await act(async () => {
      await api.deleteMessage(1, message.id, null);
    });
    expect(strip()).toBeNull();
    expect(field()).toHaveValue("my draft");
  });

  it("shows why an edit was refused and stays in editing", async () => {
    const api = await renderChat();
    await own(api, "helo");
    vi.spyOn(api, "editMessage").mockRejectedValue(new EngineError("notConnected", ""));
    fireEvent.keyDown(field(), { key: "ArrowUp" });
    type("hello");
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(await screen.findByRole("alert")).toHaveTextContent(/not connected/i);
    expect(strip()).not.toBeNull();
    expect(field()).toHaveValue("hello");
  });

  it("refuses an edit that is longer than the server allows before sending it", async () => {
    const api = await renderChat();
    await own(api, "short");
    const edit = vi.spyOn(api, "editMessage");
    fireEvent.keyDown(field(), { key: "ArrowUp" });
    type("x".repeat(6000));
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(await screen.findByRole("alert")).toHaveTextContent(/too long/i);
    expect(edit).not.toHaveBeenCalled();
  });

  it("does not run a slash command from the text of an edited message", async () => {
    const api = await renderChat();
    const message = await own(api, "see below");
    const edit = vi.spyOn(api, "editMessage");
    fireEvent.keyDown(field(), { key: "ArrowUp" });
    type("/me waves");
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(edit).toHaveBeenCalledWith(1, message.id, "/me waves", "see below");
  });
});
