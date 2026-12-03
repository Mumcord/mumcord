/**
 * Messages from the server itself (spec 24 FR-24.22–24.25): a server script answers without a
 * sender, so the message has no sender name, no certificate and no session. They are shown as
 * from "Server".
 */
import type { ChatMessage } from "../../api";
import { i18n } from "../../i18n";

type Sender = Pick<ChatMessage, "senderName" | "senderCertHash" | "senderSession" | "own">;

export function isFromServer(message: Sender): boolean {
  return (
    !message.own &&
    message.senderName === "" &&
    message.senderCertHash === null &&
    message.senderSession === null
  );
}

/** The sender name as shown: "Server" (translated) for the server's own messages. */
export function senderLabel(message: Sender): string {
  return isFromServer(message) ? i18n.t("chat:list.server") : message.senderName;
}
