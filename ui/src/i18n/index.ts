import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import type { Language } from "../api";
import { osLanguages, resolveLanguage } from "./language";
import { english, loadBundles, namespaces, pluralRulesLocale } from "./resources";

export { detectOsLanguage, resolveLanguage, osLanguages } from "./language";
export { ENDONYMS, SUPPORTED_LANGUAGES } from "./resources";

// Plurals: i18next picks the suffix with Intl.PluralRules for the active language, so translators
// add one key per CLDR plural category of their language: `_one` and `_other` everywhere (in
// Hindi `_one` also covers 0), plus
// `_few` (cs, ga, hr, lt, mt, pl, ro, sk, sl, uk), `_two` (ga, mt, sl), `_many` (cs, es, fr, ga,
// it, lt, mt, pl, pt, sk, uk) and `_zero` (lv); Chinese (zh) and Klingon (tlh) have only `_other`.
// Hindi `_one` also covers 0; in Icelandic it covers 1, 21, 31 … but not 11), plus
// `_few` (cs, ga, hr, lt, mt, pl, ro, sk, sl), `_two` (ga, mt, sl), `_many` (cs, es, fr, ga,
// `_few` (cs, ga, hr, lt, mt, pl, ro, sk, sl, sr), `_two` (ga, mt, sl), `_many` (cs, es, fr, ga,
// `_few` (bs, cs, ga, hr, lt, mt, pl, ro, sk, sl), `_two` (ga, mt, sl), `_many` (cs, es, fr, ga,
// it, lt, mt, pl, pt, sk) and `_zero` (lv); Chinese (zh) and Klingon (tlh) have only `_other`.
// it, lt, mt, pl, pt, sk) and `_zero` (lv); Chinese (zh), Japanese (ja) and Klingon (tlh) have only `_other`.
// it, lt, mt, pl, pt, sk) and `_zero` (lv); Chinese (zh), Korean (ko) and Klingon (tlh)
// have only `_other`.
// it, lt, mt, pl, pt, sk) and `_zero` (lv); Chinese (zh, zh-TW) and Klingon (tlh) have only `_other`.
// it, lt, mt, pl, pt, sk) and `_zero` (lv); Chinese (zh, zh-HK) and Klingon (tlh) have only `_other`.
// i18n.test.ts names exactly which forms are missing.
//
// Starts in English synchronously so the module is usable at import time; the entry points wait
// for `initialLanguage` before their first render, so nobody sees English flash by.
void i18n.use(initReactI18next).init({
  resources: { en: english },
  ns: namespaces,
  defaultNS: "common",
  lng: "en",
  fallbackLng: "en",
  // Every bundled language has its own complete folder, so a missing key falls back straight to
  // English: Traditional Chinese (`zh-TW`) must never show Simplified (`zh`) text in between.
  load: "currentOnly",
  interpolation: { escapeValue: false },
  initAsync: false,
  returnNull: false,
});
document.documentElement.lang = i18n.language;

// i18next asks Intl.PluralRules for the language's rules, which has no data for Klingon and would
// fall back to the runtime's default locale, so the forms would differ per machine. Routing the
// lookup through pluralRulesLocale makes them fixed. The resolver is typed `any` by i18next.
const pluralResolver = i18n.services.pluralResolver as {
  getRule: (code: string, options?: object) => Intl.PluralRules | undefined;
};
const getRule = pluralResolver.getRule.bind(pluralResolver);
pluralResolver.getRule = (code, options) => getRule(pluralRulesLocale(code), options);

let requested: Language = "en";

/**
 * Switches the UI language at runtime, fetching its translations first, and keeps <html lang> in
 * sync for screen readers. When the user picks again while a download is in flight, only the
 * latest choice is applied.
 */
export async function applyLanguage(language: Language): Promise<void> {
  requested = language;
  if (!i18n.hasResourceBundle(language, "common")) {
    const bundles = await loadBundles(language);
    for (const [namespace, tree] of Object.entries(bundles)) {
      i18n.addResourceBundle(language, namespace, tree, true, true);
    }
  }
  if (requested !== language) return;
  if (i18n.language !== language) await i18n.changeLanguage(language);
  document.documentElement.lang = language;
}

/** The OS language, loaded; never rejects so the app still renders (in English) on failure. */
export const initialLanguage: Promise<void> = applyLanguage(
  resolveLanguage(null, osLanguages()),
).catch((error: unknown) => {
  console.error("Loading the UI language failed", error);
});

export { i18n };
