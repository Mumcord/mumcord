# Mumcord · Feature 21 – Edit and delete your own chat messages · Specification

> Status: Draft for product-owner review (open questions in section 13, each with a default so building can start) · As of: 2026-12-03
> Sources: issue #971 ("Edit and delete your own chat messages") with the approved mockups (six screens, dark and light, interactive HTML in the gist linked there) and the decisions listed under them; Mumcord/mumbot#91 (edit and delete on the bot), Mumcord/mumbot#90 (bot backfill, built).
> Builds on: `specs/16-history-sync-v2-specification.md` (message reference FR-16.24 … FR-16.26, changes list FR-16.31, change log and markers FR-16.48 … FR-16.51, open question OQ-16.4), `specs/01-foundation-specification.md` (chat, history, locales, accessibility), `specs/07-file-sharing-screenshare-specification.md` (file cards), `specs/12-ssd-write-reduction-specification.md` (write rules). All decisions there stay valid unless section 14 lists an amendment.
> Numbering: file number 21 → requirement IDs `FR-21.x`, acceptance criteria `AC-21.x`, decisions `QA-21.x`, open questions `OQ-21.x`, requirements on mumbot `MB-21.x`. Base branch: `milestone/0.11.0`.

## 1. Goal & context

People make typos, and people post things they want back (a wrong link, a password in the wrong channel). Today a sent message can only be removed from a person's own history. This feature lets a person **edit** and **delete their own messages** in channel chats and private chats, and makes every Mumcord client that learns of the change show it.

Mumble itself has no such thing. A Mumble server passes a text message on once and forgets it; there is no message id and no "take it back". Everything in this spec therefore happens **between Mumcord programs**: a hidden notice travels to the other Mumcord clients, and they change their own copy. Three consequences shape the whole feature:

- **An honest limit.** People on the original Mumble client, older Mumcord versions, and anyone who already read or logged a message keep the original. The app says so where it matters (the delete dialog of mockup 4) and never promises more.
- **Nothing on the server.** No server plugin, no configuration, no minimum version. Standard Mumble servers only.
- **Trust must be decided.** Nothing in chat is signed. This spec answers open question OQ-16.4 of spec 16: who may author a change and when a client believes one (section 4.3).

In one sentence for the product view: **you can fix or take back your own messages; everyone on Mumcord sees the fix or a quiet "Message deleted", also after having been offline; a deleted message does not come back through history sync or the bot; and the app is honest that it cannot reach the original Mumble client.**

### 1.1 What exists today (verified on the base branch)

