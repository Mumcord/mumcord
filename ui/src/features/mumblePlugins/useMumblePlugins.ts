import { useEffect, useRef, useState } from "react";
import { getApi, type MumblePluginsOverview, type MumblePluginStatus } from "../../api";
import { pluginName } from "./format";

/** Something that happened to one Mumble plugin since the list was last loaded. */
export interface MumblePluginChange {
  name: string;
  what: MumblePluginStatus | "installed" | "removed" | "audioTooSlow";
}

interface Known {
  name: string;
  status: MumblePluginStatus;
  audioTooSlow: boolean;
}

function changesBetween(
  before: ReadonlyMap<string, Known>,
  after: ReadonlyMap<string, Known>,
): MumblePluginChange[] {
  const changes: MumblePluginChange[] = [];
  for (const [id, now] of after) {
    const was = before.get(id);
    if (was === undefined) changes.push({ name: now.name, what: "installed" });
    else if (was.status !== now.status) changes.push({ name: now.name, what: now.status });
    if (was !== undefined && !was.audioTooSlow && now.audioTooSlow) {
      changes.push({ name: now.name, what: "audioTooSlow" });
    }
  }
  for (const [id, was] of before) {
    if (!after.has(id)) changes.push({ name: was.name, what: "removed" });
  }
  return changes;
}

/**
 * The installed Mumble plugins, reloaded whenever the engine reports a change (a plugin
 * started, crashed, was installed …). `changes` names what the latest reload changed, for the
 * live region of the group.
 */
export function useMumblePlugins(): {
  overview: MumblePluginsOverview | null;
  loadFailed: boolean;
  changes: readonly MumblePluginChange[];
} {
  const [overview, setOverview] = useState<MumblePluginsOverview | null>(null);
  const [loadFailed, setLoadFailed] = useState(false);
  const [changes, setChanges] = useState<readonly MumblePluginChange[]>([]);
  const known = useRef<ReadonlyMap<string, Known> | null>(null);

  useEffect(() => {
    let active = true;
    // Only the answer to the latest request counts: an older, slower one must not win.
    let latest = 0;
    const api = getApi();
    const load = () => {
      latest += 1;
      const request = latest;
      api.mumblePluginsList().then(
        (loaded) => {
          if (!active || request !== latest) return;
          const now = new Map(
            loaded.plugins.map((p) => [
              p.id,
              { name: pluginName(p), status: p.status, audioTooSlow: p.audioTooSlow },
            ]),
          );
          // The first list is what the user opens the page on, not a change.
          if (known.current !== null) setChanges(changesBetween(known.current, now));
          known.current = now;
          setOverview(loaded);
          setLoadFailed(false);
        },
        (e: unknown) => {
          console.error("Listing the Mumble plugins failed", e);
          if (active && request === latest) setLoadFailed(true);
        },
      );
    };
    load();
    const off = api.on("mumblePluginsChanged", load);
    return () => {
      active = false;
      off();
    };
  }, []);

  return { overview, loadFailed, changes };
}
