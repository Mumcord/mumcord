/**
 * Toasts of Listen (FR-17.11, FR-17.12, FR-17.16): a refused request, listening that ended
 * without the user's doing, and channels the server did not take back after a connect. They use
 * the app's toast list, which screen readers hear through its live region.
 */
import type { TFunction } from "i18next";
import { EngineError, type MumcordApi, type Unsubscribe } from "../../api";
import { noticeKey, showToast } from "../notifications/notificationStore";

interface ListenToast {
  serverId: number;
  channelId: number;
  /** Separates the kinds of notice, so a new one of the same kind replaces the old. */
  kind: string;
  title: string;
  text: string;
}

function show({ serverId, channelId, kind, title, text }: ListenToast): void {
  showToast({
    key: noticeKey(serverId, `listen:${kind}:${String(channelId)}`),
    serverId,
    conversation: { kind: "channel", channelId },
    title,
    text,
    tone: "error",
    open: () => undefined,
  });
}

/** Explains why listening to `channel` could not be switched on or off. */
export function showListenFailure(
  t: TFunction<"listen">,
  error: unknown,
  target: { serverId: number; channelId: number; channel: string },
): void {
  const code = error instanceof EngineError ? error.code : null;
  const failed = t("toast.failedTitle", { channel: target.channel });
  let title = failed;
  let text: string;
  switch (code) {
    case "permissionDenied":
      text = t("toast.denied");
      break;
    case "listenerLimitReached":
      // The limit is about the server, not this channel: it gets its own title (mockup state 4).
      title = t("toast.limitTitle");
      text = t("toast.limit");
      break;
    case "serverTooOld":
      text = t("toast.tooOld");
      break;
    case "notConnected":
      text = t("toast.notConnected");
      break;
    default:
      console.error("Listening to a channel failed", error);
      text = t("toast.generic");
  }
  show({ serverId: target.serverId, channelId: target.channelId, kind: "failed", title, text });
}

/** Shows the engine's own notices about listening. */
export function bindListenNotices(api: MumcordApi, t: () => TFunction<"listen">): Unsubscribe {
  const unsubscribers = [
    api.on("listenEnded", ({ serverId, channelId, channelName }) => {
      show({
        serverId,
        channelId,
        kind: "ended",
        title: t()("toast.endedTitle", { channel: channelName }),
        text: t()("toast.ended"),
      });
    }),
    api.on("listenRestoreFailed", ({ serverId, count }) => {
      show({
        serverId,
        channelId: 0,
        kind: "restore",
        title: t()("toast.restoreTitle"),
        text: t()("toast.restore", { count }),
      });
    }),
  ];
  return () => {
    for (const unsubscribe of unsubscribers) unsubscribe();
  };
}
