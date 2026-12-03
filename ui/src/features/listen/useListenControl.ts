import { useState } from "react";
import { useTranslation } from "react-i18next";
import { getApi } from "../../api";
import { selfUser, useServerState, useVoiceServerId } from "../channels";
import { useListenedChannels } from "./listenStore";
import { showListenFailure } from "./notices";

export interface ListenControl {
  /** False on servers before 1.4: they cannot listen at all (FR-17.13). */
  supported: boolean;
  /** False when the server is known to refuse listening to this channel (FR-17.10). */
  allowed: boolean;
  /** The server confirmed the listener and the channel's voices are played. */
  listening: boolean;
  /** The user's own voice channel: there is nothing to listen to from outside (FR-17.1). */
  own: boolean;
  /** Listening is on, but this server does not play voice right now (FR-17.9). */
  paused: boolean;
  busy: boolean;
  /** Listening volume in percent, 0–150; 0 keeps listening but plays nothing (FR-17.20). */
  volumePercent: number;
  /** "Lower while my channel talks" (FR-17.24); on for a channel that is not listened to. */
  lowerWhileTalking: boolean;
  channel: string;
  /** Name of the user's own voice channel, if they are in one. */
  ownChannel: string | null;
  start: () => void;
  stop: () => void;
  /** Sets the listening volume; `save` is false while a slider is still being dragged. */
  setVolume: (percent: number, save: boolean) => void;
  /** Switches "Lower while my channel talks" for this channel. */
  setLowering: (on: boolean) => void;
}

/** Listen state of a channel of the shown server and the actions that change it. */
export function useListenControl(channelId: number): ListenControl {
  const { t } = useTranslation("listen");
  const server = useServerState();
  const voiceServer = useVoiceServerId();
  const listened = useListenedChannels();
  const [busy, setBusy] = useState(false);
  const channel = server.channels.get(channelId);
  const name = channel?.name ?? "";
  const ownChannelId = selfUser(server)?.channelId ?? null;
  // The voice server is the one that plays voice; every other connected server is read-only.
  const inVoice = server.serverId !== null && server.serverId === voiceServer;

  async function run(action: "start" | "stop") {
    const serverId = server.serverId;
    if (serverId === null || busy) return;
    setBusy(true);
    try {
      const api = getApi();
      if (action === "start") await api.channelListen(serverId, channelId);
      else await api.channelUnlisten(serverId, channelId);
    } catch (error) {
      showListenFailure(t, error, { serverId, channelId, channel: name });
    } finally {
      setBusy(false);
    }
  }

  const entry = listened.find((c) => c.channelId === channelId);
  const listening = entry !== undefined;
  return {
    supported: server.info?.followSupported ?? false,
    allowed: channel?.permissions.listen ?? false,
    listening,
    own: inVoice && ownChannelId === channelId,
    paused: listening && !inVoice,
    busy,
    volumePercent: entry?.volumePercent ?? 100,
    lowerWhileTalking: entry?.lowerWhileTalking ?? true,
    channel: name,
    ownChannel:
      inVoice && ownChannelId !== null ? (server.channels.get(ownChannelId)?.name ?? null) : null,
    start: () => {
      void run("start");
    },
    stop: () => {
      void run("stop");
    },
    setVolume: (percent, save) => {
      const serverId = server.serverId;
      if (serverId === null) return;
      getApi()
        .channelSetListenVolume(serverId, channelId, percent, save)
        .catch((error: unknown) => {
          console.error("Setting the listening volume failed", error);
        });
    },
    setLowering: (on) => {
      const serverId = server.serverId;
      if (serverId === null) return;
      getApi()
        .channelSetListenLowering(serverId, channelId, on)
        .catch((error: unknown) => {
          console.error("Switching the lowering of a listened channel failed", error);
        });
    },
  };
}
