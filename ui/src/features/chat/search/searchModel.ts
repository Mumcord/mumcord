/**
 * Pure logic of the message search panel (spec 16 section 5.2): the query rules as the engine
 * applies them (FR-16.32), merging local and remote hits, and highlighting the terms.
 */
import type { LocalSearchHit, RemoteSearchHit } from "../../../bindings/commands";

/** Fewest characters of one term; shorter words are left out (as the engine does). */
const MIN_TERM_CHARS = 3;
const MAX_TERMS = 8;
const MAX_QUERY_BYTES = 128;

/** Characters as the engine counts them (Unicode scalar values). */
function codePoints(text: string): number {
  return text.replace(/[\uD800-\uDBFF][\uDC00-\uDFFF]/gu, "_").length;
}

export type QueryCheck =
  { kind: "ok"; terms: string[] } | { kind: "tooShort" } | { kind: "tooLong" };

/** The terms of what the user typed, by the rules the engine applies. */
export function checkQuery(input: string): QueryCheck {
  const terms = input.split(/\s+/u).filter((term) => codePoints(term) >= MIN_TERM_CHARS);
  if (terms.length === 0) return { kind: "tooShort" };
  if (
    terms.length > MAX_TERMS ||
    new TextEncoder().encode(terms.join(" ")).length > MAX_QUERY_BYTES
  )
    return { kind: "tooLong" };
  return { kind: "ok", terms };
}

/** One row of the result list. */
export type SearchRow =
  | { kind: "local"; key: string; hit: LocalSearchHit }
  | { kind: "remote"; key: string; hit: RemoteSearchHit; holder: number; holderName: string };

function timeOf(row: SearchRow): number {
  return Date.parse(row.hit.sentAt);
}

/**
 * Local and remote hits as one list, newest first. A remote hit that is also stored here is
 * shown once, as the local one (same reference key, sent within 5 s, FR-16.25).
 */
export function mergeHits(
  local: readonly LocalSearchHit[],
  remote: readonly { holder: number; holderName: string; hits: readonly RemoteSearchHit[] }[],
): SearchRow[] {
  const rows: SearchRow[] = local.map((hit) => ({ kind: "local", key: `l:${hit.messageId}`, hit }));
  const seen = local.map((hit) => ({ ref: hit.refKey, at: Date.parse(hit.sentAt) }));
  for (const source of remote) {
    for (const hit of source.hits) {
      const at = Date.parse(hit.sentAt);
      if (seen.some((s) => s.ref === hit.refKey && Math.abs(s.at - at) <= 5000)) continue;
      seen.push({ ref: hit.refKey, at });
      rows.push({
        kind: "remote",
        key: `r:${String(source.holder)}:${hit.refKey}:${String(at)}`,
        hit,
        holder: source.holder,
        holderName: source.holderName,
      });
    }
  }
  return rows.sort((a, b) => timeOf(b) - timeOf(a));
}

/** `text` cut into pieces, each a match of a term or not (ignoring case). */
export function highlightParts(
  text: string,
  terms: readonly string[],
): { text: string; match: boolean }[] {
  const lower = text.toLowerCase();
  const usable = lower.length === text.length;
  const marks = new Array<boolean>(text.length).fill(false);
  if (usable) {
    for (const term of terms) {
      const needle = term.toLowerCase();
      if (needle === "") continue;
      for (let at = lower.indexOf(needle); at !== -1; at = lower.indexOf(needle, at + 1)) {
        marks.fill(true, at, at + needle.length);
      }
    }
  }
  const parts: { text: string; match: boolean }[] = [];
  for (let i = 0; i < text.length;) {
    let end = i;
    while (end < text.length && marks[end] === marks[i]) end++;
    parts.push({ text: text.slice(i, end), match: marks[i] ?? false });
    i = end;
  }
  return parts;
}
