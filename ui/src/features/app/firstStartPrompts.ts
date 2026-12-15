import { useEffect, useSyncExternalStore } from "react";

/**
 * Where a one-time first-start question stands: still reading whether it is due, shown, or
 * done for this start (answered, hidden or not due).
 */
export type FirstStartPromptState = "checking" | "open" | "closed";

const states = new Map<string, FirstStartPromptState>();
const listeners = new Set<() => void>();

function notify() {
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function othersPending(): boolean {
  for (const state of states.values()) if (state !== "closed") return true;
  return false;
}

/** Reports where the question `id` stands, so later questions wait for it. */
export function useFirstStartPrompt(id: string, state: FirstStartPromptState): void {
  useEffect(() => {
    states.set(id, state);
    notify();
  }, [id, state]);
  useEffect(
    () => () => {
      states.delete(id);
      notify();
    },
    [id],
  );
}

/**
 * True once every reported question is done for this start. "Help improve Mumcord?" (#908)
 * waits for it, so it never shows together with another first-start question.
 */
export function useEarlierPromptsDone(): boolean {
  return !useSyncExternalStore(subscribe, othersPending);
}
