# Mumcord · Feature 24 – Server-defined actions in menus (context actions) · Specification

> Status: Draft for review (open questions in section 13 carry defaults, so building can start) · As of: 2026-12-03
> Sources: issue #867 ("Show server-defined actions in menus (context actions)"), including the mockup comment (gist `86ca3ba51947194688100a0522549396`, five panels) and its four open design questions
> Builds on: `specs/01-foundation-specification.md` (stack, toasts, locales, accessibility), `specs/02-multi-server-themes-specification.md` (several servers at once), `specs/10-admin-moderation-specification.md` (person, channel and server menus, the "Admin ▸" sub-menu FR-10.6). All decisions there stay valid.
> Numbering: file number 24 → requirement IDs `FR-24.x` and `AC-24.x`. Standalone feature of milestone 0.11.0, not a roadmap epic. Base branch: `milestone/0.11.0`.

## 1. Goal & context

A Mumble server can put its own entries into the menus of its users. A typical example: a server runs a small script next to it that adds "Show stats" to every person's menu, "Start trivia round" to every channel's menu and "Show server rules" to the server menu. When a user clicks such an entry, the client tells the server "this user picked action X on person Y" and the script reacts, usually by sending a chat message back. The official Mumble client shows these entries; Mumcord ignores them today, so server features built on them do not work for Mumcord users.

This feature shows those entries in Mumcord's person, channel and server menus, grouped under a small "Server actions" heading, and sends the click back to the server. Nothing else: Mumcord does not interpret the entries, does not run anything locally and does not need anything on the server beyond what a standard Mumble server already does.

How it works in the Mumble protocol (verified in the sources):

- **The server adds or removes an entry** with the message `ContextActionModify` (`proto/Mumble.proto:409-433` in `mumble-client-protocol` 0.2.1). It carries an `action` identifier (a short text chosen by the script), a display `text`, a `context` bit mask saying where the entry belongs (`0x01` server, `0x02` channel, `0x04` user; bits can be combined) and an `operation` (`Add` or `Remove`). A message without `operation` counts as `Add`, because the field only exists since Mumble 1.2.4 (`proto/Mumble.proto:426-430`).
- **The client triggers an entry** with the message `ContextAction` (`proto/Mumble.proto:437-444`): the `action` identifier plus, depending on the target, the `session` of a person or the `channel_id` of a channel.
- **The server never invents entries itself.** A standard server (murmur / mumble-server) only sends `ContextActionModify` when an external script asks it to through the server's Ice remote-control interface: `addContextCallback(session, action, text, callback, ctx)` and `removeContextCallback` (`src/murmur/MumbleServer.ice:638`, `:645` in upstream Mumble; the server builds and sends the message in `src/murmur/MumbleServerIce.cpp:1393-1424`). A message of this kind sent by a client is ignored by the server (`src/murmur/Messages.cpp:2195-2196`, empty handler). The older gRPC interface is no longer part of current Mumble; only a stray comment mentions it (`src/murmur/Server.cpp:2653`).
- **Entries belong to one connection of one user.** The script registers them for a specific session number, and the server forgets them when that user disconnects (`src/murmur/MumbleServerIce.cpp:557-559`). After a reconnect the user has a new session; well-written scripts register their entries again when they see the user connect. A server therefore never "re-sends" on its own.
- **The server does no checking on a click.** It only checks that the named person or channel exists and passes the click to the script (`src/murmur/Messages.cpp:2198-2211`); there is no rate limit on this message. If no script registered that action for that user, nothing happens. The script receives the action, the clicking user, the target session (0 if none) and the target channel (−1 if none) (`src/murmur/MumbleServer.ice:357-365`).

How the official Mumble client behaves (upstream `src/mumble`, verified):

- It shows the `text` as a plain menu label (a Qt `QAction` label, never HTML) and keeps the entries in three lists, one per context, in the order they arrived (`src/mumble/Messages.cpp:1117-1135`).
- It removes an entry by identifier from all three lists (`src/mumble/Messages.cpp:1143-1160`) and drops all entries when the connection ends (`src/mumble/MainWindow.cpp:3683-3693`, inside `serverDisconnected`).
- It appends the entries after a separator at the end of the server, person and channel menus (`src/mumble/MainWindow.cpp:1725-1730`, `:1848-1853`, `:2382-2387`), without a heading.
- On a click it sends the action plus whatever is selected in the tree: the person's session and that person's channel, or the channel (`src/mumble/MainWindow.cpp:3964-3976`).

What exists in Mumcord today (verified in the code):

