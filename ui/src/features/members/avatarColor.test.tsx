import { renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { avatarColorVar, useAvatarColor } from "./avatarColor";

describe("avatarColorVar", () => {
  it("gives a name the same palette colour every time, whatever its case or padding", () => {
    expect(avatarColorVar("Anna")).toBe(avatarColorVar("  anna "));
    expect(avatarColorVar("Anna")).toMatch(/^var\(--color-avatar-[1-8]\)$/);
  });
});

describe("useAvatarColor", () => {
  let imageSrc: string | null = null;
  let onload: (() => void) | null = null;
  const draw = vi.fn();
  const pixels = new Uint8ClampedArray([10, 20, 30, 255]);

  beforeEach(() => {
    imageSrc = null;
    onload = null;
    vi.stubGlobal(
      "Image",
      class {
        set src(value: string) {
          imageSrc = value;
        }
        set onload(handler: () => void) {
          onload = handler;
        }
      },
    );
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(
      () =>
        ({
          drawImage: draw,
          getImageData: () => ({ data: pixels }),
        }) as unknown as CanvasRenderingContext2D,
    );
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    draw.mockClear();
  });

  it("has no colour without an image", () => {
    const { result } = renderHook(() => useAvatarColor(null));
    expect(result.current).toBeNull();
    expect(imageSrc).toBeNull();
  });

  it("averages the loaded avatar", async () => {
    const { result } = renderHook(() => useAvatarColor("data:image/png;base64,AAAA"));
    expect(result.current).toBeNull();
    expect(imageSrc).toBe("data:image/png;base64,AAAA");
    onload?.();
    await waitFor(() => {
      expect(result.current).toBe("rgb(10 20 30)");
    });
  });

  it("stays without a colour when the image cannot be read, and says why in the log", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(() => {
      throw new Error("tainted");
    });
    const { result } = renderHook(() => useAvatarColor("https://x.example/a.png"));
    onload?.();
    await waitFor(() => {
      expect(warn).toHaveBeenCalledWith("Reading the avatar colour failed", expect.any(Error));
    });
    expect(result.current).toBeNull();
  });

  it("ignores an image that finishes loading after the avatar changed", () => {
    const initialProps: { src: string | null } = { src: "a.png" };
    const { rerender, result } = renderHook(({ src }) => useAvatarColor(src), { initialProps });
    const late = onload;
    rerender({ src: null });
    late?.();
    expect(draw).not.toHaveBeenCalled();
    expect(result.current).toBeNull();
  });
});
