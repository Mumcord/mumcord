import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { MumblePlugin, MumblePluginPermissionKind } from "../../api";
import { formatSize } from "../settings/formatSize";
import { Fingerprint } from "./Fingerprint";
import { pluginName, pluginVersion } from "./format";
import { MumblePluginPermissions } from "./MumblePluginPermissions";
import { MumblePluginUpdate } from "./MumblePluginUpdate";

interface MumblePluginRowProps {
  plugin: MumblePlugin;
  /** Nothing can be started: the global switch is off or this run has Mumble plugins stopped. */
  stopped: boolean;
  /** Mumcord can tell plugins about key presses on this system (FR-19.47). */
  keyboardAvailable: boolean;
  onSetEnabled: (enabled: boolean) => void;
  onSetPermission: (permission: MumblePluginPermissionKind, on: boolean) => void;
  onReview: () => void;
  onRemove: () => void;
}

/**
 * One installed Mumble plugin: name, the "Native · full access" chip (FR-19.23), version and
 * state, its switch and the details. Everything a plugin or its bundle says about itself is
 * untrusted and rendered as plain text (FR-19.22).
 */
export function MumblePluginRow({
  plugin,
  stopped,
  keyboardAvailable,
  onSetEnabled,
  onSetPermission,
  onReview,
  onRemove,
}: MumblePluginRowProps) {
  const { t } = useTranslation("settings");
  const id = useId();
  const [expanded, setExpanded] = useState(false);
  const name = pluginName(plugin);
  const version = pluginVersion(plugin);
  const { status } = plugin;
  // "Running · delivering positions" (FR-19.49) is a running plugin that feeds positional audio;
  // a running plugin whose audio access Mumcord turned off says so instead (FR-19.51b).
  const shown =
    status === "running" && plugin.audioTooSlow
      ? "audioTooSlow"
      : status === "running" && plugin.deliveringPositions
        ? "runningPositions"
        : status;
  const nameId = `${id}-name`;
  const chipId = `${id}-chip`;
  const statusId = `${id}-status`;
  const detailsId = `${id}-details`;
  const fingerprintLabelId = `${id}-fingerprint`;
  // An action button is named by its own text plus the plugin, so the rows stay apart.
  const named = (buttonId: string) => ({
    id: buttonId,
    "aria-labelledby": `${buttonId} ${nameId}`,
  });
  // Only a plugin that is off or stopped can be switched on here; the other states have their
  // own action. A switch that is on can always be turned off.
  const canTurnOn =
    status === "off" || status === "stoppedAfterCrash" || status === "notResponding";
  const switchDisabled = stopped || status === "starting" || (!plugin.enabled && !canTurnOn);

  return (
    <li className={stopped ? "mumble-plugin mumble-plugin--stopped" : "mumble-plugin"}>
      <div className="settings-switch">
        <div className="settings-switch__text">
          <span id={nameId} className="mumble-plugin__name">
            {name}
          </span>
          <span id={chipId} className="mumble-plugin__chip">
            {t("mumblePlugins.chip")}
          </span>
          <p id={statusId} className="settings-switch__status settings-hint">
            {version !== null && `${version} · `}
            <span aria-hidden="true">{t(`mumblePlugins.status.${shown}`)}</span>
            <span className="visually-hidden">
              {t(`mumblePlugins.statusLong.${shown}`, { name })}
            </span>
          </p>
        </div>
        <div className="mumble-plugin__controls">
          {(status === "stoppedAfterCrash" || status === "notResponding") && (
            <button
              type="button"
              className="settings-button"
              {...named(`${id}-again`)}
              disabled={stopped}
              onClick={() => {
                onSetEnabled(true);
              }}
            >
              {t("mumblePlugins.row.turnOnAgain")}
            </button>
          )}
          {status === "running" && plugin.audioTooSlow && (
            <button
              type="button"
              className="settings-button"
              {...named(`${id}-audio-again`)}
              disabled={stopped}
              onClick={() => {
                onSetPermission("audio", true);
              }}
            >
              {t("mumblePlugins.row.audioAgain")}
            </button>
          )}
          {status === "cannotLoad" && (
            <button
              type="button"
              className="settings-button"
              {...named(`${id}-retry`)}
              disabled={stopped}
              onClick={() => {
                onSetEnabled(true);
              }}
            >
              {t("mumblePlugins.row.tryAgain")}
            </button>
          )}
          {status === "changed" && (
            <button
              type="button"
              className="settings-button"
              {...named(`${id}-review`)}
              disabled={stopped}
              onClick={onReview}
            >
              {t("mumblePlugins.row.review")}
            </button>
          )}
          <button
            type="button"
            className="settings-button"
            {...named(`${id}-toggle`)}
            aria-expanded={expanded}
            aria-controls={detailsId}
            onClick={() => {
              setExpanded(!expanded);
            }}
          >
            {t("mumblePlugins.row.details")}
          </button>
          <input
            type="checkbox"
            role="switch"
            className="settings-switch__input"
            aria-labelledby={`${nameId} ${chipId}`}
            aria-describedby={statusId}
            checked={plugin.enabled}
            disabled={switchDisabled}
            onChange={(event) => {
              onSetEnabled(event.target.checked);
            }}
          />
        </div>
      </div>
      {plugin.updateUrl !== null && status === "running" && (
        <MumblePluginUpdate url={plugin.updateUrl} />
      )}
      <div id={detailsId} className="mumble-plugin__details" hidden={!expanded}>
        {expanded && (
          <>
            {(plugin.author !== null || plugin.description !== null) && (
              <p className="mumble-plugin__about">
                {plugin.author !== null && (
                  <span>{t("mumblePlugins.row.author", { author: plugin.author })}</span>
                )}
                {plugin.author !== null && plugin.description !== null && " · "}
                {plugin.description}
              </p>
            )}
            <p className="mumble-plugin__fingerprint">
              <span id={fingerprintLabelId}>{t("mumblePlugins.fingerprint.label")}</span>
              <Fingerprint sha256={plugin.sha256} labelId={fingerprintLabelId} />
            </p>
            <p className="settings-hint">
              {t("mumblePlugins.row.file", {
                file: plugin.fileName,
                size: formatSize(plugin.size),
              })}
            </p>
            <MumblePluginPermissions
              plugin={plugin}
              keyboardAvailable={keyboardAvailable}
              disabled={stopped}
              onChange={onSetPermission}
            />
            <div className="mumble-plugin__remove">
              <button
                type="button"
                className="settings-button settings-button--danger"
                {...named(`${id}-remove`)}
                disabled={status === "starting"}
                onClick={onRemove}
              >
                {t("mumblePlugins.row.remove")}
              </button>
            </div>
          </>
        )}
      </div>
    </li>
  );
}
