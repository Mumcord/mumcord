import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi } from "../../../api";
import { applyLanguage } from "../../../i18n";
import { resetFrameMute } from "./frameMute";
import { HEARTBEAT_TIMEOUT_MS } from "./heartbeat";
import { PluginFrame } from "./PluginFrame";

// The child web view path is the macOS one; the real check needs the Tauri app on a Mac.
const track = vi.hoisted(() => ({
  onChange: null as null | ((bounds: unknown) => void),
  stop: vi.fn(),
}));
vi.mock("./childFrame", async (orig) => ({
  ...(await orig<typeof import("./childFrame")>()),
  childFramesUsed: () => true,
  measurePlacement: () => ({ x: 5, y: 6, width: 300, height: 200 }),
  trackPlacement: (_element: unknown, onChange: (bounds: unknown) => void) => {
    track.onChange = onChange;
    return track.stop;
  },
}));

const URL = "mumcord-web://localhost/snacks/index.html";
const view = { place: "stage", url: URL, seq: 1 } as const;
const FRAME = /^[0-9a-f]{16}$/;

let mock: MockApi;
let calls: {
  open: ReturnType<typeof vi.fn>;
  bounds: ReturnType<typeof vi.fn>;
  post: ReturnType<typeof vi.fn>;
  focus: ReturnType<typeof vi.fn>;
  close: ReturnType<typeof vi.fn>;
  event: ReturnType<typeof vi.fn>;
};

function frameId(): string {
  const id = calls.open.mock.calls.at(-1)?.[0] as string;
  expect(id).toMatch(FRAME);
  return id;
}

function fromPage(change: unknown) {
  act(() => {
    mock.mock.emit("pluginFrame", { frame: frameId(), change } as never);
  });
}

async function flush() {
  await act(async () => {
    await Promise.resolve();
  });
}

beforeAll(async () => {
  await applyLanguage("en");
});

beforeEach(() => {
  mock = createMockApi();
  calls = {
    open: vi.fn(() => Promise.resolve(null)),
    bounds: vi.fn(() => Promise.resolve(null)),
    post: vi.fn(() => Promise.resolve(null)),
    focus: vi.fn(() => Promise.resolve(null)),
    close: vi.fn(() => Promise.resolve(null)),
    event: vi.fn(() => Promise.resolve(null)),
  };
  setApi({
    ...mock,
    pluginFrameOpen: calls.open,
    pluginFrameBounds: calls.bounds,
    pluginFramePost: calls.post,
    pluginFrameFocus: calls.focus,
    pluginFrameClose: calls.close,
    pluginUiEvent: calls.event,
  } as MockApi);
  track.onChange = null;
  track.stop.mockClear();
  resetFrameMute();
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  setApi(undefined);
});

