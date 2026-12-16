import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChatMessage, Conversation, EventNotify, MockApi } from "../../api";
import { axeViolations } from "../../test/axe";
import { getSelectedConversation, selectConversation, shownServerId } from "../channels";
import { connectedMock, resetAll } from "../channels/testUtils";
import { resetChatStore } from "../chat/chatStore";
import { usePendingReveal } from "../chat/reveal";
import { toggleGroupMentionsMuted } from "../servers/store";
import { messageItemId } from "./centreModel";
import { getCentreState } from "./centreStore";
import { MAX_PREVIEW, plainPreview } from "./preview";
import { TOAST_MS } from "./Toasts";
import { NotificationsHost, resetCentre, resetNotifications } from ".";

const LOBBY: Conversation = { kind: "channel", channelId: 1 };
const RAID: Conversation = { kind: "channel", channelId: 2 };
const AFK: Conversation = { kind: "channel", channelId: 3 };
const ANNA = 2;
let api: MockApi;

async function setup(
  options: { message?: EventNotify; overlayOpen?: boolean; muted?: boolean } = {},
) {
  resetNotifications();
  api = await connectedMock();
  resetChatStore();
  if (options.muted) await api.serverSetNotificationsMuted(1, true);
  // Messages notify with the toast in front and a system notification in the background.
  const settings = await api.settingsGet();
  await api.settingsUpdate({
    ...settings,
    events: { ...settings.events, message: options.message ?? { with: "both", system: true } },
  });
  const onOpenChat = vi.fn();
  const view = render(
    <>
      <main id="chat" tabIndex={-1}>
        <textarea aria-label="Message" />
      </main>
      <NotificationsHost overlayOpen={options.overlayOpen ?? false} onOpenChat={onOpenChat} />
    </>,
  );
  await waitFor(() => {
    expect(getSelectedConversation()).toEqual(LOBBY);
  });
  return { view, onOpenChat };
}

function receive(conversation: Conversation, body: string, session = ANNA) {
  act(() => {
    api.mock.receiveMessage(conversation, body, session);
  });
}

function toastRegion() {
  return screen.getByRole("region", { name: "Notifications" });
}

afterEach(() => {
  vi.useRealTimers();
  resetNotifications();
  resetCentre();
  resetAll();
});

