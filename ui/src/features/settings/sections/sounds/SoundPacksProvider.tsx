import { useCallback, useEffect, useState, type ReactNode } from "react";
import { getApi, type PackInfo } from "../../../../api";
import { SoundPacksContext } from "./soundPacks";

/** Loads the pack list once for the Sounds and Events cards of Settings → Notifications. */
export function SoundPacksProvider({ children }: { children: ReactNode }) {
  const [packs, setPacks] = useState<readonly PackInfo[]>([]);
  const [revision, setRevision] = useState(0);
  useEffect(() => {
    let active = true;
    getApi()
      .soundPacksList()
      .then(
        (list) => {
          if (active) setPacks(list);
        },
        (error: unknown) => {
          console.error("Listing the sound packs failed", error);
        },
      );
    return () => {
      active = false;
    };
  }, [revision]);
  const reload = useCallback(() => {
    setRevision((n) => n + 1);
  }, []);
  return (
    <SoundPacksContext.Provider value={{ packs, reload }}>{children}</SoundPacksContext.Provider>
  );
}