| Topic | Today | Where |
|---|---|---|
| Message model | `ChatMessageView`: id, conversation, sender name, sender certificate hash, sender session, `own`, `sent_at`, sanitized HTML body, `synced_from`, file card. No edited or deleted state | `crates/engine/src/chat.rs:40-60` |
| Message id | The local database row id (or `tmp-<n>` when not stored). **No id travels on the wire**, so two clients have no shared name for a message | `chat.rs:36`, `chat.rs:245-273` |
| Time of a message | The **local time of receipt**; every client stamps its own | `chat.rs:310` |
| "Own" message | Sent by the own session, or by the same certificate (so a second device with the same certificate counts as own) | `chat.rs:359-368` |
| Receiving | `on_text`: route, sanitize, block check, private-message rules, file offer, store, unread count | `chat.rs:278-355`, `chat.rs:372-402` |
| Sending | `send_channel_message`, `send_private_message`; a server refusal within 1.2 s is an error and nothing is stored | `chat.rs:528-588`, `chat.rs:884-954` |
| Private chats | Keyed by the partner's certificate hash; a chat with a guest without a certificate is keyed by session and never stored | `chat.rs:294-302`, `chat.rs:945-951` |
| Store | Table `chat_message` (id, server, conversation kind and key, sender name, sender certificate hash, `sent_at`, body; later `synced_from`). No edited or deleted columns. Latest migration is version 31; migrations are append-only with a `Down` step | `crates/store/src/db.rs:91-102`, `db.rs:216`, `db.rs:61-64`, `db.rs:665-694` |
| Rows hanging on a message | `dismissed_preview` and `file_card`, removed with the message | `db.rs:172-176`, `db.rs:527-531` |
| Hidden notices between Mumcord clients | Mumble plugin data with ids such as `mumcord.hello`, `mumcord.history`, `mumcord.file`, `mumcord.chatreq`; the server stamps the sender's session; blocked senders are dropped before any feature sees the data | `crates/engine/src/mumcord.rs:28`, `history_sync/wire.rs:29`, `files/wire.rs:15`, `pm_rules.rs:26`, `session/dispatch.rs:251-313` |
| From session to person | The receiver looks up the sender session's certificate hash as the server reported it | `pm_rules.rs:281-288`, `history_sync/mod.rs:155-165` |
| Hello features | A list of names in `mumcord.hello`; 14 are used; a receiver keeps at most the **first 16** it is sent (`take(MAX_FEATURES)`), each at most 32 bytes. Spec 16 adds `hist2` as the 15th | `mumcord.rs:41-58`, `mumcord.rs:241-248` |
| Rate limits for notices | None in general; each feature has its own (history: one request per 5 s, burst 6; 3 packets per second out, below the server's limit) | `history_sync/core.rs:81-89` |
| History sync | Shares channel messages of the last 7 days, never private chats; de-duplicates by a content hash; body limit 8 KiB with pictures as references | `core.rs:21-23`, `core.rs:56`, `core.rs:73`, `history_sync/hash.rs:30-48` |
| Replies | Not a link but a **quote inside the body**: name plus the first 100 characters of the quoted text. The UI finds the original by name and text prefix | `ui/src/features/chat/reply.ts:1-14`, `reply.ts:147-166`, `useComposer.ts:255` |
| Composer | Typed Markdown is turned into HTML when sending; there is no way back from HTML to the typed form. Escape cancels a reply; Up arrow only moves inside the mention picker | `ui/src/features/chat/useComposer.ts:38-39`, `markdown.ts:51`, `Composer.tsx:443-472`, `Composer.tsx:641-656` |
| Message row | Hover button and context-menu item "Reply"; a failed send shows "Not sent." with Retry and Delete, kept in memory only | `MessageList.tsx:1169-1181`, `MessageList.tsx:1619-1633`, `SendFailure.tsx:23-40`, `chatStore.ts:35-46` |
| Attachments in a message | Inline pictures, file cards (`data-mumcord-file`), full-size picture markers, message cards (`data-mumcord-card`) | `history_sync/images.rs:25`, `files/offer.rs:16`, `full_image/wire.rs:31`, `ui/src/features/chat/cards.ts:1-14` |
| Pinned or favourite messages | Do not exist. `favorites.ts` holds favourite GIFs by address; "pinned" applies to whole private conversations | `ui/src/features/chat/favorites.ts:1-5`, `db.rs:190`, `db.rs:339-342` |
| Message search | Does not exist yet; spec 16 phase D adds it | spec 16 section 4.5 |
| Dialogs | Two standard confirm dialogs without a warning box; the warning box exists as markup in the block dialog | `ui/src/features/servers/ConfirmDialog.tsx:15`, `ui/src/features/settings/components/ConfirmDialog.tsx:13`, `BlockDialog.tsx:67` |
| Locales | 27 shipped languages under `ui/src/locales/<lang>/`; chat texts in the namespace `chat` | `ui/src/i18n/resources.ts:5`, `ui/src/locales/en/chat.json:79-84` |
| Tests | End-to-end tests with two clients against the local test server; live engine tests drive mumbot test bots | `e2e/specs/chat/`, `e2e/helpers/apps.ts:100`, `crates/engine/tests/live_history_images.rs:21` |

## 2. Scope

### 2.1 In scope

- Editing the text of an own message and deleting an own message, in channel chats and private chats, from the message row, the context menu and the keyboard (mockups 1 to 4).
- The marker "(edited)" and the placeholder "Message deleted" on every Mumcord client that learns of the change (mockups 3 and 5).
- A live hidden notice to the Mumcord clients that are online, and the rule by which a receiver believes it.
- Catching up after being offline through the changes list of spec 16, including the trust rule OQ-16.4 asks for, and the guarantee that a deleted message is not synced back.
- Editing or deleting while not connected, with Retry (mockup 6).
- Local storage, including a migration.
- The requirement list for mumbot (section 10.1); its own spec follows in the mumbot repository.

### 2.2 Out of scope / later

- **Deleting or editing other people's messages** as an admin or moderator. A client cannot check another person's rights on the server, so this needs its own design and ticket.
- Anything on the Mumble server.
- Reaching the original Mumble client or Mumcord versions from before this feature. Nothing changes for them; they keep the original.
- Adding, replacing or removing pictures and files by editing (FR-21.9).
- A visible edit history ("show previous versions").
- Signed messages or signed change records (see OQ-21.7).
- Deleting several messages at once, and "delete for me only" (the existing "clear history" covers the local case).
- Mobile UI. The engine parts arrive with the shared engine.

## 3. Roles & permissions

| Role | Action | Enforced by |
|---|---|---|
| Author with a certificate | Edit (within 24 hours) and delete (any time) the own messages | The author's client offers it only for own messages; **every receiving client checks** that the notice comes from the certificate that wrote the message (FR-21.17) |
| Guest without a certificate | The same, but only for messages sent in the current connection and only towards people who are online (FR-21.22) | Receiving clients, by the sender's session |
| Any other user, a history holder, the bot | Pass on that a message was changed. They can never change its text on someone else's device (FR-21.19) | Receiving clients |
| Admins and moderators | Nothing new | — |
| Mumble server admin | Nothing new. The server forwards plugin data it does not interpret, as for every other Mumcord feature | Standard Mumble server |

No ACL, group or permission bit is added or needed.

## 4. Functional requirements

### 4.1 What can be edited and deleted

- **FR-21.1** Edit and Delete are offered on a message when it is **own** (`own` in `ChatMessageView`: same certificate, or for a guest the same session), it has been sent successfully, and it is not deleted. They are never offered on other people's messages, on system lines, or on a message whose first send is still pending or failed (that row keeps the existing "Not sent." line with its own Delete).
- **FR-21.2** They work the same in channel chats and private chats. A private chat with a guest follows the guest rule (FR-21.22).
- **FR-21.3** **Time limits.** Deleting has no time limit: taking something back must always be possible. Editing is possible for **24 hours** after sending; after that the Edit button, menu item and shortcut are not offered, and receivers ignore later edits (FR-21.18). *Why a limit for edits only:* typos are fixed within minutes; rewriting what was said days ago damages trust in the record; and it bounds a loophole (a person who lost the right to write in a channel could otherwise keep "writing" by editing old messages, which clients cannot detect).
- **FR-21.4** A message that exists only locally because the person is not connected any more can still be edited or deleted; the change waits as described in section 4.6.
- **FR-21.5** **Text only.** Editing changes the text of a message. Pictures, file cards and full-size picture markers stay exactly as they are. A message that consists only of a picture or a file card has nothing to edit; its Edit action is not offered. Deleting removes the whole message including its attachments.
- **FR-21.6** A message is editable only if its text can be loaded back into the message field without loss. This needs a new, tested conversion from the stored HTML back to the typed form (`markdown.ts` has only the forward direction). A message that contains something the field cannot express (a message card, or HTML written by another program) is not editable and can only be deleted; its disabled Edit entry says "This message cannot be edited."
- **FR-21.7** A reply keeps its quote when edited. Only the part the person typed is loaded into the field and replaced.
- **FR-21.8** **Empty or unchanged text on Save.** Unchanged text (compared after the normalization of `history_sync/hash.rs`) ends editing silently: no notice, no marker. Empty text on a message without attachments opens the delete dialog of section 5.4 (Cancel returns to editing). Empty text on a message with a picture or file card saves the message without a caption.
- **FR-21.9** The edited text obeys the same limits as a new message (the server's message length, the composer's rules) and at most 8 KiB in its stored form without inline pictures (`MAX_BODY`, `core.rs:73`).
- **FR-21.10** A message can be edited several times within the limit. Each edit carries a revision number that rises by one; the deletion is final and cannot be undone or edited.

### 4.2 Identity of a message

- **FR-21.11** A change names its message with the **message reference** of spec 16 (FR-16.24): a 16-byte key over the conversation, the author (`cert:<hash>`, or `name:<name>` for a guest) and the normalized text, plus the send time. For a private chat the conversation part is the fixed text `private`; which chat is meant follows from who sends the notice and to whom. This spec changes nothing about how the key is computed for channels.
- **FR-21.12** The reference always names the message **as originally sent**, also after several edits (FR-16.31). Every client therefore keeps the key of the original text on an edited message (`orig_ref_key`, spec 16 section 7) and matches incoming changes against it.
- **FR-21.13** Matching a **live** notice: among the stored messages of that conversation written by the notice's sender with that key, the one nearest to the expected time wins, and it must lie within 5 s (`SKEW_MS`, `core.rs:59`). Because every client stamps messages with its own clock, the notice carries the author's send time and the author's current time; the receiver uses the difference ("this message is 93 seconds old") against its own clock. Two computers whose clocks disagree therefore still match.
- **FR-21.14** Matching a record from a **changes list** follows FR-16.25 and FR-16.26 unchanged (same key, times within 5 s, nearest copy wins).
- **FR-21.15** **The same text sent twice.** Two identical messages by the same person more than 5 s apart are told apart by time. Within 5 s they cannot be told apart by anyone; the change applies to the nearest, on a tie to the older one, on every client the same way. The visible result is the same whichever copy is chosen for a deletion; for an edit the worst case is that the other of two identical messages sent in the same seconds is changed.
- **FR-21.16** A notice whose message a client does not hold is not an error. A deletion is remembered as a deletion marker (FR-21.30) so the message cannot arrive later through history sync; an edit is remembered in the change log (FR-21.27) and applied if the original arrives later.

### 4.3 Trust: who may author a change (answers OQ-16.4)

**The rule in two sentences.** A change is carried out in full only when it comes **directly from the author's own Mumcord**, which the receiver checks against the certificate the Mumble server reports for the sender. A change that someone else passes on (another person's client or the bot) can **hide** a message and **mark** it, but can never put new words under the author's name.

