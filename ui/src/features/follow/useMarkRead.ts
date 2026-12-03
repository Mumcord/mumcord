import { useEffect } from "react";
import { getApi, type Conversation } from "../../api";
import { shownServerId } from "../channels/serverStore";
import { setConversationOnScreen, unreadOf, useFollowState } from "./followStore";

/**
 * Resets the unread count while the conversation is open in the chat column, and tells the
 * backend it is open: messages from the server itself go there (spec 24 FR-24.22).
 */
export function useMarkRead(conversation: Conversation): void {
  const state = useFollowState();
  const count = unreadOf(state, conversation);
  useEffect(() => {
    const serverId = shownServerId();
    setConversationOnScreen(conversation, true);
    tellShown(serverId, conversation, true);
    return () => {
      setConversationOnScreen(conversation, false);
      tellShown(serverId, conversation, false);
    };
  }, [conversation]);
  useEffect(() => {
    if (count <= 0) return;
    getApi()
      .conversationMarkRead(shownServerId(), conversation)
      .catch((error: unknown) => {
        console.error("Marking a conversation as read failed", error);
      });
  }, [conversation, count]);
}

function tellShown(serverId: number, conversation: Conversation, shown: boolean): void {
  getApi()
    .conversationShown(serverId, conversation, shown)
    .catch((error: unknown) => {
      console.error("Telling the backend the open conversation failed", error);
    });
}
