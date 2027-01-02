import { useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { announce } from "../../../../a11y/announcer";
import { getApi, type PackReport, type Settings } from "../../../../api";
import { errorText } from "../../errors";
import type { UpdateSettings } from "../../useSettings";
import { ImportPackDialog, InvalidPackDialog } from "./ImportPackDialog";
import { syncSoundSettings, useSoundPacks } from "./soundPacks";
import { fallbackPack } from "./soundSources";
import { THEME_LABELS } from "./soundTexts";

/**
 * "Import sound pack": asks for a file, shows the import dialog (or why the file is no pack) and
 * installs the pack, which then becomes the chosen one. `failure` explains a picker that failed
 * before any dialog was open.
 */
export function usePackImport(
  settings: Settings,
  update: UpdateSettings,
): { start: () => void; dialog: ReactNode; failure: string | null } {
  const { t } = useTranslation("settings");
  const { packs, reload } = useSoundPacks();
  const [report, setReport] = useState<PackReport | null>(null);
  const [installing, setInstalling] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);

  const start = () => {
    setFailure(null);
    getApi()
      .soundPackPick(t("sounds.pickPackTitle"), t("sounds.pickPackFilter"))
      .then(
        (picked) => {
          if (picked === null) return;
          setError(null);
          setReport(picked);
        },
        (cause: unknown) => {
          console.error("Reading a sound pack failed", cause);
          setReport(null);
          setFailure(errorText(t, cause));
        },
      );
  };

  const close = () => {
    setReport(null);
  };

  const install = async (name: string) => {
    setInstalling(true);
    setError(null);
    try {
      await getApi().soundPackInstall();
      reload();
      await syncSoundSettings(update);
      setReport(null);
      announce(t("sounds.installed", { pack: name }));
    } catch (cause) {
      console.error("Installing a sound pack failed", cause);
      setError(errorText(t, cause));
    } finally {
      setInstalling(false);
    }
  };

  let dialog: ReactNode = null;
  if (report?.status === "ok") {
    // Installing chooses the pack, so this is what fills its gaps then.
    const fallback = fallbackPack({ ...settings, soundPack: report.preview.id }, packs);
    dialog = (
      <ImportPackDialog
        fileName={report.file_name}
        pack={report.preview}
        fallback={fallback?.manifest.name ?? t(THEME_LABELS[settings.soundTheme])}
        installing={installing}
        error={error}
        onInstall={() => {
          void install(report.preview.manifest.name);
        }}
        onCancel={close}
      />
    );
  } else if (report?.status === "invalid") {
    dialog = (
      <InvalidPackDialog
        fileName={report.file_name}
        problems={report.problems}
        onClose={close}
        onChooseAnother={start}
      />
    );
  }
  return { start, dialog, failure };
}
