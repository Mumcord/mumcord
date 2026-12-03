import { useId, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { getApi, type GamePluginConsent, type GamePlugins } from "../../../api";
import { Fingerprint } from "../../mumblePlugins/Fingerprint";
import { ModalDialog } from "../components/ModalDialog";
import { formatSize } from "../formatSize";
import { folderKindKey } from "./gamePluginTexts";

/**
 * The one-time confirmation of a Game plugin file (spec 19, FR-19.88). Nothing of the file has
 * run. "Turn on" needs the ticked checkbox, focus starts on "Cancel" and there is no way to skip
 * the dialog next time.
 */
export function GamePluginConsentDialog({
  consent,
  onApproved,
  onCancel,
}: {
  consent: GamePluginConsent;
  onApproved: (plugins: GamePlugins) => void;
  /** The user declined; the caller tells the engine to forget the file. */
  onCancel: () => void;
}) {
  const { t } = useTranslation("settings");
  const id = useId();
  const cancelRef = useRef<HTMLButtonElement>(null);
  const [trusted, setTrusted] = useState(false);
  const [approving, setApproving] = useState(false);
  const [failed, setFailed] = useState(false);
  const fingerprintLabelId = `${id}-fingerprint`;
  const trustId = `${id}-trust`;

  // Runs after the dialog's own start focus (the first control), which it replaces.
  useLayoutEffect(() => {
    cancelRef.current?.focus();
  }, []);

  const approve = () => {
    setFailed(false);
    setApproving(true);
    getApi()
      .gamePluginApprove(consent.token)
      .then(onApproved, (e: unknown) => {
        console.error("Turning on a game plugin failed", e);
        setFailed(true);
        setApproving(false);
      });
  };

  return (
    <ModalDialog
      title={t("gamePlugins.consent.title", { id: consent.id })}
      onClose={onCancel}
      className="mumble-consent"
    >
      <dl className="mumble-consent__facts">
        <dt>{t("gamePlugins.consent.file")}</dt>
        <dd>{consent.fileName}</dd>
        <dt>{t("gamePlugins.consent.folder")}</dt>
        <dd>
          {consent.folder} ({t(folderKindKey(consent.folderKind, consent.protected))})
        </dd>
        <dt>{t("gamePlugins.consent.size")}</dt>
        <dd>{formatSize(consent.size)}</dd>
        <dt id={fingerprintLabelId}>{t("mumblePlugins.fingerprint.label")}</dt>
        <dd>
          <Fingerprint sha256={consent.sha256} labelId={fingerprintLabelId} />
        </dd>
      </dl>
      <p>{t("gamePlugins.consent.access")}</p>
      <p>{t("gamePlugins.consent.antiCheat")}</p>
      <div className="mumble-consent__trust">
        <input
          id={trustId}
          type="checkbox"
          className="mumble-consent__check"
          checked={trusted}
          onChange={(event) => {
            setTrusted(event.target.checked);
          }}
        />
        <label htmlFor={trustId}>{t("gamePlugins.consent.trust")}</label>
      </div>
      {failed && (
        <p role="alert" className="settings-error">
          {t("gamePlugins.consent.failed")}
        </p>
      )}
      <div className="settings-dialog__actions">
        <button ref={cancelRef} type="button" className="settings-button" onClick={onCancel}>
          {t("cancel", { ns: "common" })}
        </button>
        <button
          type="button"
          className="settings-button settings-button--primary"
          disabled={!trusted || approving}
          onClick={approve}
        >
          {t("gamePlugins.consent.turnOn")}
        </button>
      </div>
    </ModalDialog>
  );
}
