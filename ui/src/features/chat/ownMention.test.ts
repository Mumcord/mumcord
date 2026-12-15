import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatMessage } from "../../api";
import type { MockApi } from "../../api";

function message(body: string, patch: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id: "1",
    conversation: { kind: "channel", channelId: 1 },
    senderName: "Anna",
    senderCertHash: null,
    senderSession: 2,
    own: false,
    sentAt: new Date().toISOString(),
    body,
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

let api: MockApi;
let getServerState: typeof import("../channels/serverStore").getServerState;
let selfUser: typeof import("../channels/serverStore").selfUser;
let resetAll: () => void;
let isGroupMention: typeof import("./ownMention").isGroupMention;
let isMention: typeof import("./ownMention").isMention;
let ownMentionNames: typeof import("./ownMention").ownMentionNames;

beforeEach(async () => {
  // The module remembers earlier names and subscribes once; every test starts it fresh.
  vi.resetModules();
  ({ getServerState, selfUser } = await import("../channels/serverStore"));
  const utils = await import("../channels/testUtils");
  ({ isGroupMention, isMention, ownMentionNames } = await import("./ownMention"));
  resetAll = utils.resetAll;
  api = await utils.connectedMock({ bindStore: true });
});

afterEach(() => {
  resetAll();
});

describe("mentions of the user", () => {
  it("counts a message that names the user, but never the user's own message", () => {
    const me = selfUser(getServerState())?.name ?? "";
    expect(me).not.toBe("");
    expect(isMention(message(`hello @${me}`), 1)).toBe(true);
    expect(isMention(message(`hello @${me}`, { own: true }), 1)).toBe(false);
    expect(isMention(message("hello everyone"), 1)).toBe(false);
  });

  it("keeps counting an earlier name after the user was renamed", () => {
    const self = selfUser(getServerState());
    if (!self) throw new Error("the mock has no own user");
    // Tracking starts with the first question about the user's names.
    expect(ownMentionNames()).toEqual([self.name]);
    api.mock.upsertUser({ ...self, name: "Renamed" });
    expect(ownMentionNames()).toEqual(["Renamed", self.name]);
    expect(isMention(message(`ping @${self.name}`), 1)).toBe(true);
    expect(isMention(message("ping @Renamed"), 1)).toBe(true);
  });

  it("forgets earlier names after a fresh sync with the server", async () => {
    const self = selfUser(getServerState());
    if (!self) throw new Error("the mock has no own user");
    ownMentionNames();
    api.mock.upsertUser({ ...self, name: "Renamed" });
    expect(ownMentionNames()).toContain(self.name);
    api.mock.loseConnection();
    api.mock.completeReconnect();
    await Promise.resolve();
    expect(ownMentionNames()).not.toContain(self.name);
  });

  it("counts @all in a channel message, but not in a private chat", () => {
    expect(isGroupMention(message("hi @all"), 1)).toBe(true);
    expect(
      isGroupMention(message("hi @all", { conversation: { kind: "private", certHash: "x" } }), 1),
    ).toBe(false);
    expect(isMention(message("hi @all"), 1)).toBe(true);
  });

  it("counts @channel only for the channel the user is in", () => {
    const own = selfUser(getServerState())?.channelId ?? 1;
    expect(
      isGroupMention(
        message("hi @channel", { conversation: { kind: "channel", channelId: own } }),
        1,
      ),
    ).toBe(true);
    expect(
      isGroupMention(
        message("hi @channel", { conversation: { kind: "channel", channelId: own + 100 } }),
        1,
      ),
    ).toBe(false);
  });
});
