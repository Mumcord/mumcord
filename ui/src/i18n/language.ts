import type { Language } from "../api";
import { SUPPORTED_LANGUAGES } from "./resources";

/** Traditional Chinese by region subtag. Each region names its own bundled variant. */
const TRADITIONAL_CHINESE_REGIONS: Readonly<Record<string, Language>> = {
  tw: "zh-TW",
};

/** Traditional Chinese regions without a bundled variant yet; they skip Simplified too. */
const OTHER_TRADITIONAL_REGIONS = ["hk", "mo"];

/**
 * The bundled Chinese for a tag's subtags: `Hans` means Simplified, a Traditional region picks its
 * own variant, and a bare `Hant` script reads Taiwanese Traditional. `null` for a Traditional
 * Chinese tag without a bundled variant, so the next preference wins: a Traditional Chinese reader
 * is better served by it than by Simplified.
 */
function chineseVariant(subtags: readonly string[]): Language | null {
  if (subtags.includes("hans")) return "zh";
  for (const subtag of subtags) {
    const variant = TRADITIONAL_CHINESE_REGIONS[subtag];
    if (variant) return variant;
  }
  if (subtags.some((subtag) => OTHER_TRADITIONAL_REGIONS.includes(subtag))) return null;
  if (subtags.includes("hant")) return "zh-TW";
  return "zh";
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

/** OS languages served by a bundled sibling: generic Norwegian (`no`) and Nynorsk (`nn`) readers
 * get the Norwegian Bokmål translation rather than English. */
const ALIASES: Readonly<Record<string, Language>> = { no: "nb", nn: "nb" };

/** First supported OS language by preference order (`de-AT` → `de`), else English. Klingon is
 * only ever an explicit choice in the settings, never taken from the OS. */
export function detectOsLanguage(osLanguages: readonly string[]): Language {
  for (const tag of osLanguages) {
    const [base, ...subtags] = tag.toLowerCase().split(/[-_]/);
    if (base === "zh") {
      const variant = chineseVariant(subtags);
      if (variant) return variant;
      continue;
    }
    if (base === "zh" && isHongKongChinese(subtags)) return "zh-HK";
    // A Traditional Chinese reader is better served by their next preference than by Simplified.
    if (base === "zh" && isTraditionalChinese(subtags)) continue;
    if (base === "tlh") continue;
    const wanted = base === undefined ? base : (ALIASES[base] ?? base);
    const supported = SUPPORTED_LANGUAGES.find((lang) => lang === wanted);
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
