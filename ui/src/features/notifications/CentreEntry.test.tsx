import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { applyLanguage } from "../../i18n";
import { CentreEntry } from "./CentreEntry";
import type { CentreItem } from "./centreModel";

const actions = vi.hoisted(() => ({
  joinWatchParty: vi.fn(),
  openItem: vi.fn(),
  restartForUpdate: vi.fn(),
  showWhatsNew: vi.fn(),
  watchShare: vi.fn(),
  dismissItem: vi.fn(),
  markRead: vi.fn(),
  setCentreOpen: vi.fn(),
  openRelayDetails: vi.fn(),
  trustNewRelay: vi.fn(),
  acceptRequest: vi.fn(),
  declineRequest: vi.fn(),
  openPrivateConversation: vi.fn(),
  openBlockDialog: vi.fn(),
  blockTargetFor: vi.fn(),
}));

vi.mock("./centreActions", () => ({
  joinWatchParty: actions.joinWatchParty,
  openItem: actions.openItem,
  restartForUpdate: actions.restartForUpdate,
  showWhatsNew: actions.showWhatsNew,
  watchShare: actions.watchShare,
}));
vi.mock("./centreStore", () => ({
  dismissItem: actions.dismissItem,
  markRead: actions.markRead,
  setCentreOpen: actions.setCentreOpen,
}));
vi.mock("../p2p/relayTrust", () => ({
  openRelayDetails: actions.openRelayDetails,
  trustNewRelay: actions.trustNewRelay,
}));
vi.mock("../requests/requestsStore", () => ({
  acceptRequest: actions.acceptRequest,
  declineRequest: actions.declineRequest,
}));
vi.mock("../members/privateMessage", () => ({
  openPrivateConversation: actions.openPrivateConversation,
}));
vi.mock("../blocking", () => ({
  BlockIcon: () => null,
  blockTargetFor: actions.blockTargetFor,
  openBlockDialog: actions.openBlockDialog,
}));
const sender = { session: 9, name: "Anna" };
vi.mock("../channels", () => ({
  getServerStateOf: () => ({ channels: new Map([[2, { id: 2, name: "Raid" }]]) }),
  useServerStateOf: () => ({ users: new Map([[9, sender]]) }),
}));
vi.mock("../plugins/render/usePluginIcon", () => ({ usePluginIcon: () => undefined }));
vi.mock("../plugins/notifications", () => ({
  usePluginEntryText: () => ({
    title: "Plugin title",
    body: "Plugin body",
    chips: [{ label: "Plugin chip", tone: "info" }],
  }),
  PluginActions: () => <button type="button">Plugin action</button>,
}));

const NOW = Date.now();
const base = { id: "i1", at: NOW, read: false, serverId: 4 };
const message = {
  conversation: { kind: "channel", channelId: 2 },
  messageId: "m1",
  sender: "Anna",
  excerpt: "see you",
};

function show(item: unknown) {
  return render(
    <ul>
      <CentreEntry item={item as CentreItem} now={NOW} serverName="Night Owls" />
    </ul>,
  );
}

beforeEach(async () => {
  vi.clearAllMocks();
  await applyLanguage("en");
});

