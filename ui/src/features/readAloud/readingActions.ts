/**
 * Skip and Stop all (FR-22.36), from the pill in the chat and the "Stop reading aloud" hotkey.
 * Only the result of the user's own action is announced to screen readers (FR-22.46).
 */
import { announce } from "../../a11y";
import { getApi } from "../../api";
import { i18n } from "../../i18n";

export async function skipReading(): Promise<void> {
  await getApi().readAloudSkip();
  announce(i18n.t("chat:reading.skipped"));
}

export async function stopReadingAloud(): Promise<void> {
  await getApi().readAloudStopAll();
  announce(i18n.t("chat:reading.stopped"));
}
