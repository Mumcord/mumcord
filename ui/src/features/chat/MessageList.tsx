/**
 * Scrollable message list (FR-1.48a): grouped messages (avatar, name and time once per group,
 * text indented after the avatar) or a compact one-line layout, day separators, sanitized bodies,
 * scroll-back paging, messages synced from other Mumcord users marked with their origin, a kept
 * reading position when messages are inserted above (FR-1.60b), a "Jump to newest" button and a
 * single Tab stop with arrow-key navigation between messages. Links open only on click.
 * Every message can be replied to (FR-2.60: hover button, context menu or R); a reply shows a
 * compact header with the quote that jumps to the original while it is loaded.
 */
import { ChatDecoration } from "../plugins/badges";
import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ClipboardEvent,
  type KeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { openSettingsSection } from "../settings/settingsOpener";
import { useT } from "../../i18n/useT";
import { getApi, type ChatDisplay, type ChatMessage } from "../../api";
import { useServerSelector } from "../channels";
import { useShownServerId } from "../channels/serverStore";
import { readingKey, useReadingMark } from "../readAloud/readAloudStore";
import { ReadingState } from "../readAloud/ReadingState";
import { isFromServer } from "./serverSender";
import { MumcordBadge } from "../channels/MumcordBadge";
import {
  Avatar,
  clickPerson,
  doubleClickPerson,
  openPersonMenu,
  pinPerson,
  pointerDownOnPerson,
  previewOnFocus,
  ProfilePreviewTrigger,
  releasePreview,
  requestPreview,
} from "../members";
import { useMessageWindow } from "./messageWindow";
import {
  conversationKey,
  insertByTime,
  OUTGOING_PREFIX,
  renderKey,
  type ConversationLog,
  type OutgoingSend,
} from "./chatStore";
import { daysAgo, messageLayout } from "./grouping";
import { firstVisibleIndex, pinnedIndex } from "./pinnedAuthor";
import { useCodeBlockActions } from "./useCodeBlockActions";
import { useHighlightedCode } from "./highlight";
import { emojify, useEmojiHtml } from "../emoji/emojify";
import { hideShownLinks, useInlineShown } from "./inlineLinks";
import { fullImageSource } from "./fullImage";
import { FullImageBars } from "./FullImageBars";
import { HistoryImageHints } from "./HistoryImageHints";
import { PLACEHOLDER_CLASS } from "./historyImages";
import { PendingChangeLine } from "./PendingChangeLine";
import { showReportedMessage } from "./reportedChange";
import { SendFailure } from "./SendFailure";
import { findThemeCode } from "../../theme/shareCodec";
import { ThemeCard } from "./ThemeCard";
import { extractCards } from "./cards";
import { MessageCards } from "./MessageCard";
import { FileCardView } from "../files/cards/FileCardView";
import { useSharedTheme, withoutThemeShare } from "./sharedTheme";
import { ImageViewer, type ViewerImage } from "./ImageViewer";
import { LinkPreviews } from "./LinkPreviewCard";
import { linkMentions, MENTION_CLASS, mentionPeopleOf } from "./mentionChips";
import { CHANNEL_MENTION_CLASS, linkChannelMentions, mentionableChannels } from "./channelMentions";
import { ChannelMentionMenu } from "./ChannelMentionMenu";
import { originalSrc } from "./displaySrc";
import { imageName, type ImageClickHandler } from "./links";
import { openInBrowser, openLink } from "./openLink";
import { canonicalVideoUrl } from "./videoLink";
import { useIsMention } from "./ownMention";
import { ContextMenu, type MenuItem, type MenuPosition } from "../../components/ContextMenu";
import {
  findOriginal,
  messageText,
  parseReply,
  quoteFor,
  replyOf,
  snippet,
  type ReplyQuote,
} from "./reply";
import type { QuoteTarget } from "./quoteKeys";
import { EditedMarker } from "./EditedMarker";
import { NO_OWN_ACTIONS, type EditOffer, type OwnActions } from "./ownActions";
import { SAFE_LINK, sanitizeHtml } from "./sanitize";
import { ImageMenu, type ImageMenuState } from "./ImageMenu";
import { isCopyShortcut, selectedText } from "./selectionText";
import { revealDone, usePendingReveal } from "./reveal";
import { CollapsedMessage } from "../blocking/CollapsedMessage";
import { LeadingPluginCards, PluginLine } from "../plugins/chat";
import type { PrivateLine } from "./privateLines";
import { EmojiText } from "../emoji/EmojiText";
import { QuickReactions } from "./reactions/QuickReactions";
import { AddReactionIcon, ReactionChips } from "./reactions/ReactionChips";
import { ReactionsDialog } from "./reactions/ReactionsDialog";
import {
  canReact,
  openQuickRow,
  openReactionsDialog,
  useReactionsOpen,
} from "./reactions/reactionActions";

/** Within this distance of the top, older history is loaded; of the bottom, new messages scroll. */
const EDGE_PX = 48;
/** How long the original of a reply stays highlighted after jumping to it. */
const HIGHLIGHT_MS = 2000;

export interface MessageListProps {
  log: ConversationLog;
  /** Accessible name of the list, e.g. "Messages in Lobby". */
  label: string;
  onLoadOlder: () => void;
  /**
   * Asks other Mumcord users for earlier messages once the local history is exhausted
   * (FR-1.60); without it, there is no "Load earlier messages" button.
   */
  onSyncEarlier?: (() => void) | undefined;
  /**
   * Senders and mention chips react to clicks (pinned card, double click opens the private chat,
   * FR-1.62); without it, sender names are plain text.
   */
  clickablePeople?: boolean | undefined;
  /** Cozy (avatars, grouped) or compact (one line per message). */
  display?: ChatDisplay;
  /** Avatar image of a message's sender, `null` for the initials fallback. */
  avatarFor?: (message: ChatMessage) => string | null;
  /** Show preview cards for links (FR-1.49); off means plain links and no requests. */
  linkPreviews?: boolean;
  /**
   * Starts a reply to a message (FR-2.60), which is handed over with its quote; without it,
   * messages offer no reply action.
   */
  onReply?: ((quote: ReplyQuote, message: ChatMessage) => void) | undefined;
  /**
   * By the id of a reply: the edited or deleted message it quotes an earlier version of
   * (FR-21.40). Its header then shows the current text, or that the message was deleted.
   */
  quoteTargets?: ReadonlyMap<string, QuoteTarget> | undefined;
  /**
   * Which of Edit and Delete a message offers (spec 21, FR-21.1); without it, no message offers
   * either.
   */
  ownActions?: ((message: ChatMessage) => OwnActions) | undefined;
  /** Starts editing an own message in the message field; without it, there is no Edit action. */
  onEdit?: ((message: ChatMessage) => void) | undefined;
  /**
   * Asks to delete an own message; whoever handles it confirms with the user first. Without it,
   * there is no Delete action.
   */
  onDelete?: ((message: ChatMessage) => void) | undefined;
  /** The message being edited in the message field: it is highlighted. */
  editingId?: string | null | undefined;
  /**
   * The reply or edit strip lies over the list's bottom edge (#1111): the list gets room below
   * the newest message so it can still be scrolled above the strip, without moving on open.
   */
  stripOpen?: boolean | undefined;
  /** The message the Up arrow in the empty message field edits: its Edit tooltip shows the key. */
  editShortcutId?: string | null | undefined;
  /** Identifies the conversation (and its server); a newly shown one draws its newest first. */
  listKey?: string;
  /**
   * Ids of messages from blocked users drawn collapsed (issue #140) until the user shows one.
   */
  collapsedIds?: ReadonlySet<string> | undefined;
  /**
   * Lines only this user sees: the result of an admin command (Epic 4, issue #378, FR-10.61). They
   * sit in the timeline at their time and are never sent to the server.
   */
  privateLines?: readonly PrivateLine[] | undefined;
}

/** Messages drawn when a conversation is shown, and drawn more each time the user scrolls up. */
const MESSAGE_WINDOW = 30;

/** Banner height assumed before it has been rendered once. */
const PINNED_BANNER_FALLBACK_PX = 36;

const noAvatar = (): null => null;

/**
 * Sanitized message HTML with highlighted code, plus preview cards for its links when enabled.
 * Its links are Tab stops only while the message is the active one.
 */
interface BodyProps {
  message: ChatMessage;
  tabIndex: number;
  previews: boolean;
  onImageClick: ImageClickHandler;
  clickablePeople: boolean;
  /** Scrolls to the original of a reply; `null` when it is not in the loaded history. */
  onJump: (() => void) | null;
  /** The quoted message was deleted: the reply header says so instead of the quoted words. */
  quoteGone: boolean;
  /** The current text of the quoted message when it was edited since; `null` otherwise. */
  quoteText: string | null;
  /** Copies a card link (issue #419); the same path the link menu uses, with its confirmation. */
  onCopy: (text: string) => void;
}

