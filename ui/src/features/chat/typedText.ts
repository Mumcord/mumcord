/**
 * The typed form of a message and its HTML, in both directions (spec 21, FR-21.5 … FR-21.7).
 *
 * Forward is what the composer always did: the typed text (Markdown shortcuts, card BB code)
 * becomes the HTML that is sent. Back is needed to edit a message: the stored HTML is turned into
 * text for the message field again. Back is only trusted when forward reproduces the stored text
 * exactly; otherwise the message counts as "cannot be edited" instead of silently changing its
 * formatting.
 *
 * A stored message is more than its typed text: a reply starts with its quote, and pictures sit
 * before or after the text. Those parts are kept as the exact strings they are stored as and are
 * put back around the newly typed text.
 */
import type { ChatMessage } from "../../api";
import { composeCards } from "./cards";
import { markdownToHtml, plainTextToHtml } from "./markdown";
import { parseReply } from "./reply";
import { CODE_LANGUAGE_ATTRIBUTE, sanitizeHtml } from "./sanitize";

/** Typed text → the HTML that is sent. `allowHtml` is the server's setting. */
export function typedToHtml(text: string, allowHtml: boolean): string {
  // Cards go out as HTML official clients can read (issue #72); without HTML the typed BB code
  // stays text, which Mumcord still renders as a card.
  if (!allowHtml) return plainTextToHtml(text);
  return composeCards(text, markdownToHtml) ?? markdownToHtml(text);
}

/** Thrown inside the conversion for anything the message field cannot express. */
class Inexpressible extends Error {}

type TextOf = (text: string, lineStart: boolean) => string;

const asTyped: TextOf = (text) => text;

/**
 * Text with the characters escaped that Markdown would otherwise read as formatting, e.g. a
 * message that really contains `*stars*`.
 */
