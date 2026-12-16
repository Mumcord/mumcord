import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { EngineError } from "../../api";
import { applyLanguage, i18n } from "../../i18n";
import { describeFollowError } from "./errors";

beforeEach(async () => {
  await applyLanguage("en");
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe("describeFollowError", () => {
  const t = () => i18n.getFixedT("en", "follow");

  it.each([
    ["permissionDenied", "The server doesn't allow you to follow this channel."],
    ["listenerLimitReached", "You can't follow more channels on this server."],
    ["serverTooOld", "This server is too old for following channels"],
    ["notConnected", "You are not connected to the server."],
  ] as const)("explains %s in plain words", (code, text) => {
    expect(describeFollowError(t(), new EngineError(code, "x"))).toContain(text);
  });

  it("falls back to a generic text and logs unknown failures", () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
    expect(describeFollowError(t(), new Error("boom"))).toBe(
      "Following this channel didn't work. Please try again.",
    );
    expect(log).toHaveBeenCalled();
  });
});
