import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi, type PluginFrameBounds } from "../../../api";
import { createBridge, MAX_MESSAGE_BYTES } from "./bridge";
import {
  childFramesUsed,
  measurePlacement,
  listenFrame,
  newFrameId,
  pagePost,
  sameBounds,
  toDelivery,
  trackPlacement,
  visibleBounds,
  type Scheduler,
} from "./childFrame";

const viewport = { left: 0, top: 0, right: 1000, bottom: 800 };

describe("visibleBounds", () => {
  it("scales a fully visible frame to device pixels", () => {
    const rect = { left: 10.25, top: 20, right: 310.25, bottom: 220 };
    expect(visibleBounds(rect, [viewport], 2)).toEqual({ x: 21, y: 40, width: 600, height: 400 });
  });

  it("cuts a frame to its scrolled container and the window", () => {
    const panel = { left: 0, top: 100, right: 400, bottom: 500 };
    const rect = { left: 50, top: 50, right: 1200, bottom: 300 };
    expect(visibleBounds(rect, [viewport, panel], 1)).toEqual({
      x: 50,
      y: 100,
      width: 350,
      height: 200,
    });
  });

  it("hides a frame that is scrolled away or has no size", () => {
    const below = { left: 0, top: 900, right: 100, bottom: 1000 };
    expect(visibleBounds(below, [viewport], 1)).toBeNull();
    const empty = { left: 10, top: 10, right: 10, bottom: 10 };
    expect(visibleBounds(empty, [viewport], 1)).toBeNull();
  });

  it("rounds edges, so neighbours neither overlap nor leave a gap", () => {
    const a = visibleBounds({ left: 0, top: 0, right: 100.4, bottom: 10 }, [viewport], 1.5);
    const b = visibleBounds({ left: 100.4, top: 0, right: 200, bottom: 10 }, [viewport], 1.5);
    expect(a).not.toBeNull();
    expect(b).not.toBeNull();
    if (a && b) expect(a.x + a.width).toBe(b.x);
  });
});

describe("trackPlacement", () => {
  function manualFrames() {
    let pending: (() => void) | null = null;
    const scheduler: Scheduler = {
      request: (callback) => {
        pending = callback;
        return 1;
      },
      cancel: () => {
        pending = null;
      },
    };
    return {
      scheduler,
      step: () => {
        const run = pending;
        pending = null;
        run?.();
      },
      waiting: () => pending !== null,
    };
  }

  it("reports the first placement and then only changes", () => {
    const frames = manualFrames();
    const element = document.createElement("div");
    const place: PluginFrameBounds = { x: 0, y: 0, width: 100, height: 100 };
    let current: PluginFrameBounds | null = place;
    const seen: (PluginFrameBounds | null)[] = [];
    const stop = trackPlacement(
      element,
      (b) => seen.push(b),
      () => current,
      frames.scheduler,
    );
    frames.step();
    frames.step();
    current = { ...place, x: 30 }; // the side panel opened next to it
    frames.step();
    current = null; // its tab was hidden
    frames.step();
    frames.step();
    current = { ...place, x: 30 };
    frames.step();
    expect(seen).toEqual([place, { ...place, x: 30 }, null, { ...place, x: 30 }]);
    stop();
    expect(frames.waiting()).toBe(false);
  });

  it("reports the same placement again when the window's height changed", () => {
    const frames = manualFrames();
    const place: PluginFrameBounds = { x: 0, y: 40, width: 100, height: 100 };
    let height = 800;
    const seen: (PluginFrameBounds | null)[] = [];
    const stop = trackPlacement(
      document.createElement("div"),
      (b) => seen.push(b),
      () => place,
      frames.scheduler,
      () => height,
    );
    frames.step();
    height = 772; // the window got shorter; the frame's place from the top stayed
    frames.step();
    frames.step();
    expect(seen).toEqual([place, place]);
    stop();
  });

  it("compares bounds by value", () => {
    const a = { x: 1, y: 2, width: 3, height: 4 };
    expect(sameBounds(a, { ...a })).toBe(true);
    expect(sameBounds(a, { ...a, height: 5 })).toBe(false);
    expect(sameBounds(null, null)).toBe(true);
    expect(sameBounds(a, null)).toBe(false);
  });
});

