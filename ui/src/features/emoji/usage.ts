/**
 * The person's emoji habits (spec 27 FR-27.10, FR-27.11, FR-27.24): "Recently used", the quick
 * row of reactions and the skin tone. The engine keeps them per profile and never syncs them;
 * this keeps a copy for the running session.
 */
import { useEffect, useSyncExternalStore } from "react";
import { getApi } from "../../api";
import type { EmojiUsage } from "../../api";
import { lookup, type SkinTone } from "./data";

/** Quick row defaults until six emoji were used as reactions (FR-27.24). */
export const DEFAULT_REACTIONS = ["👍", "❤️", "😂", "😮", "😢", "🎉"] as const;
const RECENT_LIMIT = 18;

interface State {
  usage: readonly EmojiUsage[];
  tone: SkinTone;
}
let state: State = { usage: [], tone: 0 };
let loaded = false;
const listeners = new Set<() => void>();

function publish(next: State): void {
  state = next;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function report(what: string): (error: unknown) => void {
  return (error) => {
    console.error(`${what} failed`, error);
  };
}

function load(): void {
  if (loaded) return;
  loaded = true;
  const api = getApi();
  void Promise.all([api.emojiUsage(), api.settingsGet()])
    .then(([usage, settings]) => {
      publish({ usage, tone: Math.min(5, Math.max(0, settings.emojiSkinTone)) as SkinTone });
    })
    .catch(report("loading emoji usage"));
}

function useState(): State {
  useEffect(load, []);
  return useSyncExternalStore(subscribe, () => state);
}

export function useSkinTone(): SkinTone {
  return useState().tone;
}

/** Up to 18 base emoji, most recent first (FR-27.10). */
export function useRecentEmoji(): readonly string[] {
  return useState()
    .usage.slice(0, RECENT_LIMIT)
    .map((u) => u.emoji);
}

/** The six emoji of the quick row: most used as reactions, then defaults (FR-27.24). */
export function quickReactions(usage: readonly EmojiUsage[]): string[] {
  const used = usage
    .filter((u) => u.reactionUses > 0)
    .sort((a, b) => b.reactionUses - a.reactionUses || (b.lastUsedAt ?? 0) - (a.lastUsedAt ?? 0))
    .map((u) => u.emoji);
  const row = used.slice(0, 6);
  for (const emoji of DEFAULT_REACTIONS)
    if (row.length < 6 && !row.includes(emoji)) row.push(emoji);
  return row;
}

export function useQuickReactions(): string[] {
  return quickReactions(useState().usage);
}

/** How often a base emoji was used, for ranking suggestions (FR-27.17). */
export function usageCount(seq: string): number {
  const u = state.usage.find((x) => x.emoji === seq);
  return u ? u.textUses + u.reactionUses : 0;
}

/** Counts one use; `emoji` may carry a skin tone, which is not part of the key. */
export function recordEmojiUse(emoji: string, reaction: boolean): void {
  const base = lookup(emoji)?.emoji.seq;
  if (!base) return;
  const now = Date.now();
  const old = state.usage.find((u) => u.emoji === base);
  const next: EmojiUsage = {
    emoji: base,
    textUses: (old?.textUses ?? 0) + (reaction ? 0 : 1),
    reactionUses: (old?.reactionUses ?? 0) + (reaction ? 1 : 0),
    lastUsedAt: now,
  };
  publish({ ...state, usage: [next, ...state.usage.filter((u) => u.emoji !== base)] });
  getApi().emojiUse(base, reaction).catch(report("saving emoji usage"));
}

export async function setSkinTone(tone: SkinTone): Promise<void> {
  publish({ ...state, tone });
  const api = getApi();
  const settings = await api.settingsGet();
  await api.settingsUpdate({ ...settings, emojiSkinTone: tone });
}
