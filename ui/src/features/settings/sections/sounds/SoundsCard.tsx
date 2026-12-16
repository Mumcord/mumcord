import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { announce } from "../../../../a11y/announcer";
import { getApi, type PackInfo } from "../../../../api";
import { Group } from "../../components/Section";
import { ChangedBadge } from "../../components/SettingBadges";
import { errorText } from "../../errors";
import type { SettingsSectionProps } from "../types";
import { ManagePacksDialog } from "./ManagePacksDialog";
import { syncSoundSettings, useSoundPacks } from "./soundPacks";
import { FallbackLine, SoundSourceCards } from "./SoundSourceCards";
import { usePackImport } from "./usePackImport";
import "./sounds.css";

const BOX = "M21 8 12 3 3 8v8l9 5 9-5zM3 8l9 5 9-5M12 13v8";
const UPLOAD = "M12 15V3M7 8l5-5 5 5M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4";

function IconButton({
  path,
  label,
  onClick,
}: {
  path: string;
  label: string;
  onClick: () => void;
}) {
  return (
    <button type="button" className="settings-button snd-icon-button" onClick={onClick}>
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <path d={path} />
      </svg>
      {label}
    </button>
  );
}

/** The notification volume slider of the Sounds card. */
function VolumeField({ settings, update }: SettingsSectionProps) {
  const { t } = useTranslation("settings");
  const volumeId = useId();
  const volumeHintId = useId();
  const volume = settings.notificationVolume;
  const shown = t("audio.percentValue", { percent: volume });
  const volumeLabel = t("sounds.volume");
  return (
    <div className="settings-field">
      <label htmlFor={volumeId} className="settings-field__label">
        {volumeLabel}
        <span className="setting-badges">
          <ChangedBadge label={volumeLabel} />
        </span>
      </label>
      <div className="overlay-settings__slider ntf-volume">
        <input
          id={volumeId}
          type="range"
          min={0}
          max={100}
          step={5}
          value={volume}
          aria-valuetext={shown}
          aria-describedby={volumeHintId}
          onChange={(event) => {
            update({ notificationVolume: Number(event.target.value) });
          }}
        />
        <output htmlFor={volumeId}>{shown}</output>
      </div>
      <p id={volumeHintId} className="settings-hint">
        {t("sounds.volumeHint")}
      </p>
    </div>
  );
}

/**
 * Sounds (#1115, FR-1.27b): the sources as cards (built-in themes, bundled and imported packs),
 * the fallback theme of a chosen pack, "Manage packs", "Import sound pack" and the volume.
 */
export function SoundsCard({ settings, update }: SettingsSectionProps) {
  const { t } = useTranslation("settings");
  const themeTitleId = useId();
  const themeHintId = useId();
  const { packs, reload } = useSoundPacks();
  const importing = usePackImport(settings, update);
  const [managing, setManaging] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const themeLabel = t("sounds.theme");

  const run = (action: Promise<unknown>, done: string, what: string) => {
    setError(null);
    action
      .then(() => syncSoundSettings(update))
      .then(
        () => {
          announce(done);
        },
        (cause: unknown) => {
          console.error(`${what} failed`, cause);
          setError(errorText(t, cause));
        },
      );
  };

  const remove = (pack: PackInfo) => {
    run(
      getApi()
        .soundPackRemove(pack.id)
        .then(() => {
          reload();
        }),
      t("sounds.removed", { pack: pack.manifest.name }),
      "Removing a sound pack",
    );
  };

  const failure = error ?? importing.failure;
  return (
    <Group
      title={t("sounds.title")}
      icon="volume"
      wide
      actions={
        <>
          <IconButton
            path={BOX}
            label={t("sounds.managePacks")}
            onClick={() => {
              setError(null);
              setManaging(true);
            }}
          />
          <IconButton path={UPLOAD} label={t("sounds.importPack")} onClick={importing.start} />
        </>
      }
    >
      <div className="ntf-theme">
        <p className="upd-settings-row__title">
          <span id={themeTitleId}>{themeLabel}</span>
          <span className="setting-badges">
            <ChangedBadge label={themeLabel} />
          </span>
        </p>
        <p id={themeHintId} className="settings-hint">
          {t("sounds.previewHint")}
        </p>
        <SoundSourceCards
          settings={settings}
          update={update}
          packs={packs}
          labelledBy={themeTitleId}
          describedBy={themeHintId}
          onRemove={remove}
        />
        <FallbackLine settings={settings} update={update} packs={packs} />
        {!managing && failure !== null && (
          <p className="settings-error" role="alert">
            {failure}
          </p>
        )}
      </div>
      <VolumeField settings={settings} update={update} />
      {managing && (
        <ManagePacksDialog
          settings={settings}
          packs={packs}
          error={error}
          onChoose={update}
          onRemove={remove}
          onResetAll={() => {
            run(
              getApi().customSoundReset(settings.customSounds.map((own) => own.event)),
              t("sounds.resetAllDone"),
              "Resetting the own sounds",
            );
          }}
          onImport={() => {
            setManaging(false);
            importing.start();
          }}
          onClose={() => {
            setManaging(false);
          }}
        />
      )}
      {importing.dialog}
    </Group>
  );
}
