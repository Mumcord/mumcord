/**
 * `:` suggestions in the message field (spec 27 FR-27.16 … FR-27.18): where a query starts, and
 * how a typed shortcode becomes its emoji.
 */
import { ALIASES } from "./aliases";
import { byShortcode, lookup, withTone, type SkinTone } from "./data";

export interface EmojiQuery {
  /** Index of the `:`. */
  start: number;
  /** The letters after it. */
  query: string;
}

export interface TextEdit {
  text: string;
  caret: number;
}

/** Inside an inline code span or a fenced block, judged by the backticks before `index`. */
function inCode(text: string, index: number): boolean {
  const before = text.slice(0, index);
  const fences = before.split("```").length - 1;
  if (fences % 2 === 1) return true;
  const lastLine = before.slice(before.lastIndexOf("\n") + 1).replace(/```/g, "");
  return (lastLine.split("`").length - 1) % 2 === 1;
}

/** The `:` query that ends at the caret: `:` starts a word and at least 2 letters follow. */
export function findEmojiQuery(text: string, caret: number): EmojiQuery | null {
  const m = /(^|\s):([\p{L}\p{N}_+-]{2,})$/u.exec(text.slice(0, caret));
  const query = m?.[2];
  if (query === undefined) return null;
  const start = caret - query.length - 1;
  if (inCode(text, start)) return null;
  return { start, query };
}

/** The emoji of a shortcode or alias, with the person's tone. */
export function resolveShortcode(code: string, tone: SkinTone): string | null {
  const lower = code.toLowerCase();
  const emoji = byShortcode(lower) ?? lookup(ALIASES[lower] ?? "")?.emoji ?? null;
  return emoji ? withTone(emoji, tone) : null;
}

/** Replaces a complete `:shortcode:` that ends at the caret with its emoji (FR-27.18). */
export function completeShortcode(text: string, caret: number, tone: SkinTone): TextEdit | null {
  const m = /(^|\s):([\p{L}\p{N}_+-]+):$/u.exec(text.slice(0, caret));
  const code = m?.[2];
  if (code === undefined) return null;
  const start = caret - code.length - 2;
  if (inCode(text, start)) return null;
  const emoji = resolveShortcode(code, tone);
  if (!emoji) return null;
  return { text: text.slice(0, start) + emoji + text.slice(caret), caret: start + emoji.length };
}

/** Puts `emoji` in place of the query (FR-27.18) or of the selection (FR-27.14). */
export function insertEmoji(text: string, from: number, to: number, emoji: string): TextEdit {
  return { text: text.slice(0, from) + emoji + text.slice(to), caret: from + emoji.length };
}
