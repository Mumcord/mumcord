/**
 * The bundled emoji set of spec 27 (FR-27.1 … FR-27.6): the list and English names load with the
 * chat; the names of another language load on first use; pictures load only when drawn.
 */
import { useSyncExternalStore } from "react";
import list from "../../../../assets/emoji/emoji.json";
import english from "../../../../assets/emoji/names/en.json";

export type CategoryId =
  | "smileys"
  | "people"
  | "animals"
  | "food"
  | "activities"
  | "travel"
  | "objects"
  | "symbols"
  | "flags";

export interface Emoji {
  /** Fully-qualified sequence without skin tone. */
  readonly seq: string;
  readonly category: CategoryId;
  /** Position in Unicode order. */
  readonly order: number;
  readonly shortcode: string;
  /** Five tone variants (light → dark), or none. */
  readonly tones: readonly string[] | null;
}

/** 0 = no tone (yellow), 1 … 5 = the Fitzpatrick tones. */
export type SkinTone = 0 | 1 | 2 | 3 | 4 | 5;

type Row = [string, number, string, string[]?];
// The shape scripts/build-emoji-data.mjs writes; JSON imports type arrays too loosely.
const data = list as unknown as {
  versions: Record<string, string>;
  categories: CategoryId[];
  emoji: Row[];
};

export const EMOJI_VERSIONS = data.versions;
export const CATEGORIES: readonly CategoryId[] = data.categories;
export const EMOJI: readonly Emoji[] = data.emoji.map(([seq, cat, shortcode, tones], order) => ({
  seq,
  category: data.categories[cat] ?? "symbols",
  order,
  shortcode,
  tones: tones ?? null,
}));

const strip = (s: string) => s.replace(/️/g, "");

/** Every bundled sequence (bases and tone variants, without U+FE0F) → its base and tone. */
const BY_KEY = new Map<string, { emoji: Emoji; tone: SkinTone }>();
const BY_CODE = new Map<string, Emoji>();
for (const emoji of EMOJI) {
  BY_KEY.set(strip(emoji.seq), { emoji, tone: 0 });
  emoji.tones?.forEach((seq, i) => BY_KEY.set(strip(seq), { emoji, tone: (i + 1) as SkinTone }));
  BY_CODE.set(emoji.shortcode, emoji);
}

/** The bundled entry of one emoji grapheme, with or without U+FE0F, or `null`. */
export function lookup(grapheme: string): { emoji: Emoji; tone: SkinTone } | null {
  return BY_KEY.get(strip(grapheme)) ?? null;
}

export function byShortcode(code: string): Emoji | null {
  return BY_CODE.get(code) ?? null;
}

/** The emoji with the person's tone applied, where it supports one (FR-27.11). */
export function withTone(emoji: Emoji, tone: SkinTone): string {
  return (tone > 0 && emoji.tones?.[tone - 1]) || emoji.seq;
}

/** The fully-qualified form of one bundled emoji (FR-27.27: ❤ and ❤️ are the same), or `null`. */
export function normalizeEmoji(text: string): string | null {
  const hit = lookup(text);
  return hit ? withTone(hit.emoji, hit.tone) : null;
}

/** Path of the app's own picture of a bundled emoji: never a remote source (FR-27.21). */
export function pictureUrl(seq: string): string {
  const hex = Array.from(strip(seq), (c) => (c.codePointAt(0) ?? 0).toString(16).padStart(4, "0"));
  return `/emoji/${hex.join("_")}.webp`;
}

// --- names ---------------------------------------------------------------------------------

type Names = Record<string, string>;
const LOADERS = import.meta.glob<Names>("../../../../assets/emoji/names/*.json", {
  import: "default",
});
const loaded = new Map<string, Names>([["en", english]]);
const pending = new Set<string>();
let version = 0;
const listeners = new Set<() => void>();

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Starts loading the names of `language`; English and Klingon (no CLDR data) need nothing. */
export function loadNames(language: string): void {
  if (loaded.has(language) || pending.has(language)) return;
  const load = LOADERS[`../../../../assets/emoji/names/${language}.json`];
  if (!load) return;
  pending.add(language);
  load()
    .then((names) => {
      loaded.set(language, names);
      version += 1;
      for (const l of listeners) l();
    })
    .catch((error: unknown) => {
      console.error("emoji names failed to load", error);
    })
    .finally(() => pending.delete(language));
}

/** Re-renders when names of a language arrive. */
export function useEmojiNames(language: string): number {
  loadNames(language);
  return useSyncExternalStore(subscribe, () => version);
}

function entry(seq: string, language: string): string[] {
  const own = loaded.get(language)?.[seq];
  return (own ?? (english as Names)[seq] ?? "").split("|");
}

const TONE_CHARS = ["\u{1F3FB}", "\u{1F3FC}", "\u{1F3FD}", "\u{1F3FE}", "\u{1F3FF}"];

/** Localized name ("thumbs up: medium skin tone"), English where the language has none. */
export function emojiName(seq: string, language: string): string {
  const hit = lookup(seq);
  if (!hit) return seq;
  const base = entry(hit.emoji.seq, language)[0] ?? "";
  const tone = TONE_CHARS[hit.tone - 1];
  return tone ? `${base}: ${entry(tone, language)[0] ?? ""}` : base;
}

/** Localized name of skin tone 1 … 5 ("medium skin tone"). */
export function toneName(tone: SkinTone, language: string): string {
  const char = TONE_CHARS[tone - 1];
  return char ? (entry(char, language)[0] ?? "") : "";
}

// --- search (FR-27.12) ----------------------------------------------------------------------

const fold = (s: string) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

export interface SearchHit {
  readonly emoji: Emoji;
  /** The keyword that matched, when the match came from a keyword (FR-27.17). */
  readonly keyword: string | null;
}

/**
 * Emoji matching `query`: shortcode prefix first, then a word of the name, then a keyword; in
 * `language` and English; case and accents ignored. Ties keep `rank` order, then Unicode order.
 */
export function searchEmoji(
  query: string,
  language: string,
  limit: number,
  rank: (emoji: Emoji) => number = () => 0,
): SearchHit[] {
  const q = fold(query.trim()).replace(/^:/, "");
  if (q === "") return [];
  const hits: { hit: SearchHit; tier: number }[] = [];
  for (const emoji of EMOJI) {
    let tier = emoji.shortcode.startsWith(q.replace(/\s+/g, "_")) ? 0 : -1;
    let keyword: string | null = null;
    for (const lang of language === "en" ? ["en"] : [language, "en"]) {
      if (tier === 0) break;
      const [name = "", ...keywords] = entry(emoji.seq, lang);
      if (
        (tier < 0 || tier > 1) &&
        fold(name)
          .split(/[\s:,-]+/)
          .some((w) => w.startsWith(q))
      )
        tier = 1;
      if (tier < 0 && fold(name).startsWith(q)) tier = 1;
      if (tier < 0) {
        const kw = keywords.find((k) => fold(k).startsWith(q));
        if (kw) {
          tier = 2;
          keyword = kw;
        }
      }
    }
    if (tier >= 0) hits.push({ hit: { emoji, keyword }, tier });
  }
  hits.sort(
    (a, b) =>
      a.tier - b.tier ||
      rank(b.hit.emoji) - rank(a.hit.emoji) ||
      a.hit.emoji.order - b.hit.emoji.order,
  );
  return hits.slice(0, limit).map((h) => h.hit);
}