- **The protocol crate knows only the message numbers.** Mumcord uses the published crate `mumble-client-protocol` 0.2.1 (`Cargo.toml:32`). It lists `ContextActionModify = 16` and `ContextAction = 17` in its message table (`src/framing.rs:35-36`), but it has no event for them and no way to send them; incoming context-action messages fall into the catch-all "ignoring control message" branch (`src/client.rs:1176`). The crate's event list (`src/client.rs:153`) and command API (`Handle`, `src/client.rs:353`) are where the new parts go. This needs a small release of the crate first (section 8.1).
- **Nothing in Mumcord** mentions context actions (no engine state, no command, no UI).
- **The menus** that will carry the entries:
  - Person menu: `ui/src/features/members/PersonMenu.tsx` (rendered with `ui/src/components/ContextMenu.tsx`, `PersonMenu.tsx:759`). It already shows extra entries from Mumcord plugins (`PersonMenu.tsx:149`, `:643`) and the "Admin ▸" sub-menu built by `adminEntry` (`ui/src/features/admin/adminMenu.ts:10`).
  - Channel menus: the right-click menu in the channel tree (`ui/src/features/channelheader/ChannelTreeMenu.tsx`) and the channel-name menu in the chat header (`ui/src/features/channelheader/ChannelHeader.tsx:115`). Both take their items from one hook, `useChannelActions` (`ui/src/features/channelheader/channelActions.tsx:75`), which ends with the "Admin ▸" entry (`channelActions.tsx:244`).
  - Server menu: the right-click menu of a server icon in the server bar (`ui/src/features/servers/ServerBar.tsx:51-212`), rendered with `ui/src/features/servers/ServerMenu.tsx`. It ends with "Admin ▸" (`ServerBar.tsx:168`, `:192`) and the red "Remove" (`ServerBar.tsx:193-199`).
  - Neither menu component has a non-focusable group heading yet; both only know a divider (`separatorBefore`, `ServerMenu.tsx:27`, `ContextMenu.tsx:44`).
- **Toasts** exist (`showToast`, `ui/src/features/notifications/notificationStore.ts:137`).
- **Server text in chat** already arrives as normal chat messages and is sanitized before display (`crates/engine/src/session/dispatch.rs:344`, `crates/engine/src/chat/sanitize.rs:140`). A script's answer to a click therefore needs no new code.

## 2. Scope

### 2.1 In scope (MVP)

- A small release of `mumble-client-protocol` with an event for added and removed context actions and a function to trigger one (section 8.1).
- Keeping, per connected server, the list of context actions the server announced, with strict cleaning and limits for the untrusted texts.
- Showing them in the person menu, both channel menus and the server menu, under a "Server actions" heading.
- Sending the click back (action identifier plus target, nothing else), with a short "Sent to server" toast.
- A local self-limit on how fast clicks are sent.
- A local test source: Ice switched on in one local test server plus a tiny test script in its own container (section 8.4).
- Translations of Mumcord's own new texts for all shipped locales.

### 2.2 Out of scope / later

- **Nothing on any server.** Mumcord never asks a server to add entries and never runs or ships the server-side script. The test script lives only in `testenv/`.
- No icons, colours, sub-menus, separators, keyboard shortcuts, check marks or "danger" styling for server entries. The protocol offers none of these, and a server must not be able to make its entries look like Mumcord's own.
- No local effect of a click: Mumcord never opens links, dialogs, files or settings because of a server entry.
- No context actions in other places: not in the chat message menu, not in the camera tile menu, not on the tray icon, not in the command line or D-Bus interface (spec 23).
- No memory across connections: entries are never stored on disk.
- No setting to hide server entries (Q5).
- Mobile apps (Android, iOS): desktop only in this feature. The engine part is shared, so the mobile apps can add menus later without protocol work.

## 3. Roles & permissions

There are no roles in Mumcord for this feature. Which entries a user sees is decided entirely by the server's script, per user and per connection; a server can, for example, give its moderators extra entries. Mumcord shows what it received for this connection and nothing more.

| Who | Sees | Enforced by |
|---|---|---|
| Any user | The entries the server announced to this user's connection | The server (it sends entries per session) |
| The server's script | Every click on its entries: action identifier, clicking user, target person or channel | The server; Mumcord sends nothing else (FR-24.14) |

## 4. Functional requirements

### 4.1 Receiving entries

- **FR-24.1** When the server announces an entry (`ContextActionModify` with operation `Add`, or without operation), Mumcord adds it to the list of that server connection. The entry consists of the action identifier, the cleaned label (FR-24.5) and the set of places it belongs to (server, channel, person), taken from the context bits.
- **FR-24.2** If an entry with the same identifier already exists, the new announcement **replaces** it: new label, new places, and it moves to the end of the order. (The server itself first removes and then re-adds when a script registers an identifier twice, `src/murmur/MumbleServerIce.cpp:1401-1409`, so this matches what the server means.)
- **FR-24.3** When the server removes an entry (operation `Remove`), Mumcord removes the entry with that identifier from every place. Removing an unknown identifier does nothing.
- **FR-24.4** Unknown context bits are ignored. An entry whose bits name none of the three places, whose identifier is empty, or whose label is empty after cleaning is ignored. An unknown operation value is ignored. None of these is an error; each is written to the log as a count without any text from the server.

### 4.2 Untrusted text: cleaning and limits

