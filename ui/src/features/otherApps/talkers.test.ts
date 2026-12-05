import { describe, expect, it } from "vitest";
import type { User } from "../../api";
import type { ServerState } from "../channels/serverStore";
import { NOBODY, sameApp, talkersFor } from "./talkers";

const SELF = 1;
const HERE = 0;
const ELSEWHERE = 5;

function user(session: number, channelId: number, extra: Partial<User> = {}): User {
  return {
    session,
    channelId,
    localMute: false,
    selfDeaf: false,
    serverDeaf: false,
    ...extra,
  } as User;
}

function state(talking: number[], users: User[], self: Partial<User> = {}): ServerState {
  return {
    selfSession: SELF,
    users: new Map([user(SELF, HERE, self), ...users].map((u) => [u.session, u])),
    talking: new Set(talking),
  } as unknown as ServerState;
}

describe("talkers for lowering other apps (FR-28.3 – FR-28.6)", () => {
  it("reports other people and the user separately", () => {
    expect(talkersFor(state([], [user(2, HERE)]))).toEqual({ others: false, me: false });
    expect(talkersFor(state([SELF], []))).toEqual({ others: false, me: true });
    expect(talkersFor(state([2, 3], [user(2, HERE), user(3, HERE)]))).toEqual({
      others: true,
      me: false,
    });
  });

  it("ignores other channels and locally muted people", () => {
    expect(talkersFor(state([2], [user(2, ELSEWHERE)]))).toEqual(NOBODY);
    expect(talkersFor(state([3], [user(3, HERE, { localMute: true })]))).toEqual(NOBODY);
  });

  it("reports nobody while deafened or not connected", () => {
    const users = [user(2, HERE)];
    expect(talkersFor(state([2, SELF], users, { selfDeaf: true }))).toEqual(NOBODY);
    expect(talkersFor(state([2], users, { serverDeaf: true }))).toEqual(NOBODY);
    expect(talkersFor({ ...state([2], users), selfSession: null })).toEqual(NOBODY);
  });
});

describe("app names", () => {
  it("match ignoring case and .exe", () => {
    expect(sameApp("Spotify.exe", "spotify")).toBe(true);
    expect(sameApp("Firefox", "firefox")).toBe(true);
    expect(sameApp("spot", "spotify")).toBe(false);
    expect(sameApp(" ", " ")).toBe(false);
  });
});