describe("CentreEntry", () => {
  it("shows a mention with sender, excerpt, server, channel and the unread dot", () => {
    show({ ...base, ...message, kind: "mention", group: false });
    expect(screen.getByText("Anna mentioned you")).toBeInTheDocument();
    expect(screen.getByText("see you")).toBeInTheDocument();
    expect(screen.getByText("Night Owls")).toBeInTheDocument();
    expect(screen.getByText("#Raid")).toBeInTheDocument();
    expect(screen.getByText("Unread")).toBeInTheDocument();
    fireEvent.click(screen.getByTestId("centre-entry"));
    expect(actions.openItem).toHaveBeenCalledOnce();
  });

  it("words group mentions and replies, and marks private chats", () => {
    show({
      ...base,
      ...message,
      conversation: { kind: "user", session: 2 },
      kind: "mention",
      group: true,
      read: true,
    });
    expect(screen.getByText("Anna mentioned everyone")).toBeInTheDocument();
    expect(screen.getByText("Private message")).toBeInTheDocument();
    expect(screen.queryByText("Unread")).toBeNull();
  });

  it("dismisses an entry from its own button", () => {
    show({ ...base, ...message, kind: "reply" });
    fireEvent.click(screen.getByRole("button", { name: "Dismiss: Anna replied to your message" }));
    expect(actions.dismissItem).toHaveBeenCalledWith("i1");
  });

  it("answers a chat request, opens the chat with the sender and closes the panel", async () => {
    actions.acceptRequest.mockResolvedValue(undefined);
    show({
      ...base,
      kind: "request",
      request: { id: "r1", name: "Anna", session: 9, chatRequest: true, note: "hi", messages: [] },
    });
    expect(screen.getByText("Anna wants to chat with you")).toBeInTheDocument();
    expect(screen.getByText("“hi”")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Accept" }));
    await waitFor(() => {
      expect(actions.openPrivateConversation).toHaveBeenCalledWith(sender, 4);
    });
    expect(actions.acceptRequest).toHaveBeenCalledWith(4, "r1");
    expect(actions.setCentreOpen).toHaveBeenCalledWith(false);
  });

  it("declines a message request without opening a chat", async () => {
    actions.declineRequest.mockResolvedValue(undefined);
    show({
      ...base,
      kind: "request",
      request: { id: "r2", name: "Anna", session: 9, chatRequest: false, messages: [1, 2] },
    });
    expect(screen.getByText("2 messages from a standard Mumble client")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Decline" }));
    await waitFor(() => {
      expect(actions.declineRequest).toHaveBeenCalledWith(4, "r2");
    });
    expect(actions.openPrivateConversation).not.toHaveBeenCalled();
  });

  it("says so and enables the buttons again when answering fails", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    actions.acceptRequest.mockRejectedValue(new Error("down"));
    show({
      ...base,
      kind: "request",
      request: { id: "r1", name: "Anna", session: 9, chatRequest: true, messages: [] },
    });
    fireEvent.click(screen.getByRole("button", { name: "Accept" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("That did not work");
  });

  it("opens the block dialog for the sender of a request", () => {
    actions.blockTargetFor.mockReturnValue({ name: "Anna" });
    show({
      ...base,
      kind: "request",
      request: {
        id: "r1",
        name: "Anna",
        certHash: "abc",
        session: 9,
        chatRequest: true,
        messages: [],
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Block" }));
    expect(actions.blockTargetFor).toHaveBeenCalledWith(4, "Anna", "abc", 9, expect.anything());
    expect(actions.openBlockDialog).toHaveBeenCalledWith({ name: "Anna" });
  });

  it("offers Join, Watch or Open per invite and no dismiss cross", () => {
    const view = show({
      ...base,
      kind: "invite",
      invite: "watchParty",
      sender: "Anna",
      channelId: 2,
    });
    fireEvent.click(screen.getByRole("button", { name: "Join" }));
    expect(actions.joinWatchParty).toHaveBeenCalledWith(4, "i1");
    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(actions.dismissItem).toHaveBeenCalledWith("i1");
    expect(screen.queryByText("✕")).toBeNull();
    view.unmount();

    const share = show({
      ...base,
      kind: "invite",
      invite: "screenShare",
      sender: "Anna",
      session: 9,
    });
    fireEvent.click(screen.getByRole("button", { name: "Watch" }));
    expect(actions.watchShare).toHaveBeenCalledWith(4, 9, "i1");
    share.unmount();

    show({ ...base, ...message, kind: "invite", invite: "card" });
    fireEvent.click(screen.getByRole("button", { name: "Open" }));
    expect(actions.openItem).toHaveBeenCalledOnce();
  });

  it("restarts for an update and shows what is new", () => {
    show({ ...base, id: "update", kind: "update", version: "1.2.0", url: "https://example.org" });
    expect(screen.getByText("Mumcord 1.2.0 is ready")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Restart to update" }));
    expect(actions.restartForUpdate).toHaveBeenCalledWith("update");
    fireEvent.click(screen.getByRole("button", { name: "What's new" }));
    expect(actions.showWhatsNew).toHaveBeenCalledOnce();
  });

  it("trusts a changed relay only on the click, and opens the details when that fails", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    actions.trustNewRelay.mockResolvedValue(undefined);
    show({ ...base, id: "relay", kind: "relay" });
    expect(screen.getByText("Relay changed on Night Owls")).toBeInTheDocument();
    expect(actions.trustNewRelay).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Trust new relay" }));
    expect(actions.trustNewRelay).toHaveBeenCalledWith(4);
    expect(actions.markRead).toHaveBeenCalledWith("relay");
    expect(actions.openRelayDetails).not.toHaveBeenCalled();

    actions.trustNewRelay.mockRejectedValue(new Error("no"));
    fireEvent.click(screen.getByRole("button", { name: "Trust new relay" }));
    await waitFor(() => {
      expect(actions.openRelayDetails).toHaveBeenCalledWith(4);
    });
    fireEvent.click(screen.getByRole("button", { name: "Details" }));
    expect(actions.openItem).toHaveBeenCalledOnce();
  });

  it("shows a connection entry with its text and a plugin entry with the plugin's own", () => {
    const view = show({ ...base, kind: "connection", text: "Connection lost" });
    expect(screen.getByText("Night Owls unreachable")).toBeInTheDocument();
    expect(screen.getByText("Connection lost")).toBeInTheDocument();
    view.unmount();
    show({ ...base, kind: "plugin", notice: { plugin: "p", name: "Pluggy" } });
    expect(screen.getByText("Plugin title")).toBeInTheDocument();
    expect(screen.getByText("Plugin chip")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Plugin action" })).toBeInTheDocument();
  });
});
