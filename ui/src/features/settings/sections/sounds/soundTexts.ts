import type { TFunction } from "i18next";
import type { PackInfo, PackProblem, SoundProblem, SoundTheme } from "../../../../api";
import { eventOfSound, SOUND_COUNT } from "./soundSources";

export const SOUND_THEMES: readonly SoundTheme[] = ["rich", "classic"];
export const THEME_LABELS: Record<SoundTheme, string> = {
  classic: "sounds.themeClassic",
  rich: "sounds.themeRich",
};

/** The second line of a pack card. */
export function packMeta(pack: PackInfo, t: TFunction<"settings">): string {
  if (!pack.builtIn) {
    return t("sounds.metaImported", { count: pack.sounds.length, total: SOUND_COUNT });
  }
  if (pack.id === "retro-arcade") return t("sounds.metaRetroArcade");
  if (pack.id === "calm") return t("sounds.metaCalm");
  if (pack.id === "lo-fi") return t("sounds.metaLoFi");
  return t("sounds.builtIn");
}

/** Sounds of events with two sounds (joins and leaves, …) get their own name. */
const OWN_NAMES = new Set([
  "user_joined",
  "user_left",
  "server_joined",
  "server_left",
  "mute",
  "unmute",
  "deafen",
  "undeafen",
]);

/** The name of a pack sound in plain words: its own one, else its event's. */
export function soundLabel(name: string, t: TFunction<"settings">): string {
  if (OWN_NAMES.has(name)) return t(`sounds.soundName.${name}`);
  const event = eventOfSound(name);
  return event === null ? name : t(`events.label.${event}`);
}

/** Seconds with one decimal, as "0.6 s". */
export function seconds(ms: number, t: TFunction<"settings">): string {
  return t("sounds.seconds", { value: (ms / 1000).toFixed(1) });
}

/** A file size as "86 KB" or "1.4 MB". */
export function fileSize(bytes: number, t: TFunction<"settings">): string {
  return bytes >= 1_000_000
    ? t("sounds.megabytes", { value: (bytes / 1_000_000).toFixed(1) })
    : t("sounds.kilobytes", { value: Math.max(1, Math.round(bytes / 1000)) });
}

/** The badge of a sound that was left out of a pack. */
export function rejectedBadge(problem: SoundProblem, t: TFunction<"settings">): string {
  switch (problem.kind) {
    case "tooLong":
      return t("sounds.badge.tooLong", { length: seconds(problem.ms, t) });
    case "tooLarge":
      return t("sounds.badge.tooLarge");
    case "unsupported":
      return t("sounds.badge.unsupported");
    case "unreadable":
      return t("sounds.badge.unreadable");
  }
}

/** One plain-language sentence per reason a pack was refused. */
export function packProblemText(problem: PackProblem, t: TFunction<"settings">): string {
  switch (problem.kind) {
    case "badEntry":
    case "unsupported":
    case "unreadable":
      return t(`sounds.problem.${problem.kind}`, { file: problem.file });
    case "manifestField":
      return t("sounds.problem.manifestField", {
        field: t(`sounds.manifestField.${problem.field}`),
      });
    case "newerFormat":
      return t("sounds.problem.newerFormat");
    case "duplicate":
      return t("sounds.problem.duplicate", { sound: soundLabel(problem.sound, t) });
    default:
      return t(`sounds.problem.${problem.kind}`);
  }
}

/** Why a picked file cannot be used, in plain words with what to do. */
export function customProblemText(problem: SoundProblem, t: TFunction<"settings">): string {
  switch (problem.kind) {
    case "tooLong":
      return t("sounds.customProblem.tooLong", { seconds: (problem.ms / 1000).toFixed(1) });
    case "tooLarge":
      return t("sounds.customProblem.tooLarge", { size: fileSize(problem.bytes, t) });
    case "unsupported":
      return t("sounds.customProblem.unsupported");
    case "unreadable":
      return t("sounds.customProblem.unreadable");
  }
}
