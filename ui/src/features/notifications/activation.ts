/**
 * Where a click on a system notification leads (issue #1006). The engine has already brought the
 * window to the front; this decides what the window then shows.
 */
import type { Conversation, NotificationActivated } from "../../api";
import type { ServerState } from "../channels";

export type ActivationTarget =
  /** Show the server, open the chat and scroll to the message (if it is still there). */
  | { kind: "open"; serverId: number; conversation: Conversation; messageId: string | null }
  /** Nothing left to open (server no longer connected, channel removed): only the window. */
  | { kind: "window" };

/**
 * `state` is the clicked server's state. A private chat opens even when the person has left: its
 * history is still there. A deleted or unloaded message is the message list's part: the chat
 * opens without the jump.
 */
export function activationTarget(
  state: ServerState,
  { serverId, conversation, messageId }: NotificationActivated,
): ActivationTarget {
  if (state.serverId !== serverId) return { kind: "window" };
  if (conversation.kind === "channel" && !state.channels.has(conversation.channelId)) {
    return { kind: "window" };
  }
  return { kind: "open", serverId, conversation, messageId };
}
