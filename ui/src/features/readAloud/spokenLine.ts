/**
 * Turns a chat message into the line that is read aloud (spec 22 section 4.5). Chat text and
 * names come from other people: only plain text survives, addresses become "link", long text
 * is cut and noise is shortened. The engine checks the hard limits again.
 */
import type { TFunction } from "i18next";
import { sanitizeHtml } from "../chat/sanitize";

/** Characters read with "Shorten long messages" on, and the limit that always applies. */
export const SHORT_LIMIT = 300;
export const HARD_LIMIT = 1_000;
/** Longest name spoken. */
export const MAX_NAME = 32;
/** Longest run of one character, and of emoji. */
const MAX_RUN = 3;

// Placeholders that cannot come from the network: private-use characters are removed from the
// text before the placeholders go in.
const LINK = "\uE000";
const IMAGE = "\uE001";

const BLOCKS = "br, p, div, li, tr, h1, h2, h3, h4, h5, h6, blockquote, pre";
const ADDRESS = /\b(?:[a-z][a-z0-9+.-]*:\/\/|www\.|mailto:|xmpp:|mumble:)\S+/giu;
const HIDDEN =
  // eslint-disable-next-line no-control-regex -- control characters are exactly what goes
  /[\u0000-\u001F\u007F-\u009F\u061C\u200B\u200E\u200F\u202A-\u202E\u2066-\u2069\uFEFF\uE000-\uF8FF]/gu;
const EMOJI = /\p{Extended_Pictographic}|\p{Regional_Indicator}/u;

export interface SpokenOptions {
  /** "Read the sender's name first". */
  senderName: boolean;
  /** "Shorten long messages": 300 instead of 1,000 characters. */
  shortenLong: boolean;
}

export interface SpokenMessage {
  /** Sanitized message HTML. */
  body: string;
  senderName: string;
  private: boolean;
  /** The message shares a file. */
  file: boolean;
}

/** A name as it may be spoken: plain, without control characters, at most 32 characters. */
export function spokenName(name: string): string {
  const plain = name.replace(HIDDEN, "").replace(/\s+/g, " ").trim();
  return graphemes(plain).slice(0, MAX_NAME).join("").trim();
}

/** The line to read for `message`, or `""` when nothing is left to read. */
export function spokenLine(
  message: SpokenMessage,
  options: SpokenOptions,
  t: TFunction<"speech">,
): string {
  const name = spokenName(message.senderName);
  const { text, images } = plainText(message.body);
  if (text === "") {
    if (message.file) return t("sentFile", { name });
    if (images > 0) return t("sentImage", { name });
    return "";
  }
  const limited = limit(
    shorten(text, t("link"), t("image")),
    options.shortenLong ? SHORT_LIMIT : HARD_LIMIT,
    t("andMore"),
  );
  if (!options.senderName) return limited;
  return t(message.private ? "privateLine" : "line", { name, text: limited });
}

/**
 * The visible text with links and images as placeholders. Parsing into an inert document runs
 * no script and loads no image; style, script and head content are dropped explicitly.
 */
function plainText(html: string): { text: string; images: number } {
  const doc = new DOMParser().parseFromString(sanitizeHtml(html), "text/html");
  for (const dropped of doc.querySelectorAll("style, script, head, template")) dropped.remove();
  // Text of the document is untrusted: any placeholder character in it goes first.
  for (const node of textNodes(doc.body)) {
    node.data = node.data.replace(HIDDEN, " ");
  }
  for (const link of doc.body.querySelectorAll("a")) link.replaceWith(` ${LINK} `);
  const images = doc.body.querySelectorAll("img");
  for (const image of images) image.replaceWith(` ${IMAGE} `);
  for (const block of doc.body.querySelectorAll(BLOCKS)) block.after(" ");
  const text = doc.body.textContent.replace(ADDRESS, ` ${LINK} `).replace(/\s+/g, " ").trim();
  const onlyPlaceholders = text.replace(new RegExp(`[${IMAGE}\\s]`, "gu"), "") === "";
  return { text: onlyPlaceholders && images.length > 0 ? "" : text, images: images.length };
}

function textNodes(root: Node): Text[] {
  const walker = root.ownerDocument?.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walker?.nextNode()) nodes.push(walker.currentNode as Text);
  return nodes;
}

/** Cuts runs of one character and of emoji, merges links in a row, reads mention signs as names. */
function shorten(text: string, linkWord: string, imageWord: string): string {
  const merged = text
    .replace(new RegExp(`${LINK}(?:[\\s.,;:!?]*${LINK})+`, "gu"), LINK)
    // "@Alex" is read as "Alex", not as "at Alex".
    .replace(/(^|\s)@(?=\p{L})/gu, "$1");
  const out: string[] = [];
  let previous = "";
  let repeated = 0;
  let emojiRun = 0;
  for (const g of graphemes(merged)) {
    repeated = g === previous ? repeated + 1 : 1;
    previous = g;
    if (EMOJI.test(g)) emojiRun += 1;
    else if (!/^\s$/u.test(g)) emojiRun = 0;
    if (repeated > MAX_RUN || (EMOJI.test(g) && emojiRun > MAX_RUN)) continue;
    out.push(g);
  }
  return out
    .join("")
    .replace(/\s+/g, " ")
    .trim()
    .replaceAll(LINK, linkWord)
    .replaceAll(IMAGE, imageWord);
}

/** At most `max` characters, cut at the last word boundary, followed by "and more". */
function limit(text: string, max: number, andMore: string): string {
  const parts = graphemes(text);
  if (parts.length <= max) return text;
  const cut = parts.slice(0, max).join("");
  const space = cut.lastIndexOf(" ");
  return `${(space > 0 ? cut.slice(0, space) : cut).trimEnd()} ${andMore}`;
}

const segmenter = new Intl.Segmenter(undefined, { granularity: "grapheme" });

function graphemes(text: string): string[] {
  return Array.from(segmenter.segment(text), (s) => s.segment);
}
