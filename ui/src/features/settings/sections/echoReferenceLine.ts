import type { SystemEchoReferenceStatus } from "../../../bindings/commands";

/** The status lines of the row, named like their keys under `voice.echoReferenceStatus`. */
export type EchoReferenceLine =
  | "active"
  | "startsOnConnect"
  | "fallback"
  | "permissionNeeded"
  | "needsEchoCancellation"
  | "lowLatency"
  | "noPipewire"
  | "osTooOld"
  | "freebsd"
  | "unsupported";

export interface EchoReferenceView {
  /** The switch cannot be used right now; it keeps showing the stored value. */
  disabled: boolean;
  /** The line below the hint, `null` for none. */
  line: EchoReferenceLine | null;
}

export interface EchoReferenceConditions {
  /** `null` until the engine answered. */
  status: SystemEchoReferenceStatus | null;
  /** The stored setting. */
  enabled: boolean;
  /** A server is connected; before that nothing runs, whatever the engine last reported. */
  connected: boolean;
  freebsd: boolean;
}

function unavailableLine(
  reason: SystemEchoReferenceStatus["reason"],
  freebsd: boolean,
): EchoReferenceLine {
  switch (reason) {
    case "echo_cancellation_off":
      return "needsEchoCancellation";
    case "low_latency":
      return "lowLatency";
    case "no_pipewire":
      return "noPipewire";
    case "os_too_old":
      return "osTooOld";
    case "unsupported_platform":
    case null:
      return freebsd ? "freebsd" : "unsupported";
  }
}

/** What the row shows for a status: the table in specs/20, section 5. */
export function echoReferenceView({
  status,
  enabled,
  connected,
  freebsd,
}: EchoReferenceConditions): EchoReferenceView {
  if (status === null) return { disabled: false, line: null };
  if (status.state === "unavailable") {
    return { disabled: true, line: unavailableLine(status.reason, freebsd) };
  }
  if (!enabled) return { disabled: false, line: null };
  if (!connected) return { disabled: false, line: "startsOnConnect" };
  switch (status.state) {
    case "active":
      return { disabled: false, line: "active" };
    case "fallback":
      return { disabled: false, line: "fallback" };
    case "permission_needed":
      return { disabled: false, line: "permissionNeeded" };
    case "off":
      return { disabled: false, line: null };
  }
}
