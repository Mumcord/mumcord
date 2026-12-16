import {
  act,
  fireEvent,
  render,
  renderHook,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { MockApi } from "../../api";
import { getServerState } from "../channels/serverStore";
import { getSelectedConversation, selectConversation } from "../channels/selection";
import { connectedMock, resetAll, stubDialog } from "../channels/testUtils";
import { takeConnectionExpandedRequest } from "../connection/connectionExpanded";
import { MembersPanel } from "./MembersPanel";
import { joinTarget } from "./joinTarget";
import { PersonActionHost } from "../admin/PersonActionHost";
import { resetPersonAction } from "../admin/personActionStore";
import { PersonMenuHost } from "./PersonMenu";
import { closePersonMenu, openPersonMenu } from "./personMenuStore";
import { ProfilePreviewHost } from "./ProfilePreview";
import { resetWhisperStore, useWhisperDraft } from "../whisper/whisperStore";
import { VOLUME_THROTTLE_MS } from "./ProfileCard";

let api: MockApi;

async function renderPanel() {
  api = await connectedMock();
  render(
    <>
      <MembersPanel />
      <ProfilePreviewHost />
      <PersonMenuHost />
    </>,
  );
  await screen.findByRole("heading", { name: "In Lobby (4)" });
}

const member = (name: RegExp) => screen.getByRole("button", { name });
const menu = () => screen.queryByRole("menu");

beforeEach(stubDialog);
afterEach(() => {
  takeConnectionExpandedRequest();
  act(closePersonMenu);
  vi.useRealTimers();
  resetAll();
});

describe("PersonMenu", () => {
  it("opens on right-click with message and friend first and focuses the first", async () => {
    await renderPanel();
    fireEvent.contextMenu(member(/^Anna/), { clientX: 30, clientY: 40 });
    expect(menu()).toHaveAccessibleName(/Anna/);
    expect(screen.getAllByRole("menuitem").map((i) => i.textContent)).toEqual([
      "Send message",
      "Add friend",
      "View profile",
      "Connection info",
      "Whisper to",
      "Block",
    ]);
    expect(screen.getByRole("menuitemcheckbox", { name: "Mute for me" })).toHaveAttribute(
      "aria-checked",
      "false",
    );
    expect(screen.getByRole("slider", { name: "Volume" })).toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: "Send message" })).toHaveFocus();
  });

  it("lists the actions first, then a separator, then the settings", async () => {
    await renderPanel();
    fireEvent.contextMenu(member(/^Anna/), { clientX: 30, clientY: 40 });
    const entries = [
      ...(menu()?.querySelectorAll(
        '[role="menuitem"], [role="menuitemcheckbox"], [role="separator"], input[type="range"]',
      ) ?? []),
    ];
    expect(
      entries.map((entry) => entry.getAttribute("role") ?? entry.getAttribute("type")),
    ).toEqual([
      "menuitem",
      "menuitem",
      "menuitem",
      "menuitem",
      "menuitem",
      "separator",
      "menuitemcheckbox",
      "range",
      "separator",
      "menuitem",
    ]);
    expect(entries[0]).toHaveTextContent("Send message");
    expect(entries[1]).toHaveTextContent("Add friend");
    expect(entries[2]).toHaveTextContent("View profile");
    expect(entries[3]).toHaveTextContent("Connection info");
    expect(entries[4]).toHaveTextContent("Whisper to");
    expect(entries[9]).toHaveTextContent("Block");
  });

  it("shows a decorative icon on every entry", async () => {
    await renderPanel();
    fireEvent.contextMenu(member(/^Anna/), { clientX: 30, clientY: 40 });
    const icons = [...(menu()?.querySelectorAll("svg") ?? [])];
    expect(icons).toHaveLength(8);
    for (const icon of icons) expect(icon).toHaveAttribute("aria-hidden", "true");
  });

  it("opens from the ContextMenu key and Shift+F10, Escape returns focus", async () => {
    await renderPanel();
    member(/^Anna/).focus();
    fireEvent.keyDown(member(/^Anna/), { key: "ContextMenu" });
    expect(menu()).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole("menuitem", { name: "View profile" }), { key: "Escape" });
    expect(menu()).not.toBeInTheDocument();
    expect(member(/^Anna/)).toHaveFocus();
    fireEvent.keyDown(member(/^Anna/), { key: "F10", shiftKey: true });
    expect(menu()).toBeInTheDocument();
  });

  it("navigates with arrow keys, including the slider", async () => {
    await renderPanel();
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    const keys = (key: string) => fireEvent.keyDown(document.activeElement as Element, { key });
    keys("ArrowDown");
    expect(screen.getByRole("menuitem", { name: "Add friend" })).toHaveFocus();
    keys("ArrowDown");
    expect(screen.getByRole("menuitem", { name: "View profile" })).toHaveFocus();
    keys("ArrowDown");
    expect(screen.getByRole("menuitem", { name: "Connection info" })).toHaveFocus();
    keys("ArrowDown");
    expect(screen.getByRole("menuitem", { name: "Whisper to" })).toHaveFocus();
    keys("ArrowDown");
    expect(screen.getByRole("menuitemcheckbox", { name: "Mute for me" })).toHaveFocus();
    keys("ArrowDown");
    expect(screen.getByRole("slider")).toHaveFocus();
    keys("ArrowDown");
    expect(screen.getByRole("menuitem", { name: "Block" })).toHaveFocus();
    keys("ArrowDown");
    expect(screen.getByRole("menuitem", { name: "Send message" })).toHaveFocus();
  });

  it("toggles local mute in place and keeps the menu open", async () => {
    await renderPanel();
    const spy = vi.spyOn(api, "personSetLocalMute");
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    const row = screen.getByRole("menuitemcheckbox", { name: "Mute for me" });
    fireEvent.click(row);
    expect(spy).toHaveBeenCalledWith(1, 2, true);
    await act(async () => {
      await Promise.resolve();
    });
    expect(menu()).toBeInTheDocument();
    expect(screen.getByRole("menuitemcheckbox", { name: "Mute for me" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "Mute for me" }));
    expect(spy).toHaveBeenLastCalledWith(1, 2, false);
  });

  it("adds and removes a friend in place", async () => {
    await renderPanel();
    const add = vi.spyOn(api, "friendAdd");
    const remove = vi.spyOn(api, "friendRemove");
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    fireEvent.click(screen.getByRole("menuitem", { name: "Add friend" }));
    expect(add).toHaveBeenCalledWith(1, 2);
    await act(async () => {
      await Promise.resolve();
    });
    fireEvent.click(screen.getByRole("menuitem", { name: "Remove friend" }));
    expect(remove).toHaveBeenCalledWith("annahash");
  });

  it("explains why people without a certificate can't be friends", async () => {
    await renderPanel();
    const add = vi.spyOn(api, "friendAdd");
    fireEvent.contextMenu(member(/^Ben/), { clientX: 1, clientY: 1 });
    const row = screen.getByRole("menuitem", { name: "Add friend" });
    expect(row).toHaveAttribute("aria-disabled", "true");
    expect(row).toHaveAccessibleDescription(/without a certificate/);
    fireEvent.click(row);
    expect(add).not.toHaveBeenCalled();
  });

  it("changes the volume with the slider", async () => {
    await renderPanel();
    const spy = vi.spyOn(api, "personSetVolume");
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    vi.useFakeTimers();
    fireEvent.change(screen.getByRole("slider"), { target: { value: "150" } });
    expect(screen.getByText("150 %")).toBeInTheDocument();
    act(() => {
      vi.advanceTimersByTime(VOLUME_THROTTLE_MS);
    });
    expect(spy).toHaveBeenCalledWith(1, 2, 150);
  });

  it("opens the private conversation", async () => {
    await renderPanel();
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    fireEvent.click(screen.getByRole("menuitem", { name: "Send message" }));
    expect(getSelectedConversation()?.kind).toMatch(/^private/);
  });

  it("opens the profile card", async () => {
    await renderPanel();
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    fireEvent.click(screen.getByRole("menuitem", { name: "View profile" }));
    expect(menu()).not.toBeInTheDocument();
    expect(document.querySelector("dialog.profile-card")).toBeInTheDocument();
  });

  it("opens the profile card focused on the connection section, expanded", async () => {
    await renderPanel();
    const anna = [...getServerState().users.values()].find((u) => u.name === "Anna");
    act(() => {
      api.mock.emit("userStatsChanged", {
        serverId: 1,
        session: anna?.session ?? -1,
        stats: {
          pingMs: 20,
          transport: "udp",
          lossPercent: null,
          latePercent: null,
          bandwidthKbps: null,
          rolling: null,
          clientRelease: null,
          clientVersion: null,
          os: null,
          osVersion: null,
        },
      });
    });
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    fireEvent.click(screen.getByRole("menuitem", { name: "Connection info" }));
    expect(menu()).not.toBeInTheDocument();
    const section = document.querySelector("dialog.profile-card [data-connection-section]");
    expect(section).toBeInTheDocument();
    expect(section?.querySelector("button")).toHaveFocus();
    expect(section?.querySelector("button")).toHaveAttribute("aria-expanded", "true");
  });

  describe("connection line in the header", () => {
    const annaSession = () =>
      [...getServerState().users.values()].find((u) => u.name === "Anna")?.session ?? -1;
    const stats = {
      pingMs: 42.4,
      transport: "udp" as const,
      lossPercent: 1,
      latePercent: 0,
      bandwidthKbps: 40,
      rolling: null,
      clientRelease: "Mumble 1.5.0",
      clientVersion: null,
      os: "Linux",
      osVersion: null,
    };
    const report = (next: typeof stats | { [K in keyof typeof stats]: null }) => {
      act(() => {
        api.mock.emit("userStatsChanged", {
          serverId: 1,
          session: annaSession(),
          stats: next,
        });
      });
    };

    it("shows ping and transport, and no block of figures", async () => {
      await renderPanel();
      report(stats);
      fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
      expect(menu()).toHaveTextContent("42 ms · UDP");
      expect(screen.queryByText("Packet loss")).not.toBeInTheDocument();
      expect(screen.queryByText("Mumble 1.5.0")).not.toBeInTheDocument();
    });

    it("is hidden while the server gives no ping", async () => {
      await renderPanel();
      report({
        pingMs: null,
        transport: null,
        lossPercent: null,
        latePercent: null,
        bandwidthKbps: null,
        rolling: null,
        clientRelease: null,
        clientVersion: null,
        os: null,
        osVersion: null,
      });
      fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
      expect(menu()).not.toHaveTextContent(" ms");
    });
  });

  it("shows only the profile entries for yourself", async () => {
    await renderPanel();
    const self = getServerState().users.get(getServerState().selfSession ?? -1);
    act(() => {
      selectConversation({ kind: "channel", channelId: self?.channelId ?? 1 });
    });
    fireEvent.contextMenu(screen.getByRole("button", { name: /\(you\)/i }), {
      clientX: 1,
      clientY: 1,
    });
    expect(screen.getAllByRole("menuitem")).toHaveLength(2);
    expect(screen.queryByRole("slider")).not.toBeInTheDocument();
  });

  it("offers Kick and Ban only with the right on the root channel, and never for yourself (FR-10.6, FR-10.2, FR-10.11, issue #253)", async () => {
    await renderPanel();
    const grant = (patch: { kick?: boolean; ban?: boolean }) => {
      const root = getServerState().channels.get(0);
      if (!root) throw new Error("seed channel missing");
      act(() => {
        api.mock.updateChannel(0, { ...root, permissions: { ...root.permissions, ...patch } });
      });
    };

    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    expect(screen.queryByRole("menuitem", { name: "Admin" })).not.toBeInTheDocument();

    grant({ kick: true });
    const admin = screen.getByRole("menuitem", { name: "Admin" });
    expect(admin).toHaveAttribute("aria-haspopup", "menu");
    fireEvent.click(admin);
    const submenu = screen.getAllByRole("menu").at(-1);
    if (!submenu) throw new Error("the Admin sub-menu did not open");
    expect(
      within(submenu)
        .getAllByRole("menuitem")
        .map((item) => item.textContent),
    ).toEqual(["Kick"]);

    // A red item still says what it is by its label, and the right decides what shows (FR-10.2).
    grant({ ban: true });
    expect(
      within(submenu)
        .getAllByRole("menuitem")
        .map((item) => item.textContent),
    ).toEqual(["Kick", "Ban"]);
    expect(within(submenu).getByRole("menuitem", { name: "Kick" })).toHaveTextContent("Kick");

    act(() => {
      closePersonMenu();
    });
    fireEvent.contextMenu(screen.getByRole("button", { name: /\(you\)/i }), {
      clientX: 1,
      clientY: 1,
    });
    expect(screen.queryByRole("menuitem", { name: "Admin" })).not.toBeInTheDocument();
  });

  it("registers an online guest with a certificate, and only with the right (FR-10.20, AC-10.15, issue #256)", async () => {
    await renderPanel();
    // A guest who brought a certificate: that is what an account is bound to. Ben, the seeded
    // guest, has none, so the item is not offered for him.
    const anna = getServerState().users.get(2);
    if (!anna) throw new Error("seed person missing");
    act(() => {
      api.mock.upsertUser({
        ...anna,
        session: 60,
        name: "Mallory",
        certHash: "malloryhash",
        registered: false,
      });
    });
    const root = getServerState().channels.get(0);
    if (!root) throw new Error("seed channel missing");

    act(() => {
      api.mock.updateChannel(0, { ...root, permissions: { ...root.permissions, register: true } });
    });
    fireEvent.contextMenu(member(/^Mallory/), { clientX: 1, clientY: 1 });
    const admin = screen.getByRole("menuitem", { name: "Admin" });
    fireEvent.click(admin);
    const submenu = screen.getAllByRole("menu").at(-1);
    if (!submenu) throw new Error("the Admin sub-menu did not open");
    expect(within(submenu).getByRole("menuitem", { name: "Register on server" })).toBeTruthy();

    fireEvent.click(within(submenu).getByRole("menuitem", { name: "Register on server" }));
    await waitFor(() => {
      expect(getServerState().users.get(60)?.registered).toBe(true);
    });

    // A registered person is no longer offered, and without the right nothing shows at all.
    act(() => {
      api.mock.updateChannel(0, { ...root, permissions: { ...root.permissions, register: false } });
    });
    act(closePersonMenu);
    fireEvent.contextMenu(member(/^Mallory/), { clientX: 1, clientY: 1 });
    expect(screen.queryByRole("menuitem", { name: "Admin" })).not.toBeInTheDocument();
  });

  it("opens the kick and ban dialogs from a real pointer press on the Admin sub-menu (issue #507)", async () => {
    await renderPanel();
    render(<PersonActionHost />);
    const root = getServerState().channels.get(0);
    if (!root) throw new Error("seed channel missing");
    act(() => {
      api.mock.updateChannel(0, {
        ...root,
        permissions: { ...root.permissions, kick: true, ban: true },
      });
    });

    for (const [item, title] of [
      ["Kick", /^Kick Anna\?/],
      ["Ban", /^Ban Anna/],
    ] as const) {
      fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
      fireEvent.click(screen.getByRole("menuitem", { name: "Admin" }));
      const entry = screen.getByRole("menuitem", { name: item });
      // A mouse press reaches the document before the click; it must not close the menus first.
      fireEvent.pointerDown(entry);
      fireEvent.click(entry);
      expect(await screen.findByRole("dialog", { name: title })).toBeInTheDocument();
      act(() => {
        resetPersonAction();
      });
    }
  });

  it("closes on outside click and replaces an open menu with the next", async () => {
    await renderPanel();
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    fireEvent.contextMenu(member(/^Ben/), { clientX: 1, clientY: 1 });
    expect(screen.getAllByRole("menu")).toHaveLength(1);
    expect(menu()).toHaveAccessibleName(/Ben/);
    fireEvent.pointerDown(document.body);
    expect(menu()).not.toBeInTheDocument();
  });

  it("closes the hover preview when it opens", async () => {
    await renderPanel();
    vi.useFakeTimers();
    const trigger = member(/^Anna/).parentElement as HTMLElement;
    fireEvent.pointerEnter(trigger, { pointerType: "mouse" });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(500);
    });
    expect(screen.getByRole("tooltip")).toBeInTheDocument();
    fireEvent.contextMenu(trigger, { clientX: 1, clientY: 1 });
    expect(screen.queryByRole("tooltip")).not.toBeInTheDocument();
  });

  it("stays open when a message arrives or another container scrolls", async () => {
    await renderPanel();
    fireEvent.contextMenu(member(/^Anna/), { clientX: 30, clientY: 40 });
    act(() => {
      api.mock.receiveMessage({ kind: "channel", channelId: 1 }, "hello", 3);
      document.body.dispatchEvent(new Event("scroll"));
    });
    expect(menu()).toBeInTheDocument();
    act(() => {
      document.dispatchEvent(new Event("scroll"));
    });
    expect(menu()).not.toBeInTheDocument();
  });

  describe("join the person's channel", () => {
    it("is hidden for someone in the same channel", async () => {
      await renderPanel();
      fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
      expect(screen.queryByRole("menuitem", { name: /^Join/ })).not.toBeInTheDocument();
    });

    it("is hidden for yourself", async () => {
      await renderPanel();
      act(() => {
        openPersonMenu({ session: 1, x: 1, y: 1, opener: null });
      });
      expect(screen.queryByRole("menuitem", { name: /^Join/ })).not.toBeInTheDocument();
    });

    it("sits after the message entry and moves you into their channel", async () => {
      await renderPanel();
      const join = vi.spyOn(api, "channelJoin");
      act(() => {
        openPersonMenu({ session: 4, x: 1, y: 1, opener: null });
      });
      const items = screen.getAllByRole("menuitem").map((i) => i.textContent);
      expect(items).toEqual([
        "Send message",
        "Join Raid",
        "Add friend",
        "View profile",
        "Connection info",
        "Whisper to",
        "Block",
      ]);
      fireEvent.click(screen.getByRole("menuitem", { name: "Join Raid" }));
      expect(join).toHaveBeenCalledWith(1, 2);
      await waitFor(() => {
        expect(menu()).not.toBeInTheDocument();
      });
    });

    it("keeps the menu open and announces why the join failed", async () => {
      await renderPanel();
      api.mock.failNext("channelJoin", "permissionDenied");
      act(() => {
        openPersonMenu({ session: 4, x: 1, y: 1, opener: null });
      });
      fireEvent.click(screen.getByRole("menuitem", { name: "Join Raid" }));
      expect(await screen.findByRole("alert")).toHaveTextContent(/not allowed/);
      expect(menu()).toBeInTheDocument();
    });

    it("is disabled with the reason when the channel is full", async () => {
      await renderPanel();
      const join = vi.spyOn(api, "channelJoin");
      act(() => {
        api.mock.limitChannel(2, 1);
        openPersonMenu({ session: 4, x: 1, y: 1, opener: null });
      });
      const entry = screen.getByRole("menuitem", { name: "Join Raid" });
      expect(entry).toHaveAttribute("aria-disabled", "true");
      expect(entry).toHaveAccessibleDescription("This channel is full.");
      fireEvent.click(entry);
      expect(join).not.toHaveBeenCalled();
    });
  });
});

