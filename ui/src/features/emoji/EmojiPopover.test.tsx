import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { applyLanguage } from "../../i18n";
import { EmojiButton } from "./EmojiButton";
import { placePopover } from "./popoverPlacement";

const WINDOW = { width: 1024, height: 768 };
const PICKER = { width: 360, height: 400 };

/** jsdom has no layout: give the picker a size and the anchor a place in the window. */
function fakeLayout(anchorClass: string, anchor: DOMRect) {
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(PICKER.width);
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(PICKER.height);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (
    this: HTMLElement,
  ) {
    return this.classList.contains(anchorClass) ? anchor : new DOMRect();
  });
}

beforeAll(async () => {
  await applyLanguage("en");
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe("placePopover", () => {
  const anchor = { left: 100, top: 300, right: 132, bottom: 332 };

  it("opens on the preferred side when it has room", () => {
    expect(placePopover(anchor, PICKER, WINDOW, "bottom", "start")).toEqual({
      side: "bottom",
      left: 100,
      top: 338,
    });
    expect(
      placePopover({ ...anchor, top: 700, bottom: 732 }, PICKER, WINDOW, "top", "end"),
    ).toEqual({ side: "top", left: 8, top: 294 });
  });

  it("flips upwards near the bottom of the window and downwards near the top", () => {
    expect(
      placePopover({ ...anchor, top: 740, bottom: 740 }, PICKER, WINDOW, "bottom", "end").side,
    ).toBe("top");
    expect(
      placePopover({ ...anchor, top: 20, bottom: 52 }, PICKER, WINDOW, "top", "start").side,
    ).toBe("bottom");
  });

  it("keeps the preferred side when neither side has room, and stays inside the window", () => {
    const small = { width: 300, height: 200 };
    expect(
      placePopover({ ...anchor, top: 90, bottom: 110 }, PICKER, small, "top", "start"),
    ).toEqual({
      side: "top",
      left: 8,
      top: 8,
    });
    expect(
      placePopover(
        { left: 1000, top: 400, right: 1020, bottom: 420 },
        PICKER,
        WINDOW,
        "bottom",
        "start",
      ).left,
    ).toBe(WINDOW.width - 8 - PICKER.width);
  });
});

describe("composer emoji picker", () => {
  function renderButton() {
    const onClosed = vi.fn();
    const onInsert = vi.fn();
    const { container } = render(
      <div className="composer-under-test">
        <EmojiButton disabled={false} onInsert={onInsert} onClosed={onClosed} />
      </div>,
    );
    return { container, onClosed, onInsert };
  }

  it("opens as an overlay above the button at the bottom of the window, outside the chat layout", () => {
    fakeLayout("emoji-button", new DOMRect(100, 700, 32, 32));
    const { container } = renderButton();
    fireEvent.click(screen.getByRole("button", { name: "Emoji" }));
    const picker = screen.getByRole("dialog", { name: "Emoji" });
    // In the flow of the composer the picker changed the layout and scroll of the chat.
    expect(container.contains(picker)).toBe(false);
    const popover = picker.parentElement;
    expect(popover?.classList.contains("emoji-popover")).toBe(true);
    expect(popover?.style.top).toBe("294px");
    expect(popover?.style.left).toBe("100px");
  });

  it("follows its button when the window resizes or something scrolls", () => {
    fakeLayout("emoji-button", new DOMRect(100, 700, 32, 32));
    renderButton();
    fireEvent.click(screen.getByRole("button", { name: "Emoji" }));
    const popover = screen.getByRole("dialog", { name: "Emoji" }).parentElement;
    fakeLayout("emoji-button", new DOMRect(200, 600, 32, 32));
    fireEvent.scroll(document);
    expect(popover?.style.top).toBe("194px");
    fakeLayout("emoji-button", new DOMRect(150, 650, 32, 32));
    fireEvent(window, new Event("resize"));
    expect(popover?.style.left).toBe("150px");
  });

  it("closes on a press outside, but not on a press inside or on its own button", () => {
    renderButton();
    const button = screen.getByRole("button", { name: "Emoji" });
    fireEvent.click(button);
    fireEvent.pointerDown(screen.getByRole("searchbox", { name: "Search emoji" }));
    fireEvent.pointerDown(button);
    expect(screen.getByRole("dialog", { name: "Emoji" })).toBeTruthy();
    fireEvent.click(button);
    expect(screen.queryByRole("dialog", { name: "Emoji" })).toBeNull();
    fireEvent.click(button);
    fireEvent.pointerDown(document.body);
    expect(screen.queryByRole("dialog", { name: "Emoji" })).toBeNull();
  });

  it("Esc closes it and hands the focus back to the message field", () => {
    const { onClosed } = renderButton();
    fireEvent.click(screen.getByRole("button", { name: "Emoji" }));
    fireEvent.keyDown(screen.getByRole("searchbox", { name: "Search emoji" }), { key: "Escape" });
    expect(screen.queryByRole("dialog", { name: "Emoji" })).toBeNull();
    expect(onClosed).toHaveBeenCalledOnce();
  });

  it("keeps the focus in the search when the picker renders again (#1110)", () => {
    renderButton();
    fireEvent.click(screen.getByRole("button", { name: "Emoji" }));
    const search = screen.getByRole("searchbox", { name: "Search emoji" });
    act(() => {
      search.focus();
    });
    const scroller = document.querySelector(".emoji-picker__scroll");
    if (!scroller) throw new Error("no scroller");
    scroller.scrollTop = 40;
    fireEvent.scroll(scroller);
    expect(document.activeElement).toBe(search);
  });
});
