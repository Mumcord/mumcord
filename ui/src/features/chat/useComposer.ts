/**
 * State and actions of the message input: text, an attachment tray of images, sending and inline errors.
 * Builds the HTML that goes to the server and enforces its size limits before sending.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { announce } from "../../a11y/announcer";
import { getApi, type ChatMessage } from "../../api";
import { shownServerId } from "../channels/serverStore";
import type { SendTarget } from "./conversationInfo";
import { readClipboardImage, readDroppedFiles, type DropFailure } from "./fileDrop";
import { FULL_ATTRIBUTE_RESERVE, fullImageTag, keepFullImage } from "./fullImage";
import { imageTag, prepareImage, type MessageLimits } from "./images";
import { applyMessageChange } from "./chatStore";
import { describeSendError } from "./errors";
import { quoteFor, quoteHtml, type ReplyQuote } from "./reply";
import { sendOwn } from "./sendMessage";
import { editedBody, hasKeptPicture, typedToHtml, type EditableParts } from "./typedText";
import { senderLabel } from "./serverSender";

/** One image in the attachment tray: being processed, or ready to send. */
export interface Attachment {
  id: number;
  name: string;
  status: "processing" | "ready";
  /** `data:` URL, already fitted to the server limit; empty while processing. */
  dataUrl: string;
  width: number;
  height: number;
  /** True when the picture had to be made smaller to fit the server limit. */
  scaled: boolean;
  /** Reference of the kept original when the picture had to be shrunk (FR-1.60c). */
  fullImage: string | null;
}

const noop = (): void => undefined;

/** An own message whose text is being edited in the message field (spec 21, section 5.2). */
export interface ComposerEdit {
  message: ChatMessage;
  /** The typed form of its text and the parts that stay as they are. */
  parts: EditableParts;
  /** Ends editing: after a save, a cancel, or when nothing changed. */
  onEnd: () => void;
  /**
   * Asks to delete the message, for a save with empty text (FR-21.8). Whoever handles it confirms
   * with the user first; editing goes on until the message is really gone.
   */
  onDelete?: ((message: ChatMessage) => void) | undefined;
}

export interface Composer {
  text: string;
  setText: (text: string) => void;
  attachments: Attachment[];
  /** Adds images to the tray; processing runs one by one in the background. */
  addFiles: (files: readonly File[]) => void;
  /** Adds image files dropped from the file manager (native drag and drop) by their paths. */
  addDroppedPaths: (paths: readonly string[]) => Promise<void>;
  /**
   * Adds what a paste could not hand over, read from the system clipboard: image files copied in
   * the file manager (issue #50), else copied image data such as a screenshot (issue #110).
   * `imageListed` says the paste listed an image it did not hand over, which is reported when the
   * clipboard has none either.
   */
  addFromClipboard: (imageListed: boolean) => Promise<void>;
  removeAttachment: (id: number) => void;
  error: string | null;
  /**
   * Sends the text and the images: the input empties at once and the messages show greyed until
   * confirmed (FR-2.74). While a message is edited, it saves the edit instead.
   */
  submit: () => void;
  /** Whether saving the edit would do anything; `false` while no message is edited. */
  canSave: boolean;
  /** Sends a link as its own message right away (GIF favorites); the typed text stays. */
  sendLink: (url: string) => Promise<void>;
}

/** How long an error stays under the message box before it goes away by itself. */
const ERROR_SHOWN_MS = 6000;

/**
 * `reply` is the message being replied to (FR-2.60): its quote goes in front of the text, and
 * `onReplied` runs once the reply is sent. `edit` is the own message being edited: its text is
 * loaded into the field, and what was typed before is put aside until editing ends.
 */