- **FR-24.5** The label is server input and is treated as **plain text**, exactly as the official client does (a plain menu label, never HTML). Mumcord cleans it in the engine before it reaches the UI:
  1. Control characters, line breaks and tabs become a single space; Unicode direction overrides and isolates (U+202A–U+202E, U+2066–U+2069) and zero-width characters are removed, so a label cannot reorder or hide parts of the menu.
  2. Runs of spaces become one space; leading and trailing spaces are removed.
  3. The label is cut at **100 characters** (counted as user-perceived characters, never in the middle of one), and "…" is appended when it was cut.

  Text that looks like HTML (for example `<b>Stats</b>`) is shown literally, character for character; it is never parsed, rendered or stripped. Links in a label are not clickable and images are never loaded. The `&` character is shown as it is (the official client would treat a single `&` as a keyboard-shortcut marker; Mumcord has no such marker).
- **FR-24.6** The action identifier is also server input. It is never shown, never logged and never parsed; Mumcord only stores it and sends it back unchanged. An identifier longer than **256 bytes** is ignored (the entry is not added).
- **FR-24.7** **At most 30 entries per server connection.** An announcement of a new identifier beyond 30 is ignored; replacing or removing an existing one still works. The first time the limit is hit in a connection, one log line is written (count only).
- **FR-24.8** **Update pacing.** Changes are applied in the engine immediately, but handed to the UI at most **4 times per second** per server; changes in between are merged. A server that sends thousands of add/remove messages therefore cannot make the window stutter.

### 4.3 Where entries appear

- **FR-24.9** Entries appear only while their server is connected, and only in menus that belong to that server:

  | Place (context bit) | Menus | Shown for |
  |---|---|---|
  | Server (`0x01`) | Right-click menu of the server's icon in the server bar | That server, when connected |
  | Channel (`0x02`) | Channel right-click menu in the tree **and** the channel-name menu in the chat header (both through `useChannelActions`) | Every channel of that server, including the root channel |
  | Person (`0x04`) | Person menu (from the member list, the channel tree, chat names and avatars — wherever the person menu opens) | Every person currently on that server, **including the user themself**. Not for people who are not on the server right now (for example a name in old chat history): there is no session to send |

  An entry with several bits appears in each of those menus.
- **FR-24.10** **Position.** In every menu, the server's entries form one block placed **after Mumcord's own entries and plugin entries, and before "Admin ▸"**. In the server menu the block also comes before the red "Remove", which stays last. If the menu has no "Admin ▸" (the user has no admin rights), the block is the last part of the menu (in the server menu: just before "Remove").
- **FR-24.11** **Heading.** The block starts with a divider and a small, non-clickable heading "Server actions" (section 5.1). If a menu has no server entries, neither divider nor heading is shown.
- **FR-24.12** **Order.** Inside the block, entries keep the order in which the server announced them (with FR-24.2: a replaced entry moves to the end). Mumcord never sorts them. This is what the official client does, and it lets the script decide what comes first.
- **FR-24.13** **Live updates.** When entries change while a menu is open, the open menu updates: new entries appear, removed ones disappear. If the entry that has keyboard focus disappears, focus moves to the next entry in the menu (or to the previous one if it was last). The menu never closes by itself because of such a change.

### 4.4 Triggering an entry

- **FR-24.14** Clicking an entry (or pressing Enter or Space on it) closes the menu and sends `ContextAction` to **that entry's server only**, with exactly:
  - from the server menu: the action identifier, nothing else;
  - from a channel menu: the action identifier and the `channel_id` of that channel;
  - from the person menu: the action identifier and the `session` of that person.

  Nothing else is sent: no text, no user name, no selection, no local data. (Unlike the official client, Mumcord does not add the channel of a person to a person action, and adds nothing to a server action; see Q2.)
- **FR-24.15** The UI never sends an identifier itself. It asks the backend to trigger "entry N of server S on target T"; the backend checks that the entry still exists, that it belongs to the place the target is in (FR-24.9), and that the person or channel still exists on that server. Only then is the message sent. If any check fails, nothing is sent and the toast "This server action is no longer available." appears.
- **FR-24.16** **Feedback.** After sending, a short toast "Sent to server" appears (existing toast style, polite live region, disappears by itself). The wording is deliberately honest: Mumble gives no answer to a click, so Mumcord only knows it was sent. The script's real answer, if any, arrives as a normal chat message from the server and is shown like any other.
- **FR-24.17** **Self-limit.** Per server, at most **5 clicks in 10 seconds** are sent (the server has no limit of its own, `src/murmur/Messages.cpp:2198-2211`, and a script could be hammered by an impatient user). A click beyond that is not sent and not queued; the toast "Wait a moment before sending another server action." appears instead.
- **FR-24.18** If the server is no longer connected at the moment of the click (race with a disconnect), nothing is sent and the existing "not connected" error toast is shown.

### 4.5 Connection life cycle and several servers

