import { useState } from "react";
import { useTranslation } from "react-i18next";
import { SettingsIcon } from "../settings/components/SettingsIcon";
import { Switch } from "../settings/components/Switch";
import type { SettingsSectionProps } from "../settings/sections/types";
import { WhatsSentDialog } from "../telemetry/WhatsSentDialog";
import { StepFrame } from "./StepFrame";
import "../telemetry/telemetry.css";

const INSTALL_ITEMS = ["version", "system", "kind"] as const;
const METRICS_ITEMS = ["system", "voice", "connections", "shares"] as const;
const NEVER_SENT = ["names", "servers", "chat", "media", "certificates", "plugins"] as const;

/**
 * "Help improve Mumcord" (#908), right before the summary on every path: the two opt-in
 * switches (both off), what each sends and what is never sent. "Continue without" goes on with
 * the switches as they are, "Turn on and continue" turns both on; either answers the question,
 * so the one-time prompt after an update never asks again.
 */
export function HelpImproveStep({
  settings,
  update,
  onNext,
}: SettingsSectionProps & { onNext: () => void }) {
  const { t } = useTranslation("wizard");
  const { t: ts } = useTranslation("settings");
  const [showing, setShowing] = useState(false);
  const anyOn = settings.telemetryInstall || settings.telemetryMetrics;
  const bothOn = settings.telemetryInstall && settings.telemetryMetrics;

  function answer(turnOn: boolean) {
    update(
      turnOn
        ? { telemetryInstall: true, telemetryMetrics: true, telemetryAsked: true }
        : { telemetryAsked: true },
    );
    onNext();
  }

  return (
    <StepFrame
      title={t("helpImprove.title")}
      subtitle={t("helpImprove.subtitle")}
      primaryLabel={anyOn ? t("common:next") : t("helpImprove.continueWithout")}
      secondary={
        bothOn ? undefined : (
          <button
            type="button"
            className="button"
            onClick={() => {
              answer(true);
            }}
          >
            {t("helpImprove.turnOn")}
          </button>
        )
      }
      onSubmit={() => {
        answer(false);
      }}
    >
      <div className="wizard-columns">
        <div className="wizard-column">
          <h3 className="wizard-section-title">{t("helpImprove.canShare")}</h3>
          <section
            className="wizard-card help-improve__card"
            aria-label={ts("helpImprove.install")}
          >
            <Switch
              label={ts("helpImprove.install")}
              status={t("helpImprove.installWhen")}
              checked={settings.telemetryInstall}
              onChange={(telemetryInstall) => {
                update({ telemetryInstall });
              }}
            />
            <ul className="help-improve__list">
              {INSTALL_ITEMS.map((item) => (
                <li key={item}>{t(`helpImprove.installItems.${item}`)}</li>
              ))}
            </ul>
            <ul className="help-improve__chips">
              <li>{t("helpImprove.installKept")}</li>
              <li>{t("helpImprove.noId")}</li>
            </ul>
            <p className="help-improve__why">{t("helpImprove.installWhy")}</p>
          </section>
          <section
            className="wizard-card help-improve__card"
            aria-label={ts("helpImprove.metrics")}
          >
            <Switch
              label={ts("helpImprove.metrics")}
              status={t("helpImprove.metricsWhen")}
              checked={settings.telemetryMetrics}
              onChange={(telemetryMetrics) => {
                update({ telemetryMetrics });
              }}
            />
            <ul className="help-improve__list">
              {METRICS_ITEMS.map((item) => (
                <li key={item}>{t(`helpImprove.metricsItems.${item}`)}</li>
              ))}
            </ul>
            <ul className="help-improve__chips">
              <li>{t("helpImprove.metricsKept")}</li>
              <li>{t("helpImprove.hardware")}</li>
            </ul>
            <p className="help-improve__why">{t("helpImprove.metricsWhy")}</p>
          </section>
        </div>
        <div className="wizard-column">
          <h3 className="wizard-section-title">{t("helpImprove.neverSent")}</h3>
          <section className="wizard-card" aria-label={t("helpImprove.neverSent")}>
            <ul className="help-improve__list help-improve__list--never">
              {NEVER_SENT.map((item) => (
                <li key={item}>{t(`helpImprove.never.${item}`)}</li>
              ))}
            </ul>
          </section>
          <h3 className="wizard-section-title">{t("helpImprove.goodToKnow")}</h3>
          <section className="wizard-card" aria-label={t("helpImprove.goodToKnow")}>
            <p className="wizard-small">{t("helpImprove.noSlowdown")}</p>
            <p className="wizard-small">{t("helpImprove.changeLater")}</p>
            <button
              type="button"
              className="button help-improve__show help-improve__show--wide"
              onClick={() => {
                setShowing(true);
              }}
            >
              <SettingsIcon name="eye" />
              {ts("helpImprove.showWhatsSent")}
            </button>
          </section>
        </div>
      </div>
      {showing && (
        <WhatsSentDialog
          onClose={() => {
            setShowing(false);
          }}
        />
      )}
    </StepFrame>
  );
}
