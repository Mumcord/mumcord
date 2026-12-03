import type { TFunction } from "i18next";

/**
 * A remote push-to-talk limit as words: under a minute in seconds ("1.5 seconds",
 * "30 seconds"), otherwise in minutes ("1 minute", "2.5 minutes"), with at most one decimal in
 * the app language.
 */
export function formatRemoteDuration(t: TFunction<"settings">, ms: number, locale: string): string {
  const seconds = ms / 1000;
  const [unit, count] =
    seconds < 60 ? (["seconds", seconds] as const) : (["minutes", seconds / 60] as const);
  const rounded = Math.round(count * 10) / 10;
  const value = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 }).format(rounded);
  return t(`remoteControl.${unit}`, { count: rounded, value });
}
