/** Which own message the "Delete this message?" confirmation is open for (spec 21). */
import { useSyncExternalStore } from "react";
import type { ChatMessage } from "../../api";
import { shownServerId } from "../channels/serverStore";

export interface DeleteRequest {
  serverId: number;
  message: ChatMessage;
}

let request: DeleteRequest | null = null;
const listeners = new Set<() => void>();

function set(next: DeleteRequest | null): void {
  request = next;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Asks whether `message` of the shown server should be deleted; nothing is deleted before "Delete". */
export function requestDeleteMessage(message: ChatMessage): void {
  set({ serverId: shownServerId(), message });
}

export function closeDeleteDialog(): void {
  set(null);
}

export function useDeleteRequest(): DeleteRequest | null {
  return useSyncExternalStore(subscribe, () => request);
}
