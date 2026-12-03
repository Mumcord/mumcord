import { useEffect, useState } from "react";
import { getApi, type Settings } from "../../../api";
import type { SystemEchoReferenceStatus } from "../../../bindings/commands";

/**
 * How "Also remove other apps' sound" is doing (specs/20, section 5); `null` until loaded. The
 * engine announces a capture that starts, fails or recovers, but not a changed setting, so the
 * status is read again whenever the settings record changes. That includes the record the engine
 * confirms after a save, which is when its answer reflects the new echo cancellation,
 * low-latency and switch values.
 */
export function useSystemEchoReferenceStatus(settings: Settings): SystemEchoReferenceStatus | null {
  const [status, setStatus] = useState<SystemEchoReferenceStatus | null>(null);

  useEffect(() => {
    let active = true;
    getApi()
      .systemEchoReferenceStatus()
      .then(
        (loaded) => {
          if (active) setStatus(loaded);
        },
        (error: unknown) => {
          console.error("Reading the system echo reference status failed", error);
        },
      );
    return () => {
      active = false;
    };
  }, [settings]);

  useEffect(
    () =>
      getApi().on("systemEchoReferenceChanged", (event) => {
        setStatus(event.status);
      }),
    [],
  );

  return status;
}