- **FR-21.17** A change is **author-verified** when it arrives
  - as a live notice (section 4.4) from a session whose certificate hash, as reported by the server, equals the stored author certificate hash of the message; or
  - in a `changes` answer (FR-16.31) from a holder whose certificate equals the author named in the record (`by`), that is, from the author's own client on any device. On the fast link the certificate is pinned (FR-16.39); on plugin data the server stamps the session.

  An author-verified edit replaces the text; an author-verified deletion erases the text and leaves the placeholder.
- **FR-21.18** An author-verified change is still refused when: the sender is blocked (dropped before the feature sees it, `dispatch.rs:251-256`); it is an edit and the message is older than 24 hours plus 5 minutes of tolerance; its revision is not higher than the one already applied; the message is already deleted; the new body fails sanitizing or the limits of FR-21.9; or the rate limit of FR-21.26 is exceeded. Refused notices are counted, never shown.
- **FR-21.19** Every other source is **second-hand**: a `changes` answer from a holder who is not the author, including the bot. Second-hand records are handled by what the receiver already holds:

  | The receiver holds … | Second-hand deletion | Second-hand edit |
  |---|---|---|
  | the message, received live (first-hand) | The message is **hidden**: the placeholder is shown, the text is no longer shown, searched, quoted or shared, but stays stored until the author's own client confirms (then it is erased) | The text is **not replaced**. The original stays, with the marker "(edited)" and a tooltip that says the new text arrives when the author is online (section 5.3) |
  | the message only from someone's history (already second-hand) | Erased, placeholder shown | Replaced by the passed-on text, labelled as coming from that holder's history as synced messages are today |
  | nothing | A deletion marker is stored; nothing is shown | Nothing to do; if the message is synced later it arrives in its edited form with the existing "from ‹name›'s history" label |

  *Why:* "hearsay may replace hearsay, never what you received yourself."
- **FR-21.20** A hidden message (first row of the table) can be brought back by its viewer with "Show message" in the placeholder's menu, until the author's client has confirmed the deletion. *Why:* without it, one dishonest history holder could wipe a channel on other people's devices for good. With it, the worst a forger achieves is placeholders that name the forger in their tooltip and that one click undoes. The viewer already received the message, so nothing new is disclosed. (Open question OQ-21.6.)
- **FR-21.21** A holder puts into its change log, and serves to others, **only changes it verified itself** as author-verified (its own, and those it witnessed live). Second-hand records are never passed on again. So there is at most one step between the author and a receiver.
- **FR-21.22** **Guests without a certificate** are identified by name only, and a name can be taken by someone else after they leave. A guest's edit or deletion is therefore accepted only as a live notice from the **same session** that sent the message, while both sides stay connected. It is never written to a change log and never accepted second-hand. Receivers that hold the message apply it and keep a deletion marker; devices that were offline keep the original. The guest's own client offers Edit and Delete only for messages of the current connection.
- **FR-21.23** **The same certificate on two devices.** A live notice from the other device passes the check of FR-21.17 and is applied in full, and the message counts as own there too. If two devices edit the same message at once, the higher revision wins; on a tie the later change time; on a further tie the larger new reference key. Every client decides the same way.
- **FR-21.24** A certificate that was replaced is a different person to Mumble. Messages written with the old certificate can no longer be edited or deleted for others; the client offers no action on them.

**The abuse cases, plainly.**

| Attempt | Result |
|---|---|
| Someone sends a live notice for another person's message | Refused: the server-reported certificate of the sender does not match the author |
| A history holder invents "X edited the message to …" | The text a person received themselves is never replaced. Only a copy that was already second-hand is replaced, and it stays labelled as that holder's history |
| A history holder invents "X deleted the message" | The message is hidden with a placeholder whose tooltip names the holder; "Show message" brings it back |
| A history holder invents deletions of messages the receiver does not have yet | Those messages do not arrive through sync any more. **Not prevented** (see below) |
| Someone floods notices | Rate limit FR-21.26; over the limit they are dropped |

**What remains unguaranteed** (also in the user documentation):

- People on the original Mumble client, on older Mumcord versions, and anyone who already read, copied or logged the message keep the original. A modified client can ignore every notice.
- A device that was offline learns of a change only when it meets the author's client or a holder that witnessed it. Until then it shows the original.
- A dishonest holder can keep messages from reaching people who sync from it, by leaving them out (possible today) or by inventing deletion markers (new, same effect).
- The quote inside other people's replies still contains up to 100 characters of the original text on the wire and in storage. Mumcord stops showing it (FR-21.40) but cannot remove it from other programs.
- The certificate behind a session is what the Mumble server reports. A dishonest server could misreport it and so forge live notices. A server operator can already read and alter all chat.

### 4.4 Live notices

- **FR-21.25** Changes travel as Mumble plugin data with the new data id `mumcord.msgedit`, packet version `v: 1`, following the existing pattern (`mumcord.history`, `mumcord.file`). The payload is one Bovnar document with the entries of a change record of FR-16.31 plus what a live notice needs:

  | Entry | Meaning |
  |---|---|
  | `v` | Layout version, `1` |
  | `t` | `"edit"` or `"del"` |
  | `c` | Channel key as in FR-16.24; absent for a private chat |
  | `m` | The message reference `{k, ts}` of the original (FR-21.11) |
  | `now` | The author's clock when the notice is sent (for FR-21.13) |
  | `at` | When the change was made |
  | `rev` | Revision number, starting at 1 |
  | `b` | Edit only: the new body, in the form history sync uses (pictures as references, FR-16.28), so the notice never carries picture data |
  | `qk` | The quote keys of FR-21.40 for the earlier versions, at most 8 |

  A document that does not fit one plugin-data packet is cut into slices with the envelope of FR-16.22 and paced with the other plugin data (3 packets per second). Unknown entries are ignored; a higher `v` is dropped.
