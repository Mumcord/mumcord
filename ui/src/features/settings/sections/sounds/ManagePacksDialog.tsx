import { useTranslation } from "react-i18next";
import { getApi, type PackInfo, type Settings, type SoundTheme } from "../../../../api";
import { ModalDialog } from "../../components/ModalDialog";
import { PlayButton } from "./PlayButton";
import { preview } from "./soundPacks";
import { choosePack, SOUND_COUNT } from "./soundSources";
import { fileSize, packMeta, SOUND_THEMES, THEME_LABELS } from "./soundTexts";

const THEME_INFO: Record<SoundTheme, string> = {
  rich: "sounds.richInfo",
  classic: "sounds.classicInfo",
};

const NOTE_PATH =
  "M9 18V5l12-2v13M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0zM21 16a3 3 0 1 1-6 0 3 3 0 0 1 6 0z";
const SPEAKER_PATH = "M11 5 6 9H2v6h4l5 4zM15.5 8.5a5 5 0 0 1 0 7M19 5a10 10 0 0 1 0 14";

interface RowProps {
  name: string;
  meta: string;
  icon: "pack" | "theme";
  inUse: boolean;
  onPreview: () => void;
  onUse: () => void;
  onRemove?: () => void;
}

function PackRow({ name, meta, icon, inUse, onPreview, onUse, onRemove }: RowProps) {
  const { t } = useTranslation("settings");
  return (
    <li className="snd-manage__row">
      <span className={`snd-pack-icon snd-pack-icon--${icon}`} aria-hidden="true">
        <svg viewBox="0 0 24 24">
          <path d={icon === "pack" ? NOTE_PATH : SPEAKER_PATH} />
        </svg>
      </span>
      <div className="snd-manage__text">
        <p className="snd-manage__name">
          {name}
          {inUse && <span className="snd-badge snd-badge--success">{t("sounds.inUse")}</span>}
        </p>
        <p className="snd-manage__meta">{meta}</p>
      </div>
      <PlayButton label={t("sounds.previewTheme", { theme: name })} onClick={onPreview} />
      {!inUse && (
        <button
          type="button"
          className="settings-button snd-small"
          aria-label={t("sounds.useLabel", { pack: name })}
          onClick={onUse}
        >
          {t("sounds.use")}
        </button>
      )}
      {onRemove && (
        <button
          type="button"
          className="settings-button snd-small snd-danger"
          aria-label={t("sounds.removeLabel", { pack: name })}
          onClick={onRemove}
        >
          {t("sounds.remove")}
        </button>
      )}
    </li>
  );
}

/**
 * "Manage packs" (FR-1.27b): imported packs with preview, use and remove, the built-in sources
 * with preview and use, and "Reset all" for the own sounds.
 */
export function ManagePacksDialog({
  settings,
  packs,
  error,
  onChoose,
  onRemove,
  onResetAll,
  onImport,
  onClose,
}: {
  settings: Settings;
  packs: readonly PackInfo[];
  error: string | null;
  onChoose: (
    choice: ReturnType<typeof choosePack> | { soundTheme: SoundTheme; soundPack: null },
  ) => void;
  onRemove: (pack: PackInfo) => void;
  onResetAll: () => void;
  onImport: () => void;
  onClose: () => void;
}) {
  const { t } = useTranslation("settings");
  const imported = packs.filter((pack) => !pack.builtIn);
  const bundled = packs.filter((pack) => pack.builtIn);
  const own = settings.customSounds.length;
  const packRow = (pack: PackInfo) => (
    <PackRow
      key={pack.id}
      name={pack.manifest.name}
      meta={
        pack.builtIn
          ? packMeta(pack, t)
          : t("sounds.packInfo", {
              author: pack.manifest.author,
              version: pack.manifest.version,
              count: pack.sounds.length,
              total: SOUND_COUNT,
              size: fileSize(pack.bytes, t),
            })
      }
      icon="pack"
      inUse={settings.soundPack === pack.id}
      onPreview={() => {
        preview(() => getApi().soundPackPreview(pack.id), "a sound pack");
      }}
      onUse={() => {
        onChoose(choosePack(settings, pack.id));
      }}
      {...(pack.builtIn
        ? {}
        : {
            onRemove: () => {
              onRemove(pack);
            },
          })}
    />
  );
  return (
    <ModalDialog title={t("sounds.manageTitle")} onClose={onClose} className="snd-dialog">
      <p className="snd-list-title">
        <span>{t("sounds.installedPacks")}</span>
        <span>{imported.length}</span>
      </p>
      {imported.length === 0 ? (
        <p className="settings-hint">{t("sounds.noImported")}</p>
      ) : (
        <ul className="snd-manage" aria-label={t("sounds.installedPacks")}>
          {imported.map(packRow)}
        </ul>
      )}
      <p className="snd-list-title">
        <span>{t("sounds.builtInPacks")}</span>
      </p>
      <ul className="snd-manage" aria-label={t("sounds.builtInPacks")}>
        {SOUND_THEMES.map((theme) => (
          <PackRow
            key={theme}
            name={t(THEME_LABELS[theme])}
            meta={t(THEME_INFO[theme])}
            icon="theme"
            inUse={settings.soundPack === null && settings.soundTheme === theme}
            onPreview={() => {
              preview(() => getApi().audioPreviewSoundTheme(theme), "the sound theme");
            }}
            onUse={() => {
              onChoose({ soundTheme: theme, soundPack: null });
            }}
          />
        ))}
        {bundled.map(packRow)}
      </ul>
      {own > 0 && (
        <div className="settings-infoline snd-own">
          <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
            <circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" strokeWidth="2" />
            <path d="M12 11v5M12 8h.01" stroke="currentColor" strokeWidth="2" />
          </svg>
          <div>
            <p>{t("sounds.ownCount", { count: own })}</p>
            <button type="button" className="snd-link" onClick={onResetAll}>
              {t("sounds.resetAll")}
            </button>
          </div>
        </div>
      )}
      {error !== null && (
        <p className="settings-error" role="alert">
          {error}
        </p>
      )}
      <div className="snd-dialog__footer snd-dialog__footer--split">
        <button type="button" className="settings-button" onClick={onImport}>
          {t("sounds.importPack")}
        </button>
        <button
          type="button"
          className="settings-button settings-button--primary"
          onClick={onClose}
        >
          {t("sounds.done")}
        </button>
      </div>
    </ModalDialog>
  );
}
