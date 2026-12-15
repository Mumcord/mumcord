import { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { getApi } from "../../api";
import { SettingsIcon } from "../settings/components/SettingsIcon";
import { Switch } from "../settings/components/Switch";
import { WhatsSentDialog } from "../telemetry/WhatsSentDialog";
import { useEarlierPromptsDone } from "./firstStartPrompts";
import "../settings/settings.css";
import "../telemetry/telemetry.css";
import "./app.css";

/** The two switches of "Help improve Mumcord" (#908). */
export interface HelpImproveChoice {
  install: boolean;
  metrics: boolean;
}

/**
 * What the question needs from the engine. `pending` is true for someone who finished the
 * setup before the question existed and has not answered it; `answer` stores the switches and
 * marks the question as answered, so it never shows again.
 */
export interface HelpImprovePromptApi {
  pending: () => Promise<boolean>;
  answer: (choice: HelpImproveChoice) => Promise<void>;
}

export function isPending(settings: { wizardCompleted: boolean; telemetryAsked: boolean }) {
  return settings.wizardCompleted && !settings.telemetryAsked;
}

const engineApi: HelpImprovePromptApi = {
  async pending() {
    return isPending(await getApi().settingsGet());
  },
  async answer({ install, metrics }) {
    const api = getApi();
    const settings = await api.settingsGet();
    await api.settingsUpdate({
      ...settings,
      telemetryInstall: install,
      telemetryMetrics: metrics,
      telemetryAsked: true,
    });
  },
};

const BOTH_OFF: HelpImproveChoice = { install: false, metrics: false };

/**
 * One-time question after the update that brought "Help improve Mumcord" (#908), in the form
 * of the update check question. It waits until the other first-start questions are done, and
 * any way of closing it counts as the answer: Escape keeps both off.
 */
export function HelpImprovePrompt({ api = engineApi }: { api?: HelpImprovePromptApi }) {
  const { t } = useTranslation("appwindow");
  const { t: ts } = useTranslation("settings");
  const [pending, setPending] = useState(false);
  const [answered, setAnswered] = useState(false);
  const [choice, setChoice] = useState<HelpImproveChoice>(BOTH_OFF);
  const [showing, setShowing] = useState(false);
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const earlierDone = useEarlierPromptsDone();
  const open = pending && !answered && earlierDone;
  const titleId = useId();
  const descriptionId = useId();
  const ref = useRef<HTMLDialogElement>(null);
  const primaryRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    let active = true;
    api.pending().then(
      (due) => {
        if (active) setPending(due);
      },
      (error: unknown) => {
        console.error("Reading the help improve question failed", error);
      },
    );
    return () => {
      active = false;
    };
  }, [api]);

  const answer = (chosen: HelpImproveChoice) => {
    setBusy(true);
    setFailed(false);
    api.answer(chosen).then(
      () => {
        setBusy(false);
        setAnswered(true);
      },
      (error: unknown) => {
        console.error("Saving the help improve answer failed", error);
        setBusy(false);
        setFailed(true);
      },
    );
  };
  const answerRef = useRef(answer);
  useEffect(() => {
    answerRef.current = answer;
  });

  useEffect(() => {
    const dialog = ref.current;
    if (!open || !dialog) return;
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    dialog.showModal();
    primaryRef.current?.focus();
    const onCancel = (event: Event) => {
      event.preventDefault();
      answerRef.current(BOTH_OFF);
    };
    dialog.addEventListener("cancel", onCancel);
    return () => {
      dialog.removeEventListener("cancel", onCancel);
      if (dialog.open) dialog.close();
      if (opener?.isConnected) opener.focus();
    };
  }, [open]);

  if (!open) return null;
  const anyOn = choice.install || choice.metrics;
  return (
    <dialog
      ref={ref}
      className="app-dialog help-improve-prompt"
      aria-modal="true"
      aria-labelledby={titleId}
      aria-describedby={descriptionId}
    >
      <h2 id={titleId} className="app-dialog__title">
        {t("helpImprove.title")}
      </h2>
      <p id={descriptionId}>{t("helpImprove.description")}</p>
      <div className="help-improve-prompt__switches">
        <Switch
          label={ts("helpImprove.install")}
          status={ts("helpImprove.installHint")}
          checked={choice.install}
          onChange={(install) => {
            setChoice((current) => ({ ...current, install }));
          }}
        />
        <Switch
          label={ts("helpImprove.metrics")}
          status={ts("helpImprove.metricsHint")}
          checked={choice.metrics}
          onChange={(metrics) => {
            setChoice((current) => ({ ...current, metrics }));
          }}
        />
      </div>
      <p className="help-improve-prompt__note">
        {ts("helpImprove.neverSent")} {ts("helpImprove.noSlowdown")}
      </p>
      <p className="help-improve-prompt__note">{t("helpImprove.askOnce")}</p>
      {failed && (
        <p role="alert" className="app-dialog__error">
          {t("helpImprove.failed")}
        </p>
      )}
      <div className="app-dialog__actions">
        <button
          type="button"
          className="button help-improve__show help-improve-prompt__show"
          onClick={() => {
            setShowing(true);
          }}
        >
          <SettingsIcon name="eye" />
          {ts("helpImprove.showWhatsSent")}
        </button>
        <button
          type="button"
          className="button"
          disabled={busy}
          onClick={() => {
            answer({ install: true, metrics: true });
          }}
        >
          {t("helpImprove.turnBothOn")}
        </button>
        <button
          ref={primaryRef}
          type="button"
          className="button button--primary"
          disabled={busy}
          onClick={() => {
            answer(choice);
          }}
        >
          {anyOn ? t("helpImprove.save") : t("helpImprove.keepOff")}
        </button>
      </div>
      {showing && (
        <WhatsSentDialog
          onClose={() => {
            setShowing(false);
          }}
        />
      )}
    </dialog>
  );
}
