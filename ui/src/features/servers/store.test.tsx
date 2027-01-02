import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { announce } from "../../a11y";
import { createMockApi, EngineError, setApi, type MockApi, type MumbleLink } from "../../api";
import "../../i18n";
import { getShownServerId, resetServerStore } from "../channels/serverStore";
import {
  cancelPasswordPrompt,
  cancelReconnect,
  closeDialog,
  decideTrust,
  disconnect,
  dismissActionError,
  dismissIdentityNotice,
  getServerLimit,
  getServersState,
  groupMentionsMuted,
  moveServer,
  openDialog,
  openLink,
  refreshIdentities,
  removeServer,
  requestConnect,
  retryWithPassword,
  saveAlwaysConnect,
  setServerIdentity,
  toApiError,
  toggleAlwaysConnect,
  toggleGroupMentionsMuted,
  toggleNotificationsMuted,
  updateServer,
  useServers,
} from "./store";

vi.mock("../../a11y", async (importOriginal) => {
  const original = await importOriginal<typeof import("../../a11y")>();
  return { ...original, announce: vi.fn() };
});

let api: MockApi;

const LINK: MumbleLink = {
  address: "new.example.org",
  port: 64738,
  username: null,
  password: null,
  channelPath: [],
};

function input(label: string, address: string) {
  return {
    label,
    address,
    port: 64738,
    username: "You",
    password: { kind: "keep" } as const,
  };
}

/** Starts the store the way the UI does and waits until the saved servers are loaded. */
async function start(servers: string[] = ["Alpha"]) {
  resetServerStore();
  api = createMockApi();
  setApi(api);
  for (const name of servers) await api.serverAdd(input(name, `${name.toLowerCase()}.example.org`));
  const hook = renderHook(() => useServers());
  await waitFor(() => {
    expect(hook.result.current.ready).toBe(true);
  });
  return hook;
}

beforeEach(() => {
  vi.mocked(announce).mockClear();
  vi.spyOn(console, "error").mockImplementation(() => undefined);
});

afterEach(() => {
  vi.restoreAllMocks();
  resetServerStore();
  setApi(undefined);
});

describe("toApiError", () => {
  it("keeps the engine's code and text, and hides anything unexpected behind 'internal'", () => {
    expect(toApiError(new EngineError("serverUnreachable", "no route"))).toEqual({
      code: "serverUnreachable",
      message: "no route",
    });
    expect(toApiError(new TypeError("boom"))).toEqual({ code: "internal", message: "" });
  });
});

describe("loading", () => {
  it("lists the saved servers once they are read", async () => {
    const { result } = await start();
    expect(result.current.servers.map((s) => s.label)).toEqual(["Local test server", "Alpha"]);
  });

  it("still becomes ready when the saved servers cannot be read", async () => {
    resetServerStore();
    api = createMockApi();
    setApi(api);
    vi.spyOn(api, "serversList").mockRejectedValue(new Error("db locked"));
    const { result } = renderHook(() => useServers());
    await waitFor(() => {
      expect(result.current.ready).toBe(true);
    });
    expect(result.current.servers).toEqual([]);
  });

  it("holds a link that arrived before the servers were loaded, then handles it", async () => {
    resetServerStore();
    api = createMockApi();
    setApi(api);
    const list = api.serversList.bind(api);
    let release: () => void = () => undefined;
    vi.spyOn(api, "serversList").mockImplementation(async () => {
      await new Promise<void>((resolve) => {
        release = resolve;
      });
      return await list();
    });
    const { result } = renderHook(() => useServers());
    act(() => {
      openLink({ link: LINK, outcome: { kind: "unknownServer" } });
    });
    expect(result.current.dialog).toBeNull();
    await act(async () => {
      release();
      await Promise.resolve();
    });
    await waitFor(() => {
      expect(result.current.dialog).toEqual({ kind: "add", link: LINK });
    });
  });

  it("handles the link that started the app", async () => {
    resetServerStore();
    api = createMockApi();
    setApi(api);
    vi.spyOn(api, "deepLinkTakePending").mockResolvedValue({
      link: LINK,
      outcome: { kind: "unknownServer" },
    });
    const { result } = renderHook(() => useServers());
    await waitFor(() => {
      expect(result.current.dialog).toEqual({ kind: "add", link: LINK });
    });
  });
});

