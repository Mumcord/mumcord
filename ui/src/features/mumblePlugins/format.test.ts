import { describe, expect, it } from "vitest";
import { EngineError } from "../../api";
import { failureKey } from "./errors";
import { fullFingerprint, shortFingerprint } from "./format";

const SHA = "3f9a12c4aaaabbbbccccddddeeeeffff00001111222233334444555566668b01";

describe("fingerprint of a Mumble plugin file", () => {
  it("shows all 64 digits in groups of four", () => {
    expect(fullFingerprint(SHA)).toBe(
      "3F9A 12C4 AAAA BBBB CCCC DDDD EEEE FFFF 0000 1111 2222 3333 4444 5555 6666 8B01",
    );
  });

  it("shortens to the first two groups and the last one", () => {
    expect(shortFingerprint(SHA)).toBe("3F9A 12C4 … 8B01");
  });
});

describe("failureKey", () => {
  it("names the text of a known reason code", () => {
    expect(failureKey(new EngineError("mumblePlugin", "notAMumblePlugin"))).toBe(
      "mumblePlugins.error.notAMumblePlugin",
    );
  });

  it("falls back to the general text for anything else", () => {
    expect(failureKey(new EngineError("mumblePlugin", "toString"))).toBe(
      "mumblePlugins.error.internal",
    );
    expect(failureKey(new EngineError("internal", "notAllowed"))).toBe(
      "mumblePlugins.error.internal",
    );
    expect(failureKey(new Error("boom"))).toBe("mumblePlugins.error.internal");
  });
});
