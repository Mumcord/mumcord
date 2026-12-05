/**
 * The full emoji picker opened for a reaction (spec 27 FR-27.8): from "More" in the quick row
 * and from the "+" chip. Picking reacts and closes it; emoji over the limits are disabled with
 * the reason (FR-27.43, FR-27.44).
 */
import { useEffect, useEffectEvent, useRef } from "react";
import { useTranslation } from "react-i18next";
import type { ChatMessage } from "../../../api";
import { EmojiPicker } from "../../emoji/EmojiPicker";
import { reactionBlock, toggleReaction } from "./reactionActions";

export function ReactionPicker({
  message,
  serverId,
  onClose,
}: {
  message: ChatMessage;
  serverId: number;
  onClose: () => void;
}) {
  const { t } = useTranslation("chat");
  const root = useRef<HTMLDivElement>(null);
  const close = useEffectEvent(() => {
    onClose();
  });
  useEffect(() => {
    const onDown = (event: PointerEvent) => {
      if (!(event.target instanceof Node && root.current?.contains(event.target))) close();
    };
    document.addEventListener("pointerdown", onDown);
    return () => {
      document.removeEventListener("pointerdown", onDown);
    };
  }, []);
  return (
    <div className="reaction-picker" ref={root}>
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
    </div>
  );
}
