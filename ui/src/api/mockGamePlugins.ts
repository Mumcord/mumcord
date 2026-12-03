import type { GamePlugin, GamePluginConsent, GamePlugins } from "../bindings/commands";

/** `?mockGamePlugins=states`: one plugin in every state of spec 19 section 16.6, with the
 * one-time information line, for trying and photographing the group. */
export type GamePluginsVariant = "default" | "states";

export function gamePluginsVariant(search: string): GamePluginsVariant {
  return new URLSearchParams(search).get("mockGamePlugins") === "states" ? "states" : "default";
}

const FINGERPRINT = "3f9a12c4".padEnd(60, "0") + "8b01";

function plugin(id: string, fields: Partial<GamePlugin>): GamePlugin {
  return {
    id,
    name: null,
    version: null,
    fileName: `lib${id}.so`,
    folder: "/usr/lib/mumble/plugins",
    folderKind: "mumbleInstallation",
    protected: true,
    size: 84_312,
    sha256: FINGERPRINT,
    origin: null,
    updatedByInstallation: false,
    enabled: false,
    state: "needsConfirmation",
    ...fields,
  };
}

function seed(variant: GamePluginsVariant): GamePlugin[] {
  // One official game plugin as found in a Mumble installation; no game runs in the mock.
  if (variant === "default") return [plugin("gtav", {})];
  const confirmed = { origin: "confirmed", version: "1.0.0" } as const;
  const userFolder = "/home/zoe/.local/share/Mumble/Mumble/Plugins";
  return [
    plugin("gtav", {
      ...confirmed,
      name: "Grand Theft Auto V",
      enabled: true,
      state: "deliveringPositions",
      origin: "carriedOver",
    }),
    plugin("rl", { name: "Rocket League", ...confirmed, enabled: true, state: "on" }),
    plugin("bf1", { folder: userFolder, folderKind: "userMumble", protected: false }),
    plugin("wow", {
      name: "World of Warcraft",
      ...confirmed,
      state: "changed",
      folder: userFolder,
      folderKind: "userMumble",
      protected: false,
    }),
    plugin("cod2", {
      name: "Call of Duty 2",
      ...confirmed,
      enabled: true,
      state: "on",
      origin: "followedProtectedUpdate",
      updatedByInstallation: true,
    }),
    plugin("l4d", { name: "Left 4 Dead", ...confirmed, state: "incompatible" }),
    plugin("arma3", { state: "cannotLoad", origin: "confirmed" }),
    plugin("gw2", { name: "Guild Wars 2", ...confirmed, state: "stoppedAfterCrash" }),
    plugin("sto", { name: "Star Trek Online", ...confirmed, state: "notResponding" }),
    plugin("link", { state: "managedElsewhere", folderKind: "mumcord", protected: false }),
  ];
}

/** The Game plugins of the mock (spec 19 section 16): the list, the consent dialog's file and
 * the one-time information line. */
export function createMockGamePlugins(variant: GamePluginsVariant) {
  let plugins = seed(variant);
  let notice = variant === "states";
  let disabledForRun = false;
  let nextToken = 1;
  const pending = new Map<string, string>();

  const overview = (): GamePlugins => ({
    plugins: plugins.map((p) => ({ ...p })),
    notice,
    disabledForRun,
  });
  const update = (id: string, fields: Partial<GamePlugin>) => {
    plugins = plugins.map((p) => (p.id === id ? { ...p, ...fields } : p));
  };
  const find = (id: string) => plugins.find((p) => p.id === id);

  return {
    overview,
    find,
    /** `null` when the switch may change, else why not. */
    setEnabled(id: string, enabled: boolean): "notFound" | "needsConfirmation" | null {
      const p = find(id);
      if (!p) return "notFound";
      if (enabled && (p.state === "needsConfirmation" || p.state === "changed")) {
        return "needsConfirmation";
      }
      update(id, { enabled, state: enabled ? "on" : "off" });
      return null;
    },
    consent(id: string): GamePluginConsent | null {
      const p = find(id);
      if (!p) return null;
      const token = `game-${String(nextToken++)}`;
      pending.set(token, id);
      return {
        token,
        id,
        fileName: p.fileName,
        folder: p.folder,
        folderKind: p.folderKind,
        protected: p.protected,
        size: p.size,
        sha256: p.sha256,
      };
    },
    cancel(token: string) {
      pending.delete(token);
    },
    /** The id approved, or `null` for an unknown token. */
    approve(token: string): string | null {
      const id = pending.get(token);
      if (id === undefined) return null;
      pending.delete(token);
      // The mock's plugin "reports" its name at once, as a real one does at its first start.
      const reported = id === "gtav" ? "Grand Theft Auto V" : id;
      update(id, {
        enabled: true,
        state: "on",
        origin: "confirmed",
        name: reported,
        version: "1.0.0",
      });
      return id;
    },
    dismissNotice() {
      notice = false;
    },
    setManagedElsewhere(id: string, managed: boolean) {
      update(id, {
        state: managed ? "managedElsewhere" : "needsConfirmation",
        enabled: false,
      });
    },
    setDisabledForRun(on: boolean) {
      disabledForRun = on;
    },
    setNotice(on: boolean) {
      notice = on;
    },
  };
}
