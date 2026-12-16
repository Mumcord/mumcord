/**
 * Turns one incoming message into a toast or system notification (FR-1.48c). The engine decides
 * by window focus and setting (`notifyMessage`); this side knows which chat is on screen and
 * builds the translated, plain-text texts.
 */
import type { TFunction } from "i18next";
import { getApi, type ChatMessage, type Conversation } from "../../api";
import {
  getSelectedConversation,
  getServerStateOf,
  getShownServerId,
  sameConversation,
} from "../channels";
import { conversationKey, isMention } from "../chat";
import { isBlocked } from "../blocking/blockedStore";
import { recordIncoming } from "./centreSources";
import { removeItems } from "./centreStore";
import {
  bumpCount,
  forgetMessage,
  markMention,
  markSeen,
  noticeKey,
  showToast,
} from "./notificationStore";
import { hasImage, plainPreview } from "./preview";
import { readMessageAloud } from "../readAloud/readMessage";
import { senderLabel } from "../chat/serverSender";
import { hasNotification } from "./events";

export interface IncomingContext {
  t: TFunction<"notifications">;
  /** The spoken phrases of read aloud (spec 22). */
  tSpeech: TFunction<"speech">;
  /** A full-window overlay (settings) covers the chat. */
  overlayOpen: boolean;
  /** Saved name of a server (FR-2.10), `undefined` if unknown. */
  serverName: (serverId: number) => string | undefined;
  /** Notifications of this server (FR-2.10) or of this private conversation (#173) are muted. */
  muted: (serverId: number, conversation: Conversation) => boolean;
}

export interface NoticeTexts {
  summary: string;
  body: string;
}

/** Title and line for a chat with `count` unseen messages, the newest being `message`. */
export function noticeTexts(
  message: ChatMessage,
  count: number,
  t: TFunction<"notifications">,
  serverId: number,
  server: string | undefined,
  mentioned = false,
): NoticeTexts {
  const { conversation } = message;
  const isChannel = conversation.kind === "channel";
  const sender = senderLabel(message);
  const name = isChannel ? channelLabel(serverId, conversation.channelId, t) : sender;
  const what =
    count === 1 ? name : t(isChannel ? "groupedChannel" : "groupedPrivate", { count, name });
  const summary = server === undefined ? what : t("withServer", { server, what });
  const preview = plainPreview(message.body) || (hasImage(message.body) ? t("image") : "");
  let body = preview;
  if (mentioned) body = t("mentionLine", { sender, preview });
  else if (isChannel) body = t("line", { sender, preview });
  return { summary, body };
}

function channelLabel(serverId: number, channelId: number, t: TFunction<"notifications">): string {
  const channel = getServerStateOf(serverId).channels.get(channelId);
  return channel ? t("channel", { name: channel.name }) : t("unknownChannel");
}

/** True when the UI shows this chat right now (window focus is checked by the engine). */
function isOnScreen(serverId: number, conversation: Conversation, overlayOpen: boolean): boolean {
  return (
    !overlayOpen &&
    serverId === getShownServerId() &&
    sameConversation(getSelectedConversation(), conversation)
  );
}

async function mentionNotifications(): Promise<boolean> {
  try {
    // A mention whose choice has no notification notifies like any message (#1115).
    return hasNotification((await getApi().settingsGet()).events.mention.with);
  } catch (error) {
    console.error("Reading the mention notification setting failed", error);
    return true;
  }
}