/** The `#Channel` chip an event happened on, with the channels it stands for (issue #643). */
function channelChipOf(target: EventTarget): { chip: HTMLElement; ids: number[] } | null {
  const chip =
    target instanceof Element ? target.closest<HTMLElement>(`.${CHANNEL_MENTION_CLASS}`) : null;
  if (!chip) return null;
  const ids = (chip.dataset["channelIds"] ?? "")
    .split(",")
    .map(Number)
    .filter((id) => Number.isInteger(id) && id >= 0);
  return ids.length === 0 ? null : { chip, ids };
}

/** The mention chip an event happened on, with the person it stands for. */
function chipOf(target: EventTarget): { chip: HTMLElement; session: number; name: string } | null {
  const chip = target instanceof Element ? target.closest<HTMLElement>(`.${MENTION_CLASS}`) : null;
  const session = Number(chip?.dataset["mentionSession"]);
  if (!chip || Number.isNaN(session)) return null;
  return { chip, session, name: chip.dataset["mentionName"] ?? "" };
}

// A message that is only a theme share line has nothing left to show; no empty box then.
function isBlank(html: string): boolean {
  const probe = document.createElement("div");
  probe.innerHTML = html;
  return probe.textContent.trim() === "" && probe.querySelector("img, video, audio, svg") === null;
}

/** The quote of a reply (FR-2.60), shown as plain text; a button when the original is loaded. */
function ReplyHeader({
  quote,
  onJump,
  tabIndex,
  gone,
  current,
}: {
  quote: ReplyQuote;
  onJump: (() => void) | null;
  tabIndex: number;
  /** The quoted message was deleted: its words are not displayed any more (FR-21.40). */
  gone: boolean;
  /** What the quoted message says now, when it was edited since the reply. */
  current: string | null;
}) {
  const { t } = useTranslation("chat");
  const content = (
    <>
      <ReplyIcon size={14} />
      <span className="visually-hidden">{t("reply.replyTo")}</span>{" "}
      <span className="chat-reply__name">
        <EmojiText text={quote.name} />
      </span>{" "}
      {gone ? (
        <span className="chat-reply__text chat-reply__text--gone">{t("delete.placeholder")}</span>
      ) : (
        <span className="chat-reply__text">
          <EmojiText text={current ?? quote.snippet} />
        </span>
      )}
    </>
  );
  return onJump ? (
    <button
      type="button"
      className="chat-reply chat-reply--jump"
      tabIndex={tabIndex}
      data-tooltip={t("reply.jump")}
      onClick={onJump}
    >
      {content}
      <span className="visually-hidden">. {t("reply.jump")}</span>
    </button>
  ) : (
    <div className="chat-reply">{content}</div>
  );
}

