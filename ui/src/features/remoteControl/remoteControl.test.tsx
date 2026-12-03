import { act, render, screen } from "@testing-library/react";
import i18n from "i18next";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import * as a11y from "../../a11y";
import { createMockApi, setApi, type MockApi } from "../../api";
import { applyLanguage } from "../../i18n";
import { formatRemoteDuration } from "./duration";
import { remoteNoticeText } from "./noticeText";
import { RemoteControlNotices } from "./RemoteControlNotices";
import { RemoteMarker } from "./RemoteMarker";
import { useRemoteControlState } from "./useRemoteControlState";

let api: MockApi;

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  setApi(undefined);
});

const t = () => i18n.getFixedT("en", "settings");

describe("formatRemoteDuration", () => {
  it("says seconds under a minute and minutes from there, with one decimal at most", () => {
    const say = (ms: number) => formatRemoteDuration(t(), ms, "en");
    expect(say(1500)).toBe("1.5 seconds");
    expect(say(1000)).toBe("1 second");
    expect(say(30_000)).toBe("30 seconds");
    expect(say(60_000)).toBe("1 minute");
    expect(say(120_000)).toBe("2 minutes");
    expect(say(150_000)).toBe("2.5 minutes");
    expect(say(600_000)).toBe("10 minutes");
  });

  it("writes the number the way the language does", () => {
    expect(formatRemoteDuration(t(), 1500, "de")).toBe("1,5 seconds");
  });
});

describe("remoteNoticeText", () => {
  it("names what the remote command did", () => {
    expect(remoteNoticeText({ kind: "unmuted", limitMs: null }, t(), "en")).toBe(
      "Microphone unmuted by a remote command",
    );
    expect(remoteNoticeText({ kind: "undeafened", limitMs: null }, t(), "en")).toBe(
      "Undeafened by a remote command",
    );
    expect(remoteNoticeText({ kind: "talkLimit", limitMs: 120_000 }, t(), "en")).toBe(
      "Remote push-to-talk was stopped after 2 minutes",
    );
  });
});

describe("RemoteControlNotices", () => {
  it("shows each notice in a polite status region, keeps focus and hides it again", () => {
    vi.useFakeTimers();
    const before = document.activeElement;
    render(<RemoteControlNotices />);
    const region = screen.getByRole("status");
    expect(region).toBeEmptyDOMElement();

    act(() => {
      api.mock.emit("remoteControlNotice", { kind: "talkLimit", limitMs: 30_000 });
    });
    expect(region).toHaveTextContent("Remote push-to-talk was stopped after 30 seconds");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(before);

    act(() => {
      api.mock.emit("remoteControlNotice", { kind: "unmuted", limitMs: null });
    });
    expect(region).toHaveTextContent("Microphone unmuted by a remote command");

    act(() => {
      vi.advanceTimersByTime(8000);
    });
    expect(region).toBeEmptyDOMElement();
  });
});

function MarkerProbe() {
  return useRemoteControlState().talkHeld ? <RemoteMarker /> : null;
}

describe("RemoteMarker", () => {
  it("appears with icon, text and a spoken label while a remote hold lasts, announced once", async () => {
    const announce = vi.spyOn(a11y, "announce");
    render(<MarkerProbe />);
    await act(async () => {
      await api.remoteControlState();
    });
    expect(screen.queryByTestId("remote-marker")).toBeNull();

    act(() => {
      api.mock.emit("remoteControlState", {
        commandLineReady: true,
        dbusReady: null,
        talkHeld: true,
      });
    });
    const marker = screen.getByTestId("remote-marker");
    expect(marker).toHaveTextContent("Remote");
    expect(marker).toHaveTextContent("Push-to-talk is held by a remote command");
    expect(marker.querySelector("svg")).not.toBeNull();

    act(() => {
      api.mock.emit("remoteControlState", {
        commandLineReady: true,
        dbusReady: null,
        talkHeld: true,
      });
    });
    expect(announce).toHaveBeenCalledTimes(1);
    expect(announce).toHaveBeenCalledWith("Push-to-talk is held by a remote command");

    act(() => {
      api.mock.emit("remoteControlState", {
        commandLineReady: true,
        dbusReady: null,
        talkHeld: false,
      });
    });
    expect(screen.queryByTestId("remote-marker")).toBeNull();
  });
});
