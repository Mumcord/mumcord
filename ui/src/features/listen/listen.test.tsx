import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createMockApi, setApi, type MockApi, type MockOptions } from "../../api";
import { applyLanguage } from "../../i18n";
import { axeViolations } from "../../test/axe";
import { ChannelsPanel, getSelectedConversation, getServerState, selfUser } from "../channels";
import { ChannelHeader } from "../channelheader/ChannelHeader";
import { ChannelTreeMenu } from "../channelheader/ChannelTreeMenu";
import { resetSelection } from "../channels/selection";
import { resetServerStore } from "../channels/serverStore";
import { resetAll } from "../channels/testUtils";
import { FollowStar, resetFollowStore } from "../follow";
import { resetNotifications, useToasts } from "../notifications/notificationStore";
import { ListenNotices, ListenPill, resetListenStore } from ".";

const LOBBY = 1;
const RAID = 2;
let api: MockApi;

function Toasts() {
  const toasts = useToasts();
  return (
    <ul aria-label="toasts">
      {toasts.map((toast) => (
        <li key={toast.key}>
          {toast.title}: {toast.text}
        </li>
      ))}
    </ul>
  );
}

function renderApp() {
  return render(
    <>
      <nav>
        <ChannelsPanel
          channelAction={(channel) => (
            <>
              <ListenPill {...channel} />
              <FollowStar {...channel} />
            </>
          )}
          channelMenu={(menu) => <ChannelTreeMenu key={menu.channelId} {...menu} />}
        />
      </nav>
      <ChannelHeader channelId={RAID} />
      <ListenNotices />
      <Toasts />
    </>,
  );
}

/** Connects a fresh mock engine (own user in Lobby) and renders the tree and Raid's header. */
async function setup(options: MockOptions = {}, voice = true) {
  resetServerStore();
  resetSelection();
  await applyLanguage("en");
  api = createMockApi(options);
  setApi(api);
  await api.connect(1, null, null);
  // A fresh connect is read-only; joining a channel is what puts the user into voice.
  if (voice) await api.channelJoin(1, LOBBY);
  const view = renderApp();
  await screen.findByRole("tree", { name: "Channels" });
  return view;
}

function raidRow(): HTMLElement {
  return screen.getByRole("treeitem", { name: /^Raid/ });
}

/** Opens Raid's menu from the keyboard (Shift+F10) and returns it. */
async function openRaidMenu(): Promise<HTMLElement> {
  const row = raidRow();
  act(() => {
    row.focus();
  });
  fireEvent.keyDown(row, { key: "F10", shiftKey: true });
  return screen.findByRole("menu", { name: "Channel options for Raid" });
}

function reset() {
  resetListenStore();
  resetFollowStore();
  resetNotifications();
}

beforeEach(reset);
afterEach(() => {
  reset();
  resetAll();
});

