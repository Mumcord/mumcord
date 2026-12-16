/** The keys the media views share: they run the actions, but not while typing or when not the main item. */
import { fireEvent, render, renderHook } from "@testing-library/react";
import type { ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import { StageShown } from "./stageContext";
import { useMediaKeys, type MediaActions } from "./useMediaKeys";

function actions(): Required<MediaActions> {
  return {
    playPause: vi.fn(),
    seek: vi.fn(),
    mute: vi.fn(),
    fullscreen: vi.fn(),
    fitOneToOne: vi.fn(),
    escape: vi.fn(),
  };
}

describe("useMediaKeys", () => {
  it("maps each key to its action", () => {
    const a = actions();
    renderHook(() => {
      useMediaKeys(a);
    });
    fireEvent.keyDown(document, { key: " " });
    fireEvent.keyDown(document, { key: "ArrowLeft" });
    fireEvent.keyDown(document, { key: "ArrowRight" });
    fireEvent.keyDown(document, { key: "m" });
    fireEvent.keyDown(document, { key: "M" });
    fireEvent.keyDown(document, { key: "f" });
    fireEvent.keyDown(document, { key: "F" });
    fireEvent.keyDown(document, { key: "1" });
    fireEvent.keyDown(document, { key: "Escape" });
    expect(a.playPause).toHaveBeenCalledTimes(1);
    expect(a.seek).toHaveBeenNthCalledWith(1, -5);
    expect(a.seek).toHaveBeenNthCalledWith(2, 5);
    expect(a.mute).toHaveBeenCalledTimes(2);
    expect(a.fullscreen).toHaveBeenCalledTimes(2);
    expect(a.fitOneToOne).toHaveBeenCalledTimes(1);
    expect(a.escape).toHaveBeenCalledTimes(1);
  });

  it("leaves keys alone that have no action", () => {
    const { unmount } = renderHook(() => {
      useMediaKeys({});
    });
    const event = new KeyboardEvent("keydown", { key: " ", cancelable: true, bubbles: true });
    document.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(false);
    unmount();
  });

  it("claims the keys it handles", () => {
    renderHook(() => {
      useMediaKeys(actions());
    });
    const event = new KeyboardEvent("keydown", { key: "m", cancelable: true, bubbles: true });
    document.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
  });

  it("ignores keys with a modifier and ones another handler took", () => {
    const a = actions();
    renderHook(() => {
      useMediaKeys(a);
    });
    fireEvent.keyDown(document, { key: "m", ctrlKey: true });
    fireEvent.keyDown(document, { key: "m", altKey: true });
    fireEvent.keyDown(document, { key: "m", metaKey: true });
    document.addEventListener(
      "keydown",
      (event) => {
        event.preventDefault();
      },
      { once: true, capture: true },
    );
    fireEvent.keyDown(document, { key: "m" });
    expect(a.mute).not.toHaveBeenCalled();
  });

  it("does not take keys while the user types", () => {
    const a = actions();
    renderHook(() => {
      useMediaKeys(a);
    });
    const { container } = render(
      <>
        <input aria-label="chat" />
        <textarea aria-label="note" />
        <div contentEditable suppressContentEditableWarning>
          x
        </div>
      </>,
    );
    fireEvent.keyDown(container.querySelector("input") ?? document, { key: " " });
    fireEvent.keyDown(container.querySelector("textarea") ?? document, { key: "m" });
    const editable = container.querySelector("[contenteditable]");
    if (editable instanceof HTMLElement) {
      // jsdom does not derive isContentEditable from the attribute.
      Object.defineProperty(editable, "isContentEditable", { value: true });
      fireEvent.keyDown(editable, { key: "f" });
    }
    expect(a.playPause).not.toHaveBeenCalled();
    expect(a.mute).not.toHaveBeenCalled();
    expect(a.fullscreen).not.toHaveBeenCalled();
  });

  it("only listens while its view is the main item of the media area", () => {
    const a = actions();
    const hidden = ({ children }: { children: ReactNode }) => (
      <StageShown value={false}>{children}</StageShown>
    );
    renderHook(
      () => {
        useMediaKeys(a);
      },
      { wrapper: hidden },
    );
    fireEvent.keyDown(document, { key: "m" });
    expect(a.mute).not.toHaveBeenCalled();
  });
});
