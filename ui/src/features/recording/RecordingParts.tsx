import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { announce } from "../../a11y";
import {
  getApi,
  type RecordingFormat,
  type RecordingMode,
  type RecordingStartFailure,
  type RecordingStatus,
} from "../../api";
import { Select } from "../../components/Select";
import { Modal } from "../userpanel/Modal";
import { confirmNotice, startRecording, stopRecording, toggleRecording } from "./recordingActions";
import { setPrompt, useRecording } from "./recordingStore";
import {
  failureText,
  formatBytes,
  formatElapsed,
  sizePerHourMb,
  useRecordingHotkey,
} from "./recordingFormat";
import "./recording.css";

interface RecordButtonProps {
  /** In voice on a connected server. */
  inVoice: boolean;
  /** The voice server sent `recording_allowed = false` (FR-26.4). */
  forbidden: boolean;
}

/** The voice bar's round record button (decision D1); hidden while recording, the strip's Stop replaces it. */
export function RecordButton({ inVoice, forbidden }: RecordButtonProps) {
  const { t } = useTranslation("recording");
  const { status } = useRecording();
  const hotkey = useRecordingHotkey();
  if (status !== null) return null;
  const reason = forbidden ? t("notAllowed") : inVoice ? null : t("notInVoice");
  const label = hotkey ? t("button.startWithKey", { key: hotkey }) : t("button.start");
  return (
    <button
      type="button"
      className="userpanel__toggle recording-button"
      aria-label={reason ? `${t("button.start")} – ${reason}` : label}
      data-tooltip={reason ?? label}
      disabled={reason !== null}
      onClick={() => {
        void toggleRecording("button");
      }}
    >
      <svg viewBox="0 0 24 24" aria-hidden="true" className="recording-button__icon">
        <circle cx="12" cy="12" r="8" fill="none" stroke="currentColor" strokeWidth="2" />
        <circle cx="12" cy="12" r="4" fill="currentColor" />
      </svg>
    </button>
  );
}

/** The red strip above the voice bar while recording (spec 26, 5.3). */
export function RecordingStrip() {
  const { status } = useRecording();
  return status === null ? null : <StripBody status={status} />;
}

function StripBody({ status }: { status: RecordingStatus }) {
  const { t } = useTranslation("recording");
  const [stopping, setStopping] = useState(false);
  const warnings = [
    status.reconnecting ? t("strip.reconnecting") : null,
    status.slowDisk ? t("strip.slowDisk") : null,
    status.tooManyPeople ? t("strip.tooManyPeople") : null,
  ].filter((w) => w !== null);
  // Each warning is announced once, the running time never (5.3).
  const announced = useRef(new Set<string>());
  const shown = warnings.join("\n");
  useEffect(() => {
    for (const warning of shown.split("\n")) {
      if (warning && !announced.current.has(warning)) {
        announced.current.add(warning);
        announce(warning);
      }
    }
  }, [shown]);
  return (
    <div className="recording-strip" role="group" aria-label={t("strip.label")}>
      <div className="recording-strip__row">
        <span className="recording-strip__dot" aria-hidden="true" />
        <span className="recording-strip__rec">{t("rec")}</span>
        <span className="recording-strip__time" aria-hidden="true">
          {formatElapsed(status.elapsedMs ?? 0)}
        </span>
        <button
          type="button"
          className="recording-strip__stop"
          disabled={stopping}
          onClick={() => {
            setStopping(true);
            void stopRecording();
          }}
        >
          <span className="recording-strip__square" aria-hidden="true" />
          {t("strip.stop")}
        </button>
      </div>
      {warnings.map((warning) => (
        <div key={warning} className="recording-strip__warning">
          <span aria-hidden="true">⚠</span> {warning}
        </div>
      ))}
    </div>
  );
}

const FORMATS: readonly RecordingFormat[] = ["opus", "wav"];
const MODES: readonly RecordingMode[] = ["mixed", "perPerson"];

