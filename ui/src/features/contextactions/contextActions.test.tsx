import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { PreferencesProvider } from "../../app/PreferencesProvider";
import { createMockApi, setApi, type ContextAction, type MockApi } from "../../api";
import { axeViolations } from "../../test/axe";
import { ChannelsPanel } from "../channels";
import { getServerState, resetServerStore } from "../channels/serverStore";
import { connectedMock, resetAll, stubDialog } from "../channels/testUtils";
import { ChannelTreeMenu } from "../channelheader";
import { MembersPanel } from "../members/MembersPanel";
import { PersonMenuHost } from "../members/PersonMenu";
import { closePersonMenu } from "../members/personMenuStore";
import { getToasts, resetNotifications } from "../notifications/notificationStore";
import { ServersRoot } from "../servers/ServersRoot";
import { contextActionsFor } from "./contextActionsStore";

let api: MockApi;

const ENTRIES: ContextAction[] = [
  { key: 1, label: "Show stats", server: false, channel: false, user: true },
  { key: 2, label: "Start trivia round", server: false, channel: true, user: false },
  { key: 3, label: "Show server rules", server: true, channel: false, user: false },
  { key: 4, label: "Ping", server: true, channel: true, user: true },
];

async function connect(actions: readonly ContextAction[] = ENTRIES) {
  api = await connectedMock({ bindStore: true });
  // The app listens from its start; here the first read binds the store.
  contextActionsFor(null, "user");
  act(() => {
    api.mock.setContextActions(actions);
  });
}

async function renderPeople() {
  render(
    <>
      <MembersPanel />
      <PersonMenuHost />
    </>,
  );
  await screen.findByRole("heading", { name: "In Lobby (4)" });
}

async function renderTree() {
  render(
    <ChannelsPanel channelMenu={(menu) => <ChannelTreeMenu key={menu.channelId} {...menu} />} />,
  );
  await screen.findByRole("tree", { name: "Channels" });
}

const member = (name: RegExp) => screen.getByRole("button", { name });
const menu = () => screen.getByRole("menu");
const group = () => within(menu()).queryByRole("group", { name: /^Server actions from/ });
const groupItems = () =>
  within(group() ?? document.createElement("div"))
    .queryAllByRole("menuitem")
    .map((item) => item.textContent);

function grantRoot(patch: { kick?: boolean; ban?: boolean }) {
  const root = getServerState().channels.get(0);
  if (!root) throw new Error("seed channel missing");
  act(() => {
    api.mock.updateChannel(0, { ...root, permissions: { ...root.permissions, ...patch } });
  });
}

beforeEach(() => {
  stubDialog();
  resetNotifications();
});

afterEach(() => {
  vi.restoreAllMocks();
  act(closePersonMenu);
  resetAll();
});

