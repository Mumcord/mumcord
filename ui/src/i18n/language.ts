import type { Language } from "../api";
import { SUPPORTED_LANGUAGES } from "./resources";

/** Traditional Chinese by region subtag: Hong Kong and Macau read the Hong Kong variant. */
const TRADITIONAL_CHINESE_REGIONS: Readonly<Record<string, Language>> = {
  hk: "zh-HK",
  mo: "zh-HK",
  tw: "zh-TW",
};

/**
 * The bundled Chinese for a tag's subtags: `Hans` means Simplified (also `zh-Hans-HK`), a
 * Traditional region picks its own variant (`zh-TW`, `zh-Hant-HK`), and a bare `Hant` script reads
 * Taiwanese Traditional. Anything else (`zh`, `zh-CN`, `zh-SG`) is Simplified.
 */
function chineseVariant(subtags: readonly string[]): Language {
  if (subtags.includes("hans")) return "zh";
  for (const subtag of subtags) {
    const variant = TRADITIONAL_CHINESE_REGIONS[subtag];
    if (variant) return variant;
  }
  return subtags.includes("hant") ? "zh-TW" : "zh";
}

/** OS languages served by a bundled sibling: generic Norwegian (`no`) and Nynorsk (`nn`) readers
 * get the Norwegian Bokmål translation rather than English. */
const ALIASES: Readonly<Record<string, Language>> = { no: "nb", nn: "nb" };

/** First supported OS language by preference order (`de-AT` → `de`, `sr-Latn` → `sr`), else
 * English. Klingon is only ever an explicit choice in the settings, never taken from the OS. */
export function detectOsLanguage(osLanguages: readonly string[]): Language {
  for (const tag of osLanguages) {
    const [base, ...subtags] = tag.toLowerCase().split(/[-_]/);
    if (base === "zh") return chineseVariant(subtags);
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
