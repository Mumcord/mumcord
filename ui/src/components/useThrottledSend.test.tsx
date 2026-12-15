import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useThrottledSend } from "./useThrottledSend";

describe("useThrottledSend", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("sends the first change at once and only the latest one at the end of the interval", () => {
    const { result } = renderHook(() => useThrottledSend(100));
    const first = vi.fn();
    const second = vi.fn();
    const third = vi.fn();
    act(() => {
      result.current.schedule(first);
      result.current.schedule(second);
      result.current.schedule(third);
    });
    expect(first).toHaveBeenCalledOnce();
    expect(second).not.toHaveBeenCalled();
    act(() => {
      vi.advanceTimersByTime(100);
    });
    expect(second).not.toHaveBeenCalled();
    expect(third).toHaveBeenCalledOnce();
  });

  it("sends at once again after a quiet interval", () => {
    const { result } = renderHook(() => useThrottledSend(100));
    const first = vi.fn();
    const later = vi.fn();
    act(() => {
      result.current.schedule(first);
      vi.advanceTimersByTime(100);
      result.current.schedule(later);
    });
    expect(later).toHaveBeenCalledOnce();
  });

  it("sends a pending change when the component unmounts", () => {
    const { result, unmount } = renderHook(() => useThrottledSend(100));
    const first = vi.fn();
    const last = vi.fn();
    act(() => {
      result.current.schedule(first);
      result.current.schedule(last);
    });
    expect(last).not.toHaveBeenCalled();
    unmount();
    expect(last).toHaveBeenCalledOnce();
    vi.advanceTimersByTime(500);
    expect(last).toHaveBeenCalledOnce();
  });
});
