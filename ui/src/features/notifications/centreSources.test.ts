import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatMessage, MumcordApi, WatchParty } from "../../api";
import { getCentreState, resetCentre } from "./centreStore";
import {
  bindCentreSources,
  clearUpdateReady,
  recordIncoming,
  recordUpdateReady,
} from "./centreSources";

const world = vi.hoisted(() => ({
  blocked: false,
  mention: false,
  reply: false,
  card: null as { title?: string } | null,
  theme: false,
  selfChannel: 5,
  ended: null as null | ((event: { end: { serverId: number }; text: string }) => void),
}));

vi.mock("../blocking/blockedStore", () => ({ isBlocked: () => world.blocked }));
vi.mock("../channels", () => ({
  getServerStateOf: () => ({
    selfSession: 1,
    users: new Map([
      [1, { name: "Me", certHash: null, channelId: world.selfChannel }],
      [2, { name: "Anna", certHash: "abc", channelId: 5 }],
    ]),
  }),
  selfUser: (s: { selfSession: number; users: Map<number, unknown> }) => s.users.get(s.selfSession),
}));
vi.mock("../chat/cards", () => ({
  extractCards: () => ({ cards: world.card ? [world.card] : [] }),
}));
vi.mock("../chat/ownMention", () => ({
  isGroupMention: () => false,
  isMention: () => world.mention,
  isReplyMention: () => world.reply,
}));
vi.mock("../chat/reply", () => ({ messageText: (m: ChatMessage) => m.body }));
vi.mock("../chat/serverSender", () => ({ senderLabel: (m: ChatMessage) => m.senderName }));
vi.mock("../servers/endedEvents", () => ({
  subscribeEndedHidden: (handler: typeof world.ended) => {
    world.ended = handler;
    return () => {
      world.ended = null;
    };
  },
}));
vi.mock("../plugins/notifications", () => ({ bindPluginNotices: () => () => undefined }));
vi.mock("../../theme/shareCodec", () => ({ findThemeCode: () => (world.theme ? "code" : null) }));

function message(over: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id: "m1",
    own: false,
    senderName: "Anna",
    senderCertHash: "abc",
    body: "hello",
    sentAt: new Date().toISOString(),
    conversation: { kind: "user", session: 2 },
    ...over,
  } as unknown as ChatMessage;
}

beforeEach(() => {
  resetCentre();
  world.blocked = false;
  world.mention = false;
  world.reply = false;
  world.card = null;
  world.theme = false;
  world.selfChannel = 5;
});

describe("recordIncoming", () => {
  it("collects nothing from the user's own or blocked senders", () => {
    world.mention = true;
    recordIncoming(message({ own: true }), 1, false);
    world.blocked = true;
    recordIncoming(message(), 1, false);
    expect(getCentreState().items).toEqual([]);
  });

  it("collects a reply with a capped one-line excerpt", () => {
    world.reply = true;
    recordIncoming(message({ body: `${"word ".repeat(100)}\nend` }), 1, false);
    const [item] = getCentreState().items;
    expect(item).toMatchObject({ kind: "reply", read: false });
    if (item?.kind !== "reply") throw new Error("not a reply");
    expect(item.excerpt.endsWith("…")).toBe(true);
    expect(item.excerpt).not.toContain("\n");
  });

  it("collects a mention as read when the chat is on screen", () => {
    world.mention = true;
    recordIncoming(message({ sentAt: "not a date" }), 1, true);
    expect(getCentreState().items[0]).toMatchObject({ kind: "mention", read: true });
  });

  it("makes a card or theme sent privately an invite, but not one in a channel", () => {
    world.card = { title: "Game night" };
    recordIncoming(message(), 1, false);
    expect(getCentreState().items[0]).toMatchObject({
      kind: "invite",
      invite: "card",
      excerpt: "Game night",
    });
    world.card = null;
    world.theme = true;
    recordIncoming(message({ id: "m2" }), 1, false);
    expect(getCentreState().items).toContainEqual(expect.objectContaining({ invite: "theme" }));
    recordIncoming(
      message({ id: "m3", conversation: { kind: "channel", channelId: 1 } }),
      1,
      false,
    );
    expect(getCentreState().items).toHaveLength(2);
  });
});

