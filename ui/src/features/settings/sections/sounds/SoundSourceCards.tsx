import { useId } from "react";
import { useTranslation } from "react-i18next";
import { getApi, type PackInfo, type SoundTheme } from "../../../../api";
import { Select } from "../../../../components/Select";
import type { SettingsSectionProps } from "../types";
import { PlayButton } from "./PlayButton";
import { preview } from "./soundPacks";
import { choosePack, chosenPack, DEFAULT_PACK, fallbackPack, fallbackPacks } from "./soundSources";
import { packMeta, SOUND_THEMES, THEME_LABELS } from "./soundTexts";

/** Marks a pack among the fallback options; an imported pack may be called "rich". */
const PACK_VALUE = "pack:";

interface CardProps {
  group: string;
  name: string;
  meta: string;
  on: boolean;
  onChoose: () => void;
  onPreview: () => void;
  onRemove?: (() => void) | undefined;
}

function SourceCard({ group, name, meta, on, onChoose, onPreview, onRemove }: CardProps) {
  const { t } = useTranslation("settings");
  return (
    <div className={`ntf-theme-card${on ? " ntf-theme-card--on" : ""}`}>
      <label className="ntf-theme-card__name">
        <input
          type="radio"
          className="ntf-theme-card__radio"
          name={group}
          checked={on}
          onChange={onChoose}
        />
        {name}
      </label>
      <span className="ntf-theme-card__meta">{meta}</span>
      <PlayButton label={t("sounds.previewTheme", { theme: name })} onClick={onPreview} />
      {onRemove && (
        <button
          type="button"
          className="snd-card-remove"
          aria-label={t("sounds.removeLabel", { pack: name })}
          onClick={onRemove}
        >
          <svg viewBox="0 0 24 24" aria-hidden="true">
            <path d="M6 6l12 12M18 6 6 18" />
          </svg>
        </button>
      )}
    </div>
  );
}

/**
 * The sources of the Sounds card (FR-1.27b): Rich and Classic, the bundled packs, then the
 * imported ones, each a radio with its ▶ preview; imported cards can be removed right there.
 */
export function SoundSourceCards({
  settings,
  update,
  packs,
  labelledBy,
  describedBy,
  onRemove,
}: SettingsSectionProps & {
  packs: readonly PackInfo[];
  labelledBy: string;
  describedBy: string;
  onRemove: (pack: PackInfo) => void;
}) {
  const { t } = useTranslation("settings");
  const group = useId();
  const packCard = (pack: PackInfo) => (
    <SourceCard
      key={pack.id}
      group={group}
      name={pack.manifest.name}
      meta={packMeta(pack, t)}
      on={settings.soundPack === pack.id}
      onChoose={() => {
        update(choosePack(settings, pack.id));
      }}
      onPreview={() => {
        preview(() => getApi().soundPackPreview(pack.id), "a sound pack");
      }}
      onRemove={
        pack.builtIn
          ? undefined
          : () => {
              onRemove(pack);
            }
      }
    />
  );
  return (
    <div
      className="ntf-theme__cards"
      role="radiogroup"
      aria-labelledby={labelledBy}
      aria-describedby={describedBy}
    >
      {packs.filter((pack) => pack.id === DEFAULT_PACK).map(packCard)}
      {SOUND_THEMES.map((theme) => (
        <SourceCard
          key={theme}
          group={group}
          name={t(THEME_LABELS[theme])}
          meta={t("sounds.builtIn")}
          on={settings.soundPack === null && settings.soundTheme === theme}
          onChoose={() => {
            update({ soundTheme: theme, soundPack: null });
          }}
          onPreview={() => {
            preview(() => getApi().audioPreviewSoundTheme(theme), "the sound theme");
          }}
        />
      ))}
      {packs.filter((pack) => pack.id !== DEFAULT_PACK).map(packCard)}
    </div>
  );
}

/**
 * "Sounds that <pack> doesn't have come from […]", while a pack is chosen: Rich, Classic or any
 * other complete pack.
 */
export function FallbackLine({
  settings,
  update,
  packs,
}: SettingsSectionProps & {
  packs: readonly PackInfo[];
}) {
  const { t } = useTranslation("settings");
  const id = useId();
  const pack = chosenPack(settings, packs);
  if (pack === null) return null;
  const fallback = fallbackPack(settings, packs);
  return (
    <div className="settings-control-row snd-fallback">
      <span className="snd-fallback__text">
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <circle cx="12" cy="12" r="9" />
          <path d="M12 11v5M12 8h.01" />
        </svg>
        <label htmlFor={id}>{t("sounds.fallback", { pack: pack.manifest.name })}</label>
      </span>
      <Select
        id={id}
        className="snd-fallback__select"
        value={fallback === null ? settings.soundTheme : PACK_VALUE + fallback.id}
        options={[
          ...SOUND_THEMES.map((theme) => ({ value: theme, label: t(THEME_LABELS[theme]) })),
          ...fallbackPacks(settings, packs).map((other) => ({
            value: PACK_VALUE + other.id,
            label: other.manifest.name,
          })),
        ]}
        onChange={(value) => {
          update(
            value.startsWith(PACK_VALUE)
              ? { soundFallbackPack: value.slice(PACK_VALUE.length) }
              : { soundTheme: value as SoundTheme, soundFallbackPack: null },
          );
        }}
      />
    </div>
  );
}