describe("server actions in the person menu (spec 24)", () => {
  it("shows the person entries in the server's order after Mumcord's items, before Admin", async () => {
    await connect();
    await renderPeople();
    grantRoot({ kick: true });
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });

    expect(group()).toBeInTheDocument();
    expect(within(menu()).getByText("Server actions")).toHaveAttribute("aria-hidden", "true");
    expect(groupItems()).toEqual(["Show stats", "Ping"]);
    const items = within(menu())
      .getAllByRole("menuitem")
      .map((item) => item.textContent);
    expect(items.slice(-4)).toEqual(["Block", "Show stats", "Ping", "Admin"]);
    // The person menu as a whole has a known finding (its volume slider); the block adds none.
    const block = group();
    if (!block) throw new Error("no server actions group");
    expect(await axeViolations(block)).toEqual([]);
  });

  it("is the last block for a regular user and is offered on the own entry too", async () => {
    await connect();
    await renderPeople();
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    expect(
      within(menu())
        .getAllByRole("menuitem")
        .map((item) => item.textContent)
        .slice(-2),
    ).toEqual(["Show stats", "Ping"]);
    act(closePersonMenu);

    const self = getServerState().selfSession;
    const selfName = getServerState().users.get(self ?? -1)?.name ?? "";
    fireEvent.contextMenu(member(new RegExp(`^${selfName}`)), { clientX: 1, clientY: 1 });
    expect(groupItems()).toEqual(["Show stats", "Ping"]);
    fireEvent.click(within(menu()).getByRole("menuitem", { name: "Show stats" }));
    await waitFor(() => {
      expect(api.mock.contextActionClicks()).toEqual([
        { serverId: 1, key: 1, target: { kind: "person", session: self } },
      ]);
    });
  });

  it("sends a click for the person, closes the menu, returns focus and says it was sent", async () => {
    await connect();
    await renderPeople();
    const anna = member(/^Anna/);
    anna.focus();
    fireEvent.contextMenu(anna, { clientX: 1, clientY: 1 });
    const session = [...getServerState().users.values()].find((u) => u.name === "Anna")?.session;

    fireEvent.click(within(menu()).getByRole("menuitem", { name: "Show stats" }));

    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    expect(anna).toHaveFocus();
    await waitFor(() => {
      expect(getToasts().map((toast) => toast.text)).toEqual(["Sent to server"]);
    });
    expect(api.mock.contextActionClicks()).toEqual([
      { serverId: 1, key: 1, target: { kind: "person", session } },
    ]);
  });

  it("shows labels as plain text with the full label as tooltip and name", async () => {
    const html = '<b>Bold</b> <a href="https://example.org">link</a> <img src="x.png">';
    const long = `${"x".repeat(100)}…`;
    await connect([
      { key: 7, label: html, server: false, channel: false, user: true },
      { key: 8, label: long, server: false, channel: false, user: true },
    ]);
    await renderPeople();
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });

    const literal = within(menu()).getByRole("menuitem", { name: html });
    expect(literal.querySelector("b, a, img")).toBeNull();
    expect(literal).toHaveAttribute("data-tooltip", html);
    expect(within(menu()).getByRole("menuitem", { name: long })).toHaveAttribute(
      "data-tooltip",
      long,
    );
  });

  it("updates the open menu and moves focus on when the focused entry disappears", async () => {
    await connect();
    await renderPeople();
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    within(menu()).getByRole("menuitem", { name: "Show stats" }).focus();

    act(() => {
      api.mock.setContextActions(ENTRIES.filter((entry) => entry.key !== 1));
    });
    expect(groupItems()).toEqual(["Ping"]);
    expect(within(menu()).getByRole("menuitem", { name: "Ping" })).toHaveFocus();

    act(() => {
      api.mock.setContextActions([
        ...ENTRIES.filter((entry) => entry.key !== 1),
        { key: 9, label: "Show statistics", server: false, channel: false, user: true },
      ]);
    });
    expect(groupItems()).toEqual(["Ping", "Show statistics"]);

    act(() => {
      api.mock.setContextActions([]);
    });
    expect(menu()).toBeInTheDocument();
    expect(group()).not.toBeInTheDocument();
    expect(within(menu()).queryByText("Server actions")).not.toBeInTheDocument();
  });

  it("adds nothing when the server announced no entries", async () => {
    await connect([]);
    await renderPeople();
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    expect(group()).not.toBeInTheDocument();
    expect(within(menu()).queryByText("Server actions")).not.toBeInTheDocument();
  });

  it.each([
    ["gone", "This server action is no longer available."],
    ["tooFast", "Wait a moment before sending another server action."],
    ["notConnected", "Not connected."],
  ] as const)("turns the answer %s into an error toast", async (result, text) => {
    await connect();
    await renderPeople();
    vi.spyOn(api, "triggerContextAction").mockResolvedValueOnce(result);
    fireEvent.contextMenu(member(/^Anna/), { clientX: 1, clientY: 1 });
    fireEvent.click(within(menu()).getByRole("menuitem", { name: "Ping" }));
    await waitFor(() => {
      expect(getToasts().map((toast) => [toast.text, toast.tone])).toEqual([[text, "error"]]);
    });
  });
});