describe("update entry", () => {
  it("replaces an older version, keeps the same one, and goes when cleared", () => {
    recordUpdateReady("1.0.0", "https://example.org/1");
    const first = getCentreState().items[0];
    recordUpdateReady("1.0.0", "https://example.org/1");
    expect(getCentreState().items[0]).toBe(first);
    recordUpdateReady("1.1.0", "https://example.org/2");
    expect(getCentreState().items).toEqual([expect.objectContaining({ version: "1.1.0" })]);
    clearUpdateReady();
    expect(getCentreState().items).toEqual([]);
  });
});

describe("bindCentreSources", () => {
  type Handler = (payload: never) => void;
  let handlers: Map<string, Handler>;
  let stop: () => void;

  const fire = (name: string, payload: unknown) => {
    handlers.get(name)?.(payload as never);
  };
  const party = (over: Partial<WatchParty> = {}): WatchParty =>
    ({ channelId: 5, joined: false, participants: [2], ...over }) as unknown as WatchParty;

  beforeEach(() => {
    handlers = new Map();
    const api = {
      on: (name: string, handler: Handler) => {
        handlers.set(name, handler);
        return () => undefined;
      },
    } as unknown as MumcordApi;
    stop = bindCentreSources(api);
  });

  afterEach(() => {
    stop();
  });

  it("invites to a watch party in the own channel once, and withdraws it when joined", () => {
    fire("watchPartyChanged", { serverId: 1, party: party() });
    fire("watchPartyChanged", { serverId: 1, party: party() });
    expect(getCentreState().items).toEqual([
      expect.objectContaining({ invite: "watchParty", sender: "Anna", channelId: 5 }),
    ]);
    fire("watchPartyChanged", { serverId: 1, party: party({ joined: true }) });
    expect(getCentreState().items).toEqual([]);
  });

  it("ignores a watch party in another channel or from a blocked person", () => {
    fire("watchPartyChanged", { serverId: 1, party: party({ channelId: 9 }) });
    fire("watchPartyChanged", { serverId: 1, party: null });
    world.blocked = true;
    fire("watchPartyChanged", { serverId: 2, party: party() });
    expect(getCentreState().items).toEqual([]);
  });

  it("invites to a newly started screen share and removes it when it ends", () => {
    fire("screenSharesChanged", { serverId: 1, shares: [{ session: 1 }, { session: 2 }] });
    fire("screenSharesChanged", { serverId: 1, shares: [{ session: 1 }, { session: 2 }] });
    expect(getCentreState().items).toEqual([
      expect.objectContaining({ invite: "screenShare", session: 2, sender: "Anna" }),
    ]);
    fire("screenSharesChanged", { serverId: 1, shares: [] });
    expect(getCentreState().items).toEqual([]);
  });

  it("does not invite to a share of a blocked person", () => {
    world.blocked = true;
    fire("screenSharesChanged", { serverId: 1, shares: [{ session: 2 }] });
    expect(getCentreState().items).toEqual([]);
  });

  it("drops live invites of a server that disconnects, but keeps messages", () => {
    world.mention = true;
    recordIncoming(message(), 1, false);
    fire("watchPartyChanged", { serverId: 1, party: party() });
    fire("connectionStateChanged", { serverId: 1, state: { state: "connected" } });
    expect(getCentreState().items).toHaveLength(2);
    fire("connectionStateChanged", { serverId: 1, state: { state: "disconnected" } });
    expect(getCentreState().items).toEqual([expect.objectContaining({ kind: "mention" })]);
  });

  it("keeps a connection banner that hid itself unseen", () => {
    world.ended?.({ end: { serverId: 3 }, text: "Connection lost" });
    expect(getCentreState().items).toEqual([
      expect.objectContaining({ kind: "connection", serverId: 3, text: "Connection lost" }),
    ]);
  });
});
