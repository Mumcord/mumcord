import type { TFunction } from "i18next";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createMockApi,
  setApi,
  type ChatMessage,
  type MockApi,
  type ReadAloudSettings,
  type User,
} from "../../api";
import phrases from "../../locales/en/speech.json";
import { readMessageAloud, readsAloud } from "./readMessage";
import { resetReadAloudStore, setReadAloudSettings, setReadAloudStatus } from "./readAloudStore";

const world = vi.hoisted(() => ({
  voiceServer: 1,
  ownChannel: 10,
  users: new Map<number, Partial<User>>(),
  mention: false,
  blocked: false,
  conversationMuted: false,
  serverMuted: false,
}));

vi.mock("../channels", () => ({
  getVoiceServerId: () => world.voiceServer,
  getServerStateOf: () => ({
    selfSession: 1,
    users: new Map([[1, { session: 1, channelId: world.ownChannel }], ...world.users]),
  }),
}));
vi.mock("../chat", () => ({ isMention: () => world.mention }));
vi.mock("../blocking/blockedStore", () => ({ isBlocked: () => world.blocked }));
vi.mock("../messages/conversationsStore", () => ({
  isConversationMuted: () => world.conversationMuted,
}));
vi.mock("../servers/store", () => ({
  getServersState: () => ({ servers: [{ id: 1, notificationsMuted: world.serverMuted }] }),
}));

const t = ((key: keyof typeof phrases, values: Record<string, string> = {}) =>
  phrases[key].replace(
    /\{\{(\w+)\}\}/g,
    (_, name: string) => values[name] ?? "",
  )) as never as TFunction<"speech">;

const SETTINGS: ReadAloudSettings = {
  enabled: true,
  channelChat: true,
  privateMessages: true,
  mentionsOnly: false,
  joins: true,
  shares: false,
  systemMessages: false,
  voice: null,
  speedPercent: 100,
  volumePercent: 70,
  senderName: true,
  shortenLong: true,
};

function message(patch: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id: "m1",
    conversation: { kind: "channel", channelId: 10 },
    senderName: "Alex",
    senderCertHash: "alex-cert",
    senderSession: 2,
    own: false,
    sentAt: "2026-12-03T10:00:00Z",
    body: "see you in five",
    dismissedPreviews: [],
    syncedFrom: null,
    passedOn: false,
    file: null,
    editedAt: null,
    deletedAt: null,
    quoteKeys: [],
    pending: null,
    reported: null,
    reactions: [],
    ...patch,
  };
}

const PRIVATE = { kind: "private", certHash: "alex-cert" } as const;
const OTHER_CHANNEL = { kind: "channel", channelId: 99 } as const;

let api: MockApi;

beforeEach(() => {
  api = createMockApi();
  setApi(api);
  Object.assign(world, {
    voiceServer: 1,
    ownChannel: 10,
    users: new Map([[2, { session: 2, localMute: false, bot: null }]]),
    mention: false,
    blocked: false,
    conversationMuted: false,
    serverMuted: false,
  });
  setReadAloudSettings(SETTINGS);
  setReadAloudStatus({ availability: "available", silenced: null, speaking: null, waiting: [] });
});

afterEach(() => {
  resetReadAloudStore();
  setApi(undefined);
});

