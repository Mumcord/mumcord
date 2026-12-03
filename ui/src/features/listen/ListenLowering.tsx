import { useId } from "react";
import { useTranslation } from "react-i18next";
import { useListenDuckingPercent } from "../../app/preferences";
import type { ListenControl } from "./useListenControl";
import "./listen.css";

interface ListenLoweringProps {
  control: ListenControl;
  /** Inside the channel menu: the label alone, and outside the tab order. */
  inMenu?: boolean;
}

/**
 * "Lower while my channel talks" of a listened channel (FR-17.24, mockup state 3 and "menu
 * variant"). The help text names the current global level from Settings → Audio (deviation 3).
 */
export function ListenLowering({ control, inMenu = false }: ListenLoweringProps) {
  const { t } = useTranslation("listen");
  const id = useId();
  const hintId = `${id}-hint`;
  const percent = useListenDuckingPercent();
  return (
    <div className="listen-lowering" data-menu={inMenu}>
      <input
        id={id}
        type="checkbox"
        checked={control.lowerWhileTalking}
        tabIndex={inMenu ? -1 : undefined}
        aria-describedby={inMenu ? undefined : hintId}
        onChange={(event) => {
          control.setLowering(event.target.checked);
        }}
      />
      <div className="listen-lowering__text">
        <label htmlFor={id}>{t("lower.label")}</label>
        {!inMenu && (
          <p id={hintId} className="listen-lowering__hint">
            {control.ownChannel === null
              ? t("lower.hintNoVoice", { percent })
              : t("lower.hint", { percent, own: control.ownChannel })}
          </p>
        )}
      </div>
    </div>
  );
}