describe("listening to a channel", () => {
  it("starts from the channel menu and shows the ear once the server confirmed", async () => {
    const view = await setup();
    expect(within(raidRow()).queryByRole("button", { name: /^Listening to Raid/ })).toBeNull();
    const menu = await openRaidMenu();
    const follow = within(menu).getByRole("menuitem", { name: /Follow channel/ });
    expect(follow).toHaveTextContent("Read along in chat");
    const listen = within(menu).getByRole("menuitem", { name: /Listen to channel/ });
    expect(listen).toHaveTextContent("Hear voices without joining");
    // Listen sits directly under Follow.
    expect(follow.nextElementSibling).toBe(listen);
    const ownChannel = selfUser(getServerState())?.channelId;
    const selected = getSelectedConversation();
    fireEvent.click(listen);

    const pill = await within(raidRow()).findByRole("button", { name: /^Listening to Raid/ });
    expect(pill).toHaveAttribute("data-paused", "false");
    expect(await screen.findByRole("button", { name: "Listening" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    // Listening neither joins nor selects the channel, and does not follow it.
    expect(selfUser(getServerState())?.channelId).toBe(ownChannel);
    expect(getSelectedConversation()).toEqual(selected);
    expect(within(raidRow()).getByRole("button", { name: "Follow Raid" })).toBeInTheDocument();
    expect(await axeViolations(view.container)).toEqual([]);
  });

  it("stops from the pill's popover with the keyboard and gives the focus back", async () => {
    await setup();
    await act(() => api.channelListen(1, RAID));
    const pill = await within(raidRow()).findByRole("button", { name: /^Listening to Raid/ });
    pill.focus();
    fireEvent.click(pill);
    const popover = await screen.findByRole("dialog", { name: "Listening to Raid" });
    expect(popover).toHaveTextContent("People there can see that you are listening.");
    const stop = within(popover).getByRole("button", { name: "Stop listening" });
    expect(stop).toHaveFocus();
    // Escape closes without stopping.
    fireEvent.keyDown(stop, { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(pill).toHaveFocus();
    expect(pill).toBeInTheDocument();

    fireEvent.click(pill);
    fireEvent.click(await screen.findByRole("button", { name: "Stop listening" }));
    await waitFor(() => {
      expect(within(raidRow()).queryByRole("button", { name: /^Listening to Raid/ })).toBeNull();
    });
    expect(screen.getByRole("button", { name: "Listen" })).toHaveAttribute("aria-pressed", "false");
  });

  it("offers Stop listening in the menu while listening, and keeps Follow independent", async () => {
    await setup();
    await act(() => api.channelFollow(1, RAID));
    await act(() => api.channelListen(1, RAID));
    let menu = await openRaidMenu();
    const stop = within(menu).getByRole("menuitem", { name: /Stop listening/ });
    expect(stop).toHaveTextContent("Hearing this channel");
    fireEvent.click(within(menu).getByRole("menuitem", { name: /Unfollow channel/ }));
    // Unfollowing leaves the ear on.
    await within(raidRow()).findByRole("button", { name: "Follow Raid" });
    expect(within(raidRow()).getByRole("button", { name: /^Listening to Raid/ })).toBeVisible();

    menu = await openRaidMenu();
    fireEvent.click(within(menu).getByRole("menuitem", { name: /Stop listening/ }));
    await waitFor(() => {
      expect(within(raidRow()).queryByRole("button", { name: /^Listening to Raid/ })).toBeNull();
    });
  });

  it("header button: Listen starts, Listening opens the popover", async () => {
    await setup();
    fireEvent.click(screen.getByRole("button", { name: "Listen" }));
    const listening = await screen.findByRole("button", { name: "Listening" });
    fireEvent.click(listening);
    const popover = await screen.findByRole("dialog", { name: "Listening to Raid" });
    expect(popover).toHaveTextContent("Your voice stays in Lobby.");
  });

  it("hides the ear while the user is inside the listened channel", async () => {
    await setup();
    await act(() => api.channelListen(1, RAID));
    await within(raidRow()).findByRole("button", { name: /^Listening to Raid/ });
    await act(() => api.channelJoin(1, RAID));
    await waitFor(() => {
      expect(within(raidRow()).queryByRole("button", { name: /^Listening to Raid/ })).toBeNull();
    });
    expect(screen.queryByRole("button", { name: /^Listen/ })).toBeNull();
    const menu = await openRaidMenu();
    expect(within(menu).queryByRole("menuitem", { name: /listen/i })).toBeNull();
  });
});

describe("paused listening", () => {
  it("dims the ear and says why while the server plays no voice", async () => {
    await setup({}, false);
    await act(() => api.channelListen(1, RAID));
    const pill = await within(raidRow()).findByRole("button", { name: /^Listening to Raid/ });
    expect(pill).toHaveAttribute("data-paused", "true");
    expect(pill).toHaveAccessibleName(/Paused – voice is not active on this server/);
    expect(pill).toHaveAttribute("data-tooltip", "Paused – voice is not active on this server");
    expect(screen.getByRole("button", { name: "Listening" })).toHaveAttribute(
      "data-paused",
      "true",
    );
  });
});

describe("refusals", () => {
  it("disables the menu item with the reason when the permission is missing", async () => {
    await setup();
    const raid = getServerState().channels.get(RAID);
    if (!raid) throw new Error("no Raid");
    act(() => {
      api.mock.updateChannel(RAID, { permissions: { ...raid.permissions, listen: false } });
    });
    await waitFor(() => {
      expect(screen.queryByRole("button", { name: "Listen" })).toBeNull();
    });
    const menu = await openRaidMenu();
    const item = within(menu).getByRole("menuitem", { name: /Listen to channel/ });
    expect(item).toHaveAttribute("aria-disabled", "true");
    expect(item).toHaveTextContent("The server doesn't allow you to listen to this channel");
    fireEvent.click(item);
    expect(within(raidRow()).queryByRole("button", { name: /^Listening to Raid/ })).toBeNull();
    // No header button either: the menu explains why.
    expect(screen.queryByRole("button", { name: "Listen" })).toBeNull();
  });

  it("says the listener limit, not the permission, in a toast", async () => {
    await setup({ maxListeners: 0 });
    fireEvent.click(screen.getByRole("button", { name: "Listen" }));
    const toasts = screen.getByRole("list", { name: "toasts" });
    await waitFor(() => {
      expect(toasts).toHaveTextContent(
        "Listening limit reached: You can't listen to more channels on this server.",
      );
    });
    expect(within(raidRow()).queryByRole("button", { name: /^Listening to Raid/ })).toBeNull();
    expect(screen.getByRole("button", { name: "Listen" })).toHaveAttribute("aria-pressed", "false");
  });

  it("offers nothing but a disabled menu item on a server before 1.4", async () => {
    await setup({ serverVersion: "1.3.4" });
    expect(screen.queryByRole("button", { name: "Listen" })).toBeNull();
    const menu = await openRaidMenu();
    const item = within(menu).getByRole("menuitem", { name: /Listen to channel/ });
    expect(item).toHaveAttribute("aria-disabled", "true");
    expect(item).toHaveTextContent("Needs a newer server");
  });

  it("shows one toast when listening ends by itself or is not resumed", async () => {
    await setup();
    const toasts = screen.getByRole("list", { name: "toasts" });
    await act(() => api.channelListen(1, RAID));
    act(() => {
      api.mock.endListening(RAID);
    });
    await waitFor(() => {
      expect(toasts).toHaveTextContent("Stopped listening to Raid");
    });
    expect(within(raidRow()).queryByRole("button", { name: /^Listening to Raid/ })).toBeNull();
    act(() => {
      api.mock.reportListenRestore(2);
    });
    await waitFor(() => {
      expect(toasts).toHaveTextContent("Couldn't resume listening to 2 channels.");
    });
    expect(within(toasts).getAllByRole("listitem")).toHaveLength(2);
  });
});