describe("message routing", () => {
  let api: MockApi;
  beforeEach(() => {
    api = createMockApi();
    setApi(api);
  });
  afterEach(() => {
    setApi(undefined);
  });

  it("uses iframes outside the macOS app", () => {
    expect(childFramesUsed()).toBe(false);
  });

  it("makes random hex frame ids the Rust side accepts", () => {
    const id = newFrameId();
    expect(id).toMatch(/^[0-9a-f]{16}$/);
    expect(newFrameId()).not.toBe(id);
  });

  it("turns bridge posts into deliveries and drops anything else", () => {
    expect(toDelivery("hello")).toEqual({ type: "text", text: "hello" });
    expect(toDelivery({ mumcordWebview: "key", key: "abc" })).toEqual({ type: "key", key: "abc" });
    expect(toDelivery({ mumcordWebview: "mute", muted: true })).toEqual({
      type: "mute",
      muted: true,
    });
    const tokens = { "--mumcord-accent": "#a78bff" };
    expect(toDelivery({ mumcordWebview: "theme", mode: "dark", tokens })).toEqual({
      type: "theme",
      mode: "dark",
      tokens,
    });
    for (const other of [
      42,
      null,
      { mumcordWebview: "key" },
      { mumcordWebview: "escape" },
      { mumcordWebview: "theme", mode: "dark" },
      { mumcordWebview: "theme", mode: "dark", tokens: { "--mumcord-accent": 1 } },
    ]) {
      expect(toDelivery(other)).toBeNull();
    }
  });

  it("delivers each frame's events to that frame only", () => {
    const a: unknown[] = [];
    const b: unknown[] = [];
    const stopA = listenFrame("aaaaaaaaaaaaaaaa", (change) => a.push(change));
    const stopB = listenFrame("bbbbbbbbbbbbbbbb", (change) => b.push(change));
    api.mock.emit("pluginFrame", { frame: "aaaaaaaaaaaaaaaa", change: { type: "loaded" } });
    api.mock.emit("pluginFrame", {
      frame: "bbbbbbbbbbbbbbbb",
      change: { type: "message", text: "hi" },
    });
    api.mock.emit("pluginFrame", { frame: "cccccccccccccccc", change: { type: "loaded" } });
    stopA();
    api.mock.emit("pluginFrame", { frame: "aaaaaaaaaaaaaaaa", change: { type: "navigated" } });
    expect(a).toEqual([{ type: "loaded" }]);
    expect(b).toEqual([{ type: "message", text: "hi" }]);
    stopB();
  });

  it("feeds child web view posts through the same bridge rules as an iframe", () => {
    const sent: unknown[] = [];
    const toPlugin: string[] = [];
    let escapes = 0;
    let gestures = 0;
    const bridge = createBridge({
      frame: () => ({ postMessage: (data) => sent.push(toDelivery(data)) }),
      toPlugin: (text) => toPlugin.push(text),
      maxBytes: MAX_MESSAGE_BYTES,
      onEscape: () => {
        escapes += 1;
      },
      gestureKey: "secret",
      onGesture: () => {
        gestures += 1;
      },
    });
    bridge.post("early");
    bridge.loaded();
    bridge.mute(true);
    expect(sent).toEqual([
      { type: "key", key: "secret" },
      { type: "text", text: "early" },
      { type: "mute", muted: true },
    ]);
    bridge.receiveData(pagePost({ type: "message", text: "move 3" }));
    bridge.receiveData(pagePost({ type: "signal", kind: "escape", key: null }));
    bridge.receiveData(pagePost({ type: "signal", kind: "gesture", key: "guess" }));
    bridge.receiveData(pagePost({ type: "signal", kind: "gesture", key: "secret" }));
    expect(toPlugin).toEqual(["move 3"]);
    expect(escapes).toBe(1);
    expect(gestures).toBe(1);
  });
});

describe("measurePlacement", () => {
  const rect = (left: number, top: number, right: number, bottom: number) =>
    ({ left, top, right, bottom, width: right - left, height: bottom - top }) as DOMRect;
  let element: HTMLElement;

  beforeEach(() => {
    document.body.innerHTML = '<div id="clip"><div id="place"></div></div>';
    element = document.getElementById("place") as HTMLElement;
    vi.spyOn(element, "getBoundingClientRect").mockReturnValue(rect(10, 20, 410, 320));
    vi.spyOn(window, "devicePixelRatio", "get").mockReturnValue(2);
    // jsdom has no layout: a 1000 x 800 window
    vi.stubGlobal("innerWidth", 1000);
    vi.stubGlobal("innerHeight", 800);
    element.checkVisibility = () => true;
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  it("gives the placeholder's box in device pixels", () => {
    expect(measurePlacement(element)).toEqual({ x: 20, y: 40, width: 800, height: 600 });
  });

  it("cuts the box to a scrolling container around it", () => {
    const clip = document.getElementById("clip") as HTMLElement;
    clip.style.overflowY = "auto";
    vi.spyOn(clip, "getBoundingClientRect").mockReturnValue(rect(0, 0, 200, 100));
    expect(measurePlacement(element)).toEqual({ x: 20, y: 40, width: 380, height: 160 });
  });

  it("hides the web view while the placeholder is not shown", () => {
    element.checkVisibility = () => false;
    expect(measurePlacement(element)).toBeNull();
    element.checkVisibility = () => true;
    vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    expect(measurePlacement(element)).toBeNull();
    vi.restoreAllMocks();
    element.remove();
    expect(measurePlacement(element)).toBeNull();
  });

  it("hides the web view under a modal dialog of the app", () => {
    const modal = document.createElement("div");
    modal.setAttribute("aria-modal", "true");
    document.body.append(modal);
    expect(measurePlacement(element)).toBeNull();
    modal.append(element);
    vi.spyOn(element, "getBoundingClientRect").mockReturnValue(rect(0, 0, 50, 50));
    expect(measurePlacement(element)).not.toBeNull();
  });
});
