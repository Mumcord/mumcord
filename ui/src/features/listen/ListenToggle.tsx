import { useState } from "react";
import { useTranslation } from "react-i18next";
import { EarIcon } from "./EarIcon";
import { anchorOf, type ListenAnchor } from "./anchor";
import { ListenPopover } from "./ListenPopover";
import type { ListenControl } from "./useListenControl";
import "./listen.css";

/**
 * "Listen" / "Listening" button in the channel header (spec 17). "Listen" starts listening;
 * "Listening" opens the popover, where listening is stopped. Not offered on servers before 1.4
 * (FR-17.13), for the own voice channel (FR-17.1) or without the permission (the channel menu
 * explains why, FR-17.10). `compact` shows only the ear in a narrow header (issue #1098); the
 * label then stays for screen readers and moves into the tooltip.
 */
export function ListenToggle({
  control,
  compact = false,
}: {
  control: ListenControl;
  compact?: boolean;
}) {
  const { t } = useTranslation("listen");
  const [anchor, setAnchor] = useState<ListenAnchor | null>(null);
  if (!control.supported || control.own) return null;
  if (!control.listening && !control.allowed) return null;
  const label = control.listening ? t("header.listening") : t("header.listen");
  const paused = control.paused ? t("pill.paused") : undefined;

  return (
    <>
      <button
        type="button"
        className="listen-toggle"
        aria-pressed={control.listening}
        aria-haspopup={control.listening ? "dialog" : undefined}
        aria-expanded={control.listening ? anchor !== null : undefined}
        data-paused={control.paused}
        data-compact={compact}
        data-tooltip={compact ? label : paused}
        data-tooltip-detail={compact ? paused : undefined}
        disabled={control.busy}
        onClick={(event) => {
          if (!control.listening) control.start();
          else setAnchor(anchor === null ? anchorOf(event.currentTarget) : null);
        }}
      >
        <EarIcon />
        <span className={compact ? "visually-hidden" : undefined}>{label}</span>
      </button>
      {anchor && control.listening && (
        <ListenPopover
          control={control}
          anchor={anchor}
          onClose={() => {
            setAnchor(null);
          }}
        />
      )}
    </>
  );
}
