import { useId } from "react";
import { useTranslation } from "react-i18next";
import { Switch } from "../settings/components/Switch";
import { BitrateSlider } from "../settings/sections/BitrateSlider";
import { useSettings, type UpdateSettings } from "../settings/useSettings";
import {
  applyProfile,
  overrides,
  routePatch,
  saveChannelAudioProfile,
  useActiveAudioProfile,
  type ProfileField,
} from "../channelaudio";
import { bandwidthLevel, estimateBandwidth } from "./bandwidth";
import { InfoTip } from "../../components/InfoTip";
import { useServers } from "../servers";
import { AudioRatingBadge, AudioRatingReason } from "./AudioHealthRating";
import { LatencyBreakdown, LatencySummary } from "../settings/sections/LatencyEstimate";
import { useConnectionStats } from "./useConnectionStats";

/**
 * "Voice quality" quick panel: the bitrate cap and Music quality from Settings > Audio (the same
 * stored values, saved at once), the bandwidth estimate and a way into the full audio settings.
 * The audio health rating stays visible at the top. While a channel audio profile is in effect
 * (issue #171) its values are shown and edited instead, marked "(channel profile)".
 */
export function ConnectionQuickPanel({ onOpenVoiceSettings }: { onOpenVoiceSettings: () => void }) {
  const { t } = useTranslation("connection");
  const { t: ts } = useTranslation("settings");
  const { settings: stored, update: updateStored } = useSettings();
  const active = useActiveAudioProfile();
  const profile = active?.profile ?? null;
  const settings = stored ? applyProfile(stored, profile) : null;
  const update: UpdateSettings = (patch) => {
    const routed = routePatch(patch, profile);
    if (Object.keys(routed.global).length > 0) updateStored(routed.global);
    if (routed.profile && active) {
      saveChannelAudioProfile(active.serverId, active.channelId, routed.profile).catch(
        (error: unknown) => {
          console.error("Saving the channel audio profile failed", error);
        },
      );
    }
  };
  const source = (label: string, field: ProfileField) =>
    overrides(profile, field) ? t("profileSource", { label }) : label;
  const state = useConnectionStats(true);
  const meterId = useId();
  const more = (topic: string) => t("quick.moreInfo", { topic });
  const servers = useServers();
  const link = servers.connection.state === "disconnected" ? null : servers.connection.serverId;
  const saved = servers.servers.find((server) => server.id === link);
  const serverName = saved ? saved.label || saved.address : "";
  const stats = state.status === "ready" ? state.stats : null;
  const lowLatency = settings?.lowLatency ?? false;
  const bandwidth = stats ? estimateBandwidth(stats, lowLatency) : null;
  const limit = stats?.serverMaxBandwidthKbps ?? null;
  const withLowLatency = bandwidth ? bandwidth.kbps + bandwidth.lowLatencyExtraKbps : 0;
  const bandwidthHint = lowLatency
    ? t(
        limit === null
          ? "quick.bandwidthLowLatencyNoLimit"
          : (bandwidth?.kbps ?? 0) <= limit
            ? "quick.bandwidthLowLatencyWithin"
            : "quick.bandwidthLowLatencyOver",
        { value: Math.round(bandwidth?.lowLatencyExtraKbps ?? 0) },
      )
    : t(
        limit === null
          ? "quick.bandwidthHintNoLimit"
          : withLowLatency <= limit
            ? "quick.bandwidthHintWithin"
            : "quick.bandwidthHintOver",
        { value: Math.round(withLowLatency) },
      );
  const bandwidthTip =
    limit === null ? bandwidthHint : `${bandwidthHint} ${t("quick.bandwidthThresholds")}`;
  // The last word and the "?" stay together so the tip never wraps onto a line of its own.
  const bandwidthLabel = t("quick.bandwidthLabel");
  const split = bandwidthLabel.lastIndexOf(" ") + 1;
  const labelHead = bandwidthLabel.slice(0, split);
  const labelTail = bandwidthLabel.slice(split);
  const warning = [
    bandwidth
      ? t("quick.warningBandwidth", {
          on: Math.round(bandwidth.kbps),
          off: Math.round(bandwidth.kbps - bandwidth.lowLatencyExtraKbps),
        })
      : null,
    t("quick.warningWifi"),
    t("quick.warningHeadphones"),
    t("quick.warningPtt"),
  ]
    .filter((line) => line !== null)
    .join(" ");

  return (
    <div className="connection-quick">
      <header className="connection-quick__header">
        <div className="connection-quick__headline">
          <span className="connection-quick__title">
            {t("quick.title")}
            <InfoTip label={more(t("quick.title"))} text={t("quick.applies")} />
          </span>
          {stats?.audio ? (
            <AudioRatingBadge rating={stats.audio.rating} issue={stats.audio.issue} compact />
          ) : null}
        </div>
        {serverName || stats ? (
          <p className="connection-quick__details">
            {serverName ? (
              <span
                className="connection-quick__server"
                data-tooltip={serverName}
                data-tooltip-overflow
              >
                {serverName}
              </span>
            ) : null}
            {serverName && stats ? (
              <span className="connection-quick__separator" aria-hidden="true">
                {" · "}
              </span>
            ) : null}
            {stats ? (
              <span className="connection-quick__status">
                {t("quick.status", {
                  latency:
                    stats.rttMs === null
                      ? t("none")
                      : t("latencyValue", { value: Math.round(stats.rttMs) }),
                  loss: t("lossValue", { value: stats.lossPercent }),
                })}
              </span>
            ) : null}
          </p>
        ) : null}
        {stats?.audio?.rating !== "good" ? (
          <AudioRatingReason issue={stats?.audio?.issue ?? null} />
        ) : null}
      </header>
      {settings ? (
        <section className="connection-quick__section">
          <BitrateSlider
            settings={settings}
            update={update}
            tipLabel={more(ts("audio.bitrate"))}
            label={source(ts("audio.bitrate"), "bitrateKbps")}
            compact
          />
          {stats ? (
            <p className="connection-quick__effective">
              <span>
                {t("quick.effectiveShort")}
                <InfoTip label={more(t("quick.effectiveShort"))} text={t("quick.effectiveTip")} />
              </span>
              <strong>{t("bitrateValue", { value: stats.sendBitrateKbps })}</strong>
            </p>
          ) : null}
        </section>
      ) : null}
      {settings ? (
        <section className="connection-quick__section">
          <Switch
            label={source(ts("audio.musicQuality"), "musicQuality")}
            description={lowLatency ? t("quick.musicIncluded") : ts("audio.musicQualityHint")}
            descriptionLabel={more(ts("audio.musicQuality"))}
            checked={lowLatency || settings.musicQuality}
            disabled={lowLatency}
            onChange={(musicQuality) => {
              update({ musicQuality });
            }}
          />
        </section>
      ) : null}
      {settings ? (
        <section className="connection-quick__section">
          <Switch
            label={source(t("quick.lowLatency"), "lowLatency")}
            description={t("quick.lowLatencyHint")}
            descriptionLabel={more(t("quick.lowLatency"))}
            checked={settings.lowLatency}
            onChange={(on) => {
              update({ lowLatency: on });
            }}
          />
          {stats?.latency ? <LatencySummary estimate={stats.latency} /> : null}
          {lowLatency && stats?.latency ? <LatencyBreakdown estimate={stats.latency} /> : null}
          {lowLatency ? (
            <p className="connection-quick__warning">
              {ts("audio.lowLatencyWarningTitle")}
              <InfoTip label={more(ts("audio.lowLatencyWarningTitle"))} text={warning} />
            </p>
          ) : null}
        </section>
      ) : null}
      {bandwidth ? (
        <section className="connection-quick__section connection-quick__bandwidth">
          <p className="connection-quick__effective connection-quick__bandwidth-row">
            <span className="connection-quick__bandwidth-label" id={meterId}>
              {labelHead}
              <span className="connection-quick__bandwidth-tail">
                {labelTail}
                <InfoTip label={more(t("quick.bandwidthLabel"))} text={bandwidthTip} />
              </span>
            </span>
            <strong>
              {limit === null
                ? t("quick.bandwidthValueNoLimit", { value: Math.round(bandwidth.kbps) })
                : t("quick.bandwidthValue", { value: Math.round(bandwidth.kbps), limit })}
            </strong>
          </p>
          {bandwidth.share !== null && limit !== null ? (
            <div
              role="meter"
              aria-labelledby={meterId}
              aria-valuemin={0}
              aria-valuemax={limit}
              aria-valuenow={Math.round(bandwidth.kbps)}
              aria-valuetext={t("quick.bandwidthMeterText", {
                value: Math.round(bandwidth.kbps),
                limit,
                percent: Math.round(bandwidth.share * 100),
              })}
              className="connection-quick__meter"
              data-level={bandwidthLevel(bandwidth.share)}
            >
              <span
                className="connection-quick__meter-fill"
                style={{ width: `${String(Math.min(bandwidth.share, 1) * 100)}%` }}
              />
            </div>
          ) : null}
        </section>
      ) : null}
      <footer className="connection-quick__footer">
        <button type="button" className="connection-quick__link" onClick={onOpenVoiceSettings}>
          {t("quick.voiceSettings")}
        </button>
      </footer>
    </div>
  );
}