describe("message toasts", () => {
  it("shows channel, sender and a plain preview for another chat, without axe violations", async () => {
    const { view } = await setup();
    receive(RAID, '<p><b>Raid</b> at <img src="x.png" alt="pic"> eight</p><script>x</script>');
    const toast = await within(toastRegion()).findByRole("button", { name: /#Raid/ });
    expect(toast).toHaveTextContent("#RaidAnna: Raid at eight x");
    expect(toastRegion().querySelector("img, b, script")).toBeNull();
    expect(within(toastRegion()).getByRole("status")).toHaveAttribute("aria-live", "polite");
    expect(await axeViolations(view.container)).toEqual([]);
  });

  it("stays silent for a muted server and is quiet", async () => {
    await setup({ muted: true });
    await act(() => Promise.resolve());
    receive(RAID, "muted");
    await act(() => Promise.resolve());
    expect(within(toastRegion()).queryByRole("button")).toBeNull();
  });

  it("stays silent for the chat on screen and for own messages", async () => {
    await setup();
    receive(LOBBY, "visible already");
    await act(async () => {
      await api.sendChannelMessage(1, 2, "mine @zoe");
    });
    await act(() => Promise.resolve());
    expect(within(toastRegion()).queryByRole("button")).toBeNull();
    expect(api.mock.messageSounds()).toEqual(["message"]);
  });

  it("notifies for the selected chat while settings cover it", async () => {
    await setup({ overlayOpen: true });
    receive(LOBBY, "hidden behind settings");
    expect(await within(toastRegion()).findByRole("button", { name: /#Lobby/ })).toBeVisible();
  });

  it("groups a burst per channel and keeps at most three toasts", async () => {
    await setup();
    receive(RAID, "one");
    receive(RAID, "two");
    receive(RAID, "three");
    expect(
      await within(toastRegion()).findByRole("button", { name: /3 new messages in #Raid/ }),
    ).toHaveTextContent("Anna: three");
    receive(AFK, "afk");
    receive({ kind: "privateSession", session: 3 }, "psst", 3);
    receive({ kind: "private", certHash: "annahash" }, "hi", ANNA);
    await waitFor(() => {
      expect(within(toastRegion()).getAllByRole("button", { name: /^(?!Dismiss)/ })).toHaveLength(
        3,
      );
    });
    expect(within(toastRegion()).queryByRole("button", { name: /#Raid/ })).toBeNull();
    expect(within(toastRegion()).getByRole("button", { name: /Ben/ })).toHaveTextContent("psst");
  });

  it("opens and focuses the chat on click and forgets the count", async () => {
    const { onOpenChat } = await setup();
    receive(RAID, "one");
    receive(RAID, "two");
    fireEvent.click(await within(toastRegion()).findByRole("button", { name: /#Raid/ }));
    expect(onOpenChat).toHaveBeenCalled();
    expect(getSelectedConversation()).toEqual(RAID);
    await waitFor(() => {
      expect(screen.getByRole("textbox", { name: "Message" })).toHaveFocus();
    });
    expect(within(toastRegion()).queryByRole("button")).toBeNull();
    act(() => {
      selectConversation(LOBBY);
    });
    receive(RAID, "three");
    expect(await within(toastRegion()).findByRole("button", { name: /#Raid/ })).toHaveTextContent(
      "Anna: three",
    );
  });

  it("opens the chat when a desktop notification is clicked", async () => {
    await setup();
    act(() => {
      api.mock.emit("notificationActivated", {
        serverId: shownServerId(),
        conversation: RAID,
        messageId: null,
      });
    });
    expect(getSelectedConversation()).toEqual(RAID);
  });

  // Issue #1006: the click scrolls to and highlights the announced message (the message list
  // answers the reveal request), in the chat it was written in.
  it("opens the clicked notification's message in its chat", async () => {
    await setup();
    let pending: string | null = null;
    function RevealProbe() {
      pending = usePendingReveal();
      return null;
    }
    render(<RevealProbe />);
    act(() => {
      api.mock.emit("notificationActivated", {
        serverId: shownServerId(),
        conversation: RAID,
        messageId: "m-raid-1",
      });
    });
    expect(getSelectedConversation()).toEqual(RAID);
    expect(pending).toBe("m-raid-1");
  });

  it("leaves the chat as it is when the clicked notification's channel is gone", async () => {
    await setup();
    act(() => {
      api.mock.emit("notificationActivated", {
        serverId: shownServerId(),
        conversation: { kind: "channel", channelId: 999 },
        messageId: "m-gone",
      });
    });
    expect(getSelectedConversation()).toEqual(LOBBY);
  });

  it("closes with the button and disappears after a while unless hovered", async () => {
    await setup();
    receive(RAID, "one");
    const close = await within(toastRegion()).findByRole("button", {
      name: "Dismiss notification",
    });
    fireEvent.click(close);
    expect(within(toastRegion()).queryByRole("button")).toBeNull();

    vi.useFakeTimers();
    receive(AFK, "afk");
    await act(() => vi.advanceTimersByTimeAsync(0));
    fireEvent.mouseEnter(toastRegion());
    await act(() => vi.advanceTimersByTimeAsync(TOAST_MS * 2));
    expect(within(toastRegion()).getByRole("button", { name: /#AFK/ })).toBeInTheDocument();
    fireEvent.mouseLeave(toastRegion());
    await act(() => vi.advanceTimersByTimeAsync(TOAST_MS));
    expect(within(toastRegion()).queryByRole("button")).toBeNull();
  });
});

describe("a deleted message (spec 21, FR-21.38, FR-21.41)", () => {
  function deleteMessage(message: ChatMessage) {
    act(() => {
      api.mock.emit("messageChanged", {
        serverId: 1,
        change: {
          messageId: message.id,
          body: "",
          editedAt: null,
          deletedAt: new Date().toISOString(),
          quoteKeys: [],
          pending: null,
          reported: null,
        },
      });
    });
  }

  it("takes its toast away and no longer counts", async () => {
    await setup();
    let first!: ChatMessage;
    let second!: ChatMessage;
    act(() => {
      first = api.mock.receiveMessage(RAID, "one", ANNA);
      second = api.mock.receiveMessage(RAID, "the password is hunter2", ANNA);
    });
    expect(
      await within(toastRegion()).findByRole("button", { name: /2 new messages in #Raid/ }),
    ).toHaveTextContent("Anna: the password is hunter2");

    // An edit changes nothing here: it never notifies (FR-21.41).
    act(() => {
      api.mock.emit("messageChanged", {
        serverId: 1,
        change: {
          messageId: first.id,
          body: "one!",
          editedAt: new Date().toISOString(),
          deletedAt: null,
          quoteKeys: [],
          pending: null,
          reported: null,
        },
      });
    });
    expect(within(toastRegion()).getByRole("button", { name: /2 new messages/ })).toBeVisible();

    deleteMessage(second);
    expect(toastRegion().textContent).not.toContain("hunter2");
    expect(within(toastRegion()).queryByRole("button")).toBeNull();
    receive(RAID, "three");
    // Two unseen messages are left: the first and this one.
    expect(
      await within(toastRegion()).findByRole("button", { name: /2 new messages in #Raid/ }),
    ).toHaveTextContent("Anna: three");
  });

  it("withdraws the system notification that shows it, not one that shows a later message", async () => {
    await setup();
    api.mock.setWindowFocused(false);
    const dismiss = vi.spyOn(api, "notificationDismiss");
    let first!: ChatMessage;
    let second!: ChatMessage;
    act(() => {
      first = api.mock.receiveMessage(RAID, "one", ANNA);
      second = api.mock.receiveMessage(RAID, "two", ANNA);
    });
    await waitFor(() => {
      expect(api.mock.desktopNotices()).toHaveLength(2);
    });
    dismiss.mockClear();
    deleteMessage(first);
    expect(dismiss).not.toHaveBeenCalled();
    deleteMessage(second);
    expect(dismiss).toHaveBeenCalledWith(1, RAID);
  });

  it("shows nothing for a message deleted while its notification was being decided", async () => {
    await setup();
    let message!: ChatMessage;
    act(() => {
      message = api.mock.receiveMessage(RAID, "gone at once", ANNA);
      api.mock.emit("messageChanged", {
        serverId: 1,
        change: {
          messageId: message.id,
          body: "",
          editedAt: null,
          deletedAt: new Date().toISOString(),
          quoteKeys: [],
          pending: null,
          reported: null,
        },
      });
    });
    receive(AFK, "later");
    await within(toastRegion()).findByRole("button", { name: /#AFK/ });
    expect(toastRegion().textContent).not.toContain("gone at once");
  });

  it("removes its entry from the notification centre and its mention mark", async () => {
    await setup();
    let mention!: ChatMessage;
    act(() => {
      mention = api.mock.receiveMessage(AFK, "@Zoe lunch?", ANNA);
    });
    await within(toastRegion()).findByRole("button", { name: /#AFK/ });
    expect(getCentreState().items.map((item) => item.id)).toEqual([messageItemId(mention.id)]);
    deleteMessage(mention);
    expect(getCentreState().items).toEqual([]);
    expect(within(toastRegion()).queryByRole("button")).toBeNull();
  });
});

describe("notification setting", () => {
  it("off shows nothing", async () => {
    await setup({ message: { with: "off", system: true } });
    receive(RAID, "quiet");
    await act(() => Promise.resolve());
    expect(within(toastRegion()).queryByRole("button")).toBeNull();
    expect(api.mock.desktopNotices()).toEqual([]);
  });

  it("the system checkbox sends a system notification in the background instead of a toast", async () => {
    await setup();
    api.mock.setWindowFocused(false);
    receive(RAID, "one");
    let newest: ChatMessage | undefined;
    act(() => {
      newest = api.mock.receiveMessage(RAID, "<i>two</i>", ANNA);
    });
    await waitFor(() => {
      expect(api.mock.desktopNotices()).toHaveLength(2);
    });
    expect(api.mock.desktopNotices()[1]).toMatchObject({
      conversation: RAID,
      onScreen: false,
      summary: expect.stringMatching(/^.+ · 2 new messages in #Raid$/) as string,
      body: "Anna: two",
    });
    // The click opens the newest message (issue #1006).
    expect(api.mock.desktopNotices()[1]?.messageId).toBe(newest?.id);
    expect(within(toastRegion()).queryByRole("button")).toBeNull();
  });

  it("both uses the system notification while the window is in the background", async () => {
    await setup();
    api.mock.setWindowFocused(false);
    receive(LOBBY, "selected but not seen");
    await waitFor(() => {
      expect(api.mock.desktopNotices()).toHaveLength(1);
    });
    expect(within(toastRegion()).queryByRole("button")).toBeNull();
  });

  it("without the system checkbox nothing shows while the window is in the background", async () => {
    await setup({ message: { with: "notification", system: false } });
    api.mock.setWindowFocused(false);
    receive(RAID, "later");
    await act(() => Promise.resolve());
    expect(within(toastRegion()).queryByRole("button")).toBeNull();
    expect(api.mock.desktopNotices()).toEqual([]);
  });
});

describe("plain preview", () => {
  it("keeps only text and shortens long messages", () => {
    expect(plainPreview("<p>a</p><p>b<br>c</p>")).toBe("a b c");
    expect(plainPreview('<img src="data:image/png;base64,AAA">')).toBe("");
    const long = plainPreview(`<p>${"x".repeat(500)}</p>`);
    expect(Array.from(long)).toHaveLength(MAX_PREVIEW);
    expect(long.endsWith("…")).toBe(true);
  });
});

describe("mentions", () => {
  it("notifies with a mention line for a channel the user does not follow", async () => {
    await setup();
    receive(AFK, "<p>hey @zoe, look</p>");
    const toast = await within(toastRegion()).findByRole("button", { name: /#AFK/ });
    expect(toast).toHaveTextContent("Anna mentioned you: hey @zoe, look");
  });

  it("plays the ping instead of the message sound, also in the chat on screen", async () => {
    await setup();
    receive(LOBBY, "<p>hi @zoe</p>");
    receive(RAID, "<p>no mention</p>");
    await waitFor(() => {
      expect([...api.mock.messageSounds()].sort()).toEqual(["mention", "message"]);
    });
  });

  it("plays the message sound for a mention when the ping is off", async () => {
    await setup();
    const settings = await api.settingsGet();
    await api.settingsUpdate({
      ...settings,
      events: { ...settings.events, mention: { with: "notification", system: false } },
    });
    receive(RAID, "<p>hi @zoe</p>");
    await waitFor(() => {
      expect(api.mock.messageSounds()).toEqual(["message"]);
    });
  });

  it("a message with only a sound plays it but shows nothing", async () => {
    await setup({ message: { with: "sound", system: true } });
    receive(RAID, "quiet");
    await waitFor(() => {
      expect(api.mock.messageSounds()).toEqual(["message"]);
    });
    expect(within(toastRegion()).queryByRole("button")).toBeNull();
  });

  it("keeps the plain notification when the mention's choice has no notification", async () => {
    await setup();
    const settings = await api.settingsGet();
    await api.settingsUpdate({
      ...settings,
      events: { ...settings.events, mention: { with: "sound", system: false } },
    });
    receive(AFK, "<p>hey @zoe, look</p>");
    const toast = await within(toastRegion()).findByRole("button", { name: /#AFK/ });
    expect(toast).toHaveTextContent("Anna: hey @zoe, look");
    expect(api.mock.messageSounds()).toEqual(["mention"]);
  });

  it("treats a reply to an own message as a mention (FR-2.67)", async () => {
    await setup();
    receive(AFK, "<blockquote><b>Zoe</b>: lunch at noon?</blockquote>sure");
    const toast = await within(toastRegion()).findByRole("button", { name: /#AFK/ });
    expect(toast).toHaveTextContent("Anna mentioned you: Zoe: lunch at noon? sure");
    expect(api.mock.messageSounds()).toEqual(["mention"]);
  });

  it("stays silent when the user answers a mention with a reply quoting it (#215)", async () => {
    await setup();
    receive(RAID, "<p>hey @zoe @all</p>");
    await within(toastRegion()).findByRole("button", { name: /#Raid/ });
    await act(async () => {
      await api.sendChannelMessage(
        1,
        2,
        "<blockquote><b>Anna</b>: hey @zoe @all</blockquote>on it",
      );
    });
    await act(() => Promise.resolve());
    expect(api.mock.messageSounds()).toEqual(["mention"]);
    expect(within(toastRegion()).getAllByRole("button", { name: /#Raid/ })).toHaveLength(1);
  });

  it("does not treat a reply to someone else as a mention", async () => {
    await setup();
    receive(AFK, "<blockquote><b>Anna</b>: lunch at noon?</blockquote>sure");
    const toast = await within(toastRegion()).findByRole("button", { name: /#AFK/ });
    expect(toast).not.toHaveTextContent("mentioned you");
    expect(api.mock.messageSounds()).toEqual(["message"]);
  });

  it("stays silent for a reply mention on a muted server", async () => {
    await setup({ muted: true });
    await act(() => Promise.resolve());
    receive(AFK, "<blockquote><b>Zoe</b>: lunch at noon?</blockquote>sure");
    await act(() => Promise.resolve());
    expect(within(toastRegion()).queryByRole("button")).toBeNull();
    expect(api.mock.messageSounds()).toEqual([]);
  });

  it("treats @all as a mention and @channel only in the user's own channel (#70)", async () => {
    await setup();
    receive(AFK, "<p>@channel raid in 10</p>");
    const plain = await within(toastRegion()).findByRole("button", { name: /#AFK/ });
    expect(plain).toHaveTextContent("Anna: @channel raid in 10");
    receive(RAID, "<p>@all restart at 22:00</p>");
    const all = await within(toastRegion()).findByRole("button", { name: /#Raid/ });
    expect(all).toHaveTextContent("Anna mentioned you: @all restart at 22:00");
    receive(LOBBY, "<p>@channel heads up</p>");
    await waitFor(() => {
      expect([...api.mock.messageSounds()].sort()).toEqual(["mention", "mention", "message"]);
    });
  });

  it("ignores @all and @channel on a server where the user turned them off (Q1.6)", async () => {
    await setup();
    await act(() => toggleGroupMentionsMuted(1, true));
    receive(RAID, "<p>@all restart at 22:00</p>");
    const toast = await within(toastRegion()).findByRole("button", { name: /#Raid/ });
    expect(toast).toHaveTextContent("Anna: @all restart at 22:00");
    receive(LOBBY, "<p>hi @zoe</p>");
    await waitFor(() => {
      expect([...api.mock.messageSounds()].sort()).toEqual(["mention", "message"]);
    });
  });

  it("does not treat an email address as a mention", async () => {
    await setup();
    receive(AFK, "<p>write to zoe@example.com</p>");
    const toast = await within(toastRegion()).findByRole("button", { name: /#AFK/ });
    expect(toast).toHaveTextContent("Anna: write to zoe@example.com");
  });
});
