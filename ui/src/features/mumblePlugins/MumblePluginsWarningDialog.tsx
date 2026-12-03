import { useTranslation } from "react-i18next";
import { ModalDialog } from "../settings/components/ModalDialog";

/**
 * The general warning before Mumble plugins are allowed (FR-19.20). Focus starts on "Cancel",
 * the first control; closing it any other way than with the confirm button leaves the switch off.
 */
export function MumblePluginsWarningDialog({
  onCancel,
  onConfirm,
}: {
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const { t } = useTranslation("settings");
  return (
    <ModalDialog title={t("mumblePlugins.warning.title")} onClose={onCancel}>
      <p>{t("mumblePlugins.warning.intro")}</p>
      <p>{t("mumblePlugins.warning.advice")}</p>
      <div className="settings-dialog__actions">
        <button type="button" className="settings-button" onClick={onCancel}>
          {t("cancel", { ns: "common" })}
        </button>
        <button
          type="button"
          className="settings-button settings-button--primary"
          onClick={onConfirm}
        >
          {t("mumblePlugins.warning.confirm")}
        </button>
      </div>
    </ModalDialog>
  );
}
