import type { TFunction } from "i18next";
import { useEffect, useState } from "react";
import { getApi, type RecordingFormat, type RecordingStartFailure } from "../../api";

/** `HH:MM:SS` for the strip and the saved message. */
export function formatElapsed(ms: number): string {
  const total = Math.floor(ms / 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(Math.floor(total / 3600))}:${pad(Math.floor(total / 60) % 60)}:${pad(total % 60)}`;
}

/** Bytes as MB (or KB below 1 MB) for the saved message. */
export function formatBytes(bytes: number): string {
  if (bytes < 1024 * 1024) return `${String(Math.max(1, Math.round(bytes / 1024)))} KB`;
  return `${String(Math.round(bytes / (1024 * 1024)))} MB`;
}

/** About how many MB one hour of one file takes (FR-26.17, FR-26.18): Opus at 64 kbit/s, WAV
 * as 48 kHz mono 16-bit. */
export function sizePerHourMb(format: RecordingFormat): number {
  return format === "opus" ? 30 : 350;
}

/** Why a start was refused, as the user reads it. */
export function failureText(t: TFunction<"recording">, f: RecordingStartFailure): string {
  switch (f.kind) {
    case "notAllowed":
      return t("notAllowed");
    case "lowSpace":
      return t("lowSpace");
    case "folder":
      return t("folderError", { reason: f.reason });
    case "notInVoice":
      return t("notInVoice");
    case "alreadyRecording":
      return t("alreadyRecording");
  }
}

/** The key of the "Start / stop recording" hotkey, or `null` while none is set. */
export function useRecordingHotkey(): string | null {
  const [key, setKey] = useState<string | null>(null);
  useEffect(() => {
    let active = true;
    void getApi()
      .settingsGet()
      .then((s) => {
        if (active) setKey(s.hotkeys.find((h) => h.action.kind === "toggleRecording")?.key ?? null);
      });
    return () => {
      active = false;
    };
  }, []);
  return key;
}
