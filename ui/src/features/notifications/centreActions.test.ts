import { beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi } from "../../api";
import type { CentreItem } from "./centreModel";
import {
  joinWatchParty,
  openItem,
  restartForUpdate,
  showWhatsNew,
  watchShare,
} from "./centreActions";

const calls = vi.hoisted(() => ({
  showServer: vi.fn(),
  selectConversation: vi.fn(),
  openInBrowser: vi.fn(),
  revealMessage: vi.fn(),
  openRequestsView: vi.fn(),
  selectRequest: vi.fn(),
  startWatching: vi.fn(),
  openPluginItem: vi.fn(),
  openUpdateDialog: vi.fn(),
  requestUpdateRestart: vi.fn(),
  setWatchParty: vi.fn(),
  openRelayDetails: vi.fn(),
  dismissItem: vi.fn(),
  markRead: vi.fn(),
  setCentreOpen: vi.fn(),
}));

vi.mock("../channels", () => ({
  selectConversation: calls.selectConversation,
  showServer: calls.showServer,
}));
vi.mock("../chat/openLink", () => ({ openInBrowser: calls.openInBrowser }));
vi.mock("../chat/reveal", () => ({ revealMessage: calls.revealMessage }));
vi.mock("../requests/useRequestsView", () => ({
  openRequestsView: calls.openRequestsView,
  selectRequest: calls.selectRequest,
}));
vi.mock("../screenshare", () => ({ startWatching: calls.startWatching }));
vi.mock("../plugins/notifications", () => ({ openPluginItem: calls.openPluginItem }));
vi.mock("../updates/dialogRequests", () => ({
  openUpdateDialog: calls.openUpdateDialog,
  requestUpdateRestart: calls.requestUpdateRestart,
}));
vi.mock("../watchparty/watchPartyStore", () => ({ setWatchParty: calls.setWatchParty }));
vi.mock("../p2p/relayTrust", () => ({ openRelayDetails: calls.openRelayDetails }));
vi.mock("./centreStore", () => ({
  dismissItem: calls.dismissItem,
  markRead: calls.markRead,
  setCentreOpen: calls.setCentreOpen,
}));

const base = { id: "x", at: 1, read: false, serverId: 4 };
const conversation = { kind: "user", session: 2 } as const;
const message = { conversation, messageId: "m1", sender: "Anna", excerpt: "hi" };

const item = (value: unknown) => value as CentreItem;

beforeEach(() => {
  vi.clearAllMocks();
  setApi(createMockApi());
});

describe("openItem", () => {
  it("hands a plugin entry to the plugin and leaves the panel to it", () => {
    openItem(item({ ...base, kind: "plugin" }));
    expect(calls.markRead).toHaveBeenCalledWith("x");
    expect(calls.openPluginItem).toHaveBeenCalledOnce();
    expect(calls.setCentreOpen).not.toHaveBeenCalled();
  });

  it("opens the update dialog and the relay details without switching server", () => {
    openItem(item({ ...base, kind: "update" }));
    expect(calls.openUpdateDialog).toHaveBeenCalledOnce();
    openItem(item({ ...base, kind: "relay" }));
    expect(calls.openRelayDetails).toHaveBeenCalledWith(4);
    expect(calls.showServer).not.toHaveBeenCalled();
    expect(calls.setCentreOpen).toHaveBeenCalledWith(false);
  });

  it("shows the chat and the message of a mention or reply", () => {
    openItem(item({ ...base, ...message, kind: "mention", group: false }));
    openItem(item({ ...base, ...message, kind: "reply" }));
    expect(calls.showServer).toHaveBeenCalledTimes(2);
    expect(calls.selectConversation).toHaveBeenCalledWith(conversation);
    expect(calls.revealMessage).toHaveBeenCalledWith("m1");
  });

  it("opens a request in the requests view", () => {
    openItem(item({ ...base, kind: "request", request: { id: "r1" } }));
    expect(calls.openRequestsView).toHaveBeenCalledWith(4);
    expect(calls.selectRequest).toHaveBeenCalledWith("r1");
  });

  it("opens each kind of invite where it belongs", () => {
    openItem(item({ ...base, kind: "invite", invite: "watchParty", channelId: 7 }));
    expect(calls.selectConversation).toHaveBeenLastCalledWith({ kind: "channel", channelId: 7 });
    openItem(item({ ...base, kind: "invite", invite: "screenShare", session: 2 }));
    expect(calls.selectConversation).toHaveBeenCalledOnce();
    openItem(item({ ...base, ...message, kind: "invite", invite: "card" }));
    expect(calls.selectConversation).toHaveBeenLastCalledWith(conversation);
    expect(calls.revealMessage).toHaveBeenCalledWith("m1");
  });

  it("only shows the server for a connection entry", () => {
    openItem(item({ ...base, kind: "connection", text: "lost" }));
    expect(calls.showServer).toHaveBeenCalledWith(4);
    expect(calls.selectConversation).not.toHaveBeenCalled();
  });
});

describe("centre buttons", () => {
  it("restarts for an update through the updater and closes the panel", () => {
    restartForUpdate("update");
    expect(calls.markRead).toHaveBeenCalledWith("update");
    expect(calls.setCentreOpen).toHaveBeenCalledWith(false);
    expect(calls.requestUpdateRestart).toHaveBeenCalledOnce();
  });

  it("opens the release page for 'What's new'", () => {
    showWhatsNew({
      ...base,
      kind: "update",
      version: "1.0",
      url: "https://example.org/r",
    });
    expect(calls.openInBrowser).toHaveBeenCalledWith("https://example.org/r");
  });

  it("starts watching a screen share and closes the panel", () => {
    watchShare(4, 2, "share");
    expect(calls.showServer).toHaveBeenCalledWith(4);
    expect(calls.startWatching).toHaveBeenCalledWith(4, 2);
    expect(calls.setCentreOpen).toHaveBeenCalledWith(false);
  });

  it("joins a watch party and dismisses the invite", async () => {
    const api = createMockApi();
    const party = { channelId: 1 } as never;
    vi.spyOn(api, "watchPartyJoin").mockResolvedValue(party);
    setApi(api);
    joinWatchParty(4, "party");
    await vi.waitFor(() => {
      expect(calls.dismissItem).toHaveBeenCalledWith("party");
    });
    expect(calls.setWatchParty).toHaveBeenCalledWith(4, party);
  });

  it("keeps the invite and logs when joining fails", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const api = createMockApi();
    vi.spyOn(api, "watchPartyJoin").mockRejectedValue(new Error("gone"));
    setApi(api);
    joinWatchParty(4, "party");
    await vi.waitFor(() => {
      expect(error).toHaveBeenCalled();
    });
    expect(calls.dismissItem).not.toHaveBeenCalled();
  });
});
