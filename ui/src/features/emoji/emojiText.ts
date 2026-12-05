/**
 * Draws the emoji of chat message HTML with the bundled pictures (spec 27 FR-27.20, FR-27.21).
 * Runs after sanitizing; only text nodes change, never inside code, and the only pictures it adds
 * are the app's own assets.
 */
import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { emojiName, lookup, pictureUrl, useEmojiNames } from "./data";

const MAYBE_EMOJI = /[\p{Extended_Pictographic}\p{Regional_Indicator}⃣]/u;
const SKIP = new Set(["CODE", "PRE", "SCRIPT", "STYLE", "TEXTAREA"]);
const graphemes = new Intl.Segmenter(undefined, { granularity: "grapheme" });

/** Attribute that keeps the emoji character, for copying (FR-27.22). */
export const EMOJI_ATTRIBUTE = "data-emoji";

function emojiImage(doc: Document, seq: string, language: string): HTMLImageElement {
  const img = doc.createElement("img");
  img.className = "emoji";
  img.src = pictureUrl(seq);
  img.alt = emojiName(seq, language);
  img.draggable = false;
  img.setAttribute("draggable", "false");
  img.setAttribute(EMOJI_ATTRIBUTE, seq);
  return img;
}

function replaceIn(text: Text, language: string): void {
  const doc = text.ownerDocument;
  const parts: (string | HTMLImageElement)[] = [];
  let plain = "";
  let changed = false;
  for (const { segment } of graphemes.segment(text.data)) {
    if (MAYBE_EMOJI.test(segment) && lookup(segment)) {
      if (plain) parts.push(plain);
      plain = "";
      parts.push(emojiImage(doc, segment, language));
      changed = true;
    } else {
      plain += segment;
    }
  }
  if (!changed) return;
  if (plain) parts.push(plain);
  text.replaceWith(...parts);
}

function walk(node: Node, language: string): void {
  for (const child of [...node.childNodes]) {
    if (child instanceof Text) {
      if (MAYBE_EMOJI.test(child.data)) replaceIn(child, language);
    } else if (child instanceof Element && !SKIP.has(child.tagName)) {
      walk(child, language);
    }
  }
}

/** `html` with every bundled emoji drawn as a picture; unchanged when it has none. */
export function emojify(html: string, language: string): string {
  if (!MAYBE_EMOJI.test(html)) return html;
  const template = document.createElement("template");
  template.innerHTML = html;
  walk(template.content, language);
  return template.innerHTML;
}

/** Plain text split into runs of text and bundled emoji, for drawing names and previews. */
export function emojiParts(text: string): (string | { emoji: string })[] {
  if (!MAYBE_EMOJI.test(text)) return [text];
  const parts: (string | { emoji: string })[] = [];
  let plain = "";
  for (const { segment } of graphemes.segment(text)) {
    if (MAYBE_EMOJI.test(segment) && lookup(segment)) {
      if (plain) parts.push(plain);
      plain = "";
      parts.push({ emoji: segment });
    } else {
      plain += segment;
    }
  }
  if (plain) parts.push(plain);
  return parts;
}

/** `emojify` for rendering: re-runs when the language or its emoji names change. */
export function useEmojiHtml(html: string): string {
  const language = useTranslation().i18n.language;
  const names = useEmojiNames(language);
  // `names` is not read: it only tells when the same HTML gets other picture names now.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  return useMemo(() => emojify(html, language), [html, language, names]);
}
