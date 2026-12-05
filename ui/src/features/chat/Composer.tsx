/**
 * Message input (issue #596): one compact bar with the text field on top and the icon row below.
 * The bar starts on a single line, grows with the text up to about six lines and scrolls from
 * there; the formatting toolbar is a pill on its top-left edge while the cursor is inside and the
 * bar carries the only focus ring. The send button is muted until there is anything to send, and
 * without the text-message permission the bar becomes a locked note instead of an input.
 *
 * Markdown with shortcuts, Enter to send (Shift+Enter for a new line), images (one or several) by
 * button, paste or drop into an attachment tray, and inline errors such as a denied permission or
 * a too-large image. While replying (FR-2.60) a preview of the quoted message sits above the bar;
 * × or Escape cancels it. While an own message is edited (spec 21, section 5.2) the bar holds its
 * text instead: a strip names the message, Send becomes Save next to Cancel, and the Up arrow in
 * the empty field starts editing the last own message.
 */
import {
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ClipboardEvent,
  type DragEvent,
  type KeyboardEvent,
} from "react";
import { Trans, useTranslation } from "react-i18next";
import { ComposerIcon } from "../../components/ComposerIcon";
import type { ChatMessage, Conversation } from "../../api";
import { isFileDrag } from "../../app/nativeDrag";
import { selfUser, useServerSelector } from "../channels";
import { useNoRelayHint } from "../files/composer/noRelayHint";
import { RefusalAction } from "../p2p/RefusalAction";
import { useGuestRelayBlock } from "../p2p/useGuestRelayBlock";
import { needsDecision, openRelayDetails } from "../p2p/relayTrust";
import { useRelayInfo } from "../p2p/useRelayInfo";
import { useServers } from "../servers";
import { useAvatars } from "../members/useAvatars";
import type { SendTarget } from "./conversationInfo";
import { ChatActionRow } from "./ChatActionRow";
import { AttachmentTray } from "./AttachmentTray";
import { hasNativeFileDrop, isOverRect, onNativeFileDrop, takesDrops } from "./fileDrop";
import { FormatToolbar } from "./FormatToolbar";
import { GifPicker } from "./GifPicker";
import { applyFormat, formatForKey, type Edit, type Format } from "./formatting";
import type { MessageLimits } from "./images";
import {
  findMentionQuery,
  insertMention,
  optionId,
  rankGroupMentions,
  rankMentionCandidates,
  type MentionQuery,
} from "./mentions";
import {
  findChannelQuery,
  insertChannelMention,
  mentionableChannels,
  rankChannelCandidates,
} from "./channelMentions";
import { MentionPicker, type MentionOption } from "./MentionPicker";
import { EmojiButton } from "../emoji/EmojiButton";
import { EmojiSuggestMenu } from "../emoji/EmojiSuggestMenu";
import { searchEmoji, useEmojiNames, withTone, type SearchHit } from "../emoji/data";
import { completeShortcode, findEmojiQuery, insertEmoji, type EmojiQuery } from "../emoji/suggest";
import { recordEmojiUse, usageCount, useSkinTone } from "../emoji/usage";
import { SlashPicker } from "./SlashPicker";
import { commandOptionId, useSlashCommands } from "./slashCommands";
import { useAdminSlash } from "../admin/commands/useAdminSlash";
import { messageText, snippet, type ReplyQuote } from "./reply";
import type { EditableParts } from "./typedText";
import { credentialLinks as countCredentials, mumbleLinks } from "./mumbleLink";
import { MumbleLinkCard } from "./MumbleLinkCard";
import { useComposer } from "./useComposer";
import { FileChipTray } from "../files/composer/FileChipTray";
import { DropChoice } from "../files/composer/DropChoice";
import { splitDropped } from "../files/composer/dropSplit";
import { FileDropOverlay } from "../files/composer/FileDropOverlay";
import { PaperclipButton } from "../files/composer/PaperclipButton";
import { unavailableText } from "../files/composer/unavailableText";
import { useFileChips } from "../files/composer/useFileChips";
import { useFileDrop } from "../files/composer/useFileDrop";
import { isHiddenBot } from "../channels/mumcord";

export interface ComposerProps {
  target: SendTarget | null;
  /** The conversation being typed in; a command's result line lands here (issue #378). */
  conversation: Conversation;
  limits: MessageLimits;
  /** Accessible name and placeholder, e.g. "Message #Lobby". */
  label: string;
  /** Why writing is impossible right now (no permission, person offline); disables the input. */
  blockedReason: string | null;
  /** The link-previews privacy switch: off means the GIF picker loads nothing from the web. */
  linkPreviews?: boolean;
  /** The message being replied to, shown as a preview and quoted in the sent message. */
  reply?: ReplyQuote | null;
  onCancelReply?: () => void;
  /** The own message being edited in the field (spec 21), with its text taken apart. */
  editing?: { message: ChatMessage; parts: EditableParts } | null;
  /** Ends editing: Cancel, Escape, a save, or a save that changed nothing. */
  onEndEdit?: () => void;
  /**
   * The Up arrow in the empty field: starts editing the last own message that can be edited.
   * Returns whether there was one.
   */
  onEditLast?: () => boolean;
  /**
   * Asks to delete a message whose edit was saved with empty text (FR-21.8); the handler confirms
   * with the user. Without it, such a save does nothing.
   */
  onDeleteMessage?: ((message: ChatMessage) => void) | undefined;
}

