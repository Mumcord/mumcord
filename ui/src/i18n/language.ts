import type { Language } from "../api";
import { SUPPORTED_LANGUAGES } from "./resources";

/** Hong Kong and Macau Chinese (`zh-HK`, `zh-MO`, `zh-Hant-HK`, `zh-Hant-MO`), not `zh-Hans-HK`. */
function isHongKongChinese(subtags: readonly string[]): boolean {
  if (subtags.includes("hans")) return false;
  return subtags.some((subtag) => ["hk", "mo"].includes(subtag));
}

/** Traditional Chinese tags (`zh-Hant`, `zh-TW`, `zh-HK`, `zh-MO`). */
function isTraditionalChinese(subtags: readonly string[]): boolean {
  if (subtags.includes("hans")) return false;
  return subtags.some((subtag) => ["hant", "tw", "hk", "mo"].includes(subtag));
}

/** First supported OS language by preference order (`de-AT` → `de`), else English. Klingon is
 * only ever an explicit choice in the settings, never taken from the OS. */
export function detectOsLanguage(osLanguages: readonly string[]): Language {
  for (const tag of osLanguages) {
    const [base, ...subtags] = tag.toLowerCase().split(/[-_]/);
    if (base === "zh" && isHongKongChinese(subtags)) return "zh-HK";
    // A Traditional Chinese reader is better served by their next preference than by Simplified.
    if (base === "zh" && isTraditionalChinese(subtags)) continue;
    if (base === "tlh") continue;
    const supported = SUPPORTED_LANGUAGES.find((lang) => lang === base);
    if (supported) return supported;
  }
  return "en";
}

/** The `language` setting wins; `null` follows the OS. */
export function resolveLanguage(
  setting: Language | null,
  osLanguages: readonly string[],
): Language {
  return setting ?? detectOsLanguage(osLanguages);
}

export function osLanguages(): readonly string[] {
  return navigator.languages.length > 0 ? navigator.languages : [navigator.language];
}