describe("joinTarget", () => {
  it("reports a full channel once its user limit is reached", async () => {
    api = await connectedMock();
    await waitFor(() => {
      expect(getServerState().users.get(4)).toBeDefined();
    });
    const state = getServerState();
    const carla = state.users.get(4);
    const raid = state.channels.get(carla?.channelId ?? -1);
    if (!carla || !raid) throw new Error("seed data missing");
    const inside = [...state.users.values()].filter((u) => u.channelId === raid.id).length;
    const limited = (maxUsers: number) =>
      new Map(state.channels).set(raid.id, { ...raid, maxUsers });
    expect(joinTarget({ ...state, channels: limited(inside) }, carla)?.blocked).toBe("full");
    expect(joinTarget({ ...state, channels: limited(inside + 1) }, carla)?.blocked).toBeNull();
  });

  it("disables the entry when the channel cannot be entered", async () => {
    api = await connectedMock();
    await waitFor(() => {
      expect(getServerState().users.get(4)).toBeDefined();
    });
    const state = getServerState();
    const carla = state.users.get(4);
    if (!carla) throw new Error("seed user missing");
    const gaming = state.channels.get(2);
    if (!gaming) throw new Error("seed channel missing");
    const denied = new Map(state.channels).set(2, {
      ...gaming,
      permissions: { ...gaming.permissions, enter: false, ban: false },
    });
    expect(joinTarget({ ...state, channels: denied }, carla)?.blocked).toBe("locked");
    expect(joinTarget(state, carla)?.blocked).toBeNull();
  });
});

