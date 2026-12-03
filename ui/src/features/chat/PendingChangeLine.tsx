/**
 * Under an own message whose edit or deletion others do not have yet (spec 21, section 5.6,
 * FR-21.33 … FR-21.35): what is the matter, and "Retry" / "Discard edit". Built like the
 * "Not sent." line of a message that could not be sent (`SendFailure`).
 */
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { announce } from "../../a11y";
import { getApi, type MessageChange, type PendingChange } from "../../api";
import { shownServerId } from "../channels/serverStore";
import { applyMessageChange } from "./chatStore";
import { describeChangeError, refusedReason } from "./errors";

export function PendingChangeLine({
  messageId,
  pending,
}: {
  messageId: string;
  pending: PendingChange;
}) {
  const { t } = useTranslation("chat");
  const [busy, setBusy] = useState(false);
  // Why the last Retry or Discard did not work; it replaces the reason until the next try.
  const [failure, setFailure] = useState<string | null>(null);

  const run = (
    act: (serverId: number) => Promise<MessageChange>,
    done: (change: MessageChange) => void,
  ) => {
    if (busy) return;
    setBusy(true);
    setFailure(null);
    const serverId = shownServerId();
    act(serverId)
      .then(
        (change) => {
          applyMessageChange(serverId, change);
          done(change);
        },
        (error: unknown) => {
          const text = describeChangeError(t, error, t("pending.failed"));
          setFailure(text);
          announce(text, "assertive");
        },
      )
      .finally(() => {
        setBusy(false);
      });
  };
  const retry = () => {
    run(
      (serverId) => getApi().messageChangeRetry(serverId, messageId),
      (change) => {
        if (change.pending !== null) return;
        announce(change.deletedAt === null ? t("edit.announce") : t("delete.announce"));
      },
    );
  };
  const discard = () => {
    run(
      (serverId) => getApi().messageChangeDiscard(serverId, messageId),
      () => undefined,
    );
  };

  const edit = pending.kind === "edit";
  const expired = pending.state === "expired";
  const reason =
    failure ??
    (pending.state === "refused" ? refusedReason(t, pending.error) : t("pending.notConnected"));
  let label: string;
  if (expired) label = t("pending.expired");
  else label = edit ? t("pending.editNotSentLabel") : t("pending.notDeletedLabel");

  return (
    <div className="chat-failed" role="group" aria-label={label}>
      <p className="chat-failed__reason">
        <svg viewBox="0 0 24 24" width="14" height="14" aria-hidden="true" focusable="false">
          <circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" strokeWidth="2" />
          <path
            d="M12 7v6M12 16.5v.5"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
          />
        </svg>{" "}
        {expired ? (
          (failure ?? t("pending.expired"))
        ) : (
          <>
            <strong>{edit ? t("pending.editNotSent") : t("pending.notDeleted")}</strong> {reason}
            {edit ? ` ${t("pending.othersSeeOriginal")}` : null}
          </>
        )}
      </p>
      <div className="chat-failed__actions">
        {expired ? (
          <button type="button" className="chat-failed__button" onClick={discard}>
            {t("pending.dismiss")}
          </button>
        ) : (
          <>
            <button type="button" className="chat-failed__button" onClick={retry}>
              {t("failed.retry")}
            </button>
            {edit ? (
              <button type="button" className="chat-failed__button" onClick={discard}>
                {t("pending.discard")}
              </button>
            ) : null}
          </>
        )}
      </div>
    </div>
  );
}
