/**
 * The event list of Settings → Notifications (#1115): every event that can make a sound or show a
 * notification, with its choice of Off / Notification / Sound / Both and the "System
 * notification" checkbox. The engine applies the choices; this module holds the order, the groups
 * and the rules the settings page, the wizard and the mock share.
 */
import type {
  EventNotify,
  EventSettings,
  NoticeKind,
  NotifyEvent,
  NotifyOutcome,
  NotifyWith,
} from "../../api";

/** The groups of the settings page with their events, in order. */
export const EVENT_GROUPS: readonly { id: string; events: readonly NotifyEvent[] }[] = [
  { id: "messages", events: ["message", "mention"] },
  { id: "people", events: ["channelJoins", "serverPresence"] },
  {
    id: "voice",
    events: ["voiceJoin", "channelSwitch", "selfMute", "selfDeafen", "hangUp", "quit"],
  },
  { id: "watchParty", events: ["partyStarted", "partyJoined", "partyLeft"] },
  {
    id: "sharing",
    events: [
      "shareStarted",
      "shareStopped",
      "viewerStarted",
      "viewerStopped",
      "cameraStarted",
      "cameraStopped",
      "ownCameraStarted",
      "ownCameraStopped",
    ],
  },
  { id: "plugins", events: ["pluginActivity", "pluginEvent"] },
  { id: "moderation", events: ["kicked", "banned"] },
];

/** Every event, in the order of the settings page. */
export const ALL_EVENTS: readonly NotifyEvent[] = EVENT_GROUPS.flatMap((group) => group.events);

/** The events the setup wizard asks about: new messages and the activity on a server. */
export const WIZARD_EVENTS: readonly NotifyEvent[] = [
  "message",
  "shareStarted",
  "partyStarted",
  "pluginActivity",
  "pluginEvent",
  "serverPresence",
];

/** The user's own mute, deafen and quit: feedback for what they just did, so Off or Sound only. */
export function soundOnly(event: NotifyEvent): boolean {
  return event === "selfMute" || event === "selfDeafen" || event === "quit";
}

/** The choices an event offers, in the order of the segmented control. */
export function choicesOf(event: NotifyEvent): readonly NotifyWith[] {
  return soundOnly(event) ? ["off", "sound"] : ["off", "notification", "sound", "both"];
}

export function hasNotification(with_: NotifyWith): boolean {
  return with_ === "notification" || with_ === "both";
}

export function hasSound(with_: NotifyWith): boolean {
  return with_ === "sound" || with_ === "both";
}

/** Events that start on Sound rather than Both (#1144): your own actions and people coming and
 * going near you, which used to only play a sound. Matches the engine's defaults. */
const QUIET_BY_DEFAULT: ReadonlySet<NotifyEvent> = new Set<NotifyEvent>([
  "voiceJoin",
  "channelSwitch",
  "selfMute",
  "selfDeafen",
  "hangUp",
  "quit",
  "ownCameraStarted",
  "ownCameraStopped",
  "channelJoins",
  "partyJoined",
  "partyLeft",
  "viewerStarted",
  "viewerStopped",
  "cameraStarted",
  "cameraStopped",
]);

/** The defaults of a new profile: Both, your own actions and people coming and going Sound, no
 * system notifications. */
export function defaultEvents(): EventSettings {
  const events = {} as Record<NotifyEvent, EventNotify>;
  for (const event of ALL_EVENTS) {
    events[event] = { with: QUIET_BY_DEFAULT.has(event) ? "sound" : "both", system: false };
  }
  return events;
}

/** How many events notify or sound at all, for the wizard's summary. */
export function activeCount(events: EventSettings): number {
  return ALL_EVENTS.filter((event) => events[event].with !== "off").length;
}

/** The event whose choice decides about a notice of the engine's sound hub. */
export function eventOfNotice(kind: NoticeKind): NotifyEvent {
  switch (kind) {
    case "userJoined":
    case "userLeft":
      return "channelJoins";
    default:
      return kind;
  }
}

/**
 * How a notification shows, as the engine decides it (src-tauri/src/notifications.rs): nothing
 * without a notification, the toast while the window has focus, otherwise a system notification
 * when its checkbox is ticked. For the mock.
 */
export function outcomeOf(choice: EventNotify, focused: boolean): NotifyOutcome {
  if (!hasNotification(choice.with)) return "none";
  if (focused) return "toast";
  return choice.system ? "desktop" : "none";
}
