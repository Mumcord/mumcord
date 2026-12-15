import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi, type MockOptions } from "../../api";
import { PreferencesContext, type Preferences } from "../../app/preferences";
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

/** Preferences as the app provides them, with the global lowered level set to 60 %. */
function LoweredTo60({ children }: { children: ReactNode }) {
  const preferences: Preferences = {
    theme: "system",
    resolvedTheme: "dark",
    language: "en",
    chatDisplay: "cozy",
    linkPreviews: false,
    hideEmptyChannels: false,
    talkingFirst: false,
    showWeakConnectionIcon: true,
    lowLatency: false,
    listenDuckingPercent: 60,
    applySettings: () => undefined,
  };
  return <PreferencesContext value={preferences}>{children}</PreferencesContext>;
}

function renderApp(wrapper?: (props: { children: ReactNode }) => ReactNode) {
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
    { wrapper },
  );
}

/** Connects a fresh mock engine (own user in Lobby) and renders the tree and Raid's header. */
async function setup(
  options: MockOptions = {},
  voice = true,
  wrapper?: (props: { children: ReactNode }) => ReactNode,
) {
  resetServerStore();
  resetSelection();
  await applyLanguage("en");
  api = createMockApi(options);
  setApi(api);
  await api.connect(1, null, null);
  // A fresh connect is read-only; joining a channel is what puts the user into voice.
  if (voice) await api.channelJoin(1, LOBBY);
  const view = renderApp(wrapper);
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
    const slider = within(popover).getByRole("slider", { name: "Listening volume for Raid" });
    expect(slider).toHaveFocus();
    // Tab goes round inside the popover.
    fireEvent.keyDown(slider, { key: "Tab" });
    fireEvent.keyDown(within(popover).getByRole("checkbox"), { key: "Tab" });
    expect(stop).toHaveFocus();
    fireEvent.keyDown(stop, { key: "Tab" });
    expect(slider).toHaveFocus();
    fireEvent.keyDown(slider, { key: "Tab", shiftKey: true });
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

  describe("in a narrow header (#1098)", () => {
    let width = 800;
    let resize: (() => void) | null = null;

    beforeEach(() => {
      width = 800;
      vi.stubGlobal(
        "ResizeObserver",
        class {
          constructor(private readonly callback: () => void) {}
          observe() {
            resize = this.callback;
            this.callback();
          }
          disconnect() {
            resize = null;
          }
        },
      );
      vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(function (
        this: HTMLElement,
      ) {
        // Outside the chat view the hook measures the channel header itself.
        return this.classList.contains("channel-header") ? width : 0;
      });
    });

    afterEach(() => {
      vi.unstubAllGlobals();
      vi.restoreAllMocks();
    });

    it("shows the label while the header is wide", async () => {
      await setup();
      const listen = screen.getByRole("button", { name: "Listen" });
      expect(listen).toHaveAttribute("data-compact", "false");
      expect(listen).not.toHaveAttribute("data-tooltip");
      expect(within(listen).getByText("Listen")).not.toHaveClass("visually-hidden");
    });

    it("keeps only the ear, with its label for screen readers and in the tooltip", async () => {
      width = 200;
      await setup();
      const listen = screen.getByRole("button", { name: "Listen" });
      expect(listen).toHaveAttribute("data-compact", "true");
      expect(listen).toHaveAttribute("data-tooltip", "Listen");
      expect(within(listen).getByText("Listen")).toHaveClass("visually-hidden");
      listen.focus();
      expect(listen).toHaveFocus();
      fireEvent.click(listen);
      const listening = await screen.findByRole("button", { name: "Listening" });
      expect(listening).toHaveAttribute("data-tooltip", "Listening");
      expect(await axeViolations(listening.parentElement as HTMLElement)).toEqual([]);
    });

    it("collapses and expands again as the header is resized", async () => {
      await setup();
      const listen = screen.getByRole("button", { name: "Listen" });
      width = 500;
      act(() => {
        resize?.();
      });
      expect(listen).toHaveAttribute("data-compact", "true");
      width = 520;
      act(() => {
        resize?.();
      });
      expect(listen).toHaveAttribute("data-compact", "false");
    });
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

describe("volume of a listened channel", () => {
  async function openPopover() {
    await act(() => api.channelListen(1, RAID));
    const pill = await within(raidRow()).findByRole("button", { name: /^Listening to Raid/ });
    fireEvent.click(pill);
    const popover = await screen.findByRole("dialog", { name: "Listening to Raid" });
    const slider = within(popover).getByRole("slider", { name: "Listening volume for Raid" });
    return { pill, popover, slider };
  }

  /** Moves the slider like an arrow key does: a new value, then the key goes up. */
  function step(slider: HTMLElement, percent: number) {
    fireEvent.change(slider, { target: { value: String(percent) } });
    fireEvent.keyUp(slider, { key: "ArrowLeft" });
  }

  it("shows the figure in the pill only when it is not 100 %", async () => {
    const view = await setup();
    const { pill, popover, slider } = await openPopover();
    expect(pill).toHaveAccessibleName("Listening to Raid, volume 100 percent, open volume");
    expect(pill).not.toHaveTextContent("%");
    expect(slider).toHaveAttribute("min", "0");
    expect(slider).toHaveAttribute("max", "150");
    // Arrow keys move a native range input by its step.
    expect(slider).toHaveAttribute("step", "5");
    expect(slider).toHaveValue("100");
    expect(slider).toHaveAttribute("aria-valuetext", "100 percent");
    expect(await axeViolations(view.container)).toEqual([]);

    step(slider, 80);
    await waitFor(() => {
      expect(pill).toHaveTextContent("80%");
    });
    expect(pill).toHaveAccessibleName("Listening to Raid, volume 80 percent, open volume");
    expect(slider).toHaveAttribute("aria-valuetext", "80 percent");
    expect(within(popover).getByRole("status")).toHaveTextContent("80%");

    step(slider, 100);
    await waitFor(() => {
      expect(pill).not.toHaveTextContent("%");
    });
  });

  it("0 % keeps listening and says Muted", async () => {
    await setup();
    const { pill, popover, slider } = await openPopover();
    step(slider, 0);
    await waitFor(() => {
      expect(pill).toHaveTextContent("Muted");
    });
    expect(pill).toHaveAccessibleName("Listening to Raid, muted, open volume");
    expect(slider).toHaveAttribute("aria-valuetext", "Muted");
    expect(within(popover).getByRole("status")).toHaveTextContent("Muted");
    expect(screen.getByRole("button", { name: "Listening" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
  });

  it("previews while dragging and saves once when the drag ends", async () => {
    await setup();
    const { slider } = await openPopover();
    const calls: [number, boolean][] = [];
    const original = api.channelSetListenVolume.bind(api);
    api.channelSetListenVolume = (serverId, channelId, percent, save) => {
      calls.push([percent, save]);
      return original(serverId, channelId, percent, save);
    };
    fireEvent.change(slider, { target: { value: "70" } });
    fireEvent.change(slider, { target: { value: "65" } });
    fireEvent.change(slider, { target: { value: "60" } });
    expect(slider).toHaveValue("60");
    fireEvent.pointerUp(slider);
    await waitFor(() => {
      expect(calls.filter(([, save]) => save)).toEqual([[60, true]]);
    });
    // At most one preview per animation frame, never one per step.
    expect(calls.filter(([, save]) => !save).length).toBeLessThan(3);
  });

  it("comes back with the earlier level after listening again", async () => {
    await setup();
    const { slider } = await openPopover();
    step(slider, 60);
    await waitFor(() => {
      expect(within(raidRow()).getByRole("button", { name: /^Listening/ })).toHaveTextContent(
        "60%",
      );
    });
    await act(() => api.channelUnlisten(1, RAID));
    await act(() => api.channelListen(1, RAID));
    expect(
      await within(raidRow()).findByRole("button", { name: /^Listening to Raid/ }),
    ).toHaveTextContent("60%");
  });

  it("offers the same slider in the channel menu, reached with the arrow keys", async () => {
    await setup();
    await act(() => api.channelListen(1, RAID));
    await within(raidRow()).findByRole("button", { name: /^Listening to Raid/ });
    const menu = await openRaidMenu();
    const stop = within(menu).getByRole("menuitem", { name: /Stop listening/ });
    const slider = within(menu).getByRole("slider", { name: "Listening volume for Raid" });
    expect(menu).toHaveTextContent("Listening volume");
    stop.focus();
    fireEvent.keyDown(stop, { key: "ArrowDown" });
    expect(slider).toHaveFocus();
    step(slider, 50);
    await waitFor(() => {
      expect(within(raidRow()).getByRole("button", { name: /^Listening/ })).toHaveTextContent(
        "50%",
      );
    });
    // Changing the volume leaves the menu open.
    expect(menu).toBeInTheDocument();
    fireEvent.keyDown(slider, { key: "ArrowUp" });
    expect(stop).toHaveFocus();
  });

  it("has no slider in the menu of a channel that is not listened to", async () => {
    await setup();
    const menu = await openRaidMenu();
    expect(within(menu).queryByRole("slider")).toBeNull();
  });
});

describe("lower while my channel talks", () => {
  const LABEL = "Lower while my channel talks";

  async function openPopover() {
    await act(() => api.channelListen(1, RAID));
    const pill = await within(raidRow()).findByRole("button", { name: /^Listening to Raid/ });
    fireEvent.click(pill);
    const popover = await screen.findByRole("dialog", { name: "Listening to Raid" });
    return { popover, checkbox: within(popover).getByRole("checkbox", { name: LABEL }) };
  }

  it("is on by default and explains itself with the level and the own channel", async () => {
    const view = await setup();
    const { popover, checkbox } = await openPopover();
    expect(checkbox).toBeChecked();
    expect(checkbox).toHaveAccessibleDescription(
      "Drops to 30% while someone in Lobby is speaking, then fades back.",
    );
    expect(await axeViolations(view.container)).toEqual([]);
    expect(await axeViolations(popover)).toEqual([]);
  });

  it("names the level from the settings, and no channel while not in voice", async () => {
    await setup({}, false, LoweredTo60);
    const { checkbox } = await openPopover();
    expect(checkbox).toHaveAccessibleDescription(
      "Drops to 60% while someone in your voice channel is speaking, then fades back.",
    );
  });

  it("switches the channel's lowering in the engine and keeps it over a new listen", async () => {
    await setup();
    const lowering = vi.spyOn(api, "channelSetListenLowering");
    const { checkbox } = await openPopover();
    fireEvent.click(checkbox);
    expect(lowering).toHaveBeenLastCalledWith(1, RAID, false);
    await waitFor(() => {
      expect(checkbox).not.toBeChecked();
    });
    fireEvent.keyDown(checkbox, { key: "Escape" });
    await act(() => api.channelUnlisten(1, RAID));
    await act(() => api.channelListen(1, RAID));
    fireEvent.click(await within(raidRow()).findByRole("button", { name: /^Listening to Raid/ }));
    const again = await screen.findByRole("checkbox", { name: LABEL });
    expect(again).not.toBeChecked();
    fireEvent.click(again);
    expect(lowering).toHaveBeenLastCalledWith(1, RAID, true);
    await waitFor(() => {
      expect(again).toBeChecked();
    });
  });

  it("sits between the slider and Stop listening in the popover's Tab order", async () => {
    await setup();
    const { popover, checkbox } = await openPopover();
    const slider = within(popover).getByRole("slider");
    const stop = within(popover).getByRole("button", { name: "Stop listening" });
    expect(slider).toHaveFocus();
    fireEvent.keyDown(slider, { key: "Tab" });
    expect(checkbox).toHaveFocus();
    fireEvent.keyDown(checkbox, { key: "Tab" });
    expect(stop).toHaveFocus();
    fireEvent.keyDown(stop, { key: "Tab", shiftKey: true });
    expect(checkbox).toHaveFocus();
  });

  it("is in the channel menu under the slider, reached with the arrow keys", async () => {
    await setup();
    await act(() => api.channelListen(1, RAID));
    await within(raidRow()).findByRole("button", { name: /^Listening to Raid/ });
    const menu = await openRaidMenu();
    const slider = within(menu).getByRole("slider", { name: "Listening volume for Raid" });
    const checkbox = within(menu).getByRole("checkbox", { name: LABEL });
    expect(checkbox).toBeChecked();
    // The menu variant shows the label alone.
    expect(menu).not.toHaveTextContent("Drops to");
    slider.focus();
    fireEvent.keyDown(slider, { key: "ArrowDown" });
    expect(checkbox).toHaveFocus();
    fireEvent.click(checkbox);
    await waitFor(() => {
      expect(checkbox).not.toBeChecked();
    });
    // Switching it leaves the menu open.
    expect(menu).toBeInTheDocument();
    fireEvent.keyDown(checkbox, { key: "ArrowUp" });
    expect(slider).toHaveFocus();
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
