import type { TFunction } from "i18next";
import { EngineError, type ErrorCode } from "../../api";

/**
 * Plain-language text for a failed send; the server's own reason is only shown for denials.
 * `tooLarge` is the text the composer shows for its own size check, so a server refusal reads
 * the same.
 */
export function describeSendError(t: TFunction<"chat">, error: unknown, tooLarge: string): string {
  if (error instanceof EngineError) {
    switch (error.code) {
      case "messageTooLarge":
        return tooLarge;
      case "permissionDenied":
        return error.message
          ? t("errors.deniedWithReason", { reason: error.message })
          : t("errors.denied");
      case "notConnected":
        return t("errors.notConnected");
      default:
        break;
    }
  }
  console.error("Sending a chat message failed", error);
  return t("errors.generic");
}

/**
 * Plain-language text for a change of an own message (edit, delete, retry, discard) that did not
 * work; `fallback` names what failed when the reason is not one of the known ones.
 */
export function describeChangeError(
  t: TFunction<"chat">,
  error: unknown,
  fallback: string,
): string {
  if (error instanceof EngineError) {
    switch (error.code) {
      case "permissionDenied":
        return t("pending.refused");
      case "notConnected":
        return t("pending.notConnected");
      default:
        break;
    }
    console.error("Changing a chat message failed", error.code);
  } else {
    console.error("Changing a chat message failed", error);
  }
  return fallback;
}

/** Why the server refused a change that is kept as pending (FR-21.33), from its error kind. */
export function refusedReason(t: TFunction<"chat">, code: ErrorCode | null): string {
  return code === "messageTooLarge" ? t("errors.tooLongNoLimit") : t("pending.refused");
}
