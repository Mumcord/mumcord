import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { EmojiText } from "./EmojiText";
import { emojiParts } from "./emojiText";

describe("emojiParts", () => {
  it("splits text into runs of text and bundled emoji", () => {
    expect(emojiParts("Patch is out! 🎉 now")).toEqual(["Patch is out! ", { emoji: "🎉" }, " now"]);
    expect(emojiParts("plain")).toEqual(["plain"]);
  });

  it("keeps a skin-toned emoji as one picture", () => {
    expect(emojiParts("👍🏽")).toEqual([{ emoji: "👍🏽" }]);
  });
});

describe("EmojiText", () => {
  it("draws bundled emoji as local pictures and never parses HTML", () => {
    const { container } = render(<EmojiText text={"<b>hi</b> 🎉"} />);
    const img = container.querySelector("img.emoji");
    expect(img?.getAttribute("src")).toBe("/emoji/1f389.webp");
    expect(img?.getAttribute("alt")).toBe("party popper");
    expect(img?.getAttribute("data-emoji")).toBe("🎉");
    expect(container.querySelector("b")).toBeNull();
    expect(container.textContent).toBe("<b>hi</b> ");
  });
});