describe("PluginFrame as a child web view (macOS)", () => {
  it("opens the web view at its measured place and follows the placeholder", async () => {
    const { unmount } = render(<PluginFrame plugin="snacks" webview={view} />);
    await flush();
    expect(calls.open).toHaveBeenCalledWith(frameId(), "snacks", URL, {
      x: 5,
      y: 6,
      width: 300,
      height: 200,
    });
    expect(screen.getByRole("application", { name: /snacks/i })).toBeInTheDocument();

    act(() => track.onChange?.({ x: 1, y: 2, width: 3, height: 4 }));
    expect(calls.bounds).toHaveBeenCalledWith(frameId(), { x: 1, y: 2, width: 3, height: 4 });

    const id = frameId();
    unmount();
    expect(track.stop).toHaveBeenCalled();
    expect(calls.close).toHaveBeenCalledWith(id);
  });

  it("closes a web view that was unmounted while it opened", async () => {
    let finish: (value: null) => void = () => {};
    calls.open.mockReturnValue(new Promise((resolve) => (finish = resolve)));
    const { unmount } = render(<PluginFrame plugin="snacks" webview={view} />);
    unmount();
    calls.close.mockClear();
    await act(async () => {
      finish(null);
      await Promise.resolve();
    });
    expect(calls.close).toHaveBeenCalledTimes(1);
    expect(track.onChange).toBeNull();
  });

  it("logs a web view that could not be opened", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    calls.open.mockRejectedValue({ code: "invalidInput", message: "no" });
    render(<PluginFrame plugin="snacks" webview={view} />);
    await flush();
    expect(error).toHaveBeenCalledWith("A plugin frame could not be opened", "invalidInput");
  });

  it("hands the page the key and its messages once loaded, and the plugin's posts after", async () => {
    render(<PluginFrame plugin="snacks" webview={view} />);
    await flush();
    fromPage({ type: "loaded" });
    const kinds = calls.post.mock.calls.map(([, delivery]) => (delivery as { type: string }).type);
    expect(kinds).toContain("key");

    act(() => {
      mock.mock.emit("pluginUi", {
        plugin: "snacks",
        change: { type: "webviewPost", places: ["stage"], message: "hello" },
      } as never);
    });
    expect(calls.post).toHaveBeenCalledWith(frameId(), { type: "text", text: "hello" });
    act(() => {
      mock.mock.emit("pluginUi", {
        plugin: "snacks",
        change: { type: "webviewPost", places: ["dialog"], message: "other place" },
      } as never);
    });
    expect(calls.post).not.toHaveBeenCalledWith(frameId(), { type: "text", text: "other place" });
  });

  it("passes the page's messages and gestures to the plugin", async () => {
    render(<PluginFrame plugin="snacks" webview={view} />);
    await flush();
    fromPage({ type: "loaded" });
    fromPage({ type: "message", text: "move 3" });
    expect(calls.event).toHaveBeenCalledWith("snacks", {
      type: "webviewMessage",
      place: "stage",
      text: "move 3",
    });
  });

  it("does not log the text of a message the plugin did not accept", async () => {
    const debug = vi.spyOn(console, "debug").mockImplementation(() => {});
    calls.event.mockRejectedValue({ code: "rateLimited", message: "secret text" });
    render(<PluginFrame plugin="snacks" webview={view} />);
    await flush();
    fromPage({ type: "loaded" });
    fromPage({ type: "message", text: "secret text" });
    await flush();
    expect(debug).toHaveBeenCalledWith("A web view message was not delivered", "rateLimited");
    expect(JSON.stringify(debug.mock.calls)).not.toContain("secret text");
  });

  it("shows the mute button once the page plays sound and mutes the plugin's frames", async () => {
    render(<PluginFrame plugin="snacks" webview={view} />);
    await flush();
    expect(screen.queryByRole("button", { name: /mute/i })).not.toBeInTheDocument();
    fromPage({ type: "loaded" });
    fromPage({ type: "signal", kind: "sound", key: null });
    const button = screen.getByRole("button", { name: /mute/i });
    fireEvent.click(button);
    expect(calls.post).toHaveBeenCalledWith(frameId(), { type: "mute", muted: true });
  });

  it("returns the keyboard to the app on Escape and calls onEscape", async () => {
    const onEscape = vi.fn();
    render(<PluginFrame plugin="snacks" webview={view} onEscape={onEscape} />);
    await flush();
    fromPage({ type: "loaded" });
    fromPage({ type: "signal", kind: "escape", key: null });
    expect(calls.focus).toHaveBeenCalledWith(null);
    expect(onEscape).toHaveBeenCalledTimes(1);
    fromPage({ type: "signal", kind: "f6", key: null });
    expect(calls.focus).toHaveBeenCalledTimes(2);
  });

  it("moves the keyboard into the page's web view when the placeholder is focused", async () => {
    render(<PluginFrame plugin="snacks" webview={view} />);
    await flush();
    act(() => {
      screen.getByRole("application").focus();
    });
    expect(calls.focus).toHaveBeenCalledWith(frameId());
  });

  it("counts a gesture the page reports with its own key only", async () => {
    render(<PluginFrame plugin="snacks" webview={view} />);
    await flush();
    fromPage({ type: "loaded" });
    const key = (calls.post.mock.calls.find(
      ([, d]) => (d as { type: string }).type === "key",
    )?.[1] ?? {}) as { key?: string };
    fromPage({ type: "signal", kind: "gesture", key: "guess" });
    expect(calls.event).not.toHaveBeenCalledWith("snacks", {
      type: "webviewGesture",
      place: "stage",
    });
    fromPage({ type: "signal", kind: "gesture", key: key.key ?? "" });
    expect(calls.event).toHaveBeenCalledWith("snacks", { type: "webviewGesture", place: "stage" });
  });

  it("closes a page that navigates away and removes its placeholder", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    render(<PluginFrame plugin="snacks" webview={view} />);
    await flush();
    fromPage({ type: "loaded" });
    const id = frameId();
    calls.close.mockClear();
    fromPage({ type: "navigated" });
    expect(warn).toHaveBeenCalledWith("A plugin web view navigated and was closed");
    expect(calls.close).toHaveBeenCalledWith(id);
    expect(screen.queryByRole("application")).not.toBeInTheDocument();
  });

  it("offers Reload when the heartbeat stops and opens a new web view with it", async () => {
    vi.useFakeTimers();
    render(<PluginFrame plugin="snacks" webview={view} />);
    await flush();
    const first = frameId();
    fromPage({ type: "loaded" });
    act(() => {
      vi.advanceTimersByTime(HEARTBEAT_TIMEOUT_MS + 1000);
    });
    expect(screen.getByRole("alert")).toHaveTextContent(/stopped responding/i);
    expect(calls.close).toHaveBeenCalledWith(first);

    vi.useRealTimers();
    fireEvent.click(screen.getByRole("button", { name: /reload/i }));
    await flush();
    expect(calls.open).toHaveBeenCalledTimes(2);
    expect(frameId()).not.toBe(first);
  });
});
