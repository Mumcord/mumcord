import { useState, type KeyboardEvent, type MouseEvent } from "react";
import { useT } from "../../i18n/useT";
import type { ChannelAction } from "../channels";
import { EarIcon } from "./EarIcon";
import { anchorOf, type ListenAnchor } from "./anchor";
import { ListenPopover } from "./ListenPopover";
import { useListenControl } from "./useListenControl";
import "./listen.css";

/**
 * Ear pill of a listened channel in the tree (spec 17, mockup state 2). It opens the listening
 * popover; stopping takes a second step there, so a stray click never cuts the audio. Hidden
 * while the user is inside the channel (FR-17.8) and dimmed while voice is paused (FR-17.9).
 * Its presence also draws the row's accent bar (`listen.css`).
 */
export function ListenPill({ channelId, name, tabbable }: ChannelAction) {
  const t = useT("listen");
  const control = useListenControl(channelId);
  const [anchor, setAnchor] = useState<ListenAnchor | null>(null);
  if (!control.listening || control.own) return null;

  // The row selects on click, joins on double-click and selects on Enter/Space; the pill must not.
  const stop = (event: MouseEvent) => {
    event.stopPropagation();
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Enter" || event.key === " ") event.stopPropagation();
  };
  const label = t("pill.label", { channel: name });

  return (
    <>
      <button
        type="button"
        className="listen-pill"
        data-paused={control.paused}
        // The icon is an aria-hidden SVG without text, so it does not join the treeitem's visible text (WCAG 2.5.3).
        aria-label={control.paused ? `${label}. ${t("pill.paused")}` : label}
        aria-haspopup="dialog"
        aria-expanded={anchor !== null}
        data-tooltip={control.paused ? t("pill.paused") : undefined}
        tabIndex={tabbable ? 0 : -1}
        onClick={(event) => {
          event.stopPropagation();
          setAnchor(anchor === null ? anchorOf(event.currentTarget) : null);
        }}
        onDoubleClick={stop}
        onKeyDown={onKeyDown}
      >
        <EarIcon />
      </button>
      {anchor && (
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
