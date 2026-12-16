import { useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { announce } from "../../../../a11y/announcer";
import { getApi, type CustomReport, type NotifyEvent } from "../../../../api";
import { errorText } from "../../errors";
import type { UpdateSettings } from "../../useSettings";
import { ReplaceSoundDialog } from "./ReplaceSoundDialog";
import { syncSoundSettings } from "./soundPacks";

interface Replacing {
  event: NotifyEvent;
  report: CustomReport;
}

/**
 * "Replace sound" and "Reset to <source>" of an event row. `failure` explains a picker or reset
 * that failed while no dialog was open.
 */
export function useSoundReplace(update: UpdateSettings): {
  replace: (event: NotifyEvent) => void;
  reset: (event: NotifyEvent) => void;
  dialog: ReactNode;
  failure: string | null;
} {
  const { t } = useTranslation("settings");
  const [replacing, setReplacing] = useState<Replacing | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);

  const replace = (event: NotifyEvent) => {
    setFailure(null);
    getApi()
      .customSoundPick(t("sounds.pickSoundTitle"), t("sounds.pickSoundFilter"))
      .then(
        (report) => {
          if (report === null) return;
          setError(null);
          setReplacing({ event, report });
        },
        (cause: unknown) => {
          console.error("Reading a sound file failed", cause);
          setFailure(errorText(t, cause));
        },
      );
  };

  const reset = (event: NotifyEvent) => {
    setFailure(null);
    getApi()
      .customSoundReset([event])
      .then(() => syncSoundSettings(update))
      .then(
        () => {
          announce(t("sounds.resetDone", { event: t(`events.label.${event}`) }));
        },
        (cause: unknown) => {
          console.error("Resetting an own sound failed", cause);
          setFailure(errorText(t, cause));
        },
      );
  };

  const use = async ({ event }: Replacing, trimDb: number) => {
    setSaving(true);
    setError(null);
    try {
      await getApi().customSoundSave(event, trimDb);
      await syncSoundSettings(update);
      setReplacing(null);
      announce(t("sounds.replaced", { event: t(`events.label.${event}`) }));
    } catch (cause) {
      console.error("Saving an own sound failed", cause);
      setError(errorText(t, cause));
    } finally {
      setSaving(false);
    }
  };

  const dialog =
    replacing === null ? null : (
      <ReplaceSoundDialog
        // A new file starts with its own trim.
        key={replacing.report.fileName}
        eventLabel={t(`events.label.${replacing.event}`)}
        report={replacing.report}
        saving={saving}
        error={error}
        onChooseAnother={() => {
          replace(replacing.event);
        }}
        onUse={(trimDb) => {
          void use(replacing, trimDb);
        }}
        onCancel={() => {
          setReplacing(null);
        }}
      />
    );
  return { replace, reset, dialog, failure };
}
