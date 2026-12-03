import { getApi, type HotkeyAction } from "../../api";
import {
  getAllServerStates,
  getServerStateOf,
  getShownServerId,
  getVoiceServerId,
  selfUser,
  type ServerState,
} from "../channels/serverStore";
import { joinPreviousChannel } from "../channels/previousChannel";
import { announce } from "../../a11y";
import { i18n } from "../../i18n";
import { togglePositionalViewer } from "../positional/viewerStore";
import { triggerUiHotkey } from "./hotkeyBus";
import { toggleRecording } from "../recording/recordingActions";
import { stopReadingAloud } from "../readAloud/readingActions";

/** A server and a channel on it. */
interface VoicePlace {
  serverId: number;
  channelId: number;
}

/** The channel at `path` (names below the root), if the server has it. */
export function channelAt(state: ServerState, path: readonly string[]): number | null {
  const channels = [...state.channels.values()];
  let current = channels.find((c) => c.parentId === null);
  for (const name of path) {
    if (current === undefined) return null;
    const parent = current.id;
    current = channels.find((c) => c.parentId === parent && c.name === name);
  }
  return current?.id ?? null;
}

/** The names from below the root down to `channelId`, as stored by "switch to channel". */
export function channelPath(state: ServerState, channelId: number): string[] {
  const path: string[] = [];
  let channel = state.channels.get(channelId);
  while (channel !== undefined && channel.parentId !== null) {
    path.unshift(channel.name);
    channel = state.channels.get(channel.parentId);
  }
  return path;
}

/** The server whose own user mute and deafen apply to: voice, else the shown one. */
function ownServer(): number | null {
  return getVoiceServerId() ?? getShownServerId();
}

/** The next connected server after the voice server, with the own user's channel there. */
function nextVoicePlace(): VoicePlace | null {
  const connected = [...getAllServerStates()].filter(
    ([, state]) => state.connected && selfUser(state) !== undefined,
  );
  if (connected.length === 0) return null;
  const voice = getVoiceServerId();
  const at = connected.findIndex(([id]) => id === voice);
  const next = connected[(at + 1) % connected.length];
  if (next === undefined || next[0] === voice) return null;
  const [serverId, state] = next;
  const self = selfUser(state);
  return self === undefined ? null : { serverId, channelId: self.channelId };
}

/**
 * Runs a hotkey action (FR-3.72). Actions that do not apply right now (no connection) do nothing;
 * engine failures are logged, never shown as a dialog, since the user may be in another app.
 */
export async function runHotkey(action: HotkeyAction): Promise<void> {
  const api = getApi();
  switch (action.kind) {
    case "toggleMute":
    case "toggleDeafen": {
      const id = ownServer();
      const self = id === null ? undefined : selfUser(getServerStateOf(id));
      if (self === undefined) return;
      if (action.kind === "toggleMute") await api.setSelfMute(!self.selfMute);
      else await api.setSelfDeaf(!self.selfDeaf);
      return;
    }
    case "toggleDnd": {
      const state = await api.dndState();
      await api.dndSet(!state.manual);
      return;
    }
    case "joinLeaveVoice": {
      if (getVoiceServerId() !== null) {
        await api.voiceLeave();
        return;
      }
      const shown = getShownServerId();
      const self = shown === null ? undefined : selfUser(getServerStateOf(shown));
      if (shown !== null && self !== undefined) await api.channelJoin(shown, self.channelId);
      return;
    }
    case "switchVoiceServer": {
      const next = nextVoicePlace();
      if (next !== null) await api.channelJoin(next.serverId, next.channelId);
      return;
    }
    case "switchChannel": {
      const state = getServerStateOf(action.serverId);
      const channelId = state.connected ? channelAt(state, action.path) : null;
      if (channelId !== null) await api.channelJoin(action.serverId, channelId);
      return;
    }
    case "previousChannel": {
      // On the voice server, else the shown one (issue #871); why it cannot go back is a toast.
      const id = ownServer();
      if (id !== null) await joinPreviousChannel(id);
      return;
    }
    case "togglePositional": {
      // On top of the stored settings, so the setting follows everywhere (FR-25.20); works
      // without a connection too (FR-25.25).
      const current = await api.settingsGet();
      const enabled = !current.positional.enabled;
      await api.settingsUpdate({ ...current, positional: { ...current.positional, enabled } });
      announce(
        i18n.t(enabled ? "settings:positional.announceOn" : "settings:positional.announceOff"),
      );
      return;
    }
    case "openPositionalViewer":
      // The engine brings the window to the front; pressing again closes the viewer (FR-25.22).
      togglePositionalViewer();
      return;
    case "toggleMemberColumn":
    case "openQuickSettings":
      triggerUiHotkey(action.kind);
      return;
    case "openMumcord":
      // The engine brings the window to the front itself; in the window it is already there.
      return;
    case "toggleRecording":
      // Starts with the saved defaults, never the dialog; the first start shows the consent
      // notice instead, and the app brings the window to the front for it (FR-26.33).
      await toggleRecording("hotkey");
      return;
    case "stopReading":
      await stopReadingAloud();
      return;
  }
}

/**
 * The camera default (issue #584) while the window has the focus: the same thing the engine's
 * camera hotkey does (FR-8.20) — off at once while it is on, otherwise the preview opens.
 */
export async function runCameraHotkey(): Promise<void> {
  const api = getApi();
  const view = await api.cameraView();
  if (view !== null && (view.state === "requesting" || view.state === "onAir")) {
    await api.cameraTurnOff(view.serverId);
    return;
  }
  // The preview is already open, or there is no voice server to use the camera on.
  if (view?.state === "preview") return;
  const voice = getVoiceServerId();
  if (voice === null) return;
  // The engine reports the preview, and the dialog opens with it.
  await api.cameraPreviewStart(voice);
}
