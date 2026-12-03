import { useId } from "react";
import { useTranslation } from "react-i18next";
import type { MumblePlugin, MumblePluginPermissionKind } from "../../api";

const KINDS = [
  "act",
  "messages",
  "keyboard",
  "positional",
  "audio",
] as const satisfies readonly MumblePluginPermissionKind[];

/**
 * The permission switches of one Mumble plugin (spec 19, section 3), all off after install.
 * They are honest controls over what the plugin does through Mumcord, not a sandbox, and the
 * texts say so. "Audio access" asks once before it is turned on (FR-19.51e); the group does
 * that, this list only reports the change.
 */
export function MumblePluginPermissions({
  plugin,
  keyboardAvailable,
  disabled,
  onChange,
}: {
  plugin: MumblePlugin;
  keyboardAvailable: boolean;
  disabled: boolean;
  onChange: (permission: MumblePluginPermissionKind, on: boolean) => void;
}) {
  const { t } = useTranslation("settings");
  const id = useId();
  const titleId = `${id}-title`;
  return (
    <fieldset className="mumble-plugin__permissions" aria-labelledby={titleId}>
      <legend id={titleId}>{t("mumblePlugins.permissions.title")}</legend>
      <p className="settings-hint">{t("mumblePlugins.permissions.honest")}</p>
      {KINDS.map((kind) => {
        const unavailable = kind === "keyboard" && !keyboardAvailable;
        const inputId = `${id}-${kind}`;
        const hintId = `${inputId}-hint`;
        const problemId = `${inputId}-problem`;
        const tooSlow = kind === "audio" && plugin.audioTooSlow;
        return (
          <div key={kind} className="mumble-plugin__permission">
            <input
              id={inputId}
              type="checkbox"
              role="switch"
              className="settings-switch__input"
              aria-describedby={tooSlow ? `${hintId} ${problemId}` : hintId}
              checked={plugin.permissions[kind] && !unavailable}
              disabled={disabled || unavailable}
              onChange={(event) => {
                onChange(kind, event.target.checked);
              }}
            />
            <label htmlFor={inputId}>{t(`mumblePlugins.permissions.${kind}`)}</label>
            <p id={hintId} className="settings-hint">
              {unavailable
                ? t("mumblePlugins.permissions.keyboardUnavailable")
                : t(`mumblePlugins.permissions.${kind}Hint`)}
              {kind === "positional" && ` ${t("mumblePlugins.permissions.positionalNote")}`}
            </p>
            {tooSlow && (
              <p id={problemId} className="settings-warning">
                {t("mumblePlugins.permissions.audioTooSlow")}
              </p>
            )}
          </div>
        );
      })}
    </fieldset>
  );
}
