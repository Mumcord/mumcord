import { placePopover, roomAround, type Rect } from "../../components/popoverPlacement";

/** Space between the person and the preview. */
const GAP_PX = 8;

/**
 * Viewport position for the profile card next to `anchor`, with the placement of every popover
 * (#1112): right of it, else left, else below or above; always inside the window. Never over the
 * anchor, so clicks reach it.
 */
export function placeNextTo(
  anchor: Rect,
  width: number,
  height: number,
  viewportWidth: number,
  viewportHeight: number,
): { left: number; top: number } {
  const viewport = { width: viewportWidth, height: viewportHeight };
  const room = roomAround(anchor, viewport, GAP_PX);
  // A row as wide as the window leaves no room beside it: then the card goes below or above.
  const beside = room.right >= width || room.left >= width;
  const { left, top } = placePopover(
    anchor,
    { width, height },
    viewport,
    beside ? "right" : "bottom",
    "start",
    GAP_PX,
  );
  return { left, top };
}