- **FR-24.19** All entries of a server are dropped when its connection ends, for whatever reason (disconnect, kick, network loss, app quit). They are never written to disk.
- **FR-24.20** After a reconnect the list starts empty. Entries reappear only when the server announces them again for the new connection (section 1). Mumcord does not ask for them and does not restore old ones.
- **FR-24.21** With several servers connected, each server has its own list. An entry of server A never appears in a menu of server B, and a click always goes to the server whose menu was used.

### 4.6 Messages from the server itself (amendment, product owner decision)

Server scripts (Ice, gRPC) answer clicks, and send text in other situations, with a `TextMessage` that has **no sender** (no `actor`). Mumcord used to drop such messages when they were addressed to the user only or to no one. The official Mumble client shows them in its log as coming from the server. Decision: Mumcord shows them too.

- **FR-24.22** **Where it goes.** A text message without a sender is placed by its targets:
  - addressed to one or more channels (or channel trees): in those channels' chats, by the same rules as any channel message;
  - addressed only to the user (session targets) or to no one: in the conversation currently open in the chat column for that server. If none is open there (or the open channel no longer exists), it goes to the chat of the server's root channel.
- **FR-24.23** **How it looks.** The message is shown with the sender name **"Server"** (translated) and the existing server sender style of the chat list (server icon before the name, no avatar menu, no profile preview). Its body is untrusted server HTML and goes through the same sanitizer as every incoming chat message. Read state, unread badge, sound and notification follow the rules of the conversation it was placed in, like any received message. There is no rate limit of its own; incoming chat has none.
- **FR-24.24** **History.** It is stored like other received messages of that conversation (when the server's "Save history" switch is on), with an empty sender name and no certificate; that pair marks it as the server's. It is **never** shared through history sync (spec 16): other people would otherwise receive it as a message written by a person. Synced messages without a sender name are ignored on arrival.
- **FR-24.25** No one can edit or delete it through change notices (spec 21), and it never creates or renames a direct-message entry.

## 5. UI & UX

The mockup in the issue (panels 1–5) is followed, with the deviations listed below; each has its reason.

### 5.1 The "Server actions" block

- A divider, then the heading "Server actions" in the existing small, muted group-heading style of the mockup, then the entries.
- Entries are ordinary menu rows: same height, hover, focus ring and font as Mumcord's own rows; **no icon** (an icon from the server would be an untrusted image, and a Mumcord icon would suggest a Mumcord feature). In menus where Mumcord's rows have icons, the server rows keep the label aligned with those labels, as drawn in the mockup.
- **Long labels:** a label never wraps. It is cut with "…" at the menu's maximum width (20rem, as in mockup panel 2); the full label is available as tooltip on hover and keyboard focus and as the accessible name. The engine's 100-character cap (FR-24.5) sits underneath, so even the tooltip stays short.
- **Deviation from the mockup — heading text:** the mockup shows "From Lounge Server" (the server's name). This spec uses the fixed text **"Server actions"** (Q-design 4, section 5.4): it is short, translated, never too long, and says what the entries *are*. The menus are always opened inside one server, so the name adds nothing, and a server name can be long. The screen-reader group label still names the server (section 5.3).
- **Deviation — server menu:** mockup panel 3 shows a server header menu with "Disconnect" last. Mumcord's server menu is the server-icon menu in the server bar, whose last entry is the red "Remove"; the block goes before "Admin ▸" and "Remove" (FR-24.10). The issue comment itself notes that the surrounding items in the mockup are placeholders.

### 5.2 Wording

| Key | English text |
|---|---|
| Group heading | Server actions |
| Accessible group label | Server actions from {server} |
| Toast after a click | Sent to server |
| Toast when over the self-limit | Wait a moment before sending another server action. |
| Toast when the entry vanished | This server action is no longer available. |

`{server}` is the server's display name in Mumcord's server list (the user's own name for it), not text from the server.

### 5.3 Accessibility

- The block is a `role="group"` inside the menu, labelled "Server actions from {server}". The visible heading is not focusable and is skipped by arrow keys; Home/End and type-ahead work across the whole menu as today.
- Every entry is a normal `menuitem`: reachable with the arrow keys, activated with Enter or Space, closed with Escape. Menus already open from the keyboard (context-menu key or Shift+F10 on a focused person or channel, Enter on a server icon); nothing changes there.
- The accessible name of an entry is the full cleaned label (not the cut one).
- The "Sent to server" toast is announced politely and never takes focus. After a click, focus returns to the element that opened the menu, as for all menus.
- Dark and light theme and system scaling are handled by the existing menu styles; no new colours.

### 5.4 Answers to the mockup's open questions

1. **Feedback after clicking — toast "Sent to server" or nothing?** **Recommendation: the toast** (FR-24.16). Without it, a click on an entry whose script answers slowly, or not at all, looks broken. The wording does not promise a result, only that the click left Mumcord.
2. **Long labels — cut at the menu width with a tooltip, or cap at about 40 characters?** **Recommendation: cut at the menu width with a tooltip, as drawn**, plus a hard cap of 100 characters in the engine for safety (FR-24.5). A fixed 40-character cap would cut useful labels in wide fonts and still not guarantee they fit narrow ones; cutting by width always fits, and the tooltip and screen reader give the full text.
3. **Several entries from one server — server's order or alphabetical?** **Recommendation: the server's order** (FR-24.12). The script author chose an order on purpose (most important first), the official client keeps it, and alphabetical sorting would differ between languages of the labels.
4. **Group heading — the server's name or "Server actions"?** **Recommendation: "Server actions"**, with the server's name in the screen-reader label (section 5.1). It says what the entries are, stays short and is the same in every server.
5. (Note in the comment: the other channel and server items in the mockup are placeholders.) Agreed; the real menus are named in section 1.

### 5.5 Translations

The five texts of section 5.2 are added to `ui/src/locales/en/` and go through the normal translation process for every shipped locale. **The server's labels are never translated**: they are the server's own words and are shown exactly as cleaned.

## 6. Audio & network

No audio changes. Network: one new outgoing control message (`ContextAction`, a few bytes) per click, rate-limited by FR-24.17, sent over the existing TLS connection to the same server. No new connections, no traffic to anyone else.

## 7. Data & state model

Engine, per server connection (memory only):

```
ContextActions {
  entries: ordered list of ContextAction (max 30)
}
ContextAction {
  id: String            // server's identifier, ≤ 256 bytes, never shown or logged
  label: String         // cleaned, ≤ 100 characters
  server: bool          // context bit 0x01
  channel: bool         // context bit 0x02
  user: bool            // context bit 0x04
}
```

To the UI (event, at most 4 per second per server, FR-24.8): `context-actions-changed { serverId, actions: [{ key, label, server, channel, user }] }`. `key` is a number Mumcord assigns per entry within the connection (a new one when an entry is replaced); the identifier itself never reaches the UI.

From the UI (command): `trigger_context_action(serverId, key, target)` with `target` one of `Server`, `Channel { channelId }`, `Person { session }`. The backend performs the checks of FR-24.15 and FR-24.17 and returns `Sent`, `Gone`, `TooFast` or `NotConnected`; the UI turns these into the toasts of section 5.2.

Nothing is stored in the database; no migration.

## 8. Technology & architecture

### 8.1 Phase A: release of `mumble-client-protocol` (separate repository)

The crate lives in its own repository (Mumcord/mumble-client-protocol); this spec only lists what that repository has to deliver. Requirements for that repository:

- **P-1 Event.** A new variant of `Event` for an incoming `ContextActionModify`, for example:
  ```rust
  /// The server added or removed a context-menu entry for this connection. `action` and `text`
  /// are untrusted server input and are passed through unchanged.
  ContextAction(ContextActionChange),

  pub enum ContextActionChange {
      Added { action: String, text: String, context: u32 },
      Removed { action: String },
  }
  ```
  A message without `operation` is reported as `Added` (Mumble before 1.2.4). A message with an unknown `operation` value is not reported (trace log only). A missing `text` becomes an empty string, a missing `context` becomes `0`. The crate does not filter, clean or limit the texts — that stays in Mumcord, like every other server text the crate passes through.
- **P-2 Context constants.** Public constants for the bits: `CONTEXT_SERVER = 0x01`, `CONTEXT_CHANNEL = 0x02`, `CONTEXT_USER = 0x04` (names may follow the crate's style, e.g. a small module `context_action`).
- **P-3 Send function.** A new `Handle` method, for example:
  ```rust
  /// Triggers a context action. Sends only the action and the one target given; standard servers
  /// do not answer, the server's script may reply with a text message.
  pub fn send_context_action(&self, action: &str, target: ContextActionTarget) -> Result<(), CommandError>;

  pub enum ContextActionTarget { Server, Channel(u32), User(u32) }
  ```
  `Server` sends neither `session` nor `channel_id`; `Channel(id)` sends only `channel_id`; `User(session)` sends only `session`. The message is not paced by the crate (the server does not rate-limit it); Mumcord limits clicks itself (FR-24.17).
- **P-4 No state.** The crate keeps no list of context actions; each new connection starts without any, which matches the server's behaviour.
- **P-5 Tests.** Decoding of add, remove, add without operation, unknown operation and unknown context bits; encoding of all three targets (checked field by field, absent fields really absent); one round trip against the crate's existing test harness.
- **P-6 Release.** Adding an `Event` variant breaks exhaustive matches (Mumcord's own `dispatch.rs:362` is one), so the release is **0.3.0**, with a changelog entry. Mumcord then raises its dependency in `Cargo.toml:32`.

### 8.2 Phase B: engine, commands and menus

- **Engine** (`crates/engine`): a small module `context_actions` holding the per-connection list, the cleaning of FR-24.5/24.6, the limits of FR-24.7/24.8, the trigger checks of FR-24.15 and the self-limit of FR-24.17. It is fed from `session/dispatch.rs` (new `Event::ContextAction` arm) and cleared on disconnect. Pure logic, fully unit-tested without a server.
- **Tauri layer** (`src-tauri`): the event and the command of section 7, with bindings generated by tauri-specta.
- **UI** (`ui/src`): a small store per server, one hook `useServerContextActions(serverId, place)` returning menu items, and a group-heading item type added to both menu components (`ServerMenu.tsx`, `ContextMenu.tsx`). The three menus (`PersonMenu.tsx`, `channelActions.tsx`, `ServerBar.tsx`) insert the block at the position of FR-24.10. Presentation and data access stay separate, as everywhere in the UI.

### 8.3 Why plain text and not HTML

The official client shows the label as a plain menu label; scripts written for it therefore send plain text. Rendering HTML would add risk (styling, links, images loaded from anywhere, spoofed Mumcord entries) and give no benefit for any existing script. Showing tags literally rather than stripping them is what the official client does, and it makes a misbehaving script visible instead of silently changing its text.

### 8.4 Test source: how entries get into a local test server

A test needs a server that **sends** context actions. Three options were evaluated:

| Option | Works? | Verdict |
|---|---|---|
| A test module in Mumbot | **No.** Mumbot is an ordinary Mumble client. Only the server can send `ContextActionModify` to a user; the same message sent by a client is ignored by the server (`src/murmur/Messages.cpp:2195-2196`) | Impossible |
| A scripted fake Mumble server in the tests | Possible, but it would have to speak TLS, the full login, channel and user state and voice setup; large, and it would test Mumcord against our own idea of a server instead of the real one | Only useful at crate level (P-5), not for the client |
| **Ice switched on in the local test server plus a tiny test script** | **Yes.** The test server image `mumblevoip/mumble-server:v1.5.735` already links Ice (`libIce.so.37`, checked with `ldd` inside the image); Ice is switched on with configuration only (`MUMBLE_CONFIG_ICE`, `MUMBLE_CONFIG_ICESECRETWRITE`) | **Recommended** |

The recommended setup, all inside `testenv/`:

- **Ice on `v15` only, inside the Docker network.** The `v15` service gets `MUMBLE_CONFIG_ICE: "tcp -h 0.0.0.0 -p 6502"` and `MUMBLE_CONFIG_ICESECRETWRITE: ${ICE_SECRET:?…}`. The Ice port is **not** published to the host; only containers of the test network reach it. The secret lives in the git-ignored `testenv/.env`, with a placeholder in `testenv/.env.example`, like the other test passwords. Other test services stay unchanged.
- **A tiny script container `ctxactions`** (Compose profile `ctxactions`, so it only runs when the context-action tests ask for it). Base image: Debian with the distribution package `python3-zeroc-ice` (no compiler, no pip build), pinned by digest. The Slice file `MumbleServer.ice` is copied once from Mumble v1.5.735 into `testenv/ctxactions/` (BSD licence, header kept). The script is about 150 lines of Python:
  - connects to the server's Ice interface and registers its callback servant (the server calls back into this container, so it must be reachable by name inside the Docker network);
  - registers the entries listed in a small JSON file for every user who connects, and for users already connected when it starts — exactly what a real server script does;
  - offers a small control endpoint on `127.0.0.1:64760` of the host (published to localhost only) so tests can say "add entry X for user Y", "remove entry X", "announce 40 entries", "announce an entry with this exact label";
  - records every click (action, clicking user, target session, target channel) for the test to read, and answers each click with a chat message to the clicking user: "Context action <action> received (session <n>, channel <m>)". That message makes a successful click visible in the running client.
- **An E2E helper** `e2e/helpers/ctxactions.ts` (start/stop the container, send control commands, read recorded clicks), in the style of the existing `e2e/helpers/mumbot.ts`.

This changes nothing about the rule "nothing is required on the server side": Mumcord needs no server change to work. The local test server simply plays the part of a server whose admin runs a script, which is the only situation in which context actions exist at all.

## 9. Non-functional requirements

- **Security**: all server text is cleaned in the engine (FR-24.5/24.6); identifiers never reach the UI or the log; triggers are checked in the backend (FR-24.15); limits on count, update rate and clicks (FR-24.7, 24.8, 24.17). Server entries can never carry Mumcord styling, icons or local effects.
- **Privacy**: a click sends only the action identifier and the target (FR-24.14). No labels, identifiers or user data in logs; only counts.
- **Performance**: at most 30 entries per server; UI updates at most 4 per second per server; no effect on the audio path.
- **Compatibility**: works against standard Mumble servers 1.3, 1.4, 1.5 and 1.6 (the messages exist since 1.2; a missing `operation` field is handled as `Add`). No private protocol extensions.
- **Platforms**: all desktop platforms, no platform-specific behaviour.
- **Accessibility and theming**: as in section 5.3.

## 10. Build, packaging & release

Phase A releases `mumble-client-protocol` 0.3.0 from its own repository; Mumcord raises the dependency. No other new dependencies in Mumcord. The test container adds a Debian base image and `python3-zeroc-ice` to `testenv/` only; nothing ships to users. Ships in milestone 0.11.0; changelog entry under "Added" in `[Unreleased]`. Dark and light screenshots of the three menus with server entries go to `docs/images/screenshots/` and into the pull request.

## 11. Acceptance criteria (verifiable in the running client)

All flows on Linux against the local test server `v15` (`testenv/`) with Ice switched on and the `ctxactions` test container running (section 8.4), unless stated otherwise. "The script" means that container. Default entries announced by the script for every user: "Show stats" (person), "Start trivia round" (channel), "Show server rules" (server), "Ping" (person + channel + server).

- **AC-24.1** After connecting, the person menu of another person shows a divider, the heading "Server actions" and the entries "Show stats" and "Ping", in that order, after Mumcord's own entries and before "Admin ▸" (for an admin) or at the end (for a regular user).
- **AC-24.2** The channel right-click menu in the tree and the channel-name menu in the chat header both show "Start trivia round" and "Ping" in the same block and position; the root channel shows them too.
- **AC-24.3** The right-click menu of the server's icon shows "Show server rules" and "Ping" before "Admin ▸" and "Remove"; "Remove" stays last.
- **AC-24.4** Clicking "Show stats" on person P: the menu closes, the toast "Sent to server" appears, and the script records exactly action "showstats", the test user as clicker, P's session and no channel. The script's reply (a message without sender, addressed to the test user's session) appears in the chat that is open, as a message from "Server" in the server sender style (FR-24.22, FR-24.23). That such a message is stored but never offered through history sync (FR-24.24) is covered by store and engine tests.
- **AC-24.5** Clicking "Start trivia round" on channel Raid records Raid's channel id and no session; clicking "Show server rules" records neither session nor channel.
- **AC-24.6** The own person menu (opened on the user themself) also shows "Show stats"; a click records the user's own session.
- **AC-24.7** The script removes "Show stats" while the person menu is open with keyboard focus on it: the entry disappears without the menu closing, and focus moves to the next entry. With all person entries removed, the heading and divider disappear too.
- **AC-24.8** The script re-announces "Show stats" with a new label "Show statistics": the old label disappears and the new one appears at the end of the block.
- **AC-24.9** Ordering: the script announces "Zebra", "Alpha", "Mango" (person): the menu shows them in exactly that order.
- **AC-24.10** Untrusted labels: the script announces entries with the labels `<b>Bold</b> <a href="https://example.org">link</a> <img src="http://127.0.0.1:9/x.png">`, a label with a line break and a tab, a label with a right-to-left override character, and a 300-character label. Results: the first is shown literally as text, nothing is bold, nothing is clickable as a link and no request reaches `127.0.0.1:9`; the second is shown on one line; the third shows no reordered text; the fourth is shown cut with "…" at the menu width, its tooltip and accessible name end with "…" after 100 characters, and the menu does not grow wider than usual.
- **AC-24.11** Limits: the script announces 40 entries: exactly the first 30 appear, the app stays responsive, and removing one of the 30 then lets a new one in. An entry with an empty label and one with only unknown context bits do not appear.
- **AC-24.12** Update flood: the script adds and removes one entry 2,000 times within two seconds: the window stays responsive and afterwards shows the correct final state.
- **AC-24.13** Self-limit: clicking "Ping" seven times within ten seconds: the script records exactly five clicks; the sixth and seventh show "Wait a moment before sending another server action."
- **AC-24.14** Race: the script removes "Ping" in the instant between the menu opening and the click (test: removal sent while the menu is open, click on the stale item before the update is applied, by delaying the UI event in the test build): no message reaches the server and "This server action is no longer available." appears.
- **AC-24.15** Disconnect and reconnect: after disconnecting, the menus of that server show no server entries. After reconnecting, the entries appear again only because the script re-announces them for the new session; with the script stopped before the reconnect, no entries appear.
- **AC-24.16** Two servers: `v15` (with the script) and `v15b` (without Ice) connected at the same time: menus of `v15b` show no server entries; clicking an entry in `v15` reaches only `v15`'s script.
- **AC-24.17** Without the script (container stopped, or on `v15b`, `v16`, `v14`): all menus look exactly as before this feature; nothing new appears.
- **AC-24.18** Keyboard: open the person menu with Shift+F10 on a focused member, reach "Show stats" with the arrow keys (the heading is skipped), trigger it with Enter: same result as AC-24.4, and focus returns to the member. The screen reader (Orca) announces the group "Server actions from Mumcord Test Server" and the entry's full label; the toast is announced without moving focus.
- **AC-24.19** Dark and light theme: the block matches the mockup panels 1, 2, 3 and 5 apart from the deviations in section 5.1; screenshots of all three menus in both themes are committed to `docs/images/screenshots/`.
- **AC-24.20** The log after AC-24.10 and AC-24.11 contains counts only: no label, no identifier, no user name.

## 12. Decision log

| Topic | Decision | Reason in one line |
|---|---|---|
| Label format | Plain text, cleaned, shown literally; 100-character cap | Same as the official client; HTML would add risk and no benefit |
| Action identifier | Stored and echoed back unchanged; never shown or logged; ≤ 256 bytes | It is the script's key, not something for people |
| Count limit | 30 entries per server connection | Far above real scripts; protects the menus |
| Update pacing | UI updates at most 4 per second per server | A flooding server cannot freeze the window |
| Where | Person menu, both channel menus, server-icon menu | The three places Mumble defines, mapped to Mumcord's menus |
| Position | After Mumcord's and plugins' entries, before "Admin ▸"; "Remove" stays last | Matches the mockup; Mumcord's own items keep their places |
| Heading | "Server actions" (server name only in the screen-reader label) | Says what it is; short; translated |
| Order | As announced by the server | Script author's intent; same as the official client |
| Icons, styles | None for server entries | A server must not look like Mumcord |
| What a click sends | Action identifier plus the one target, nothing else | Least data; enough for every script |
| Feedback | Toast "Sent to server"; real answer arrives as chat | Honest: Mumble has no reply message |
| Messages without sender | Shown as from "Server" in the open chat (channel targets: those channels); stored, never synced | Same as the official client's log; a script's answer must not get lost |
| Click limit | 5 per 10 seconds per server, not queued | The server has no limit; protects scripts and users |
| Disconnect | Drop everything; never stored | Entries belong to one connection on the server too |
| Protocol crate | Release 0.3.0 with an event and a send function, no state | Keeps the crate thin; Mumcord owns cleaning and limits |
| Test source | Ice on local `v15` plus a tiny script container | Only the server can send entries; real server, little code |

## 13. Open points & risks

Open questions. Each has a recommended default; building starts on the defaults and only changes if the answer differs.

- **Q1 — Heading text.** Default: **"Server actions"**. Alternative: "From {server}" as drawn in the mockup.
- **Q2 — Compatibility of what a click sends.** The official client also sends the person's channel with a person action, and the current tree selection with a server action. Default: **send only the one target** (FR-24.14); scripts written for Mumble read the session for person actions and the channel for channel actions. Alternative: copy the official client and also send the person's channel with person actions.
- **Q3 — Entries for the user themself.** Default: **yes**, like the official client (a script can then offer "Show my stats"). Alternative: hide person entries in the own menu.
- **Q4 — Limits.** Default: **30 entries, 100 characters, 5 clicks per 10 seconds**. Change only if a real server needs more.
- **Q5 — A setting to hide server entries.** Default: **no setting**; entries are clearly marked, harmless (a click only sends a message) and the server admin decides. Alternative: a switch per server under the server's settings.
- **Q6 — Mobile apps.** Default: **desktop only now**; the engine part is shared, so Android can add the menus later in its own repository.

Risks and notes:

- **Distribution package for the test script.** `python3-zeroc-ice` comes with Ice 3.7, the same major version the server image links; the Ice protocol is the same. If the package is missing on the chosen base image, the fallback is the same Debian release the server image uses. This is the first thing to check in phase C.
- **The test server becomes slightly different from a plain one.** Ice is switched on only for `v15` and only inside the Docker network; all other services stay plain, and AC-24.17 confirms that nothing appears without a script.
- **A script that does not re-register after a reconnect** leaves Mumcord users without entries after a reconnect. The official client behaves the same; nothing to fix in Mumcord.
- **Spoofing by label.** A server can name an entry "Disconnect" or "Delete account". The heading, the separate block, the missing icons and the fact that a click only sends a message to the server keep this harmless.
- **`&` in labels.** Scripts written for the official client may write `&&` to show one `&`. Mumcord shows the text literally, so such a label shows `&&`. Rare; accepted.
- **Phase order.** Phase B can be built against the unreleased crate on a branch, but must not be merged before the crate release (Mumcord depends only on published crates).

## 14. Phasing & impact on the roadmap

Three phases, each ending with its checks green:

| Phase | Contents | Acceptance |
|---|---|---|
| **A — Protocol crate release** | P-1 to P-6 in Mumcord/mumble-client-protocol; release 0.3.0; Mumcord raises the dependency and handles the new event as "ignored" until phase B | Crate tests (P-5); Mumcord builds and all existing tests pass |
| **B — Menus and trigger** | Engine module with cleaning, limits and checks (unit tests), event and command, group heading in both menu components, the block in the three menus, toasts, translations, screenshots | Engine and UI unit tests; AC-24.17, AC-24.19 and AC-24.20 without a script |
| **C — Tests with Ice** | Ice on `v15`, the `ctxactions` container and its control endpoint, the E2E helper, the E2E spec along section 11 | AC-24.1 – AC-24.18 |

Phase C's container can be built in parallel with phase B; it does not depend on Mumcord code. Phase B is only fully verified in the running client once phase C exists.

No impact on epics. Standalone feature in milestone 0.11.0, listed in the spec index of `specs/roadmap.md`. It closes one of the gaps found in the comparison with the official Mumble client.
