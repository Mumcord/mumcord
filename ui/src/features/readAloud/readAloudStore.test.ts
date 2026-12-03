import { describe, expect, it } from "vitest";
import type { ReadAloudStatus } from "../../api";
import { readingKey, readingMark } from "./readAloudStore";

const lobby = (id: string) => readingKey(1, "channel:10", id);
const pm = (id: string) => readingKey(1, "private:alex", id);

function status(speaking: string | null, waiting: (string | null)[]): ReadAloudStatus {
  return { availability: "available", silenced: null, speaking, waiting };
}

describe("readingMark", () => {
  it("marks the message being read", () => {
    expect(readingMark(status(lobby("a"), []), lobby("a"))).toEqual({ kind: "speaking" });
    expect(readingMark(status(lobby("a"), []), lobby("b"))).toBeNull();
  });

  it("counts what waits behind the last waiting message of its chat", () => {
    const now = status(lobby("a"), [lobby("b"), lobby("c"), pm("x"), null]);
    expect(readingMark(now, lobby("b"))).toEqual({ kind: "waiting", more: 0 });
    // Mockup state 3: "Waiting to be read · 2 more in queue" (a private message and an event).
    expect(readingMark(now, lobby("c"))).toEqual({ kind: "waiting", more: 2 });
    expect(readingMark(now, pm("x"))).toEqual({ kind: "waiting", more: 1 });
  });

  it("keeps messages of another server apart", () => {
    const now = status(null, [readingKey(2, "channel:10", "b")]);
    expect(readingMark(now, lobby("b"))).toBeNull();
  });
});
