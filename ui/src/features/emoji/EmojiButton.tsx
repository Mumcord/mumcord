/** The emoji button of the message field (spec 27 FR-27.8, section 5.1). */
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ComposerIcon } from "../../components/ComposerIcon";
import { EmojiPicker } from "./EmojiPicker";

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

  // A click outside closes the picker, as with the GIF picker.
  useEffect(() => {
    if (!open) return;
    const onDown = (event: PointerEvent) => {
      if (!(event.target instanceof Node && root.current?.contains(event.target))) setOpen(false);
    };
    document.addEventListener("pointerdown", onDown);
    return () => {
      document.removeEventListener("pointerdown", onDown);
    };
  }, [open]);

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
        <div className="emoji-button__popover">
          <EmojiPicker
            onPick={(emoji, keepOpen) => {
              onInsert(emoji, keepOpen);
              if (!keepOpen) close();
            }}
            onClose={close}
          />
        </div>
      ) : null}
    </div>
  );
}
