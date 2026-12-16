/**
 * Chat column (FR-1.28–FR-1.30): header, message list and input for the selected conversation
 * (channel or private chat). B22 adds the Follow toggle through `renderHeaderActions`. Sender
 * names open B20's profile card; focus returns to the name when it closes. Channel chats pin the
 * description and welcome text at the top (FR-1.48b). Replying to a message (FR-2.60) connects
 * the list and the composer.
 */
import { useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { announce } from "../../a11y";
import { readsAloud } from "../readAloud/readMessage";
import { getApi, type ChatMessage, type Conversation, type User } from "../../api";
import { getShownServerId, shownServerId } from "../channels/serverStore";
import { PreferencesContext } from "../../app/preferences";
import { useSelectedConversation, useServerState } from "../channels";
import { PrivatePresence, useFriend } from "../friends";
import { useAvatars } from "../members/useAvatars";
import { useTick } from "../media/useTick";
import { IdentityBadge } from "../servers/IdentityBadge";
import { ActivityBanners } from "./ActivityBanners";
import {
  conversationKey,
  ensureLoaded,
  loadOlder,
  requestSync,
  subscribeIncoming,
  useConversationLog,
} from "./chatStore";
import { Composer } from "./Composer";
import { conversationInfo } from "./conversationInfo";
import { messageLimits } from "./images";
import { createMessageAnnouncer } from "./messageAnnouncer";
import { MessageList } from "./MessageList";
import { usePrivateLines } from "./privateLines";
import { useBlockedView } from "./blockedView";
import { cardAnnouncement, createLineAnnouncer } from "../plugins/chat";
import { PinnedInfoBox, type PinnedBlock } from "./PinnedInfo";
import { pinnedInfo } from "./pinnedInfoModel";
import { descriptionKey, hideInfo, useHiddenHash, welcomeKey } from "./hiddenInfo";
import { lastEditable, ownActionsOf } from "./ownActions";
import { useQuoteTargets } from "./quoteKeys";
import type { ReplyQuote } from "./reply";
import { editSource } from "./typedText";
import { hasImage, htmlToText } from "./sanitize";
import { SearchPanel } from "./search/SearchPanel";
import "./chat.css";
import { senderLabel } from "./serverSender";

/** Longest message text read out by the screen reader. */
const ANNOUNCE_CHARS = 200;

/** How often the age of own messages is looked at again. */
const EDIT_CLOCK_MS = 60_000;

export interface ChatViewProps {
  /** Extra header controls for the conversation, e.g. the Follow toggle (B22). */
  renderHeaderActions?: (conversation: Conversation) => ReactNode;
  /** Replaces the plain title of a channel chat, e.g. with the channel-name menu (#170). */
  renderChannelTitle?: (channelId: number) => ReactNode;
  /** A media view between the header and the messages (the cinema views of issue #163). */
  belowHeader?: ReactNode;
  /**
   * Asks to delete an own message (spec 21): from the Delete action of a message, and from saving
   * an edit with empty text. The handler confirms with the user before anything is deleted.
   * Without it, no message offers Delete.
   */
  onDeleteMessage?: ((message: ChatMessage) => void) | undefined;
}

export function ChatView({
  renderHeaderActions,
  renderChannelTitle,
  belowHeader,
  onDeleteMessage,
}: ChatViewProps) {
  const { t } = useTranslation("chat");
  const { conversation } = useSelectedConversation();
  if (conversation === null) {
    return (
      <div className="chat">
        <p className="chat__none">{t("noConversation")}</p>
      </div>
    );
  }
  return (
    <ConversationChat
      key={conversationKey(conversation)}
      conversation={conversation}
      renderHeaderActions={renderHeaderActions}
      renderChannelTitle={renderChannelTitle}
      belowHeader={belowHeader}
      onDeleteMessage={onDeleteMessage}
    />
  );
}

interface ConversationChatProps {
  conversation: Conversation;
  renderHeaderActions: ChatViewProps["renderHeaderActions"];
  renderChannelTitle: ChatViewProps["renderChannelTitle"];
  belowHeader: ChatViewProps["belowHeader"];
  onDeleteMessage: ChatViewProps["onDeleteMessage"];
}

function ConversationChat({
  conversation,
  renderHeaderActions,
  renderChannelTitle,
  belowHeader,
  onDeleteMessage,
}: ConversationChatProps) {
  const { t } = useTranslation("chat");
  const server = useServerState();
  const fullLog = useConversationLog(conversation);
  const serverId = shownServerId();
  // What the admin's own commands answered here, at their time (issue #378, FR-10.61).
  const privateLines = usePrivateLines(serverId, conversation);
  const blocked = useBlockedView(fullLog, serverId, conversation);
  const log = blocked.log;
  const info = conversationInfo(server, conversation, fullLog.messages);
  const limits = useMemo(() => messageLimits(server.info), [server.info]);
  const pinnedChannelId = conversation.kind === "channel" ? conversation.channelId : null;
  const channelKey = descriptionKey(serverId, pinnedChannelId ?? -1);
  const hiddenWelcome = useHiddenHash(welcomeKey(serverId));
  const hiddenDescription = useHiddenHash(channelKey);
  const pinned = pinnedInfo(server, conversation, {
    welcome: hiddenWelcome,
    description: hiddenDescription,
  });
  const pinnedBlocks: PinnedBlock[] = [];
  const { description, welcome } = pinned;
  if (description !== null) {
    pinnedBlocks.push({
      html: description,
      hideLabel: t("pinned.hideDescription"),
      onHide: () => {
        hideInfo(channelKey, description);
      },
    });
  }
  if (welcome !== null) {
    pinnedBlocks.push({
      html: welcome,
      hideLabel: t("pinned.hideWelcome"),
      onHide: () => {
        hideInfo(welcomeKey(serverId), welcome);
      },
    });
  }
  // Outside the app shell (isolated feature tests) there are no preferences: the default applies.
  const preferences = useContext(PreferencesContext);
  const display = preferences?.chatDisplay ?? "cozy";
  const linkPreviews = preferences?.linkPreviews ?? false;
  const { users, selfSession } = server;
  // The message being replied to (FR-2.60); a new conversation starts without one.
  const [replyTo, setReplyTo] = useState<{ quote: ReplyQuote; messageId: string } | null>(null);
  // Its quote holds the message's words: they go when the message is deleted (FR-21.38).
  if (
    replyTo !== null &&
    log.messages.some((entry) => entry.id === replyTo.messageId && entry.deletedAt !== null)
  ) {
    setReplyTo(null);
  }
  const quoteTargets = useQuoteTargets(serverId, conversation, log.messages);
  // The own message being edited in the message field (spec 21). Replying and editing exclude
  // each other: starting one ends the other.
  const [editingId, setEditingId] = useState<string | null>(null);
  const allowHtml = limits.allowHtml;
  // Edit is offered for 24 hours (FR-21.3); a clock by the minute takes it away in time.
  const now = useTick(EDIT_CLOCK_MS);
  const ownActions = useCallback(
    (message: ChatMessage) => ownActionsOf(message, { selfSession, allowHtml, now }),
    [selfSession, allowHtml, now],
  );
  const editing = useMemo(() => {
    const message =
      editingId === null ? undefined : log.messages.find((entry) => entry.id === editingId);
    // Deleted meanwhile, e.g. from another device: there is nothing left to edit.
    if (message === undefined || message.deletedAt !== null) return null;
    const source = editSource(message, allowHtml);
    return source.kind === "editable" ? { message, parts: source } : null;
  }, [editingId, log.messages, allowHtml]);
  if (editingId !== null && editing === null) setEditingId(null);
  const endEdit = useCallback(() => {
    setEditingId(null);
  }, []);
  const startEdit = useCallback((message: ChatMessage) => {
    setReplyTo(null);
    setEditingId(message.id);
  }, []);
  const startReply = useCallback((quote: ReplyQuote, message: ChatMessage) => {
    setEditingId(null);
    setReplyTo({ quote, messageId: message.id });
  }, []);
  // The message the Up arrow edits; its Edit tooltip shows the key.
  const lastOwn = useMemo(
    () => lastEditable(log.messages, { selfSession, allowHtml, now }),
    [log.messages, selfSession, allowHtml, now],
  );
  const editLast = (): boolean => {
    const message = lastEditable(log.messages, { selfSession, allowHtml, now: Date.now() });
    if (message === null) return false;
    startEdit(message);
    return true;
  };

  // The person behind a message while they are connected. Sessions change on every reconnect and
  // history entries have none, so the certificate decides first; a message without one falls back
  // to its session (only while it still carries the sender's name, sessions are reused) and then
  // to the name, which is unique on a server.
  const people = useMemo(() => {
    const byCert = new Map<string, User>();
    const byName = new Map<string, User>();
    for (const user of users.values()) {
      if (user.certHash !== null) byCert.set(user.certHash, user);
      byName.set(user.name, user);
    }
    return { byCert, byName };
  }, [users]);
  const senderOf = useCallback(
    (message: ChatMessage): User | undefined => {
      if (message.own) return selfSession === null ? undefined : users.get(selfSession);
      if (message.senderCertHash !== null) return people.byCert.get(message.senderCertHash);
      const user = message.senderSession === null ? undefined : users.get(message.senderSession);
      return user?.name === message.senderName ? user : people.byName.get(message.senderName);
    },
    [users, selfSession, people],
  );
  const senders = useMemo(() => {
    if (display !== "cozy") return [];
    const found = new Map<number, User>();
    for (const message of log.messages) {
      const user = senderOf(message);
      if (user) found.set(user.session, user);
    }
    return [...found.values()];
  }, [display, log.messages, senderOf]);
  const avatarOf = useAvatars(senders);
  const avatarFor = useCallback(
    (message: ChatMessage) => {
      const user = senderOf(message);
      return user ? avatarOf(user) : null;
    },
    [senderOf, avatarOf],
  );

  const certHash = conversation.kind === "private" ? conversation.certHash : null;
  const friend = useFriend(certHash);
  // A friend who is offline and never wrote is still known by the name last seen (FR-1.65).
  const name = info.name ?? friend?.name ?? t("header.unknownPerson");
  const title = info.isChannel ? t("header.channel", { name }) : name;

  useEffect(() => {
    if (!log.loaded && !log.loading) ensureLoaded(conversation);
  }, [conversation, log.loaded, log.loading]);

  // Long descriptions are only announced by hash: fetch the text once the chat is open. The
  // engine sends each request only once per description; the text arrives as a channel update.
  useEffect(() => {
    if (!pinned.needsFetch || pinnedChannelId === null) return;
    getApi()
      .channelDescriptionRequest(shownServerId(), pinnedChannelId)
      .catch((error: unknown) => {
        console.error("Fetching the channel description failed", error);
      });
  }, [pinned.needsFetch, pinnedChannelId]);

  useEffect(() => {
    const key = conversationKey(conversation);
    const announcer = createMessageAnnouncer(
      (text) => {
        announce(text, "polite");
      },
      (count) => t("announce.more", { count }),
    );
    // A line a plugin replaced is read as its card, a hidden one not at all (FR-6.45).
    const lines = createLineAnnouncer();
    const unsubscribe = subscribeIncoming((message, serverId) => {
      if (serverId !== getShownServerId()) return;
      if (message.own || conversationKey(message.conversation) !== key) return;
      // Read aloud speaks it already: the screen reader must not say it a second time
      // (FR-22.44).
      if (readsAloud(message, serverId)) return;
      lines.resolve(message.id, (view) => {
        const name = senderLabel(message);
        if (view.kind === "card") {
          announcer.push(t("announce.message", { name, text: cardAnnouncement(t, view) }));
          return;
        }
        const text = htmlToText(message.body).slice(0, ANNOUNCE_CHARS);
        announcer.push(
          text === "" && hasImage(message.body)
            ? t("announce.image", { name })
            : t("announce.message", { name, text }),
        );
      });
    });
    return () => {
      unsubscribe();
      lines.dispose();
      announcer.dispose();
    };
  }, [conversation, t]);

  // The panel belongs to the conversation it was opened in; another one starts closed.
  const conversationId = JSON.stringify(conversation);
  const [searchOpenIn, setSearchOpenIn] = useState<string | null>(null);
  const searching = searchOpenIn === conversationId;

  let blockedReason: string | null = null;
  if (!info.mayWrite) blockedReason = t("composer.noPermission");
  else if (info.target === null) {
    blockedReason = info.isChannel ? t("composer.unavailable") : t("composer.offline", { name });
  }

  return (
    <div className="chat">
      <header className="chat-header">
        {conversation.kind === "channel" && renderChannelTitle ? (
          renderChannelTitle(conversation.channelId)
        ) : (
          <h2 className="chat-header__title">
            {info.isChannel ? (
              <span className="chat-header__hash" aria-hidden="true">
                #
              </span>
            ) : null}
            <span className="visually-hidden">
              {info.isChannel ? t("header.channelPrefix") : t("header.privatePrefix")}
            </span>
            {name}
          </h2>
        )}
        <IdentityBadge className="chat-header__identity" />
        {!info.isChannel && (
          <PrivatePresence
            className="chat-header__presence"
            online={info.target !== null}
            certHash={certHash}
          />
        )}
        <div className="chat-header__actions">
          <button
            type="button"
            className="chat-header__search"
            aria-label={t("search.open")}
            aria-pressed={searching}
            data-tooltip={t("search.open")}
            onClick={() => {
              setSearchOpenIn(searching ? null : conversationId);
            }}
          >
            <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
              <circle cx="11" cy="11" r="6.5" fill="none" stroke="currentColor" strokeWidth="2" />
              <path
                d="m16 16 4.5 4.5"
                stroke="currentColor"
                strokeWidth="2"
                strokeLinecap="round"
              />
            </svg>
          </button>
          {renderHeaderActions ? renderHeaderActions(conversation) : null}
        </div>
      </header>
      {belowHeader}
      {pinnedChannelId !== null && <ActivityBanners channelId={pinnedChannelId} />}
      <PinnedInfoBox blocks={pinnedBlocks} />
      <div className="chat__body">
        <MessageList
          log={log}
          label={t("list.label", { name: title })}
          onLoadOlder={() => {
            void loadOlder(conversation);
          }}
          onSyncEarlier={
            conversation.kind === "channel"
              ? () => {
                  void requestSync(conversation);
                }
              : undefined
          }
          clickablePeople
          display={display}
          avatarFor={avatarFor}
          linkPreviews={linkPreviews}
          onReply={blockedReason === null ? startReply : undefined}
          ownActions={ownActions}
          onEdit={blockedReason === null ? startEdit : undefined}
          onDelete={onDeleteMessage}
          editingId={editing?.message.id ?? null}
          stripOpen={blockedReason === null && (replyTo !== null || editing !== null)}
          editShortcutId={blockedReason === null ? (lastOwn?.id ?? null) : null}
          quoteTargets={quoteTargets}
          listKey={`${String(serverId)}:${JSON.stringify(conversation)}`}
          collapsedIds={blocked.collapsedIds}
          privateLines={privateLines}
        />
        {searching && (
          <SearchPanel
            serverId={serverId}
            conversation={conversation}
            onClose={() => {
              setSearchOpenIn(null);
            }}
          />
        )}
      </div>
      <Composer
        target={info.target}
        conversation={conversation}
        limits={limits}
        label={t("composer.label", { name: title })}
        blockedReason={blockedReason}
        linkPreviews={linkPreviews}
        reply={blockedReason === null ? (replyTo?.quote ?? null) : null}
        onCancelReply={() => {
          setReplyTo(null);
        }}
        editing={blockedReason === null ? editing : null}
        onEndEdit={endEdit}
        onEditLast={editLast}
        onDeleteMessage={onDeleteMessage}
      />
    </div>
  );
}