describe("dialogs and errors", () => {
  it("opens and closes a dialog, and dismisses an action error", async () => {
    const { result } = await start();
    act(() => {
      openDialog({ kind: "edit", serverId: 1 });
    });
    expect(result.current.dialog).toEqual({ kind: "edit", serverId: 1 });
    act(() => {
      closeDialog();
    });
    expect(result.current.dialog).toBeNull();

    api.mock.failNext("serverRemove", "internal");
    await act(async () => {
      await removeServer(1);
    });
    expect(result.current.actionError?.context).toBe("remove");
    act(() => {
      dismissActionError();
    });
    expect(result.current.actionError).toBeNull();
  });

  it("closes the identity notice", async () => {
    const { result } = await start();
    act(() => {
      dismissIdentityNotice();
    });
    expect(result.current.identityNotice).toBeNull();
  });
});

describe("saved servers", () => {
  it("removes a server, announces it and reads the identities again", async () => {
    const { result } = await start();
    await act(async () => {
      await removeServer(1);
    });
    expect(result.current.servers.map((s) => s.label)).toEqual(["Alpha"]);
    expect(announce).toHaveBeenCalledWith(expect.stringContaining("Local test server"));
  });

  it("keeps the server and reports when removing fails", async () => {
    const { result } = await start();
    api.mock.failNext("serverRemove", "internal");
    await act(async () => {
      await removeServer(1);
    });
    expect(result.current.servers).toHaveLength(2);
    expect(result.current.actionError).toMatchObject({ context: "remove" });
  });

  it("updates a server in the list", async () => {
    const { result } = await start();
    await act(async () => {
      await updateServer(1, input("Renamed", "alpha.example.org"));
    });
    expect(result.current.servers[0]?.label).toBe("Renamed");
  });

  it("moves a server, and ignores a move to where it already is or out of range", async () => {
    const { result } = await start();
    const reorder = vi.spyOn(api, "serversReorder");
    await act(async () => {
      await moveServer(1, 0);
      await moveServer(1, 5);
      await moveServer(1, -1);
      await moveServer(99, 0);
    });
    expect(reorder).not.toHaveBeenCalled();
    await act(async () => {
      await moveServer(1, 1);
    });
    expect(result.current.servers.map((s) => s.label)).toEqual(["Alpha", "Local test server"]);
    expect(reorder).toHaveBeenCalledWith([2, 1]);
  });

  it("puts the order back when saving it fails", async () => {
    const { result } = await start();
    api.mock.failNext("serversReorder", "internal");
    await act(async () => {
      await moveServer(1, 1);
    });
    expect(result.current.servers.map((s) => s.label)).toEqual(["Local test server", "Alpha"]);
    expect(result.current.actionError).toMatchObject({ context: "reorder" });
  });

  it("reads the identities again, and logs when that fails", async () => {
    const { result } = await start();
    await act(async () => {
      await refreshIdentities();
    });
    expect(result.current.identityName).not.toBeUndefined();
    vi.spyOn(api, "identityList").mockRejectedValue(new EngineError("internal", "x"));
    await act(async () => {
      await refreshIdentities();
    });
    expect(console.error).toHaveBeenCalledWith("Reading the identities failed", "internal");
  });

  it("changes a server's identity, and reports when the engine refuses", async () => {
    const { result } = await start();
    await act(async () => {
      expect(await setServerIdentity(1, null, false)).toBe(true);
    });
    api.mock.failNext("serverSetIdentity", "internal");
    await act(async () => {
      expect(await setServerIdentity(1, null, false)).toBe(false);
    });
    expect(result.current.actionError).toMatchObject({ context: "identity" });
  });
});

describe("switches of a server", () => {
  it("toggles notifications and @all/@channel, and reports a failure", async () => {
    const { result } = await start();
    await act(async () => {
      await toggleNotificationsMuted(1, true);
      await toggleGroupMentionsMuted(1, true);
    });
    expect(result.current.servers[0]?.notificationsMuted).toBe(true);
    expect(groupMentionsMuted(1)).toBe(true);
    expect(groupMentionsMuted(99)).toBe(false);

    api.mock.failNext("serverSetNotificationsMuted", "internal");
    await act(async () => {
      await toggleNotificationsMuted(1, false);
    });
    expect(result.current.actionError).toMatchObject({ context: "notifications" });
    api.mock.failNext("serverSetGroupMentionsMuted", "internal");
    await act(async () => {
      await toggleGroupMentionsMuted(1, false);
    });
    expect(result.current.actionError).toMatchObject({ context: "notifications" });
  });

  it("shows a refused Always connect with the limit it ran into", async () => {
    const { result } = await start();
    api.mock.failNext("serverSetAlwaysConnect", "serverLimitReached");
    await act(async () => {
      await toggleAlwaysConnect(1, true);
    });
    expect(result.current.actionError).toMatchObject({ context: "alwaysConnect" });
    expect(getServerLimit()).not.toBeUndefined();
    api.mock.failNext("serverSetAlwaysConnect", "serverLimitReached");
    vi.spyOn(api, "settingsGet").mockRejectedValueOnce(new Error("no settings"));
    await expect(saveAlwaysConnect(1, true)).rejects.toBeInstanceOf(EngineError);
    expect(getServerLimit()).toBeNull();
  });
});

