import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { EngineError, setApi, type MockApi } from "../../api";
import { applyLanguage, i18n } from "../../i18n";
import { connectedMock } from "../channels/testUtils";
import { getToasts, resetNotifications } from "../notifications/notificationStore";
import { bindListenNotices, showListenFailure } from "./notices";

const t = () => i18n.getFixedT("en", "listen");
const target = { serverId: 1, channelId: 7, channel: "Raid" };
let api: MockApi;

beforeEach(async () => {
  await applyLanguage("en");
  resetNotifications();
  api = await connectedMock();
});

afterEach(() => {
  setApi(undefined);
  vi.restoreAllMocks();
});

describe("showListenFailure", () => {
  it("shows the refusal as an error toast naming the channel", () => {
    showListenFailure(t(), new EngineError("permissionDenied", "x"), target);
    expect(getToasts()).toHaveLength(1);
    expect(getToasts()[0]).toMatchObject({
      tone: "error",
      title: "Can't listen to Raid",
      text: "The server doesn't allow you to listen to this channel.",
    });
  });

  it("gives the server limit its own title", () => {
    showListenFailure(t(), new EngineError("listenerLimitReached", "x"), target);
    expect(getToasts()[0]?.title).toBe("Listening limit reached");
  });

  it.each([
    ["serverTooOld", "too old"],
    ["notConnected", "not connected"],
  ] as const)("explains %s", (code, text) => {
    showListenFailure(t(), new EngineError(code, "x"), target);
    expect(getToasts()[0]?.text).toContain(text);
  });

  it("logs and shows a generic text for an unknown failure", () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
    showListenFailure(t(), new Error("boom"), target);
    expect(getToasts()[0]?.text).toBe("Listening to this channel didn't work. Please try again.");
    expect(log).toHaveBeenCalled();
  });

  it("replaces an earlier refusal for the same channel", () => {
    showListenFailure(t(), new EngineError("permissionDenied", "x"), target);
    showListenFailure(t(), new EngineError("notConnected", "x"), target);
    expect(getToasts()).toHaveLength(1);
  });
});

describe("bindListenNotices", () => {
  it("tells the user when listening ended without their doing", () => {
    const unbind = bindListenNotices(api, t);
    api.mock.endListening(2);
    expect(getToasts()[0]).toMatchObject({
      title: "Stopped listening to Raid",
      tone: "error",
    });
    unbind();
  });

  it("tells the user how many channels were not taken back after a connect", () => {
    const unbind = bindListenNotices(api, t);
    api.mock.reportListenRestore(2);
    expect(getToasts()[0]).toMatchObject({
      title: "Listening not resumed",
      text: "Couldn't resume listening to 2 channels.",
    });
    unbind();
  });

  it("stops showing notices after unbinding", () => {
    bindListenNotices(api, t)();
    api.mock.endListening(2);
    expect(getToasts()).toHaveLength(0);
  });
});
