import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi } from "../../api";
import {
  reloadDevToolsUnlocked,
  setDevToolsUnlocked,
  UNLOCK_CLICKS,
  useDevToolsCapture,
  useDevToolsUnlocked,
  useUnlockClicks,
} from "./devTools";

let api: MockApi;

beforeEach(() => {
  localStorage.clear();
  reloadDevToolsUnlocked();
  api = createMockApi();
  setApi(api);
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  setApi(undefined);
});

describe("developer tools switch", () => {
  it("is kept on this device and can be hidden again", () => {
    const { result } = renderHook(() => useDevToolsUnlocked());
    expect(result.current).toBe(false);
    act(() => {
      setDevToolsUnlocked(true);
    });
    expect(result.current).toBe(true);
    expect(localStorage.getItem("mumcord.devTools")).toBe("1");
    act(() => {
      setDevToolsUnlocked(false);
    });
    expect(result.current).toBe(false);
    expect(localStorage.getItem("mumcord.devTools")).toBeNull();
  });

  it("reads a stored choice again on request", () => {
    const { result } = renderHook(() => useDevToolsUnlocked());
    localStorage.setItem("mumcord.devTools", "1");
    act(() => {
      reloadDevToolsUnlocked();
    });
    expect(result.current).toBe(true);
  });

  it("still switches when the choice cannot be saved, and logs it", () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("denied");
    });
    const { result } = renderHook(() => useDevToolsUnlocked());
    act(() => {
      setDevToolsUnlocked(true);
    });
    expect(result.current).toBe(true);
    expect(log).toHaveBeenCalled();
  });

  it("stays locked when storage cannot be read", () => {
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("denied");
    });
    const { result } = renderHook(() => useDevToolsUnlocked());
    act(() => {
      reloadDevToolsUnlocked();
    });
    expect(result.current).toBe(false);
  });
});

describe("packet capture follows the switch", () => {
  it("is on only while the tools are unlocked", async () => {
    const set = vi.spyOn(api, "packetCaptureSet");
    renderHook(() => {
      useDevToolsCapture();
    });
    await waitFor(() => {
      expect(set).toHaveBeenLastCalledWith(false);
    });
    act(() => {
      setDevToolsUnlocked(true);
    });
    await waitFor(() => {
      expect(set).toHaveBeenLastCalledWith(true);
    });
  });

  it("logs a capture switch that fails", async () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "packetCaptureSet").mockRejectedValue(new Error("no"));
    renderHook(() => {
      useDevToolsCapture();
    });
    await waitFor(() => {
      expect(log).toHaveBeenCalled();
    });
  });
});

describe("useUnlockClicks", () => {
  it("counts again when the clicks are too far apart", () => {
    vi.useFakeTimers();
    const onUnlock = vi.fn();
    const { result } = renderHook(() => useUnlockClicks(onUnlock));
    for (let i = 0; i < UNLOCK_CLICKS - 1; i++) result.current();
    vi.advanceTimersByTime(4000);
    result.current();
    expect(onUnlock).not.toHaveBeenCalled();
    for (let i = 0; i < UNLOCK_CLICKS - 1; i++) {
      act(() => {
        result.current();
      });
    }
    expect(onUnlock).toHaveBeenCalledTimes(1);
  });

  it("ignores clicks once the tools are unlocked", () => {
    const onUnlock = vi.fn();
    const { result } = renderHook(() => useUnlockClicks(onUnlock));
    act(() => {
      setDevToolsUnlocked(true);
    });
    for (let i = 0; i < UNLOCK_CLICKS; i++) result.current();
    expect(onUnlock).not.toHaveBeenCalled();
  });
});
