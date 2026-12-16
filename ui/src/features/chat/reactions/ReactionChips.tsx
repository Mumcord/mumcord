/**
 * The reaction chips under a message (spec 27 section 5.3, mockup 4) with the who-reacted
 * tooltip (section 5.4, mockup 5): emoji and count, the own reaction tinted, "+N" past ten
 * chips, and a "+" chip on hover or focus that opens the picker for a new emoji.
 */
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ChatMessage, Reaction } from "../../../api";
import { emojiName, lookup, useEmojiNames } from "../../emoji/data";
import { EmojiImage } from "../../emoji/EmojiPicker";
import { ReactionPicker } from "./ReactionPicker";
import { VISIBLE_CHIPS, openReactionsDialog, toggleReaction } from "./reactionActions";
import "./reactions.css";

/** Names the tooltip lists before "and N more" (section 5.4). */
const TOOLTIP_NAMES = 5;
/** Hover or focus time before the tooltip shows (section 5.4). */
const TOOLTIP_DELAY_MS = 400;

export const ADD_REACTION_ICON =
  "M12 3a9 9 0 1 0 8.5 6M8.5 14.5a4.5 4.5 0 0 0 7 0M9 9.5h.01M15 9.5h.01M19 2v6M16 5h6";

export function AddReactionIcon() {
  return (
    <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true" focusable="false">
      <path
        d={ADD_REACTION_ICON}
        fill="none"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

function ReactionTooltip({
  reaction,
  connected,
  id,
  onMore,
}: {
  reaction: Reaction;
  connected: boolean;
  id: string;
  onMore: () => void;
}) {
  const { t, i18n } = useTranslation("chat");
  const names = reaction.reactors.map((r) => (r.own ? t("reactions.you") : r.name));
  const shown = names.slice(0, TOOLTIP_NAMES).join(", ");
  const rest = names.length - TOOLTIP_NAMES;
  const [reporter] = reaction.reporters;
  return (
    <div className="reaction-tooltip" role="tooltip" id={id}>
      <div className="reaction-tooltip__head">
        <span className="reaction-tooltip__emoji">
          <EmojiImage emoji={reaction.emoji} />
        </span>
        <span>
          <span className="reaction-tooltip__name">{emojiName(reaction.emoji, i18n.language)}</span>
          <span className="reaction-tooltip__code">
            :{lookup(reaction.emoji)?.emoji.shortcode ?? ""}:
          </span>
        </span>
      </div>
      <p className="reaction-tooltip__names">
        {shown}
        {rest > 0 ? (
          <>
            {" "}
            {/* Keyboard users Tab here from the chip; the context menu offers the same list. */}
            <button type="button" className="reaction-tooltip__more" onClick={onMore}>
              {t("reactions.andMore", { count: rest })}
            </button>
          </>
        ) : null}
      </p>
      {reporter !== undefined ? (
        <p className="reaction-tooltip__note">
          {reaction.reporters.length > 1
            ? t("reactions.fromHistoryMany", { name: reporter })
            : t("reactions.fromHistory", { name: reporter })}
        </p>
      ) : null}
      {connected ? null : <p className="reaction-tooltip__note">{t("reactions.notConnected")}</p>}
    </div>
  );
}

function Chip({
  message,
  reaction,
  serverId,
  connected,
  tabIndex,
}: {
  message: ChatMessage;
  reaction: Reaction;
  serverId: number;
  connected: boolean;
  tabIndex: number;
}) {
  const { t, i18n } = useTranslation("chat");
  const [tip, setTip] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(
    () => () => {
      if (timer.current !== null) clearTimeout(timer.current);
    },
    [],
  );
  const show = () => {
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = setTimeout(() => {
      setTip(true);
    }, TOOLTIP_DELAY_MS);
  };
  const hide = () => {
    if (timer.current !== null) clearTimeout(timer.current);
    setTip(false);
  };
  const name = emojiName(reaction.emoji, i18n.language);
  const tipId = `reaction-tip-${message.id}-${reaction.emoji}`;
  return (
    // The tooltip follows hover and focus anywhere in the chip and its tooltip; the button inside
    // is the control.
    // eslint-disable-next-line jsx-a11y/no-static-element-interactions
    <span
      className="reaction-chip-wrap"
      onMouseEnter={show}
      onMouseLeave={hide}
      onFocus={show}
      onBlur={(event) => {
        if (!(
          event.relatedTarget instanceof Node && event.currentTarget.contains(event.relatedTarget)
        ))
          hide();
      }}
      onKeyDown={(event) => {
        if (event.key === "Escape" && tip) {
          event.stopPropagation();
          hide();
        }
      }}
    >
      <button
        type="button"
        className={reaction.own ? "reaction-chip reaction-chip--own" : "reaction-chip"}
        tabIndex={tabIndex}
        aria-pressed={reaction.own}
        aria-disabled={connected ? undefined : true}
        aria-label={t(reaction.own ? "reactions.chipRemove" : "reactions.chipAdd", {
          name,
          count: reaction.count,
        })}
        aria-describedby={tip ? tipId : undefined}
        onClick={() => {
          if (connected) void toggleReaction(serverId, message, reaction.emoji, t);
        }}
      >
        <EmojiImage emoji={reaction.emoji} />
        <span className="reaction-chip__count">{reaction.count}</span>
      </button>
      {tip ? (
        <ReactionTooltip
          reaction={reaction}
          connected={connected}
          id={tipId}
          onMore={() => {
            openReactionsDialog(message.id);
          }}
        />
      ) : null}
    </span>
  );
}

export function ReactionChips({
  message,
  serverId,
  connected,
  canAdd,
  tabIndex,
}: {
  message: ChatMessage;
  serverId: number;
  connected: boolean;
  /** Whether the "+" chip is offered (FR-27.23, FR-27.25). */
  canAdd: boolean;
  tabIndex: number;
}) {
  const { t, i18n } = useTranslation("chat");
  useEmojiNames(i18n.language);
  const [expanded, setExpanded] = useState(false);
  const [picking, setPicking] = useState(false);
  const addWrap = useRef<HTMLSpanElement>(null);
  const reactions = message.reactions;
  if (reactions.length === 0 && !picking) return null;
  const hidden = expanded ? 0 : Math.max(0, reactions.length - VISIBLE_CHIPS);
  const shown = hidden > 0 ? reactions.slice(0, VISIBLE_CHIPS) : reactions;
  const summary = reactions
    .map((r) => `${emojiName(r.emoji, i18n.language)} ${String(r.count)}`)
    .join(", ");
  return (
    <div
      className="reaction-chips"
      role="group"
      aria-label={t("reactions.group", { list: summary })}
    >
      {shown.map((reaction) => (
        <Chip
          key={reaction.emoji}
          message={message}
          reaction={reaction}
          serverId={serverId}
          connected={connected}
          tabIndex={tabIndex}
        />
      ))}
      {hidden > 0 ? (
        <button
          type="button"
          className="reaction-chip reaction-chip--more"
          tabIndex={tabIndex}
          aria-expanded={false}
          aria-label={t("reactions.showMore", { count: hidden })}
          onClick={() => {
            setExpanded(true);
          }}
        >
          +{hidden}
        </button>
      ) : null}
      {expanded && reactions.length > VISIBLE_CHIPS ? (
        <button
          type="button"
          className="reaction-chip reaction-chip--more"
          tabIndex={tabIndex}
          aria-expanded={true}
          onClick={() => {
            setExpanded(false);
          }}
        >
          {t("reactions.showFewer")}
        </button>
      ) : null}
      {canAdd ? (
        <span className="reaction-chip-wrap" ref={addWrap}>
          <button
            type="button"
            className="reaction-chip reaction-chip--add"
            tabIndex={tabIndex}
            aria-label={t("reactions.react")}
            data-tooltip={t("reactions.react")}
            aria-expanded={picking}
            onClick={() => {
              setPicking((p) => !p);
            }}
          >
            <AddReactionIcon />
          </button>
          {picking ? (
            <ReactionPicker
              message={message}
              serverId={serverId}
              anchor={addWrap}
              side="top"
              align="start"
              onClose={() => {
                setPicking(false);
              }}
            />
          ) : null}
        </span>
      ) : null}
    </div>
  );
}
