import { EngineError, type MumblePluginFailure } from "../../api";

/** Every reason code; the record makes the compiler name a code that is missing here. */
const FAILURES: Record<MumblePluginFailure, true> = {
  notAllowed: true,
  disabledForRun: true,
  unavailable: true,
  unknownPlugin: true,
  unknownToken: true,
  notDropped: true,
  unsupportedFile: true,
  fileTooLarge: true,
  notAMumblePlugin: true,
  noVersionForThisComputer: true,
  invalidId: true,
  bundleUnreadable: true,
  bundleTooLarge: true,
  bundleTooManyEntries: true,
  bundleUnsafePath: true,
  bundleLink: true,
  bundleUnpackedTooLarge: true,
  bundleManifest: true,
  io: true,
  internal: true,
};

function isFailure(reason: string): reason is MumblePluginFailure {
  return Object.hasOwn(FAILURES, reason);
}

/**
 * The translation key (namespace "settings") of the text for a failed Mumble plugin request.
 * The reason code itself is never shown; anything unexpected gets the general text.
 */
export function failureKey(error: unknown): `mumblePlugins.error.${MumblePluginFailure}` {
  const reason =
    error instanceof EngineError && error.code === "mumblePlugin" && isFailure(error.message)
      ? error.message
      : "internal";
  return `mumblePlugins.error.${reason}`;
}