- **FR-21.25a** Receivers of a channel notice: every session that currently receives that channel (is in it or listens to it) and announced the hello feature `msgedit`. Receivers of a private notice: every session of the partner's certificate that announced it. In both cases also the author's other sessions with the same certificate. The notice is addressed to those sessions only, never broadcast, so other programs see nothing. The author may be in any channel of the server at that moment.
- **FR-21.25b** **Hello feature.** This feature needs the feature name `msgedit`: the sender must know whom to address, and the UI must not promise more than it can do. With `hist2` of spec 16 it is the 16th name, the last one that fits. Phase A therefore also raises the limit: `MAX_FEATURES` becomes 64 on the receiving side, the list stays append-only, and a test checks that the own hello stays within one plugin-data packet. Append-only matters because older clients keep only the first 16 names they are sent: every name they know stays among those.
- **FR-21.26** **Rate limits.** A receiver accepts from one sender at most one notice per 2 seconds with a burst of 10, and at most 100 revisions per message. The author's client applies the same limit to itself and queues what exceeds it, so an honest client never loses a change. Notices share the outgoing plugin-data budget and stay below the server's plugin-message limit.
- **FR-21.26a** There is no acknowledgement. A change counts as sent when the client handed it to the server while connected, even if no Mumcord client was there to receive it; the change log covers everyone else.

### 4.5 Changes through history sync

