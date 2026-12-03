/** Where the listening popover opens. */
export interface ListenAnchor {
  /** Left edge and bottom of the control that opened the popover. */
  x: number;
  y: number;
  /** Top edge of that control, so the popover can open upwards when there is no room below. */
  top: number;
  /** Gets the focus back when the popover closes. */
  opener: HTMLElement | null;
}

/** Where a popover opened by `opener` goes. */
export function anchorOf(opener: HTMLElement): ListenAnchor {
  const rect = opener.getBoundingClientRect();
  return { x: rect.left, y: rect.bottom + 4, top: rect.top - 4, opener };
}
