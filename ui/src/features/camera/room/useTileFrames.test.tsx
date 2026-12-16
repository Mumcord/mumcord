/** Camera tiles: frames of the own and another person's camera, the format report and the tile height for Auto. */
import { act, renderHook } from "@testing-library/react";
import type { RefObject } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { MockApi } from "../../../api";
import type { ScreenFrame } from "../../../api/screenFrames";
import type { RendererOptions } from "../../screenshare/frameRenderer";
import { connectedMock, resetAll } from "../../channels/testUtils";
import { useTileFrames, useTileHeight } from "./useTileFrames";

const mocks = vi.hoisted(() => ({
  options: null as RendererOptions | null,
  renderer: {
    push: vi.fn(),
    setHidden: vi.fn(),
    close: vi.fn(),
  },
  channel: { id: 5, onmessage: () => undefined },
  onFrame: null as ((frame: ScreenFrame) => void) | null,
  decodeInEngine: vi.fn(),
}));

vi.mock("../../screenshare/frameRenderer", () => ({
  createFrameRenderer: (_canvas: HTMLCanvasElement, options: RendererOptions) => {
    mocks.options = options;
    return mocks.renderer;
  },
}));
vi.mock("../../../api/screenFrames", () => ({
  screenFrameChannel: (onFrame: (frame: ScreenFrame) => void) => {
    mocks.onFrame = onFrame;
    return mocks.channel;
  },
}));
vi.mock("./cameraDecode", () => ({
  ensureDecodeCodecs: () => Promise.resolve(),
  decodeInEngine: mocks.decodeInEngine,
}));

function frame(height: number, codec: "vp9" | "av1" = "vp9"): ScreenFrame {
  return {
    kind: "encoded",
    codec,
    keyframe: true,
    temporalLayer: 0,
    timestampUs: 0,
    width: height * 2,
    height,
    data: new Uint8Array(),
  };
}

const canvas = (): RefObject<HTMLCanvasElement | null> => ({
  current: document.createElement("canvas"),
});

describe("useTileFrames", () => {
  let api: MockApi;

  beforeEach(async () => {
    api = await connectedMock();
    mocks.options = null;
    mocks.onFrame = null;
    for (const fn of Object.values(mocks.renderer)) fn.mockClear();
    mocks.decodeInEngine.mockClear();
    vi.spyOn(api, "cameraPreviewAttach").mockResolvedValue(undefined);
    vi.spyOn(api, "cameraPreviewDetach").mockResolvedValue(undefined);
    vi.spyOn(api, "cameraFramesAttach").mockResolvedValue(undefined);
    vi.spyOn(api, "cameraFramesDetach").mockResolvedValue(undefined);
    vi.spyOn(api, "cameraRequestKeyframe").mockResolvedValue(undefined);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    resetAll();
  });

  it("shows the own camera from the local preview and says nothing about its format", () => {
    const onFormat = vi.fn();
    const onPicture = vi.fn();
    const { unmount } = renderHook(() => {
      useTileFrames(canvas(), { kind: "self" }, true, false, onPicture, onFormat);
    });
    expect(api.cameraPreviewAttach).toHaveBeenCalledWith(mocks.channel);
    mocks.onFrame?.(frame(360));
    expect(mocks.renderer.push).toHaveBeenCalledTimes(1);
    mocks.options?.onFrame?.(frame(360), 0);
    expect(onFormat).not.toHaveBeenCalled();
    mocks.options?.onFirstPicture?.();
    expect(onPicture).toHaveBeenLastCalledWith(true);
    mocks.options?.requestKeyframe();
    expect(api.cameraRequestKeyframe).not.toHaveBeenCalled();
    unmount();
    expect(onPicture).toHaveBeenLastCalledWith(false);
    expect(api.cameraPreviewDetach).toHaveBeenCalledWith(5);
    expect(mocks.renderer.close).toHaveBeenCalledTimes(1);
  });

  it("attaches another person's camera and reports a changed format once", async () => {
    const onFormat = vi.fn();
    const { unmount } = renderHook(() => {
      useTileFrames(
        canvas(),
        { kind: "camera", serverId: 1, sharer: 3 },
        true,
        false,
        vi.fn(),
        onFormat,
      );
    });
    await vi.waitFor(() => {
      expect(api.cameraFramesAttach).toHaveBeenCalledWith(1, 3, mocks.channel);
    });
    mocks.options?.onFrame?.(frame(360), 0);
    mocks.options?.onFrame?.(frame(360), 1);
    mocks.options?.onFrame?.(frame(720), 2);
    mocks.options?.onFrame?.(frame(720, "av1"), 3);
    expect(onFormat.mock.calls).toEqual([
      [{ height: 360, codec: "vp9" }],
      [{ height: 720, codec: "vp9" }],
      [{ height: 720, codec: "av1" }],
    ]);
    unmount();
    expect(api.cameraFramesDetach).toHaveBeenCalledWith(1, 3, 5);
  });

  it("asks that camera for a keyframe and warns when that fails", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    vi.spyOn(api, "cameraRequestKeyframe").mockRejectedValue(new Error("gone"));
    renderHook(() => {
      useTileFrames(canvas(), { kind: "camera", serverId: 1, sharer: 3 }, true, false, vi.fn());
    });
    mocks.options?.requestKeyframe();
    expect(api.cameraRequestKeyframe).toHaveBeenCalledWith(1, 3);
    await vi.waitFor(() => {
      expect(warn).toHaveBeenCalledWith("camera keyframe request failed", expect.any(Error));
    });
  });

  it("lets the engine decode what WebCodecs cannot play", () => {
    renderHook(() => {
      useTileFrames(canvas(), { kind: "self" }, true, false, vi.fn());
    });
    mocks.options?.onUnsupported?.("av1");
    expect(mocks.decodeInEngine).toHaveBeenCalledWith("av1");
  });

  it("follows hidden and draws nothing while inactive", () => {
    const element = canvas();
    const { rerender } = renderHook(
      ({ hidden, active }) => {
        useTileFrames(element, { kind: "self" }, active, hidden, vi.fn());
      },
      { initialProps: { hidden: true, active: false } },
    );
    expect(api.cameraPreviewAttach).not.toHaveBeenCalled();
    rerender({ hidden: true, active: true });
    expect(mocks.renderer.setHidden).toHaveBeenLastCalledWith(true);
    rerender({ hidden: false, active: true });
    expect(mocks.renderer.setHidden).toHaveBeenLastCalledWith(false);
  });

  it("warns when attaching or detaching fails", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    vi.spyOn(api, "cameraPreviewAttach").mockRejectedValue(new Error("a"));
    vi.spyOn(api, "cameraPreviewDetach").mockRejectedValue(new Error("d"));
    const { unmount } = renderHook(() => {
      useTileFrames(canvas(), { kind: "self" }, true, false, vi.fn());
    });
    unmount();
    await vi.waitFor(() => {
      expect(warn).toHaveBeenCalledWith("attaching a camera failed", expect.any(Error));
      expect(warn).toHaveBeenCalledWith("detaching a camera failed", expect.any(Error));
    });
  });
});

