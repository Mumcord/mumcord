/**
 * Apps-menu entry **Start recording…** / **Stop recording** (spec 26, issue #1108). Idle, its second
 * line is the mode hint or, when recording is not possible, the reason (FR-26.4); while recording
 * it shows "REC" with the running time and stops at once (FR-26.34).
 */
import { useTranslation } from "react-i18next";
import { useServerStateOf, useVoiceServerId } from "../channels";
import { toggleRecording } from "./recordingActions";
import { formatElapsed } from "./recordingFormat";
import { useRecording } from "./recordingStore";
import "./recording.css";

export function RecordingMenuItem({
  serverId,
  onChosen,
}: {
  /** The shown server; only its call is recorded when it is also the voice server. */
  serverId: number;
  /** Closes the menu and focuses its trigger; called before the entry acts. */
  onChosen: () => void;
}) {
  const { t } = useTranslation("recording");
  const { status } = useRecording();
  const voice = useVoiceServerId();
  const forbidden = useServerStateOf(voice).info?.recordingAllowed === false;
  const reason =
    status !== null
      ? null
      : voice !== serverId
        ? t("notInVoice")
        : forbidden
          ? t("notAllowed")
          : null;
  const hint =
    status !== null
      ? `${t("rec")} ${formatElapsed(status.elapsedMs ?? 0)}`
      : (reason ?? t("menu.startHint"));
  return (
    <button
      type="button"
      role="menuitem"
      tabIndex={-1}
      className="server-menu__item chat-apps__item recording-menu-item"
      data-recording={status !== null ? "" : undefined}
      aria-disabled={reason !== null || undefined}
      onClick={() => {
        if (reason !== null) return;
        onChosen();
        void toggleRecording("menu");
      }}
    >
      <span className="chat-apps__builtin">
        <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true" focusable="false">
          <circle cx="12" cy="12" r="8" fill="none" stroke="currentColor" strokeWidth="2" />
          <circle cx="12" cy="12" r="3.5" fill="currentColor" />
        </svg>
      </span>
      <span className="chat-apps__text">
        {status !== null ? t("menu.stop") : t("menu.start")}
        <span className="chat-apps__reason">{hint}</span>
      </span>
    </button>
  );
}
