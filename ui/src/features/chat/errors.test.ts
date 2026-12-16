import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { EngineError } from "../../api";
import { applyLanguage, i18n } from "../../i18n";
import { describeChangeError, describeSendError, refusedReason } from "./errors";

const t = () => i18n.getFixedT("en", "chat");

beforeAll(async () => {
  await applyLanguage("en");
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe("describeSendError", () => {
  it("uses the composer's own text for a message the server finds too large", () => {
    expect(describeSendError(t(), new EngineError("messageTooLarge", "x"), "Too long")).toBe(
      "Too long",
    );
  });

  it("passes on the reason of a denial, or says plainly that it was denied", () => {
    expect(describeSendError(t(), new EngineError("permissionDenied", "Muted"), "")).toBe(
      "The server didn't allow this message: Muted",
    );
    expect(describeSendError(t(), new EngineError("permissionDenied", ""), "")).toBe(
      "The server didn't allow this message.",
    );
  });

  it("tells the user to reconnect when there is no connection", () => {
    expect(describeSendError(t(), new EngineError("notConnected", "x"), "")).toBe(
      "You're not connected. Reconnect and try again.",
    );
  });

  it("logs anything else and gives a generic answer", () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
    expect(describeSendError(t(), new Error("boom"), "")).toBe(
      "The message couldn't be sent. Try again.",
    );
    expect(log).toHaveBeenCalled();
  });
});

describe("describeChangeError", () => {
  it("explains a refused change and a lost connection", () => {
    expect(describeChangeError(t(), new EngineError("permissionDenied", ""), "fallback")).toBe(
      "The server didn’t allow this change.",
    );
    expect(describeChangeError(t(), new EngineError("notConnected", ""), "fallback")).toBe(
      "You are not connected.",
    );
  });

  it("falls back to the caller's text for other failures, and logs them", () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
    expect(describeChangeError(t(), new EngineError("notFound", ""), "fallback")).toBe("fallback");
    expect(describeChangeError(t(), "odd", "fallback")).toBe("fallback");
    expect(log).toHaveBeenCalledTimes(2);
  });
});

describe("refusedReason", () => {
  it("says a message is too long only for that refusal", () => {
    expect(refusedReason(t(), "messageTooLarge")).toBe(
      "Your message is too long for this server. Shorten it and try again.",
    );
    expect(refusedReason(t(), "permissionDenied")).toBe("The server didn’t allow this change.");
    expect(refusedReason(t(), null)).toBe("The server didn’t allow this change.");
  });
});
