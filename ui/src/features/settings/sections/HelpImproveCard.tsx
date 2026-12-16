import { useState } from "react";
import { useTranslation } from "react-i18next";
import { WhatsSentDialog } from "../../telemetry/WhatsSentDialog";
import { Group } from "../components/Section";
import { Switch } from "../components/Switch";
import type { SettingsSectionProps } from "./types";
import "../../telemetry/telemetry.css";

/** Which of the two switches are on, as the first words of the card's intro. */
function stateKey(install: boolean, metrics: boolean): string {
  if (install && metrics) return "helpImprove.stateOn";
  if (install) return "helpImprove.stateInstall";
  if (metrics) return "helpImprove.stateMetrics";
  return "helpImprove.stateOff";
}

/**
 * "Help improve Mumcord" in Privacy & Connections (#908): the two opt-in switches for the
 * install and update reports and the usage measurements, what they carry, what is never sent,
 * and "Show what's sent" with the values the engine would send.
 */
export function HelpImproveCard({ settings, update }: SettingsSectionProps) {
  const { t } = useTranslation("settings");
  const [showing, setShowing] = useState(false);
  return (
    <Group title={t("helpImprove.title")} icon="waveform" info={t("helpImprove.info")} wide>
      <p className="settings-hint help-improve__intro">
        {t(stateKey(settings.telemetryInstall, settings.telemetryMetrics))} {t("helpImprove.intro")}
      </p>
      <div className="help-improve__switches">
        <Switch
          label={t("helpImprove.install")}
          status={t("helpImprove.installHint")}
          checked={settings.telemetryInstall}
          onChange={(telemetryInstall) => {
            update({ telemetryInstall });
          }}
        />
        <Switch
          label={t("helpImprove.metrics")}
          status={t("helpImprove.metricsHint")}
          checked={settings.telemetryMetrics}
          onChange={(telemetryMetrics) => {
            update({ telemetryMetrics });
          }}
        />
      </div>
      <div className="help-improve__footer">
        <p className="settings-hint">
          {t("helpImprove.neverSent")} {t("helpImprove.noSlowdown")}
        </p>
        <button
          type="button"
          className="settings-button"
          onClick={() => {
            setShowing(true);
          }}
        >
          {t("helpImprove.showWhatsSent")}
        </button>
      </div>
      {showing && (
        <WhatsSentDialog
          onClose={() => {
            setShowing(false);
          }}
        />
      )}
    </Group>
  );
}
