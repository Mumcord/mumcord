/**
 * Display helpers of the "Mumble plugins" group (spec 19): the SHA-256 fingerprint of a plugin
 * file in groups of four characters (FR-19.53) and the texts a plugin row shows.
 */
import type { MumblePlugin } from "../../api";

function groupsOfFour(sha256: string): string[] {
  return (sha256.match(/.{1,4}/g) ?? []).map((group) => group.toUpperCase());
}

/** Every group of the fingerprint, e.g. "3F9A 12C4 …" with all 16 groups. */
export function fullFingerprint(sha256: string): string {
  return groupsOfFour(sha256).join(" ");
}

/** The first two groups, an ellipsis and the last group, e.g. "3F9A 12C4 … 8B01". */
export function shortFingerprint(sha256: string): string {
  const groups = groupsOfFour(sha256);
  if (groups.length <= 3) return groups.join(" ");
  return [...groups.slice(0, 2), "…", ...groups.slice(-1)].join(" ");
}

/** The name a row shows: what the plugin reported, else its bundle's name, else the file name. */
export function pluginName(plugin: MumblePlugin): string {
  return plugin.reportedName ?? plugin.bundleName ?? plugin.fileName;
}

/** The version a row shows; `null` where neither the plugin nor its bundle named one. */
export function pluginVersion(plugin: MumblePlugin): string | null {
  return plugin.reportedVersion ?? plugin.bundleVersion;
}
