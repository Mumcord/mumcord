/**
 * How far each person in the party is from the party (issue #163). Players report where they are
 * (engine `positions`) only every few seconds, so between two reports a playing player is expected
 * to have moved on by the time since its report, and a paused or buffering one to have stayed
 * where it was (issue #1105). Only that expected position is compared with the party.
 */
import type { ParticipantPosition } from "../../api";

/** Further than this from the party shows "N s behind", not "in sync". */
export const SYNC_TOLERANCE_MS = 2000;
/** A player that has not reported for this long is not shown as a state. */
export const STALE_MS = 30000;

export type SyncState =
  | { kind: "synced" }
  | { kind: "buffering" }
  | { kind: "behind"; seconds: number }
  | { kind: "ahead"; seconds: number }
  | { kind: "unknown" };

/**
 * The state of `report` against the party at `nowMs`. `partyMs` is where the party is at `nowMs`;
 * `partyAtMs` is when the view holding the report was made, on the same monotonic clock as `nowMs`
 * (the report's age is measured at that moment).
 */
export function syncState(
  report: ParticipantPosition,
  partyMs: number,
  partyAtMs: number,
  nowMs: number,
): SyncState {
  if (report.buffering) return { kind: "buffering" };
  const ageMs = report.ageMs + Math.max(0, nowMs - partyAtMs);
  if (ageMs > STALE_MS) return { kind: "unknown" };
  const theirs = report.positionMs + (report.playing ? ageMs : 0);
  const drift = partyMs - theirs;
  if (Math.abs(drift) <= SYNC_TOLERANCE_MS) return { kind: "synced" };
  const seconds = Math.round(Math.abs(drift) / 1000);
  return drift > 0 ? { kind: "behind", seconds } : { kind: "ahead", seconds };
}

/** How many people the sync pill has to name as not in sync (issue #163). */
export function outOfSync(states: readonly SyncState[]): number {
  return states.filter((state) => state.kind !== "synced").length;
}
