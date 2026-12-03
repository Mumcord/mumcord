import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { getApi, type RemoteControlNotice } from "../../api";
import { remoteNoticeText } from "./noticeText";
import "./remoteControl.css";

/** Long enough to read the one line; the notice is passive and needs no answer. */
const SHOW_MS = 8000;

/**
 * Passive notices when a remote command opened the microphone or the safety limit ended a
 * remote push-to-talk (FR-23.37, FR-23.38). The engine already collapses repeats and honours
 * the notice switch. A polite status region: no focus, no dialog, no sound.
 */
export function RemoteControlNotices() {
  const { t, i18n } = useTranslation("settings");
  const [notice, setNotice] = useState<{ payload: RemoteControlNotice; seq: number } | null>(null);

  useEffect(
    () =>
      getApi().on("remoteControlNotice", (payload) => {
        setNotice((last) => ({ payload, seq: (last?.seq ?? 0) + 1 }));
      }),
    [],
  );

  useEffect(() => {
    if (notice === null) return;
    const timer = setTimeout(() => {
      setNotice(null);
    }, SHOW_MS);
    return () => {
      clearTimeout(timer);
    };
  }, [notice]);

  return (
    // Always mounted, so screen readers pick up each new text of the live region.
    <div className="remote-notice" role="status" data-testid="remote-control-notice">
      {notice !== null && (
        <p key={notice.seq} className="remote-notice__text">
          {remoteNoticeText(notice.payload, t, i18n.language)}
        </p>
      )}
    </div>
  );
}
