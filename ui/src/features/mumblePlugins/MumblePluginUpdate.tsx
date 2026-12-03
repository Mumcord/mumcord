import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { getApi } from "../../api";

/**
 * "The plugin says an update is available" (FR-19.57). The address comes from the plugin and is
 * untrusted: it is shown as plain text, never as a link, and Mumcord never opens or fetches it.
 */
export function MumblePluginUpdate({ url }: { url: string }) {
  const { t } = useTranslation("settings");
  const id = useId();
  const [copy, setCopy] = useState<"copied" | "failed" | null>(null);
  const textId = `${id}-text`;
  return (
    <div className="mumble-plugin__update">
      <p id={textId}>{t("mumblePlugins.update.available")}</p>
      <code className="mumble-plugin__update-url">{url}</code>
      <button
        type="button"
        className="settings-button"
        aria-describedby={textId}
        onClick={() => {
          getApi()
            .copyText(url)
            .then(
              () => {
                setCopy("copied");
              },
              (e: unknown) => {
                console.error("Copying the update address failed", e);
                setCopy("failed");
              },
            );
        }}
      >
        {t("mumblePlugins.update.copy")}
      </button>
      <span role="status" className="settings-hint">
        {copy === "copied" && t("mumblePlugins.update.copied")}
        {copy === "failed" && t("mumblePlugins.update.copyFailed")}
      </span>
      <p className="settings-hint">{t("mumblePlugins.update.note")}</p>
    </div>
  );
}
