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
 * explains why, FR-17.10).
 */
export function ListenToggle({ control }: { control: ListenControl }) {
  const { t } = useTranslation("listen");
  const [anchor, setAnchor] = useState<ListenAnchor | null>(null);
  if (!control.supported || control.own) return null;
  if (!control.listening && !control.allowed) return null;

  return (
    <>
      <button
        type="button"
        className="listen-toggle"
        aria-pressed={control.listening}
        aria-haspopup={control.listening ? "dialog" : undefined}
        aria-expanded={control.listening ? anchor !== null : undefined}
        data-paused={control.paused}
        data-tooltip={control.paused ? t("pill.paused") : undefined}
        disabled={control.busy}
        onClick={(event) => {
          if (!control.listening) control.start();
          else setAnchor(anchor === null ? anchorOf(event.currentTarget) : null);
        }}
      >
        <EarIcon />
        {control.listening ? t("header.listening") : t("header.listen")}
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
