import { renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from "vitest";
import { createMockApi, setApi, type ChatMessage, type MockApi } from "../../../api";
import { reportMention, usePluginMentions } from "./pluginMentions";

const state = vi.hoisted(() => ({
  blocked: false,
  mention: true,
  listener: null as null | ((message: unknown, serverId: number) => void),
  unsubscribe: vi.fn(),
}));
vi.mock("../../blocking/blockedStore", () => ({ isBlocked: () => state.blocked }));
vi.mock("../../chat/ownMention", () => ({ isMention: () => state.mention }));
vi.mock("../../chat/chatStore", () => ({
  subscribeIncoming: (listener: (message: unknown, serverId: number) => void) => {
    state.listener = listener;
    return state.unsubscribe;
  },
}));

let api: MockApi;
let mentioned: MockInstance<MockApi["pluginsMentioned"]>;

function message(change: Partial<ChatMessage> = {}): ChatMessage {
  return {
    own: false,
    senderSession: 7,
    senderCertHash: null,
    senderName: "Mia",
    ...change,
  } as ChatMessage;
}

beforeEach(() => {
  state.blocked = false;
  state.mention = true;
  state.unsubscribe.mockClear();
  api = createMockApi();
  setApi(api);
  mentioned = vi.spyOn(api, "pluginsMentioned");
});

afterEach(() => {
  vi.restoreAllMocks();
  setApi(undefined);
});

describe("reportMention", () => {
  it("tells the plugins who mentioned the user, and only that", () => {
    reportMention(message(), 3);
    expect(mentioned).toHaveBeenCalledExactlyOnceWith(3, 7);
  });

  it("ignores own messages, messages without a sender and blocked senders", () => {
    reportMention(message({ own: true }), 3);
    reportMention(message({ senderSession: null }), 3);
    state.blocked = true;
    reportMention(message(), 3);
    expect(mentioned).not.toHaveBeenCalled();
  });

  it("ignores messages that do not mention the user", () => {
    state.mention = false;
    reportMention(message(), 3);
    expect(mentioned).not.toHaveBeenCalled();
  });

  it("logs a failed report without the message", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    mentioned.mockRejectedValue(new Error("stopped"));
    reportMention(message(), 3);
    await vi.waitFor(() => {
      expect(error).toHaveBeenCalledWith(
        "Telling the plugins about a mention failed",
        expect.any(Error),
      );
    });
  });
});

describe("usePluginMentions", () => {
  it("reports incoming messages while mounted and stops on unmount", () => {
    const { unmount } = renderHook(() => {
      usePluginMentions();
    });
    state.listener?.(message(), 9);
    expect(mentioned).toHaveBeenCalledWith(9, 7);
    unmount();
    expect(state.unsubscribe).toHaveBeenCalledTimes(1);
  });
});
