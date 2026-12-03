/**
 * What a person may do with a message of their own (spec 21, FR-21.1 … FR-21.6): delete it at any
 * time, edit its text for 24 hours. The engine checks the same rules again; this only decides what
 * the list offers.
 */
import type { ChatMessage } from "../../api";
import { OUTGOING_PREFIX } from "./chatStore";
import { editSource } from "./typedText";

/** How long after sending a message can be edited (FR-21.3). */
export const EDIT_LIMIT_MS = 24 * 60 * 60 * 1000;

/**
 * `editable`: Edit is offered. `unsupported`: Edit is shown disabled, because the message holds
 * something the message field cannot express (FR-21.6). `null`: no Edit at all.
 */
export type EditOffer = "editable" | "unsupported" | null;

export interface OwnActions {
  edit: EditOffer;
  remove: boolean;
}

export const NO_OWN_ACTIONS: OwnActions = { edit: null, remove: false };

export interface OwnContext {
  /** The user's session of the current connection; a guest's messages are theirs only in it. */
  selfSession: number | null;
  /** Whether the server takes HTML: decides how typed text is stored. */
  allowHtml: boolean;
  /** Milliseconds since the epoch. */
  now: number;
}

/** Edit and Delete as they are offered on `message`. */
export function ownActionsOf(message: ChatMessage, context: OwnContext): OwnActions {
  const changeable =
    message.own &&
    message.deletedAt === null &&
    // A message whose first send is pending or failed keeps its own "Not sent." line.
    !message.id.startsWith(OUTGOING_PREFIX) &&
    // Without a certificate (a guest) only the session that sent it can prove it is the author.
    (message.senderCertHash !== null ||
      (message.senderSession !== null && message.senderSession === context.selfSession));
  if (!changeable) return NO_OWN_ACTIONS;
  if (context.now - Date.parse(message.sentAt) >= EDIT_LIMIT_MS)
    return { edit: null, remove: true };
  const kind = editSource(message, context.allowHtml).kind;
  return { edit: kind === "attachment" ? null : kind, remove: true };
}

/** The newest message the Up arrow edits: messages that cannot be edited are skipped. */
export function lastEditable(
  messages: readonly ChatMessage[],
  context: OwnContext,
): ChatMessage | null {
  for (let index = messages.length - 1; index >= 0; index--) {
    const message = messages[index];
    if (message !== undefined && ownActionsOf(message, context).edit === "editable") return message;
  }
  return null;
}
