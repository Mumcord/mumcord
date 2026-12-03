/**
 * Which replies quote an earlier version of an edited or deleted message (spec 21, FR-21.40).
 * Such a message keeps a quote key per earlier version; a reply matches when the key of its own
 * quote is one of them. The quote is built here (`reply.ts`), its key only in the engine, so the
 * keys are asked for: once per conversation and quote, and only while a loaded message has any.
 */
import { useEffect, useMemo, useState } from "react";
import { EngineError, getApi, type ChatMessage, type Conversation } from "../../api";
import { conversationKey } from "./chatStore";
import { replyOf, type ReplyQuote } from "./reply";

/** The message a reply quotes an earlier version of. */
export type QuoteTarget = { deleted: true } | { deleted: false; messageId: string };

const NONE: ReadonlyMap<string, QuoteTarget> = new Map();

/** Quote keys the engine worked out, by conversation and then by quote. */
let known = new Map<string, Map<string, string>>();

function quoteId(quote: ReplyQuote): string {
  return `${quote.name}\u0000${quote.snippet}`;
}

/** Test helper. */
export function resetQuoteKeys(): void {
  known = new Map();
}

/**
 * By the id of a reply among `messages`: the edited or deleted message it quotes. Empty until the
 * engine answered, and when it cannot answer (not connected): the replies then show the words
 * they carry, as before.
 */
export function useQuoteTargets(
  serverId: number,
  conversation: Conversation,
  messages: readonly ChatMessage[],
): ReadonlyMap<string, QuoteTarget> {
  const scope = `${String(serverId)}/${conversationKey(conversation)}`;
  // Bumped when keys arrive, so the matches are worked out again.
  const [arrived, setArrived] = useState(0);
  const byKey = useMemo(() => {
    const map = new Map<string, QuoteTarget>();
    for (const message of messages) {
      for (const key of message.quoteKeys) {
        map.set(
          key,
          message.deletedAt === null
            ? { deleted: false, messageId: message.id }
            : { deleted: true },
        );
      }
    }
    return map;
  }, [messages]);
  const replies = useMemo(() => {
    if (byKey.size === 0) return [];
    return messages.flatMap((message) => {
      const quote = replyOf(message)?.quote;
      return quote === undefined ? [] : [{ id: message.id, quote }];
    });
  }, [messages, byKey]);

  useEffect(() => {
    const keys = known.get(scope) ?? new Map<string, string>();
    const missing = new Map<string, ReplyQuote>();
    for (const { quote } of replies) {
      const id = quoteId(quote);
      if (!keys.has(id)) missing.set(id, quote);
    }
    if (missing.size === 0) return;
    let stale = false;
    const ids = [...missing.keys()];
    getApi()
      .quoteKeys(serverId, conversation, [...missing.values()])
      .then(
        (hashes) => {
          const next = new Map(known.get(scope));
          ids.forEach((id, index) => {
            const hash = hashes[index];
            if (hash !== undefined) next.set(id, hash);
          });
          known.set(scope, next);
          if (!stale) setArrived((count) => count + 1);
        },
        (error: unknown) => {
          // Without a connection there is nothing to match against; the replies stay as they are.
          if (error instanceof EngineError && error.code === "notConnected") return;
          console.error(
            "Working out quote keys failed",
            error instanceof EngineError ? error.code : error,
          );
        },
      );
    return () => {
      stale = true;
    };
    // `conversation` is covered by `scope`: the same chat is a new object on every selection.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [replies, scope, serverId]);

  return useMemo(() => {
    const keys = known.get(scope);
    if (keys === undefined || replies.length === 0) return NONE;
    const targets = new Map<string, QuoteTarget>();
    for (const { id, quote } of replies) {
      const key = keys.get(quoteId(quote));
      const target = key === undefined ? undefined : byKey.get(key);
      // A message never quotes itself, whatever its earlier versions said.
      if (target !== undefined && (target.deleted || target.messageId !== id))
        targets.set(id, target);
    }
    return targets.size === 0 ? NONE : targets;
    // `arrived` stands for the keys in `known`, which is not React state.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [replies, byKey, scope, arrived]);
}
