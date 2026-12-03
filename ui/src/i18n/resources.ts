import type { Language } from "../api";

/** The 24 official EU languages (FR-1.36) plus Simplified Chinese, Hindi, Turkish and Klingon, as stored in the
/** The 24 official EU languages (FR-1.36) plus Simplified Chinese, Hindi, Norwegian Bokmål and
 * Klingon, as stored in the
/** The 24 official EU languages (FR-1.36) plus Simplified Chinese, Hindi, Icelandic and Klingon, as stored in the
/** The 24 official EU languages (FR-1.36) plus Simplified Chinese, Hindi, Serbian and Klingon, as stored in the
/** The 24 official EU languages (FR-1.36) plus Bosnian, Simplified Chinese, Hindi and Klingon, as stored in the
/** The 24 official EU languages (FR-1.36) plus Simplified Chinese, Hindi, Japanese and Klingon, as stored in the
/** The 24 official EU languages (FR-1.36) plus Simplified Chinese, Hindi, Korean and Klingon, as stored in the
 * settings: ISO 639-1 codes, or ISO 639-2/3 where a language has none (Klingon `tlh`). */
/** The 24 official EU languages (FR-1.36) plus Simplified Chinese, Hindi, Ukrainian and Klingon,
 * as stored in the settings: ISO 639-1 codes, or ISO 639-2/3 where a language has none (Klingon `tlh`). */
/** The 24 official EU languages (FR-1.36) plus Simplified Chinese, Traditional Chinese (Taiwan),
 * Hindi and Klingon, as stored in the settings: ISO 639-1 codes, or ISO 639-2/3 where a language
 * has none (Klingon `tlh`), with a region where one language has several written standards
 * (`zh-TW`). The code is also the name of the language's folder under `locales/`. */
/** The 24 official EU languages (FR-1.36) plus Simplified Chinese, Traditional Chinese (Hong Kong),
 * Hindi and Klingon, as stored in the settings: ISO 639-1 codes, or ISO 639-2/3 where a language
 * has none (Klingon `tlh`), with a region where the language needs one (`zh-HK`). */
export const SUPPORTED_LANGUAGES = [
  "bg",
  "bs",
  "cs",
  "da",
  "de",
  "el",
  "en",
  "es",
  "et",
  "fi",
  "fr",
  "ga",
  "hi",
  "hr",
  "hu",
  "is",
  "it",
  "ja",
  "ko",
  "lt",
  "lv",
  "mt",
  "nb",
  "nl",
  "pl",
  "pt",
  "ro",
  "sk",
  "sl",
  "sr",
  "sv",
  "tlh",
  "tr",
  "uk",
  "zh",
  "zh-TW",
  "zh-HK",
] as const satisfies readonly Language[];

/** Each language's name in that language, so everyone finds theirs in the picker. */
export const ENDONYMS: Record<Language, string> = {
  bg: "Български",
  bs: "Bosanski",
  cs: "Čeština",
  da: "Dansk",
  de: "Deutsch",
  el: "Ελληνικά",
  en: "English",
  es: "Español",
  et: "Eesti",
  fi: "Suomi",
  fr: "Français",
  ga: "Gaeilge",
  hi: "हिन्दी",
  hr: "Hrvatski",
  hu: "Magyar",
  is: "Íslenska",
  it: "Italiano",
  ja: "日本語",
  ko: "한국어",
  lt: "Lietuvių",
  lv: "Latviešu",
  mt: "Malti",
  nb: "Norsk bokmål",
  nl: "Nederlands",
  pl: "Polski",
  pt: "Português",
  ro: "Română",
  sk: "Slovenčina",
  sl: "Slovenščina",
  sr: "Српски",
  sv: "Svenska",
  tlh: "tlhIngan Hol",
  tr: "Türkçe",
  uk: "Українська",
  zh: "简体中文",
  "zh-TW": "繁體中文（台灣）",
  "zh-HK": "繁體中文（香港）",
};

/** Each language's English name, so the picker also finds "German" for Deutsch. */
export const ENGLISH_NAMES: Record<Language, string> = {
  bg: "Bulgarian",
  bs: "Bosnian",
  cs: "Czech",
  da: "Danish",
  de: "German",
  el: "Greek",
  en: "English",
  es: "Spanish",
  et: "Estonian",
  fi: "Finnish",
  fr: "French",
  ga: "Irish",
  hi: "Hindi",
  hr: "Croatian",
  hu: "Hungarian",
  is: "Icelandic",
  it: "Italian",
  ja: "Japanese",
  ko: "Korean",
  lt: "Lithuanian",
  lv: "Latvian",
  mt: "Maltese",
  nb: "Norwegian Bokmål",
  nl: "Dutch",
  pl: "Polish",
  pt: "Portuguese",
  ro: "Romanian",
  sk: "Slovak",
  sl: "Slovenian",
  sr: "Serbian",
  sv: "Swedish",
  tlh: "Klingon",
  tr: "Turkish",
  uk: "Ukrainian",
  zh: "Chinese (Simplified)",
  "zh-TW": "Chinese (Traditional, Taiwan)",
  "zh-HK": "Chinese (Traditional, Hong Kong)",
};

/**
 * The locale whose CLDR plural rules a language follows. Intl.PluralRules has no Klingon data and
 * would silently use the runtime's default locale instead, so Klingon borrows Chinese's rules:
 * every count is `other`, matching Klingon, where a noun takes no plural suffix after a number.
 */
export function pluralRulesLocale(language: string): string {
  return language === "tlh" ? "zh" : language;
}

export type TranslationTree = { [key: string]: string | TranslationTree };
export type Bundles = Record<string, TranslationTree>;

// Every `locales/<language>/<namespace>.json` is picked up automatically, so feature tasks only
// add files. English is bundled into the start-up code because it is the fallback for missing
// keys; the other languages are separate chunks fetched on demand, so neither the main window
// nor the in-game overlay parses two megabytes of translations it never shows.
const englishFiles = import.meta.glob<TranslationTree>("../locales/en/*.json", {
  eager: true,
  import: "default",
});
const otherFiles = import.meta.glob<TranslationTree>(
  ["../locales/*/*.json", "!../locales/en/*.json"],
  { import: "default" },
);

function parsePath(path: string): { language: Language; namespace: string } {
  // Folders are the stored codes, region included (`locales/zh-HK/`).
  const match = /\/locales\/([\w-]+)\/([\w-]+)\.json$/.exec(path);
  const language = SUPPORTED_LANGUAGES.find((lang) => lang === match?.[1]);
  const namespace = match?.[2];
  if (!language || !namespace) throw new Error(`Unexpected translation file ${path}`);
  return { language, namespace };
}

export const english: Bundles = Object.fromEntries(
  Object.entries(englishFiles).map(([path, tree]) => [parsePath(path).namespace, tree]),
);
export const namespaces = Object.keys(english);

/** All namespaces of one language; a language without files yields none (English fills in). */
export async function loadBundles(language: Language): Promise<Bundles> {
  if (language === "en") return english;
  const entries = Object.entries(otherFiles).filter(
    ([path]) => parsePath(path).language === language,
  );
  return Object.fromEntries(
    await Promise.all(
      entries.map(async ([path, load]) => [parsePath(path).namespace, await load()] as const),
    ),
  );
}
