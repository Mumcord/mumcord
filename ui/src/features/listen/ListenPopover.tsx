import { useCallback, useEffect, useLayoutEffect, useRef, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import type { ListenAnchor } from "./anchor";
import { EarIcon } from "./EarIcon";
import { ListenLowering } from "./ListenLowering";
import { ListenVolume } from "./ListenVolume";
import type { ListenControl } from "./useListenControl";
import "./listen.css";

/** Gap kept between the popover and the window edge. */
const EDGE = 8;
/** What Tab moves between inside the popover. */
const CONTROLS = "input, button";

interface ListenPopoverProps {
  control: ListenControl;
  anchor: ListenAnchor;
  onClose: () => void;
}

/**
 * What listening to a channel means, its volume and the way to stop it (spec 17, mockup state
 * 3). Opened
 * from the ear pill in the tree and from the "Listening" button in the channel header.
 */
export function ListenPopover({ control, anchor, onClose }: ListenPopoverProps) {
  const { t } = useTranslation("listen");
  const ref = useRef<HTMLDivElement>(null);
  const title = t("popover.title", { channel: control.channel });

  const close = useCallback(
    (returnFocus: boolean) => {
      onClose();
      if (returnFocus && anchor.opener?.isConnected) anchor.opener.focus();
    },
    [onClose, anchor],
  );

  useEffect(() => {
    const dismiss = () => {
      onClose();
    };
    const onPointerDown = (event: PointerEvent) => {
      if (!(event.target instanceof Node && ref.current?.contains(event.target))) dismiss();
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("blur", dismiss);
    window.addEventListener("resize", dismiss);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("blur", dismiss);
      window.removeEventListener("resize", dismiss);
    };
  }, [onClose]);

  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return;
    const left = Math.max(EDGE, Math.min(anchor.x, window.innerWidth - element.offsetWidth - EDGE));
    const fitsBelow = anchor.y + element.offsetHeight + EDGE <= window.innerHeight;
    const wanted = fitsBelow ? anchor.y : anchor.top - element.offsetHeight;
    const top = Math.max(EDGE, Math.min(wanted, window.innerHeight - element.offsetHeight - EDGE));
    element.style.left = `${String(left)}px`;
    element.style.top = `${String(top)}px`;
    element.querySelector<HTMLElement>(CONTROLS)?.focus();
  }, [anchor]);

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close(true);
    } else if (event.key === "Tab") {
      // Tab goes round the controls inside, so focus cannot leave the open popover.
      const controls = [...(ref.current?.querySelectorAll<HTMLElement>(CONTROLS) ?? [])];
      const index = controls.findIndex((control) => control === document.activeElement);
      const next = index + (event.shiftKey ? -1 : 1);
      event.preventDefault();
      controls[(next + controls.length) % controls.length]?.focus();
    }
  }

  return createPortal(
    // The dialog only listens for Escape and Tab; both reach it from the controls inside.
    // eslint-disable-next-line jsx-a11y/no-noninteractive-element-interactions
    <div
      ref={ref}
      className="listen-popover"
      role="dialog"
      aria-label={title}
      onKeyDown={onKeyDown}
    >
      <p className="listen-popover__title">{title}</p>
      <p className="listen-popover__text">
        {control.ownChannel === null
          ? t("popover.bodyNoVoice")
          : t("popover.body", { own: control.ownChannel })}{" "}
        {t("popover.visible")}
      </p>
      {control.paused && <p className="listen-popover__text">{t("pill.paused")}</p>}
      <ListenVolume control={control} />
      <ListenLowering control={control} />
      <button
        type="button"
        className="listen-popover__stop"
        onClick={() => {
          control.stop();
          close(true);
        }}
      >
        <EarIcon />
        {t("popover.stop")}
      </button>
    </div>,
    document.body,
  );
}
