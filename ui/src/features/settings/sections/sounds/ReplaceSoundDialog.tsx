import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { getApi, type CustomReport } from "../../../../api";
import { ModalDialog } from "../../components/ModalDialog";
import { PlayButton } from "./PlayButton";
import { preview } from "./soundPacks";
import { customProblemText, fileSize, seconds } from "./soundTexts";

const TRIM_MIN = -12;
const TRIM_MAX = 6;

/** The file's peaks as bars, with a time axis in whole seconds under them. */
function Waveform({ report }: { report: CustomReport }) {
  const { t } = useTranslation("settings");
  const ms = report.ms ?? 0;
  const marks = Array.from({ length: Math.floor(ms / 1000) + 1 }, (_, second) => second);
  return (
    <figure className="snd-wave">
      <div
        className="snd-wave__bars"
        role="img"
        aria-label={t("sounds.waveformLabel", { file: report.fileName })}
      >
        {report.waveform.map((peak, index) => (
          <span key={index} style={{ height: `${String(Math.max(4, peak))}%` }} />
        ))}
      </div>
      {ms > 0 && (
        <div className="snd-wave__axis" aria-hidden="true">
          {marks.map((second) => (
            <span key={second} style={{ left: `${String(((second * 1000) / ms) * 100)}%` }}>
              {t("sounds.seconds", { value: second })}
            </span>
          ))}
          <span className="snd-wave__end">{seconds(ms, t)}</span>
        </div>
      )}
    </figure>
  );
}

/**
 * "Replace sound" (FR-1.27b): the picked file with its type, length, size and waveform, a
 * preview, the volume trim, then "Use this sound". A file that is too long, too big or unusable
 * gets an error box and cannot be used.
 */
export function ReplaceSoundDialog({
  eventLabel,
  report,
  saving,
  error,
  onChooseAnother,
  onUse,
  onCancel,
}: {
  eventLabel: string;
  report: CustomReport;
  saving: boolean;
  error: string | null;
  onChooseAnother: () => void;
  onUse: (trimDb: number) => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation("settings");
  const [trim, setTrim] = useState(0);
  const trimId = useId();
  const hintId = useId();
  const usable = report.problem === null;
  const details = [
    report.kind === null ? t("sounds.kindUnknown") : t(`sounds.kind.${report.kind}`),
    ...(report.ms === null ? [] : [seconds(report.ms, t)]),
    fileSize(report.bytes, t),
  ].join(" · ");
  const shown = t("sounds.trimValue", { value: trim > 0 ? `+${String(trim)}` : String(trim) });
  return (
    <ModalDialog title={t("sounds.replaceTitle")} onClose={onCancel} className="snd-dialog">
      <p className="snd-for">
        {t("sounds.replaceFor")} <b>{eventLabel}</b>
      </p>
      <div className="snd-file">
        {usable && (
          <PlayButton
            label={t("sounds.previewSound", { sound: report.fileName })}
            onClick={() => {
              preview(() => getApi().customSoundPreview(trim), "an own sound");
            }}
          />
        )}
        <div className="snd-file__text">
          <p className="snd-file__name">{report.fileName}</p>
          <p className="snd-file__meta">{details}</p>
        </div>
        <button type="button" className="settings-button" onClick={onChooseAnother}>
          {t("sounds.chooseAnother")}
        </button>
      </div>
      {report.waveform.length > 0 && <Waveform report={report} />}
      {report.problem !== null && (
        <div className="snd-box snd-box--danger" role="alert">
          <p>{customProblemText(report.problem, t)}</p>
        </div>
      )}
      <div className="snd-trim">
        <label htmlFor={trimId} className="settings-field__label">
          {t("sounds.trimVolume")}
        </label>
        <div className="snd-trim__slider">
          <input
            id={trimId}
            type="range"
            min={TRIM_MIN}
            max={TRIM_MAX}
            step={1}
            value={trim}
            disabled={!usable}
            aria-valuetext={shown}
            aria-describedby={hintId}
            onChange={(change) => {
              setTrim(Number(change.target.value));
            }}
          />
          <span
            className="snd-trim__zero"
            aria-hidden="true"
            style={{ left: `${String((-TRIM_MIN / (TRIM_MAX - TRIM_MIN)) * 100)}%` }}
          />
        </div>
        <output htmlFor={trimId}>{shown}</output>
      </div>
      <p id={hintId} className="settings-hint">
        {t("sounds.replaceHint")}
      </p>
      {error !== null && (
        <p className="settings-error" role="alert">
          {error}
        </p>
      )}
      <div className="snd-dialog__footer">
        <div className="settings-dialog__actions">
          <button type="button" className="settings-button" onClick={onCancel}>
            {t("sounds.cancel")}
          </button>
          <button
            type="button"
            className="settings-button settings-button--primary"
            disabled={!usable || saving}
            onClick={() => {
              onUse(trim);
            }}
          >
            {t("sounds.useSound")}
          </button>
        </div>
      </div>
    </ModalDialog>
  );
}