export async function handleIncoming(
  message: ChatMessage,
  serverId: number,
  context: IncomingContext,
): Promise<void> {
  if (message.own) return;
  // Blocked users (issue #140): no sound, toast, mention or centre entry. The engine already
  // drops their private messages; channel messages still arrive for the chat to collapse.
  if (isBlocked(serverId, message.senderCertHash, message.senderName)) return;
  const { conversation } = message;
  const onScreen = isOnScreen(serverId, conversation, context.overlayOpen);
  if (context.muted(serverId, conversation)) return;
  // Read aloud comes in addition to sound and notification (FR-22.38).
  readMessageAloud(message, serverId, context.tSpeech);
  // Before the engine decides about sound and toast: the centre also collects during Do Not
  // Disturb (Q1.5).
  recordIncoming(message, serverId, onScreen);
  const key = noticeKey(serverId, conversationKey(conversation));
  const count = bumpCount(key, message.id);
  chats.set(key, { serverId, conversation });
  const deciding = decidingKey(serverId, message.id);
  deletedMeanwhile.set(deciding, false);
  try {
    await decide(message, serverId, context, { key, count, onScreen });
  } finally {
    deletedMeanwhile.delete(deciding);
  }
}

/** Asks the engine how to notify and shows the toast, unless the message is deleted meanwhile. */
async function decide(
  message: ChatMessage,
  serverId: number,
  context: IncomingContext,
  { key, count, onScreen }: { key: string; count: number; onScreen: boolean },
): Promise<void> {
  const { conversation } = message;
  // Deleted while the settings or the engine were asked: its text is not shown any more
  // (FR-21.38).
  const gone = () => deletedMeanwhile.get(decidingKey(serverId, message.id)) === true;
  // A mention notifies like a private message, the chat does not matter. The ping (engine, in
  // `notifyMessage`) follows the sound part of the mention's choice; the highlighted mention
  // notification its notification part, else the message's choice decides (#1115).
  const mention = isMention(message, serverId);
  const mentioned = mention && (await mentionNotifications());
  if (mentioned && !onScreen && !gone()) markMention(key, message.id);
  const texts = noticeTexts(
    message,
    count,
    context.t,
    serverId,
    context.serverName(serverId),
    mentioned,
  );
  let outcome;
  try {
    outcome = await getApi().notifyMessage({
      serverId,
      conversation,
      messageId: message.id,
      onScreen,
      summary: texts.summary,
      body: texts.body,
      actionLabel: context.t("open"),
      mention,
    });
  } catch (error) {
    console.error("Deciding about a message notification failed", error);
    outcome = onScreen ? "none" : "toast";
  }
  if (gone()) {
    if (outcome === "desktop") withdrawSystemNotification(serverId, conversation);
    return;
  }
  if (outcome === "toast") {
    showToast({
      key,
      serverId,
      conversation,
      title: texts.summary,
      text: texts.body,
      messageId: message.id,
    });
  } else if (outcome === "none" && onScreen) {
    markSeen(key);
  }
}

/** Messages whose notification is being decided, and whether they were deleted meanwhile. */
const deletedMeanwhile = new Map<string, boolean>();

function decidingKey(serverId: number, messageId: string): string {
  return `${String(serverId)}/${messageId}`;
}
/** The chat behind each notice key, to withdraw its system notification. */
const chats = new Map<string, { serverId: number; conversation: Conversation }>();

function withdrawSystemNotification(serverId: number, conversation: Conversation): void {
  getApi()
    .notificationDismiss(serverId, conversation)
    .catch((error: unknown) => {
      console.error("Withdrawing a desktop notification failed", error);
    });
}

/**
 * A message was deleted (FR-21.38, FR-21.41): every copy of its text in the notifications goes.
 * Its toast and its notification centre entry are removed, it no longer counts for its chat, and
 * the system notification of its chat is withdrawn when it is the one showing this message.
 */
export function handleDeleted(serverId: number, messageId: string): void {
  const deciding = decidingKey(serverId, messageId);
  if (deletedMeanwhile.has(deciding)) deletedMeanwhile.set(deciding, true);
  removeItems((item) => "messageId" in item && item.messageId === messageId);
  const key = forgetMessage(messageId);
  const chat = key === null ? undefined : chats.get(key);
  if (chat !== undefined) withdrawSystemNotification(chat.serverId, chat.conversation);
}
