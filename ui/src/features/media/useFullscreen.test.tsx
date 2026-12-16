/** Full screen for one element: F toggles, leaving when the view goes away. */
import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useFullscreen } from "./useFullscreen";

describe("useFullscreen", () => {
  let current: Element | null;
  let element: HTMLElement;
  let ref: { current: HTMLElement };
  let requestFullscreen: ReturnType<typeof vi.fn<() => Promise<void>>>;
  const exitFullscreen = vi.fn<() => Promise<void>>();

  beforeEach(() => {
    current = null;
    element = document.createElement("div");
    ref = { current: element };
    requestFullscreen = vi.fn(() => {
      current = element;
      return Promise.resolve();
    });
    element.requestFullscreen = requestFullscreen;
    exitFullscreen.mockReset().mockImplementation(() => {
      current = null;
      return Promise.resolve();
    });
    Object.defineProperty(document, "fullscreenElement", {
      configurable: true,
      get: () => current,
    });
    Object.defineProperty(document, "exitFullscreen", {
      configurable: true,
      value: exitFullscreen,
    });
  });

  afterEach(() => {
    Reflect.deleteProperty(document, "fullscreenElement");
    Reflect.deleteProperty(document, "exitFullscreen");
    vi.restoreAllMocks();
  });

  function enter(): void {
    act(() => {
      current = element;
      document.dispatchEvent(new Event("fullscreenchange"));
    });
  }

  it("asks the element for full screen and follows the change", () => {
    const { result } = renderHook(() => useFullscreen(ref));
    act(() => {
      result.current.toggle();
    });
    expect(requestFullscreen).toHaveBeenCalledTimes(1);
    expect(result.current.fullscreen).toBe(false);
    enter();
    expect(result.current.fullscreen).toBe(true);
  });

  it("toggles out of full screen", () => {
    const { result } = renderHook(() => useFullscreen(ref));
    enter();
    act(() => {
      result.current.toggle();
    });
    expect(exitFullscreen).toHaveBeenCalledTimes(1);
    expect(requestFullscreen).not.toHaveBeenCalled();
  });

  it("does nothing without an element and ignores exit outside full screen", () => {
    const { result } = renderHook(() => useFullscreen({ current: null }));
    act(() => {
      result.current.toggle();
      result.current.exit();
    });
    expect(exitFullscreen).not.toHaveBeenCalled();
  });

  it("is not full screen when another element is", () => {
    const { result } = renderHook(() => useFullscreen(ref));
    act(() => {
      current = document.createElement("div");
      document.dispatchEvent(new Event("fullscreenchange"));
    });
    expect(result.current.fullscreen).toBe(false);
  });

  it("leaves full screen when the view unmounts", () => {
    const { unmount } = renderHook(() => useFullscreen(ref));
    enter();
    unmount();
    expect(exitFullscreen).toHaveBeenCalledTimes(1);
  });

  it("warns when the browser refuses full screen or leaving it", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    element.requestFullscreen = vi.fn(() => Promise.reject(new Error("denied")));
    exitFullscreen.mockImplementation(() => Promise.reject(new Error("denied")));
    const { result } = renderHook(() => useFullscreen(ref));
    act(() => {
      result.current.toggle();
    });
    await vi.waitFor(() => {
      expect(warn).toHaveBeenCalledWith("full screen failed", expect.any(Error));
    });
    enter();
    act(() => {
      result.current.exit();
    });
    await vi.waitFor(() => {
      expect(warn).toHaveBeenCalledWith("leaving full screen failed", expect.any(Error));
    });
  });
});
