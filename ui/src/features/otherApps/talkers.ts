/**
 * Who talks for "Lower other apps while people talk" (spec 28, FR-28.3 – FR-28.6): other people
 * in the own voice channel (not those muted locally) and the user, separately, because the
 * user's own talking only counts with "Also lower them while I talk". Nobody while deafened:
 * quieter music would only be a loss when no voice can be heard.
 */
import { selfUser, type ServerState } from "../channels/serverStore";

export interface Talkers {
  others: boolean;
  me: boolean;
}

export const NOBODY: Talkers = { others: false, me: false };

export function talkersFor(state: ServerState): Talkers {
  const self = selfUser(state);
  if (self === undefined || self.selfDeaf || self.serverDeaf) return NOBODY;
  let others = false;
  let me = false;
  for (const session of state.talking) {
    if (session === self.session) {
      me = true;
      continue;
    }
    const user = state.users.get(session);
    if (user !== undefined && user.channelId === self.channelId && !user.localMute) others = true;
  }
  return { others, me };
}

/** Whether an app name matches a list entry: ignoring case and a trailing ".exe" (FR-28.10). */
export function sameApp(a: string, b: string): boolean {
  const norm = (name: string) =>
    name
      .trim()
      .toLowerCase()
      .replace(/\.exe$/, "");
  const left = norm(a);
  return left !== "" && left === norm(b);
}
