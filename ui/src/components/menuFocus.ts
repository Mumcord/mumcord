import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";

/**
 * Keeps the keyboard focus in a menu whose items change while it is open (spec 24, FR-24.13):
 * when the focused item disappears, the item now at its place takes the focus, i.e. the next
 * one, or the previous one when it was last. Focus that moved elsewhere on purpose (a sub-menu,
 * another window) is left alone.
 */
export function useKeepMenuFocus(ref: RefObject<HTMLElement | null>, selector: string): void {
  const last = useRef<{ element: HTMLElement; index: number } | null>(null);

  useEffect(() => {
    const menu = ref.current;
    if (!menu) return;
    const onFocusIn = (event: FocusEvent) => {
      const items = [...menu.querySelectorAll<HTMLElement>(selector)];
      const index = items.findIndex((item) => item === event.target);
      const element = items[index];
      last.current = element === undefined ? null : { element, index };
    };
    menu.addEventListener("focusin", onFocusIn);
    return () => {
      menu.removeEventListener("focusin", onFocusIn);
    };
  }, [ref, selector]);

  // After every render: an update of the items is a render.
  useLayoutEffect(() => {
    const menu = ref.current;
    const previous = last.current;
    if (!menu || !previous || previous.element.isConnected) return;
    const active = document.activeElement;
    if (active !== null && active !== document.body) return;
    const items = [...menu.querySelectorAll<HTMLElement>(selector)];
    items[Math.min(previous.index, items.length - 1)]?.focus();
  });
}
