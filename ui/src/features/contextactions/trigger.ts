/**
 * Sends a click on a server's menu entry (FR-24.14) and says what became of it in a short toast
 * (FR-24.16 – FR-24.18). The backend checks the entry and the target and sends only the entry's
 * identifier and the one target; the script's real answer, if any, arrives as a chat message.
 */
import type { TFunction } from "i18next";
import { getApi, toEngineError, type ContextActionTarget } from "../../api";
import { noticeKey, showToast } from "../notifications/notificationStore";

export interface TriggerTexts {
  t: TFunction<"contextActions">;
  tConnection: TFunction<"connection">;
  /** The user's own name for the server, the toast's title. */
  serverName: string;
}

export async function triggerContextAction(
  serverId: number,
  key: number,
  target: ContextActionTarget,
  { t, tConnection, serverName }: TriggerTexts,
): Promise<void> {
  const toast = (text: string, error: boolean) => {
    showToast({
      // One toast per server: repeated clicks update it instead of stacking up.
      key: noticeKey(serverId, "context-action"),
      serverId,
      conversation: {
        kind: "channel",
        channelId: target.kind === "channel" ? target.channelId : 0,
      },
      title: serverName,
      text,
      tone: error ? "error" : undefined,
      open: () => undefined,
    });
  };
  try {
    const result = await getApi().triggerContextAction(serverId, key, target);
    switch (result) {
      case "sent":
        toast(t("sent"), false);
        break;
      case "tooFast":
        toast(t("tooFast"), true);
        break;
      case "gone":
        toast(t("gone"), true);
        break;
      case "notConnected":
        toast(tConnection("notConnected"), true);
        break;
    }
  } catch (cause) {
    console.error("Sending a server action failed", toEngineError(cause).code);
    toast(tConnection("notConnected"), true);
  }
}
