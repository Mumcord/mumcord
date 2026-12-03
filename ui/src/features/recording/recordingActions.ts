import { announce } from "../../a11y";
import {
  getApi,
  type RecordingFormat,
  type RecordingMode,
  type RecordingStartFailure,
} from "../../api";
import { i18n } from "../../i18n";
import { getRecording, setPrompt, setStarted } from "./recordingStore";

/** Where a start or stop came from: the hotkey never opens the start dialog (FR-26.32). */
export type RecordingSource = "button" | "menu" | "hotkey";

/**
 * Starts or stops a recording (FR-26.32 to FR-26.34). The first start on this computer shows the
 * consent notice instead (FR-26.33); with "Ask before each recording" the button and the menu
 * open the start dialog; the hotkey starts with the saved defaults.
 */
export async function toggleRecording(source: RecordingSource): Promise<void> {
  const api = getApi();
  if (getRecording().status !== null) {
    await stopRecording();
    return;
  }
  const settings = await api.settingsGet();
  const direct = source === "hotkey" || !settings.recordingAskBeforeStart;
  if (!settings.recordingNoticeConfirmed) {
    setPrompt({ kind: "notice", then: direct ? "start" : "dialog" });
    return;
  }
  if (direct) {
    const failure = await startRecording(settings.recordingMode, settings.recordingFormat);
    if (failure) setPrompt({ kind: "failed", failure });
    return;
  }
  setPrompt({ kind: "dialog" });
}

/** "I understand": the notice never shows again; then the dialog opens or the start runs. */
export async function confirmNotice(then: "dialog" | "start"): Promise<void> {
  const api = getApi();
  const settings = await api.settingsGet();
  const saved = await api.settingsUpdate({ ...settings, recordingNoticeConfirmed: true });
  if (then === "dialog") {
    setPrompt({ kind: "dialog" });
    return;
  }
  setPrompt({ kind: "none" });
  const failure = await startRecording(saved.recordingMode, saved.recordingFormat);
  if (failure) setPrompt({ kind: "failed", failure });
}

/** Starts with `mode` and `format`; returns why it could not start, or `null`. */
export async function startRecording(
  mode: RecordingMode,
  format: RecordingFormat,
): Promise<RecordingStartFailure | null> {
  const result = await getApi().recordingStart(mode, format);
  if ("Err" in result) return result.Err;
  setStarted();
  announce(i18n.t("announce.started", { ns: "recording" }));
  return null;
}

export async function stopRecording(): Promise<void> {
  await getApi().recordingStop();
}