/** "Record this call" (mockup state 1): mode cards, format and folder, the visibility line. */
function RecordDialog() {
  const { t } = useTranslation("recording");
  const [mode, setMode] = useState<RecordingMode>("mixed");
  const [format, setFormat] = useState<RecordingFormat>("opus");
  const [folder, setFolder] = useState("");
  const [error, setError] = useState<RecordingStartFailure | null>(null);
  const [busy, setBusy] = useState(false);
  const startButton = useRef<HTMLButtonElement>(null);
  // Stable, so the modal does not move the focus again on every render.
  const close = useCallback(() => {
    setPrompt({ kind: "none" });
  }, []);

  useEffect(() => {
    // After the modal's own first-control focus: the dialog starts on "Start recording" (5.2).
    startButton.current?.focus();
    const api = getApi();
    void api.settingsGet().then((s) => {
      setMode(s.recordingMode);
      setFormat(s.recordingFormat);
    });
    void api.recordingFolder().then(setFolder);
  }, []);

  const start = async () => {
    setBusy(true);
    const failure = await startRecording(mode, format);
    setBusy(false);
    if (failure) setError(failure);
    else close();
  };

  const folderError = error?.kind === "folder" ? failureText(t, error) : null;
  return (
    <Modal
      title={t("dialog.title")}
      subtitle={t("dialog.subtitle")}
      onClose={close}
      className="recording-dialog"
    >
      <fieldset className="recording-dialog__modes">
        <legend className="recording-dialog__label">{t("mode.label")}</legend>
        {MODES.map((m) => (
          <label
            key={m}
            htmlFor={`recording-mode-${m}`}
            className={`recording-dialog__mode${mode === m ? " recording-dialog__mode--on" : ""}`}
          >
            <input
              id={`recording-mode-${m}`}
              type="radio"
              name="recording-mode"
              value={m}
              aria-labelledby={`recording-mode-${m}-title`}
              checked={mode === m}
              aria-describedby={`recording-mode-${m}-hint`}
              onChange={() => {
                setMode(m);
              }}
            />
            <span className="recording-dialog__mode-text">
              <span className="recording-dialog__mode-title" id={`recording-mode-${m}-title`}>
                {t(`mode.${m}`)}
              </span>
              <span className="recording-dialog__mode-hint" id={`recording-mode-${m}-hint`}>
                {t(`mode.${m}Hint`)}
              </span>
            </span>
          </label>
        ))}
      </fieldset>
      <div className="recording-dialog__label" id="recording-format-label">
        {t("dialog.formatAndFolder")}
      </div>
      <div className="recording-dialog__row">
        <Select
          ariaLabel={t("format.label")}
          value={format}
          options={FORMATS.map((f) => ({ value: f, label: t(`format.${f}`) }))}
          onChange={(value) => {
            setFormat(value as RecordingFormat);
          }}
        />
        <input
          className="recording-dialog__folder"
          aria-label={t("folder.label")}
          aria-invalid={folderError !== null}
          aria-describedby={folderError ? "recording-folder-error" : undefined}
          value={folder}
          readOnly
        />
        <button
          type="button"
          className="recording-dialog__browse"
          onClick={() => {
            void getApi()
              .recordingFolderChoose(t("folder.choose"))
              .then((chosen) => {
                if (chosen !== null) {
                  setFolder(chosen);
                  setError(null);
                }
              });
          }}
        >
          {t("folder.browse")}
        </button>
      </div>
      <div className="recording-dialog__estimate">
        {t(mode === "perPerson" ? "size.perPerson" : "size.mixed", {
          mb: sizePerHourMb(format),
        })}
      </div>
      {folderError ? (
        <div className="recording-dialog__error" id="recording-folder-error" role="alert">
          {folderError}{" "}
          <button
            type="button"
            className="recording-dialog__link"
            onClick={() => {
              void getApi()
                .recordingFolderReset()
                .then((f) => {
                  setFolder(f);
                  setError(null);
                });
            }}
          >
            {t("folder.useDefault")}
          </button>
        </div>
      ) : error ? (
        <div className="recording-dialog__error" role="alert">
          {failureText(t, error)}
        </div>
      ) : null}
      <p className="recording-dialog__info">
        <span aria-hidden="true">ⓘ</span> {t("dialog.visibility")}
      </p>
      <div className="recording-dialog__actions">
        <button type="button" className="recording-dialog__cancel" onClick={close}>
          {t("dialog.cancel")}
        </button>
        <button
          ref={startButton}
          type="button"
          className="recording-dialog__start"
          disabled={busy}
          onClick={() => {
            void start();
          }}
        >
          <span className="recording-dialog__dot" aria-hidden="true" />
          {t("dialog.start")}
        </button>
      </div>
    </Modal>
  );
}

