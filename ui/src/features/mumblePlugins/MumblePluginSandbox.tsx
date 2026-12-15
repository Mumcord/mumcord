import { useId } from "react";
import { useTranslation } from "react-i18next";
import type { MumblePlugin, MumblePluginSandboxInfo } from "../../api";

type SandboxItem =
  "filesBlocked" | "filesChangesBlocked" | "filesRead" | "files" | "network" | "programs";

/** What the sandbox blocks and what it leaves open, in a fixed order. */
function sandboxLists(limits: MumblePluginSandboxInfo): {
  blocked: SandboxItem[];
  open: SandboxItem[];
} {
  const blocked: SandboxItem[] = [];
  const open: SandboxItem[] = [];
  if (limits.files === "blocked") blocked.push("filesBlocked");
  else if (limits.files === "changesBlocked") {
    blocked.push("filesChangesBlocked");
    open.push("filesRead");
  } else open.push("files");
  (limits.network ? blocked : open).push("network");
  (limits.programs ? blocked : open).push("programs");
  return { blocked, open };
}

/**
 * The opt-in OS sandbox of one Mumble plugin (#981): off by default. While it is on, the lists
 * say what it blocks on this computer and what it leaves open, and why, so it never promises
 * more than the system enforces. Changing it starts a running plugin again.
 */
export function MumblePluginSandbox({
  plugin,
  disabled,
  onChange,
}: {
  plugin: MumblePlugin;
  disabled: boolean;
  onChange: (on: boolean) => void;
}) {
  const { t } = useTranslation("settings");
  const id = useId();
  const titleId = `${id}-title`;
  const inputId = `${id}-switch`;
  const hintId = `${id}-hint`;
  const stateId = `${id}-state`;
  const { blocked, open } = sandboxLists(plugin.sandboxLimits);
  const reason = plugin.sandboxLimits.reason;
  return (
    <fieldset className="mumble-plugin__permissions" aria-labelledby={titleId}>
      <legend id={titleId}>{t("mumblePlugins.sandbox.title")}</legend>
      <div className="mumble-plugin__permission">
        <input
          id={inputId}
          type="checkbox"
          role="switch"
          className="settings-switch__input"
          aria-describedby={`${hintId} ${stateId}`}
          checked={plugin.sandbox}
          disabled={disabled}
          onChange={(event) => {
            onChange(event.target.checked);
          }}
        />
        <label htmlFor={inputId}>{t("mumblePlugins.sandbox.switch")}</label>
        <p id={hintId} className="settings-hint">
          {t("mumblePlugins.sandbox.hint")}
        </p>
      </div>
      <div id={stateId} className="mumble-plugin__sandbox">
        {plugin.sandbox ? (
          <>
            {blocked.length > 0 && (
              <>
                <p className="settings-hint">{t("mumblePlugins.sandbox.blocks")}</p>
                <ul>
                  {blocked.map((item) => (
                    <li key={item}>{t(`mumblePlugins.sandbox.item.${item}`)}</li>
                  ))}
                </ul>
              </>
            )}
            {open.length > 0 && (
              <>
                <p className="settings-hint">{t("mumblePlugins.sandbox.allows")}</p>
                <ul>
                  {open.map((item) => (
                    <li key={item}>{t(`mumblePlugins.sandbox.item.${item}`)}</li>
                  ))}
                </ul>
              </>
            )}
            {reason !== null && (
              <p className="settings-hint">{t(`mumblePlugins.sandbox.reason.${reason}`)}</p>
            )}
          </>
        ) : (
          <p className="settings-hint">{t("mumblePlugins.sandbox.off")}</p>
        )}
      </div>
    </fieldset>
  );
}
