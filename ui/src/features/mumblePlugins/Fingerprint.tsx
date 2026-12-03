import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { getApi } from "../../api";
import { fullFingerprint, shortFingerprint } from "./format";

/**
 * The SHA-256 fingerprint of a plugin file (FR-19.53): short by default, in full on request,
 * with "Copy". `labelId` names the element that says "Fingerprint", so the buttons read
 * "Show full Fingerprint" and "Copy Fingerprint".
 */
export function Fingerprint({ sha256, labelId }: { sha256: string; labelId: string }) {
  const { t } = useTranslation("settings");
  const id = useId();
  const [full, setFull] = useState(false);
  const [copy, setCopy] = useState<"copied" | "failed" | null>(null);
  const toggleId = `${id}-toggle`;
  const copyId = `${id}-copy`;

  return (
    <span className="mumble-fingerprint">
      <code className="mumble-fingerprint__value">
        {full ? fullFingerprint(sha256) : shortFingerprint(sha256)}
      </code>
      <button
        type="button"
        id={toggleId}
        className="settings-button"
        aria-labelledby={`${toggleId} ${labelId}`}
        onClick={() => {
          setFull(!full);
        }}
      >
        {t(full ? "mumblePlugins.fingerprint.showShort" : "mumblePlugins.fingerprint.showFull")}
      </button>
      <button
        type="button"
        id={copyId}
        className="settings-button"
        aria-labelledby={`${copyId} ${labelId}`}
        onClick={() => {
          getApi()
            .copyText(fullFingerprint(sha256))
            .then(
              () => {
                setCopy("copied");
              },
              (e: unknown) => {
                console.error("Copying the fingerprint failed", e);
                setCopy("failed");
              },
            );
        }}
      >
        {t("mumblePlugins.fingerprint.copy")}
      </button>
      <span role="status" className="settings-hint">
        {copy === "copied" && t("mumblePlugins.fingerprint.copied")}
        {copy === "failed" && (
          <span className="settings-error">{t("mumblePlugins.fingerprint.copyFailed")}</span>
        )}
      </span>
    </span>
  );
}
