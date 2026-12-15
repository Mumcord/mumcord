import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Conversation, MockApi } from "../../../api";
import { getServerState } from "../../channels/serverStore";
import { connectedMock, resetAll, stubDialog } from "../../channels/testUtils";
import { privateLinesFor, resetPrivateLines } from "../../chat/privateLines";
import { closeServerAdmin, resetServerAdmin } from "../banStore";
import { dismissConfirm, resetConfirm } from "./confirmStore";
import { replaceLastWord, useAdminSlash } from "./useAdminSlash";

const CHANNEL: Conversation = { kind: "channel", channelId: 1 };
const ANNA = 2;

let api: MockApi;

function grant(channelId: number, permissions: Record<string, boolean>): void {
  const channel = getServerState().channels.get(channelId);
  if (!channel) throw new Error(`the mock has no channel ${String(channelId)}`);
  act(() => {
    api.mock.updateChannel(channelId, {
      ...channel,
      permissions: { ...channel.permissions, ...permissions },
    });
  });
}

function slash(initialText: string, disabled = false) {
  const setText = vi.fn();
  const view = renderHook(
    ({ text, off }: { text: string; off: boolean }) => useAdminSlash(text, setText, off, CHANNEL),
    { initialProps: { text: initialText, off: disabled } },
  );
  return { ...view, setText };
}

beforeEach(async () => {
  api = await connectedMock({ bindStore: true });
  stubDialog();
  resetPrivateLines();
  resetConfirm();
  resetServerAdmin();
});

afterEach(() => {
  dismissConfirm();
  resetConfirm();
  closeServerAdmin();
  resetServerAdmin();
  vi.restoreAllMocks();
  resetAll();
});

describe("the commands the list offers (FR-10.32)", () => {
  it("offers nothing without a slash, or while the box is disabled", () => {
    grant(1, { muteDeafen: true });
    expect(slash("hello").result.current.options).toEqual([]);
    expect(slash("/mute", true).result.current.options).toEqual([]);
  });

  it("lists only the commands the server's rights allow, filtered by what is typed", () => {
    expect(slash("/").result.current.options).toEqual([]);
    grant(1, { muteDeafen: true });
    const all = slash("/").result.current.options.map((option) => option.keyword);
    expect(all).toContain("/mute");
    expect(all).not.toContain("/kick");
    const filtered = slash("/un").result.current.options;
    expect(filtered.map((option) => option.keyword)).toEqual(["/unmute", "/undeaf"]);
    expect(filtered[0]?.insert).toBe("/unmute ");
    expect(filtered[0]?.tag).toBe("Built-in");
  });

  it("completes a person after the command, and keeps the command in the line", () => {
    grant(1, { muteDeafen: true });
    const { result } = slash("/mute An");
    expect(result.current.options.map((option) => option.keyword)).toEqual(["Anna"]);
    expect(result.current.options[0]?.group).toBe("People");
    expect(result.current.options[0]?.insert).toBe("/mute Anna ");
  });

  it("completes a channel for the second word of /move", () => {
    grant(1, { moveUsers: true });
    grant(2, { moveUsers: true });
    const { result } = slash("/move Anna Ra");
    expect(result.current.options.map((option) => option.keyword)).toEqual(["Raid"]);
    expect(result.current.options[0]?.group).toBe("Channels");
    expect(result.current.options[0]?.insert).toBe("/move Anna Raid ");
  });

  it("offers nothing for a command the admin may not use, or past its last argument", () => {
    expect(slash("/mute An").result.current.options).toEqual([]);
    grant(1, { muteDeafen: true });
    expect(slash("/mute Anna extra").result.current.options).toEqual([]);
  });

  it("reads the ban list while /unban is typed and offers its entries", async () => {
    grant(0, { ban: true });
    const open = vi.spyOn(api, "banListOpen");
    const close = vi.spyOn(api, "banListClose");
    const { result, unmount } = slash("/unban Mal");
    await waitFor(() => {
      expect(result.current.options.map((option) => option.keyword)).toEqual(["Mallory"]);
    });
    expect(result.current.options[0]?.group).toBe("Bans");
    expect(open).toHaveBeenCalledWith(1);
    unmount();
    expect(close).toHaveBeenCalledWith(1);
  });

  it("offers no bans when the server will not show its list", async () => {
    grant(0, { ban: true });
    const open = vi.spyOn(api, "banListOpen").mockRejectedValue(new Error("denied"));
    const { result } = slash("/unban Mal");
    await waitFor(() => {
      expect(open).toHaveBeenCalled();
    });
    expect(result.current.options).toEqual([]);
  });
});

describe("running a line (FR-10.33, FR-10.34)", () => {
  it("leaves lines that are not commands to the chat", () => {
    grant(1, { muteDeafen: true });
    const { result, setText } = slash("hello");
    expect(result.current.run("hello")).toBe(false);
    expect(setText).not.toHaveBeenCalled();
  });

  it("swallows a command without its right and keeps the text in the box", () => {
    const mute = vi.spyOn(api, "personSetServerMute");
    const { result, setText } = slash("/mute Anna");
    expect(result.current.run("/mute Anna")).toBe(true);
    expect(setText).not.toHaveBeenCalled();
    expect(mute).not.toHaveBeenCalled();
  });

  it("runs the command, empties the box and leaves a private line", async () => {
    grant(1, { muteDeafen: true });
    const mute = vi.spyOn(api, "personSetServerMute");
    const { result, setText } = slash("/mute Anna");
    act(() => {
      expect(result.current.run("/mute Anna")).toBe(true);
    });
    expect(setText).toHaveBeenCalledWith("");
    await waitFor(() => {
      expect(mute).toHaveBeenCalledWith(1, ANNA, true);
    });
    await waitFor(() => {
      expect(privateLinesFor(1, CHANNEL)).toHaveLength(1);
    });
  });

  it("shows a hint above the empty box when nothing matched, and drops it when typing goes on", async () => {
    grant(1, { muteDeafen: true });
    const { result, rerender } = slash("/mute Nobody");
    act(() => {
      result.current.run("/mute Nobody");
    });
    rerender({ text: "", off: false });
    await waitFor(() => {
      expect(result.current.notice).toBe('No one named "Nobody" is on this server right now.');
    });
    rerender({ text: "x", off: false });
    expect(result.current.notice).toBeNull();
  });

  it("asks which one was meant, and a pick runs the command and closes the list", async () => {
    grant(1, { muteDeafen: true });
    const mute = vi.spyOn(api, "personSetServerMute");
    const { result, rerender } = slash("/mute An");
    act(() => {
      result.current.run("/mute An");
    });
    rerender({ text: "", off: false });
    await waitFor(() => {
      expect(result.current.options.map((option) => option.keyword)).toEqual(["Anna"]);
    });
    act(() => {
      result.current.options[0]?.run?.();
    });
    await waitFor(() => {
      expect(mute).toHaveBeenCalledWith(1, ANNA, true);
    });
    expect(result.current.options).toEqual([]);
  });

  it("does nothing while disabled", () => {
    grant(1, { muteDeafen: true });
    const { result, setText } = slash("/mute Anna", true);
    expect(result.current.run("/mute Anna")).toBe(false);
    expect(setText).not.toHaveBeenCalled();
  });
});

describe("replaceLastWord", () => {
  it("replaces the word being typed and adds a space", () => {
    expect(replaceLastWord("/mute An", "Anna")).toBe("/mute Anna ");
    expect(replaceLastWord("/mu", "/mute")).toBe("/mute ");
    expect(replaceLastWord("/move Anna Ra", "Raid")).toBe("/move Anna Raid ");
  });
});
