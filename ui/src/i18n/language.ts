import type { Language } from "../api";
import { SUPPORTED_LANGUAGES } from "./resources";

/** Traditional Chinese tags (`zh-Hant`, `zh-TW`, `zh-HK`, `zh-MO`); only Simplified is bundled. */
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
