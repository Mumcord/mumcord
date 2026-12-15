import { describe, expect, it } from "vitest";
import { placePopover } from "./popoverPlacement";

const WINDOW = { width: 1024, height: 768 };
const PICKER = { width: 360, height: 400 };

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

describe("placePopover beside the anchor", () => {
  const anchor = { left: 100, top: 300, right: 300, bottom: 330 };
  const card = { width: 288, height: 200 };

  it("opens on the right, top-aligned, and flips to the left at the right edge", () => {
    expect(placePopover(anchor, card, WINDOW, "right", "start", 8)).toEqual({
      side: "right",
      left: 308,
      top: 300,
    });
    expect(
      placePopover(
        { left: 900, top: 300, right: 1010, bottom: 330 },
        card,
        WINDOW,
        "right",
        "start",
        8,
      ),
    ).toEqual({ side: "left", left: 604, top: 300 });
  });

  it("lines up with the anchor's bottom on request and stays inside the window", () => {
    expect(placePopover(anchor, card, WINDOW, "left", "end", 8)).toEqual({
      side: "right",
      left: 308,
      top: 130,
    });
    expect(
      placePopover({ ...anchor, top: 740, bottom: 760 }, card, WINDOW, "right", "start").top,
    ).toBe(WINDOW.height - 8 - card.height);
  });
});