describe("readsAloud", () => {
  it("reads the own channel and private messages, not while off", () => {
    expect(readsAloud(message(), 1)).toBe(true);
    expect(readsAloud(message({ conversation: PRIVATE }), 1)).toBe(true);
    setReadAloudSettings({ ...SETTINGS, enabled: false });
    expect(readsAloud(message(), 1)).toBe(false);
  });

  it("follows the two chat options", () => {
    setReadAloudSettings({ ...SETTINGS, privateMessages: false });
    expect(readsAloud(message({ conversation: PRIVATE }), 1)).toBe(false);
    expect(readsAloud(message(), 1)).toBe(true);
    setReadAloudSettings({ ...SETTINGS, channelChat: false });
    expect(readsAloud(message(), 1)).toBe(false);
  });

  it("reads other channels and servers only on a mention", () => {
    expect(readsAloud(message({ conversation: OTHER_CHANNEL }), 1)).toBe(false);
    world.voiceServer = 2;
    expect(readsAloud(message(), 1)).toBe(false);
    world.mention = true;
    expect(readsAloud(message({ conversation: OTHER_CHANNEL }), 1)).toBe(true);
  });

  it("reads only mentions while 'Only messages that mention me' is on", () => {
    setReadAloudSettings({ ...SETTINGS, mentionsOnly: true });
    expect(readsAloud(message(), 1)).toBe(false);
    expect(readsAloud(message({ conversation: PRIVATE }), 1)).toBe(false);
    world.mention = true;
    expect(readsAloud(message(), 1)).toBe(true);
    expect(readsAloud(message({ conversation: PRIVATE }), 1)).toBe(true);
  });

  it("never reads own, history, edited, bot, plugin card or muted messages", () => {
    expect(readsAloud(message({ own: true }), 1)).toBe(false);
    expect(readsAloud(message({ syncedFrom: "peer" }), 1)).toBe(false);
    expect(readsAloud(message({ editedAt: "2026-12-03T10:01:00Z" }), 1)).toBe(false);
    expect(readsAloud(message({ deletedAt: "2026-12-03T10:01:00Z" }), 1)).toBe(false);
    expect(readsAloud(message({ body: '<div data-mumcord-card="1">Deploy</div>' }), 1)).toBe(false);
    world.users.set(2, { session: 2, localMute: true, bot: null });
    expect(readsAloud(message(), 1)).toBe(false);
    world.users.set(2, { session: 2, localMute: false, bot: { software: "Mumbot" } as never });
    expect(readsAloud(message(), 1)).toBe(false);
    world.users.set(2, { session: 2, localMute: false, bot: null });
    world.blocked = true;
    expect(readsAloud(message(), 1)).toBe(false);
    world.blocked = false;
    world.conversationMuted = true;
    expect(readsAloud(message(), 1)).toBe(false);
    world.conversationMuted = false;
    world.serverMuted = true;
    expect(readsAloud(message(), 1)).toBe(false);
  });

  it("leaves the announcement to the screen reader while silenced or unavailable", () => {
    setReadAloudStatus({
      availability: "available",
      silenced: "doNotDisturb",
      speaking: null,
      waiting: [],
    });
    expect(readsAloud(message(), 1)).toBe(false);
    setReadAloudStatus({
      availability: "notInstalled",
      silenced: null,
      speaking: null,
      waiting: [],
    });
    expect(readsAloud(message(), 1)).toBe(false);
  });
});

describe("readMessageAloud", () => {
  it("hands the spoken line with the sender to the engine", () => {
    const say = vi.spyOn(api, "readAloudSay");
    readMessageAloud(message(), 1, t);
    readMessageAloud(message({ conversation: PRIVATE, body: "hi" }), 1, t);
    const line = { serverId: 1, sender: "alex-cert", names: ["Alex"], burst: null };
    expect(say.mock.calls).toEqual([
      [{ ...line, line: "Alex: see you in five", id: "1|channel:10|m1" }],
      [{ ...line, line: "Alex, private: hi", id: "1|private:alex-cert|m1" }],
    ]);
  });

  it("reads a server message as such, only with its switch and on the voice server", () => {
    const say = vi.spyOn(api, "readAloudSay");
    const fromServer = message({
      senderName: "",
      senderCertHash: null,
      senderSession: null,
      body: "Restart in <b>5</b> minutes",
    });
    expect(readsAloud(fromServer, 1)).toBe(false);
    setReadAloudSettings({ ...SETTINGS, systemMessages: true, channelChat: false });
    expect(readsAloud(fromServer, 2)).toBe(false);
    readMessageAloud(fromServer, 1, t);
    expect(say.mock.calls).toEqual([
      [
        {
          serverId: 1,
          sender: null,
          names: [],
          line: "Server message: Restart in 5 minutes",
          id: "1|channel:10|m1",
          burst: null,
        },
      ],
    ]);
  });

  it("hands nothing for messages that are not read", () => {
    const say = vi.spyOn(api, "readAloudSay");
    readMessageAloud(message({ own: true }), 1, t);
    readMessageAloud(message({ body: "\u200B" }), 1, t);
    expect(say).not.toHaveBeenCalled();
  });
});