function ReplyIcon({ size }: { size: number }) {
  return (
    <svg viewBox="0 0 24 24" width={size} height={size} aria-hidden="true" focusable="false">
      <path
        d="M9 14L4 9l5-5M4 9h10a6 6 0 016 6v4"
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

/** A file offer shows its card instead of the plain line official clients see (FR-7.19). */
/** Pencil and bin of the hover row, drawn like the reply arrow next to them. */
const EDIT_ICON = "M12 20h9M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4z";
const DELETE_ICON = "M3 6h18M8 6V4h8v2M6 6l1 14h10l1-14M10 11v6M14 11v6";

function ActionIcon({ d }: { d: string }) {
  return (
    <svg viewBox="0 0 24 24" width={16} height={16} aria-hidden="true" focusable="false">
      <path
        d={d}
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

function Body(props: BodyProps) {
  const { message } = props;
  if (message.deletedAt !== null) {
    return (
      <DeletedBody
        reportedBy={message.reported?.kind === "deletion" ? message.reported.by : null}
        author={message.senderName}
        tabIndex={props.tabIndex}
      />
    );
  }
  return message.file === null ? <TextBody {...props} /> : <FileCardView card={message.file} />;
}

/**
 * What is left of a deleted message (FR-21.37): its row stays, the text is replaced. A message
 * only reported as deleted by someone else's history (FR-21.19) looks the same; its tooltip
 * names who reported it, and the context menu can show it again (FR-21.20).
 */
function DeletedBody({
  reportedBy,
  author,
  tabIndex,
}: {
  reportedBy: string | null;
  author: string;
  tabIndex: number;
}) {
  const { t } = useTranslation("chat");
  const reported =
    reportedBy === null
      ? {}
      : {
          tabIndex,
          "data-tooltip": t("delete.reportedTooltip", { holder: reportedBy, author }),
          "data-tooltip-placement": "right",
        };
  return (
    <div className="chat-message__body">
      <p>
        <span className="chat-message__deleted" {...reported}>
          <svg viewBox="0 0 24 24" width={14} height={14} aria-hidden="true" focusable="false">
            <path
              d={DELETE_ICON}
              fill="none"
              stroke="currentColor"
              strokeWidth="2"
              strokeLinecap="round"
              strokeLinejoin="round"
            />
          </svg>
          {t("delete.placeholder")}
        </span>
      </p>
    </div>
  );
}

function TextBody({
  message,
  tabIndex,
  previews,
  onImageClick,
  clickablePeople,
  onJump,
  quoteGone,
  quoteText,
  onCopy,
}: BodyProps) {
  const { t } = useTranslation("chat");
  const html = message.body;
  const ref = useRef<HTMLDivElement>(null);
  // Cards (issue #72) render on their own below the text, like the theme card.
  const extracted = useMemo(() => extractCards(sanitizeHtml(html)), [html]);
  const sanitizedHtml = useHighlightedCode(extracted.rest);
  // A reply shows its quote as a header; the rest is the message itself.
  const reply = useMemo(() => parseReply(sanitizedHtml), [sanitizedHtml]);
  const cleaned = reply?.rest ?? sanitizedHtml;
  const inlineShown = useInlineShown(message.id);
  const serverId = useShownServerId();
  const users = useServerSelector((state) => state.users);
  const serverChannels = useServerSelector((state) => state.channels);
  const channelChoices = useMemo(() => mentionableChannels(serverChannels), [serverChannels]);
  // The menu of a `#Channel` chip (issue #643).
  const [channelMenu, setChannelMenu] = useState<{
    ids: number[];
    menu: MenuPosition;
  } | null>(null);
  // A link whose image is shown below gives way to the image (QA.43).
  const sharedTheme = useSharedTheme(cleaned);
  // The theme card replaces the raw share text (FR-2.16); an unusable code stays visible.
  const shown = useMemo(() => {
    const code = sharedTheme === null ? null : findThemeCode(cleaned);
    return code === null ? cleaned : withoutThemeShare(cleaned, code);
  }, [cleaned, sharedTheme]);
  const withoutLinks = useMemo(
    () => (previews ? hideShownLinks(shown, inlineShown) : shown),
    [shown, inlineShown, previews],
  );
  // Mentions of people on the server become chips; added after sanitizing, from text nodes only.
  const sanitized = useMemo(
    () =>
      linkChannelMentions(
        linkMentions(withoutLinks, mentionPeopleOf(users), (name) =>
          t("mention.chipLabel", { name }),
        ),
        channelChoices,
        (name) => t("channelMention.chipLabel", { name }),
      ),
    [withoutLinks, users, channelChoices, t],
  );
  useEffect(() => {
    for (const chip of ref.current?.querySelectorAll(
      `.${MENTION_CLASS}, .${CHANNEL_MENTION_CLASS}`,
    ) ?? []) {
      chip.setAttribute("tabindex", String(tabIndex));
    }
    for (const link of ref.current?.querySelectorAll("a") ?? []) {
      link.tabIndex = tabIndex;
    }
    // Synced images still on their way: a sized box, announced as loading (FR-1.60f).
    for (const placeholder of ref.current?.querySelectorAll(`.${PLACEHOLDER_CLASS}`) ?? []) {
      placeholder.setAttribute("role", "img");
      placeholder.setAttribute("aria-label", t("historyImage.loading"));
    }
    // Images sent inside the message open the viewer; the click is handled on the list.
    for (const image of ref.current?.querySelectorAll("img") ?? []) {
      image.tabIndex = tabIndex;
      // A native drag would serialise the whole data: URL into the drag payload and freeze WebKitGTK.
      image.draggable = false;
      image.setAttribute("role", "button");
      image.setAttribute("aria-label", t("image.viewMessage", { name: message.senderName }));
      // The viewer fetches a full image from the message's sender (FR-1.60c).
      if (message.senderSession !== null)
        image.dataset["senderSession"] = String(message.senderSession);
      if (message.senderCertHash !== null) image.dataset["senderCert"] = message.senderCertHash;
    }
  }, [sanitized, tabIndex, t, message.senderName, message.senderSession, message.senderCertHash]);
  const codeActions = useCodeBlockActions(ref, sanitized, tabIndex);
  // Emoji pictures last, after every step that reads the text (spec 27 FR-27.21).
  const emojiHtml = useEmojiHtml(sanitized);
  const body = isBlank(sanitized) ? null : (
    // Delegated handlers for the mention chips inside the sanitized HTML; keyboard use is below.
    // eslint-disable-next-line jsx-a11y/no-static-element-interactions
    <div
      ref={ref}
      className="chat-message__body"
      dangerouslySetInnerHTML={{ __html: emojiHtml }}
      onPointerOver={(event) => {
        const hit = chipOf(event.target);
        if (hit && event.pointerType !== "touch") {
          requestPreview(hit.session, hit.chip, undefined, hit.name);
        }
      }}
      onPointerOut={(event) => {
        const hit = chipOf(event.target);
        const into = event.relatedTarget instanceof Node ? event.relatedTarget : null;
        if (hit && !hit.chip.contains(into) && event.pointerType !== "touch") releasePreview();
      }}
      onPointerDown={(event) => {
        const hit = chipOf(event.target);
        if (hit) pointerDownOnPerson(hit.session, hit.name);
      }}
      onFocus={(event) => {
        const hit = chipOf(event.target);
        if (hit) previewOnFocus(hit.session, hit.chip, event.target, hit.name);
      }}
      onBlur={(event) => {
        if (chipOf(event.target)) releasePreview();
      }}
      onClick={(event) => {
        const channel = channelChipOf(event.target);
        if (channel) {
          setChannelMenu({
            ids: channel.ids,
            menu: { x: event.clientX, y: event.clientY, opener: channel.chip },
          });
          return;
        }
        const hit = chipOf(event.target);
        if (hit && clickablePeople) clickPerson(event.detail, hit.session, hit.chip, hit.name);
      }}
      onDoubleClick={(event) => {
        const hit = chipOf(event.target);
        if (hit && clickablePeople) doubleClickPerson(hit.session, hit.name);
      }}
      onContextMenu={(event) => {
        const channel = channelChipOf(event.target);
        if (channel) {
          event.preventDefault();
          const rect = channel.chip.getBoundingClientRect();
          const keyboard = event.clientX === 0 && event.clientY === 0;
          setChannelMenu({
            ids: channel.ids,
            menu: {
              x: keyboard ? rect.left : event.clientX,
              y: keyboard ? rect.bottom : event.clientY,
              opener: channel.chip,
            },
          });
          return;
        }
        const hit = chipOf(event.target);
        if (!hit) return;
        event.preventDefault();
        const rect = hit.chip.getBoundingClientRect();
        const keyboard = event.clientX === 0 && event.clientY === 0;
        openPersonMenu({
          session: hit.session,
          name: hit.name,
          x: keyboard ? rect.left : event.clientX,
          y: keyboard ? rect.bottom : event.clientY,
          opener: hit.chip,
        });
      }}
      onKeyDown={(event) => {
        const channel = channelChipOf(event.target);
        if (
          channel &&
          event.target === channel.chip &&
          (event.key === "Enter" || event.key === " ")
        ) {
          event.preventDefault();
          event.stopPropagation();
          const rect = channel.chip.getBoundingClientRect();
          setChannelMenu({
            ids: channel.ids,
            menu: { x: rect.left, y: rect.bottom, opener: channel.chip },
          });
          return;
        }
        const hit = chipOf(event.target);
        if (!hit || event.target !== hit.chip) return;
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          event.stopPropagation();
          if (clickablePeople) pinPerson(hit.session, hit.chip, hit.name);
        }
      }}
    />
  );
  return (
    <PluginLine message={message}>
      {channelMenu !== null && (
        <ChannelMentionMenu
          channelIds={channelMenu.ids}
          menu={channelMenu.menu}
          onClose={() => {
            setChannelMenu(null);
          }}
        />
      )}
      {reply ? (
        <ReplyHeader
          quote={reply.quote}
          onJump={quoteGone ? null : onJump}
          tabIndex={tabIndex}
          gone={quoteGone}
          current={quoteText}
        />
      ) : null}
      {body}
      {codeActions}
      <MessageCards
        cards={extracted.cards}
        tabIndex={tabIndex}
        previews={previews}
        onImageClick={onImageClick}
      />
      <FullImageBars html={cleaned} />
      <HistoryImageHints html={cleaned} serverId={serverId} tabIndex={tabIndex} />
      <ThemeCard html={cleaned} tabIndex={tabIndex} />
      <LinkPreviews
        messageId={message.id}
        dismissed={message.dismissedPreviews}
        html={cleaned}
        body={html}
        linkPreviews={previews}
        tabIndex={tabIndex}
        onImageClick={onImageClick}
        onCopy={onCopy}
      />
    </PluginLine>
  );
}

export function MessageList({
  log,
  label,
  onLoadOlder,
  onSyncEarlier,
  clickablePeople = false,
  display = "cozy",
  avatarFor = noAvatar,
  linkPreviews = false,
  onReply,
  ownActions,
  onEdit,
  onDelete,
  editingId = null,
  stripOpen = false,
  editShortcutId = null,
  quoteTargets,
  listKey = "",
  collapsedIds,
  privateLines,
}: MessageListProps) {
  const { t, i18n } = useTranslation("chat");
  const connected = useServerSelector((state) => state.connected);
  const reactionsDialog = useReactionsOpen().dialog;
  // Own messages not confirmed yet show greyed (FR-2.74) at their send time, where they stay once
  // confirmed, even when others write meanwhile (issue #379).
  const outgoing = log.outgoing;
  const allMessages = useMemo(() => {
    let list: readonly ChatMessage[] = log.messages;
    if (outgoing?.length)
      list = insertByTime(
        list,
        outgoing.map((item) => item.message),
      );
    // A command's result line belongs at the time it happened, among the real messages.
    if (privateLines?.length)
      list = insertByTime(
        list,
        privateLines.map((line) => line.message),
      );
    return list;
  }, [log.messages, outgoing, privateLines]);
  const {
    shown: messages,
    hidden,
    showOlder,
  } = useMessageWindow(allMessages, listKey, MESSAGE_WINDOW);
  // Loaded messages not drawn yet come first, then older history.
  const canLoadOlder = hidden > 0 || (log.hasMore && !log.loading);
  const loadOlder = () => {
    if (hidden > 0) showOlder();
    else onLoadOlder();
  };
  const outgoingById = useMemo(
    () => new Map((outgoing ?? []).map((item) => [item.message.id, item])),
    [outgoing],
  );
  // Which rows of this list are the admin's own results, and the note under each one.
  const privateNotes = useMemo(
    () => new Map((privateLines ?? []).map((line) => [line.message.id, line.note])),
    [privateLines],
  );
  const scrollRef = useRef<HTMLDivElement>(null);
  const itemRefs = useRef<(HTMLLIElement | null)[]>([]);
  const bannerRef = useRef<HTMLDivElement>(null);
  const [pinned, setPinned] = useState<number | null>(null);
  const atBottom = useRef(true);
  // How far above the list's end "the bottom" is: the room left under the newest message while the
  // reply or edit strip lies over the list (#1111). A reader at the bottom when the strip opens
  // stays where they are, and following new content keeps that distance instead of jumping to the end.
  const bottomGap = useRef(0);
  // The message at the top of the view and its distance from the list's top edge, kept in place
  // when messages are inserted above it.
  const anchor = useRef<{ id: string; offset: number } | null>(null);
  const newestId = useRef<string | undefined>(undefined);
  const shownKey = useRef(listKey);
  // Scrolled away from the latest message, and how many arrived below since then.
  const [away, setAway] = useState(false);
  const [unseen, setUnseen] = useState(0);
  const [focusIndex, setFocusIndex] = useState<number | null>(null);
  const [viewer, setViewer] = useState<{ images: ViewerImage[]; index: number } | null>(null);
  // Where focus returns when the viewer closes: the clicked image (or its button).
  const viewerOpener = useRef<HTMLElement | null>(null);
  const layout = useMemo(() => messageLayout(messages), [messages]);
  // `selection` is the text selected when the menu opened: clicking an item may clear it.
  const [menu, setMenu] = useState<(MenuPosition & { index: number; selection: string }) | null>(
    null,
  );
  const [linkMenu, setLinkMenu] = useState<
    (MenuPosition & { url: string; selection: string }) | null
  >(null);
  const [imageMenu, setImageMenu] = useState<
    (ImageMenuState & { image: HTMLImageElement | null }) | null
  >(null);
  const [copyNote, setCopyNote] = useState<string | null>(null);
  // The original of a reply that was jumped to, highlighted for a moment.
  const [highlighted, setHighlighted] = useState<string | null>(null);
  // Collapsed messages of blocked users the user chose to show.
  const [shownBlocked, setShownBlocked] = useState<ReadonlySet<string>>(() => new Set());
  const serverName = t("list.server");
  const imageLabel = t("reply.image");
  // Each message's sender as shown; the server's own messages have no sender name (FR-24.23).
  const names = useMemo(
    () => messages.map((m) => (isFromServer(m) ? serverName : m.senderName)),
    [messages, serverName],
  );
  // For each reply, where its original is in the loaded history.
  const originals = useMemo(() => {
    const nameAt = (index: number) => names[index] ?? "";
    return messages.map((message, index) => {
      const quote = replyOf(message)?.quote;
      return quote ? findOriginal(messages, index, quote, nameAt, imageLabel) : null;
    });
  }, [messages, names, imageLabel]);
  // Replies that quote an earlier version of an edited or deleted message (FR-21.40): where the
  // message is now and what it says now.
  const quoted = useMemo(() => {
    if (quoteTargets === undefined || quoteTargets.size === 0) return null;
    const indexOf = new Map(messages.map((message, index) => [message.id, index]));
    return messages.map((message) => {
      const target = quoteTargets.get(message.id);
      if (target === undefined) return null;
      if (target.deleted) return { gone: true, index: null, text: null };
      const index = indexOf.get(target.messageId);
      const original = index === undefined ? undefined : messages[index];
      // Not drawn (yet): the reply keeps the words it carries.
      if (index === undefined || original === undefined) return null;
      return { gone: false, index, text: snippet(messageText(original)) || imageLabel };
    });
  }, [messages, quoteTargets, imageLabel]);
  const time = useMemo(
    () => new Intl.DateTimeFormat(i18n.language, { hour: "2-digit", minute: "2-digit" }),
    [i18n.language],
  );
  const fullTime = useMemo(
    () => new Intl.DateTimeFormat(i18n.language, { dateStyle: "full", timeStyle: "short" }),
    [i18n.language],
  );
  const dayFormat = useMemo(
    () => new Intl.DateTimeFormat(i18n.language, { dateStyle: "long" }),
    [i18n.language],
  );
  const now = new Date();
  const dayLabel = (date: Date): string => {
    const ago = daysAgo(date, now);
    if (ago === 0) return t("list.today");
    if (ago === 1) return t("list.yesterday");
    return dayFormat.format(date);
  };
  const active = Math.min(focusIndex ?? messages.length - 1, messages.length - 1);

  // FR-2.62: a purely visual banner repeats the author of a tall message whose header scrolled out.
  function measurePinned() {
    const element = scrollRef.current;
    if (!element) return;
    const top = element.getBoundingClientRect().top;
    const height = bannerRef.current?.offsetHeight ?? PINNED_BANNER_FALLBACK_PX;
    const next = pinnedIndex(itemRefs.current, top, height);
    setPinned((current) => (current === next ? current : next));
  }

  function measureAnchor() {
    const element = scrollRef.current;
    if (!element) return;
    const top = element.getBoundingClientRect().top;
    const index = firstVisibleIndex(itemRefs.current, top);
    const item = itemRefs.current[index];
    const id = messages[index]?.id;
    anchor.current =
      item && id !== undefined ? { id, offset: item.getBoundingClientRect().top - top } : null;
  }

  // Follow new messages at the bottom; otherwise keep the message at the top of the view where it
  // was, whatever was inserted above it (older pages, synced history), and count new arrivals.
  useLayoutEffect(() => {
    const element = scrollRef.current;
    if (!element) return;
    itemRefs.current.length = messages.length;
    // Another conversation (or server) opens at its newest message, not where the last one was.
    if (listKey !== shownKey.current) {
      shownKey.current = listKey;
      atBottom.current = true;
      setAway(false);
      setUnseen(0);
    }
    const newest = messages[messages.length - 1]?.id;
    // The user just sent a message: show it, wherever they had scrolled to.
    const sent = newest !== newestId.current && newest?.startsWith(OUTGOING_PREFIX) === true;
    if (sent) {
      atBottom.current = true;
      setAway(false);
      setUnseen(0);
    }
    if (atBottom.current) {
      toBottom(element);
    } else {
      const kept = anchor.current;
      const item = kept ? itemRefs.current[messages.findIndex((m) => m.id === kept.id)] : null;
      if (kept && item) {
        const offset = item.getBoundingClientRect().top - element.getBoundingClientRect().top;
        element.scrollTop += offset - kept.offset;
      }
      const previous = messages.findIndex((m) => m.id === newestId.current);
      // Synced history is older than what the user saw arrive, so it is not "new".
      const arrived =
        previous < 0 ? 0 : messages.slice(previous + 1).filter((m) => m.syncedFrom === null).length;
      if (arrived > 0) setUnseen((count) => count + arrived);
    }
    newestId.current = newest;
    measureAnchor();
    // measureAnchor reads the same render's messages and refs.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [messages, listKey]);

  function toBottom(element: HTMLElement) {
    element.scrollTop = element.scrollHeight - element.clientHeight - bottomGap.current;
  }

  // Opening the strip adds room under the newest message without scrolling; closing it removes it.
  useLayoutEffect(() => {
    const element = scrollRef.current;
    if (!element) return;
    bottomGap.current =
      stripOpen && atBottom.current
        ? Math.max(0, element.scrollHeight - element.scrollTop - element.clientHeight)
        : 0;
  }, [stripOpen]);

  function jumpToNewest() {
    const element = scrollRef.current;
    if (!element) return;
    bottomGap.current = 0;
    element.scrollTop = element.scrollHeight;
    atBottom.current = true;
    setAway(false);
    setUnseen(0);
  }

  // Every image of the conversation in reading order: message images and external inline images.
  // Read from the DOM, so it is exactly what the user sees (dismissed cards are not included).
  const openViewer: ImageClickHandler = (_image, opener) => {
    openViewerAt(opener);
  };

  function openViewerAt(clicked: HTMLElement) {
    const root = scrollRef.current;
    if (!root) return;
    const clickedImage =
      clicked instanceof HTMLImageElement ? clicked : clicked.querySelector("img");
    const images: ViewerImage[] = [];
    let index = 0;
    for (const img of root.querySelectorAll<HTMLImageElement>(
      ".chat-message__body img:not(.emoji), .inline-image__img, .message-card__image img",
    )) {
      if (img === clickedImage) index = images.length;
      images.push({
        // Inline images show a blob: URL; the viewer saves from the data: URL behind it.
        src: originalSrc(img.currentSrc || img.src),
        url: img.dataset["imageUrl"],
        name: img.dataset["imageUrl"] ? imageName(img.dataset["imageUrl"]) : t("viewer.unnamed"),
        full: fullImageSource(img),
      });
    }
    viewerOpener.current = clicked;
    setViewer({ images, index });
  }

  function closeViewer() {
    setViewer(null);
    const opener = viewerOpener.current;
    // After the dialog is gone; the list may have re-rendered, so fall back to the message.
    setTimeout(() => {
      if (opener?.isConnected) opener.focus();
    }, 0);
  }

  // One delegated listener: links inside sanitized HTML open in the system browser on click.
  useEffect(() => {
    const element = scrollRef.current;
    if (!element) return;
    function onClick(event: MouseEvent) {
      const target = event.target instanceof Element ? event.target.closest("a") : null;
      if (!target || !element?.contains(target)) return;
      event.preventDefault();
      const href = target.getAttribute("href");
      if (href) {
        openLink(href).catch((error: unknown) => {
          console.error("Opening a link failed", error);
        });
      }
    }
    element.addEventListener("click", onClick);
    return () => {
      element.removeEventListener("click", onClick);
    };
  }, []);

  // Images load after render and grow the list; keep following the bottom by scrolling only the list.
  function onMediaLoad() {
    const element = scrollRef.current;
    if (element && atBottom.current) toBottom(element);
  }

  // Plugin cards render and grow after their message (async render, icons, web content), and the
  // list itself shrinks when the composer grows. A reader at the bottom stays there; one who
  // scrolled up is left where they are.
  useEffect(() => {
    const element = scrollRef.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const follow = () => {
      if (atBottom.current) toBottom(element);
    };
    const resizes = new ResizeObserver(follow);
    const observeChildren = () => {
      resizes.disconnect();
      resizes.observe(element);
      for (const child of element.children) resizes.observe(child);
    };
    // The list's direct children come and go (empty notice, message list, leading cards).
    const children = new MutationObserver(() => {
      observeChildren();
      follow();
    });
    observeChildren();
    children.observe(element, { childList: true });
    return () => {
      children.disconnect();
      resizes.disconnect();
    };
  }, []);

  function messageImage(target: EventTarget): HTMLImageElement | null {
    const image = target instanceof Element ? target.closest("img") : null;
    // Emoji pictures are text (spec 27 FR-27.21), never images to open.
    if (image?.classList.contains("emoji")) return null;
    return image?.closest(".chat-message__body") ? image : null;
  }

  function onListClick(event: ReactMouseEvent<HTMLDivElement>) {
    const image = messageImage(event.target);
    if (!image) return;
    event.preventDefault();
    openViewerAt(image);
  }

  function onListKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (isCopyShortcut(event) && copySelection(event.currentTarget)) {
      // The webview's own copy would put the text on the clipboard too. On X11 that makes two
      // owners take the clipboard in quick succession, and the engine's clipboard can then lose
      // the text it was just given: the paste comes out empty (#114). One writer avoids that.
      event.preventDefault();
      return;
    }
    if (event.key === "End" && event.ctrlKey && !event.defaultPrevented) {
      event.preventDefault();
      jumpToNewest();
      moveFocus(messages.length - 1);
      return;
    }
    if (event.key !== "Enter" && event.key !== " ") return;
    const image = messageImage(event.target);
    if (!image) return;
    event.preventDefault();
    event.stopPropagation();
    openViewerAt(image);
  }

  useEffect(measurePinned, [messages, display]);

  function onScroll() {
    const element = scrollRef.current;
    if (!element) return;
    const fromEnd = element.scrollHeight - element.scrollTop - element.clientHeight;
    atBottom.current = fromEnd - bottomGap.current < EDGE_PX;
    // A reader who scrolls further down, into the room under the strip, is followed from there.
    if (fromEnd < bottomGap.current) bottomGap.current = Math.max(0, fromEnd);
    setAway(!atBottom.current);
    if (atBottom.current) setUnseen(0);
    measureAnchor();
    measurePinned();
    if (element.scrollTop < EDGE_PX && canLoadOlder) loadOlder();
  }

  useEffect(() => {
    if (highlighted === null) return;
    const timer = setTimeout(() => {
      setHighlighted(null);
    }, HIGHLIGHT_MS);
    return () => {
      clearTimeout(timer);
    };
  }, [highlighted]);

  function reply(index: number) {
    const message = messages[index];
    // A deleted message has nothing left to answer (FR-21.37).
    if (!message || !onReply || message.deletedAt !== null) return;
    if (collapsedIds?.has(message.id) === true && !shownBlocked.has(message.id)) return;
    onReply(quoteFor(message, names[index] ?? "", imageLabel), message);
  }

  /** Edit and Delete as this list offers them on a message: only what it was given a handler for. */
  function offered(message: ChatMessage | undefined): OwnActions {
    if (message === undefined || ownActions === undefined) return NO_OWN_ACTIONS;
    const { edit, remove } = ownActions(message);
    return { edit: onEdit ? edit : null, remove: onDelete !== undefined && remove };
  }

  function edit(index: number) {
    const message = messages[index];
    if (message && offered(message).edit === "editable") onEdit?.(message);
  }

  function remove(index: number) {
    const message = messages[index];
    if (message && offered(message).remove) onDelete?.(message);
  }

  function jumpTo(index: number) {
    const item = itemRefs.current[index];
    const id = messages[index]?.id;
    if (!item || id === undefined) return;
    setFocusIndex(index);
    item.focus({ preventScroll: true });
    item.scrollIntoView({ block: "center" });
    setHighlighted(id);
  }

  useEffect(() => {
    if (copyNote === null) return;
    const timer = setTimeout(() => {
      setCopyNote(null);
    }, 2500);
    return () => {
      clearTimeout(timer);
    };
  }, [copyNote]);

  // Through the engine: the webview's own clipboard does not reach the desktop everywhere.
  function copyText(text: string, done: string | null, what: string) {
    getApi()
      .copyText(text)
      .then(
        () => {
          if (done !== null) setCopyNote(done);
        },
        (error: unknown) => {
          console.error(`Copying ${what} failed`, error);
          setCopyNote(t("copy.failed"));
        },
      );
  }

  const copySelectionItem = (selection: string) => ({
    label: t("copy.selection"),
    onSelect: () => {
      copyText(selection, t("copy.done"), "the selected text");
    },
  });

  /**
   * Copies the selected chat text through the engine, like the menu: plain text with line breaks,
   * without the hidden labels the browser would copy too. False when nothing in `root` is selected.
   */
  function copySelection(root: HTMLElement): boolean {
    const text = selectedText(window.getSelection(), root);
    if (text === "") return false;
    copyText(text, null, "the selected text");
    return true;
  }

  /** "Copy link" on a card's control (issue #419): the player cannot copy from its own page. */
  function copyCardLink(url: string) {
    copyText(url, t("linkMenu.copied"), "a card link");
  }

  // A copy the keyboard shortcut did not handle, such as the macOS Edit menu.
  function onCopy(event: ClipboardEvent<HTMLDivElement>) {
    const text = selectedText(window.getSelection(), event.currentTarget);
    if (text === "") return;
    event.preventDefault();
    event.clipboardData.setData("text/plain", text);
  }

  /** The image menu for a right-click (or the menu key) on a chat image; false elsewhere. */
  function openImageMenu(event: ReactMouseEvent<HTMLLIElement>, selection: string): boolean {
    const target = event.target instanceof Element ? event.target : null;
    // Inline external images and message-card images (also while loading or failed), or an
    // image sent inside the message.
    const holder = target?.closest<HTMLElement>(".inline-image, .message-card__image") ?? null;
    const img = holder ? holder.querySelector("img") : target ? messageImage(target) : null;
    const element = img ?? holder;
    if (!element) return false;
    event.preventDefault();
    const url = element.dataset["imageUrl"] ?? null;
    const rect = element.getBoundingClientRect();
    const keyboard = event.clientX === 0 && event.clientY === 0;
    setImageMenu({
      // Cards show a blob: URL; copying and saving work on the data: URL behind it.
      src: img ? originalSrc(img.currentSrc || img.src) : null,
      url,
      name: url === null ? t("viewer.unnamed") : imageName(url),
      fileName: url === null ? null : imageName(url),
      full: (img ? fullImageSource(img)?.reference : undefined) ?? null,
      selection,
      x: keyboard ? rect.left : event.clientX,
      y: keyboard ? rect.bottom : event.clientY,
      opener: img?.closest("button") ?? img ?? holder?.querySelector("button") ?? null,
      image: img,
    });
    return true;
  }

  function openMenu(index: number, event: ReactMouseEvent<HTMLLIElement>) {
    // Mention chips and names have their own menus.
    if (event.defaultPrevented) return;
    const selection = selectedText(window.getSelection(), scrollRef.current);
    if (openImageMenu(event, selection)) return;
    // A link has its own menu; this also keeps the webview's default one away. A card under the
    // message gets the same menu for its link, because the player cannot copy from the page it
    // runs in (issue #419).
    const source =
      event.target instanceof Element ? event.target.closest("a[href], [data-link-url]") : null;
    const raw =
      source === null
        ? null
        : (source.getAttribute("href") ?? source.getAttribute("data-link-url"));
    const url = raw?.trim() ?? "";
    if (source instanceof HTMLElement && url !== "" && SAFE_LINK.test(url)) {
      event.preventDefault();
      const rect = source.getBoundingClientRect();
      const keyboard = event.clientX === 0 && event.clientY === 0;
      setLinkMenu({
        url: source.hasAttribute("data-link-url") ? canonicalVideoUrl(url) : url,
        selection,
        x: keyboard ? rect.left : event.clientX,
        y: keyboard ? rect.bottom : event.clientY,
        opener: source,
      });
      return;
    }
    // With a selection the menu leads with Copy (#114); the webview's own menu would drop it.
    const own = offered(messages[index]);
    const canReply = onReply !== undefined && messages[index]?.deletedAt === null;
    const canShow = messages[index]?.reported?.kind === "deletion";
    if (!canReply && !canShow && selection === "" && own.edit === null && !own.remove) return;
    event.preventDefault();
    const rect = event.currentTarget.getBoundingClientRect();
    const keyboard = event.clientX === 0 && event.clientY === 0;
    setMenu({
      index,
      selection,
      x: keyboard ? rect.left : event.clientX,
      y: keyboard ? rect.top : event.clientY,
      opener: itemRefs.current[index] ?? null,
    });
  }

  // The rows are memoised, so they get one stable set of actions that always calls the latest
  // handlers instead of closures that change on every render.
  const latest = useRef({ reply, edit, remove, openMenu, jumpTo, openViewer, copyCardLink });
  useEffect(() => {
    latest.current = { reply, edit, remove, openMenu, jumpTo, openViewer, copyCardLink };
  });

  // Another feature asked to show a message (notification centre, #143): jump once it is here.
  const reveal = usePendingReveal();
  useEffect(() => {
    if (reveal === null) return;
    const index = messages.findIndex((message) => message.id === reveal);
    if (index < 0) return;
    latest.current.jumpTo(index);
    revealDone(reveal);
  }, [reveal, messages]);
  const itemActions = useMemo<MessageItemActions>(
    () => ({
      setRef: (index, element) => {
        itemRefs.current[index] = element;
      },
      reply: (index) => {
        latest.current.reply(index);
      },
      edit: (index) => {
        latest.current.edit(index);
      },
      remove: (index) => {
        latest.current.remove(index);
      },
      openMenu: (index, event) => {
        latest.current.openMenu(index, event);
      },
      jumpTo: (index) => {
        latest.current.jumpTo(index);
      },
      onImageClick: (image, opener) => {
        latest.current.openViewer(image, opener);
      },
      showBlocked: (id) => {
        setShownBlocked((before) => new Set(before).add(id));
      },
      copyLink: (url) => {
        latest.current.copyCardLink(url);
      },
    }),
    [],
  );

  /** "Add reaction" and "View reactions" of the context menu (spec 27 section 5.2). */
  function reactionMenuItems(message: ChatMessage | undefined): MenuItem[] {
    if (message === undefined) return [];
    const items: MenuItem[] = [];
    if (canReact(message, connected)) {
      items.push({
        label: t("reactions.react"),
        onSelect: () => {
          openQuickRow(message.id);
        },
      });
    }
    if (message.deletedAt === null && message.reactions.length > 0) {
      items.push({
        label: t("reactions.view"),
        onSelect: () => {
          openReactionsDialog(message.id);
        },
      });
    }
    return items;
  }

  /** "Edit message" and "Delete message" of the context menu, below "Reply". */
  function ownMenuItems(index: number): MenuItem[] {
    const own = offered(messages[index]);
    const items: MenuItem[] = [];
    if (own.edit !== null) {
      items.push({
        label: t("edit.action"),
        ...(own.edit === "unsupported" ? { disabled: true, hint: t("edit.unsupported") } : {}),
        onSelect: () => {
          edit(index);
        },
      });
    }
    if (own.remove) {
      items.push({
        label: t("delete.action"),
        danger: true,
        onSelect: () => {
          remove(index);
        },
      });
    }
    return items;
  }

  function moveFocus(index: number) {
    const next = Math.max(0, Math.min(index, messages.length - 1));
    setFocusIndex(next);
    itemRefs.current[next]?.focus();
  }

  function onKeyDown(event: KeyboardEvent<HTMLOListElement>) {
    if (event.target !== itemRefs.current[active]) return;
    switch (event.key) {
      case "ArrowUp":
        if (active === 0 && canLoadOlder) loadOlder();
        moveFocus(active - 1);
        break;
      case "ArrowDown":
        moveFocus(active + 1);
        break;
      case "Home":
        moveFocus(0);
        break;
      case "End":
        moveFocus(messages.length - 1);
        jumpToNewest();
        break;
      case "r":
      case "R":
        if (!onReply || event.ctrlKey || event.altKey || event.metaKey) return;
        reply(active);
        break;
      case "+": {
        // Opens the quick row of reactions (spec 27 section 5.2).
        const message = messages[active];
        if (message === undefined || !canReact(message, connected)) return;
        openQuickRow(message.id);
        break;
      }
      default:
        return;
    }
    event.preventDefault();
  }

  return (
    <>
      <div className="chat-list-frame">
        {/* Clicks on images sent inside messages open the viewer; keyboard users use Enter / Space. */}
        {/* eslint-disable-next-line jsx-a11y/no-static-element-interactions */}
        <div
          className={stripOpen ? "chat-list chat-list--strip-open" : "chat-list"}
          ref={scrollRef}
          onScroll={onScroll}
          onLoadCapture={onMediaLoad}
          onClick={onListClick}
          onKeyDown={onListKeyDown}
          onCopy={onCopy}
        >
          {hidden > 0 || log.hasMore ? (
            <button
              type="button"
              className="chat-list__older"
              disabled={!canLoadOlder}
              onClick={loadOlder}
            >
              {hidden === 0 && log.loading ? t("list.loading") : t("list.loadOlder")}
            </button>
          ) : onSyncEarlier && log.loaded && (log.syncing || log.syncEnd === undefined) ? (
            <button
              type="button"
              className="chat-list__older"
              disabled={log.syncing}
              aria-busy={log.syncing}
              onClick={onSyncEarlier}
            >
              {syncButtonLabel(log, t)}
            </button>
          ) : null}
          <SyncStatus log={log} />
          {log.loadFailed ? (
            <p className="chat-list__notice" role="status">
              {t("list.loadFailed")}
            </p>
          ) : null}
          <LeadingPluginCards listKey={listKey} loaded={log.loaded} messages={messages} />
          {messages.length === 0 ? (
            log.loaded ? (
              <p className="chat-list__empty">{t("empty")}</p>
            ) : (
              <p className="chat-list__notice">{t("list.loading")}</p>
            )
          ) : (
            // Arrow-key navigation lives on the list; each item is a focusable roving stop.
            // eslint-disable-next-line jsx-a11y/no-noninteractive-element-interactions
            <ol
              className="chat-list__items"
              data-display={display}
              aria-label={label}
              onKeyDown={onKeyDown}
              onFocus={(event) => {
                const focused: EventTarget = event.target;
                const index = itemRefs.current.findIndex((item) => item === focused);
                if (index >= 0) setFocusIndex(index);
              }}
            >
              {messages.map((message, index) => {
                const note = privateNotes.get(message.id);
                if (note !== undefined) {
                  return (
                    <PrivateMessage
                      key={renderKey(message.id)}
                      message={message}
                      note={note}
                      index={index}
                      day={layout[index]?.newDay ? dayLabel(new Date(message.sentAt)) : null}
                      time={time}
                      fullTime={fullTime}
                      tabIndex={index === active ? 0 : -1}
                      actions={itemActions}
                    />
                  );
                }
                return (
                  <MessageItem
                    key={renderKey(message.id)}
                    message={message}
                    index={index}
                    outgoing={outgoingById.get(message.id) ?? null}
                    start={layout[index]?.start ?? true}
                    day={layout[index]?.newDay ? dayLabel(new Date(message.sentAt)) : null}
                    display={display}
                    avatar={display === "cozy" && layout[index]?.start ? avatarFor(message) : null}
                    time={time}
                    fullTime={fullTime}
                    tabIndex={index === active ? 0 : -1}
                    clickablePeople={clickablePeople}
                    linkPreviews={linkPreviews}
                    senderName={names[index] ?? message.senderName}
                    highlighted={highlighted === message.id}
                    canReply={onReply !== undefined && message.deletedAt === null}
                    editOffer={offered(message).edit}
                    canDelete={offered(message).remove}
                    editing={editingId === message.id}
                    editShortcut={editShortcutId === message.id}
                    original={quoted?.[index]?.index ?? originals[index] ?? null}
                    quoteGone={quoted?.[index]?.gone ?? false}
                    quoteText={quoted?.[index]?.text ?? null}
                    collapsed={
                      collapsedIds?.has(message.id) === true && !shownBlocked.has(message.id)
                    }
                    actions={itemActions}
                  />
                );
              })}
            </ol>
          )}
        </div>
        {pinned !== null && messages[pinned] ? (
          <div className="chat-pinned" ref={bannerRef} aria-hidden="true">
            <Avatar
              name={names[pinned] ?? messages[pinned].senderName}
              src={avatarFor(messages[pinned])}
            />
            <span className="chat-pinned__name">
              {names[pinned] ?? messages[pinned].senderName}
            </span>
            <span className="chat-pinned__time">
              {time.format(new Date(messages[pinned].sentAt))}
            </span>
          </div>
        ) : null}
        {/* Over the list's bottom edge: the copy note centred left of "Jump to newest". Both stay inside
            the list, clear of the composer below it (issue #1103). */}
        <div className="chat-list-float">
          <p className="chat-link-copied" role="status" hidden={copyNote === null}>
            {copyNote ?? ""}
          </p>
          {away ? (
            <button
              type="button"
              className="chat-jump"
              aria-label={
                unseen > 0
                  ? t("list.jumpToNewestUnseen", { count: unseen })
                  : t("list.jumpToNewest")
              }
              aria-keyshortcuts="Control+End"
              onClick={jumpToNewest}
            >
              <span className="chat-jump__label">{t("list.jumpToNewest")}</span>
              {unseen > 0 ? (
                <span className="chat-jump__count" aria-hidden="true">
                  {unseen}
                </span>
              ) : null}
            </button>
          ) : null}
        </div>
      </div>
      {menu ? (
        <ContextMenu
          menu={menu}
          label={t("reply.menu", { name: names[menu.index] ?? "" })}
          onClose={() => {
            setMenu(null);
          }}
          items={[
            ...(menu.selection === "" ? [] : [copySelectionItem(menu.selection)]),
            ...reactionMenuItems(messages[menu.index]),
            ...(onReply && messages[menu.index]?.deletedAt === null
              ? [
                  {
                    label: t("reply.action"),
                    onSelect: () => {
                      reply(menu.index);
                    },
                  },
                ]
              : []),
            ...ownMenuItems(menu.index),
            ...(messages[menu.index]?.reported?.kind === "deletion"
              ? [
                  {
                    label: t("delete.show"),
                    onSelect: () => {
                      const message = messages[menu.index];
                      if (message) showReportedMessage(message.id, t);
                    },
                  },
                ]
              : []),
          ]}
        />
      ) : null}
      {reactionsDialog !== null
        ? (() => {
            const message = messages.find((m) => m.id === reactionsDialog);
            return message && message.reactions.length > 0 ? (
              <ReactionsDialog
                message={message}
                onClose={() => {
                  openReactionsDialog(null);
                }}
              />
            ) : null;
          })()
        : null}
      {linkMenu ? (
        <ContextMenu
          menu={linkMenu}
          label={t("linkMenu.label")}
          onClose={() => {
            setLinkMenu(null);
          }}
          items={[
            ...(linkMenu.selection === "" ? [] : [copySelectionItem(linkMenu.selection)]),
            {
              label: t("linkMenu.copy"),
              onSelect: () => {
                copyText(linkMenu.url, t("linkMenu.copied"), "a link");
              },
            },
            {
              label: t("linkMenu.open"),
              onSelect: () => {
                openInBrowser(linkMenu.url);
              },
            },
          ]}
        />
      ) : null}
      {imageMenu ? (
        <ImageMenu
          menu={imageMenu}
          onClose={() => {
            setImageMenu(null);
          }}
          onOpenViewer={
            imageMenu.image
              ? () => {
                  if (imageMenu.image?.isConnected) openViewerAt(imageMenu.image);
                }
              : undefined
          }
          copyText={copyText}
          notify={setCopyNote}
        />
      ) : null}
      {viewer ? (
        <ImageViewer
          images={viewer.images}
          index={viewer.index}
          onIndexChange={(index) => {
            setViewer({ ...viewer, index });
          }}
          onClose={closeViewer}
        />
      ) : null}
    </>
  );
}

/** The "Load earlier messages" button: busy with the holder's name, or "Try again" after a failure. */
function syncButtonLabel(log: ConversationLog, t: TFunction<"chat">): string {
  if (log.syncing && log.syncHolder !== undefined)
    return t("list.syncingFrom", { name: log.syncHolder });
  if (!log.syncing && log.syncFailed) return t("list.syncRetry");
  return t("list.loadEarlier");
}

/**
 * Progress and result of a history sync with other Mumcord users and history bots (FR-1.60;
 * the states of spec 16, section 5.1). The end states stand in for the button.
 */
function SyncStatus({ log }: { log: ConversationLog }) {
  const { t } = useTranslation(["chat", "settings"]);
  const parts: string[] = [];
  let ownLimit = false;
  if (log.syncing) {
    if (log.syncHolder === undefined) parts.push(t("list.syncing"));
    else if (log.syncFast !== true) {
      // Over a peer-to-peer link the busy button says it all (spec 16, section 5.1); only the
      // way through the server needs the hint and the count.
      parts.push(t("list.syncSlow", { name: log.syncHolder }));
      if (log.syncCount !== undefined && log.syncCount > 0)
        parts.push(t("list.syncSoFar", { count: log.syncCount }));
    }
  } else if (log.syncFailed) parts.push(t("list.syncFailed"));
  else {
    if (log.syncResult !== null && log.syncResult > 0)
      parts.push(t("list.syncAdded", { count: log.syncResult }));
    if (log.syncEnd === "ownLimit" && log.syncLimitDays !== undefined) {
      ownLimit = true;
      parts.push(
        t("list.syncOwnLimit", {
          age: t("settings:retention.days", { count: log.syncLimitDays }),
        }),
      );
    } else if (log.syncEnd === "holderLimit" && log.syncLimitHolder !== undefined) {
      parts.push(t("list.syncHolderLimit", { name: log.syncLimitHolder }));
    } else if (log.syncEnd !== undefined) parts.push(t("list.syncNone"));
  }
  return (
    <p className="chat-list__notice chat-list__sync" role="status" hidden={parts.length === 0}>
      {parts.join(" ")}
      {ownLimit ? (
        <>
          {" "}
          <button
            type="button"
            className="chat-list__link"
            onClick={() => {
              openSettingsSection("chat");
            }}
          >
            {t("list.syncOwnLimitSetting")}
          </button>
        </>
      ) : null}
    </p>
  );
}

/** What a row can do, by its position; one stable object so unchanged rows are not redrawn. */
interface MessageItemActions {
  setRef: (index: number, element: HTMLLIElement | null) => void;
  reply: (index: number) => void;
  edit: (index: number) => void;
  remove: (index: number) => void;
  openMenu: (index: number, event: ReactMouseEvent<HTMLLIElement>) => void;
  jumpTo: (index: number) => void;
  onImageClick: ImageClickHandler;
  showBlocked: (id: string) => void;
  /** "Copy link" on a card control or the card's menu (issue #419). */
  copyLink: (url: string) => void;
}

interface MessageItemProps {
  message: ChatMessage;
  index: number;
  start: boolean;
  /** Day separator label above this message, if it is the first of its day. */
  day: string | null;
  display: ChatDisplay;
  avatar: string | null;
  time: Intl.DateTimeFormat;
  fullTime: Intl.DateTimeFormat;
  tabIndex: number;
  clickablePeople: boolean;
  linkPreviews: boolean;
  /** The sender as shown (the server's name for server messages). */
  senderName: string;
  /** The original of a reply that was just jumped to. */
  highlighted: boolean;
  canReply: boolean;
  /** Edit as it is offered on this message (spec 21): usable, disabled with a reason, or not. */
  editOffer: EditOffer;
  canDelete: boolean;
  /** The message is being edited in the message field. */
  editing: boolean;
  /** The Up arrow in the empty message field edits this message. */
  editShortcut: boolean;
  /** Position of the reply's original in the loaded messages, if it is loaded. */
  original: number | null;
  /** The message this reply quotes was deleted (FR-21.40). */
  quoteGone: boolean;
  /** What the message this reply quotes says now, when it was edited since. */
  quoteText: string | null;
  actions: MessageItemActions;
  /** Set while the own message is not confirmed: sending, or failed with a reason. */
  outgoing: OutgoingSend | null;
  /** From a blocked user and not shown yet: only a placeholder with "Show" (issue #140). */
  collapsed: boolean;
}

/**
 * A line only its admin sees: the result of an admin command (Epic 4, issue #378, FR-10.35) with
 * the note that says who can see it (mockup `05-result-line`). It was never sent and is never
 * stored, and it carries none of a message's actions: there is nothing to reply to.
 */
const PrivateMessage = memo(function PrivateMessage({
  message,
  note,
  index,
  day,
  time,
  fullTime,
  tabIndex,
  actions,
}: {
  message: ChatMessage;
  note: string;
  index: number;
  day: string | null;
  time: Intl.DateTimeFormat;
  fullTime: Intl.DateTimeFormat;
  tabIndex: number;
  actions: MessageItemActions;
}) {
  const { i18n } = useTranslation();
  const itemRef = useCallback(
    (element: HTMLLIElement | null) => {
      actions.setRef(index, element);
    },
    [actions, index],
  );
  const when = new Date(message.sentAt);
  return (
    <li
      ref={itemRef}
      className="chat-message chat-message--start chat-message--private"
      tabIndex={tabIndex}
    >
      {day !== null ? <div className="chat-day">{day}</div> : null}
      <p className="chat-private">
        <span className="chat-private__time">{time.format(when)}</span>{" "}
        <span
          className="chat-private__text"
          dangerouslySetInnerHTML={{ __html: emojify(sanitizeHtml(message.body), i18n.language) }}
        />{" "}
        <span className="chat-private__note">{note}</span>
      </p>
      <span className="visually-hidden">{fullTime.format(when)}</span>
    </li>
  );
});

const MessageItem = memo(function MessageItem({
  message,
  index,
  outgoing,
  start,
  day,
  display,
  avatar,
  time,
  fullTime,
  tabIndex,
  clickablePeople,
  linkPreviews,
  senderName,
  highlighted,
  canReply,
  editOffer,
  canDelete,
  editing,
  editShortcut,
  original,
  quoteGone,
  quoteText,
  collapsed,
  actions,
}: MessageItemProps) {
  const t = useT("chat");
  const { onImageClick, copyLink } = actions;
  const element = useRef<HTMLLIElement | null>(null);
  const itemRef = useCallback(
    (li: HTMLLIElement | null) => {
      element.current = li;
      actions.setRef(index, li);
    },
    [actions, index],
  );
  const connected = useServerSelector((state) => state.connected);
  const reactable = canReact(message, connected) && !collapsed && outgoing === null;
  const quickOpen = useReactionsOpen().quickRow === message.id;
  const reactOpener = useRef<HTMLButtonElement>(null);
  const onReply =
    canReply && !collapsed
      ? () => {
          actions.reply(index);
        }
      : null;
  const onContextMenu = (event: ReactMouseEvent<HTMLLIElement>) => {
    // A collapsed message offers nothing that would show or copy its text.
    if (collapsed) return;
    actions.openMenu(index, event);
  };
  const onJump =
    original === null
      ? null
      : () => {
          actions.jumpTo(original);
        };
  const mentioned = useIsMention(message) && !collapsed;
  const shownServer = useShownServerId();
  const readingMark = useReadingMark(
    readingKey(shownServer ?? -1, conversationKey(message.conversation), message.id),
  );
  const reading =
    readingMark === null || collapsed ? null : (
      <ReadingState mark={readingMark} tabIndex={tabIndex} />
    );
  // An own edit that others do not see yet shows greyed like an unsent message (FR-21.33).
  const unsentEdit = message.pending?.kind === "edit" && message.pending.state !== "expired";
  const sentAt = new Date(message.sentAt);
  const session = message.senderSession;
  const fromServer = isFromServer(message);
  // Avatar and name of every sender open the preview and the context menu. Someone who left (or
  // history without a session) still gets them, limited to the stored name.
  const preview = (content: ReactNode) => (
    <ProfilePreviewTrigger session={session} name={senderName}>
      {content}
    </ProfilePreviewTrigger>
  );
  const senderUser = useServerSelector((state) =>
    session === null ? undefined : state.users.get(session),
  );
  const sender = fromServer ? (
    <span className="chat-message__sender chat-message__sender--server">
      <svg viewBox="0 0 24 24" width="14" height="14" aria-hidden="true" focusable="false">
        <path
          d="M4 5h16v6H4zM4 13h16v6H4zM8 8h.01M8 16h.01"
          fill="none"
          stroke="currentColor"
          strokeWidth="2"
          strokeLinecap="round"
        />
      </svg>{" "}
      {senderName}
    </span>
  ) : clickablePeople && session !== null ? (
    preview(
      <button
        type="button"
        className="chat-message__sender chat-message__sender--button"
        tabIndex={tabIndex}
        onClick={(event) => {
          clickPerson(event.detail, session, event.currentTarget, senderName);
        }}
        onDoubleClick={() => {
          doubleClickPerson(session, senderName);
        }}
      >
        {senderName}
        <MumcordBadge user={senderUser} />
        <ChatDecoration session={session} />
      </button>,
    )
  ) : (
    preview(
      <span className="chat-message__sender">
        {senderName}
        <MumcordBadge user={senderUser} />
        {session !== null && <ChatDecoration session={session} />}
      </span>,
    )
  );
  const origin =
    message.syncedFrom === null ? null : message.passedOn ? (
      // The holder did not see it live (spec 16 FR-16.52): the tooltip says so, reachable like
      // the "(edited)" marker.
      <span className="chat-message__origin">
        {/* Inline inside the block line, so the tooltip sits beside the words. */}
        <span
          tabIndex={tabIndex}
          data-tooltip={t("list.passedOnTooltip", { name: message.syncedFrom })}
          data-tooltip-placement="right"
        >
          {t("list.passedOn", { name: message.syncedFrom })}
        </span>
      </span>
    ) : (
      <span className="chat-message__origin">
        {t("list.syncedFrom", { name: message.syncedFrom })}
      </span>
    );
  const stamp = (className: string) => (
    <time className={className} dateTime={message.sentAt} data-tooltip={fullTime.format(sentAt)}>
      {time.format(sentAt)}
    </time>
  );
  const reportedEdit = message.reported?.kind === "edit";
  const edited =
    (message.editedAt !== null || reportedEdit) && message.deletedAt === null ? (
      <EditedMarker
        editedAt={message.editedAt}
        {...(reportedEdit ? { reportedAuthor: senderName } : {})}
        own={message.own}
        time={time}
        fullTime={fullTime}
        tabIndex={tabIndex}
      />
    ) : null;

  let row;
  if (collapsed) {
    // Nothing of the message itself, not even the name: only that one is hidden here.
    row = (
      <div className="chat-message__row">
        {display === "cozy" && (
          <div className="chat-message__gutter">
            {start ? <Avatar name={senderName} src={avatar} /> : null}
          </div>
        )}
        <div className="chat-message__content">
          <CollapsedMessage
            tabIndex={tabIndex}
            onShow={() => {
              actions.showBlocked(message.id);
            }}
          />
        </div>
      </div>
    );
  } else if (display === "compact") {
    row = (
      <div className="chat-message__row">
        {stamp("chat-message__time")} {edited} {sender}{" "}
        <Body
          message={message}
          tabIndex={tabIndex}
          previews={linkPreviews}
          onImageClick={onImageClick}
          clickablePeople={clickablePeople}
          onJump={onJump}
          quoteGone={quoteGone}
          quoteText={quoteText}
          onCopy={copyLink}
        />
        {origin}
        {reading}
      </div>
    );
  } else if (start) {
    row = (
      <div className="chat-message__row">
        <div className="chat-message__gutter">
          {preview(
            clickablePeople && session !== null ? (
              // Mouse shortcut only; the sender name next to it is the keyboard route.
              // eslint-disable-next-line jsx-a11y/click-events-have-key-events, jsx-a11y/no-static-element-interactions
              <span
                onClick={(event) => {
                  clickPerson(event.detail, session, event.currentTarget, senderName);
                }}
                onDoubleClick={() => {
                  doubleClickPerson(session, senderName);
                }}
              >
                <Avatar name={senderName} src={avatar} />
              </span>
            ) : (
              <Avatar name={senderName} src={avatar} />
            ),
          )}
        </div>
        <div className="chat-message__content">
          <div className="chat-message__header">
            {sender}
            {stamp("chat-message__time")}
            {edited}
          </div>
          <Body
            message={message}
            tabIndex={tabIndex}
            previews={linkPreviews}
            onImageClick={onImageClick}
            clickablePeople={clickablePeople}
            onJump={onJump}
            quoteGone={quoteGone}
            quoteText={quoteText}
            onCopy={copyLink}
          />
          {origin}
          {reading}
        </div>
      </div>
    );
  } else {
    // Grouped: the sender stays readable for screen readers; the time shows on hover/focus.
    row = (
      <div className="chat-message__row">
        <span className="chat-message__sender visually-hidden">{senderName} </span>
        <div className="chat-message__gutter">{stamp("chat-message__hover-time")}</div>
        {/* Without a header line the marker follows the text (spec 21, section 5.3). */}
        <div
          className={
            edited ? "chat-message__content chat-message__content--edited" : "chat-message__content"
          }
        >
          <Body
            message={message}
            tabIndex={tabIndex}
            previews={linkPreviews}
            onImageClick={onImageClick}
            clickablePeople={clickablePeople}
            onJump={onJump}
            quoteGone={quoteGone}
            quoteText={quoteText}
            onCopy={copyLink}
          />
          {edited}
          {origin}
          {reading}
        </div>
      </div>
    );
  }

  return (
    // Roving tab stop so screen-reader and keyboard users can step through messages; the
    // context menu is also reachable with the menu key, and R or the button replies.
    // eslint-disable-next-line jsx-a11y/no-noninteractive-element-interactions
    <li
      ref={itemRef}
      className={
        (start ? "chat-message chat-message--start" : "chat-message") +
        (mentioned ? " chat-message--mention" : "") +
        (highlighted ? " chat-message--highlight" : "") +
        (readingMark?.kind === "speaking" && !collapsed ? " chat-message--reading" : "") +
        (editing ? " chat-message--editing" : "") +
        (outgoing || unsentEdit ? " chat-message--pending" : "")
      }
      tabIndex={tabIndex}
      aria-keyshortcuts={[onReply ? "R" : "", reactable ? "+" : ""].join(" ").trim() || undefined}
      onContextMenu={onContextMenu}
    >
      {mentioned ? <span className="visually-hidden">{t("mention.mentionsYou")}. </span> : null}
      {day !== null ? <div className="chat-day">{day}</div> : null}
      {row}
      {outgoing?.error != null ? <SendFailure entry={outgoing} reason={outgoing.error} /> : null}
      {message.pending !== null && !collapsed ? (
        <PendingChangeLine messageId={message.id} pending={message.pending} />
      ) : null}
      {!collapsed && message.deletedAt === null && shownServer !== null ? (
        <ReactionChips
          message={message}
          serverId={shownServer}
          connected={connected}
          canAdd={reactable}
          tabIndex={tabIndex}
        />
      ) : null}
      {quickOpen && reactable && shownServer !== null ? (
        <QuickReactions
          message={message}
          serverId={shownServer}
          opener={reactOpener}
          onClose={() => {
            openQuickRow(null);
            element.current?.focus();
          }}
        />
      ) : null}
      {onReply || editOffer !== null || canDelete || reactable ? (
        <div className="chat-message__actions">
          {reactable ? (
            <button
              ref={reactOpener}
              type="button"
              className="chat-message__action"
              tabIndex={tabIndex}
              aria-label={t("reactions.react")}
              aria-expanded={quickOpen}
              data-tooltip={t("reactions.react")}
              data-tooltip-shortcut="+"
              onClick={() => {
                openQuickRow(quickOpen ? null : message.id);
              }}
            >
              <AddReactionIcon />
            </button>
          ) : null}
          {onReply ? (
            <button
              type="button"
              className="chat-message__action"
              tabIndex={tabIndex}
              aria-label={t("reply.actionFor", { name: senderName })}
              data-tooltip={t("reply.action")}
              onClick={onReply}
            >
              <ReplyIcon size={16} />
            </button>
          ) : null}
          {editOffer !== null ? (
            <button
              type="button"
              className="chat-message__action"
              tabIndex={tabIndex}
              aria-label={t("edit.action")}
              // Stays focusable when the message cannot be edited, so the reason can be found.
              aria-disabled={editOffer === "unsupported" ? true : undefined}
              data-tooltip={editOffer === "unsupported" ? t("edit.unsupported") : t("edit.tooltip")}
              data-tooltip-shortcut={editShortcut && editOffer === "editable" ? "↑" : undefined}
              onClick={() => {
                actions.edit(index);
              }}
            >
              <ActionIcon d={EDIT_ICON} />
            </button>
          ) : null}
          {canDelete ? (
            <button
              type="button"
              className="chat-message__action chat-message__action--danger"
              tabIndex={tabIndex}
              aria-label={t("delete.action")}
              data-tooltip={t("delete.tooltip")}
              onClick={() => {
                actions.remove(index);
              }}
            >
              <ActionIcon d={DELETE_ICON} />
            </button>
          ) : null}
        </div>
      ) : null}
    </li>
  );
});
