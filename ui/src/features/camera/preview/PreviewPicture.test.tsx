/** The live own picture of the camera preview: frames are drawn, the channel is attached and detached. */
import { render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ScreenFrame } from "../../../api/screenFrames";
import { connectedMock, resetAll } from "../../channels/testUtils";
import type { MockApi } from "../../../api";
import { PreviewPicture } from "./PreviewPicture";

const channelMock = vi.hoisted(() => ({
  onFrame: null as ((frame: ScreenFrame) => void) | null,
  fail: false,
}));

vi.mock("../../../api/screenFrames", () => ({
  screenFrameChannel: (onFrame: (frame: ScreenFrame) => void) => {
    if (channelMock.fail) throw new Error("no IPC");
    channelMock.onFrame = onFrame;
    return { id: 7 };
  },
}));

describe("PreviewPicture", () => {
  const putImageData = vi.fn();
  let api: MockApi;

  beforeEach(async () => {
    api = await connectedMock();
    channelMock.onFrame = null;
    channelMock.fail = false;
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      putImageData,
    } as unknown as CanvasRenderingContext2D);
    vi.stubGlobal(
      "ImageData",
      class {
        constructor(
          readonly data: Uint8ClampedArray,
          readonly width: number,
          readonly height: number,
        ) {}
      },
    );
    vi.spyOn(api, "cameraPreviewAttach").mockResolvedValue(undefined);
    vi.spyOn(api, "cameraPreviewDetach").mockResolvedValue(undefined);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    putImageData.mockClear();
    resetAll();
  });

  function canvas(): HTMLCanvasElement {
    const element = screen.getByRole("img").querySelector("canvas");
    if (element === null) throw new Error("no canvas");
    return element;
  }

  it("draws a decoded frame at its own size", () => {
    render(<PreviewPicture mirror={false} live />);
    const data = new Uint8ClampedArray(4 * 2 * 2);
    channelMock.onFrame?.({ kind: "rgba", codec: "vp9", width: 2, height: 2, data });
    expect(canvas().width).toBe(2);
    expect(canvas().height).toBe(2);
    expect(putImageData).toHaveBeenCalledTimes(1);
  });

  it("ignores frames the engine did not decode", () => {
    render(<PreviewPicture mirror={false} live />);
    channelMock.onFrame?.({
      kind: "encoded",
      codec: "vp9",
      keyframe: true,
      temporalLayer: 0,
      timestampUs: 0,
      width: 2,
      height: 2,
      data: new Uint8Array(),
    });
    expect(putImageData).not.toHaveBeenCalled();
  });

  it("attaches while live and detaches when it ends", () => {
    const { unmount } = render(<PreviewPicture mirror={false} live />);
    expect(api.cameraPreviewAttach).toHaveBeenCalledWith({ id: 7 });
    unmount();
    expect(api.cameraPreviewDetach).toHaveBeenCalledWith(7);
  });

  it("does not attach while the camera is not live", () => {
    render(<PreviewPicture mirror={false} live={false} />);
    expect(api.cameraPreviewAttach).not.toHaveBeenCalled();
  });

  it("marks a mirrored picture", () => {
    render(<PreviewPicture mirror live={false} />);
    expect(canvas()).toHaveAttribute("data-mirror");
  });

  it("works without a picture when the channel is not available", () => {
    channelMock.fail = true;
    vi.spyOn(console, "warn").mockImplementation(() => undefined);
    render(<PreviewPicture mirror={false} live />);
    expect(api.cameraPreviewAttach).not.toHaveBeenCalled();
    expect(screen.getByRole("img")).toBeInTheDocument();
  });

  it("logs a failed attach and detach", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "cameraPreviewAttach").mockRejectedValue(new Error("a"));
    vi.spyOn(api, "cameraPreviewDetach").mockRejectedValue(new Error("d"));
    const { unmount } = render(<PreviewPicture mirror={false} live />);
    unmount();
    await vi.waitFor(() => {
      expect(error).toHaveBeenCalledTimes(2);
    });
  });
});