- **FR-21.27** Every client writes author-verified changes of channel messages into its change log (FR-16.48, table `history_change`): its own changes, and those it witnessed as live notices in channels it receives, whether or not it holds the message. Records are kept for 90 days after the change. Private-chat changes and guest changes are never logged there.
- **FR-21.28** A record has the entries of FR-16.31 plus `rev` and `qk`; `by` (the author's certificate hash) is always present. An edit record always carries the newest body the holder knows; older revisions of the same message are replaced in the log by the newest one with a new sequence number.
- **FR-21.29** A requester fetches changes as FR-16.49 describes and, in addition, after every sync round on joining or following a channel even when no message was missing, and from the author's own client when it holds a hidden message or an unconfirmed edit mark of that author and the author is present. Each record is classified by FR-21.17 or FR-21.19 and applied by the one engine function of FR-16.50.
- **FR-21.30** **A deleted message never comes back.** Every deletion a client applies or witnesses leaves a deletion marker (`history_tombstone`, FR-16.51): conversation, reference, times, quote keys, no text, no name. A synced message that matches a marker is dropped on both history protocols and is never offered to others. A synced copy of an original whose edit is in the change log is stored in its edited form. A hidden message (FR-21.19) counts as deleted for sync in both directions. The placeholder itself is not synced: a person who never had the message sees nothing where it was.
- **FR-21.31** Deletion records carry no text. A holder therefore lists them regardless of its 7-day sharing limit, as long as the requester may read the channel at all; edit records for messages older than the holder shares are listed without their body. This keeps a device that was away for two weeks from keeping a deleted message forever.
- **FR-21.32** **Private chats** are never part of history sync. To reach a partner who was offline, the author's client keeps the private change and sends it as a live notice the next time a session with the partner's certificate and `msgedit` is online, for up to 30 days. It is sent once; a second device of the partner that is offline at that moment misses it (OQ-21.9).

### 4.6 Changing while not connected, and failures

- **FR-21.33** An edit or deletion made while the server is not connected, or one the server refuses, is kept as a **pending change** in the local store and survives a restart. The own client shows the result at once: the new text greyed like an unsent message with the line of mockup 6, or the placeholder with the matching line for a deletion (section 5.6).
- **FR-21.34** Pending changes are sent automatically, oldest first, when the connection to that server is back; "Retry" does the same by hand. "Discard edit" drops a pending edit and shows the original again. A pending deletion has erased the text locally and cannot be discarded.
- **FR-21.35** A pending edit that passes the 24-hour limit before it could be sent is discarded with the line "This edit was not sent in time. Others see the original text."
- **FR-21.36** Editing a message again while an edit is pending replaces the pending one. Deleting replaces a pending edit.

### 4.7 Effects on the rest of the chat

- **FR-21.37** **Placeholder.** A deleted message keeps its place, author name, avatar and time and shows "Message deleted" (mockup 5). Everyone who held the message sees it, the author too. It stays as long as the message would have stayed (automatic deletion and "clear history" remove it like any message). The row has no Reply, Edit or Delete action.
- **FR-21.38** **What a deletion erases locally:** the text, inline pictures, the file card and dismissed link previews of the message, its search index entry, its link previews, and copies of its text in other places of the app (the last-message preview of the private chat list, activity feed entries, pending notification texts; the task lists every such place found in the code). A file offer of the message is withdrawn with the existing cancel message (`files/wire.rs:36`); files other people already downloaded stay with them.
- **FR-21.39** **Edit history.** No earlier version is kept. An author-verified edit overwrites the text everywhere in the local store; only the time of the last edit and the revision are kept. The marker shows that and when, never what changed. The one exception is the original kept under FR-21.19, because it is what is shown.
- **FR-21.40** **Replies and quotes.** A reply carries the quoted words inside its own body, so it cannot be changed. Edited and deleted messages keep a **quote key** for each earlier version: a 16-byte fingerprint of the conversation, the author name and the quote snippet as `reply.ts` builds it. A reply whose quote matches the quote key of
  - a deleted message shows "‹name› Message deleted" in its reply header (mockup 5) and does not display its quoted words;
  - an edited message shows the current text in its reply header and jumps to the message as before.

  The quote keys travel in notices and records (`qk`) and are stored with deletion markers, so this also works on devices that never held the original.
- **FR-21.41** **Notifications and unread counts.** An edit never notifies, never raises an unread count and never re-triggers a mention, also when it adds one. A deletion of a message that is still unread lowers the unread count; a notification that is still showing is withdrawn where the platform allows it. Neither is announced by the screen reader's incoming-message announcer.
- **FR-21.42** **Search** (spec 16 phase D). The local index follows the stored text: updated on edit, removed on deletion and for hidden messages. Remote hits that match a local deletion marker are not shown. A holder never returns deleted messages or excerpts of earlier versions.
- **FR-21.43** **Link previews** follow the new text: previews for links that are gone disappear; dismissals of links that remain stay.
- **FR-21.44** **Favourite GIFs** saved from a message are the saver's own bookmark of an address and are not touched. Pinned or favourite messages do not exist; if they are added later, their spec must say what happens here.
- **FR-21.45** **Older Mumcord versions and the original Mumble client** receive nothing and see nothing change. They never see stray text, because notices go only to sessions that announced `msgedit`.
- **FR-21.46** No message text, name, certificate hash or reference appears in logs; counters and error kinds only.

## 5. UI & UX

The approved mockups of issue #971 are followed as closely as possible; any deviation needs a reason in the pull request. Every screen needs dark and light screenshots in `docs/images/screenshots/`, embedded in the pull request.

### 5.1 Actions on a message (mockup 1)

- The hover row of an own message shows **Reply, Edit (pencil), Delete (bin)** in that order (`MessageList.tsx:1621`); other people's messages keep Reply only. The same row appears when the message has keyboard focus, and Tab reaches each button. The context menu gains "Edit message" and "Delete message" below "Reply".
- Tooltips: "Edit", "Delete". On the person's **last own message** the Edit tooltip also shows the shortcut chip ↑.
- Edit is absent when the message cannot be edited at all (older than 24 hours, attachment only); it is shown disabled with a reason only for FR-21.6.

### 5.2 Editing (mockup 2)

- Editing happens in the message field, which already has formatting, mentions and emoji. A strip above the field, built like the "Replying to" strip, reads "**Editing message**: ‹start of the text›" with a pencil icon and a close button; the message is highlighted in the list.
- The Send button becomes **Save** (with a check mark) next to **Cancel**. Under the field: "Esc to cancel · Enter to save". Enter saves, Shift+Enter adds a line, Esc cancels.
- Text the person had typed before starting to edit is put aside and comes back after Save or Cancel. Replying and editing exclude each other: starting one ends the other.
- **Up arrow** in an empty message field, with no picker open, starts editing the person's last editable message in this conversation, with the cursor at the end.
- If the message is deleted from another device while it is being edited, editing ends and the field shows the put-aside text again.

### 5.3 Edited marker (mockup 3)

- "(edited)" in the timestamp style right after the time; in a grouped message without a header line, at the end of the text. It can be focused with the keyboard.
- Tooltip: "Edited today at 02:53 PM" (date wording as timestamps elsewhere).
- On the author's own message the tooltip has a second line: "People on the original Mumble client still see the first version." (OQ-21.5)
- For an edit known only second-hand (FR-21.19, first row): "‹Author› edited this message while you were away. You see the original until ‹author›'s Mumcord is online with you."

### 5.4 Delete dialog (mockup 4)

- The standard small dialog with the warning box (`block-dialog__warning` becomes a shared style). Title "Delete this message?"; the message as a quote with name and time; then:
  - "It will be removed for everyone who uses Mumcord."
  - Warning box: "This cannot take the message back everywhere. People on the original Mumble client keep it, and so does anyone who has already seen it."
- Buttons **Cancel** and **Delete** (danger style). Keyboard focus starts on Cancel; Esc closes; focus returns to the message field.
- No extra tip about passwords and no way to skip the dialog (OQ-21.3): the warning box already carries the message, and the honest limit should be seen every time.

### 5.5 Deleted message (mockup 5)

- A bin icon and "Message deleted" in italics, in the muted text colour, with name, avatar and time kept. The mockup's alternative (the message simply disappears) is not built.
- A reply to it shows "↩ ‹name› *Message deleted*" in its header.
- For a message hidden on a second-hand report: the same placeholder; its tooltip reads "Reported as deleted by ‹holder›'s history. ‹Author›'s Mumcord has not confirmed it yet." and its context menu has "Show message".

### 5.6 After being offline, and failures (mockup 6)

- Changes that arrive through history sync look exactly like live ones: the same marker, the same placeholder, no banner.
- A pending edit shows the new text greyed with the line "**Edit not sent.** You are not connected. Others still see the original text." and the buttons **Retry** and **Discard edit**, reusing the "Not sent." pattern (`SendFailure.tsx`).
- A pending deletion shows the placeholder with "**Not deleted for others yet.** You are not connected." and **Retry**.
- When the server refused the notice, the second sentence is the reason instead of "You are not connected."

### 5.7 Accessibility, keyboard, languages

- Every new button has a screen-reader label ("Edit message", "Delete message", "Cancel editing", "Save changes"). The strip, the marker and the placeholder are read as text; the placeholder row reads "‹name›, ‹time›, message deleted".
- The own action is confirmed politely to screen readers ("Message edited", "Message deleted", "Edit not sent"). Changes by other people are not announced.
- Marker, placeholder and pending lines do not rely on colour alone; system theme and scaling are respected.
- Keyboard summary: ↑ edits the last message, Enter saves, Shift+Enter new line, Esc cancels editing or closes the dialog, Tab reaches Edit and Delete on a focused message.
- All new texts go into the `chat` namespace for all 27 shipped locales through the normal process, including the glossary entries "edited" and "Message deleted".

## 6. Audio & network

- No change to audio. The feature runs on the async runtime, never on the audio thread.
- Network: one new plugin-data id through the Mumble server (`mumcord.msgedit`), small and paced; later the `changes` request of spec 16 on its carriers. Works against any unmodified standard Mumble server, with or without bot or relay. TLS as always.
- On plugin data the Mumble server forwards the notice and could read it, exactly as it can read the chat message itself.

## 7. Data & state model

One additive store migration per phase (the next free version at build time, each change with a `Down` step). The columns `ref_key`, `edited_at`, `orig_ref_key` and the tables `history_tombstone` and `history_change` are defined by spec 16 section 7. Whichever of the two features is built first creates them exactly as written there; they are never created twice.

| Entity | Field | Type | Rules / notes |
|---|---|---|---|
| `chat_message` | `ref_key`, `orig_ref_key`, `edited_at` | spec 16 | Now also filled for private chats (conversation part `private`) |
| `chat_message` | `deleted_at` | integer ms, nullable | Set on deletion; the body is emptied in the same write. The row is the placeholder |
| `chat_message` | `edit_rev` | integer, default 0 | Highest applied revision |
| `chat_message` | `change_state` | integer, default 0 | 0 = none or author-verified; 1 = hidden on a second-hand deletion; 2 = second-hand edit mark |
| `chat_message` | `change_reporter` | text, nullable | Display name of the holder that reported a second-hand change |
| `chat_message` | `quote_keys` | BLOB, nullable | Up to 8 quote keys of earlier versions (FR-21.40) |
| `history_tombstone` | + `quote_keys`, + `verified` | BLOB, boolean | Added to the table of spec 16 |
| `history_change` | + `rev`, + `quote_keys` | integer, BLOB | Added to the table of spec 16 |
| `chat_pending_change` (new) | `message_id` (primary key, removed with the message), `kind`, `new_body`, `rev`, `created_at`, `last_error` | — | Own changes not sent yet (FR-21.33), and private changes waiting for the partner (FR-21.32) |

Existing rows need no rewrite except the background fill of `ref_key` that spec 16 already defines; phase A extends that fill to private chats. All writes follow the batching rules of spec 12; a deletion empties the body and removes dependent rows in one transaction and is flushed at once, not with the one-second batch, so the text does not linger on disk.

```mermaid
flowchart TD
    A[Change arrives] --> B{Live notice or changes answer from the author's own certificate?}
    B -- yes --> C{Within limits, newer revision, not blocked?}
    C -- no --> X[Count and drop]
    C -- yes --> D[Apply in full: replace text or erase and show placeholder]
    D --> E[Write own change log and deletion marker]
    B -- no, passed on --> F{What do I hold?}
    F -- received live --> G[Deletion: hide, keep until confirmed. Edit: keep original, mark]
    F -- only from history --> H[Deletion: erase. Edit: replace, keep history label]
    F -- nothing --> I[Deletion: store marker. Edit: nothing]
```

## 8. Technology & architecture

- **Existing crates only, no new dependency.** `engine`: a new module beside `chat.rs` for change notices (wire, verification, rate limit, apply), following the pattern of `pm_rules.rs`; `chat.rs` gains the edited and deleted fields on `ChatMessageView` and the commands `edit_message` and `delete_message`; `history_sync` calls the same "apply change" function (FR-16.50). `store`: the migration and queries. `src-tauri` and UI: commands and events, bindings by tauri-specta. UI: `Composer.tsx` and `useComposer.ts` (editing state), `MessageList.tsx` (actions, marker, placeholder), `SendFailure.tsx` (pending lines), `reply.ts` (quote keys), a small delete dialog.
- **Why notices as plugin data and not as chat text:** a chat text would appear as noise for everyone on the original client. Plugin data is invisible to programs that do not know the id, and the server stamps the sender, which is the only identity check Mumble offers.
- **Why no signatures now:** signing each change with the Mumble certificate would let anyone verify a passed-on change and would make the second-hand rules unnecessary. It needs the author's full certificate to travel with records, support for every key type people import, and a new request to fetch certificates. The rule of section 4.3 gives a safe result without it, and the record format leaves room to add a signature later (OQ-21.7).
- **Why the quote key lives beside the text:** replies are found by their quoted words today (`reply.ts:147-166`). Once the words are erased, only a fingerprint can still connect a reply with its placeholder.
- The verification and apply logic is pure, with time and I/O passed in, so it runs in unit tests without a server and mumbot can port it.
- Platform specifics: none.

## 9. Non-functional requirements

- **Speed:** an edit or deletion shows on the own client at once and on other online Mumcord clients within 1 s under normal load.
- **Resources:** nothing on the audio thread; a deletion costs one small database transaction.
- **Privacy:** the text of a deleted message is erased from the local database, the search index and every in-app copy in the same step (FR-21.38). Deletion markers and logs hold no text and no names. Nothing of this feature is logged with content.
- **Honest wording:** the app never says "deleted everywhere" or "unsent". The limits of section 4.3 appear in the delete dialog and in the user documentation.
- **Security:** every notice and record is untrusted input: size and shape are checked before decoding, the new body is sanitized like an incoming message, and the sender check of FR-21.17 comes before any effect.
- **Accessibility and theming:** as in section 5.7.

## 10. Build, packaging & release

- No new dependency, no packaging or signing change. Changelog entries under "Added" with each phase.
- Documentation: a user page "Editing and deleting messages" with the limits; `docs/history-sync.md` gains the notice format and the record additions as the contract for mumbot; `docs/engine-api.md` gains the commands and events.
- Test environment: nothing new for phases A and B. Phase C uses the local mumbot with the history module that spec 16 section 10 adds. Never a public server.

### 10.1 What mumbot must implement (its own spec follows in the mumbot repository, mumbot#91)

1. **MB-21.1** Announce the hello feature `msgedit` and receive `mumcord.msgedit` notices for the channels it records.
2. **MB-21.2** Verify a live notice exactly as FR-21.17 and FR-21.18 say (server-reported certificate of the sender equals the recorded author; 24-hour limit for edits; revisions; rate limit of FR-21.26). Never accept a guest's change into the record beyond the live effect (FR-21.22).
3. **MB-21.3** Apply a verified edit: replace the stored body, keep the reference key of the original, the edit time and the revision. Keep no earlier version.
4. **MB-21.4** Apply a verified deletion: erase the text and stored pictures of the message that nothing else uses, and keep a deletion marker without text and without name.
5. **MB-21.5** Write verified changes to its change log and serve them with `changes` on both carriers (extends MB-7 of spec 16), with `by`, `rev` and `qk`; only changes it verified itself, never second-hand ones (FR-21.21). Keep the log at least 90 days.
6. **MB-21.6** A deleted message is never served again: not on history protocol v1 or v2, not as a search hit or excerpt, not as picture bytes. Earlier versions of an edited message are never served or found by search (extends MB-8).
7. **MB-21.7** Backfill (mumbot#90): a message a client offers that matches a deletion marker is not stored; an original that matches a logged edit is stored in its edited form.
8. **MB-21.8** Catch up after downtime: ask clients for `changes` and treat answers by FR-21.17 and FR-21.19. A second-hand deletion makes the bot stop serving the message at once; the text is erased when the author's client confirms, or after an operator-set time without confirmation (default 30 days). A second-hand edit never replaces a body the bot recorded live.
9. **MB-21.9** List deletion records beyond the read-back limit (no text), and edit records there without body (FR-21.31).
10. **MB-21.10** No message text, name, certificate hash or reference in logs. The bot's comment notice says that deleted messages are removed from its record and that it cannot reach people who already saw them.
11. **MB-21.11** Every other place where the bot shows or exports recorded chat honours deletions and edits.
12. **MB-21.12** Tester build: a test bot can act as an author (send edit and delete notices for its own messages) and as a dishonest holder (serve invented change records), for the acceptance criteria of this spec.

Editing or deleting the bot's own messages, and moderation deletes through the bot, are not part of this list.

## 11. Acceptance criteria (verifiable in the running client)

Setup unless stated: Linux, local Mumble server from `testenv/`, Mumcord clients A (Alex), B and C with separate profiles and certificates, all in Lobby, "Share history" on. "Mumble client" = an official Mumble client in the same channel. "Bot" = the local mumbot with the history module. Never a public server.

**Phase A – own messages, live**
1. **AC-21.1** A hovers an own message → Reply, Edit, Delete; on B's message → Reply only. With the keyboard: focus the message, Tab reaches Edit and Delete. The context menu has both entries.
2. **AC-21.2** A edits "crahs" to "crash" and presses Enter → A and B show the new text with "(edited)" within 1 s; the tooltip names the time; A's tooltip has the Mumble line. The Mumble client still shows the original and no stray text; the server log shows no rejected message.
3. **AC-21.3** A presses ↑ in the empty field → the last own message is loaded, the strip and Save/Cancel appear; Esc restores the field including text typed before; a reply in progress is ended by starting to edit.
4. **AC-21.4** Save with unchanged text → nothing is sent (protocol log), no marker. Save with empty text → the delete dialog opens; Cancel returns to editing.
5. **AC-21.5** A deletes a message → the dialog shows the quote, both sentences of mockup 4, focus on Cancel; after Delete, A and B show the placeholder with name and time; the text is gone from both databases (checked with a database query in the test); B's unread count drops by one if the message was unread. The Mumble client keeps the message.
6. **AC-21.6** B replied to the message before it was deleted → B's reply header reads "Alex Message deleted" on A, B and C and the quoted words are not displayed. After an edit instead of a deletion, the reply header shows the new text.
7. **AC-21.7** Forgery: C (test bot or debug command) sends an edit notice and a deletion notice for A's message → nothing changes on B; the drop counter rises.
8. **AC-21.8** A message older than 24 hours (back-dated test data) has no Edit, ↑ skips it, Delete works; an edit notice for it sent by a test bot under A's certificate is ignored by B.
9. **AC-21.9** A message with a picture and a caption: editing changes the caption, the picture stays on A and B. A picture-only message has no Edit. Deleting a message with a file card withdraws the offer on B.
10. **AC-21.10** A is disconnected (server stopped), edits a message → greyed new text with "Edit not sent. …", Retry and Discard edit. Restart A: the state is still there. Start the server: the edit is sent without a click and B shows it. Repeated with "Discard edit" → the original is back and nothing is sent. Repeated with a deletion → placeholder with "Not deleted for others yet." and, after reconnecting, the placeholder on B.
11. **AC-21.11** Private chat between A and B: edit and delete work as in AC-21.2 and AC-21.5. A second device A2 with A's certificate shows A's edits and deletions and offers Edit and Delete on A's messages.
12. **AC-21.12** Guest G without a certificate edits and deletes a message of the current connection → B shows it. After G reconnects, G's old messages offer no Edit or Delete, and a notice from another guest who took G's name changes nothing on B.
13. **AC-21.13** A build from before this feature in the channel sees no change, no stray text and no error. A's hello still lists every feature that build knows.
14. **AC-21.14** Flood: a test bot sends 50 notices for its own messages within 5 s → B applies at most the burst and stays responsive; A's own client, editing quickly by hand, loses no edit.
15. **AC-21.15** A blocked on B → A's notices change nothing on B.

**Phase B – changes through history sync** (needs spec 16 phases B and E)
16. **AC-21.16** B holds A's messages M1 and M2 and goes offline. A edits M1 and deletes M2 while C is online; A then stays online. B returns → B shows M1 edited and M2 as placeholder, erased from B's database, without a banner (mockup 6); the change came from A's own client (protocol log).
17. **AC-21.17** As before, but A is offline when B returns and only C is there → M2 is a placeholder on B whose tooltip names C, the text is still in B's database but not found by search and not offered to others; "Show message" brings it back. M1 keeps its original text with the second-hand "(edited)" tooltip. When A comes online, M1 gets the new text and M2 is erased, without a click.
18. **AC-21.18** D joins later and never had M1 or M2 → D gets M1 in its edited form labelled as history, never M2, and no placeholder for M2. A later sync from a holder that still has M2 (a client that was offline and never learned of the deletion) does not bring M2 to D or B.
19. **AC-21.19** A dishonest holder (test bot) serves an invented edit and an invented deletion of A's messages to B, who received them live → the text is unchanged; the deletion only hides, names the holder and can be shown again. The holder's records are not passed on by B to C.
20. **AC-21.20** A deletes a private message while B is offline → when B is online again within 30 days, B shows the placeholder without any action by A.
21. **AC-21.21** B was offline for 10 days; A deleted a message B holds on day 2 → after B returns and syncs with A or C, the message is handled as in AC-21.16 or AC-21.17 although it is older than the 7-day sharing limit.

**Phase C – the bot**
22. **AC-21.22** The bot recorded M1 and M2 live. A edits M1 and deletes M2 while the bot is online. A new client E joins with only the bot present → E gets M1 edited, never M2; a search on the bot for a word of M2 or of M1's first version finds nothing.
23. **AC-21.23** The bot was offline when A deleted M2 and backfills from C afterwards → M2 is not stored again and never served; when A's client is online the bot erases it.
24. **AC-21.24** B was offline and returns with only the bot present → as AC-21.17 with the bot as the reporter.

**General**
25. **AC-21.25** No log of A, B or the bot contains message text, names or certificate hashes from these runs.
26. **AC-21.26** Dark and light screenshots of all six mockup states and of the second-hand tooltips are committed to `docs/images/screenshots/` and embedded in the pull request; all 27 locales contain the new keys.

## 12. Decision log

| No. | Decision | Why (short) |
|---|---|---|
| QA-21.1 | Own messages only, channel and private chats; moderation deletes are a later ticket | Product owner. A client cannot check someone else's rights |
| QA-21.2 | Edit and Delete join the Reply button; editing happens in the message field; ↑ edits the last message | Product owner (mockups 1 and 2) |
| QA-21.3 | Marker "(edited)" with a time tooltip; placeholder "Message deleted" instead of disappearing | Product owner (mockups 3 and 5). Replies below still make sense |
| QA-21.4 | The delete dialog states the limit; focus starts on Cancel | Product owner (mockup 4) |
| QA-21.5 | Changes that arrive through history sync look like live ones; a failed edit reuses the "not sent" line | Product owner (mockup 6) |
| QA-21.6 | Full effect only from the author's own client, checked against the server-reported certificate; passed-on changes can hide and mark but never replace text received first-hand | Answers OQ-16.4. Nobody can put words under another name; a forged deletion is visible and reversible |
| QA-21.7 | Holders pass on only what they verified themselves; no chains | Keeps hearsay one step from the author |
| QA-21.8 | The bot is treated like any other holder | A bot is identified only by what it says about itself; it is usually more complete, not more trustworthy (FR-16.53) |
| QA-21.9 | Guests: live only, same session | A name without a certificate proves nothing later |
| QA-21.10 | Message identity = the reference of spec 16, always of the original text; live notices match by relative age | No ids exist on the wire; clocks differ |
| QA-21.11 | Delete: no time limit. Edit: 24 hours, enforced by receivers too | Taking back must always work; old conversations stay as they were |
| QA-21.12 | Text only; attachments stay; messages the field cannot express are delete-only | Keeps notices small and the editor honest |
| QA-21.13 | Empty text asks to delete; unchanged text does nothing | No accidental deletion, no pointless marker |
| QA-21.14 | No edit history; the original is overwritten | Privacy; an edit is often made to remove something |
| QA-21.15 | Quote keys connect replies with edited and deleted messages | Replies are quotes inside the text, not links |
| QA-21.16 | Edits never notify or change unread counts | No mention spam through edits |
| QA-21.17 | Hello feature `msgedit`; the limit of 16 names is raised to 64, list append-only | The last free slot would otherwise block every later feature |
| QA-21.18 | Pending changes are stored and resent automatically on reconnect | A deletion must not be lost because the app was closed |
| QA-21.19 | Deletion records are listed regardless of the 7-day sharing limit | They carry no text; otherwise long-absent devices keep deleted messages |
| QA-21.20 | No signatures in this version; room is left for them | Much effort; the rule above is safe without |

## 13. Open points & risks

**Open questions for the product owner.** Each has a recommended default; building starts on the defaults.

The five questions of the issue:

- **OQ-21.1 Does the author see the placeholder too, and does it stay forever?** *Default: yes and yes.* Everyone who had the message, the author included, sees the same placeholder, for as long as the message itself would have been kept. One view for everybody is easier to understand, and the author sees that the deletion happened.
- **OQ-21.2 Time limit? Text only, or attachments too?** *Default: deleting without limit; editing for 24 hours; text only.* Alternative for editing: no limit, which is simpler but lets old conversations be rewritten.
- **OQ-21.3 A tip for passwords in the dialog, or a way to skip the dialog?** *Default: neither.* The warning box already says the message cannot be taken back everywhere; a second box would weaken it. Skipping (for example Shift+click) can be added later if deleting typos feels slow; correcting a typo is what Edit is for.
- **OQ-21.4 Saving empty or unchanged text?** *Default: empty opens the delete dialog; unchanged does nothing.*
- **OQ-21.5 Should the marker's tooltip say that Mumble users never see the new text?** *Default: only on the author's own messages.* The author needs to know; for readers it is noise on every edited message.

Further questions from this spec:

- **OQ-21.6 "Show message" on a message hidden by a passed-on deletion (FR-21.20).** *Default: yes.* Without it, a dishonest history holder could permanently wipe messages on other people's devices; with it, a person who was offline can reveal a message the author meant to delete, until the author's client confirms. The alternative is to trust passed-on deletions fully (simpler, but open to that abuse).
- **OQ-21.7 Signed changes.** *Default: not now.* Revisit if forged deletions are seen in practice or when moderation deletes are designed.
- **OQ-21.8 Quoted words in other people's replies.** *Default: hidden on display, left in storage (FR-21.40).* Cutting them out of the stored reply would change that reply's identity for history sync and bring it back as a duplicate.
- **OQ-21.9 Private chats and offline partners (FR-21.32).** *Default: resend once when the partner is next online, for 30 days, no acknowledgement.* A partner's second device that is off at that moment keeps the original.
- **OQ-21.10 Order of building.** *Default: phase A does not wait for spec 16.* It creates the shared columns and the reference key exactly as spec 16 defines them, so both features can be built in either order. Phases B and C need spec 16 phases B and E, and the bot work of spec 16.
- **OQ-16.7 of spec 16 (test hook for changes).** With this feature the real edit and delete replace the hook; recommended: build spec 16 phase E together with phase B of this spec and drop the hook.

**Risks**

- **Round trip of the text into the field (FR-21.6)** is new code; anything it cannot reproduce exactly must fall back to "cannot be edited" rather than silently changing formatting.
- **Clocks:** references from changes lists rely on times within 5 s (spec 16 risk). Live notices avoid it (FR-21.13); a holder with a badly wrong clock can make passed-on changes miss their message, which leaves the original in place.
- **Copies of the text in other places** (activity feed, notification texts, previews): each must be found and listed in the task; a missed one leaves deleted text visible.
- **No acknowledgement:** a notice lost between server and receiver is repaired only by the next changes sync.
- **Expectation:** "Delete" suggests more than Mumble can do. The dialog wording is the mitigation and must not be softened in translation.

## 14. Impact on spec 16 and the roadmap

This spec sits on top of spec 16 and does not contradict it. These requirements of spec 16 need the amendments listed; they are made in the spec 16 file when this spec is approved.

| Spec 16 | Amendment |
|---|---|
| OQ-16.4, QA-16.17 | Answered by section 4.3 of this spec (QA-21.6 … QA-21.9) |
| FR-16.24, section 7 `ref_key` | The reference is also computed and stored for private chats, with the conversation part `private`. Private chats are still never synced |
| FR-16.28 | `e` gains `rev`. A requester that holds the original treats the edited copy by FR-21.19 instead of always replacing |
| FR-16.31 | Records gain `rev` and `qk`; `by` is always present; a log holds one edit record per message (the newest); only changes the holder verified itself are listed; guest changes are never listed |
| FR-16.42 | Deletion records are listed regardless of the holder's time limit; edit records outside it without body (FR-21.31) |
| FR-16.48 | Records are created by FR-21.27; log retention 90 days |
| FR-16.49 | Changes are also requested after a sync round that found no missing message, and from the author's client for unconfirmed states (FR-21.29) |
| FR-16.50 | "Counted and dropped" is replaced by the classification of FR-21.17 and FR-21.19 |
| FR-16.51, section 7 | `history_tombstone` gains `quote_keys` and `verified`; `history_change` gains `rev` and `quote_keys`; a message hidden second-hand counts as deleted for sync |
| FR-16.2, risk "Hello feature slots" | `msgedit` takes the 16th name and the limit is raised to 64 (FR-21.25b) |
| AC-16.21, AC-16.23, OQ-16.7 | AC-16.21 can use the real feature; AC-16.23 becomes AC-21.19 |
| MB-7, MB-8 | Extended by MB-21.1 … MB-21.12 |

- `specs/roadmap.md` lists this spec.
- mumbot: the spec for mumbot#91 builds on section 10.1.
- Mobile: the engine parts arrive with the shared engine; UI later.

## 15. Implementation split

One fresh agent per task. Each step is verifiable on its own against the local test server.

| Phase | Step | Content | Verified by |
|---|---|---|---|
| **A** Own messages, live | A1 | Store migration, reference key for channels and private chats, engine model (`edited_at`, `deleted_at`, revision), commands `edit_message` and `delete_message` acting locally | Unit tests; database check of AC-21.5 |
| | A2 | Notice `mumcord.msgedit`: wire, hello feature and raised limit, sender check, limits, guests, second device | AC-21.7, 21.8, 21.11 … 21.15 |
| | A3 | UI: actions, editing in the field with the text round trip, ↑ and Esc, marker | AC-21.1 … 21.4, 21.9 |
| | A4 | UI: delete dialog, placeholder, quote keys in replies, unread counts, erasing copies | AC-21.5, 21.6 |
| | A5 | Pending changes: storage, automatic resend, Retry and Discard | AC-21.10 |
| **B** Through history sync | B1 | Change log and deletion markers written by A's changes; witnesses log; markers block both sync protocols | AC-21.18 |
| | B2 | Classification of `changes` answers, hidden and marked states, their tooltips and "Show message", confirmation by the author's client | AC-21.16, 21.17, 21.19, 21.21 |
| | B3 | Private changes for an offline partner | AC-21.20 |
| **C** The bot | C1 | mumbot: MB-21.1 … MB-21.12 (its own spec and repository) | — |
| | C2 | Mumcord: test profile, end-to-end criteria with the bot | AC-21.22 … 21.24 |

Order: A1, then A2, then A3 to A5 in any order. B after spec 16 phases B and E (or together with E). C after B and after the bot's spec 16 work. Documentation, changelog, locales and screenshots with each step that changes what the user sees (AC-21.25, AC-21.26).
