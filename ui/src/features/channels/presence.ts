import type { User } from "../../api";
import type { ServerChange } from "./serverStore";

/** Someone else entering or leaving the own user's channel. */
export interface Presence {
  kind: "joined" | "left";
  name: string;
}

/** Whether `change` is someone else joining or leaving the channel `self` is in. */
export function presenceOf(change: ServerChange, self: User): Presence | null {
  if (change.kind === "userUpserted" && change.user.session !== self.session) {
    const wasHere = change.previous?.channelId === self.channelId;
    const isHere = change.user.channelId === self.channelId;
    if (isHere && !wasHere) return { kind: "joined", name: change.user.name };
    if (wasHere && !isHere) return { kind: "left", name: change.user.name };
    return null;
  }
  if (change.kind === "userRemoved" && change.user.channelId === self.channelId) {
    return { kind: "left", name: change.user.name };
  }
  return null;
}
