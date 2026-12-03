import { useId } from "react";
import { useTranslation } from "react-i18next";
import { getApi } from "../../../api";
import { formatRemoteDuration, useRemoteControlState } from "../../remoteControl";
import { Group } from "../components/Section";
import { Switch } from "../components/Switch";
import { SelectRow } from "./ScreenSharingSection";
import type { SettingsSectionProps } from "./types";

/** "Stop remote push-to-talk after": the seconds the engine accepts (spec 23, 5.3). */
const TALK_LIMITS = ["30", "60", "120", "300", "600"] as const;

/** The page for people who write scripts (spec 23, section 10). */
const REMOTE_CONTROL_DOCS_URL =
  "https://github.com/Mumcord/mumcord/blob/main/docs/remote-control.md";

/**
 * "Remote control" (spec 23, 5.1): the main switch and, set in below it, the microphone switch,
 * the push-to-talk limit and the notice switch. Those stay visible but disabled while the main
 * switch is off, and say why. The status line shows whether the command line and, on Linux and
 * FreeBSD, D-Bus reach Mumcord.
 */
export function RemoteControlCard({ settings, update }: SettingsSectionProps) {
  const { t, i18n } = useTranslation("settings");
  const id = useId();
  const allowHint = `${id}-allow`;
  const microphoneHint = `${id}-microphone`;
  const limitHint = `${id}-limit`;
  const reason = `${id}-reason`;
  const { commandLineReady, dbusReady } = useRemoteControlState(settings.remoteControl);
  const off = !settings.remoteControl;
  // The reason only describes the rows while it applies.
  const why = (hint?: string) =>
    [hint, off ? reason : undefined].filter((part) => part !== undefined).join(" ");

  return (
    <Group title={t("remoteControl.title")} icon="link">
      <Switch
        label={t("remoteControl.allow")}
        checked={settings.remoteControl}
        describedBy={allowHint}
        onChange={(remoteControl) => {
          update({ remoteControl });
        }}
      />
      <p id={allowHint} className="settings-hint">
        {t("remoteControl.allowHint")}
      </p>
      <div
        className="settings-suboption"
        data-off={off ? "" : undefined}
        data-testid="remote-control-options"
      >
        <span id={reason} className="visually-hidden">
          {t("remoteControl.needsAllow")}
        </span>
        <Switch
          label={t("remoteControl.microphone")}
          checked={settings.remoteControlMicrophone}
          disabled={off}
          describedBy={why(microphoneHint)}
          onChange={(remoteControlMicrophone) => {
            update({ remoteControlMicrophone });
          }}
        />
        <p id={microphoneHint} className="settings-hint">
          {t("remoteControl.microphoneHint")}
        </p>
        <SelectRow
          label={t("remoteControl.talkLimit")}
          value={String(settings.remoteTalkLimitSecs)}
          disabled={off}
          describedBy={why(limitHint)}
          options={TALK_LIMITS.map((value) => ({
            value,
            label: formatRemoteDuration(t, Number(value) * 1000, i18n.language),
          }))}
          onChange={(value) => {
            update({ remoteTalkLimitSecs: Number(value) });
          }}
        />
        <p id={limitHint} className="settings-hint">
          {t("remoteControl.talkLimitHint")}
        </p>
        <Switch
          label={t("remoteControl.notice")}
          checked={settings.remoteControlNotice}
          disabled={off}
          describedBy={why()}
          onChange={(remoteControlNotice) => {
            update({ remoteControlNotice });
          }}
        />
        <p className="settings-hint" role="status" data-testid="remote-control-status">
          <span>
            {t(
              commandLineReady
                ? "remoteControl.commandLineReady"
                : "remoteControl.commandLineUnavailable",
            )}
          </span>
          {/* D-Bus exists only on Linux and FreeBSD; elsewhere the backend reports null. */}
          {dbusReady !== null && (
            <span className="remote-control-status-part">
              {t(dbusReady ? "remoteControl.dbusReady" : "remoteControl.dbusUnavailable")}
            </span>
          )}
        </p>
        <p className="settings-hint">
          <button
            type="button"
            className="settings-link"
            aria-label={t("remoteControl.docsLabel")}
            onClick={() => {
              getApi()
                .openLink(REMOTE_CONTROL_DOCS_URL)
                .catch((error: unknown) => {
                  console.error("Opening the remote control page failed", error);
                });
            }}
          >
            {t("remoteControl.docs")} <span aria-hidden="true">↗</span>
          </button>
        </p>
      </div>
    </Group>
  );
}
