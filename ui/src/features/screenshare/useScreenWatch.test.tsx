/** Watching a share: the attempt, its timeout and failures, retry, the frame-rate choice and decode fallbacks. */
import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { EngineError, type MockApi } from "../../api";
import type { ScreenFrame } from "../../api/screenFrames";
import { connectedMock, resetAll } from "../channels/testUtils";
import { resetFrameHandover } from "./frameHandover";
import type { RendererOptions } from "./frameRenderer";
import { StreamMeter } from "./streamStats";
import { useScreenWatch } from "./useScreenWatch";
import { CONNECT_TIMEOUT_MS } from "./watchFailure";

const mocks = vi.hoisted(() => ({
  options: null as RendererOptions | null,
  renderer: { push: vi.fn(), setHidden: vi.fn(), close: vi.fn() },
  channel: { id: 9, onmessage: () => undefined },
  codecs: ["vp9", "av1"] as ("vp9" | "av1")[],
}));

vi.mock("./frameRenderer", () => ({
  createFrameRenderer: (_canvas: HTMLCanvasElement, options: RendererOptions) => {
    mocks.options = options;
    return mocks.renderer;
  },
}));
vi.mock("../../api/screenFrames", () => ({
  VIDEO_CODECS: ["av1", "vp9"],
  screenFrameChannel: () => mocks.channel,
  webCodecsCodecs: () => Promise.resolve(mocks.codecs),
}));

const SERVER = 1;
const ANNA = 2;

function encoded(): ScreenFrame {
  return {
    kind: "encoded",
    codec: "vp9",
    keyframe: true,
    temporalLayer: 0,
    timestampUs: 1000,
    width: 1280,
    height: 720,
    data: new Uint8Array(10),
  };
}

