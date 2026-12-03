import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { GamePlugin } from "../../../api";
import { Fingerprint } from "../../mumblePlugins/Fingerprint";
import { folderKindKey, pluginTitle } from "./gamePluginTexts";

/**
 * One Game plugin (spec 19 section 16.6): title, file and folder kind, state, its switch and
 * the details. Everything the plugin reported is untrusted and shown as plain text.
 */
export function GamePluginRow({
  plugin,
  disabled,
  onSwitch,
}: {
  plugin: GamePlugin;
  /** A request for the group is under way. */
  disabled: boolean;
  onSwitch: (on: boolean) => void;
}) {
  const { t } = useTranslation("settings");
  const id = useId();
  const [expanded, setExpanded] = useState(false);
  const title = pluginTitle(plugin);
  const inputId = `${id}-switch`;
  const statusId = `${id}-status`;
  const detailsId = `${id}-details`;
  const toggleId = `${id}-toggle`;
  const nameId = `${id}-name`;
  const fingerprintLabelId = `${id}-fingerprint`;
  const { state } = plugin;
  const parts = [
    plugin.fileName,
    t(folderKindKey(plugin.folderKind, plugin.protected)),
    ...(plugin.version !== null ? [t("gamePlugins.version", { version: plugin.version })] : []),
  ];
  const stateShown = state !== "off" && state !== "on";

  return (
    <li className="mumble-plugin">
      <div className="settings-switch">
        <div className="settings-switch__text">
          <label id={nameId} htmlFor={inputId}>
            {title}
          </label>
          <p id={statusId} className="settings-switch__status settings-hint">
            {parts.join(" · ")}
            {stateShown && (
              <>
                {" · "}
                <span aria-hidden="true">{t(`gamePlugins.state.${state}`)}</span>
                <span className="visually-hidden">
                  {t(`gamePlugins.stateLong.${state}`, { name: title })}
                </span>
              </>
            )}
            {plugin.updatedByInstallation && ` · ${t("gamePlugins.updatedByInstallation")}`}
          </p>
        </div>
        <div className="mumble-plugin__controls">
          <button
            id={toggleId}
            type="button"
            className="settings-button"
            aria-labelledby={`${toggleId} ${nameId}`}
            aria-expanded={expanded}
            aria-controls={detailsId}
            onClick={() => {
              setExpanded(!expanded);
            }}
          >
            {t("gamePlugins.row.details")}
          </button>
          <input
            id={inputId}
            type="checkbox"
            role="switch"
            className="settings-switch__input"
            aria-describedby={statusId}
            checked={plugin.enabled}
            disabled={disabled || state === "managedElsewhere" || state === "incompatible"}
            onChange={(event) => {
              onSwitch(event.target.checked);
            }}
          />
        </div>
      </div>
      <div id={detailsId} className="mumble-plugin__details" hidden={!expanded}>
        {expanded && (
          <>
            <p className="mumble-plugin__fingerprint">
              <span id={fingerprintLabelId}>{t("mumblePlugins.fingerprint.label")}</span>
              <Fingerprint sha256={plugin.sha256} labelId={fingerprintLabelId} />
            </p>
            <p className="settings-hint">
              {t("gamePlugins.row.folder", { folder: plugin.folder })}
            </p>
            {plugin.origin !== null && (
              <p className="settings-hint">{t(`gamePlugins.origin.${plugin.origin}`)}</p>
            )}
          </>
        )}
      </div>
    </li>
  );
}
