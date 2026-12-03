/**
 * "Delete this message?" (spec 21, section 5.4): the confirmation every deletion of an own message
 * goes through, from the Delete action, the context menu and an edit saved with empty text. It
 * always shows what a deletion cannot do, so there is no way to skip it.
 */
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { announce } from "../../a11y";
import { getApi } from "../../api";
import { Dialog } from "../servers/Dialog";
import { applyMessageChange } from "./chatStore";
import { closeDeleteDialog, useDeleteRequest, type DeleteRequest } from "./deleteDialogStore";
import { describeChangeError } from "./errors";
import { messageText, quoteFor } from "./reply";

function messageField(): HTMLElement | null {
  return document.querySelector<HTMLElement>("textarea.chat-composer__input");
}

/** Renders the confirmation while one is open; mount once. */
export function DeleteDialogHost() {
  const open = useDeleteRequest();
  const wasOpen = useRef(false);
  useEffect(() => {
    if (open !== null) {
      wasOpen.current = true;
      return;
    }
    if (!wasOpen.current) return;
    wasOpen.current = false;
    // The message may be gone, and with it the button that opened the dialog: writing goes on in
    // the message field (an edit that was not deleted after all continues there).
    messageField()?.focus();
  }, [open]);
  if (open === null) return null;
  return <DeleteDialog key={open.message.id} request={open} />;
}

function DeleteDialog({ request: { serverId, message } }: { request: DeleteRequest }) {
  const { t, i18n } = useTranslation("chat");
  const cancelRef = useRef<HTMLButtonElement>(null);
  const leadId = useId();
  const warningId = useId();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const time = useMemo(
    () => new Intl.DateTimeFormat(i18n.language, { hour: "2-digit", minute: "2-digit" }),
    [i18n.language],
  );
  const imageLabel = t("reply.image");
  const shown = message.file?.name ?? (messageText(message) || imageLabel);

  const close = () => {
    closeDeleteDialog();
  };
  const confirm = () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    // The words replies quote from the message; the engine keys them (FR-21.40).
    const quoted = quoteFor(message, message.senderName, imageLabel).snippet;
    getApi()
      .deleteMessage(serverId, message.id, quoted)
      .then(
        (change) => {
          applyMessageChange(serverId, change);
          announce(change.pending === null ? t("delete.announce") : t("pending.notDeletedLabel"));
          close();
        },
        (failure: unknown) => {
          setBusy(false);
          setError(describeChangeError(t, failure, t("delete.failed")));
        },
      );
  };

  return (
    <Dialog
      title={t("delete.title")}
      onClose={close}
      role="alertdialog"
      initialFocus={cancelRef}
      describedBy={`${leadId} ${warningId}`}
    >
      <p className="delete-dialog__quote">
        <b>{message.senderName}</b> ·{" "}
        <time dateTime={message.sentAt}>{time.format(new Date(message.sentAt))}</time>
        <br />
        <span className="delete-dialog__text">{shown}</span>
      </p>
      <p id={leadId} className="delete-dialog__lead">
        {t("delete.lead")}
      </p>
      <p id={warningId} className="servers-dialog__warning">
        {t("delete.warning")}
      </p>
      {error !== null && (
        <p className="delete-dialog__error" role="alert">
          {error}
        </p>
      )}
      <div className="servers-dialog__actions">
        <button ref={cancelRef} type="button" className="button" onClick={close}>
          {t("delete.cancel")}
        </button>
        <button
          type="button"
          className="button servers-dialog__danger"
          aria-disabled={busy ? true : undefined}
          onClick={confirm}
        >
          {t("delete.confirm")}
        </button>
      </div>
    </Dialog>
  );
}