/** The one-time consent notice (FR-26.33, product decision P1). */
function ConsentNotice({ then }: { then: "dialog" | "start" }) {
  const { t } = useTranslation("recording");
  const close = useCallback(() => {
    setPrompt({ kind: "none" });
  }, []);
  return (
    <Modal title={t("notice.title")} onClose={close} className="recording-dialog">
      <p>{t("notice.local")}</p>
      <p>{t("notice.visible")}</p>
      <p>{t("notice.consent")}</p>
      <div className="recording-dialog__actions">
        <button type="button" className="recording-dialog__cancel" onClick={close}>
          {t("dialog.cancel")}
        </button>
        <button
          type="button"
          className="recording-dialog__confirm"
          onClick={() => {
            void confirmNotice(then);
          }}
        >
          {t("notice.confirm")}
        </button>
      </div>
    </Modal>
  );
}

/** "Recording saved" and the other messages after a recording (FR-26.35); 15 s unless focused. */
function RecordingMessage() {
  const { t } = useTranslation("recording");
  const { prompt } = useRecording();
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (prompt.kind === "saved") {
      announce(t("announce.stopped", { folder: prompt.saved.folderName }));
    }
  }, [prompt, t]);
  // Goes away after 15 seconds, but not while the keyboard focus is on it (FR-26.35).
  useEffect(() => {
    const timer = window.setInterval(() => {
      if (!box.current?.contains(document.activeElement)) setPrompt({ kind: "none" });
    }, 15_000);
    return () => {
      window.clearInterval(timer);
    };
  }, [prompt]);

  let title: string;
  let lines: string[] = [];
  let openFolder = true;
  switch (prompt.kind) {
    case "saved": {
      const { saved } = prompt;
      title = t("saved.title");
      lines = [
        t("saved.summary", {
          channel: saved.channel,
          duration: formatElapsed(saved.durationMs ?? 0),
          size: formatBytes(saved.bytes ?? 0),
        }),
      ];
      if (saved.perPerson) lines.push(t("saved.people", { count: saved.files }));
      else if (saved.files > 1) lines.push(t("saved.parts", { count: saved.files }));
      switch (saved.end.kind) {
        case "lowSpace":
          lines.push(t("saved.lowSpace"));
          break;
        case "writeError":
          lines.push(t("saved.writeError", { reason: saved.end.reason }));
          break;
        case "serverRefused":
          lines.push(t("saved.serverRefused"));
          break;
        case "stopped":
          break;
      }
      if (saved.lostAudio) lines.push(t("strip.slowDisk"));
      break;
    }
    case "repaired":
      title = t("repaired.title");
      lines = [t("repaired.text", { date: prompt.repaired.started })];
      break;
    case "failed":
      title = t("failed.title");
      lines = [failureText(t, prompt.failure)];
      openFolder = false;
      break;
    default:
      return null;
  }
  return (
    <div ref={box} className="recording-message" role="status">
      <div className="recording-message__title">{title}</div>
      {lines.map((line) => (
        <div key={line} className="recording-message__line">
          {line}
        </div>
      ))}
      <div className="recording-message__actions">
        {openFolder ? (
          <button
            type="button"
            className="recording-message__primary"
            onClick={() => {
              void getApi().recordingOpenFolder();
            }}
          >
            {t("saved.openFolder")}
          </button>
        ) : null}
        <button
          type="button"
          className="recording-message__dismiss"
          onClick={() => {
            setPrompt({ kind: "none" });
          }}
        >
          {t("saved.dismiss")}
        </button>
      </div>
    </div>
  );
}

/** The dialog, notice and messages of recordings; mounted once next to the voice bar. */
export function RecordingHost() {
  const { prompt } = useRecording();
  switch (prompt.kind) {
    case "dialog":
      return <RecordDialog />;
    case "notice":
      return <ConsentNotice then={prompt.then} />;
    case "none":
      return null;
    default:
      return <RecordingMessage />;
  }
}
