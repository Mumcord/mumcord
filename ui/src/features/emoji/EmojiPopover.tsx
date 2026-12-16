/**
 * The overlay an emoji picker opens in (issue #1110). It is portalled to the body and fixed to
 * the window, so opening it never changes the layout or the scroll position of the message
 * list; near a window edge it flips to the other side of its anchor and shifts to stay inside.
 */
import {
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useRef,
  type ReactNode,
  type RefObject,
} from "react";
import { createPortal } from "react-dom";
import { placePopover, type Align, type Side } from "../../components/popoverPlacement";

export function EmojiPopover({
  anchor,
  side,
  align,
  className,
  onDismiss,
  children,
}: {
  /** The element the popover opens next to; a press on it does not dismiss the popover. */
  anchor: RefObject<HTMLElement | null>;
  side: Side;
  align: Align;
  className: string;
  /** A press outside the popover and its anchor. */
  onDismiss: () => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const dismiss = useEffectEvent(onDismiss);
  const place = useEffectEvent(() => {
    const element = ref.current;
    const target = anchor.current;
    if (!element || !target) return;
    const { left, top } = placePopover(
      target.getBoundingClientRect(),
      { width: element.offsetWidth, height: element.offsetHeight },
      { width: window.innerWidth, height: window.innerHeight },
      side,
      align,
    );
    element.style.left = `${String(left)}px`;
    element.style.top = `${String(top)}px`;
  });

  useLayoutEffect(() => {
    place();
  }, []);

  useEffect(() => {
    const onDown = (event: PointerEvent) => {
      const target = event.target;
      if (
        target instanceof Node &&
        (ref.current?.contains(target) || anchor.current?.contains(target))
      )
        return;
      dismiss();
    };
    // The anchor moves when the window or the message list scrolls or resizes.
    const follow = () => {
      place();
    };
    document.addEventListener("pointerdown", onDown);
    document.addEventListener("scroll", follow, true);
    window.addEventListener("resize", follow);
    return () => {
      document.removeEventListener("pointerdown", onDown);
      document.removeEventListener("scroll", follow, true);
      window.removeEventListener("resize", follow);
    };
  }, [anchor]);

  return createPortal(
    <div ref={ref} className={`emoji-popover ${className}`}>
      {children}
    </div>,
    document.body,
  );
}
