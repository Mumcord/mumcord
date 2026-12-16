/** The emoji button of the message field (spec 27 FR-27.8, section 5.1). */
import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ComposerIcon } from "../../components/ComposerIcon";
import { EmojiPicker } from "./EmojiPicker";
import { EmojiPopover } from "./EmojiPopover";

const SMILEY_ICON =
  "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM8.5 14.5a4.5 4.5 0 0 0 7 0M9 9.5h.01M15 9.5h.01";

export function EmojiButton({
  disabled,
  onInsert,
  onClosed,
}: {
  disabled: boolean;
  /** Inserts the emoji at the caret of the message field. */
  onInsert: (emoji: string, keepOpen: boolean) => void;
  /** Focus goes back to the message field. */
  onClosed: () => void;
}) {
  const { t } = useTranslation("chat");
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);

  function close() {
    setOpen(false);
    onClosed();
  }

  return (
    <div className="emoji-button" ref={root}>
      <button
        type="button"
        className="chat-composer__icon"
        aria-label={t("emoji.button")}
        data-tooltip={open ? undefined : t("emoji.button")}
        aria-expanded={open}
        aria-pressed={open}
        disabled={disabled}
        onClick={() => {
          setOpen((o) => !o);
        }}
      >
        <ComposerIcon d={SMILEY_ICON} />
      </button>
      {open ? (
        // Opens above the button like the GIF picker; to its right, because the icon row sits at
        // the left of the message field and a right-anchored picker ran under the channel list.
        <EmojiPopover
          anchor={root}
          side="top"
          align="start"
          className="emoji-button__popover"
          onDismiss={() => {
            setOpen(false);
          }}
        >
          <EmojiPicker
            onPick={(emoji, keepOpen) => {
              onInsert(emoji, keepOpen);
              if (!keepOpen) close();
            }}
            onClose={close}
          />
        </EmojiPopover>
      ) : null}
    </div>
  );
}
