/**
 * The full emoji picker opened for a reaction (spec 27 FR-27.8): from "More" in the quick row
 * and from the "+" chip. Picking reacts and closes it; emoji over the limits are disabled with
 * the reason (FR-27.43, FR-27.44).
 */
import type { RefObject } from "react";
import { useTranslation } from "react-i18next";
import type { ChatMessage } from "../../../api";
import { EmojiPicker } from "../../emoji/EmojiPicker";
import { EmojiPopover } from "../../emoji/EmojiPopover";
import type { Align, Side } from "../../../components/popoverPlacement";
import { reactionBlock, toggleReaction } from "./reactionActions";

export function ReactionPicker({
  message,
  serverId,
  anchor,
  side,
  align,
  onClose,
}: {
  message: ChatMessage;
  serverId: number;
  /** The element the picker opens next to, as an overlay over the message list (#1110). */
  anchor: RefObject<HTMLElement | null>;
  side: Side;
  align: Align;
  onClose: () => void;
}) {
  const { t } = useTranslation("chat");
  return (
    <EmojiPopover
      anchor={anchor}
      side={side}
      align={align}
      className="reaction-picker"
      onDismiss={onClose}
    >
      <EmojiPicker
        onPick={(emoji) => {
          const own = message.reactions.some((r) => r.emoji === emoji && r.own);
          // Picking an emoji the user already reacted with adds nothing (FR-27.26).
          if (!own) void toggleReaction(serverId, message, emoji, t);
          onClose();
        }}
        onClose={onClose}
        disabled={(emoji) => reactionBlock(message.reactions, emoji, t)}
      />
    </EmojiPopover>
  );
}
