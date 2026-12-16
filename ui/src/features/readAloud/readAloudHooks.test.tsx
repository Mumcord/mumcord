import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createMockApi,
  setApi,
  type MockApi,
  type ReadAloudStatus,
  type Settings,
} from "../../api";
import { applyLanguage } from "../../i18n";
import { getToasts, resetNotifications } from "../notifications/notificationStore";
import { onNoticeKind, useReadAloudOnNotice } from "./useOnNotice";
import { useReadAloudCheck } from "./useReadAloudCheck";
import { useReadAloudRow } from "./useReadAloudRow";
import { resetReadAloudStore, setReadAloudStatus } from "./readAloudStore";

let api: MockApi;
let settings: Settings;

beforeEach(async () => {
  await applyLanguage("en");
  resetReadAloudStore();
  resetNotifications();
  api = createMockApi();
  setApi(api);
  settings = await api.settingsGet();
});

afterEach(() => {
  resetReadAloudStore();
  setApi(undefined);
  vi.restoreAllMocks();
});

function status(over: Partial<ReadAloudStatus>): ReadAloudStatus {
  return { availability: "available", silenced: null, speaking: null, waiting: [], ...over };
}

function withReadAloud(enabled: boolean): Settings {
  return { ...settings, readAloud: { ...settings.readAloud, enabled } };
}

describe("useReadAloudCheck", () => {
  it("lists the system's voices once checked, and checks again on request", async () => {
    const check = vi.spyOn(api, "readAloudCheck");
    const { result } = renderHook(() => useReadAloudCheck());
    expect(result.current.checking).toBe(true);
    await waitFor(() => {
      expect(result.current.checking).toBe(false);
    });
    expect(result.current.voices.map((v) => v.name)).toContain("Anna");
    expect(result.current.screenReader).toBe(false);
    act(() => {
      result.current.checkAgain();
    });
    expect(result.current.checking).toBe(true);
    await waitFor(() => {
      expect(result.current.checking).toBe(false);
    });
    expect(check).toHaveBeenCalledTimes(2);
  });

  it("does not contact the speech service while disabled", () => {
    const check = vi.spyOn(api, "readAloudCheck");
    const { result } = renderHook(() => useReadAloudCheck(false));
    expect(result.current.checking).toBe(false);
    expect(check).not.toHaveBeenCalled();
  });

  it("logs a failed check and stops reporting that it is checking", async () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "readAloudCheck").mockRejectedValue(new Error("no service"));
    const { result } = renderHook(() => useReadAloudCheck());
    await waitFor(() => {
      expect(result.current.checking).toBe(false);
    });
    expect(result.current.voices).toEqual([]);
    expect(log).toHaveBeenCalled();
  });
});

describe("useReadAloudRow", () => {
  it("has no status while read aloud works", async () => {
    const { result } = renderHook(() => useReadAloudRow(withReadAloud(true)));
    await waitFor(() => {
      expect(result.current.blocked).toBe(false);
    });
    expect(result.current.status).toBeUndefined();
    expect(result.current.tip).toBe("Reads new messages and events");
  });

  it("blocks the switch and explains a missing voice", () => {
    setReadAloudStatus(status({ availability: "noVoice" }));
    vi.spyOn(api, "readAloudCheck").mockResolvedValue({
      status: status({ availability: "noVoice" }),
      voices: [],
      screenReader: false,
    });
    const { result } = renderHook(() => useReadAloudRow(withReadAloud(true)));
    expect(result.current.blocked).toBe(true);
    expect(result.current.status).toMatch(/has no voice|No voice/u);
  });

  it("says why it is silent while Do Not Disturb is on or the user is deafened", async () => {
    vi.spyOn(api, "readAloudCheck").mockResolvedValue({
      status: status({ silenced: "doNotDisturb" }),
      voices: [],
      screenReader: false,
    });
    const { result } = renderHook(() => useReadAloudRow(withReadAloud(true)));
    await waitFor(() => {
      expect(result.current.status).toBe("Silent while Do Not Disturb is on");
    });
    act(() => {
      setReadAloudStatus(status({ silenced: "deafened" }));
    });
    expect(result.current.status).toBe("Silent while you are deafened");
  });

  it("stays quiet about silence while read aloud is off", () => {
    setReadAloudStatus(status({ silenced: "deafened" }));
    const { result } = renderHook(() => useReadAloudRow(withReadAloud(false)));
    expect(result.current.status).toBeUndefined();
  });

  it("does not check the speech service while read aloud is off or settings are missing", () => {
    const check = vi.spyOn(api, "readAloudCheck");
    renderHook(() => useReadAloudRow(null));
    renderHook(() => useReadAloudRow(withReadAloud(false)));
    expect(check).not.toHaveBeenCalled();
  });
});

describe("read aloud on notice", () => {
  it("picks the text that fits the stop key", () => {
    expect(onNoticeKind(null, false)).toBe("noKey");
    expect(onNoticeKind("Ctrl+Shift+S", true)).toBe("global");
    expect(onNoticeKind("Ctrl+Shift+S", false)).toBe("focused");
  });

  it("shows one toast naming the default stop key", () => {
    const { result } = renderHook(() => useReadAloudOnNotice());
    act(() => {
      result.current();
      result.current();
    });
    expect(getToasts()).toHaveLength(1);
    expect(getToasts()[0]?.text).toContain("Ctrl+Shift+S");
    expect(getToasts()[0]?.text).toContain("while Mumcord is in front");
  });
});