// Up arrow, as in the mockup: sending is a plain "send", not a paper plane.
const IMAGE_ICON = "M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4M15 9h.01";
const SEND_ICON = "M12 19V5M5 12l7-7 7 7";
const CANCEL_ICON = "M6 6l12 12M18 6L6 18";
const EDIT_ICON = "M12 20h9M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4z";
const SAVE_ICON = "M5 12.5l4.5 4.5L19 7.5";
const LOCK_ICON = ["M5 11h14v9H5z", "M8 11V8a4 4 0 0 1 8 0v3"];

/** `DataTransferItemList` is a list, not an iterable, so it is read by index. */
function clipboardItems(data: DataTransfer): DataTransferItem[] {
  const items = data.items;
  const out: DataTransferItem[] = [];
  for (let i = 0; i < items.length; i += 1) {
    const item = items[i];
    if (item !== undefined) out.push(item);
  }
  return out;
}

/**
 * Files of a paste. WebKitGTK does not fill `clipboardData.files` for a clipboard image (issue
 * #50): a screenshot arrives as an item only, so reading `files` alone makes the paste do nothing.
 * It sometimes hands over a clipboard image as an empty file, which counts as not handed over
 * (issue #110).
 */
function pasteFiles(data: DataTransfer): File[] {
  const files = Array.from(data.files);
  const handed =
    files.length > 0
      ? files
      : clipboardItems(data)
          .filter((item) => item.kind === "file")
          .map((item) => item.getAsFile())
          .filter((file): file is File => file !== null);
  return handed.filter((file) => file.size > 0);
}

/**
 * Whether a paste holds files copied in the file manager that the webview keeps to itself: WebKitGTK
 * lists `text/uri-list` for them but gives neither `File` objects nor the paths (issue #50). A
 * copied web link also comes as `text/uri-list`, but its URLs stay readable.
 */
function hasHiddenFiles(data: DataTransfer): boolean {
  if (!data.types.includes("text/uri-list")) return false;
  return data
    .getData("text/uri-list")
    .split(/\r?\n/)
    .every((line) => line.trim() === "" || line.startsWith("#") || line.startsWith("file:"));
}

/**
 * Whether a paste holds text the input takes as it is. A paste without it may still hold copied
 * image data the webview did not hand over (issue #110).
 */
function hasText(data: DataTransfer): boolean {
  return data.types.includes("text/plain") || data.types.includes("text/uri-list");
}