const escaped: TextOf = (text, lineStart) => {
  const inline = text.replace(/[\\`*_~[\]<]/g, "\\$&");
  if (!lineStart) return inline;
  // What would start a heading, a quote or a list at the beginning of a line.
  return inline.replace(/^(\s*)([#>+-])/, "$1\\$2").replace(/^(\s*\d+)([.)])/, "$1\\$2");
};

function fence(code: string): string {
  let ticks = "`";
  while (code.includes(ticks)) ticks += "`";
  // A space keeps a backtick at either end apart from the fence.
  const pad = code.startsWith("`") || code.endsWith("`") ? " " : "";
  return `${ticks}${pad}${code}${pad}${ticks}`;
}

function link(element: Element, textOf: TextOf): string {
  const href = element.getAttribute("href");
  if (href === null || element.hasAttribute("title")) throw new Inexpressible();
  const shown = element.textContent;
  // An address typed as it is became a link by itself; it goes back as typed.
  if (
    element.children.length === 0 &&
    (href === shown || href === `http://${shown}` || href === `mailto:${shown}`)
  ) {
    return shown;
  }
  if (/[\s()<>]/.test(href)) throw new Inexpressible();
  return `[${inline(element, textOf)}](${href})`;
}

function inline(parent: Node, textOf: TextOf): string {
  let out = "";
  for (const node of parent.childNodes) {
    if (node instanceof Text) {
      out += textOf(node.data, out === "" || out.endsWith("\n"));
      continue;
    }
    if (!(node instanceof Element)) throw new Inexpressible();
    switch (node.tagName) {
      case "BR":
        out += "\n";
        break;
      case "STRONG":
        out += `**${inline(node, textOf)}**`;
        break;
      case "EM":
        out += `*${inline(node, textOf)}*`;
        break;
      case "DEL":
        out += `~~${inline(node, textOf)}~~`;
        break;
      case "CODE":
        out += fence(node.textContent);
        break;
      case "A":
        out += link(node, textOf);
        break;
      default:
        throw new Inexpressible();
    }
  }
  return out;
}

function codeBlock(pre: Element): string {
  const code = pre.firstElementChild;
  if (code?.tagName !== "CODE" || pre.childNodes.length !== 1) throw new Inexpressible();
  const text = code.textContent.replace(/\n$/, "");
  let ticks = "```";
  while (text.includes(ticks)) ticks += "`";
  return `${ticks}${pre.getAttribute(CODE_LANGUAGE_ATTRIBUTE) ?? ""}\n${text}\n${ticks}`;
}

function list(element: Element, textOf: TextOf): string {
  const ordered = element.tagName === "OL";
  let number = Number(element.getAttribute("start") ?? "1");
  const lines: string[] = [];
  for (const item of element.children) {
    if (item.tagName !== "LI") throw new Inexpressible();
    const text = inline(item, textOf);
    // A second line inside an item needs indenting rules this conversion does not try.
    if (text.includes("\n")) throw new Inexpressible();
    lines.push(ordered ? `${String(number++)}. ${text}` : `- ${text}`);
  }
  return lines.join("\n");
}

const HEADING = /^H([1-6])$/;

function block(element: Element, textOf: TextOf): string {
  const heading = HEADING.exec(element.tagName);
  if (heading?.[1] !== undefined) {
    return `${"#".repeat(Number(heading[1]))} ${inline(element, textOf)}`;
  }
  switch (element.tagName) {
    case "P":
      return inline(element, textOf);
    case "PRE":
      return codeBlock(element);
    case "UL":
    case "OL":
      return list(element, textOf);
    case "HR":
      return "---";
    case "BLOCKQUOTE":
      // Every line of a quote starts with "> ", the empty ones between its paragraphs too.
      return blocks(element, textOf)
        .split("\n")
        .map((line) => `> ${line}`)
        .join("\n");
    default:
      throw new Inexpressible();
  }
}

const BLOCK_TAGS = new Set(["P", "PRE", "UL", "OL", "HR", "BLOCKQUOTE"]);

function blocks(parent: Element, textOf: TextOf): string {
  const children = [...parent.childNodes];
  const hasBlock = children.some(
    (node) =>
      node instanceof Element && (BLOCK_TAGS.has(node.tagName) || HEADING.test(node.tagName)),
  );
  // A message of one paragraph is stored without the paragraph tag.
  if (!hasBlock) return inline(parent, textOf);
  const parts: string[] = [];
  for (const node of children) {
    if (node instanceof Text && node.data.trim() === "") continue;
    if (!(node instanceof Element)) throw new Inexpressible();
    parts.push(block(node, textOf));
  }
  return parts.join("\n\n");
}

function markdownOf(html: string, textOf: TextOf): string | null {
  const body = new DOMParser().parseFromString(html, "text/html").body;
  try {
    return blocks(body, textOf);
  } catch (error) {
    if (error instanceof Inexpressible) return null;
    throw error;
  }
}

/** The text of HTML that holds nothing but text and line breaks, as plain-text servers get it. */
function plainOf(html: string): string | null {
  const body = new DOMParser().parseFromString(html, "text/html").body;
  let out = "";
  for (const node of body.childNodes) {
    if (node instanceof Text) out += node.data;
    else if (node instanceof HTMLBRElement) out += "\n";
    else return null;
  }
  return out;
}

/**
 * `html` cleaned as the list shows it, in one spelling: the field writes `'` as `&#39;`, the
 * engine stores it as it is, and the cleaning leaves text without tags untouched.
 */
function shown(html: string): string {
  const template = document.createElement("template");
  template.innerHTML = sanitizeHtml(html);
  return template.innerHTML;
}

/**
 * Stored text HTML → what the user would type for it, or `null` when the message field cannot
 * express it (a message card, HTML written by another program). The result is only returned when
 * `typedToHtml` turns it into exactly the stored text again.
 */
export function htmlToTyped(html: string, allowHtml: boolean): string | null {
  // Both sides go through the same cleaning the list uses to show a message, so only differences
  // a reader could see count (the engine writes e.g. a longer `rel` on links).
  const stored = shown(html);
  const candidates = allowHtml
    ? [markdownOf(stored, asTyped), markdownOf(stored, escaped)]
    : [plainOf(stored)];
  for (const typed of candidates) {
    if (typed !== null && shown(typedToHtml(typed, allowHtml)) === stored) {
      return typed.trim();
    }
  }
  return null;
}

/** One picture tag; attribute values may hold a `>`. */
const IMG = String.raw`<img\b(?:[^>"']|"[^"]*"|'[^']*')*>`;
const BR = String.raw`<br\s*\/?>`;
const LEADING_PICTURES = new RegExp(String.raw`^(?:\s*${IMG}(?:\s*${BR})*)+\s*`, "i");
const TRAILING_PICTURES = new RegExp(String.raw`(?:(?:\s*${BR})*\s*${IMG})+\s*$`, "i");
/** The quote a reply starts with, as `quoteHtml` writes it for HTML and for plain-text servers. */
const HTML_QUOTE = /^<blockquote><b>[^<]*<\/b>: [^<]*<\/blockquote>/;
const PLAIN_QUOTE = /^(?:&gt;|>) [^<\n]*(?:<br\s*\/?>|\n)/;

function replyQuote(body: string): string {
  const match = HTML_QUOTE.exec(body) ?? PLAIN_QUOTE.exec(body);
  if (match === null) return "";
  // Only what the list shows as a reply header counts as the quote.
  const parsed = parseReply(sanitizeHtml(match[0]));
  return parsed !== null && parsed.rest.trim() === "" ? match[0] : "";
}

/** A message taken apart for editing: `quote + before + ‹text› + after` is its stored body. */
export interface EditableParts {
  /** The typed form of the text, as it is loaded into the message field. */
  text: string;
  /** The reply quote in front, kept as stored (FR-21.7); empty when the message is no reply. */
  quote: string;
  /** Pictures before and after the text, kept as stored (FR-21.5). */
  before: string;
  after: string;
}

export type EditSource =
  | ({ kind: "editable" } & EditableParts)
  /** Only a picture or a file card: there is no text to edit, so Edit is not offered. */
  | { kind: "attachment" }
  /** Text the message field cannot express: delete only, Edit is shown disabled (FR-21.6). */
  | { kind: "unsupported" };

function sourceOf(message: ChatMessage, allowHtml: boolean): EditSource {
  // A file offer shows as its card; its body is only the line official clients read.
  if (message.file !== null) return { kind: "attachment" };
  const quote = replyQuote(message.body);
  let rest = message.body.slice(quote.length);
  const before = LEADING_PICTURES.exec(rest)?.[0] ?? "";
  rest = rest.slice(before.length);
  const after = TRAILING_PICTURES.exec(rest)?.[0] ?? "";
  const html = rest.slice(0, rest.length - after.length);
  if (html.trim() === "") {
    return before === "" && after === "" ? { kind: "unsupported" } : { kind: "attachment" };
  }
  const text = htmlToTyped(html, allowHtml);
  if (text === null || text === "") return { kind: "unsupported" };
  return { kind: "editable", text, quote, before, after };
}

// Messages are immutable objects in the store, so each is taken apart only once per server mode.
const sources = new WeakMap<ChatMessage, Map<boolean, EditSource>>();

/** What editing `message` would load into the message field, and what stays as it is. */
export function editSource(message: ChatMessage, allowHtml: boolean): EditSource {
  let known = sources.get(message);
  if (known === undefined) {
    known = new Map();
    sources.set(message, known);
  }
  let source = known.get(allowHtml);
  if (source === undefined) {
    source = sourceOf(message, allowHtml);
    known.set(allowHtml, source);
  }
  return source;
}

/** The complete new body: the kept parts around the newly typed text (already HTML). */
export function editedBody(parts: EditableParts, typedHtml: string): string {
  return parts.quote + parts.before + typedHtml + parts.after;
}

/** Whether the message carries a picture that stays when its text is removed (FR-21.8). */
export function hasKeptPicture(parts: EditableParts): boolean {
  return parts.before !== "" || parts.after !== "";
}
