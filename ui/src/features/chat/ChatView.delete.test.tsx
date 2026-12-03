import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { subscribeAnnouncements } from "../../a11y/announcer";
import type { ChatMessage, MessageChange, MockApi } from "../../api";
import { axeViolations } from "../../test/axe";
import { connectedMock, resetAll, stubDialog } from "../channels/testUtils";
import { resetFriendsStore } from "../friends";
import { addSentMessage, applyMessageChange, resetChatStore } from "./chatStore";
import { ChatView } from "./ChatView";
import { DeleteDialogHost } from "./DeleteDialog";
import { closeDeleteDialog, requestDeleteMessage } from "./deleteDialogStore";
import { resetQuoteKeys } from "./quoteKeys";

const LOBBY = { kind: "channel", channelId: 1 } as const;
const SECRET = "Test login for the build box is alex / correct-horse-7";

async function renderChat(): Promise<MockApi> {
  const api = await connectedMock();
  resetChatStore();
  stubDialog();
  render(
    <main>
      <ChatView onDeleteMessage={requestDeleteMessage} />
      <DeleteDialogHost />
    </main>,
  );
  await screen.findByText(/No messages yet/);
  return api;
}

function field(): HTMLTextAreaElement {
  return screen.getByRole("textbox", { name: "Message #Lobby" });
}

/** An own message as the engine stored it, shown in the list. */
async function own(api: MockApi, html: string): Promise<ChatMessage> {
  const message = await api.sendChannelMessage(1, 1, html);
  act(() => {
    addSentMessage(message);
  });
  return message;
}

function rows(): HTMLElement[] {
  return within(screen.getByRole("list", { name: "Messages in #Lobby" })).getAllByRole("listitem");
}

function rowOf(text: string): HTMLElement {
  const row = rows().find((item) => item.textContent.includes(text));
  if (row === undefined) throw new Error(`no message "${text}"`);
  return row;
}

function politeAnnouncements(): { spoken: string[]; stop: () => void } {
  const spoken: string[] = [];
  const stop = subscribeAnnouncements(({ message, politeness }) => {
    if (politeness === "polite") spoken.push(message);
  });
  return { spoken, stop };
}

/** A reply as another client sends it: the quote first, then the answer. */
function replyHtml(name: string, quoted: string, answer: string): string {
  return `<blockquote><b>${name}</b>: ${quoted}</blockquote>${answer}`;
}

function change(message: ChatMessage, patch: Partial<MessageChange>): MessageChange {
  return {
    messageId: message.id,
    body: message.body,
    editedAt: null,
    deletedAt: null,
    quoteKeys: [],
    pending: null,
    reported: null,
    ...patch,
  };
}

afterEach(() => {
  closeDeleteDialog();
  resetQuoteKeys();
  resetChatStore();
  resetFriendsStore();
  resetAll();
  vi.restoreAllMocks();
});

