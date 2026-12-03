/**
 * "Show message" (spec 21 FR-21.20): a message hidden because someone else's history reported it
 * deleted comes back with its text. The viewer received it first-hand, so nothing new is shown;
 * the author's Mumcord can still confirm the deletion later.
 */
import type { TFunction } from "i18next";
import { announce } from "../../a11y";
import { getApi } from "../../api";
import { shownServerId } from "../channels/serverStore";
import { applyMessageChange } from "./chatStore";
import { describeChangeError } from "./errors";

export function showReportedMessage(messageId: string, t: TFunction<"chat">): void {
  const serverId = shownServerId();
  getApi()
    .messageShowReported(serverId, messageId)
    .then(
      (change) => {
        applyMessageChange(serverId, change);
        announce(t("delete.shown"));
      },
      (error: unknown) => {
        announce(describeChangeError(t, error, t("delete.showFailed")), "assertive");
      },
    );
}
