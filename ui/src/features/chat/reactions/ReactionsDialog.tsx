/**
 * "View reactions" (spec 27 section 5.4, OQ-27.2): one tab per emoji with its count and the
 * full list of who reacted under the selected one, "You" first. Esc closes it and focus goes
 * back to where it was.
 */
import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { ChatMessage } from "../../../api";
import { Dialog } from "../../servers/Dialog";
import { emojiName, useEmojiNames } from "../../emoji/data";
import { EmojiImage } from "../../emoji/EmojiPicker";

export function ReactionsDialog({
  message,
  onClose,
}: {
  message: ChatMessage;
  onClose: () => void;
}) {
  const { t, i18n } = useTranslation("chat");
  useEmojiNames(i18n.language);
  const [selected, setSelected] = useState(0);
  const reactions = message.reactions;
  const current = reactions[Math.min(selected, reactions.length - 1)];
  return (
    <Dialog title={t("reactions.dialogTitle")} onClose={onClose} className="reactions-dialog">
      <div
        className="reactions-dialog__tabs"
        role="tablist"
        aria-label={t("reactions.dialogTitle")}
      >
        {reactions.map((reaction, index) => (
          <button
            key={reaction.emoji}
            type="button"
            role="tab"
            id={`reactions-tab-${String(index)}`}
            aria-selected={reaction === current}
            aria-controls="reactions-panel"
            tabIndex={reaction === current ? 0 : -1}
            className="reaction-chip"
            onKeyDown={(event) => {
              if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
              event.preventDefault();
              const step = event.key === "ArrowRight" ? 1 : -1;
              const next = (selected + step + reactions.length) % reactions.length;
              setSelected(next);
              event.currentTarget.parentElement
                ?.querySelectorAll<HTMLButtonElement>('[role="tab"]')
                [next]?.focus();
            }}
            onClick={() => {
              setSelected(index);
            }}
          >
            <EmojiImage emoji={reaction.emoji} label={emojiName(reaction.emoji, i18n.language)} />
            <span className="reaction-chip__count">{reaction.count}</span>
          </button>
        ))}
      </div>
      {current ? (
        <ul
          id="reactions-panel"
          role="tabpanel"
          className="reactions-dialog__names"
          aria-labelledby={`reactions-tab-${String(reactions.indexOf(current))}`}
        >
          {current.reactors.map((reactor, index) => (
            <li key={`${String(index)}-${reactor.name}`}>
              {reactor.own ? t("reactions.you") : reactor.name}
            </li>
          ))}
        </ul>
      ) : null}
    </Dialog>
  );
}
