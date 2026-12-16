import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ComponentProps } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChannelPermissions, MockApi } from "../../api";
import { axeViolations } from "../../test/axe";
import { ChannelsPanel } from "../channels";
import { connectedMock, resetAll, stubDialog } from "../channels/testUtils";
import { ChannelTreeMenu } from "../channelheader";
import { getServerState } from "../channels/serverStore";
import { resetFollowStore } from "../follow";
import { GroupsView } from "./GroupsView";
import { deleteImpact, descendants, parentOptions } from "./channelAdminModel";

let api: MockApi;

const NONE: ChannelPermissions = {
  enter: true,
  textMessage: true,
  listen: true,
  registerSelf: false,
  speak: true,
  whisper: true,
  write: false,
  moveUsers: false,
  ban: false,
  kick: false,
  muteDeafen: false,
  makeChannel: false,
  makeTempChannel: false,
  linkChannel: false,
  register: false,
  resetUserContent: false,
};
const ADMIN: ChannelPermissions = {
  ...NONE,
  write: true,
  makeChannel: true,
  makeTempChannel: true,
  linkChannel: true,
};

/** Seeded channels: Root 0 › Lobby 1, Raid 2, AFK 3; the own user is in Lobby. */
async function renderTree(rights: Record<number, ChannelPermissions> = {}) {
  resetFollowStore();
  api = await connectedMock({ bindStore: true });
  stubDialog();
  act(() => {
    for (const [id, permissions] of Object.entries(rights)) {
      api.mock.updateChannel(Number(id), { permissions });
    }
  });
  const view = render(
    <ChannelsPanel channelMenu={(menu) => <ChannelTreeMenu key={menu.channelId} {...menu} />} />,
  );
  await screen.findByRole("tree", { name: "Channels" });
  return view;
}

const row = (name: RegExp) => screen.getByRole("treeitem", { name });

function openAdmin(name: RegExp): HTMLElement {
  fireEvent.contextMenu(row(name), { clientX: 40, clientY: 50 });
  fireEvent.click(screen.getByRole("menuitem", { name: /^Admin/ }));
  return screen.getByRole("menu", { name: "Admin" });
}

function adminLabels(name: RegExp): string[] {
  return within(openAdmin(name))
    .getAllByRole("menuitem")
    .map((item) => item.textContent);
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  resetAll();
});

describe("channel menu Admin ▸ (FR-10.8)", () => {
  it("lists every channel action in order for an admin, delete last", async () => {
    await renderTree({ 1: ADMIN, 2: { ...ADMIN } });
    act(() => {
      api.mock.updateChannel(2, { links: [3] });
    });
    expect(adminLabels(/^Raid/)).toEqual([
      "Create sub-channel",
      "Create temporary channel",
      "Edit channel",
      "Link with my channel",
      "Unlink all",
      "Delete channel",
    ]);
  });

  it("has no Admin entry without channel rights", async () => {
    await renderTree();
    fireEvent.contextMenu(row(/^Raid/), { clientX: 40, clientY: 50 });
    expect(screen.queryByRole("menuitem", { name: /^Admin/ })).not.toBeInTheDocument();
  });

  it("offers only the temporary channel when that is the only right", async () => {
    await renderTree({ 2: { ...NONE, makeTempChannel: true } });
    expect(adminLabels(/^Raid/)).toEqual(["Create temporary channel"]);
  });
});

