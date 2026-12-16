/**
 * Where a popover goes next to its anchor (emoji pickers #1110, profile hover card #1112): on the
 * preferred side, flipped to the opposite one when only that has room, then shifted so it stays
 * inside the window. Pure functions in CSS pixels so the maths can be tested without a layout
 * engine.
 */

export type Side = "top" | "bottom" | "left" | "right";
/**
 * Which edge of the anchor the popover lines up with along that side: its left or top (`start`),
 * or its right or bottom (`end`).
 */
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

/** Default space between the anchor and the popover. */
const GAP = 6;
/** Minimum distance between the popover and the window edge. */
export const MARGIN = 8;

const OPPOSITE: Record<Side, Side> = { top: "bottom", bottom: "top", left: "right", right: "left" };

function clamp(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(value, max));
}

/** Room for the popover on each side of `anchor`, inside the window margins. */
export function roomAround(anchor: Rect, viewport: Size, gap = GAP): Record<Side, number> {
  return {
    top: anchor.top - gap - MARGIN,
    bottom: viewport.height - anchor.bottom - gap - MARGIN,
    left: anchor.left - gap - MARGIN,
    right: viewport.width - anchor.right - gap - MARGIN,
  };
}

export function placePopover(
  anchor: Rect,
  size: Size,
  viewport: Size,
  side: Side,
  align: Align,
  gap = GAP,
): { left: number; top: number; side: Side } {
  const room = roomAround(anchor, viewport, gap);
  const vertical = side === "top" || side === "bottom";
  const needed = vertical ? size.height : size.width;
  const other = OPPOSITE[side];
  const chosen = room[side] >= needed || room[side] >= room[other] ? side : other;
  let left: number;
  let top: number;
  if (vertical) {
    top = chosen === "top" ? anchor.top - gap - size.height : anchor.bottom + gap;
    left = align === "start" ? anchor.left : anchor.right - size.width;
  } else {
    left = chosen === "left" ? anchor.left - gap - size.width : anchor.right + gap;
    top = align === "start" ? anchor.top : anchor.bottom - size.height;
  }
  return {
    side: chosen,
    left: clamp(left, MARGIN, viewport.width - MARGIN - size.width),
    top: clamp(top, MARGIN, viewport.height - MARGIN - size.height),
  };
}
