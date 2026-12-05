import { describe, expect, it } from "vitest";
import {
  byShortcode,
  emojiName,
  lookup,
  normalizeEmoji,
  pictureUrl,
  searchEmoji,
  withTone,
} from "./data";
import { emojify } from "./emojiText";
import { selectedText } from "../chat/selectionText";

describe("emoji data", () => {
  it("knows shortcodes, tones and names", () => {
    const thumbs = byShortcode("thumbs_up");
    expect(thumbs?.seq).toBe("👍");
    expect(thumbs && withTone(thumbs, 3)).toBe("👍🏽");
    expect(emojiName("👍🏽", "en")).toBe("thumbs up: medium skin tone");
    expect(byShortcode("keycap_hash")?.seq).toBe("#️⃣");
  });

  it("normalizes to the fully-qualified form", () => {
    expect(normalizeEmoji("❤")).toBe("❤️");
    expect(normalizeEmoji("ab")).toBeNull();
    expect(normalizeEmoji("👍👍")).toBeNull();
    expect(lookup("👍🏽")?.tone).toBe(3);
  });

  it("builds local picture paths without U+FE0F", () => {
    expect(pictureUrl("❤️")).toBe("/emoji/2764.webp");
    expect(pictureUrl("👍🏽")).toBe("/emoji/1f44d_1f3fd.webp");
  });

  it("searches shortcodes, names and keywords", () => {
    expect(searchEmoji("party", "en", 5).map((h) => h.emoji.seq)).toContain("🎉");
    expect(searchEmoji("thu", "en", 5)[0]?.emoji.seq).toBe("👍");
    expect(searchEmoji("thumbs", "de", 5).map((h) => h.emoji.seq)).toContain("👍");
    expect(searchEmoji("xyzzy", "en", 5)).toEqual([]);
  });
});

describe("emojify", () => {
  it("replaces bundled emoji outside code with local pictures", () => {
    const html = emojify("Patch 0.12 is out! 🎉 <code>🎉</code>", "en");
    expect(html).toContain('<img class="emoji" src="/emoji/1f389.webp" alt="party popper"');
    expect(html).toContain("<code>🎉</code>");
    expect(emojify("plain text", "en")).toBe("plain text");
  });

  it("copies the emoji character", () => {
    const root = document.createElement("div");
    root.innerHTML = emojify("Yes 👍🏽!", "en");
    document.body.append(root);
    const range = document.createRange();
    range.selectNodeContents(root);
    const selection = window.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
    expect(selectedText(selection, root)).toBe("Yes 👍🏽!");
    root.remove();
  });
});
