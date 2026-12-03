import type { ReadAloudAvailability } from "../../api";

/** Settings keys of the reasons why read aloud cannot be turned on (spec 22 section 5.4). */
export type UnavailableKey =
  | "readAloud.unavailable.dispatcherMissing"
  | "readAloud.unavailable.dispatcherNoVoice"
  | "readAloud.unavailable.windowsNoVoice"
  | "readAloud.unavailable.macNoVoice"
  | "readAloud.unavailable.notResponding";

/**
 * The reason to show for `availability` on the system `os` (as the app info names it), or
 * `null` while read aloud can be used or was not checked yet.
 */
export function unavailableKey(
  availability: ReadAloudAvailability,
  os: string | undefined,
): UnavailableKey | null {
  const system = (os ?? "").toLowerCase();
  switch (availability) {
    case "unknown":
    case "available":
      return null;
    case "notResponding":
      return "readAloud.unavailable.notResponding";
    case "notInstalled":
    case "noVoice":
      if (system.startsWith("windows")) return "readAloud.unavailable.windowsNoVoice";
      if (system.startsWith("macos") || system.startsWith("mac os")) {
        return "readAloud.unavailable.macNoVoice";
      }
      return availability === "notInstalled"
        ? "readAloud.unavailable.dispatcherMissing"
        : "readAloud.unavailable.dispatcherNoVoice";
  }
}

/** The switch cannot be turned on: no service or no voice. A service that stopped answering
 * is tried again with the next message (FR-22.49), so the switch stays usable then. */
export function blocksSwitch(availability: ReadAloudAvailability): boolean {
  return availability === "notInstalled" || availability === "noVoice";
}
