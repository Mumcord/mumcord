import { useEffect, useRef, useState } from "react";
import { getApi, type RemoteControlState } from "../../api";

const IDLE: RemoteControlState = { commandLineReady: false, dbusReady: null, talkHeld: false };

/**
 * Remote control as the engine reports it (spec 23): whether the command line can reach
 * Mumcord and whether a remote command holds push-to-talk. Follows the engine's change event;
 * `reloadKey` reads it again when the caller knows it changed (e.g. the main switch).
 */
export function useRemoteControlState(reloadKey?: unknown): RemoteControlState {
  const [state, setState] = useState<RemoteControlState>(IDLE);
  // Counts the events, so a read that was overtaken by one does not undo it.
  const events = useRef(0);

  useEffect(
    () =>
      getApi().on("remoteControlState", (next) => {
        events.current += 1;
        setState(next);
      }),
    [],
  );

  useEffect(() => {
    let active = true;
    const seen = events.current;
    getApi()
      .remoteControlState()
      .then(
        (loaded) => {
          if (active && events.current === seen) setState(loaded);
        },
        (error: unknown) => {
          console.error("Reading the remote control state failed", error);
        },
      );
    return () => {
      active = false;
    };
  }, [reloadKey]);

  return state;
}
