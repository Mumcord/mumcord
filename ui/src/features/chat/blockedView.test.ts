import { describe, expect, it } from "vitest";
import type { ChatMessage } from "../../api";
import { blockedView } from "./blockedView";
import type { ConversationLog } from "./chatStore";

function message(id: string, patch: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id,
    conversation: { kind: "channel", channelId: 1 },
    senderName: id === "b" ? "Blocked" : "Anna",
    senderCertHash: null,
    senderSession: null,
    own: false,
    sentAt: new Date().toISOString(),
    body: id,
    dismissedPreviews: [],
    syncedFrom: null,
    passedOn: false,
    editedAt: null,
    deletedAt: null,
    quoteKeys: [],
    pending: null,
    reported: null,
    reactions: [],
    file: null,
    ...patch,
  };
}

const log = (messages: ChatMessage[]): ConversationLog => ({
  messages,
  loaded: true,
  loading: false,
  hasMore: false,
  loadFailed: false,
  syncing: false,
  syncResult: null,
  syncFailed: false,
});
const isBlocked = (m: ChatMessage) => m.senderName === "Blocked";
const channel = { kind: "channel", channelId: 1 } as const;

describe("blockedView", () => {
  it("leaves the log alone when nobody in it is blocked", () => {
    const l = log([message("a")]);
    expect(blockedView(l, channel, isBlocked, "hide")).toEqual({ log: l, collapsedIds: undefined });
  });

  it("collapses a blocked person's channel messages when asked to", () => {
    const l = log([message("a"), message("b")]);
    const view = blockedView(l, channel, isBlocked, "collapse");
    expect(view.log).toBe(l);
    expect([...(view.collapsedIds ?? [])]).toEqual(["b"]);
  });

  it("hides them when asked to", () => {
    const view = blockedView(log([message("a"), message("b")]), channel, isBlocked, "hide");
    expect(view.log.messages.map((m) => m.id)).toEqual(["a"]);
    expect(view.collapsedIds).toBeUndefined();
  });

  it("never shows a blocked person's private messages, even in collapse mode", () => {
    const view = blockedView(
      log([message("a"), message("b")]),
      { kind: "private", certHash: "x" },
      isBlocked,
      "collapse",
    );
    expect(view.log.messages.map((m) => m.id)).toEqual(["a"]);
  });

  it("keeps the user's own messages whatever the block says", () => {
    const view = blockedView(log([message("b", { own: true })]), channel, isBlocked, "hide");
    expect(view.log.messages).toHaveLength(1);
  });
});
