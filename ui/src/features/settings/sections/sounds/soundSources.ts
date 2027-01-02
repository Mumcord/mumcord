import type { CustomSoundView, NotifyEvent, PackInfo, Settings, SoundTheme } from "../../../../api";

/** The pack sound an event's ▶ preview plays (`Sound::of_event` in the engine). */
export const EVENT_PREVIEW_SOUND: Record<NotifyEvent, string> = {
  message: "message",
  mention: "mention",
  channelJoins: "user_joined",
  serverPresence: "server_joined",
  voiceJoin: "voice_join",
  channelSwitch: "channel_switch",
  selfMute: "mute",
  selfDeafen: "deafen",
  hangUp: "hang_up",
  quit: "quit",
  partyStarted: "party_started",
  partyJoined: "party_joined",
  partyLeft: "party_left",
  shareStarted: "share_started",
  shareStopped: "share_stopped",
  viewerStarted: "viewer_started",
  viewerStopped: "viewer_stopped",
  cameraStarted: "camera_started",
  cameraStopped: "camera_stopped",
  ownCameraStarted: "own_camera_started",
  ownCameraStopped: "own_camera_stopped",
  pluginActivity: "plugin_activity",
  pluginEvent: "plugin_event",
  kicked: "kicked",
  banned: "banned",
};

/** The sounds that exist only as the second sound of an event (`Sound::event`). */
const SECOND_SOUNDS: Record<string, NotifyEvent> = {
  user_left: "channelJoins",
  server_left: "serverPresence",
  unmute: "selfMute",
  undeafen: "selfDeafen",
};

/** Every sound a pack can bring (`SOUND_NAMES`). */
export const SOUND_COUNT = 29;

/** The bundled pack new profiles start with (#1113); its card comes first. */
export const DEFAULT_PACK = "lo-fi";

/** The event a pack sound belongs to; `null` for a name Mumcord does not know. */
export function eventOfSound(name: string): NotifyEvent | null {
  const second = SECOND_SOUNDS[name];
  if (second !== undefined) return second;
  const entry = Object.entries(EVENT_PREVIEW_SOUND).find(([, sound]) => sound === name);
  return entry ? (entry[0] as NotifyEvent) : null;
}

/** Where the sound of one event comes from, by the engine's priority. */
export type SoundSource =
  | { kind: "custom"; own: CustomSoundView }
  | { kind: "pack"; pack: PackInfo; notIn: PackInfo | null }
  | { kind: "theme"; theme: SoundTheme; notIn: PackInfo | null };

/** The chosen pack, if it is still installed. */
export function chosenPack(settings: Settings, packs: readonly PackInfo[]): PackInfo | null {
  return packs.find((pack) => pack.id === settings.soundPack) ?? null;
}

/** Packs that can fill the gaps of the chosen one: complete, and not the chosen one itself. */
export function fallbackPacks(settings: Settings, packs: readonly PackInfo[]): PackInfo[] {
  return packs.filter(
    (pack) => pack.sounds.length === SOUND_COUNT && pack.id !== settings.soundPack,
  );
}

/** The pack that fills the gaps of the chosen one; `null` while the sound theme does. */
export function fallbackPack(settings: Settings, packs: readonly PackInfo[]): PackInfo | null {
  return (
    fallbackPacks(settings, packs).find((pack) => pack.id === settings.soundFallbackPack) ?? null
  );
}

/** The settings change that chooses a pack; a pack cannot fill its own gaps. */
export function choosePack(
  settings: Settings,
  id: string,
): { soundPack: string; soundFallbackPack: string | null } {
  const { soundFallbackPack } = settings;
  return { soundPack: id, soundFallbackPack: soundFallbackPack === id ? null : soundFallbackPack };
}

export function sourceOf(
  event: NotifyEvent,
  settings: Settings,
  packs: readonly PackInfo[],
): SoundSource {
  const own = settings.customSounds.find((entry) => entry.event === event);
  if (own !== undefined) return { kind: "custom", own };
  const pack = chosenPack(settings, packs);
  if (pack?.sounds.includes(EVENT_PREVIEW_SOUND[event])) {
    return { kind: "pack", pack, notIn: null };
  }
  const fallback = pack && fallbackPack(settings, packs);
  if (fallback) return { kind: "pack", pack: fallback, notIn: pack };
  return { kind: "theme", theme: settings.soundTheme, notIn: pack };
}
