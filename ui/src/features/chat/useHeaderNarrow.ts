import { useEffect, useState } from "react";

const rootRemPx = () => parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;

/**
 * Whether the chat header around the element is narrower than `rem` root ems (issues #1098,
 * #1104). Parts of the header use it to drop their labels before they would overlap. It measures
 * the whole `.chat-header`, whose width does not depend on those labels, so collapsing a label
 * never feeds back into the measurement; rem follows the user's font scaling. Pass the returned
 * `ref` as the element's ref.
 */
export function useHeaderNarrow(rem: number): {
  ref: (element: HTMLElement | null) => void;
  narrow: boolean;
} {
  const [element, setElement] = useState<HTMLElement | null>(null);
  const [narrow, setNarrow] = useState(false);
  useEffect(() => {
    if (!element || typeof ResizeObserver === "undefined") return;
    const header = element.closest<HTMLElement>(".chat-header") ?? element;
    const observer = new ResizeObserver(() => {
      setNarrow(header.clientWidth < rem * rootRemPx());
    });
    observer.observe(header);
    return () => {
      observer.disconnect();
    };
  }, [element, rem]);
  return { ref: setElement, narrow };
}
