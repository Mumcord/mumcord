/**
 * Where an emoji picker goes next to its anchor (issue #1110): on the preferred side, flipped to
 * the other one when only that has room, then shifted so it stays inside the window. Pure
 * functions in CSS pixels so the maths can be tested without a layout engine.
 */

export type Side = "top" | "bottom";
/** Which edge of the anchor the popover lines up with: its left (`start`) or its right (`end`). */
export type Align = "start" | "end";

export interface Rect {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface Size {
  width: number;
  height: number;
}

/** Space between the anchor and the popover. */
const GAP = 6;
/** Minimum distance between the popover and the window edge. */
const MARGIN = 8;

function clamp(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(value, max));
}

export function placePopover(
  anchor: Rect,
  size: Size,
  viewport: Size,
  side: Side,
  align: Align,
): { left: number; top: number; side: Side } {
  const room: Record<Side, number> = {
    top: anchor.top - GAP - MARGIN,
    bottom: viewport.height - anchor.bottom - GAP - MARGIN,
  };
  const other: Side = side === "top" ? "bottom" : "top";
  const chosen = room[side] >= size.height || room[side] >= room[other] ? side : other;
  const top = chosen === "top" ? anchor.top - GAP - size.height : anchor.bottom + GAP;
  const left = align === "start" ? anchor.left : anchor.right - size.width;
  return {
    side: chosen,
    left: clamp(left, MARGIN, viewport.width - MARGIN - size.width),
    top: clamp(top, MARGIN, viewport.height - MARGIN - size.height),
  };
}
