import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { getApi } from "../../../api";
import { useIsMacos } from "../../../api/useIsMacos";
import { useServers } from "../../channels";
import { useHintPlatform } from "../../watchparty/useHintPlatform";
import { ModalDialog } from "../components/ModalDialog";
import { Switch } from "../components/Switch";
import { echoReferenceView, type EchoReferenceView } from "./echoReferenceLine";
import type { SettingsSectionProps } from "./types";
import { useSystemEchoReferenceStatus } from "./useSystemEchoReferenceStatus";

interface EchoReferenceRowProps {
  checked: boolean;
  view: EchoReferenceView;
  onChange: (checked: boolean) => void;
  /** Opens the system page where the missing permission is granted (macOS). */
  onOpenPermissionSettings?: () => void;
}

/** Remembers that the macOS explanation was shown, so it comes only the first time. */
const EXPLAINED_KEY = "mumcord.echoReferencePermissionExplained";

function explained(): boolean {
  try {
    return localStorage.getItem(EXPLAINED_KEY) === "1";
  } catch {
    return false;
  }
}

function markExplained() {
  try {
    localStorage.setItem(EXPLAINED_KEY, "1");
  } catch (error: unknown) {
    console.error("Remembering the echo reference explanation failed", error);
  }
}

interface PermissionExplanationProps {
  onContinue: () => void;
  onCancel: () => void;
}

/**
 * macOS only, before the system prompt (specs/20, section 5): says what macOS will ask and why.
 * Cancel comes first so it gets the initial focus and leaves the switch off.
 */
export function PermissionExplanation({ onContinue, onCancel }: PermissionExplanationProps) {
  const { t } = useTranslation("settings");
  const { t: tc } = useTranslation("common");
  return (
    <ModalDialog title={t("voice.echoReference")} onClose={onCancel}>
      <p>{t("voice.echoReferencePermissionExplain")}</p>
      <div className="settings-dialog__actions">
        <button type="button" className="settings-button" onClick={onCancel}>
          {tc("cancel")}
        </button>
        <button type="button" className="settings-button" onClick={onContinue}>
          {t("voice.echoReferencePermissionContinue")}
        </button>
      </div>
    </ModalDialog>
  );
}

/**
 * The row itself: the switch with its Beta badge, the always visible hint and the status line.
 * The status line stays in the page while empty, so a screen reader announces every change once.
 */
export function EchoReferenceRow({
  checked,
  view,
  onChange,
  onOpenPermissionSettings,
}: EchoReferenceRowProps) {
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
      {view.line === "permissionNeeded" && onOpenPermissionSettings !== undefined && (
        <button type="button" className="settings-button" onClick={onOpenPermissionSettings}>
          {t("voice.echoReferenceOpenSystemSettings")}
        </button>
      )}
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
  const macos = useIsMacos();
  const [explaining, setExplaining] = useState(false);
  const view = echoReferenceView({
    status,
    enabled: settings.systemEchoReference,
    connected,
    freebsd,
  });
  const turnOn = () => {
    update({ systemEchoReference: true });
    if (macos) {
      // The system prompt appears now, as the direct result of switching on (FR-20.16).
      getApi()
        .systemEchoReferenceRequestPermission()
        .catch((error: unknown) => {
          console.error("Asking for the system audio permission failed", error);
        });
    }
  };
  return (
    <>
      <EchoReferenceRow
        checked={settings.systemEchoReference}
        view={view}
        onChange={(systemEchoReference) => {
          if (!systemEchoReference) update({ systemEchoReference });
          else if (macos && !explained()) setExplaining(true);
          else turnOn();
        }}
        onOpenPermissionSettings={() => {
          getApi()
            .systemEchoReferenceOpenPermissionSettings()
            .catch((error: unknown) => {
              console.error("Opening the system audio permission settings failed", error);
            });
        }}
      />
      {explaining && (
        <PermissionExplanation
          onContinue={() => {
            setExplaining(false);
            markExplained();
            turnOn();
          }}
          onCancel={() => {
            setExplaining(false);
          }}
        />
      )}
    </>
  );
}
