/**
 * Which new chat messages are read aloud (spec 22 section 4.2, 4.3) and handing their line to
 * the engine. The engine then applies the queue, the flood rules, Do Not Disturb and deafen.
 */
import type { TFunction } from "i18next";
import { getApi, type ChatMessage } from "../../api";
import { getServerStateOf, getVoiceServerId } from "../channels";
import { isBlocked } from "../blocking/blockedStore";
import { CARD_ATTRIBUTE } from "../chat/cards";
import { isMention } from "../chat";
import { conversationKey } from "../chat/chatStore";
import { isFromServer } from "../chat/serverSender";
import { isConversationMuted } from "../messages/conversationsStore";
import { getServersState } from "../servers/store";
import { getReadAloudSettings, readAloudActive, readingKey } from "./readAloudStore";
import { spokenLine, spokenName } from "./spokenLine";

/** Whether the user's own voice is in `channelId` on `serverId`. */
function inOwnChannel(serverId: number, channelId: number): boolean {
  if (getVoiceServerId() !== serverId) return false;
  const state = getServerStateOf(serverId);
  const self = state.selfSession === null ? undefined : state.users.get(state.selfSession);
  return self?.channelId === channelId;
}

/**
 * Whether read aloud speaks this new message. Synchronous, so the chat can leave out its own
 * screen-reader announcement for exactly these messages (FR-22.44).
 */
export function readsAloud(message: ChatMessage, serverId: number): boolean {
  const settings = getReadAloudSettings();
  if (settings === null || !readAloudActive()) return false;
  // Own, history, edited or deleted messages are never read (FR-22.8).
  if (message.own || message.syncedFrom !== null) return false;
  if (message.editedAt !== null || message.deletedAt !== null) return false;
  // Plugin and bot cards are machine messages (FR-22.10).
  if (message.body.includes(CARD_ATTRIBUTE)) return false;
  const state = getServerStateOf(serverId);
  const sender =
    message.senderSession === null ? undefined : state.users.get(message.senderSession);
  if (sender?.localMute === true || (sender?.bot ?? null) !== null) return false;
  if (isBlocked(serverId, message.senderCertHash, message.senderName)) return false;
  const server = getServersState().servers.find((s) => s.id === serverId);
  if (server?.notificationsMuted === true || isConversationMuted(serverId, message.conversation)) {
    return false;
  }
  // The server's own messages are an event of the voice server, not chat (FR-22.13, FR-22.43).
  if (isFromServer(message)) return settings.systemMessages && serverId === getVoiceServerId();
  const mention = isMention(message, serverId);
  if (settings.mentionsOnly) return mention;
  if (message.conversation.kind !== "channel") return settings.privateMessages;
  if (!settings.channelChat) return false;
  // Followed and listened channels are only read when the message mentions the user.
  return mention || inOwnChannel(serverId, message.conversation.channelId);
}

/** Hands the message's spoken line to the engine when read aloud speaks it. */
export function readMessageAloud(
  message: ChatMessage,
  serverId: number,
  t: TFunction<"speech">,
): void {
  const settings = getReadAloudSettings();
  if (settings === null || !readsAloud(message, serverId)) return;
  const fromServer = isFromServer(message);
  const line = spokenLine(
    {
      body: message.body,
      senderName: message.senderName,
      private: message.conversation.kind !== "channel",
      file: message.file !== null,
    },
    {
      senderName: settings.senderName && !fromServer,
      shortenLong: settings.shortenLong,
    },
    t,
  );
  if (line === "") return;
  const id = readingKey(serverId, conversationKey(message.conversation), message.id);
  getApi()
    .readAloudSay({
      serverId,
      sender: fromServer ? null : (message.senderCertHash ?? message.senderName),
      names: fromServer ? [] : [spokenName(message.senderName)],
      line: fromServer ? t("serverMessage", { text: line }) : line,
      id,
      burst: null,
    })
    .catch((error: unknown) => {
      console.error("Handing a message to read aloud failed", error);
    });
}
