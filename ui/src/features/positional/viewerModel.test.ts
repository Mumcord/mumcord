import { describe, expect, it } from "vitest";
import { i18n } from "../../i18n";
import {
  coneRotation,
  directionText,
  distanceText,
  mapPoint,
  rings,
  rowDetail,
  rowDistance,
  rowLabel,
  vectorText,
  type ViewerPersonData,
} from "./viewerModel";

const t = i18n.getFixedT("en", "settings");

function person(overrides: Partial<ViewerPersonData> = {}): ViewerPersonData {
  return {
    session: 1,
    name: "Left",
    side: -3,
    ahead: 0,
    east: -3,
    north: 0,
    distance: 3,
    sector: "left",
    height: "level",
    inRange: true,
    secondsSinceHeard: 0,
    stale: false,
    ...overrides,
  };
}

describe("viewer texts", () => {
  it("words distances in whole metres and below one metre", () => {
    expect(distanceText(t, 34.4)).toBe("34 m");
    expect(distanceText(t, 0.4)).toBe("< 1 m");
    expect(distanceText(t, 1)).toBe("1 m");
  });

  it("adds above or below to the direction", () => {
    expect(directionText(t, person())).toBe("left");
    expect(directionText(t, person({ sector: "aheadLeft", height: "below" }))).toBe(
      "ahead left, below",
    );
    expect(directionText(t, person({ sector: "ahead", height: "above" }))).toBe("ahead, above");
  });

  it("puts talking, stale and out of range into the row", () => {
    expect(rowDetail(t, person(), false)).toBe("left");
    expect(rowDetail(t, person({ sector: "behindRight" }), true)).toBe("Talking · behind right");
    expect(rowDetail(t, person({ stale: true, secondsSinceHeard: 12 }), false)).toBe(
      "left · Last heard 12 s ago",
    );
    const far = person({ inRange: false, distance: 40 });
    expect(rowDetail(t, far, false)).toBe("Out of range");
    expect(rowDistance(t, far, 15)).toBe("> 15 m");
    expect(rowDistance(t, person(), 15)).toBe("3 m");
  });

  it("names a row for screen readers", () => {
    expect(rowLabel(t, person(), false, 15)).toBe("Left, 3 metres, left");
    expect(rowLabel(t, person({ distance: 1 }), true, 15)).toBe("Left, talking, 1 metre, left");
    expect(rowLabel(t, person({ stale: true, secondsSinceHeard: 5 }), false, 15)).toBe(
      "Left, 3 metres, left, last heard 5 seconds ago",
    );
    expect(rowLabel(t, person({ inRange: false }), false, 15)).toBe(
      "Left, out of range, more than 15 metres",
    );
  });
});

describe("viewer map", () => {
  it("draws facing up from side and ahead, north up from the game axes", () => {
    const behind = person({ side: 0, ahead: -3, east: -3, north: 0 });
    expect(mapPoint(behind, "facingUp", 15)).toEqual({ x: 0, y: 0.2 });
    expect(mapPoint(behind, "northUp", 15)).toEqual({ x: -0.2, y: -0 });
  });

  it("turns the cone only in north up", () => {
    expect(coneRotation("facingUp", Math.PI / 2)).toBe(0);
    expect(coneRotation("northUp", Math.PI / 2)).toBe(90);
    expect(coneRotation("northUp", null)).toBe(0);
  });

  it("has rings at the minimum, half the maximum and the maximum", () => {
    expect(rings(1, 15)).toEqual([1, 7.5, 15]);
    expect(rings(0, 10)).toEqual([5, 10]);
    expect(rings(5, 10)).toEqual([5, 10]);
  });

  it("shows vectors with one decimal", () => {
    expect(vectorText([1, -2.25, 0.04], "en")).toBe("1.0, -2.3, 0.0");
  });
});
