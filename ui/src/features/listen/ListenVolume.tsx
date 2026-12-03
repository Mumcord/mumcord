import { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ListenControl } from "./useListenControl";
import "./listen.css";

/** Range of a listened channel's volume, in percent (FR-17.18). */
export const LISTEN_VOLUME_MAX = 150;
export const LISTEN_VOLUME_STEP = 5;

interface ListenVolumeProps {
  control: ListenControl;
  /** Inside the channel menu: shorter, without the 100 % mark, and outside the tab order. */
  inMenu?: boolean;
}

/**
 * Volume slider of a listened channel (spec 17, mockup state 3 and "menu variant"). While it is
 * dragged the engine gets at most one update per animation frame, and the level is only saved
 * when the drag ends (keyboard: with every step).
 */
export function ListenVolume({ control, inMenu = false }: ListenVolumeProps) {
  const { t } = useTranslation("listen");
  const id = useId();
  // The level under the thumb while the user moves it; the engine's own value otherwise.
  const [draft, setDraft] = useState<number | null>(null);
  const pending = useRef<number | null>(null);
  const frame = useRef<number | null>(null);
  const { setVolume } = control;
  const percent = draft ?? control.volumePercent;

  useEffect(
    () => () => {
      if (frame.current !== null) cancelAnimationFrame(frame.current);
    },
    [],
  );

  const preview = (next: number) => {
    setDraft(next);
    pending.current = next;
    frame.current ??= requestAnimationFrame(() => {
      frame.current = null;
      if (pending.current !== null) setVolume(pending.current, false);
      pending.current = null;
    });
  };
  const commit = () => {
    if (draft === null) return;
    if (frame.current !== null) cancelAnimationFrame(frame.current);
    frame.current = null;
    pending.current = null;
    setVolume(draft, true);
    setDraft(null);
  };

  const shown = percent === 0 ? t("volume.muted") : t("volume.value", { percent });
  return (
    <div className="listen-volume" data-menu={inMenu}>
      <div className="listen-volume__head">
        <label htmlFor={id}>{inMenu ? t("volume.menuTitle") : t("volume.title")}</label>
        <output htmlFor={id}>{shown}</output>
      </div>
      <div className="listen-volume__slider">
        <input
          id={id}
          type="range"
          min={0}
          max={LISTEN_VOLUME_MAX}
          step={LISTEN_VOLUME_STEP}
          value={percent}
          tabIndex={inMenu ? -1 : undefined}
          aria-label={t("volume.label", { channel: control.channel })}
          aria-valuetext={percent === 0 ? t("volume.muted") : t("volume.valueText", { percent })}
          onChange={(event) => {
            preview(Number(event.target.value));
          }}
          onPointerUp={commit}
          onKeyUp={commit}
          onBlur={commit}
        />
        {!inMenu && (
          <span
            className="listen-volume__tick"
            style={{ left: `${String((100 / LISTEN_VOLUME_MAX) * 100)}%` }}
            aria-hidden="true"
          >
            {t("volume.value", { percent: 100 })}
          </span>
        )}
      </div>
    </div>
  );
}
