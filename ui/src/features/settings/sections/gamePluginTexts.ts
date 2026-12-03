import type { GamePlugin, GamePluginFolderKind } from "../../../api";

/** The translation key of a folder kind (FR-19.83, FR-19.88). */
export function folderKindKey(kind: GamePluginFolderKind, protectedFolder: boolean) {
  if (kind === "mumbleInstallation" && protectedFolder) {
    return "gamePlugins.folderKind.mumbleInstallationProtected" as const;
  }
  return `gamePlugins.folderKind.${kind}` as const;
}

/** The row's title: the reported name once the plugin ran with this file, else its id. */
export function pluginTitle(plugin: GamePlugin): string {
  return plugin.name ?? plugin.id;
}

/** Turning on these asks for the confirmation of the file first (FR-19.86, FR-19.87). */
export function needsConsent(plugin: GamePlugin): boolean {
  return plugin.state === "needsConfirmation" || plugin.state === "changed";
}