describe("connections", () => {
  it("shows a server that is already connected without connecting again", async () => {
    await start();
    await api.connect(1, null, null);
    await waitFor(() => {
      expect(getServersState().connections.has(1)).toBe(true);
    });
    const connect = vi.spyOn(api, "connect");
    act(() => {
      requestConnect(1);
    });
    expect(getShownServerId()).toBe(1);
    expect(connect).not.toHaveBeenCalled();
  });

  it("disconnects the shown server by default, and does nothing when there is none", async () => {
    await start();
    const off = vi.spyOn(api, "disconnect");
    await act(async () => {
      await disconnect();
    });
    expect(off).not.toHaveBeenCalled();
    await api.connect(1, null, null);
    await waitFor(() => {
      expect(getServersState().connection.state).toBe("connected");
    });
    await act(async () => {
      await disconnect();
    });
    expect(off).toHaveBeenCalledWith(1);
  });

  it("reports when disconnecting or cancelling a reconnect fails", async () => {
    const { result } = await start();
    api.mock.failNext("disconnect", "internal");
    await act(async () => {
      await disconnect(1);
    });
    expect(result.current.actionError).toMatchObject({ context: "disconnect" });
    act(() => {
      dismissActionError();
    });

    // Nothing to cancel while disconnected.
    const cancel = vi.spyOn(api, "reconnectCancel");
    await act(async () => {
      await cancelReconnect();
    });
    expect(cancel).not.toHaveBeenCalled();

    await api.connect(1, null, null);
    await waitFor(() => {
      expect(getServersState().connection.state).toBe("connected");
    });
    api.mock.failNext("reconnectCancel", "internal");
    await act(async () => {
      await cancelReconnect();
    });
    expect(result.current.actionError).toMatchObject({ context: "disconnect" });
  });
});

describe("passwords and certificates", () => {
  it("ends the attempt with the engine's error when a retry with a password is refused again", async () => {
    const { result } = await start();
    api.mock.failNext("connect", "serverUnreachable");
    await act(async () => {
      await retryWithPassword(1, "secret", true);
    });
    expect(result.current.ended).toMatchObject({ serverId: 1, afterLoss: false });
    expect(result.current.ended?.error?.code).toBe("serverUnreachable");
  });

  it("closes a password prompt", async () => {
    const { result } = await start();
    act(() => {
      cancelPasswordPrompt(1);
    });
    expect(result.current.passwordPrompts).toEqual([]);
  });

  it("does nothing when there is no certificate question, and reports a failed answer", async () => {
    const { result } = await start();
    const decide = vi.spyOn(api, "certTrustDecide");
    await act(async () => {
      await decideTrust(true);
    });
    expect(decide).not.toHaveBeenCalled();

    api.mock.requireCertTrust(1);
    requestConnect(1);
    await waitFor(() => {
      expect(result.current.certPrompts).toHaveLength(1);
    });
    api.mock.failNext("certTrustDecide", "internal");
    await act(async () => {
      await decideTrust(true);
    });
    expect(result.current.ended).toMatchObject({ serverId: 1 });
  });
});

describe("links the engine handled (FR-1.11, FR-2.13)", () => {
  it("shows the server for a refused link and names the reason", async () => {
    const { result } = await start();
    const error = { code: "serverUnreachable", message: "" } as const;
    act(() => {
      openLink({ link: LINK, outcome: { kind: "failed", serverId: 2, error } });
    });
    expect(getShownServerId()).toBe(2);
    expect(result.current.ended).toEqual({ serverId: 2, error, afterLoss: false });
  });

  it("shows the server and explains the limit when a link went over it", async () => {
    const { result } = await start();
    act(() => {
      openLink({ link: LINK, outcome: { kind: "limitReached", serverId: 2 } });
    });
    expect(getShownServerId()).toBe(2);
    await waitFor(() => {
      expect(result.current.ended?.error?.code).toBe("serverLimitReached");
    });
  });
});
