/**
 * Notifications for the events only the engine's sound hub sees (#1115): people joining or
 * leaving the own channel, the own voice, party and share viewers, cameras, kicks and bans. The
 * engine sends an `eventNoticed` when the event's choice includes a notification; this writes the
 * text and asks the engine how to show it (Do Not Disturb, a muted server, the window focus and the
 * "System notification" checkbox decide), like the activity notifications.
 */
import type { TFunction } from "i18next";
import { getApi, type EventNoticed, type MumcordApi, type Unsubscribe } from "../../api";
import { isBlocked } from "../blocking/blockedStore";
import { getServerStateOf } from "../channels";
import { throttledPerson } from "../activity/activityNotify";
import { eventOfNotice } from "./events";
import { showToast } from "./notificationStore";

export interface EventNoticeContext {
  t: TFunction<"notifications">;
  serverName: (serverId: number) => string | undefined;
}

/** The own channel on `serverId`, or the root channel when the own session is unknown. */
function ownChannel(serverId: number): { id: number; name: string | null } {
  const state = getServerStateOf(serverId);
  const self = state.selfSession === null ? undefined : state.users.get(state.selfSession);
  if (self === undefined) return { id: 0, name: null };
  return { id: self.channelId, name: state.channels.get(self.channelId)?.name ?? null };
}

export async function handleEventNotice(
  notice: EventNoticed,
  context: EventNoticeContext,
): Promise<void> {
  const { serverId, session, kind } = notice;
  const person = session === null ? undefined : getServerStateOf(serverId).users.get(session);
  if (person !== undefined && isBlocked(serverId, person.certHash, person.name)) return;
  // People hopping in and out would otherwise flood the notifications, as with the activity.
  if (session !== null && throttledPerson(serverId, String(session), Date.now(), kind)) return;
  const { t } = context;
  const channel = ownChannel(serverId);
  const summary = context.serverName(serverId) ?? "";
  const body = t(`event.${kind}`, {
    name: person?.name ?? t("event.someone"),
    channel: channel.name ?? "",
  });
  let outcome;
  try {
    outcome = await getApi().notifyActivity({
      event: eventOfNotice(kind),
      left: false,
      serverId,
      channelId: channel.id,
      summary,
      body,
      actionLabel: t("open"),
    });
  } catch (error) {
    console.error("Deciding about an event notification failed", error);
    outcome = "toast";
  }
  if (outcome !== "toast") return;
  showToast({
    key: `event:${String(serverId)}:${kind}:${String(Date.now())}`,
    serverId,
    conversation: { kind: "channel", channelId: channel.id },
    title: summary,
    text: body,
  });
}

/** Shows the hub's notices while bound. */
export function bindEventNotices(api: MumcordApi, context: () => EventNoticeContext): Unsubscribe {
  return api.on("eventNoticed", (notice) => {
    void handleEventNotice(notice, context());
  });
}
