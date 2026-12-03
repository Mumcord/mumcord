import { useId } from "react";
import { useTranslation } from "react-i18next";
import { Group } from "../components/Section";
import { DUCKING_MAX_PERCENT, DUCKING_MIN_PERCENT } from "./DuckingGroup";
import type { SettingsSectionProps } from "./types";

/**
 * Auto-lower of listened channels (FR-17.26): the one global level they drop to while people in
 * the own channel talk. Which channels do it is switched per channel, in the volume popover.
 */
export function ListenDuckingGroup({ settings, update }: SettingsSectionProps) {
  const { t } = useTranslation("settings");
  const id = useId();
  const hintId = `${id}-hint`;
  const shown = t("audio.duckingLevelValue", { percent: settings.listenDuckingPercent });
  return (
    <Group title={t("audio.listenedChannels")} icon="headphones">
      <div className="settings-field overlay-settings__slider">
        <label htmlFor={id}>{t("audio.listenLevel")}</label>
        <input
          id={id}
          type="range"
          min={DUCKING_MIN_PERCENT}
          max={DUCKING_MAX_PERCENT}
          step={5}
          value={settings.listenDuckingPercent}
          aria-valuetext={shown}
          aria-describedby={hintId}
          onChange={(event) => {
            update({ listenDuckingPercent: Number(event.target.value) });
          }}
        />
        <output htmlFor={id}>{shown}</output>
      </div>
      <p id={hintId} className="settings-hint">
        {t("audio.listenLevelHint")}
      </p>
    </Group>
  );
}
