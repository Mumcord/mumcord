import { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { getApi } from "../../api";
import { useFirstStartPrompt } from "./firstStartPrompts";
import "./app.css";

/**
 * What the prompt needs from the engine. `pending` is true for users who finished the wizard
 * before the question existed and have not answered yet; `answer` stores the choice.
 */
export interface UpdateCheckPromptApi {
  pending: () => Promise<boolean>;
  answer: (check: boolean) => Promise<void>;
}

/**
 * Whether the one-time question is still open. A package install whose package manager owns it
 * (FreeBSD: `pkg upgrade`, see src-tauri/src/updater_freebsd.rs) never checks for new versions,
 * so nothing is asked there.
 */
export function isPending(
  settings: { wizardCompleted: boolean; updateCheck: string },
  install: string,
): boolean {
  return settings.wizardCompleted && settings.updateCheck === "unset" && install !== "pkg";
}

const engineApi: UpdateCheckPromptApi = {
  async pending() {
    const settings = await getApi().settingsGet();
    if (!settings.wizardCompleted || settings.updateCheck !== "unset") return false;
    const status = await getApi().updateStatus();
    return isPending(settings, status.install);
  },
  async answer(check) {
    const api = getApi();
    const settings = await api.settingsGet();
    await api.settingsUpdate({ ...settings, updateCheck: check ? "yes" : "no" });
  },
};

/**
 * One-time question for existing users: check for new versions? Nothing is sent to GitHub
 * before the answer is yes (FR-2.56). Escape only hides the question until the next start.
 */
export function UpdateCheckPrompt({ api = engineApi }: { api?: UpdateCheckPromptApi }) {
  const { t } = useTranslation("appwindow");
  const [open, setOpen] = useState(false);
  const [checked, setChecked] = useState(false);
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const titleId = useId();
  const descriptionId = useId();
  const ref = useRef<HTMLDialogElement>(null);
  const firstRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    let active = true;
    api.pending().then(
      (pending) => {
        if (!active) return;
        setOpen(pending);
        setChecked(true);
      },
      (error: unknown) => {
        if (active) setChecked(true);
        console.error("Reading the update check question failed", error);
      },
    );
    return () => {
      active = false;
    };
  }, [api]);

  useFirstStartPrompt("updateCheck", !checked ? "checking" : open ? "open" : "closed");

  useEffect(() => {
    const dialog = ref.current;
    if (!open || !dialog) return;
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    dialog.showModal();
    firstRef.current?.focus();
    const onCancel = (event: Event) => {
      event.preventDefault();
      setOpen(false);
    };
    dialog.addEventListener("cancel", onCancel);
    return () => {
      dialog.removeEventListener("cancel", onCancel);
      if (dialog.open) dialog.close();
      if (opener?.isConnected) opener.focus();
    };
  }, [open]);

  const answer = (check: boolean) => {
    setBusy(true);
    setFailed(false);
    api.answer(check).then(
      () => {
        setBusy(false);
        setOpen(false);
      },
      (error: unknown) => {
        console.error("Saving the update check answer failed", error);
        setBusy(false);
        setFailed(true);
      },
    );
  };

  if (!open) return null;
  return (
    <dialog
      ref={ref}
      className="app-dialog"
      aria-modal="true"
      aria-labelledby={titleId}
      aria-describedby={descriptionId}
    >
      <h2 id={titleId} className="app-dialog__title">
        {t("updateCheck.title")}
      </h2>
      <p id={descriptionId}>
        {t("updateCheck.description")} {t("updateCheck.companions")}
      </p>
      {failed && (
        <p role="alert" className="app-dialog__error">
          {t("updateCheck.failed")}
        </p>
      )}
      <div className="app-dialog__actions">
        <button
          ref={firstRef}
          type="button"
          className="button"
          disabled={busy}
          onClick={() => {
            answer(false);
          }}
        >
          {t("updateCheck.no")}
        </button>
        <button
          type="button"
          className="button button--primary"
          disabled={busy}
          onClick={() => {
            answer(true);
          }}
        >
          {t("updateCheck.yes")}
        </button>
      </div>
    </dialog>
  );
}
