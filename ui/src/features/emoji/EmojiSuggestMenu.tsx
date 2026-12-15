/**
 * The `:` suggestion list (spec 27 FR-27.16 … FR-27.19, mockup 2). Built like the `@` list:
 * the message field keeps the focus and points at this listbox.
 */
import { useEffect, useRef, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { optionId } from "../chat/mentions";
import { emojiName, withTone, type SearchHit, type SkinTone } from "./data";
import { EmojiImage } from "./EmojiPicker";

function highlight(text: string, query: string): ReactNode {
  const at = text.toLowerCase().indexOf(query.toLowerCase());
  if (at < 0) return text;
  return (
    <>
      {text.slice(0, at)}
      <mark>{text.slice(at, at + query.length)}</mark>
      {text.slice(at + query.length)}
    </>
  );
}

export interface EmojiSuggestMenuProps {
  id: string;
  query: string;
  hits: readonly SearchHit[];
  active: number;
  tone: SkinTone;
  onPick: (hit: SearchHit) => void;
}

export function EmojiSuggestMenu({ id, query, hits, active, tone, onPick }: EmojiSuggestMenuProps) {
  const { t, i18n } = useTranslation("chat");
  const activeRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    activeRef.current?.scrollIntoView({ block: "nearest" });
  }, [active]);
  return (
    <div className="mention-picker emoji-suggest">
      <div
        id={id}
        className="mention-picker__list"
        role="listbox"
        aria-describedby={`${id}-keys`}
        aria-label={t("emoji.suggestHeading", { query: `:${query}` })}
      >
        <div className="mention-picker__section" role="presentation">
          {t("emoji.suggestHeading", { query: `:${query}` })}
        </div>
        {hits.map((hit, index) => {
          const seq = withTone(hit.emoji, tone);
          const name = emojiName(seq, i18n.language);
          return (
            // The field keeps the focus and handles the keyboard; the click is the mouse path.
            // eslint-disable-next-line jsx-a11y/click-events-have-key-events
            <div
              key={hit.emoji.seq}
              ref={index === active ? activeRef : undefined}
              id={optionId(id, index)}
              className="mention-picker__option"
              role="option"
              tabIndex={-1}
              aria-selected={index === active}
              onMouseDown={(event) => {
                // Keep the focus in the message field.
                event.preventDefault();
              }}
              onClick={() => {
                onPick(hit);
              }}
            >
              <span className="emoji-suggest__emoji" aria-hidden="true">
                <EmojiImage emoji={seq} />
              </span>
              <span className="mention-picker__name emoji-suggest__name">
                {highlight(name, query)}
                {hit.keyword ? <> ({highlight(hit.keyword, query)})</> : null}
              </span>
              <span className="emoji-suggest__code" aria-hidden="true">
                :{hit.emoji.shortcode}:
              </span>
            </div>
          );
        })}
      </div>
      {/* Keyboard and screen-reader users hear the keys with the list (issue #1106). */}
      <p id={`${id}-keys`} className="visually-hidden">
        {t("emoji.suggestKeys")}
      </p>
    </div>
  );
}
