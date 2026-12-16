import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { onScreenTracker, valueStore } from "./treeContext";

describe("valueStore", () => {
  it("notifies subscribers of new values only and stops after unsubscribing", () => {
    const store = valueStore(1);
    const seen: number[] = [];
    const unsubscribe = store.subscribe(() => {
      seen.push(store.get());
    });
    store.set(2);
    store.set(2);
    unsubscribe();
    store.set(3);
    expect(seen).toEqual([2]);
    expect(store.get()).toBe(3);
  });
});

describe("onScreenTracker", () => {
  type Callback = (entries: Partial<IntersectionObserverEntry>[]) => void;
  let callback: Callback = () => undefined;
  const observe = vi.fn();
  const unobserve = vi.fn();

  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["requestAnimationFrame", "cancelAnimationFrame"] });
    vi.stubGlobal(
      "IntersectionObserver",
      class {
        constructor(cb: Callback) {
          callback = cb;
        }
        observe = observe;
        unobserve = unobserve;
      },
    );
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    observe.mockClear();
    unobserve.mockClear();
  });

  it("marks people as seen once their row comes near the screen, in one update per frame", () => {
    const tracker = onScreenTracker();
    const first = document.createElement("div");
    const second = document.createElement("div");
    tracker.watch(first, [1, 2]);
    tracker.watch(second, [3]);
    expect(observe).toHaveBeenCalledWith(first);
    expect(tracker.get().size).toBe(0);

    const updates = vi.fn();
    tracker.subscribe(updates);
    callback([
      { target: first, isIntersecting: true },
      { target: second, isIntersecting: false },
    ]);
    expect(tracker.get().size).toBe(0);
    vi.advanceTimersToNextFrame();
    expect([...tracker.get()]).toEqual([1, 2]);
    expect(updates).toHaveBeenCalledTimes(1);

    // Already seen people cause no new update, and seen people stay seen.
    callback([{ target: first, isIntersecting: true }]);
    vi.advanceTimersToNextFrame();
    expect(updates).toHaveBeenCalledTimes(1);
    callback([{ target: second, isIntersecting: true }]);
    vi.advanceTimersToNextFrame();
    expect([...tracker.get()]).toEqual([1, 2, 3]);
  });

  it("stops watching a row that is removed", () => {
    const tracker = onScreenTracker();
    const row = document.createElement("div");
    const stop = tracker.watch(row, [5]);
    stop();
    expect(unobserve).toHaveBeenCalledWith(row);
    callback([{ target: row, isIntersecting: true }]);
    vi.advanceTimersToNextFrame();
    expect(tracker.get().size).toBe(0);
  });

  it("counts every watched row as seen where IntersectionObserver is missing", () => {
    vi.unstubAllGlobals();
    vi.stubGlobal("IntersectionObserver", undefined);
    const tracker = onScreenTracker();
    const stop = tracker.watch(document.createElement("div"), [7, 8]);
    expect([...tracker.get()]).toEqual([7, 8]);
    stop();
  });
});
