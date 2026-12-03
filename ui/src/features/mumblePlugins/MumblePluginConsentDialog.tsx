import { useId, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { getApi, type MumblePluginAbilityList, type MumblePluginInstallCandidate } from "../../api";
import { ModalDialog } from "../settings/components/ModalDialog";
import { formatSize } from "../settings/formatSize";
import { failureKey } from "./errors";
import { Fingerprint } from "./Fingerprint";
import { shortFingerprint } from "./format";

/** The abilities the consent dialog names, in the order of FR-19.21. */
const NAMED_ABILITIES = [
  "keyboard",
  "audio",
  "positional",
  "pluginMessages",
] as const satisfies readonly (keyof MumblePluginAbilityList)[];

/**
 * The per-file consent dialog (FR-19.21) for an install, an update and the fresh approval of a
 * changed file. Nothing of the file has run. "Install" needs the ticked checkbox, focus starts
 * on "Cancel" and there is no way to skip the dialog next time.
 */
export function MumblePluginConsentDialog({
  candidate,
  onInstalled,
  onCancel,
}: {
  candidate: MumblePluginInstallCandidate;
  onInstalled: () => void;
  /** The user declined; the caller tells the engine to forget the file. */
  onCancel: () => void;
}) {
  const { t } = useTranslation("settings");
  const id = useId();
  const cancelRef = useRef<HTMLButtonElement>(null);
  const [trusted, setTrusted] = useState(false);
  // An update keeps the plugin's switches only if the user says so (FR-19.56).
  const [keep, setKeep] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [error, setError] = useState<ReturnType<typeof failureKey> | null>(null);
  const fingerprintLabelId = `${id}-fingerprint`;
  const trustId = `${id}-trust`;
  const keepId = `${id}-keep`;

  // Runs after the dialog's own start focus (the first control), which it replaces.
  useLayoutEffect(() => {
    cancelRef.current?.focus();
  }, []);

  const abilities = NAMED_ABILITIES.filter((ability) => candidate.abilities[ability]).map(
    (ability) => t(`mumblePlugins.consent.ability.${ability}`),
  );
  const { replaces } = candidate;

  const install = () => {
    setError(null);
    setInstalling(true);
    getApi()
      .mumblePluginsInstall(candidate.token, replaces !== null && keep)
      .then(onInstalled, (e: unknown) => {
        console.error("Installing a Mumble plugin failed", e);
        setError(failureKey(e));
        setInstalling(false);
      });
  };

  return (
    <ModalDialog
      title={t("mumblePlugins.consent.title", { name: candidate.displayName })}
      onClose={onCancel}
      className="mumble-consent"
    >
      <dl className="mumble-consent__facts">
        <dt>{t("mumblePlugins.consent.file")}</dt>
        <dd>{candidate.fileName}</dd>
        {candidate.bundleVersion !== null && (
          <>
            <dt>{t("mumblePlugins.consent.version")}</dt>
            <dd>{candidate.bundleVersion}</dd>
          </>
        )}
        <dt>{t("mumblePlugins.consent.size")}</dt>
        <dd>{formatSize(candidate.size)}</dd>
        <dt id={fingerprintLabelId}>{t("mumblePlugins.fingerprint.label")}</dt>
        <dd>
          <Fingerprint sha256={candidate.sha256} labelId={fingerprintLabelId} />
        </dd>
      </dl>
      {replaces !== null && (
        <p className="settings-hint">
          {replaces.version === null
            ? t("mumblePlugins.consent.replacesUnknownVersion", {
                fingerprint: shortFingerprint(replaces.sha256),
              })
            : t("mumblePlugins.consent.replaces", {
                version: replaces.version,
                fingerprint: shortFingerprint(replaces.sha256),
              })}
        </p>
      )}
      <p>{t("mumblePlugins.consent.access")}</p>
      <p>
        {t("mumblePlugins.consent.abilities", {
          abilities:
            abilities.length > 0 ? abilities.join(" · ") : t("mumblePlugins.consent.ability.none"),
        })}
      </p>
      {replaces !== null && (
        <div className="mumble-consent__trust">
          <input
            id={keepId}
            type="checkbox"
            className="mumble-consent__check"
            checked={keep}
            onChange={(event) => {
              setKeep(event.target.checked);
            }}
          />
          <label htmlFor={keepId}>{t("mumblePlugins.consent.keepSettings")}</label>
        </div>
      )}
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
        <label htmlFor={trustId}>{t("mumblePlugins.consent.trust")}</label>
      </div>
      {error !== null && (
        <p role="alert" className="settings-error">
          {t(error)}
        </p>
      )}
      <div className="settings-dialog__actions">
        <button ref={cancelRef} type="button" className="settings-button" onClick={onCancel}>
          {t("cancel", { ns: "common" })}
        </button>
        <button
          type="button"
          className="settings-button settings-button--primary"
          disabled={!trusted || installing}
          onClick={install}
        >
          {t("mumblePlugins.consent.install")}
        </button>
      </div>
    </ModalDialog>
  );
}
