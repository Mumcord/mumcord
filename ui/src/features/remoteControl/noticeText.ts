import type { TFunction } from "i18next";
import type { RemoteControlNotice } from "../../api";
import { formatRemoteDuration } from "./duration";

/** The notice in words, the limit as "2 minutes" and the like. */
export function remoteNoticeText(
  notice: RemoteControlNotice,
  t: TFunction<"settings">,
  locale: string,
): string {
  switch (notice.kind) {
    case "unmuted":
      return t("remoteControl.noticeUnmuted");
    case "undeafened":
      return t("remoteControl.noticeUndeafened");
    case "talkLimit":
      return t("remoteControl.noticeTalkLimit", {
        duration: formatRemoteDuration(t, notice.limitMs ?? 0, locale),
      });
  }
}
