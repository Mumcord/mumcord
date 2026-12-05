#!/usr/bin/env node
// Builds the bundled emoji set of spec 27 (FR-27.5) into assets/emoji/.
//
// Inputs (downloaded by hand, see assets/emoji/README.md):
//   --emoji-test <file>   Unicode emoji-test.txt of the pinned Emoji version
//   --cldr <dir>          unpacked CLDR JSON release (cldr-annotations-full, cldr-annotations-derived-full)
//   --noto <dir>          unpacked Noto Emoji release (2D/png/72, third_party/region-flags/waved-svg)
//   --noto-version <tag>  the Noto release tag, written into the output
//
// Outputs: emoji.json (list, categories, versions), names/<locale>.json (names and keywords),
// img/<code points>.webp (72 px pictures, lossless WebP). Needs ImageMagick (`magick`) with librsvg.
// Runs only when the pinned versions are raised; its output is committed.

import { execFile } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import process from "node:process";
import { promisify } from "node:util";

const run = promisify(execFile);
const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const OUT = join(ROOT, "assets/emoji");
const LOCALES_DIR = join(ROOT, "ui/src/locales");
const SIZE = 72;

const args = Object.fromEntries(
  process.argv
    .slice(2)
    .reduce(
      (pairs, arg, i, all) =>
        arg.startsWith("--") ? [...pairs, [arg.slice(2), all[i + 1]]] : pairs,
      [],
    ),
);
for (const key of ["emoji-test", "cldr", "noto", "noto-version"]) {
  if (!args[key]) throw new Error(`missing --${key}`);
}

// Spec 27 FR-27.9: tab order of the picker (Component is never offered).
const CATEGORIES = [
  ["smileys", "Smileys & Emotion"],
  ["people", "People & Body"],
  ["animals", "Animals & Nature"],
  ["food", "Food & Drink"],
  ["activities", "Activities"],
  ["travel", "Travel & Places"],
  ["objects", "Objects"],
  ["symbols", "Symbols"],
  ["flags", "Flags"],
];
const TONES = ["1f3fb", "1f3fc", "1f3fd", "1f3fe", "1f3ff"];
const TONE_RE = /[\u{1F3FB}-\u{1F3FF}]/gu;

const strip = (s) => s.replace(/️/g, "");
const hex = (s) =>
  [...strip(s)].map((c) => c.codePointAt(0).toString(16).padStart(4, "0")).join("_");

// --- emoji-test.txt -------------------------------------------------------------------------
const test = readFileSync(args["emoji-test"], "utf8");
const emojiVersion = /^# Version: (\S+)/m.exec(test)[1];
const entries = [];
let group = "";
for (const line of test.split("\n")) {
  const g = /^# group: (.+)$/.exec(line);
  if (g) group = g[1].trim();
  const m = /^([0-9A-F ]+?)\s*; fully-qualified\s*#/.exec(line);
  if (!m || group === "Component") continue;
  const seq = String.fromCodePoint(...m[1].split(" ").map((h) => parseInt(h, 16)));
  entries.push({ seq, group });
}

// --- pictures -------------------------------------------------------------------------------
const notoPng = join(args.noto, "2D/png/72");
const flagSvg = join(args.noto, "third_party/region-flags/waved-svg");
const source = (seq) => {
  const name = `emoji_u${hex(seq)}`;
  if (existsSync(join(flagSvg, `${name}.svg`))) return join(flagSvg, `${name}.svg`);
  if (existsSync(join(notoPng, `${name}.png`))) return join(notoPng, `${name}.png`);
  return null;
};

// --- CLDR names ----------------------------------------------------------------------------
const cldrVersion = JSON.parse(
  readFileSync(join(args.cldr, "cldr-core/package.json"), "utf8"),
).version;
// Locales whose CLDR data sits under another name: Norwegian Bokmål is CLDR's "no", and the
// Traditional Chinese locales build on "zh-Hant" (Hong Kong adds its own names on top).
const CLDR_LOCALES = { nb: ["no"], "zh-HK": ["zh-Hant", "zh-Hant-HK"], "zh-TW": ["zh-Hant"] };

function cldr(locale) {
  const out = new Map();
  for (const name of CLDR_LOCALES[locale] ?? [locale]) {
    for (const [dir, key] of [
      ["cldr-annotations-full/annotations", "annotations"],
      ["cldr-annotations-derived-full/annotationsDerived", "annotationsDerived"],
    ]) {
      const file = join(args.cldr, dir, name, "annotations.json");
      if (!existsSync(file)) continue;
      const data = JSON.parse(readFileSync(file, "utf8"))[key].annotations;
      for (const [seq, value] of Object.entries(data)) {
        out.set(strip(seq), { ...out.get(strip(seq)), ...value });
      }
    }
  }
  return out;
}
const english = cldr("en");