describe("useScreenWatch", () => {
  let api: MockApi;
  const canvasRef = { current: document.createElement("canvas") };

  beforeEach(async () => {
    api = await connectedMock();
    resetFrameHandover();
    mocks.codecs = ["vp9", "av1"];
    mocks.options = null;
    for (const fn of Object.values(mocks.renderer)) fn.mockClear();
    vi.spyOn(api, "screenShareWatch").mockResolvedValue(null);
    vi.spyOn(api, "screenShareUnwatch").mockResolvedValue(null);
    vi.spyOn(api, "screenShareSetDecodeCodecs").mockResolvedValue(null);
    vi.spyOn(api, "screenShareSetViewerFps").mockResolvedValue(null);
    vi.spyOn(api, "screenShareRequestKeyframe").mockResolvedValue(null);
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    resetAll();
  });

  async function started(paused = false, meter?: StreamMeter, hidden = false) {
    const view = renderHook(
      (props: { paused: boolean }) =>
        useScreenWatch(SERVER, ANNA, canvasRef, props.paused, meter, hidden),
      { initialProps: { paused } },
    );
    await waitFor(() => {
      expect(api.screenShareSetViewerFps).toHaveBeenCalled();
    });
    return view;
  }

  it("goes live with the first picture and tells the engine what to decode", async () => {
    mocks.codecs = ["vp9"];
    const { result, unmount } = await started();
    expect(result.current.status).toEqual({ state: "starting" });
    expect(api.screenShareSetDecodeCodecs).toHaveBeenCalledWith(SERVER, ANNA, ["av1"]);
    expect(api.screenShareSetViewerFps).toHaveBeenCalledWith(SERVER, ANNA, null);
    act(() => {
      mocks.options?.onFirstPicture?.();
    });
    expect(result.current.status).toEqual({ state: "live" });
    unmount();
    expect(api.screenShareUnwatch).toHaveBeenCalledWith(SERVER, ANNA);
    expect(mocks.renderer.close).toHaveBeenCalled();
  });

  it("tells the codec on screen and feeds the stream meter", async () => {
    const meter = new StreamMeter();
    const frame = vi.spyOn(meter, "frame");
    const drop = vi.spyOn(meter, "drop");
    const { result } = await started(false, meter);
    act(() => {
      mocks.options?.onFrame?.(encoded(), 50);
      mocks.options?.onDrop?.(60);
    });
    expect(result.current.codec).toBe("vp9");
    expect(frame).toHaveBeenCalledWith({
      atMs: 50,
      timestampUs: 1000,
      bytes: 10,
      width: 1280,
      height: 720,
    });
    expect(drop).toHaveBeenCalledWith(60);
    act(() => {
      mocks.options?.onFrame?.(
        { kind: "rgba", codec: "av1", width: 4, height: 2, data: new Uint8ClampedArray(32) },
        70,
      );
    });
    expect(frame).toHaveBeenLastCalledWith({
      atMs: 70,
      timestampUs: null,
      bytes: null,
      width: 4,
      height: 2,
    });
  });

  it("passes the hidden state on to the renderer", async () => {
    const { rerender } = renderHook(
      (props: { hidden: boolean }) =>
        useScreenWatch(SERVER, ANNA, canvasRef, false, undefined, props.hidden),
      { initialProps: { hidden: true } },
    );
    await waitFor(() => {
      expect(mocks.renderer.setHidden).toHaveBeenCalledWith(true);
    });
    rerender({ hidden: false });
    expect(mocks.renderer.setHidden).toHaveBeenLastCalledWith(false);
  });

  it("moves a codec WebCodecs cannot play to the engine, once", async () => {
    await started();
    const sent = api.screenShareSetDecodeCodecs as ReturnType<typeof vi.fn>;
    sent.mockClear();
    vi.spyOn(console, "warn").mockImplementation(() => undefined);
    mocks.options?.onUnsupported?.("av1");
    mocks.options?.onUnsupported?.("av1");
    expect(sent).toHaveBeenCalledTimes(1);
    expect(sent).toHaveBeenCalledWith(SERVER, ANNA, ["av1"]);
    mocks.options?.onUnsupported?.("vp9");
    expect(sent).toHaveBeenLastCalledWith(SERVER, ANNA, ["av1", "vp9"]);
  });

  it("asks the sharer for a keyframe and warns when that fails", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    vi.spyOn(api, "screenShareRequestKeyframe").mockRejectedValue(new Error("x"));
    await started();
    mocks.options?.requestKeyframe();
    expect(api.screenShareRequestKeyframe).toHaveBeenCalledWith(SERVER, ANNA);
    await waitFor(() => {
      expect(warn).toHaveBeenCalledWith("screen share keyframe request failed", expect.any(Error));
    });
  });

  it("sends the frame-rate choice while live and keeps it for the next attempt", async () => {
    const { result } = await started();
    const fps = api.screenShareSetViewerFps as ReturnType<typeof vi.fn>;
    fps.mockClear();
    act(() => {
      result.current.setMaxFps(15);
    });
    expect(result.current.maxFps).toBe(15);
    expect(fps).toHaveBeenCalledWith(SERVER, ANNA, 15);
    act(() => {
      result.current.retry();
    });
    await waitFor(() => {
      expect(fps).toHaveBeenLastCalledWith(SERVER, ANNA, 15);
    });
  });

  it("warns when the frame-rate choice cannot be sent", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    const { result } = await started();
    vi.spyOn(api, "screenShareSetViewerFps").mockRejectedValue(new Error("x"));
    act(() => {
      result.current.setMaxFps(30);
    });
    await waitFor(() => {
      expect(warn).toHaveBeenCalledWith(
        "setting the screen share frame rate failed",
        expect.any(Error),
      );
    });
  });

  it("fails with the reason when the engine refuses the watch", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => undefined);
    vi.spyOn(api, "screenShareWatch").mockRejectedValue(new EngineError("shareFull", "full"));
    const { result } = renderHook(() => useScreenWatch(SERVER, ANNA, canvasRef, false));
    await waitFor(() => {
      expect(result.current.status).toEqual({ state: "failed", reason: "full" });
    });
    expect(api.screenShareUnwatch).not.toHaveBeenCalled();
  });

  it("fails when the engine cannot take the decode codecs", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => undefined);
    vi.spyOn(api, "screenShareSetDecodeCodecs").mockRejectedValue(
      new EngineError("notConnected", "gone"),
    );
    const { result } = renderHook(() => useScreenWatch(SERVER, ANNA, canvasRef, false));
    await waitFor(() => {
      expect(result.current.status.state).toBe("failed");
    });
    expect(api.screenShareUnwatch).toHaveBeenCalledWith(SERVER, ANNA);
  });

  it("gives up as unreachable without a first picture, unless the share is paused", async () => {
    vi.useFakeTimers();
    const { result, rerender } = renderHook(
      (props: { paused: boolean }) => useScreenWatch(SERVER, ANNA, canvasRef, props.paused),
      { initialProps: { paused: true } },
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(CONNECT_TIMEOUT_MS * 2);
    });
    expect(result.current.status).toEqual({ state: "starting" });
    rerender({ paused: false });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(CONNECT_TIMEOUT_MS);
    });
    expect(result.current.status).toEqual({ state: "failed", reason: "unreachable" });
    expect(api.screenShareUnwatch).toHaveBeenCalledWith(SERVER, ANNA);
  });

  it("starts a new attempt on retry", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => undefined);
    const watch = vi.spyOn(api, "screenShareWatch").mockRejectedValueOnce(new Error("x"));
    const { result } = renderHook(() => useScreenWatch(SERVER, ANNA, canvasRef, false));
    await waitFor(() => {
      expect(result.current.status.state).toBe("failed");
    });
    act(() => {
      result.current.retry();
    });
    await waitFor(() => {
      expect(watch).toHaveBeenCalledTimes(2);
    });
    expect(result.current.status).toEqual({ state: "starting" });
  });
});
