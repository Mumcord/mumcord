import { describe, expect, it } from "vitest";
import { fitSize, resizeRect, type SizeRules } from "./floatingWidgetGeometry";

// 16:9 content under a 30 px title bar, at least 320 px wide.
const VIDEO: SizeRules = { min: { width: 320, height: 180 }, aspect: 16 / 9, chrome: 30 };

describe("fitSize with an aspect ratio", () => {
  it("raises a too-small widget to the minimum content size plus the title bar", () => {
    const size = fitSize({ width: 100, height: 100 }, { width: 1000, height: 800 }, VIDEO);
    expect(size.width).toBeCloseTo(320);
    expect(size.height).toBeCloseTo(210);
  });

  it("shrinks a too-wide widget to the bounds and keeps the ratio", () => {
    const size = fitSize({ width: 2000, height: 1200 }, { width: 640, height: 800 }, VIDEO);
    expect(size.width).toBe(640);
    expect(size.height).toBeCloseTo(640 / (16 / 9) + 30);
  });

  it("shrinks a too-tall widget to the bounds and keeps the ratio", () => {
    const size = fitSize({ width: 900, height: 900 }, { width: 1600, height: 330 }, VIDEO);
    expect(size.height).toBe(330);
    expect(size.width).toBeCloseTo((330 - 30) * (16 / 9));
  });

  it("counts the fixed extra height below the content", () => {
    const rules = { ...VIDEO, extra: 50 };
    const size = fitSize({ width: 640, height: 10 }, { width: 1600, height: 900 }, rules);
    expect(size.height).toBeCloseTo(640 / (16 / 9) + 30 + 50);
  });
});

describe("resizeRect", () => {
  const bounds = { width: 1000, height: 700 };
  const free: SizeRules = { min: { width: 320, height: 180 }, chrome: 0 };

  it("grows from the east edge without moving the left side", () => {
    const rect = resizeRect({ x: 100, y: 100, width: 400, height: 300 }, "e", 50, 0, bounds, free);
    expect(rect).toEqual({ x: 100, y: 100, width: 450, height: 300 });
  });

  it("grows from the north-west corner keeping the opposite corner in place", () => {
    const rect = resizeRect(
      { x: 100, y: 100, width: 400, height: 300 },
      "nw",
      -40,
      -20,
      bounds,
      free,
    );
    expect(rect).toEqual({ x: 60, y: 80, width: 440, height: 320 });
  });

  it("never grows past the window", () => {
    const rect = resizeRect({ x: 800, y: 0, width: 150, height: 300 }, "e", 500, 0, bounds, free);
    expect(rect.x + rect.width).toBeLessThanOrEqual(1000);
  });

  it("follows the dominant direction when the ratio is fixed", () => {
    const start = { x: 0, y: 0, width: 640, height: 640 / (16 / 9) + 30 };
    const wide = resizeRect(start, "se", 160, 10, bounds, VIDEO);
    expect(wide.width).toBeCloseTo(800);
    expect(wide.height).toBeCloseTo(800 / (16 / 9) + 30);
    const tall = resizeRect(start, "se", 10, 120, bounds, VIDEO);
    expect(tall.height).toBeCloseTo(start.height + 120);
    expect(tall.width).toBeCloseTo((tall.height - 30) * (16 / 9));
  });
});
