import { useEffect } from "react";
import { getApi } from "../../api";
import { getVoiceServerId, subscribeAllServerChanges } from "../channels";
import { ducker, listenDucker, someoneTalking } from "./ducking";

/**
 * Feeds both duckers from the voice server's talking state and hands their levels to the engine:
 * for watched screen-share sound (FR-2.76) and for auto-lowered listened channels (FR-17.25).
 * Renders nothing; the party player follows the video ducker itself.
 */
export function VideoDucking() {
  useEffect(() => {
    const unsubscribeServers = subscribeAllServerChanges((serverId, _change, state) => {
      const voice = getVoiceServerId();
      if (voice !== null && serverId !== voice) return;
      const talking = voice !== null && someoneTalking(state);
      ducker.setTalking(talking);
      listenDucker.setTalking(talking);
    });
    const unsubscribeLevel = ducker.subscribe((level) => {
      getApi()
        .screenShareSetSoundLevel(level)
        .catch((error: unknown) => {
          console.warn("Setting the screen share sound level failed", error);
        });
    });
    const unsubscribeListenLevel = listenDucker.subscribe((level) => {
      getApi()
        .listenSetLoweredLevel(level)
        .catch((error: unknown) => {
          console.warn("Setting the level of lowered listened channels failed", error);
        });
    });
    return () => {
      unsubscribeServers();
      unsubscribeLevel();
      unsubscribeListenLevel();
    };
  }, []);
  return null;
}
