import type { TFunction } from "i18next";
import { describe, expect, it } from "vitest";
import { EngineError, type ErrorCode } from "../../api";
import { actionErrorText, errorText, registeredErrorText } from "./errors";

// The key itself is the text, so each case shows which wording the user would get.
const t = ((key: string) => key) as unknown as TFunction<"admin">;
const error = (code: string, message = ""): EngineError =>
  new EngineError(code as ErrorCode, message);

describe("errorText", () => {
  it.each([
    ["permissionDenied", "errors.permissionDenied"],
    ["serverUnreachable", "errors.noAnswer"],
    ["notConnected", "errors.disconnected"],
    ["invalidInput", "errors.invalidInput"],
  ])("maps %s", (code, text) => {
    expect(errorText(t, error(code))).toBe(text);
  });

  it("shows the server's own text for an unknown reason", () => {
    expect(errorText(t, error("other", "Certificate already banned"))).toBe(
      "Certificate already banned",
    );
  });
});

describe("registeredErrorText", () => {
  it.each([
    ["permissionDenied", "errors.registerDenied"],
    ["serverUnreachable", "errors.registerNoAnswer"],
    ["notConnected", "errors.disconnected"],
  ])("maps %s", (code, text) => {
    expect(registeredErrorText(t, error(code))).toBe(text);
  });

  it("falls back to the server's text, or to invalid input when there is none", () => {
    expect(registeredErrorText(t, error("other", "Name taken"))).toBe("Name taken");
    expect(registeredErrorText(t, error("other"))).toBe("errors.invalidInput");
  });
});

describe("actionErrorText", () => {
  it.each([
    ["permissionDenied", "errors.actionDenied"],
    ["serverUnreachable", "errors.noAnswer"],
    ["notConnected", "errors.disconnected"],
  ])("maps %s", (code, text) => {
    expect(actionErrorText(t, error(code))).toBe(text);
  });

  it("falls back to the server's text, or to invalid input when there is none", () => {
    expect(actionErrorText(t, error("other", "Nope"))).toBe("Nope");
    expect(actionErrorText(t, error("other"))).toBe("errors.invalidInput");
  });
});