describe("moderation in the person menu (issue #257, FR-10.15, FR-10.19)", () => {
  async function renderWithActions() {
    api = await connectedMock();
    render(
      <>
        <MembersPanel />
        <PersonMenuHost />
        <PersonActionHost />
      </>,
    );
    await screen.findByRole("heading", { name: "In Lobby (4)" });
  }
  const grant = (
    channelId: number,
    patch: { muteDeafen?: boolean; resetUserContent?: boolean },
  ) => {
    const channel = getServerState().channels.get(channelId);
    if (!channel) throw new Error("seed channel missing");
    act(() => {
      api.mock.updateChannel(channelId, {
        ...channel,
        permissions: { ...channel.permissions, ...patch },
      });
    });
  };
  const anna = () => [...getServerState().users.values()].find((u) => u.name === "Anna");
  function openAdmin() {
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    fireEvent.click(screen.getByRole("menuitem", { name: "Admin" }));
    const submenu = screen.getAllByRole("menu").at(-1);
    if (!submenu) throw new Error("the Admin sub-menu did not open");
    return submenu;
  }
  afterEach(() => {
    act(resetPersonAction);
  });

  it("toggles server mute, deafen and priority speaker with a tick, only with the right", async () => {
    await renderWithActions();
    const lobby = anna()?.channelId ?? 1;
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    expect(screen.queryByRole("menuitem", { name: "Admin" })).not.toBeInTheDocument();
    act(closePersonMenu);

    grant(lobby, { muteDeafen: true });
    let submenu = openAdmin();
    const mute = within(submenu).getByRole("menuitemcheckbox", { name: "Server mute" });
    expect(mute).toHaveAttribute("aria-checked", "false");
    expect(
      within(submenu).queryByRole("menuitem", { name: "Un-suppress" }),
    ).not.toBeInTheDocument();
    fireEvent.click(mute);
    await waitFor(() => {
      expect(anna()?.serverMute).toBe(true);
    });

    submenu = openAdmin();
    expect(within(submenu).getByRole("menuitemcheckbox", { name: "Server mute" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    // Deafen mutes too, as in Mumble.
    fireEvent.click(within(submenu).getByRole("menuitemcheckbox", { name: "Server deafen" }));
    await waitFor(() => {
      expect(anna()?.serverDeaf).toBe(true);
    });

    submenu = openAdmin();
    fireEvent.click(within(submenu).getByRole("menuitemcheckbox", { name: "Priority speaker" }));
    await waitFor(() => {
      expect(anna()?.prioritySpeaker).toBe(true);
    });
    // The member list shows the star, with its meaning for screen readers.
    expect(member(/^Anna/)).toHaveAccessibleName(/priority speaker/);
  });

  it("offers Un-suppress only for someone suppressed", async () => {
    await renderWithActions();
    const person = anna();
    if (!person) throw new Error("seed person missing");
    grant(person.channelId, { muteDeafen: true });
    act(() => {
      api.mock.upsertUser({ ...person, suppressed: true });
    });
    fireEvent.click(within(openAdmin()).getByRole("menuitem", { name: "Un-suppress" }));
    await waitFor(() => {
      expect(anna()?.suppressed).toBe(false);
    });
  });

  it("asks before resetting a comment or avatar, and needs the right in Root", async () => {
    await renderWithActions();
    const person = anna();
    if (!person) throw new Error("seed person missing");
    act(() => {
      api.mock.upsertUser({ ...person, hasComment: true, hasAvatar: true });
    });
    grant(0, { resetUserContent: true });
    const submenu = openAdmin();
    expect(
      within(submenu)
        .getAllByRole("menuitem")
        .map((item) => item.textContent),
    ).toEqual(["Reset comment", "Reset avatar"]);
    fireEvent.click(within(submenu).getByRole("menuitem", { name: "Reset comment" }));
    const ask = await screen.findByRole("alertdialog", { name: /^Reset Anna's comment\?/ });
    expect(anna()?.hasComment).toBe(true);
    fireEvent.click(within(ask).getByRole("button", { name: "Reset" }));
    await waitFor(() => {
      expect(anna()?.hasComment).toBe(false);
    });
  });
});

describe("PersonMenu keyboard and whisper", () => {
  const keys = (key: string) => fireEvent.keyDown(document.activeElement as Element, { key });

  it("jumps to the first and last entry with Home and End and wraps upwards", async () => {
    await renderPanel();
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    keys("End");
    expect(screen.getByRole("menuitem", { name: "Block" })).toHaveFocus();
    keys("Home");
    expect(screen.getByRole("menuitem", { name: "Send message" })).toHaveFocus();
    keys("ArrowUp");
    expect(screen.getByRole("menuitem", { name: "Block" })).toHaveFocus();
  });

  it("leaves Home and End to the volume slider while it has focus", async () => {
    await renderPanel();
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    screen.getByRole("slider", { name: "Volume" }).focus();
    keys("Home");
    keys("End");
    expect(screen.getByRole("slider", { name: "Volume" })).toHaveFocus();
  });

  it("closes on Tab and gives focus back to the member", async () => {
    await renderPanel();
    member(/^Anna/).focus();
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    keys("Tab");
    expect(menu()).not.toBeInTheDocument();
    expect(member(/^Anna/)).toHaveFocus();
  });

  it("starts a whisper target for the person from the menu", async () => {
    await renderPanel();
    const draft = renderHook(() => useWhisperDraft());
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    fireEvent.click(screen.getByRole("menuitem", { name: "Whisper to" }));
    expect(menu()).not.toBeInTheDocument();
    expect(draft.result.current).toEqual({
      name: "Anna",
      receivers: { kind: "people", names: ["Anna"] },
    });
    act(resetWhisperStore);
  });
});
