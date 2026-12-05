import { describe, expect, it } from "vitest";
import { completeShortcode, findEmojiQuery, resolveShortcode } from "./suggest";

describe("emoji suggestions", () => {
  it("opens only for : at a word start with two letters", () => {
    expect(findEmojiQuery("Nice work :t", 12)).toBeNull();
    expect(findEmojiQuery(":thu", 4)).toEqual({ start: 0, query: "thu" });
    expect(findEmojiQuery("hi :thu", 7)).toEqual({ start: 3, query: "thu" });
    expect(findEmojiQuery("10:30", 5)).toBeNull();
    expect(findEmojiQuery("see `a :thu", 11)).toBeNull();
    expect(findEmojiQuery("```\n:thu", 8)).toBeNull();
    expect(findEmojiQuery("http://x :ab", 12)).toEqual({ start: 9, query: "ab" });
  });

  it("replaces complete shortcodes and aliases", () => {
    expect(completeShortcode(":thumbs_up:", 11, 0)).toEqual({ text: "👍", caret: 2 });
    expect(completeShortcode("ok :+1:", 7, 3)?.text).toBe("ok 👍🏽");
    expect(completeShortcode(":nothing_here:", 14, 0)).toBeNull();
    expect(resolveShortcode("heart", 0)).toBe("❤️");
  });
});
