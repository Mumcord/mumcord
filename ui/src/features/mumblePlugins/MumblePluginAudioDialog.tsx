import { useTranslation } from "react-i18next";
import { ModalDialog } from "../settings/components/ModalDialog";

/**
 * The one-time confirmation before "Audio access" is turned on for a plugin (FR-19.51e). Focus
 * starts on "Cancel", the first control; closing it any other way leaves the switch off.
 */
export function MumblePluginAudioDialog({
  name,
  onCancel,
  onConfirm,
}: {
  name: string;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const { t } = useTranslation("settings");
  return (
    <ModalDialog title={t("mumblePlugins.audioConfirm.title", { name })} onClose={onCancel}>
      <p>{t("mumblePlugins.audioConfirm.text")}</p>
      <div className="settings-dialog__actions">
        <button type="button" className="settings-button" onClick={onCancel}>
          {t("cancel", { ns: "common" })}
        </button>
        <button
          type="button"
          className="settings-button settings-button--primary"
          onClick={onConfirm}
        >
          {t("mumblePlugins.audioConfirm.confirm")}
        </button>
      </div>
    </ModalDialog>
  );
}
