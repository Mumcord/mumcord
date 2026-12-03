import { useEffect, useMemo, useState } from "react";
import { getApi, type CompanionUpdate } from "../../../api";

/**
 * What the backend tells an admin about the companions (Mumbot, Mumpeer) of each of `serverIds`
 * (spec 18), read once and kept current by `companionUpdatesChanged`. Servers without anything
 * to tell — all servers the user does not administer among them — have no entry.
 */
export function useCompanionUpdates(
  serverIds: readonly number[],
): ReadonlyMap<number, CompanionUpdate[]> {
  const key = serverIds.join(",");
  const ids = useMemo(() => (key === "" ? [] : key.split(",").map(Number)), [key]);
  const [state, setState] = useState<ReadonlyMap<number, CompanionUpdate[]>>(new Map());
  useEffect(() => {
    const api = getApi();
    let active = true;
    // An event may arrive before the first read answers; the event is newer then.
    const fromEvent = new Set<number>();
    const set = (serverId: number, companions: CompanionUpdate[]) => {
      setState((previous) => new Map(previous).set(serverId, companions));
    };
    const unsubscribe = api.on("companionUpdatesChanged", (event) => {
      if (!ids.includes(event.serverId)) return;
      fromEvent.add(event.serverId);
      set(event.serverId, event.companions);
    });
    for (const serverId of ids) {
      api.companionUpdates(serverId).then(
        (read) => {
          if (active && !fromEvent.has(serverId)) set(serverId, read);
        },
        (error: unknown) => {
          console.error("Reading the companion updates failed", error);
        },
      );
    }
    return () => {
      active = false;
      unsubscribe();
    };
  }, [ids]);
  // A value of a server that is no longer asked for is never returned.
  return useMemo(
    () =>
      new Map(
        [...state].filter(
          ([serverId, companions]) => ids.includes(serverId) && companions.length > 0,
        ),
      ),
    [state, ids],
  );
}