describe("server actions in the channel menu (spec 24)", () => {
  it("shows the channel entries after Mumcord's items, also on the root channel", async () => {
    await connect([
      ...ENTRIES,
      {
        key: 5,
        label: "Remove all inactive players from every channel",
        server: false,
        channel: true,
        user: false,
      },
    ]);
    await renderTree();
    fireEvent.contextMenu(screen.getByRole("treeitem", { name: /^Raid/ }), {
      clientX: 40,
      clientY: 50,
    });
    expect(groupItems()).toEqual([
      "Start trivia round",
      "Ping",
      "Remove all inactive players from every channel",
    ]);
    expect(group()?.previousElementSibling).toHaveAttribute("role", "separator");
    expect(await axeViolations(menu())).toEqual([]);

    fireEvent.click(within(menu()).getByRole("menuitem", { name: "Start trivia round" }));
    await waitFor(() => {
      expect(api.mock.contextActionClicks()).toEqual([
        { serverId: 1, key: 2, target: { kind: "channel", channelId: 2 } },
      ]);
    });

    const root = screen.getAllByRole("treeitem")[0];
    if (!root) throw new Error("no root row");
    fireEvent.contextMenu(root, { clientX: 40, clientY: 50 });
    expect(groupItems()).toEqual([
      "Start trivia round",
      "Ping",
      "Remove all inactive players from every channel",
    ]);
  });

  it("reaches the entries with the arrow keys, skipping the heading", async () => {
    await connect();
    await renderTree();
    fireEvent.contextMenu(screen.getByRole("treeitem", { name: /^Raid/ }), {
      clientX: 40,
      clientY: 50,
    });
    const items = within(menu()).getAllByRole("menuitem");
    const trivia = within(menu()).getByRole("menuitem", { name: "Start trivia round" });
    const before = items[items.indexOf(trivia) - 1];
    before?.focus();
    fireEvent.keyDown(menu(), { key: "ArrowDown" });
    expect(trivia).toHaveFocus();
    fireEvent.keyDown(menu(), { key: "ArrowDown" });
    expect(within(menu()).getByRole("menuitem", { name: "Ping" })).toHaveFocus();
  });
});

describe("server actions in the server menu (spec 24)", () => {
  async function connectBoth() {
    resetServerStore();
    api = createMockApi();
    setApi(api);
    contextActionsFor(null, "server");
    await api.serverAdd({
      label: "Other",
      address: "other.example.org",
      port: 64738,
      username: "You",
      password: { kind: "keep" },
    });
    render(
      <PreferencesProvider>
        <nav aria-label="Servers">
          <ServersRoot />
        </nav>
      </PreferencesProvider>,
    );
    const icons = () =>
      within(screen.getByRole("list", { name: "Saved servers" })).getAllByRole("button");
    await waitFor(() => {
      expect(icons()).toHaveLength(2);
    });
    fireEvent.click(icons()[0] as HTMLElement);
    await waitFor(() => {
      expect(icons()[0]).toHaveAccessibleName("Local test server (connected)");
    });
    act(() => {
      api.mock.setContextActions(ENTRIES, 1);
    });
    fireEvent.click(icons()[1] as HTMLElement);
    await waitFor(() => {
      expect(icons()[1]).toHaveAccessibleName(/connected/);
    });
    return icons;
  }

  it("puts the server entries before Remove, which stays last, and only on their server", async () => {
    const icons = await connectBoth();
    fireEvent.contextMenu(icons()[0] as HTMLElement);
    expect(group()).toHaveAccessibleName("Server actions from Local test server");
    expect(groupItems()).toEqual(["Show server rules", "Ping"]);
    const items = within(menu())
      .getAllByRole("menuitem")
      .map((item) => item.textContent);
    expect(items.slice(-3)).toEqual(["Show server rules", "Ping", "Remove server"]);
    expect(await axeViolations(menu())).toEqual([]);

    fireEvent.click(within(menu()).getByRole("menuitem", { name: "Show server rules" }));
    await waitFor(() => {
      expect(api.mock.contextActionClicks()).toEqual([
        { serverId: 1, key: 3, target: { kind: "server" } },
      ]);
    });

    fireEvent.contextMenu(icons()[1] as HTMLElement);
    expect(group()).not.toBeInTheDocument();
  });
});
