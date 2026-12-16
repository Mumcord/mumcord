import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type Conversation, type MockApi } from "../../api";
import { resetChatStore, useConversationLog } from "../chat/chatStore";
import { getFollowState, resetFollowStore } from "../follow/followStore";
import {
  getSelectedConversation,
  resetSelection,
  selectConversation,
  useSelectedConversation,
} from "./selection";
import {
  getAllServerStates,
  getServerState,
  getServerStateOf,
  getShownServerId,
  getVoiceServerId,
  resetServerStore,
  shownServerId,
  showServer,
  subscribeAllServerChanges,
  subscribeServerChanges,
  useServers,
  voiceServerId,
  type ServerChange,
} from "./serverStore";
import { connectedMock, resetAll } from "./testUtils";

afterEach(() => {
  resetChatStore();
  resetFollowStore();
  resetAll();
});

const LOBBY: Conversation = { kind: "channel", channelId: 1 };

/** Connected to the seeded server 1 (shown, read-only) and a second saved server 2. */
async function twoServers(): Promise<MockApi> {
  const api = await connectedMock({ bindStore: true });
  const second = await api.serverAdd({
    label: "Second",
    address: "two.example.org",
    port: 64738,
    username: "Zoe",
    password: { kind: "clear" },
  });
  expect(second.id).toBe(2);
  await api.connect(2, null, null);
  api.mock.focusServer(1);
  return api;
}

describe("several connected servers", () => {
  it("keeps one state per server; events of one server leave the other alone", async () => {
    const api = await twoServers();
    const before = getServerStateOf(2);
    expect(getServerStateOf(1).serverId).toBe(1);
    expect(before.serverId).toBe(2);

    act(() => {
      api.mock.emit("channelRemoved", { serverId: 1, channelId: 3 });
      api.mock.emit("userRemoved", {
        serverId: 1,
        session: 2,
        actor: null,
        reason: null,
        ban: false,
      });
      api.mock.emit("talkStateChanged", { serverId: 1, session: 3, talking: true });
    });
    expect(getServerStateOf(1).channels.has(3)).toBe(false);
    expect(getServerStateOf(1).users.has(2)).toBe(false);
    expect(getServerStateOf(1).talking.has(3)).toBe(true);
    expect(getServerStateOf(2)).toBe(before);
  });

  it("shows the first server that connects, and switches only on request", async () => {
    await twoServers();
    expect(getShownServerId()).toBe(1);
    expect(getServerState().serverId).toBe(1);

    const changes: ServerChange["kind"][] = [];
    const unsubscribe = subscribeServerChanges((change) => {
      changes.push(change.kind);
    });
    act(() => {
      showServer(2);
    });
    expect(getShownServerId()).toBe(2);
    expect(getServerState().serverId).toBe(2);
    expect(changes).toEqual(["shown"]);
    unsubscribe();
  });

  it("tells the Mumble plugins which server the window shows", async () => {
    const api = await twoServers();
    const selected = vi.spyOn(api, "mumblePluginsSelectServer");
    act(() => {
      showServer(2);
    });
    expect(selected).toHaveBeenCalledWith(2);
  });

  it("reports changes of the shown server only, and every server to all-listeners", async () => {
    const api = await twoServers();
    const shown: ServerChange["kind"][] = [];
    const all: number[] = [];
    subscribeServerChanges((change) => {
      shown.push(change.kind);
    });
    subscribeAllServerChanges((serverId) => {
      all.push(serverId);
    });
    act(() => {
      api.mock.emit("channelRemoved", { serverId: 2, channelId: 3 });
    });
    expect(shown).toEqual([]);
    expect(all).toEqual([2]);
  });

  it("clears only the disconnected server and falls back to another shown server", async () => {
    const api = await twoServers();
    const second = getServerStateOf(2);
    await act(() => api.disconnect(1));
    expect(getServerStateOf(1).serverId).toBeNull();
    expect(getServerStateOf(2)).toBe(second);
    expect(getShownServerId()).toBe(2);
    expect(getServerState()).toBe(second);

    await act(() => api.disconnect(2));
    expect(getShownServerId()).toBeNull();
    expect(getServerState().serverId).toBeNull();
  });

  it("moves voice to the server where a channel is joined (FR-2.2)", async () => {
    const api = await twoServers();
    expect(getVoiceServerId()).toBeNull();
    await act(() => api.channelJoin(2, 2));
    expect(getVoiceServerId()).toBe(2);
    expect(getShownServerId()).toBe(1);

    await act(() => api.channelJoin(1, 2));
    expect(getVoiceServerId()).toBe(1);
    // The previous voice server stays connected, read-only again.
    const self = getServerStateOf(2).users.get(1);
    expect(self).toMatchObject({ selfMute: true, selfDeaf: true });
  });

  it("remembers the selected conversation per server", async () => {
    await twoServers();
    renderHook(() => useSelectedConversation());
    expect(getSelectedConversation()).toEqual(LOBBY);
    act(() => {
      selectConversation({ kind: "channel", channelId: 3 });
      showServer(2);
    });
    // A server shown for the first time starts at the own channel.
    expect(getSelectedConversation()).toEqual(LOBBY);
    act(() => {
      selectConversation({ kind: "channel", channelId: 2 });
      showServer(1);
    });
    expect(getSelectedConversation()).toEqual({ kind: "channel", channelId: 3 });
    act(() => {
      showServer(2);
    });
    expect(getSelectedConversation()).toEqual({ kind: "channel", channelId: 2 });
  });

  it("keeps chat messages per server and clears only the disconnected server's", async () => {
    const api = await twoServers();
    resetChatStore();
    const first = renderHook(() => useConversationLog(LOBBY, 1));
    const second = renderHook(() => useConversationLog(LOBBY, 2));
    const shown = renderHook(() => useConversationLog(LOBBY));
    act(() => {
      api.mock.receiveMessage(LOBBY, "on one", 2);
      api.mock.focusServer(2);
      api.mock.receiveMessage(LOBBY, "on two", 2);
    });
    expect(first.result.current.messages.map((m) => m.body)).toEqual(["on one"]);
    expect(second.result.current.messages.map((m) => m.body)).toEqual(["on two"]);
    expect(shown.result.current.messages.map((m) => m.body)).toEqual(["on one"]);

    act(() => {
      showServer(2);
    });
    expect(shown.result.current.messages.map((m) => m.body)).toEqual(["on two"]);

    await act(() => api.disconnect(1));
    expect(first.result.current.messages).toEqual([]);
    expect(second.result.current.messages.map((m) => m.body)).toEqual(["on two"]);
  });

  it("keeps unread counts and followed channels per server", async () => {
    const api = await twoServers();
    getFollowState();
    act(() => {
      api.mock.emit("unreadChanged", { serverId: 2, conversation: LOBBY, count: 3 });
      api.mock.emit("followedChannelsChanged", { serverId: 2, channelIds: [2] });
    });
    expect(getFollowState(2).unread.get("channel:1")).toBe(3);
    expect(getFollowState(2).followed).toEqual([2]);
    expect(getFollowState(1).unread.size).toBe(0);
    expect(getFollowState(1).followed).toEqual([]);
  });
});

