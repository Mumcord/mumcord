/**
 * Plain text with its bundled emoji drawn as pictures (spec 27 FR-27.20): reply headers, the
 * private chat list preview and link-preview titles. React builds the elements, so the text is
 * never parsed as HTML.
 */
import { useTranslation } from "react-i18next";
import { emojiName, pictureUrl, useEmojiNames } from "./data";
import { emojiParts } from "./emojiText";

export function EmojiText({ text }: { text: string }) {
  const language = useTranslation().i18n.language;
  useEmojiNames(language);
  return (
    <>
      {emojiParts(text).map((part, index) =>
        typeof part === "string" ? (
          part
        ) : (
          <img
            key={index}
            className="emoji"
            src={pictureUrl(part.emoji)}
            alt={emojiName(part.emoji, language)}
            draggable={false}
            data-emoji={part.emoji}
          />
        ),
      )}
    </>
  );
}
