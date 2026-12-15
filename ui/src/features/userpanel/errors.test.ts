import { afterEach, describe, expect, it, vi } from "vitest";
import { EngineError } from "../../api";
import i18next from "i18next";
import "../../i18n";
import { describeError } from "./errors";

const t = i18next.getFixedT("en", "userpanel");

describe("describeError", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("says that the content is too large for the server", () => {
    expect(describeError(t, new EngineError("messageTooLarge", "x"))).toMatch(/too large/);
  });

  it("repeats the server's reason for a denial, if it gave one", () => {
    expect(describeError(t, new EngineError("permissionDenied", "No rights"))).toBe(
      "The server does not allow this: No rights",
    );
    expect(describeError(t, new EngineError("permissionDenied", ""))).toBe(
      "The server does not allow this.",
    );
  });

  it("explains a lost connection and file problems in plain words", () => {
    expect(describeError(t, new EngineError("notConnected", ""))).toBe(
      "You are not connected to a server.",
    );
    for (const code of ["io", "notFound"] as const) {
      expect(describeError(t, new EngineError(code, ""))).toBe(
        "The file could not be read or written.",
      );
    }
  });

  it("falls back to a generic text and logs errors it does not know", () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
    expect(describeError(t, new EngineError("internal", ""))).toMatch(/Something went wrong/);
    expect(log).not.toHaveBeenCalled();
    expect(describeError(t, new Error("boom"))).toMatch(/Something went wrong/);
    expect(log).toHaveBeenCalledTimes(1);
  });
});