describe("Channel window (FR-10.21–FR-10.24)", () => {
  it("creates a sub-channel with only the General tab", async () => {
    await renderTree({ 2: ADMIN });
    fireEvent.click(
      within(openAdmin(/^Raid/)).getByRole("menuitem", { name: "Create sub-channel" }),
    );
    const dialog = screen.getByRole("dialog", { name: "Create sub-channel" });
    expect(within(dialog).queryByRole("tablist")).not.toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Create" })).toBeDisabled();
    fireEvent.change(within(dialog).getByLabelText("Name"), { target: { value: "Raid night" } });
    fireEvent.change(within(dialog).getByLabelText("Maximum users"), { target: { value: "5" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Create" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
    expect(await screen.findByRole("treeitem", { name: /^Raid night/ })).toBeInTheDocument();
  });

  it("shows the server's refusal and keeps the window open", async () => {
    await renderTree({ 0: ADMIN });
    fireEvent.click(
      within(openAdmin(/^Root/)).getByRole("menuitem", { name: "Create sub-channel" }),
    );
    const dialog = screen.getByRole("dialog", { name: "Create sub-channel" });
    // Standard servers refuse a name a sibling already has.
    fireEvent.change(within(dialog).getByLabelText("Name"), { target: { value: "Raid" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent(
      "This channel name is not allowed.",
    );
  });

  it("disables Save with the reason when the description is too long (issue #666)", async () => {
    await renderTree({ 2: ADMIN });
    fireEvent.keyDown(row(/^Raid/), { key: "F2" });
    const dialog = screen.getByRole("dialog", { name: "Edit channel" });
    const field = within(dialog).getByRole("textbox", { name: "Description" });
    field.innerHTML = `<p>${"x".repeat(6000)}</p>`;
    fireEvent.input(field);
    expect(within(dialog).getByRole("button", { name: "Save changes" })).toBeDisabled();
    expect(dialog).toHaveTextContent("Can't save: the description is too long for this server");
    expect(within(dialog).getByRole("meter", { name: "Length" })).toHaveAttribute(
      "aria-valuetext",
      "6,007 / 5,000",
    );
    expect(await axeViolations(dialog)).toEqual([]);
  });

  it("saves only what changed and asks before moving under another parent", async () => {
    await renderTree({ 2: ADMIN });
    fireEvent.keyDown(row(/^Raid/), { key: "F2" });
    const dialog = screen.getByRole("dialog", { name: "Edit channel" });
    expect(within(dialog).getByRole("tab", { name: "General" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    const save = within(dialog).getByRole("button", { name: "Save changes" });
    expect(save).toBeDisabled();
    fireEvent.change(within(dialog).getByLabelText("Name"), { target: { value: "Raid 2" } });
    const parent = within(dialog).getByLabelText("Parent channel");
    fireEvent.change(parent, { target: { value: "AFK" } });
    fireEvent.keyDown(parent, { key: "Enter" });
    expect(await axeViolations(dialog)).toEqual([]);
    fireEvent.click(save);
    const confirm = screen.getByRole("alertdialog", { name: "Move Raid 2 under AFK?" });
    expect(confirm).toHaveTextContent("It has no sub-channels.");
    fireEvent.click(within(confirm).getByRole("button", { name: "Move" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
    fireEvent.keyDown(row(/^AFK/), { key: "ArrowRight" });
    expect(await screen.findByRole("treeitem", { name: /^Raid 2/ })).toBeInTheDocument();
  });

  it("links channels on the Links tab and greys out those it may not link", async () => {
    await renderTree({ 2: ADMIN, 1: ADMIN });
    fireEvent.click(within(openAdmin(/^Raid/)).getByRole("menuitem", { name: "Edit channel" }));
    const dialog = screen.getByRole("dialog", { name: "Edit channel" });
    fireEvent.click(within(dialog).getByRole("tab", { name: "Links" }));
    const afk = within(dialog).getByRole("checkbox", { name: /AFK/ });
    expect(afk).toBeDisabled();
    expect(afk).toHaveAccessibleDescription("You can't link this one");
    fireEvent.click(within(dialog).getByRole("checkbox", { name: /Lobby/ }));
    fireEvent.click(within(dialog).getByRole("button", { name: "Save changes" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
    expect(adminLabels(/^Raid/)).toContain("Unlink all");
  });
});

describe("Channel window: saving and keeping the draft", () => {
  function openEdit(name: RegExp = /^Raid/) {
    fireEvent.keyDown(row(name), { key: "F2" });
    return screen.getByRole("dialog", { name: "Edit channel" });
  }

  it("saves with Ctrl+Enter", async () => {
    await renderTree({ 2: ADMIN });
    const dialog = openEdit();
    fireEvent.change(within(dialog).getByLabelText("Name"), { target: { value: "Raid late" } });
    fireEvent.keyDown(window, { key: "Enter", ctrlKey: true });
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
    expect(getServerState().channels.get(2)?.name).toBe("Raid late");
  });

  it("does not save an unchanged channel with Ctrl+Enter", async () => {
    await renderTree({ 2: ADMIN });
    openEdit();
    const edit = vi.spyOn(api, "channelEdit");
    fireEvent.keyDown(window, { key: "Enter", ctrlKey: true });
    expect(edit).not.toHaveBeenCalled();
    expect(screen.getByRole("dialog", { name: "Edit channel" })).toBeInTheDocument();
  });

  it("says so and stays open when the change could not be sent", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    await renderTree({ 2: ADMIN });
    const dialog = openEdit();
    vi.spyOn(api, "channelEdit").mockRejectedValueOnce(new Error("offline"));
    fireEvent.change(within(dialog).getByLabelText("Name"), { target: { value: "Raid late" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Save changes" }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent(
      "The change could not be sent",
    );
    expect(within(dialog).getByRole("button", { name: "Save changes" })).toBeEnabled();
  });

  it("tells when the channel was deleted while the window was open", async () => {
    await renderTree({ 2: ADMIN });
    const dialog = openEdit();
    fireEvent.change(within(dialog).getByLabelText("Name"), { target: { value: "Raid late" } });
    await act(async () => {
      await api.channelRemove(1, 2);
    });
    const gone = await screen.findByRole("alertdialog", { name: "This channel was deleted" });
    expect(gone).toHaveTextContent("Your changes were not saved.");
  });

  it("keeps the move question open until answered and goes back on Cancel", async () => {
    await renderTree({ 2: ADMIN });
    const dialog = openEdit();
    const parent = within(dialog).getByLabelText("Parent channel");
    fireEvent.change(parent, { target: { value: "AFK" } });
    fireEvent.keyDown(parent, { key: "Enter" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Save changes" }));
    const confirm = screen.getByRole("alertdialog", { name: /^Move Raid under AFK\?/ });
    fireEvent.click(within(confirm).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(screen.getByRole("dialog", { name: "Edit channel" })).toBeInTheDocument();
  });

  it("sets position and maximum users, shows the description preview and the temporary switch", async () => {
    await renderTree({ 2: ADMIN });
    fireEvent.click(
      within(openAdmin(/^Raid/)).getByRole("menuitem", { name: "Create temporary channel" }),
    );
    const dialog = screen.getByRole("dialog", { name: "Create temporary channel" });
    const temporary = within(dialog).getByRole("switch", { name: "Temporary channel" });
    expect(temporary).toBeChecked();
    fireEvent.click(temporary);
    expect(temporary).not.toBeChecked();
    fireEvent.click(temporary);
    fireEvent.change(within(dialog).getByLabelText("Position"), { target: { value: "3" } });
    expect(within(dialog).getByLabelText("Position")).toHaveValue(3);
    const preview = within(dialog).getByRole("button", { name: "Preview" });
    fireEvent.click(preview);
    expect(preview).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(preview);
    expect(preview).toHaveAttribute("aria-pressed", "false");
  });

  it("filters the Links tab by name and unlinks again", async () => {
    await renderTree({ 2: ADMIN, 1: ADMIN, 3: ADMIN });
    act(() => {
      api.mock.updateChannel(2, { links: [1] });
    });
    const dialog = openEdit();
    fireEvent.click(within(dialog).getByRole("tab", { name: "Links" }));
    fireEvent.change(within(dialog).getByRole("searchbox", { name: "Search channels" }), {
      target: { value: "lob" },
    });
    expect(within(dialog).queryByRole("checkbox", { name: /AFK/ })).toBeNull();
    const lobby = within(dialog).getByRole("checkbox", { name: /Lobby/ });
    expect(lobby).toBeChecked();
    fireEvent.click(lobby);
    expect(lobby).not.toBeChecked();
    fireEvent.click(within(dialog).getByRole("button", { name: "Save changes" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
    expect(getServerState().channels.get(2)?.links).toEqual([]);
  });
});

describe("Channel window: permission rules that need a decision", () => {
  async function editRules(name: RegExp) {
    fireEvent.keyDown(row(name), { key: "F2" });
    const dialog = screen.getByRole("dialog", { name: "Edit channel" });
    fireEvent.click(within(dialog).getByRole("tab", { name: "Permissions" }));
    await within(dialog).findByRole("table");
    fireEvent.click(within(dialog).getByRole("button", { name: /^Rules/ }));
    fireEvent.click(within(dialog).getByRole("button", { name: "Add rule" }));
    return dialog;
  }

  it("saves the Root channel's rules once the admin confirms", async () => {
    await renderTree({ 0: ADMIN });
    const dialog = await editRules(/^Root/);
    const save = vi.spyOn(api, "channelAclSave");
    fireEvent.click(within(dialog).getByRole("button", { name: "Save changes" }));
    const ask = await screen.findByRole("alertdialog", {
      name: "Save permissions for the whole server?",
    });
    expect(ask).toHaveTextContent("every channel inherits them");
    fireEvent.click(within(ask).getByRole("button", { name: "Save anyway" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
    expect(save).toHaveBeenCalled();
  });

  it("goes back or reloads when someone changed the rules meanwhile", async () => {
    await renderTree({ 2: ADMIN });
    const dialog = await editRules(/^Raid/);
    const before = await api.channelAclRead(1, 2);
    await act(() => api.channelPasswordSave(1, 2, "theirs", before, false));
    fireEvent.click(within(dialog).getByRole("button", { name: "Save changes" }));
    const ask = await screen.findByRole("alertdialog", {
      name: "Someone changed these permissions while you were editing",
    });
    fireEvent.click(within(ask).getByRole("button", { name: "Back" }));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();

    fireEvent.click(within(dialog).getByRole("button", { name: "Save changes" }));
    const again = await screen.findByRole("alertdialog", {
      name: "Someone changed these permissions while you were editing",
    });
    fireEvent.click(within(again).getByRole("button", { name: "Reload" }));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    // Reloaded from their version: nothing is left to save.
    expect(
      await within(screen.getByRole("dialog", { name: "Edit channel" })).findByRole("button", {
        name: "Save changes",
      }),
    ).toBeDisabled();
  });
});

describe("Password tab (FR-10.28, #251)", () => {
  async function openPassword() {
    fireEvent.keyDown(row(/^Raid/), { key: "F2" });
    const dialog = screen.getByRole("dialog", { name: "Edit channel" });
    fireEvent.click(within(dialog).getByRole("tab", { name: "Password" }));
    return {
      dialog,
      field: await within(dialog).findByLabelText("Password", { selector: "input" }),
    };
  }

  it("sets a password with the official client's two rules and locks the channel", async () => {
    await renderTree({ 2: ADMIN });
    const { dialog, field } = await openPassword();
    expect(field).toHaveValue("");
    fireEvent.change(field, { target: { value: "secret" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Save changes" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
    const serverId = 1;
    const acl = await api.channelAclRead(serverId, 2);
    expect(acl.password).toEqual({ kind: "set", password: "secret" });
    expect(acl.rules.filter((r) => !r.inherited).map((r) => r.group)).toEqual(["all", "#secret"]);
  });

  it("asks when someone changed the rules meanwhile", async () => {
    await renderTree({ 2: ADMIN });
    const { dialog, field } = await openPassword();
    const serverId = 1;
    // Another admin saves a password while this window is open.
    const before = await api.channelAclRead(serverId, 2);
    await act(() => api.channelPasswordSave(serverId, 2, "theirs", before, false));
    fireEvent.change(field, { target: { value: "mine" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Save changes" }));
    const ask = await screen.findByRole("alertdialog", {
      name: "Someone changed these permissions while you were editing",
    });
    fireEvent.click(within(ask).getByRole("button", { name: "Save mine anyway" }));
    await waitFor(async () => {
      expect((await api.channelAclRead(serverId, 2)).password).toEqual({
        kind: "set",
        password: "mine",
      });
    });
  });
});

describe("Permissions tab (#252)", () => {
  async function openPermissions(name: RegExp) {
    fireEvent.keyDown(row(name), { key: "F2" });
    const dialog = screen.getByRole("dialog", { name: "Edit channel" });
    fireEvent.click(within(dialog).getByRole("tab", { name: "Permissions" }));
    await within(dialog).findByRole("table");
    return dialog;
  }

  it("shows who can do what and explains a cell", async () => {
    await renderTree({ 2: ADMIN });
    const dialog = await openPermissions(/^Raid/);
    const cell = within(dialog).getByRole("button", { name: "Everyone, Speak: allowed" });
    fireEvent.click(cell);
    const why = within(dialog).getByRole("complementary", { name: "Why?" });
    expect(why).toHaveTextContent("Everyone can Speak in Raid");
    expect(why).toHaveTextContent(
      "Worked out by Mumcord from the rules; the server has the final say.",
    );
    expect(await axeViolations(dialog)).toEqual([]);
  });

  it("stops checking a person with the clear button and when they leave (issue #710)", async () => {
    await renderTree({ 2: ADMIN });
    const dialog = await openPermissions(/^Raid/);
    const field = within(dialog).getByRole("combobox", { name: "Check a person" });
    expect(within(dialog).queryByRole("button", { name: /^Stop checking/ })).toBeNull();
    const everyoneRow = within(dialog).getAllByRole("row").length;
    fireEvent.click(field);
    fireEvent.click(within(dialog).getAllByRole("option")[0] as HTMLElement);
    const name = (field as HTMLInputElement).value;
    expect(name).not.toBe("");
    expect(within(dialog).getAllByRole("row").length).toBe(everyoneRow + 1);
    fireEvent.click(within(dialog).getByRole("button", { name: `Stop checking ${name}` }));
    expect(field).toHaveValue("");
    expect(within(dialog).getAllByRole("row").length).toBe(everyoneRow);
    expect(within(dialog).queryByRole("button", { name: /^Stop checking/ })).toBeNull();

    fireEvent.click(field);
    const other = within(dialog)
      .getAllByRole("option")
      .find((o) => o.textContent !== "Zoe") as HTMLElement;
    const leaver = other.textContent;
    fireEvent.click(other);
    expect(within(dialog).getAllByRole("row").length).toBe(everyoneRow + 1);
    const session = [...getServerState().users.values()].find((u) => u.name === leaver)?.session;
    act(() => {
      api.mock.removeUser(session as number);
    });
    expect(field).toHaveValue("");
    expect(within(dialog).getAllByRole("row").length).toBe(everyoneRow);
  });

  it("marks the open view, shows counts and refreshes from the icon button", async () => {
    await renderTree({ 2: ADMIN });
    const dialog = await openPermissions(/^Raid/);
    const who = within(dialog).getByRole("button", { name: "Who can do what" });
    const rules = within(dialog).getByRole("button", { name: /^Rules, \d+$/ });
    const groups = within(dialog).getByRole("button", { name: /^Groups, \d+$/ });
    expect(who).toHaveAttribute("aria-pressed", "true");
    expect(rules).toHaveAttribute("aria-pressed", "false");
    expect(rules).toHaveTextContent(/^Rules\d+$/);
    fireEvent.click(groups);
    expect(groups).toHaveAttribute("aria-pressed", "true");
    expect(who).toHaveAttribute("aria-pressed", "false");
    const refresh = within(dialog).getByRole("button", { name: "Refresh" });
    expect(refresh).toHaveAttribute("data-tooltip", "Refresh");
    fireEvent.click(refresh);
    expect(
      await within(dialog).findByRole("button", { name: /^Groups, \d+$/ }),
    ).toBeInTheDocument();
  });

  it("adds a rule that denies Speak and saves it", async () => {
    await renderTree({ 2: ADMIN });
    const dialog = await openPermissions(/^Raid/);
    fireEvent.click(within(dialog).getByRole("button", { name: /^Rules/ }));
    fireEvent.click(within(dialog).getByRole("button", { name: "Add rule" }));
    fireEvent.click(within(dialog).getByRole("checkbox", { name: "Deny Speak" }));
    fireEvent.click(within(dialog).getByRole("button", { name: "Save changes" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
    const acl = await api.channelAclRead(1, 2);
    expect(acl.rules.filter((r) => !r.inherited)).toEqual([
      expect.objectContaining({ group: "all", grant: 0, deny: 0x8 }),
    ]);
  });

  it("asks before saving the Root channel's rules", async () => {
    await renderTree({ 0: ADMIN });
    const dialog = await openPermissions(/^Root/);
    fireEvent.click(within(dialog).getByRole("button", { name: /^Rules/ }));
    fireEvent.click(within(dialog).getByRole("button", { name: "Add rule" }));
    fireEvent.click(within(dialog).getByRole("button", { name: "Save changes" }));
    const ask = await screen.findByRole("alertdialog", {
      name: "Save permissions for the whole server?",
    });
    fireEvent.click(within(ask).getByRole("button", { name: "Back to editing" }));
    expect(screen.getByRole("dialog", { name: "Edit channel" })).toBeInTheDocument();
  });

  /** Opens Groups and creates `name` through the "New group" box. */
  async function groupsWith(name: string) {
    await renderTree({ 2: ADMIN });
    const dialog = await openPermissions(/^Raid/);
    fireEvent.click(within(dialog).getByRole("button", { name: /^Groups/ }));
    fireEvent.click(within(dialog).getByRole("button", { name: "New group" }));
    fireEvent.change(within(dialog).getByLabelText("Name of the new group"), {
      target: { value: name },
    });
    return dialog;
  }

  it("creates a group with Enter and adds a registered member", async () => {
    const dialog = await groupsWith("  raiders ");
    fireEvent.keyDown(within(dialog).getByLabelText("Name of the new group"), { key: "Enter" });
    expect(within(dialog).getByRole("heading", { name: "raiders" })).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "New group" })).toHaveFocus();
    expect(within(dialog).getByText("No members yet")).toBeInTheDocument();
    const picker = within(dialog).getByLabelText("Add a registered user");
    fireEvent.change(picker, { target: { value: "Zoe" } });
    fireEvent.keyDown(picker, { key: "Enter" });
    const list = within(dialog).getByRole("list", { name: "Members" });
    expect(list).toHaveTextContent("Zoe");
    expect(list).toHaveTextContent("added here");
    expect(within(dialog).getByText("1 member · 1 added here")).toBeInTheDocument();
  });

  it("says when a group name already exists and cancels with Escape", async () => {
    const dialog = await groupsWith("raiders");
    fireEvent.click(within(dialog).getByRole("button", { name: "Create group" }));
    fireEvent.click(within(dialog).getByRole("button", { name: "New group" }));
    fireEvent.change(within(dialog).getByLabelText("Name of the new group"), {
      target: { value: "raiders" },
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Create group" }));
    expect(within(dialog).getByRole("alert")).toHaveTextContent(
      "A group named “raiders” already exists.",
    );
    fireEvent.keyDown(within(dialog).getByLabelText("Name of the new group"), { key: "Escape" });
    expect(within(dialog).queryByLabelText("Name of the new group")).not.toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "New group" })).toHaveFocus();
    expect(within(dialog).getAllByRole("button", { name: /raiders/ })).toHaveLength(2);
  });

  it("removes and restores an inherited member with the row buttons", async () => {
    await renderTree({ 2: ADMIN });
    const dialog = await openPermissions(/^Raid/);
    fireEvent.click(within(dialog).getByRole("button", { name: /^Groups/ }));
    const list = within(dialog).getByRole("list", { name: "Members" });
    expect(list).toHaveTextContent("inherited");
    fireEvent.click(within(list).getByRole("button", { name: "Remove Zoe here" }));
    expect(list).toHaveTextContent("inherited, removed here");
    fireEvent.click(within(list).getByRole("button", { name: "Restore Zoe" }));
    expect(list).not.toHaveTextContent("removed here");
    expect(within(list).getByRole("button", { name: "Remove Zoe here" })).toBeInTheDocument();
  });

  it("opens what the group can do in a dialog and jumps to Who can do what", async () => {
    await renderTree({ 2: ADMIN });
    const dialog = await openPermissions(/^Raid/);
    fireEvent.click(within(dialog).getByRole("button", { name: /^Groups/ }));
    fireEvent.click(within(dialog).getByRole("button", { name: "New group" }));
    fireEvent.change(within(dialog).getByLabelText("Name of the new group"), {
      target: { value: "raiders" },
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Create group" }));
    fireEvent.click(
      within(dialog).getByRole("button", { name: "See what raiders can do in Raid" }),
    );
    const can = await screen.findByRole("dialog", { name: "What raiders can do in Raid" });
    expect(within(can).getByRole("rowheader", { name: "raiders" })).toBeInTheDocument();
    expect(within(can).getByRole("rowheader", { name: "Everyone" })).toBeInTheDocument();
    expect(within(can).getAllByRole("row")).toHaveLength(3);
    fireEvent.click(within(can).getByRole("button", { name: "Open in “Who can do what”" }));
    expect(screen.queryByRole("dialog", { name: "What raiders can do in Raid" })).toBeNull();
    expect(within(dialog).getByRole("button", { name: "Who can do what" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
  });
});

describe("Delete channel (FR-10.25, FR-10.10)", () => {
  it("opens from the Delete key with counts and deletes", async () => {
    await renderTree({ 1: ADMIN });
    fireEvent.keyDown(row(/^Lobby/), { key: "Delete" });
    const confirm = screen.getByRole("alertdialog", { name: "Delete channel Lobby?" });
    expect(confirm).toHaveTextContent(/\d+ (person is|people are) moved to Root\./);
    fireEvent.click(within(confirm).getByRole("button", { name: "Delete" }));
    await waitFor(() => {
      expect(screen.queryByRole("treeitem", { name: /^Lobby/ })).not.toBeInTheDocument();
    });
  });

  it("does nothing on F2 or Delete without the right", async () => {
    await renderTree();
    fireEvent.keyDown(row(/^Raid/), { key: "F2" });
    fireEvent.keyDown(row(/^Raid/), { key: "Delete" });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
  });
});

describe("Groups view member filter", () => {
  const people = ["Ann", "Bob", "Cleo", "Dan", "Eve", "Finn"].map((name, i) => ({ id: i, name }));
  const group = {
    name: "crew",
    inherited: false,
    inherit: true,
    inheritable: true,
    add: people.map((p) => p.id),
    remove: [],
    inheritedMembers: [],
  };
  const acl = {
    channelId: 2,
    inheritAcls: true,
    groups: [group],
    rules: [],
    userNames: people,
  } as unknown as ComponentProps<typeof GroupsView>["acl"];
  const view = (members: number) => {
    render(
      <GroupsView
        serverId={1}
        acl={{ ...acl, groups: [{ ...group, add: group.add.slice(0, members) }] }}
        channelName="Raid"
        readOnly={false}
        people={people}
        onChange={() => undefined}
        onGoToRule={() => undefined}
        onOpenWho={() => undefined}
      />,
    );
  };

  it("filters by name, ignoring case, once the group has more than five members", () => {
    view(6);
    fireEvent.change(screen.getByRole("searchbox", { name: "Filter members…" }), {
      target: { value: "EV" },
    });
    const list = screen.getByRole("list", { name: "Members" });
    expect(within(list).getAllByRole("listitem")).toHaveLength(1);
    expect(list).toHaveTextContent("Eve");
  });

  it("shows no filter for five members or fewer", () => {
    view(5);
    expect(screen.queryByRole("searchbox")).not.toBeInTheDocument();
  });
});

describe("channel admin model", () => {
  const channel = (id: number, parentId: number | null, temporary = false) => ({
    id,
    parentId,
    name: `c${String(id)}`,
    position: 0,
    permissions: NONE,
    description: null,
    hasDescription: false,
    maxUsers: null,
    temporary,
    links: [],
    enterRestricted: false,
  });
  const channels = new Map(
    [channel(0, null), channel(1, 0), channel(2, 1), channel(3, 2), channel(4, 0, true)].map(
      (c) => [c.id, c],
    ),
  );

  it("finds sub-channels at every depth and never offers a loop as parent", () => {
    expect([...descendants(channels, 1)].sort()).toEqual([2, 3]);
    expect(parentOptions(channels, 1).map((c) => c.id)).toEqual([0]);
    expect(parentOptions(channels, null).map((c) => c.id)).toEqual([0, 1, 2, 3]);
  });

  it("counts the people a delete moves", () => {
    const users = new Map([
      [1, { session: 1, channelId: 3 }],
      [2, { session: 2, channelId: 0 }],
    ]) as unknown as Parameters<typeof deleteImpact>[1];
    expect(deleteImpact(channels, users, 1)).toEqual({ subChannels: 2, people: 1 });
  });
});
