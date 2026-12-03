import { useCallback } from "react";
import { useTranslation } from "react-i18next";
import { getShownServerId } from "../channels/serverStore";
import { useActionKey } from "../hotkeys/defaultHotkeys";
import { useHotkeySettings } from "../hotkeys/hotkeyStore";
import { noticeKey, showToast } from "../notifications/notificationStore";
import { keyLabel } from "../userpanel/usePushToTalk";

/** Which "Read aloud is on" text fits the stop key (section 5.3). */
export type OnNoticeKind = "global" | "focused" | "noKey";

/**
 * A key the user set works everywhere; the default only while the window has the focus
 * (section 5.6), so the notice says so honestly.
 */
export function onNoticeKind(key: string | null, ownKey: boolean): OnNoticeKind {
  if (key === null) return "noKey";
  return ownKey ? "global" : "focused";
}

/**
 * Shows "Read aloud is on. Stop it any time with …" once when the user turns read aloud on,
 * from the card or the quick settings, with the key that is actually assigned.
 */
export function useReadAloudOnNotice(): () => void {
  const { t } = useTranslation("settings");
  const key = useActionKey("stopReading");
  const { hotkeys } = useHotkeySettings();
  const ownKey = hotkeys.some((h) => h.action.kind === "stopReading");
  return useCallback(() => {
    const kind = onNoticeKind(key, ownKey);
    showToast({
      key: noticeKey(-1, "read-aloud-on"),
      serverId: getShownServerId() ?? -1,
      conversation: { kind: "channel", channelId: 0 },
      title: t("readAloud.title"),
      text: t(`readAloud.notice.${kind}`, { key: key === null ? "" : keyLabel(key) }),
      open: () => undefined,
      full: true,
    });
  }, [t, key, ownKey]);
}