describe("deleting an own message (spec 21, sections 5.4 and 5.5)", () => {
  it("asks first, with the message and the honest limit, focus on Cancel (AC-21.5)", async () => {
    const api = await renderChat();
    const message = await own(api, SECRET);
    const remove = vi.spyOn(api, "deleteMessage");

    fireEvent.click(screen.getByRole("button", { name: "Delete message" }));
    const dialog = screen.getByRole("alertdialog", { name: "Delete this message?" });
    expect(within(dialog).getByText(SECRET).closest("p")).toHaveTextContent(message.senderName);
    expect(dialog.querySelector("time")).toHaveAttribute("datetime", message.sentAt);
    expect(dialog).toHaveAccessibleDescription(
      "It will be removed for everyone who uses Mumcord. This cannot take the message back everywhere. People on the original Mumble client keep it, and so does anyone who has already seen it.",
    );
    expect(dialog.textContent).not.toMatch(/deleted everywhere|unsent/i);
    expect(document.activeElement).toBe(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(
      within(dialog)
        .getAllByRole("button")
        .map((button) => button.textContent),
    ).toEqual(["Cancel", "Delete"]);
    expect(await axeViolations(dialog)).toEqual([]);

    // Esc closes without deleting; writing goes on in the message field.
    fireEvent(dialog, new Event("cancel", { cancelable: true }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(remove).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(field());
    expect(screen.getByText(SECRET)).toBeInTheDocument();
  });

  it("leaves a placeholder with name and time and confirms politely (AC-21.5)", async () => {
    const api = await renderChat();
    const message = await own(api, SECRET);
    const remove = vi.spyOn(api, "deleteMessage");
    const { spoken, stop } = politeAnnouncements();

    fireEvent.click(screen.getByRole("button", { name: "Delete message" }));
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() => {
      expect(screen.queryByRole("alertdialog")).toBeNull();
    });
    // The words replies quote go along, so the engine can key them (FR-21.40).
    expect(remove).toHaveBeenCalledWith(1, message.id, SECRET);
    expect(screen.queryByText(SECRET)).toBeNull();
    const row = rowOf("Message deleted");
    // Read as "‹name›, ‹time›, message deleted".
    expect(row.textContent).toMatch(new RegExp(`${message.senderName}.*\\d.*Message deleted$`));
    expect(row.querySelector(".chat-message__deleted svg")).toHaveAttribute("aria-hidden", "true");
    expect(within(row).queryAllByRole("button", { name: /Reply|Edit|Delete/ })).toEqual([]);
    expect(spoken).toEqual(["Message deleted"]);
    await waitFor(() => {
      expect(document.activeElement).toBe(field());
    });
    // Nothing left to do with it: no menu, and R does not reply.
    expect(fireEvent.contextMenu(row)).toBe(true);
    expect(screen.queryByRole("menu")).toBeNull();
    row.focus();
    fireEvent.keyDown(row, { key: "r" });
    expect(screen.queryByText(/^Replying to/)).toBeNull();
    expect(await axeViolations(row)).toEqual([]);
    stop();
  });

  it("shows why a deletion did not work and keeps the dialog open", async () => {
    const api = await renderChat();
    await own(api, SECRET);
    api.mock.failNext("deleteMessage", "internal");
    vi.spyOn(console, "error").mockImplementation(() => undefined);

    fireEvent.click(screen.getByRole("button", { name: "Delete message" }));
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The message couldn’t be deleted. Try again.",
    );
    expect(screen.getByRole("alertdialog")).toBeInTheDocument();
    expect(
      screen.getByText(SECRET, { selector: ".chat-message__body *, .chat-message__body" }),
    ).toBeInTheDocument();
  });

  it("asks before an edit saved with empty text deletes; Cancel goes on editing (FR-21.8)", async () => {
    const api = await renderChat();
    await own(api, "to be removed");
    fireEvent.keyDown(field(), { key: "ArrowUp" });
    fireEvent.change(field(), { target: { value: "  " } });
    fireEvent.keyDown(field(), { key: "Enter" });

    const dialog = screen.getByRole("alertdialog", { name: "Delete this message?" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(screen.getByText("Editing message")).toBeInTheDocument();
    expect(document.activeElement).toBe(field());

    fireEvent.keyDown(field(), { key: "Enter" });
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() => {
      expect(rowOf("Message deleted")).toBeInTheDocument();
    });
    expect(screen.queryByText("Editing message")).toBeNull();
  });

  it("does not announce a deletion by someone else", async () => {
    const api = await renderChat();
    let theirs!: ChatMessage;
    act(() => {
      theirs = api.mock.receiveMessage(LOBBY, "oops, wrong chat", 2);
    });
    await screen.findByText("oops, wrong chat");
    const { spoken, stop } = politeAnnouncements();
    act(() => {
      api.mock.emit("messageChanged", {
        serverId: 1,
        change: change(theirs, { body: "", deletedAt: new Date().toISOString() }),
      });
    });
    expect(rowOf("Message deleted").textContent).toContain(theirs.senderName);
    expect(screen.queryByText("oops, wrong chat")).toBeNull();
    expect(spoken).toEqual([]);
    stop();
  });

  it("drops a reply in progress when its message is deleted (FR-21.38)", async () => {
    const api = await renderChat();
    await own(api, SECRET);
    fireEvent.click(screen.getByRole("button", { name: /^Reply to/ }));
    expect(screen.getByText(/^Replying to/).closest("div")).toHaveTextContent(SECRET);

    fireEvent.click(screen.getByRole("button", { name: "Delete message" }));
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() => {
      expect(rowOf("Message deleted")).toBeInTheDocument();
    });
    expect(screen.queryByText(/^Replying to/)).toBeNull();
    expect(document.body.textContent).not.toContain(SECRET);
  });
});

describe("replies to changed messages (FR-21.40, AC-21.6)", () => {
  it("says the quoted message was deleted instead of showing its words", async () => {
    const api = await renderChat();
    const message = await own(api, SECRET);
    act(() => {
      api.mock.receiveMessage(LOBBY, replyHtml(message.senderName, SECRET, "Got it, thanks."), 2);
    });
    const reply = rowOf("Got it, thanks.");
    expect(within(reply).getByRole("button", { name: /Jump to the original/ })).toHaveTextContent(
      SECRET,
    );
    const keys = vi.spyOn(api, "quoteKeys");

    fireEvent.click(screen.getByRole("button", { name: "Delete message" }));
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() => {
      expect(rowOf("Got it, thanks.").querySelector(".chat-reply")).toHaveTextContent(
        `Reply to ${message.senderName} Message deleted`,
      );
    });
    expect(document.body.textContent).not.toContain(SECRET);
    expect(within(rowOf("Got it, thanks.")).queryByRole("button", { name: /Jump/ })).toBeNull();
    // One batched question for the quotes of the conversation, asked once.
    expect(keys).toHaveBeenCalledTimes(1);
    expect(keys).toHaveBeenCalledWith(1, LOBBY, [{ name: message.senderName, snippet: SECRET }]);
  });

  it("shows the current text of an edited message and still jumps to it", async () => {
    const api = await renderChat();
    const message = await own(api, "Did anyone look into the crahs?");
    act(() => {
      api.mock.receiveMessage(
        LOBBY,
        replyHtml(message.senderName, "Did anyone look into the crahs?", "Not yet."),
        2,
      );
    });
    await screen.findByText("Not yet.");
    await act(async () => {
      applyMessageChange(
        1,
        await api.editMessage(1, message.id, "Did anyone look into the crash?", message.body),
      );
    });
    const header = await waitFor(() => {
      const button = within(rowOf("Not yet.")).getByRole("button", {
        name: /Jump to the original/,
      });
      expect(button).toHaveTextContent("Did anyone look into the crash?");
      return button;
    });
    expect(header).not.toHaveTextContent("crahs");
    fireEvent.click(header);
    expect(rowOf("(edited)")).toHaveClass("chat-message--highlight");

    // Replying to the edited message quotes what it says now.
    fireEvent.click(within(rowOf("(edited)")).getByRole("button", { name: /^Reply to/ }));
    expect(screen.getByText(/^Replying to/).closest("div")).toHaveTextContent(
      "Did anyone look into the crash?",
    );
  });

  it("asks nothing while no message has an earlier version, and stays quiet offline", async () => {
    const api = await renderChat();
    const message = await own(api, "plain");
    const keys = vi.spyOn(api, "quoteKeys");
    act(() => {
      api.mock.receiveMessage(LOBBY, replyHtml(message.senderName, "plain", "ok"), 2);
    });
    await screen.findByText("ok");
    expect(keys).not.toHaveBeenCalled();

    const errors = vi.spyOn(console, "error").mockImplementation(() => undefined);
    api.mock.failNext("quoteKeys", "notConnected");
    await act(async () => {
      applyMessageChange(1, await api.editMessage(1, message.id, "plainer", "plain"));
    });
    await waitFor(() => {
      expect(keys).toHaveBeenCalledTimes(1);
    });
    // No decoration and no noise: the reply keeps the words it carries.
    expect(rowOf("ok").querySelector(".chat-reply")).toHaveTextContent("plain");
    expect(errors).not.toHaveBeenCalled();
  });
});