describe("server store edge cases", () => {
  it("logs when telling the Mumble plugins about the shown server fails", async () => {
    const api = await twoServers();
    const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "mumblePluginsSelectServer").mockRejectedValue(new Error("no plugins"));
    act(() => {
      showServer(2);
    });
    await vi.waitFor(() => {
      expect(log).toHaveBeenCalledWith(
        "telling the Mumble plugins the shown server failed",
        expect.any(Error),
      );
    });
    log.mockRestore();
  });

  it("falls back to the voice server when the shown server disconnects", async () => {
    const api = await twoServers();
    await act(() => api.channelJoin(2, 2));
    await act(() => api.disconnect(1));
    expect(getShownServerId()).toBe(2);
  });

  it("picks up servers that were connected before the store bound to the engine", async () => {
    resetServerStore();
    resetSelection();
    const api = createMockApi();
    setApi(api);
    await api.connect(1, null, null);
    // The first read binds the store and loads the connections that already exist.
    expect(getServerState().serverId).toBeNull();
    await vi.waitFor(() => {
      expect(getServerState().serverId).toBe(1);
    });
    expect(getServerState().connected).toBe(true);
  });

  it("shows a connection without a snapshot as its bare connection state", async () => {
    resetServerStore();
    resetSelection();
    const api = createMockApi();
    setApi(api);
    await api.connect(1, null, null);
    vi.spyOn(api, "sessionSnapshot").mockResolvedValue(null);
    getServerState();
    await vi.waitFor(() => {
      expect(getServerState().connection.state).toBe("connected");
    });
    expect(getServerState().serverId).toBeNull();
  });

  it("logs when the initial server list or voice server cannot be loaded", async () => {
    resetServerStore();
    resetSelection();
    const api = createMockApi();
    setApi(api);
    const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "connectionsList").mockRejectedValue(new Error("list"));
    vi.spyOn(api, "voiceServerGet").mockRejectedValue(new Error("voice"));
    getServerState();
    await vi.waitFor(() => {
      expect(log).toHaveBeenCalledWith("Loading the server state failed", expect.any(Error));
      expect(log).toHaveBeenCalledWith("Loading the voice server failed", expect.any(Error));
    });
    log.mockRestore();
  });

  it("reads every server and the shown and voice server ids outside React", async () => {
    const api = await twoServers();
    await act(() => api.channelJoin(2, 2));
    expect([...getAllServerStates().keys()]).toEqual([1, 2]);
    expect(shownServerId()).toBe(1);
    expect(voiceServerId()).toBe(2);
    const { result } = renderHook(() => useServers());
    expect([...result.current.keys()]).toEqual([1, 2]);
  });
});