describe("useTileHeight", () => {
  let api: MockApi;
  let resize: () => void;
  let disconnect: ReturnType<typeof vi.fn>;
  let height = 300;

  beforeEach(async () => {
    api = await connectedMock();
    vi.spyOn(api, "cameraTileSetHeight").mockResolvedValue(undefined);
    disconnect = vi.fn();
    resize = () => undefined;
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(callback: () => void) {
          resize = callback;
        }
        observe = vi.fn();
        disconnect = disconnect;
      },
    );
    vi.stubGlobal("devicePixelRatio", 2);
    height = 300;
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    resetAll();
  });

  function tile(): RefObject<HTMLElement | null> {
    const element = document.createElement("div");
    element.getBoundingClientRect = () => ({ height }) as DOMRect;
    return { current: element };
  }

  it("reports the drawn height in steps and only when the step changes", () => {
    const ref = tile();
    renderHook(() => {
      useTileHeight(ref, 1, 3);
    });
    resize();
    expect(api.cameraTileSetHeight).toHaveBeenLastCalledWith(1, 3, 720);
    resize();
    expect(api.cameraTileSetHeight).toHaveBeenCalledTimes(1);
    height = 100;
    resize();
    expect(api.cameraTileSetHeight).toHaveBeenLastCalledWith(1, 3, 360);
  });

  it("does not report the own camera and stops observing on unmount", () => {
    const ref = tile();
    const own = renderHook(() => {
      useTileHeight(ref, 1, null);
    });
    own.unmount();
    expect(disconnect).not.toHaveBeenCalled();
    const other = renderHook(() => {
      useTileHeight(ref, 1, 3);
    });
    other.unmount();
    expect(disconnect).toHaveBeenCalledTimes(1);
  });

  it("warns when the height cannot be reported", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    vi.spyOn(api, "cameraTileSetHeight").mockRejectedValue(new Error("x"));
    const ref = tile();
    renderHook(() => {
      useTileHeight(ref, 1, 3);
    });
    act(() => {
      resize();
    });
    await vi.waitFor(() => {
      expect(warn).toHaveBeenCalledWith("reporting a camera tile height failed", expect.any(Error));
    });
  });
});
