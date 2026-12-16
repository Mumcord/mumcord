/**
 * Which quick-settings group (Sharing, Beta) has its submenu open (#1119), with hover intent: a
 * group opens after the pointer rests on its row, another row closes it. Moving the pointer
 * diagonally from the row into the submenu crosses other rows; a short grace triangle keeps the
 * submenu open on that way.
 */
import { useEffect, useRef, useState, type PointerEvent } from "react";

/** How long the pointer rests on a row before its submenu opens or the open one closes. */
export const HOVER_DELAY = 200;
/** How long a diagonal move towards the open submenu may take before other rows react again. */
export const GRACE_TIME = 400;

const PANEL = ".quick-settings__submenu";
const TRIGGER = "[data-submenu]";
const ROW = ".quick-settings__row";

export interface Point {
  x: number;
  y: number;
}

/** Whether `p` lies inside the triangle `a b c` (edges included). */
export function insideTriangle(p: Point, a: Point, b: Point, c: Point): boolean {
  const cross = (from: Point, to: Point) =>
    (to.x - from.x) * (p.y - from.y) - (to.y - from.y) * (p.x - from.x);
  const ab = cross(a, b);
  const bc = cross(b, c);
  const ca = cross(c, a);
  return (ab >= 0 && bc >= 0 && ca >= 0) || (ab <= 0 && bc <= 0 && ca <= 0);
}

/** The open group and whether the keyboard opened it (then its first item gets the focus). */
export interface OpenGroup {
  key: string;
  focus: boolean;
}

/**
 * Which group is open, with hover intent and the grace triangle. `root` is the main menu; the
 * submenus are rendered inside it, so its pointer events see them too.
 */
export function useSubmenus(root: { current: HTMLElement | null }) {
  const [open, setOpenState] = useState<OpenGroup | null>(null);
  const openRef = useRef<OpenGroup | null>(null);
  const timer = useRef<number | undefined>(undefined);
  const grace = useRef<{ corners: [Point, Point, Point]; until: number } | null>(null);
  /** Last pointer position on the open group's row, where a move towards the submenu starts. */
  const onTrigger = useRef<Point | null>(null);

  const clearTimer = () => {
    window.clearTimeout(timer.current);
    timer.current = undefined;
  };

  useEffect(() => clearTimer, []);

  const setOpen = (next: OpenGroup | null) => {
    clearTimer();
    grace.current = null;
    const current = openRef.current;
    // Closing a submenu that holds the focus hands it back to its row, so the keys keep working.
    if (current !== null && current.key !== next?.key) {
      const panel = root.current?.querySelector(PANEL);
      if (panel?.contains(document.activeElement) === true) {
        root.current
          ?.querySelector<HTMLElement>(`[data-submenu="${current.key}"]`)
          ?.focus({ preventScroll: true });
      }
    }
    openRef.current = next;
    setOpenState(next);
  };

  const later = (key: string | null, delay: number) => {
    clearTimer();
    timer.current = window.setTimeout(() => {
      timer.current = undefined;
      setOpen(key === null ? null : { key, focus: false });
    }, delay);
  };

  const onPointerMove = (event: PointerEvent<HTMLElement>) => {
    if (event.pointerType === "touch" || !(event.target instanceof Element)) return;
    const point = { x: event.clientX, y: event.clientY };
    if (event.target.closest(PANEL) !== null) {
      clearTimer();
      grace.current = null;
      return;
    }
    const trigger = event.target.closest<HTMLElement>(TRIGGER);
    // Rows that are not groups close the open submenu; the gaps between rows change nothing.
    let key: string | null;
    if (trigger !== null) key = trigger.dataset.submenu ?? null;
    else if (event.target.closest(ROW) !== null) key = null;
    else return;
    const current = openRef.current;
    if (key === current?.key) {
      clearTimer();
      grace.current = null;
      onTrigger.current = point;
      return;
    }
    if (current !== null && onTrigger.current !== null) {
      const panel = root.current?.querySelector<HTMLElement>(PANEL);
      if (panel) {
        const rect = panel.getBoundingClientRect();
        const x = panel.dataset.side === "left" ? rect.right : rect.left;
        grace.current = {
          corners: [onTrigger.current, { x, y: rect.top }, { x, y: rect.bottom }],
          until: performance.now() + GRACE_TIME,
        };
      }
      onTrigger.current = null;
    }
    const zone = grace.current;
    if (zone !== null) {
      const left = zone.until - performance.now();
      if (left > 0 && insideTriangle(point, ...zone.corners)) {
        // On the way to the submenu: decide once the move ends, unless it reaches the submenu.
        later(key, left);
        return;
      }
      grace.current = null;
    }
    if (key === null && current === null) clearTimer();
    else later(key, HOVER_DELAY);
  };

  return { open, setOpen, onPointerMove, onPointerLeave: clearTimer };
}