describe("changes that were not sent yet (spec 21, section 5.6, AC-21.10)", () => {
  it("keeps an edit made without connection, with Retry and Discard edit", async () => {
    const api = await renderChat();
    await own(api, "Did anyone look into the crahs?");
    act(() => {
      api.mock.loseConnection();
    });
    const { spoken, stop } = politeAnnouncements();
    fireEvent.keyDown(field(), { key: "ArrowUp" });
    fireEvent.change(field(), { target: { value: "Did anyone look into the crash?" } });
    fireEvent.keyDown(field(), { key: "Enter" });

    const row = await waitFor(() => rowOf("Did anyone look into the crash?"));
    expect(row).toHaveClass("chat-message--pending");
    const line = within(row).getByRole("group", { name: "Edit not sent" });
    expect(line).toHaveTextContent(
      "Edit not sent. You are not connected. Others still see the original text.",
    );
    expect(
      within(line)
        .getAllByRole("button")
        .map((button) => button.textContent),
    ).toEqual(["Retry", "Discard edit"]);
    expect(spoken).toEqual(["Edit not sent"]);
    expect(within(row).queryByText("(edited)")).toBeNull();
    expect(await axeViolations(row)).toEqual([]);

    // Still no connection: Retry says so and nothing is lost.
    const retried = vi.spyOn(api, "messageChangeRetry");
    fireEvent.click(within(line).getByRole("button", { name: "Retry" }));
    await waitFor(() => {
      expect(screen.getByRole("group", { name: "Edit not sent" })).toBeInTheDocument();
      expect(retried).toHaveBeenCalledTimes(1);
    });
    await expect(retried.mock.results[0]?.value).rejects.toMatchObject({ code: "notConnected" });
    expect(rowOf("Did anyone look into the crash?")).toHaveClass("chat-message--pending");

    fireEvent.click(screen.getByRole("button", { name: "Discard edit" }));
    await waitFor(() => {
      expect(rowOf("Did anyone look into the crahs?")).not.toHaveClass("chat-message--pending");
    });
    expect(screen.queryByRole("group", { name: "Edit not sent" })).toBeNull();
    stop();
  });

  it("sends a waiting edit with Retry once the connection is back", async () => {
    const api = await renderChat();
    const message = await own(api, "helo");
    const { spoken, stop } = politeAnnouncements();
    act(() => {
      applyMessageChange(
        1,
        change(message, {
          body: "hello",
          pending: { kind: "edit", state: "refused", error: "permissionDenied" },
        }),
      );
    });
    // The reason of the refusal stands in for "You are not connected."
    expect(screen.getByRole("group", { name: "Edit not sent" })).toHaveTextContent(
      "Edit not sent. The server didn’t allow this change. Others still see the original text.",
    );
    const retry = vi
      .spyOn(api, "messageChangeRetry")
      .mockResolvedValue(change(message, { body: "hello", editedAt: new Date().toISOString() }));
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => {
      expect(screen.queryByRole("group", { name: "Edit not sent" })).toBeNull();
    });
    expect(retry).toHaveBeenCalledWith(1, message.id);
    expect(rowOf("hello")).not.toHaveClass("chat-message--pending");
    expect(within(rowOf("hello")).getByText("(edited)")).toBeInTheDocument();
    expect(spoken).toEqual(["Message edited"]);
    stop();
  });

  it("shows an error of Retry instead of swallowing it", async () => {
    const api = await renderChat();
    const message = await own(api, "helo");
    act(() => {
      applyMessageChange(
        1,
        change(message, {
          body: "hello",
          pending: { kind: "edit", state: "waiting", error: null },
        }),
      );
    });
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    api.mock.failNext("messageChangeRetry", "internal");
    const spoken: string[] = [];
    const stop = subscribeAnnouncements(({ message: text, politeness }) => {
      if (politeness === "assertive") spoken.push(text);
    });
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => {
      expect(screen.getByRole("group", { name: "Edit not sent" })).toHaveTextContent(
        "Edit not sent. That didn’t work. Try again.",
      );
    });
    expect(spoken).toEqual(["That didn’t work. Try again."]);
    stop();
  });

  it("shows the original again when an edit was not sent in time (FR-21.35)", async () => {
    const api = await renderChat();
    const message = await own(api, "the original");
    act(() => {
      applyMessageChange(
        1,
        change(message, { pending: { kind: "edit", state: "expired", error: null } }),
      );
    });
    const row = rowOf("the original");
    expect(row).not.toHaveClass("chat-message--pending");
    const line = within(row).getByRole("group");
    expect(line).toHaveTextContent("This edit was not sent in time. Others see the original text.");
    const discard = vi.spyOn(api, "messageChangeDiscard").mockResolvedValue(change(message, {}));
    expect(within(line).getAllByRole("button")).toHaveLength(1);
    fireEvent.click(within(line).getByRole("button", { name: "Dismiss" }));
    await waitFor(() => {
      expect(within(rowOf("the original")).queryByRole("group")).toBeNull();
    });
    expect(discard).toHaveBeenCalledWith(1, message.id);
  });

  it("keeps a deletion made without connection as a placeholder with Retry only", async () => {
    const api = await renderChat();
    await own(api, SECRET);
    act(() => {
      api.mock.loseConnection();
    });
    const { spoken, stop } = politeAnnouncements();
    fireEvent.click(screen.getByRole("button", { name: "Delete message" }));
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));

    const row = await waitFor(() => rowOf("Message deleted"));
    expect(document.body.textContent).not.toContain(SECRET);
    const line = within(row).getByRole("group", { name: "Not deleted for others yet" });
    expect(line).toHaveTextContent("Not deleted for others yet. You are not connected.");
    expect(
      within(line)
        .getAllByRole("button")
        .map((button) => button.textContent),
    ).toEqual(["Retry"]);
    expect(spoken).toEqual(["Not deleted for others yet"]);
    stop();
  });
});
