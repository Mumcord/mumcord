/**
 * Groups of the quick-settings menu (Sharing, Beta) that open to the side as submenus instead of
 * growing the menu (#1119). A group opens on click, after a short hover (useSubmenus), or with
 * → / Enter; the submenu sits right of its row and flips left near the window edge.
 */
import {
  Children,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { placePopover, type Side } from "../../components/popoverPlacement";

/** Space between the group row and its submenu. */
const GAP = 12;
/**
 * The submenu's padding and border, so its last row lines up with the group row (the submenu
 * grows upwards from there).
 */
const INSET = 9;
const ITEM = '[role="menuitemcheckbox"], [role="menuitemradio"], [role="menuitem"]';

/** A group row that opens its settings to the side, with their number next to the name. */
export function SubmenuGroup({
  id,
  label,
  open,
  focusFirst,
  onOpen,
  icon,
  link,
  children,
}: {
  /** Names the group for the shared hover and keyboard handling. */
  id: string;
  label: string;
  open: boolean;
  /** Moves the focus to the first item once the submenu shows (opened with the keyboard). */
  focusFirst: boolean;
  onOpen: () => void;
  /** The chevron at the end of the row. */
  icon: ReactNode;
  /** A row after the settings that opens their page; it is not a setting, so it is not counted. */
  link?: ReactNode;
  children: ReactNode;
}) {
  const panelId = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const [side, setSide] = useState<Side>("right");

  useLayoutEffect(() => {
    const element = panel.current;
    const row = trigger.current;
    if (!open || !element || !row) return;
    const anchor = row.getBoundingClientRect();
    const place = placePopover(
      { left: anchor.left, right: anchor.right, top: anchor.top, bottom: anchor.bottom + INSET },
      { width: element.offsetWidth, height: element.offsetHeight },
      { width: window.innerWidth, height: window.innerHeight },
      "right",
      "end",
      GAP,
    );
    element.style.left = `${String(place.left)}px`;
    element.style.top = `${String(place.top)}px`;
    setSide(place.side);
  }, [open]);

  useEffect(() => {
    if (open && focusFirst) panel.current?.querySelector<HTMLElement>(ITEM)?.focus();
  }, [open, focusFirst]);

  return (
    <>
      <button
        ref={trigger}
        type="button"
        role="menuitem"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        tabIndex={-1}
        data-submenu={id}
        className="quick-settings__row quick-settings__group"
        onClick={onOpen}
      >
        <span className="quick-settings__label">{label}</span>
        <span className="quick-settings__count" aria-hidden="true">
          {Children.toArray(children).length}
        </span>
        <span className="quick-settings__chevron" aria-hidden="true">
          {icon}
        </span>
      </button>
      {open && (
        <div
          ref={panel}
          id={panelId}
          role="menu"
          aria-label={label}
          tabIndex={-1}
          data-side={side}
          className="quick-settings__submenu"
        >
          {children}
          {link === undefined ? null : (
            <>
              <div className="quick-settings__divider" role="separator" />
              {link}
            </>
          )}
        </div>
      )}
    </>
  );
}
