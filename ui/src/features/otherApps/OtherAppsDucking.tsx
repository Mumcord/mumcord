import { useEffect } from "react";
import { getApi } from "../../api";
import { getVoiceServerId, subscribeAllServerChanges } from "../channels";
import { NOBODY, talkersFor, type Talkers } from "./talkers";

/**
 * Tells the engine who talks in the own voice channel, for lowering other applications
 * (spec 28). Only changes are sent; the engine adds the release delay and the fades.
 * Renders nothing.
 */
export function OtherAppsDucking() {
  useEffect(() => {
    let last = NOBODY;
    const send = (talkers: Talkers) => {
      if (talkers.others === last.others && talkers.me === last.me) return;
      last = talkers;
      getApi()
        .otherAppsSetTalking(talkers.others, talkers.me)
        .catch((error: unknown) => {
          console.warn("Telling the engine who talks failed", error);
        });
    };
    const unsubscribe = subscribeAllServerChanges((serverId, _change, state) => {
      const voice = getVoiceServerId();
      if (voice !== null && serverId !== voice) return;
      send(voice === null ? NOBODY : talkersFor(state));
    });
    return () => {
      unsubscribe();
      send(NOBODY);
    };
  }, []);
  return null;
}
