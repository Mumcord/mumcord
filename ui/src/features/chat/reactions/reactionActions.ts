/**
 * Data access for reactions (spec 27 section 4.5): the own reaction command, the limits the own
 * client applies before offering an emoji (FR-27.43, FR-27.44), and which message the quick row
 * or the "View reactions" dialog is open for.
 */
import { useSyncExternalStore } from "react";
import type { TFunction } from "i18next";
import { getApi, type ChatMessage, type Reaction } from "../../../api";
import { announce } from "../../../a11y/announcer";
import { recordEmojiUse } from "../../emoji/usage";
import { applyReactions } from "../chatStore";

/** Different emoji one message can carry (FR-27.43). */
export const MAX_REACTION_EMOJI = 20;
/** Different emoji one person can use on one message (FR-27.44). */
export const MAX_OWN_REACTIONS = 10;
/** Chips shown before "+N" (FR-27.45). */
export const VISIBLE_CHIPS = 10;

/** Whether the user can react to `message` at all (FR-27.23). */
export function canReact(message: ChatMessage, connected: boolean): boolean {
  return (
    connected &&
    message.deletedAt === null &&
    /^\d+$/.test(message.id) &&
    (message.senderName !== "" || message.senderCertHash !== null)
  );
}

/** Why `emoji` cannot be added to `reactions` by the user now, or `null` if it can. */
export function reactionBlock(
  reactions: readonly Reaction[],
  emoji: string,
  t: TFunction<"chat">,
): string | null {
  const chip = reactions.find((r) => r.emoji === emoji);
  if (chip?.own) return null;
  if (chip === undefined && reactions.length >= MAX_REACTION_EMOJI)
    return t("reactions.messageFull");
  if (reactions.filter((r) => r.own).length >= MAX_OWN_REACTIONS) return t("reactions.personFull");
  return null;
}

/**
 * Adds or removes the user's reaction with `emoji`: it shows at once, and only the user's own
 * action is announced, politely (section 5.6).
 */
export async function toggleReaction(
  serverId: number,
  message: ChatMessage,
  emoji: string,
  t: TFunction<"chat">,
): Promise<void> {
  const add = !message.reactions.some((r) => r.emoji === emoji && r.own);
  try {
    const reactions = await getApi().messageReact(serverId, message.id, emoji, add);
    applyReactions(serverId, message.id, reactions);
    if (add) recordEmojiUse(emoji, true);
    announce(t(add ? "reactions.added" : "reactions.removed"));
  } catch (error) {
    console.error("reacting failed", error);
    announce(t("reactions.failed"), "assertive");
  }
}

// --- which message has the quick row or the dialog open -------------------------------------

interface Open {
  quickRow: string | null;
  dialog: string | null;
}
let open: Open = { quickRow: null, dialog: null };
const listeners = new Set<() => void>();

function publish(next: Open): void {
  open = next;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Opens the quick row of the message `id`, or closes it with `null`. */
export function openQuickRow(id: string | null): void {
  publish({ ...open, quickRow: id });
}

/** Opens "View reactions" for the message `id`, or closes it with `null`. */
export function openReactionsDialog(id: string | null): void {
  publish({ ...open, dialog: id });
}

export function useReactionsOpen(): Open {
  return useSyncExternalStore(subscribe, () => open);
}