export function Composer({
  target,
  conversation,
  limits,
  label,
  blockedReason,
  linkPreviews = false,
  reply = null,
  onCancelReply,
  editing = null,
  onEndEdit,
  onEditLast,
  onDeleteMessage,
}: ComposerProps) {
  const { t } = useTranslation("chat");
  const { t: tFiles } = useTranslation("files");
  const { t: tP2p } = useTranslation("p2p");
  const edit = useMemo(
    () =>
      editing === null || onEndEdit === undefined
        ? null
        : { ...editing, onEnd: onEndEdit, onDelete: onDeleteMessage },
    [editing, onEndEdit, onDeleteMessage],
  );
  const editingId = edit?.message.id ?? null;
  const composer = useComposer(target, limits, reply, onCancelReply, edit);
  const inChannelTarget = target?.kind === "channel";
  const fileChips = useFileChips(inChannelTarget);
  const serverId = useServerSelector((state) => state.serverId);
  const { servers } = useServers();
  const server = servers.find((entry) => entry.id === serverId);
  const serverName = server ? server.label || server.address : "";
  const relayInfo = useRelayInfo(inChannelTarget ? serverId : null);
  // A changed relay that waits for trust blocks files like a missing one, but says so (#600).
  const relayWaiting =
    fileChips.unavailable?.kind === "noRelay" && relayInfo !== null && needsDecision(relayInfo);
  const noRelayHint = useNoRelayHint(
    serverId,
    fileChips.unavailable === null
      ? false
      : fileChips.unavailable.kind === "noRelay" && !relayWaiting,
  );
  // A guest on a relay for registered users only is told before trying (#601).
  const guestBlocked = useGuestRelayBlock(inChannelTarget ? serverId : null);
  // Only the plain "no relay" hint can be closed (#579); the others ask for an action.
  const reasonShown =
    inChannelTarget &&
    ((fileChips.unavailable === null && guestBlocked) ||
      (fileChips.unavailable !== null &&
        (relayWaiting || !(fileChips.unavailable.kind === "noRelay" && noRelayHint.hidden))));
  const reasonText =
    fileChips.unavailable !== null
      ? relayWaiting
        ? tP2p("trust.filesBlocked")
        : unavailableText(tP2p, fileChips.unavailable)
      : guestBlocked
        ? tP2p("refusalAction.filesRegisteredOnly")
        : null;
  const reasonId = useId();
  // A `mumble://` link the user typed is shown as its card before sending (issue #175).
  const previewLinks = useMemo(() => mumbleLinks(composer.text), [composer.text]);
  const credentialLinks = useMemo(() => countCredentials(previewLinks), [previewLinks]);
  const fileInput = useRef<HTMLInputElement>(null);
  const formRef = useRef<HTMLFormElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  // Selection to restore once a formatting edit has been rendered into the textarea.
  const pendingSelection = useRef<(Edit & { keepFocus?: boolean }) | null>(null);
  const hintId = useId();
  const errorId = useId();
  const pickerId = useId();
  const commandListId = `${pickerId}-commands`;
  const disabled = blockedReason !== null;
  // Mumcord's own admin commands, then the plugins' (FR-10.30, FR-6.43): a typed command goes to
  // the engine or its plugin, never into the chat.
  // The text of a message being edited is never a command, even when it starts with a slash.
  const noCommands = disabled || edit !== null;
  const admin = useAdminSlash(composer.text, composer.setText, noCommands, conversation);
  const slash = useSlashCommands(composer.text, composer.setText, noCommands, admin);

  // Mention autocomplete (FR-1.51).
  const [caret, setCaret] = useState(0);
  const [active, setActive] = useState(0);
  // The `@query` whose list was closed (Escape or a pick); it stays closed while the query still
  // begins with that text, so a picked "@Ann " does not reopen for the longer name "Ann Lee".
  const [dismissed, setDismissed] = useState<MentionQuery | null>(null);
  const users = useServerSelector((state) => state.users);
  const selfSession = useServerSelector((state) => state.selfSession);
  const ownChannel = useServerSelector((state) => selfUser(state)?.channelId ?? null);
  // A slash line is a command; its own picker offers the people or channels an argument takes,
  // so neither the @ nor the # list opens on top of it (issues #378, #643).
  const slashLine = composer.text.startsWith("/");
  const atQuery = useMemo(
    () => (disabled || slashLine ? null : findMentionQuery(composer.text, caret)),
    [composer.text, caret, disabled, slashLine],
  );
  // `#` suggests the server's channels (issue #643); the query nearer the caret wins.
  const hashQuery = useMemo(
    () => (disabled || slashLine ? null : findChannelQuery(composer.text, caret)),
    [composer.text, caret, disabled, slashLine],
  );
  const channelMode = hashQuery !== null && (atQuery === null || hashQuery.start > atQuery.start);
  const mention = channelMode ? hashQuery : atQuery;
  const serverChannels = useServerSelector((state) => state.channels);
  const channelChoices = useMemo(() => mentionableChannels(serverChannels), [serverChannels]);
  const hereChannel = target?.kind === "channel" ? target.channelId : ownChannel;
  // `@channel` and `@all` only make sense in a channel (issue #70).
  const inChannel = target?.kind === "channel";
  const hereName = useServerSelector((state) =>
    hereChannel === null ? "" : (state.channels.get(hereChannel)?.name ?? ""),
  );
  // Who `@channel` and `@all` reach: the people in the channel, and those plus its listeners.
  const reach = useMemo(() => {
    let members = 0;
    let readers = 0;
    for (const user of users.values()) {
      if (isHiddenBot(user)) continue;
      const member = user.channelId === hereChannel;
      if (member) members += 1;
      if (member || (hereChannel !== null && user.listeningChannelIds.includes(hereChannel))) {
        readers += 1;
      }
    }
    return { members, readers };
  }, [users, hereChannel]);
  const candidates = useMemo(
    () =>
      mention === null || channelMode
        ? []
        : rankMentionCandidates(users.values(), mention.query, hereChannel, selfSession),
    [mention, channelMode, users, hereChannel, selfSession],
  );
  const options = useMemo<MentionOption[]>(
    () => [
      ...(mention === null || !channelMode
        ? []
        : rankChannelCandidates(channelChoices, mention.query)
      ).map((channel) => ({ kind: "channel" as const, channel })),
      ...(mention === null || !inChannel || channelMode
        ? []
        : rankGroupMentions(mention.query)
      ).map((group) => ({
        kind: "group" as const,
        group,
      })),
      ...candidates.map((user) => ({ kind: "user" as const, user })),
    ],
    [mention, inChannel, candidates, channelMode, channelChoices],
  );
  const isDismissed =
    mention !== null &&
    dismissed !== null &&
    mention.start === dismissed.start &&
    mention.query.startsWith(dismissed.query);
  const pickerOpen = mention !== null && !isDismissed && options.length > 0;
  const activeIndex = Math.min(active, Math.max(options.length - 1, 0));

  // `:` emoji suggestions (spec 27 FR-27.16 … FR-27.19); Esc keeps them closed until the next `:`.
  const emojiListId = useId();
  const language = useTranslation().i18n.language;
  useEmojiNames(language);
  const tone = useSkinTone();
  const [emojiDismissed, setEmojiDismissed] = useState<number | null>(null);
  const emojiQuery = useMemo<EmojiQuery | null>(
    () => (disabled || slashLine ? null : findEmojiQuery(composer.text, caret)),
    [composer.text, caret, disabled, slashLine],
  );
  const emojiHits = useMemo<SearchHit[]>(
    () =>
      emojiQuery === null
        ? []
        : searchEmoji(emojiQuery.query, language, 5, (e) => usageCount(e.seq)),
    [emojiQuery, language],
  );
  // Once that `:` is gone, a new one typed at the same place opens the list again.
  if (emojiQuery === null && emojiDismissed !== null) setEmojiDismissed(null);
  const emojiOpen =
    !pickerOpen &&
    emojiQuery !== null &&
    emojiQuery.start !== emojiDismissed &&
    emojiHits.length > 0;
  const emojiActive = Math.min(active, Math.max(emojiHits.length - 1, 0));

  /** Puts an emoji in place of `from`…`to` and moves the caret after it. */
  function placeEmoji(emoji: string, from: number, to: number, keepFocus = false) {
    const element = input.current;
    if (element === null) return;
    const edit = insertEmoji(element.value, from, to, emoji);
    pendingSelection.current = {
      text: edit.text,
      selectionStart: edit.caret,
      selectionEnd: edit.caret,
      keepFocus,
    };
    setCaret(edit.caret);
    composer.setText(edit.text);
    recordEmojiUse(emoji, false);
  }

  function pickEmoji(hit: SearchHit) {
    const element = input.current;
    if (emojiQuery === null || element === null) return;
    placeEmoji(withTone(hit.emoji, tone), emojiQuery.start, element.selectionStart);
  }

  /** Handles the keys of the open `:` list; true when the key was used. */
  function onEmojiKey(event: KeyboardEvent<HTMLTextAreaElement>): boolean {
    if (!emojiOpen || event.nativeEvent.isComposing) return false;
    const count = emojiHits.length;
    switch (event.key) {
      case "ArrowDown":
        setActive((emojiActive + 1) % count);
        break;
      case "ArrowUp":
        setActive((emojiActive + count - 1) % count);
        break;
      case "Enter":
      case "Tab": {
        const hit = emojiHits[emojiActive];
        if (hit === undefined || event.shiftKey || event.ctrlKey || event.altKey) return false;
        pickEmoji(hit);
        break;
      }
      case "Escape":
        setEmojiDismissed(emojiQuery.start);
        break;
      default:
        return false;
    }
    event.preventDefault();
    event.stopPropagation();
    return true;
  }
  const avatarOf = useAvatars(pickerOpen ? candidates : []);

  // Counts nested dragenter/dragleave pairs so the highlight does not flicker over child elements.
  const dragDepth = useRef(0);
  const [dragging, setDragging] = useState(false);
  // Native file drags (desktop app) over the composer; they bypass the HTML5 drag events.
  const [nativeOver, setNativeOver] = useState(false);
  // In a channel where sharing works, every drop on the chat becomes a file chip instead.
  const shareDrops = inChannelTarget && fileChips.unavailable === null && !disabled;
  const [chatHost, setChatHost] = useState<HTMLElement | null>(null);
  useLayoutEffect(() => {
    setChatHost(formRef.current?.closest<HTMLElement>(".chat") ?? null);
  }, []);
  const [pendingDrop, setPendingDrop] = useState<readonly string[] | null>(null);
  const dropOver = useFileDrop({
    host: chatHost,
    accept: shareDrops,
    rejectOutside: target?.kind === "private" && !disabled,
    exclude: shareDrops ? null : formRef,
    onPaths: (paths) => {
      const { images, others } = splitDropped(paths);
      // Images may mean an inline picture or a file to share: ask. Anything else is a file.
      if (images.length > 0) {
        setPendingDrop(paths);
        return;
      }
      void fileChips.addPaths(others);
    },
    onRejected: () => {
      fileChips.fail(tFiles("composer.privateChat"));
    },
  });
  const nativeDrop = useRef({
    disabled: disabled || shareDrops,
    addDroppedPaths: composer.addDroppedPaths,
  });
  useEffect(() => {
    nativeDrop.current = {
      disabled: disabled || shareDrops,
      addDroppedPaths: composer.addDroppedPaths,
    };
  });

  useEffect(() => {
    if (!hasNativeFileDrop()) return;
    return onNativeFileDrop((event) => {
      if (event.type === "leave") {
        setNativeOver(false);
        return;
      }
      const form = formRef.current;
      const over =
        form !== null &&
        !nativeDrop.current.disabled &&
        takesDrops(form) &&
        isOverRect(event.position, form.getBoundingClientRect(), window.devicePixelRatio);
      if (event.type === "drop") {
        setNativeOver(false);
        dragDepth.current = 0;
        setDragging(false);
        if (over) void nativeDrop.current.addDroppedPaths(event.paths);
        return;
      }
      setNativeOver(over);
    });
  }, []);

  useLayoutEffect(() => {
    const pending = pendingSelection.current;
    const element = input.current;
    if (pending === null || element === null || element.value !== pending.text) return;
    pendingSelection.current = null;
    // Shift+Enter in the emoji picker inserts and keeps the focus there (spec 27 FR-27.13).
    if (pending.keepFocus !== true) element.focus();
    element.setSelectionRange(pending.selectionStart, pending.selectionEnd);
  }, [composer.text]);

  // One line when empty, growing with the text; chat.css caps the height, from where the text
  // scrolls (issue #596). Measuring after every text change keeps the caret in view. `pillShown`
  // mirrors the CSS rule that shows the formatting pill: while it is over the bar, the field has
  // more top padding and its height has to be measured again.
  const [pillShown, setPillShown] = useState(false);
  useLayoutEffect(() => {
    const element = input.current;
    if (element === null) return;
    element.style.height = "auto";
    // jsdom reports no layout at all, so there a measured height of 0 would shrink the field.
    if (element.scrollHeight > 0) element.style.height = `${String(element.scrollHeight)}px`;
  }, [composer.text, pillShown]);

  /** Sends the typed text and images, then one offer per ready file chip; or saves the edit. */
  function submitAll() {
    if (edit !== null) {
      composer.submit();
      return;
    }
    if (fileChips.busy) return;
    composer.submit();
    if (target?.kind === "channel" && fileChips.hasSendable) void fileChips.send(target.channelId);
  }

  // The send button shows whether there is anything to send (issue #596): muted while the input
  // is empty and no picture or file is ready, and while one is still worked on (sending then does
  // nothing, so an enabled button would only lead to a dead Enter).
  const waiting =
    target === null ||
    fileChips.busy ||
    composer.attachments.some((item) => item.status === "processing");
  const hasReadyAttachment = composer.attachments.length > 0 || fileChips.hasSendable;
  const canSend = !waiting && (composer.text.trim() !== "" || hasReadyAttachment);
  // With a picture or a file already in the tray, the typed text is only a comment on it.
  const placeholder =
    composer.text === "" && hasReadyAttachment ? t("composer.optionalMessage") : label;

  function format(kind: Format) {
    const element = input.current;
    if (element === null) return;
    const edit = applyFormat(
      {
        text: element.value,
        selectionStart: element.selectionStart,
        selectionEnd: element.selectionEnd,
      },
      kind,
    );
    pendingSelection.current = edit;
    composer.setText(edit.text);
  }

  function pick(option: MentionOption) {
    const element = input.current;
    if (mention === null || element === null) return;
    const name =
      option.kind === "group"
        ? option.group
        : option.kind === "channel"
          ? option.channel.name
          : option.user.name;
    const edit =
      option.kind === "channel"
        ? insertChannelMention(element.value, mention.start, element.selectionStart, name)
        : insertMention(element.value, mention.start, element.selectionStart, name);
    pendingSelection.current = {
      text: edit.text,
      selectionStart: edit.caret,
      selectionEnd: edit.caret,
    };
    setDismissed({ start: mention.start, query: `${name} ` });
    setCaret(edit.caret);
    composer.setText(edit.text);
  }

  /** Handles the keys of the open mention list; true when the key was used. */
  function onPickerKey(event: KeyboardEvent<HTMLTextAreaElement>): boolean {
    if (!pickerOpen || event.nativeEvent.isComposing) return false;
    const count = options.length;
    switch (event.key) {
      case "ArrowDown":
        setActive((activeIndex + 1) % count);
        break;
      case "ArrowUp":
        setActive((activeIndex + count - 1) % count);
        break;
      case "Enter":
      case "Tab": {
        const option = options[activeIndex];
        if (option === undefined || event.shiftKey || event.ctrlKey || event.altKey) return false;
        pick(option);
        break;
      }
      case "Escape":
        setDismissed(mention);
        break;
      default:
        return false;
    }
    event.preventDefault();
    event.stopPropagation();
    return true;
  }

  // Choosing "Reply" moves straight to the input.
  useEffect(() => {
    if (reply !== null) input.current?.focus();
  }, [reply]);

  // So does starting to edit, with the cursor at the end of the loaded text.
  useLayoutEffect(() => {
    const element = input.current;
    if (editingId === null || element === null) return;
    element.focus();
    element.setSelectionRange(element.value.length, element.value.length);
    setCaret(element.value.length);
  }, [editingId]);

  function onKeyDown(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (slash.onKey(event)) return;
    if (onPickerKey(event)) return;
    if (onEmojiKey(event)) return;
    if (event.key === "Escape" && edit !== null) {
      event.preventDefault();
      edit.onEnd();
      return;
    }
    if (event.key === "Escape" && reply !== null && onCancelReply) {
      event.preventDefault();
      onCancelReply();
      return;
    }
    if (
      event.key === "ArrowUp" &&
      edit === null &&
      composer.text === "" &&
      !event.shiftKey &&
      !event.ctrlKey &&
      !event.altKey &&
      !event.metaKey &&
      !event.nativeEvent.isComposing &&
      onEditLast?.() === true
    ) {
      event.preventDefault();
      return;
    }
    if (
      event.key === "Backspace" &&
      edit === null &&
      composer.text === "" &&
      composer.attachments.length > 0 &&
      !event.nativeEvent.isComposing
    ) {
      event.preventDefault();
      const last = composer.attachments[composer.attachments.length - 1];
      if (last) composer.removeAttachment(last.id);
      return;
    }
    const shortcut = formatForKey(event);
    if (shortcut !== null) {
      // Also tells global shortcuts (Ctrl+K channel search) that the key was handled here.
      event.preventDefault();
      format(shortcut);
      return;
    }
    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      if (edit !== null || !slash.run(composer.text)) submitAll();
    }
  }

  function onPaste(event: ClipboardEvent<HTMLTextAreaElement>) {
    const data = event.clipboardData;
    // Editing changes the text only (FR-21.5): a pasted picture is not taken, pasted text is.
    if (edit !== null) return;
    const files = pasteFiles(data);
    if (files.length === 0) {
      // Image data in the paste always wins over a file reference, so it can never come here.
      const imageListed = clipboardItems(data).some(
        (item) => item.kind === "file" && item.type.startsWith("image/"),
      );
      if (imageListed || hasHiddenFiles(data)) {
        event.preventDefault();
        void composer.addFromClipboard(imageListed);
        return;
      }
      if (!hasText(data)) {
        // WebKitGTK lists no types at all for text offered only as `text/plain;charset=utf-8`, so
        // the webview must insert it. Only when it inserted nothing may it have been image data
        // the webview did not hand over (issue #110).
        const input = event.currentTarget;
        const before = input.value;
        window.setTimeout(() => {
          if (input.value === before) void composer.addFromClipboard(false);
        }, 0);
      }
      return;
    }
    // Text copied together with a file (e.g. from a spreadsheet) still pastes as text.
    if (!files.some((file) => file.type.startsWith("image/"))) return;
    event.preventDefault();
    composer.addFiles(files);
  }

  function hasFiles(event: DragEvent): boolean {
    return isFileDrag(event.dataTransfer);
  }

  function onDragEnter(event: DragEvent) {
    if (disabled || !hasFiles(event)) return;
    dragDepth.current += 1;
    setDragging(true);
  }

  function onDragLeave(event: DragEvent) {
    if (!hasFiles(event)) return;
    dragDepth.current = Math.max(0, dragDepth.current - 1);
    if (dragDepth.current === 0) setDragging(false);
  }

  function onDragOver(event: DragEvent) {
    // Marks the composer as a drop target; without it the drop never reaches onDrop.
    if (!disabled && hasFiles(event)) event.preventDefault();
  }

  function onDrop(event: DragEvent) {
    if (!hasFiles(event)) return;
    // Also keeps the textarea from inserting the dropped `file://` link as text.
    event.preventDefault();
    dragDepth.current = 0;
    setDragging(false);
    // In the desktop app the native drop event delivers the files; reading them here too
    // would attach every image twice.
    if (!disabled && edit === null && !hasNativeFileDrop()) {
      composer.addFiles(Array.from(event.dataTransfer.files));
    }
  }

  return (
    <>
      {/* Dragging only marks the composer as a drop target; the keyboard path is the image button. */}
      {/* eslint-disable-next-line jsx-a11y/no-noninteractive-element-interactions */}
      <form
        ref={formRef}
        className="chat-composer"
        data-tour="chat"
        data-dragging={dragging || nativeOver ? "true" : undefined}
        onDragEnter={onDragEnter}
        onDragLeave={onDragLeave}
        onDragOver={onDragOver}
        onDrop={onDrop}
        onSubmit={(event) => {
          event.preventDefault();
          if (edit !== null || !slash.run(composer.text)) submitAll();
        }}
      >
        {reasonShown && reasonText !== null ? (
          <div className="chat-composer__hint">
            <p id={reasonId} className="chat-composer__blocked">
              {reasonText}
              {fileChips.unavailable === null && serverId !== null && (
                <>
                  {" "}
                  <RefusalAction hint="register" serverId={serverId} />
                </>
              )}
              {relayWaiting && serverId !== null && (
                <>
                  {" "}
                  <button
                    type="button"
                    className="chat-composer__hint-link"
                    onClick={() => {
                      openRelayDetails(serverId);
                    }}
                  >
                    {tP2p("trust.review")}
                  </button>
                </>
              )}
            </p>
            {fileChips.unavailable?.kind === "noRelay" && !relayWaiting && (
              <button
                type="button"
                className="chat-composer__hint-close"
                aria-label={tP2p("relay.hideNoRelay", { server: serverName })}
                data-tooltip={tP2p("relay.hideNoRelay", { server: serverName })}
                onClick={noRelayHint.hide}
              >
                <span aria-hidden="true">×</span>
              </button>
            )}
          </div>
        ) : null}
        {fileChips.error ? (
          <p className="chat-composer__error" role="alert">
            {fileChips.error}
          </p>
        ) : null}
        {slash.error ? (
          <p className="chat-composer__error" role="alert">
            {slash.error}
          </p>
        ) : null}
        {admin.notice ? (
          // Why a command did not run: no such person, or a name several people match (FR-10.34).
          <p className="chat-composer__error" role="alert">
            {admin.notice}
          </p>
        ) : null}
        {composer.error ? (
          <p id={errorId} className="chat-composer__error" role="alert">
            {composer.error}
          </p>
        ) : null}
        {edit !== null ? (
          <div className="chat-composer__reply">
            <span className="chat-composer__editing-icon">
              <ComposerIcon d={EDIT_ICON} size={16} />
            </span>
            <span className="chat-composer__reply-text">
              <span className="chat-composer__editing-label">{t("edit.editing")}</span>
              {": "}
              {snippet(messageText(edit.message))}
            </span>
            <button
              type="button"
              className="chat-composer__reply-cancel"
              aria-label={t("edit.cancel")}
              data-tooltip={t("edit.cancel")}
              onClick={() => {
                edit.onEnd();
                input.current?.focus();
              }}
            >
              <ComposerIcon d={CANCEL_ICON} size={18} />
            </button>
          </div>
        ) : null}
        {reply !== null && edit === null ? (
          <div className="chat-composer__reply">
            <span className="chat-composer__reply-text">
              {t("reply.replyingTo")} <span className="chat-reply__name">{reply.name}</span>
              {": "}
              {reply.snippet}
            </span>
            {onCancelReply ? (
              <button
                type="button"
                className="chat-composer__reply-cancel"
                aria-label={t("reply.cancel")}
                data-tooltip={t("reply.cancel")}
                onClick={() => {
                  onCancelReply();
                  input.current?.focus();
                }}
              >
                <ComposerIcon d={CANCEL_ICON} size={18} />
              </button>
            ) : null}
          </div>
        ) : null}
        {previewLinks.length > 0 ? (
          <div className="chat-composer__links">
            {previewLinks.map((url) => (
              <MumbleLinkCard
                key={url}
                url={url}
                credentialLinks={credentialLinks}
                preview
                tabIndex={0}
              />
            ))}
          </div>
        ) : null}
        {/* Pictures and files waiting to be sent are put aside with the text while editing. */}
        {edit === null ? (
          <>
            <FileChipTray chips={fileChips.chips} onRemove={fileChips.remove} />
            <AttachmentTray items={composer.attachments} onRemove={composer.removeAttachment} />
          </>
        ) : null}
        {pickerOpen ? (
          <MentionPicker
            id={pickerId}
            options={options}
            active={activeIndex}
            avatarOf={avatarOf}
            channel={{ name: hereName, members: reach.members, readers: reach.readers }}
            onPick={pick}
          />
        ) : null}
        {emojiOpen ? (
          <EmojiSuggestMenu
            id={emojiListId}
            query={emojiQuery.query}
            hits={emojiHits}
            active={emojiActive}
            tone={tone}
            onPick={pickEmoji}
          />
        ) : null}
        <SlashPicker id={commandListId} slash={slash} />
        <p className="visually-hidden" role="status">
          {pickerOpen
            ? t("mention.found", { count: options.length })
            : emojiOpen
              ? t("emoji.found", { count: emojiHits.length })
              : slash.open
                ? t("mention.found", { count: slash.options.length })
                : ""}
        </p>
        {blockedReason === null ? (
          // The handlers only watch where the focus is, so the field can be measured again once
          // the pill's padding appears; the div itself is not interactive.
          // eslint-disable-next-line jsx-a11y/no-static-element-interactions
          <div
            className="chat-composer__bar"
            onFocus={() => {
              setPillShown(true);
            }}
            onBlur={(event) => {
              const to = event.relatedTarget;
              if (!(to instanceof Node) || !event.currentTarget.contains(to)) setPillShown(false);
            }}
          >
            <FormatToolbar onFormat={format} />
            <textarea
              ref={input}
              // A textarea cannot be a combobox (axe, issue #627): it stays a textbox that names
              // the open list and its highlighted row, and the status line above counts the rows.
              aria-controls={
                pickerOpen
                  ? pickerId
                  : emojiOpen
                    ? emojiListId
                    : slash.open
                      ? commandListId
                      : undefined
              }
              aria-activedescendant={
                pickerOpen
                  ? optionId(pickerId, activeIndex)
                  : emojiOpen
                    ? optionId(emojiListId, emojiActive)
                    : slash.open
                      ? commandOptionId(commandListId, slash.active)
                      : undefined
              }
              aria-autocomplete={pickerOpen || emojiOpen || slash.open ? "list" : undefined}
              className="chat-composer__input"
              rows={1}
              aria-label={label}
              aria-describedby={composer.error ? `${hintId} ${errorId}` : hintId}
              placeholder={placeholder}
              value={composer.text}
              onChange={(event) => {
                setActive(0);
                // A complete `:shortcode:` becomes its emoji at once (spec 27 FR-27.18).
                const done = completeShortcode(
                  event.target.value,
                  event.target.selectionStart,
                  tone,
                );
                if (done !== null) {
                  pendingSelection.current = {
                    text: done.text,
                    selectionStart: done.caret,
                    selectionEnd: done.caret,
                  };
                  setCaret(done.caret);
                  composer.setText(done.text);
                  const emoji = [
                    ...new Intl.Segmenter().segment(done.text.slice(0, done.caret)),
                  ].at(-1)?.segment;
                  if (emoji) recordEmojiUse(emoji, false);
                  return;
                }
                composer.setText(event.target.value);
                setCaret(event.target.selectionStart);
              }}
              onSelect={(event) => {
                setCaret(event.currentTarget.selectionStart);
              }}
              onKeyDown={onKeyDown}
              onPaste={onPaste}
            />
            {edit !== null ? (
              <div className="chat-composer__tools chat-composer__tools--editing">
                {/* The keys are read out as the field's description below. */}
                <p className="chat-composer__keys" aria-hidden="true">
                  <Trans
                    ns="chat"
                    i18nKey="edit.keys"
                    components={{ esc: <kbd />, enter: <kbd /> }}
                  />
                </p>
                <button
                  type="button"
                  className="chat-composer__cancel"
                  aria-label={t("edit.cancel")}
                  onClick={() => {
                    edit.onEnd();
                    input.current?.focus();
                  }}
                >
                  {t("edit.cancelShort")}
                </button>
                <button
                  type="submit"
                  className="chat-composer__send"
                  aria-label={t("edit.save")}
                  aria-disabled={composer.canSave ? undefined : true}
                >
                  <ComposerIcon d={SAVE_ICON} size={16} />
                  <span className="chat-composer__send-label">{t("edit.saveShort")}</span>
                </button>
              </div>
            ) : (
              <div className="chat-composer__tools">
                <ChatActionRow />
                {inChannelTarget ? (
                  <PaperclipButton
                    disabled={disabled}
                    reason={reasonText}
                    describedBy={reasonShown ? reasonId : undefined}
                    onPick={(paths) => {
                      void fileChips.addPaths(paths);
                    }}
                  />
                ) : null}
                <button
                  type="button"
                  className="chat-composer__icon"
                  aria-label={t("composer.addImage")}
                  data-tooltip={t("composer.addImage")}
                  disabled={disabled}
                  onClick={() => fileInput.current?.click()}
                >
                  <ComposerIcon d={IMAGE_ICON} />
                </button>
                <GifPicker
                  onSend={composer.sendLink}
                  disabled={disabled}
                  linkPreviews={linkPreviews}
                />
                <EmojiButton
                  disabled={disabled}
                  onInsert={(emoji, keepOpen) => {
                    const element = input.current;
                    if (element === null) return;
                    placeEmoji(emoji, element.selectionStart, element.selectionEnd, keepOpen);
                  }}
                  onClosed={() => input.current?.focus()}
                />
                <input
                  ref={fileInput}
                  type="file"
                  accept="image/png,image/jpeg,image/gif,image/webp"
                  hidden
                  multiple
                  onChange={(event) => {
                    composer.addFiles(Array.from(event.currentTarget.files ?? []));
                    event.currentTarget.value = "";
                  }}
                />
                <button
                  type="submit"
                  className="chat-composer__send"
                  aria-label={t("composer.send")}
                  // Stays focusable when there is nothing to send, so its state can be discovered.
                  aria-disabled={canSend ? undefined : true}
                >
                  <ComposerIcon d={SEND_ICON} size={16} />
                  <span className="chat-composer__send-label">{t("composer.send")}</span>
                </button>
              </div>
            )}
          </div>
        ) : (
          // Without the text-message permission there is no field to disable but a note: the
          // bar turns into a locked line. Starting a share still works by voice, so the Apps
          // button keeps its row (issue #596).
          <div className="chat-composer__bar chat-composer__bar--locked">
            <p className="chat-composer__locked">
              <ComposerIcon d={LOCK_ICON} />
              {blockedReason}
            </p>
            <div className="chat-composer__tools">{inChannelTarget ? <ChatActionRow /> : null}</div>
          </div>
        )}
        <p id={hintId} className="visually-hidden">
          {edit !== null ? t("edit.hint") : t("composer.hint")}
        </p>
        {pendingDrop !== null ? (
          <DropChoice
            onImage={() => {
              const { images, others } = splitDropped(pendingDrop);
              setPendingDrop(null);
              void composer.addDroppedPaths(images);
              if (others.length > 0) void fileChips.addPaths(others);
              input.current?.focus();
            }}
            onFile={() => {
              setPendingDrop(null);
              void fileChips.addPaths(pendingDrop);
              input.current?.focus();
            }}
            onCancel={() => {
              setPendingDrop(null);
              input.current?.focus();
            }}
          />
        ) : null}
        {dropOver && chatHost !== null ? (
          <FileDropOverlay host={chatHost} channel={hereName} />
        ) : null}
      </form>
    </>
  );
}
