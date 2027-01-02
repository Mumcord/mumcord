import type { ReactNode } from "react";
import { Trans, useTranslation } from "react-i18next";
import { getApi, type PackPreview, type PackProblem } from "../../../../api";
import { ModalDialog } from "../../components/ModalDialog";
import { PlayButton } from "./PlayButton";
import { preview } from "./soundPacks";
import { packProblemText, rejectedBadge, seconds, soundLabel } from "./soundTexts";
import { SOUND_COUNT } from "./soundSources";

/** File name line at the top of both import dialogs. */
function FileLine({ name }: { name: string }) {
  return (
    <p className="snd-file-line">
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <path d="M14 3H6a1 1 0 0 0-1 1v16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V8zM14 3v5h5" />
      </svg>
      <span>{name}</span>
    </p>
  );
}

function Footer({ hint, children }: { hint?: string; children: ReactNode }) {
  return (
    <div className="snd-dialog__footer">
      {hint !== undefined && <p className="settings-hint">{hint}</p>}
      <div className="settings-dialog__actions">{children}</div>
    </div>
  );
}

/**
 * "Import sound pack" for a readable pack (FR-1.27b): what it brings, what was left out or made
 * quieter, which sounds come from the fallback, then Cancel or Install.
 */
export function ImportPackDialog({
  fileName,
  pack,
  fallback,
  installing,
  error,
  onInstall,
  onCancel,
}: {
  fileName: string;
  pack: PackPreview;
  /** Name of the built-in theme that plays what the pack lacks. */
  fallback: string;
  installing: boolean;
  error: string | null;
  onInstall: () => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation("settings");
  const quieter = pack.sounds.filter((sound) => sound.madeQuieter).length;
  const leftOut = pack.rejected.length;
  return (
    <ModalDialog title={t("sounds.importTitle")} onClose={onCancel} className="snd-dialog">
      <FileLine name={fileName} />
      <div className="snd-pack-head">
        <span className="snd-pack-icon" aria-hidden="true">
          <svg viewBox="0 0 24 24">
            <path d="M9 18V5l12-2v13M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0zM21 16a3 3 0 1 1-6 0 3 3 0 0 1 6 0z" />
          </svg>
        </span>
        <div>
          <p className="snd-pack-head__name">{pack.manifest.name}</p>
          <p className="snd-pack-head__meta">
            {t("sounds.packMeta", {
              author: pack.manifest.author,
              version: pack.manifest.version,
              count: pack.sounds.length,
              total: SOUND_COUNT,
            })}
          </p>
          {pack.manifest.description !== null && (
            <p className="snd-pack-head__meta">{pack.manifest.description}</p>
          )}
        </div>
      </div>
      {pack.replaces !== null && (
        <p className="settings-infoline">
          {t("sounds.replacesVersion", { version: pack.replaces })}
        </p>
      )}
      {(leftOut > 0 || quieter > 0) && (
        <div className="snd-box snd-box--warning" role="note">
          <p className="snd-box__title">{t("sounds.adjustedTitle")}</p>
          <ul>
            {leftOut > 0 && <li>{t("sounds.leftOut", { count: leftOut, theme: fallback })}</li>}
            {quieter > 0 && <li>{t("sounds.madeQuieterNote", { count: quieter })}</li>}
          </ul>
        </div>
      )}
      <p className="snd-list-title">
        <span>{t("sounds.inPack")}</span>
        <span>{pack.sounds.length}</span>
      </p>
      <ul className="snd-list" aria-label={t("sounds.inPack")}>
        {pack.sounds.map((sound) => {
          const label = soundLabel(sound.name, t);
          return (
            <li key={sound.name} className="snd-list__row">
              <PlayButton
                label={t("sounds.previewSound", { sound: label })}
                onClick={() => {
                  preview(() => getApi().soundPackPreviewPending(sound.name), "a pack sound");
                }}
              />
              <span className="snd-list__name">{label}</span>
              {sound.madeQuieter && (
                <span className="snd-badge snd-badge--warning">{t("sounds.badge.quieter")}</span>
              )}
              <span className="snd-list__length">{seconds(sound.ms, t)}</span>
            </li>
          );
        })}
        {pack.rejected.map((sound) => (
          <li key={sound.name} className="snd-list__row snd-list__row--rejected">
            <span className="snd-list__gap" />
            <span className="snd-list__name">{soundLabel(sound.name, t)}</span>
            <span className="snd-badge snd-badge--danger">{rejectedBadge(sound.problem, t)}</span>
            <span className="snd-list__length">{t("sounds.leftOutShort")}</span>
          </li>
        ))}
      </ul>
      {pack.skipped.length > 0 && (
        <p className="settings-hint">{t("sounds.skipped", { files: pack.skipped.join(", ") })}</p>
      )}
      {pack.missing.length > 0 && (
        <>
          <p className="snd-list-title">
            <span>
              {t("sounds.notInPack")} ·{" "}
              <Trans
                t={t}
                i18nKey="sounds.source.from"
                values={{ source: fallback }}
                components={{ b: <b /> }}
              />
            </span>
            <span>{pack.missing.length}</span>
          </p>
          <ul className="snd-chips" aria-label={t("sounds.notInPack")}>
            {pack.missing.map((name) => (
              <li key={name} className="snd-chip">
                {soundLabel(name, t)}
              </li>
            ))}
          </ul>
        </>
      )}
      {error !== null && (
        <p className="settings-error" role="alert">
          {error}
        </p>
      )}
      <Footer hint={t("sounds.keepOwn")}>
        <button type="button" className="settings-button" onClick={onCancel}>
          {t("sounds.cancel")}
        </button>
        <button
          type="button"
          className="settings-button settings-button--primary"
          disabled={installing}
          onClick={onInstall}
        >
          {t("sounds.install")}
        </button>
      </Footer>
    </ModalDialog>
  );
}

/** "Import sound pack" for a file that is no usable pack: every reason, nothing installed. */
export function InvalidPackDialog({
  fileName,
  problems,
  onClose,
  onChooseAnother,
}: {
  fileName: string;
  problems: readonly PackProblem[];
  onClose: () => void;
  onChooseAnother: () => void;
}) {
  const { t } = useTranslation("settings");
  return (
    <ModalDialog title={t("sounds.importTitle")} onClose={onClose} className="snd-dialog">
      <FileLine name={fileName} />
      <div className="snd-box snd-box--danger" role="alert">
        <p className="snd-box__title">{t("sounds.invalidTitle")}</p>
        <ul>
          {problems.map((problem, index) => (
            <li key={index}>{packProblemText(problem, t)}</li>
          ))}
        </ul>
      </div>
      <p className="settings-hint">{t("sounds.invalidHint")}</p>
      <p className="settings-hint">{t("sounds.nothingInstalled")}</p>
      <Footer>
        <button type="button" className="settings-button" onClick={onClose}>
          {t("sounds.close")}
        </button>
        <button
          type="button"
          className="settings-button settings-button--primary"
          onClick={onChooseAnother}
        >
          {t("sounds.chooseAnother")}
        </button>
      </Footer>
    </ModalDialog>
  );
}
