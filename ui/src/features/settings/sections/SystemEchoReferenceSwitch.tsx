import { useId } from "react";
import { useTranslation } from "react-i18next";
import { useServers } from "../../channels";
import { useHintPlatform } from "../../watchparty/useHintPlatform";
import { Switch } from "../components/Switch";
import { echoReferenceView, type EchoReferenceView } from "./echoReferenceLine";
import type { SettingsSectionProps } from "./types";
import { useSystemEchoReferenceStatus } from "./useSystemEchoReferenceStatus";

interface EchoReferenceRowProps {
  checked: boolean;
  view: EchoReferenceView;
  onChange: (checked: boolean) => void;
}

/**
 * The row itself: the switch with its Beta badge, the always visible hint and the status line.
 * The status line stays in the page while empty, so a screen reader announces every change once.
 */
export function EchoReferenceRow({ checked, view, onChange }: EchoReferenceRowProps) {
  const { t } = useTranslation("settings");
  const id = useId();
  const hintId = `${id}-hint`;
  const statusId = `${id}-status`;
  return (
    <div className="settings-suboption" data-testid="echo-reference">
      <Switch
        label={t("voice.echoReference")}
        badge={t("voice.noiseChoiceBeta")}
        checked={checked}
        disabled={view.disabled}
        describedBy={`${hintId} ${statusId}`}
        onChange={onChange}
      />
      <p id={hintId} className="settings-hint">
        {t("voice.echoReferenceHint")}
      </p>
      <p
        id={statusId}
        role="status"
        aria-live="polite"
        className="settings-hint echo-reference-status"
        data-testid="echo-reference-status"
        data-line={view.line ?? undefined}
      >
        {view.line !== null && t(`voice.echoReferenceStatus.${view.line}`)}
      </p>
    </div>
  );
}

/**
 * "Also remove other apps' sound" (specs/20, section 5), the sub-option of echo cancellation.
 * Always shown: where it cannot work, the line below says why and what to do instead.
 */
export function SystemEchoReferenceSwitch({ settings, update }: SettingsSectionProps) {
  const status = useSystemEchoReferenceStatus(settings);
  const servers = useServers();
  const connected = [...servers.values()].some((server) => server.connected);
  const freebsd = useHintPlatform()?.kind === "freebsd";
  const view = echoReferenceView({
    status,
    enabled: settings.systemEchoReference,
    connected,
    freebsd,
  });
  return (
    <EchoReferenceRow
      checked={settings.systemEchoReference}
      view={view}
      onChange={(systemEchoReference) => {
        update({ systemEchoReference });
      }}
    />
  );
}