// Spec 27 FR-27.4: English CLDR short name, lower case, spaces and punctuation as "_".
const shortcode = (name) =>
  name
    .normalize("NFD")
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .replace(/#/g, " hash ")
    .replace(/\*/g, " asterisk ")
    .replace(/[^a-z0-9]+/g, "_")
    .replace(/^_+|_+$/g, "");

// --- the list -------------------------------------------------------------------------------
const bases = new Map(); // tone-free seq -> entry
const list = [];
const missing = [];
for (const { seq, group } of entries) {
  if (!source(seq)) {
    missing.push(seq);
    continue;
  }
  const base = seq.replace(TONE_RE, "");
  if (base !== seq) {
    // A tone variant: kept with its base when every modifier carries the same tone (FR-27.11).
    const tones = [...seq.matchAll(TONE_RE)].map((t) => t[0]);
    const entry = bases.get(base);
    if (entry && tones.every((t) => t === tones[0])) {
      entry.tones[TONES.indexOf(tones[0].codePointAt(0).toString(16))] = seq;
    }
    continue;
  }
  const cat = CATEGORIES.findIndex(([, label]) => label === group);
  const en = english.get(strip(seq));
  if (cat < 0 || !en) throw new Error(`no category or English name for ${hex(seq)}`);
  const entry = { seq, cat, name: en.tts[0], code: shortcode(en.tts[0]), tones: [] };
  bases.set(base, entry);
  list.push(entry);
}
const codes = new Set();
for (const e of list) {
  if (codes.has(e.code)) throw new Error(`shortcode collision: ${e.code}`);
  codes.add(e.code);
}

list.sort((a, b) => a.cat - b.cat); // stable: keeps emoji-test order inside a category
const versions = { emoji: emojiVersion, cldr: cldrVersion, noto: args["noto-version"] };
writeFileSync(
  join(OUT, "emoji.json"),
  `${JSON.stringify({
    versions,
    categories: CATEGORIES.map(([id]) => id),
    // [sequence, category index, shortcode, tone variants (5, light → dark) or omitted]
    emoji: list.map((e) => {
      const row = [e.seq, e.cat, e.code];
      if (e.tones.length === 5 && e.tones.every(Boolean)) row.push(e.tones);
      return row;
    }),
  })}\n`,
);

// --- names and keywords per locale (FR-27.3) --------------------------------------------------
const locales = readdirSync(LOCALES_DIR, { withFileTypes: true })
  .filter((d) => d.isDirectory())
  .map((d) => d.name);
rmSync(join(OUT, "names"), { recursive: true, force: true });
mkdirSync(join(OUT, "names"));
for (const locale of locales) {
  const data = cldr(locale);
  if (data.size === 0) continue; // no CLDR data (Klingon): the UI uses English throughout
  const names = {};
  for (const key of [
    ...list.map((e) => e.seq),
    ...TONES.map((t) => String.fromCodePoint(parseInt(t, 16))),
  ]) {
    const value = data.get(strip(key));
    const name = value?.tts?.[0];
    if (!name) continue; // falls back to English for this emoji
    // "name|keyword|keyword": one string per emoji keeps the file small (budget 250 KB).
    // Keywords made only of words of the name add nothing to the search (FR-27.12).
    const words = new Set(name.toLowerCase().split(/\s+/));
    const keywords = (value.default ?? []).filter(
      (k) =>
        !k
          .toLowerCase()
          .split(/\s+/)
          .every((w) => words.has(w)),
    );
    names[key] = [name, ...keywords].join("|");
  }
  writeFileSync(join(OUT, "names", `${locale}.json`), `${JSON.stringify(names)}\n`);
}

// --- pictures as lossless WebP (FR-27.1, section 8.1) ---------------------------------------
rmSync(join(OUT, "img"), { recursive: true, force: true });
mkdirSync(join(OUT, "img"));
const jobs = list.flatMap((e) => [e.seq, ...(e.tones.length === 5 ? e.tones : [])]);
const convert = async (seq) => {
  const src = source(seq);
  const dst = join(OUT, "img", `${hex(seq)}.webp`);
  const fit = src.endsWith(".svg")
    ? ["-background", "none", "-density", "300", src, "-resize", `${SIZE}x${SIZE}`]
    : [src];
  await run("magick", [
    ...fit,
    "-gravity",
    "center",
    "-background",
    "none",
    "-extent",
    `${SIZE}x${SIZE}`,
    "-define",
    "webp:lossless=true",
    "-define",
    "webp:method=6",
    "-define",
    "webp:exact=false",
    dst,
  ]);
};
const queue = [...jobs];
await Promise.all(
  Array.from({ length: 12 }, async () => {
    while (queue.length) await convert(queue.pop());
  }),
);
console.log(
  `emoji ${emojiVersion}, CLDR ${cldrVersion}, Noto ${versions.noto}: ${list.length} emoji, ${jobs.length} pictures, ${missing.length} without a picture`,
);
