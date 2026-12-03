import { describe, expect, it } from "vitest";
import type { LocalSearchHit, RemoteSearchHit } from "../../../bindings/commands";
import { checkQuery, highlightParts, mergeHits } from "./searchModel";

function local(id: string, sentAt: string, refKey: string): LocalSearchHit {
  return { messageId: id, senderName: "Ann", senderCertHash: null, sentAt, excerpt: "x", refKey };
}

function remote(sentAt: string, refKey: string): RemoteSearchHit {
  return {
    refKey,
    sentAt,
    sentAtMs: Date.parse(sentAt),
    senderName: "Ann",
    senderCertHash: null,
    excerpt: "x",
  };
}

describe("checkQuery", () => {
  it("leaves out short words and needs one of at least 3 characters", () => {
    expect(checkQuery("I am here")).toEqual({ kind: "ok", terms: ["here"] });
    expect(checkQuery("hi")).toEqual({ kind: "tooShort" });
    expect(checkQuery("東京都")).toEqual({ kind: "ok", terms: ["東京都"] });
  });

  it("refuses more than 8 words or 128 bytes", () => {
    expect(checkQuery("one two six ten red big old new hot").kind).toBe("tooLong");
    expect(checkQuery("x".repeat(129)).kind).toBe("tooLong");
  });
});

describe("mergeHits", () => {
  it("lists everything newest first and shows a stored message once", () => {
    const rows = mergeHits(
      [local("7", "2026-12-01T10:00:00Z", "aa")],
      [
        {
          holder: 9,
          holderName: "Bot",
          hits: [remote("2026-12-01T10:00:03Z", "aa"), remote("2026-11-01T10:00:00Z", "bb")],
        },
      ],
    );
    expect(rows.map((r) => r.kind)).toEqual(["local", "remote"]);
    expect(rows[1]?.hit.refKey).toBe("bb");
  });
});

describe("highlightParts", () => {
  it("marks every match ignoring case", () => {
    expect(highlightParts("Pizza and pizza", ["PIZZA"])).toEqual([
      { text: "Pizza", match: true },
      { text: " and ", match: false },
      { text: "pizza", match: true },
    ]);
  });
});