export function useComposer(
  target: SendTarget | null,
  limits: MessageLimits,
  reply: ReplyQuote | null = null,
  onReplied: () => void = noop,
  edit: ComposerEdit | null = null,
): Composer {
  const { t } = useTranslation("chat");
  const [text, setTextState] = useState("");
  // The text typed before editing began; it returns to the field when editing ends.
  const [aside, setAside] = useState("");
  const editId = edit?.message.id ?? null;
  const [loadedId, setLoadedId] = useState<string | null>(null);
  if (editId !== loadedId) {
    // Editing began, moved to another message or ended (also because the message was deleted
    // meanwhile): the field follows in the same render, so no frame shows the wrong text.
    setLoadedId(editId);
    if (loadedId === null) setAside(text);
    setTextState(edit === null ? aside : edit.parts.text);
    if (edit === null) setAside("");
  }
  // One save at a time: a second Enter must not send the same edit again.
  const saving = useRef(false);
  const [attachments, setAttachments] = useState<Attachment[]>([]);
  const [error, setError] = useState<string | null>(null);
  const nextId = useRef(1);
  // Files wait here so only one image is decoded at a time (keeps memory and the UI calm).
  const queue = useRef<Promise<void>>(Promise.resolve());
  const removed = useRef(new Set<number>());

  // A refused file leaves nothing behind to fix, so its error would otherwise stay until the next
  // keystroke; the message has been read (and announced) long before it goes away.
  useEffect(() => {
    if (error === null) return;
    const timer = setTimeout(() => {
      setError(null);
    }, ERROR_SHOWN_MS);
    return () => {
      clearTimeout(timer);
    };
  }, [error]);

  const setText = useCallback((next: string) => {
    setTextState(next);
    setError(null);
  }, []);

  const drop = useCallback((id: number) => {
    setAttachments((list) => list.filter((item) => item.id !== id));
  }, []);

  const process = useCallback(
    async (id: number, file: File) => {
      if (removed.current.has(id)) return;
      const result = await prepareImage(
        file,
        limits.image - imageTag("").length - FULL_ATTRIBUTE_RESERVE,
      );
      const fullImage = result.ok ? await keepFullImage(file, result.dataUrl) : null;
      if (removed.current.has(id)) return;
      if (!result.ok) {
        drop(id);
        const key = {
          notImage: "errors.onlyImages",
          unreadable: "errors.imageUnreadable",
          tooLarge: "errors.imageTooLarge",
          sourceTooLarge: "errors.sourceTooLarge",
        }[result.reason];
        setError(t(key, { name: file.name }));
        return;
      }
      setAttachments((list) =>
        list.map((item) =>
          item.id === id
            ? {
                ...item,
                status: "ready",
                dataUrl: result.dataUrl,
                width: result.width,
                height: result.height,
                scaled: result.scaled,
                fullImage,
              }
            : item,
        ),
      );
    },
    [drop, limits.image, t],
  );

  const addFiles = useCallback(
    (files: readonly File[]) => {
      setError(null);
      if (files.length === 0) return;
      if (!limits.allowHtml) {
        setError(t("errors.imagesNotAllowed"));
        return;
      }
      const images = files.filter((file) => file.type.startsWith("image/"));
      if (images.length < files.length) setError(t("errors.onlyImages"));
      const added = images.map((file) => ({ id: nextId.current++, file }));
      if (added.length === 0) return;
      setAttachments((list) => [
        ...list,
        ...added.map(({ id, file }): Attachment => ({
          id,
          name: file.name || t("composer.unnamedImage"),
          status: "processing",
          dataUrl: "",
          width: 0,
          height: 0,
          scaled: false,
          fullImage: null,
        })),
      ]);
      for (const { id, file } of added) {
        queue.current = queue.current.then(() => process(id, file));
      }
    },
    [limits.allowHtml, process, t],
  );

  /** Adds files read through the engine and reports the first one that could not be read. */
  const addRead = useCallback(
    ({ files, failures }: { files: File[]; failures: DropFailure[] }) => {
      addFiles(files);
      const failure = failures[0];
      if (failure !== undefined) {
        const key = {
          notImage: "errors.onlyImages",
          sourceTooLarge: "errors.sourceTooLarge",
          unreadable: "errors.imageUnreadable",
        }[failure.reason];
        setError(t(key, { name: failure.name }));
      }
    },
    [addFiles, t],
  );

  const addDroppedPaths = useCallback(
    async (paths: readonly string[]) => {
      setError(null);
      if (paths.length === 0) return;
      if (!limits.allowHtml) {
        setError(t("errors.imagesNotAllowed"));
        return;
      }
      addRead(await readDroppedFiles(paths));
    },
    [addRead, limits.allowHtml, t],
  );

  const addFromClipboard = useCallback(
    async (imageListed: boolean) => {
      let paths: string[];
      try {
        paths = await getApi().clipboardFiles();
      } catch (err) {
        console.error("reading the copied files failed", err);
        setError(t("errors.imageUnreadable"));
        return;
      }
      if (paths.length > 0) {
        await addDroppedPaths(paths);
        return;
      }
      const read = await readClipboardImage();
      if (read.files.length === 0 && read.failures.length === 0) {
        if (imageListed) setError(t("errors.imageUnreadable"));
        return;
      }
      addRead(read);
    },
    [addDroppedPaths, addRead, t],
  );

  const removeAttachment = useCallback(
    (id: number) => {
      removed.current.add(id);
      drop(id);
      setError(null);
    },
    [drop],
  );

  const tooLong =
    limits.text > 0 ? t("errors.tooLong", { max: limits.text }) : t("errors.tooLongNoLimit");

  const submit = useCallback(() => {
    if (target === null) return;
    if (attachments.some((item) => item.status === "processing")) return;
    const typed = typedToHtml(text, limits.allowHtml);
    if (typed === "" && attachments.length === 0) return;
    // The quote needs text to go with; images alone are sent without it.
    const body =
      typed !== "" && reply !== null ? quoteHtml(reply, limits.allowHtml) + typed : typed;
    if (body !== "" && limits.text > 0 && body.length > limits.text) {
      setError(t("errors.tooLong", { max: limits.text }));
      return;
    }
    setError(null);
    const serverId = shownServerId();
    // The server limit is per message, so the text and every image are separate messages in order.
    if (body !== "") {
      sendOwn(t, serverId, target, body, tooLong);
      setTextState("");
      if (reply !== null) onReplied();
    }
    for (const item of attachments) {
      sendOwn(
        t,
        serverId,
        target,
        fullImageTag(item.dataUrl, item.fullImage),
        t("errors.imageTooLarge"),
      );
      removed.current.add(item.id);
    }
    if (attachments.length > 0) setAttachments([]);
  }, [attachments, limits, onReplied, reply, t, target, text, tooLong]);

  const canSave =
    edit !== null &&
    (text.trim() !== "" || hasKeptPicture(edit.parts) || edit.onDelete !== undefined);

  const save = useCallback(() => {
    if (edit === null || saving.current) return;
    const { message, parts } = edit;
    const typed = typedToHtml(text, limits.allowHtml);
    if (typed === "" && !hasKeptPicture(parts)) {
      // Nothing would be left of the message: that is a deletion, which asks first (FR-21.8).
      edit.onDelete?.(message);
      return;
    }
    const html = editedBody(parts, typed);
    if (text.trim() === parts.text || html === message.body) {
      edit.onEnd();
      return;
    }
    // A kept picture counts against the server's limit for picture messages, text against its own.
    const pictures = hasKeptPicture(parts);
    if (pictures ? html.length > limits.image : limits.text > 0 && html.length > limits.text) {
      setError(pictures ? t("errors.imageTooLarge") : tooLong);
      return;
    }
    setError(null);
    saving.current = true;
    const serverId = shownServerId();
    // The words replies quote from the version that is replaced; the engine keys them (FR-21.40).
    const replaced = quoteFor(message, senderLabel(message), t("reply.image")).snippet;
    getApi()
      .editMessage(serverId, message.id, html, replaced)
      .then(
        (change) => {
          applyMessageChange(serverId, change);
          // An edit that waits for the connection is not done yet; its own line says so.
          announce(change.pending === null ? t("edit.announce") : t("pending.editNotSentLabel"));
          edit.onEnd();
        },
        (error: unknown) => {
          setError(describeSendError(t, error, tooLong));
        },
      )
      .finally(() => {
        saving.current = false;
      });
  }, [edit, limits, t, text, tooLong]);

  const sendLink = useCallback(
    (url: string) => {
      if (target === null) return Promise.resolve();
      const html = typedToHtml(url, limits.allowHtml);
      if (limits.text > 0 && html.length > limits.text) {
        setError(t("errors.tooLong", { max: limits.text }));
        return Promise.reject(new Error("link too long"));
      }
      setError(null);
      sendOwn(t, shownServerId(), target, html, tooLong);
      return Promise.resolve();
    },
    [limits, t, target, tooLong],
  );

  return {
    text,
    setText,
    attachments,
    addFiles,
    addDroppedPaths,
    addFromClipboard,
    removeAttachment,
    error,
    submit: edit === null ? submit : save,
    canSave,
    sendLink,
  };
}
