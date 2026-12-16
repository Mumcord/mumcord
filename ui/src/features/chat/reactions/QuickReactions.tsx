/**
 * The quick row of React (spec 27 FR-27.24, section 5.2, mockup 3): the six most-used reaction
 * emoji with the skin tone applied, then "More" for the full picker in the same place. An emoji
 * the user already reacted with is tinted; picking it again removes the reaction.
 */
import { useEffect, useEffectEvent, useRef, useState, type RefObject } from "react";
import { useTranslation } from "react-i18next";
import type { ChatMessage } from "../../../api";
import { emojiName, lookup, withTone } from "../../emoji/data";
import { EmojiImage } from "../../emoji/EmojiPicker";
import { useQuickReactions, useSkinTone } from "../../emoji/usage";
import { AddReactionIcon } from "./ReactionChips";
import { ReactionPicker } from "./ReactionPicker";
import { reactionBlock, toggleReaction } from "./reactionActions";

export function QuickReactions({
  message,
  serverId,
  opener,
  onClose,
}: {
  message: ChatMessage;
  serverId: number;
  /** The "Add reaction" button that toggles the row; a press on it is not a press outside. */
  opener: RefObject<HTMLElement | null>;
  /** Closes the row; focus goes back to the message. */
  onClose: () => void;
}) {
  const { t, i18n } = useTranslation("chat");
  const tone = useSkinTone();
  const quick = useQuickReactions().map((seq) => {
    const emoji = lookup(seq)?.emoji;
    return emoji ? withTone(emoji, tone) : seq;
  });
  const [more, setMore] = useState(false);
  const row = useRef<HTMLDivElement>(null);
  const anchor = useRef<HTMLSpanElement>(null);
  const close = useEffectEvent(() => {
    onClose();
  });

  useEffect(() => {
    if (more) return;
    row.current?.querySelector<HTMLButtonElement>("button")?.focus();
    const onDown = (event: PointerEvent) => {
      const target = event.target;
      // Closing on the opener's press would let its click open the row right again.
      if (
        target instanceof Node &&
        (row.current?.contains(target) || opener.current?.contains(target))
      )
        return;
      close();
    };
    document.addEventListener("pointerdown", onDown);
    return () => {
      document.removeEventListener("pointerdown", onDown);
    };
  }, [more, opener]);

  // The picker replaces the row; the empty marker keeps the row's place for the picker to open
  // below, right-aligned like the row.
  if (more)
    return (
      <>
        <span className="reaction-quick__anchor" ref={anchor} aria-hidden="true" />
        <ReactionPicker
          message={message}
          serverId={serverId}
          anchor={anchor}
          side="bottom"
          align="end"
          onClose={onClose}
        />
      </>
    );

  return (
    <div
      className="reaction-quick"
      role="toolbar"
      aria-label={t("reactions.quickRow")}
      ref={row}
      onKeyDown={(event) => {
        const buttons = [...(row.current?.querySelectorAll<HTMLButtonElement>("button") ?? [])];
        const at = buttons.findIndex((b) => b === document.activeElement);
        if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
          const step = event.key === "ArrowRight" ? 1 : -1;
          buttons[(at + step + buttons.length) % buttons.length]?.focus();
        } else if (event.key === "Escape") {
          onClose();
        } else {
          return;
        }
        event.preventDefault();
        event.stopPropagation();
      }}
    >
      {quick.map((emoji) => {
        const own = message.reactions.some((r) => r.emoji === emoji && r.own);
        const blocked = reactionBlock(message.reactions, emoji, t);
        return (
          <button
            key={emoji}
            type="button"
            className={
              own ? "reaction-quick__emoji reaction-quick__emoji--own" : "reaction-quick__emoji"
            }
            aria-pressed={own}
            aria-disabled={blocked === null ? undefined : true}
            data-tooltip={blocked ?? undefined}
            onClick={() => {
              if (blocked !== null) return;
              void toggleReaction(serverId, message, emoji, t);
              onClose();
            }}
          >
            <EmojiImage emoji={emoji} label={emojiName(emoji, i18n.language)} />
          </button>
        );
      })}
      <span className="reaction-quick__divider" aria-hidden="true" />
      <button
        type="button"
        className="reaction-quick__emoji"
        aria-label={t("reactions.more")}
        data-tooltip={t("reactions.more")}
        onClick={() => {
          setMore(true);
        }}
      >
        <AddReactionIcon />
      </button>
    </div>
  );
}
