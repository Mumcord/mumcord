import { beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi } from "../../api";
import { quickReactions, recordEmojiUse, setSkinTone, usageCount } from "./usage";

let api: MockApi;

beforeEach(() => {
  api = createMockApi({ seed: "ready" });
  setApi(api);
});

describe("quickReactions", () => {
  const use = (emoji: string, reactionUses: number, lastUsedAt: number | null = null) => ({
    emoji,
    textUses: 0,
    reactionUses,
    lastUsedAt,
  });

  it("starts from the defaults when nothing was used as a reaction", () => {
    expect(quickReactions([])).toEqual(["👍", "❤️", "😂", "😮", "😢", "🎉"]);
  });

  it("puts the most used reactions first and fills up with defaults", () => {
    const row = quickReactions([use("🔥", 5), use("👍", 9), use("🙈", 0)]);
    expect(row).toHaveLength(6);
    expect(row.slice(0, 2)).toEqual(["👍", "🔥"]);
    expect(row).not.toContain("🙈");
    expect(new Set(row).size).toBe(6);
  });

  it("breaks ties by the most recent use", () => {
    expect(quickReactions([use("🔥", 2, 10), use("🙈", 2, 20)]).slice(0, 2)).toEqual(["🙈", "🔥"]);
  });
});

describe("recording use", () => {
  it("counts a use, saves it and ignores text that is not a bundled emoji", () => {
    const save = vi.spyOn(api, "emojiUse");
    const before = usageCount("🎉");
    recordEmojiUse("🎉", false);
    recordEmojiUse("🎉", true);
    expect(usageCount("🎉")).toBe(before + 2);
    expect(save).toHaveBeenCalledWith("🎉", false);
    expect(save).toHaveBeenCalledWith("🎉", true);
    save.mockClear();
    recordEmojiUse("not an emoji", false);
    expect(save).not.toHaveBeenCalled();
  });

  it("keeps counting when saving fails and logs it", async () => {
    vi.spyOn(api, "emojiUse").mockRejectedValue(new Error("db"));
    const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
    recordEmojiUse("🎉", false);
    await vi.waitFor(() => {
      expect(log).toHaveBeenCalledWith("saving emoji usage failed", expect.any(Error));
    });
  });
});

describe("setSkinTone", () => {
  it("stores the tone in the settings", async () => {
    await setSkinTone(4);
    expect((await api.settingsGet()).emojiSkinTone).toBe(4);
  });
});
