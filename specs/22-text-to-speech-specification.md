# Mumcord · Feature 22 – Read chat and events aloud (text-to-speech) · Specification

> Status: Draft for review (open questions in section 13 carry defaults, so building can start) · As of: 2026-12-03
> Sources: issue #861 ("Read chat and events aloud (text-to-speech)"), its mockup (gist `842d49d34d50d32f8f4b36426e993864`: `overview.png`, `mockup.html`, four states) and the five design questions in the issue comments
> Builds on: `specs/01-foundation-specification.md` (stack, sounds, notifications, locales, accessibility), `specs/03-comfort-polish-specification.md` (Do Not Disturb, hotkeys, quick settings), `specs/11-activity-log-specification.md` (activity events and their notifications), `specs/13-freebsd-support-specification.md` (FreeBSD), `specs/20-system-echo-reference-specification.md` (other applications' sound and the echo canceller). All decisions there stay valid, **except the one named in section 1.1**.
> Numbering: file number 22 → requirement IDs `FR-22.x` and `AC-22.x`. Standalone feature of milestone 0.11.0, not a roadmap epic. Base branch: `milestone/0.11.0`.
> Name in the app: **Read aloud**. "Text-to-speech" and "TTS" are search words, not the label.

## 1. Goal & context

Some people cannot or do not want to look at the chat: people who use a screen reader, people with low vision, and people who play in full screen. The official Mumble client can read chat messages and events (someone joins, someone leaves) aloud with the voice of the operating system. Mumcord cannot; a comparison with the official client (1.5 / 1.6 RC) listed this as a gap.

This feature adds **Read aloud**: an optional function, off by default, that speaks new chat messages and a few selected events with the voices that are already installed in the operating system. Nothing is sent to any service, no voice is shipped with Mumcord, and nothing changes for the server or for other people.

### 1.1 This reverses an earlier decision

Mumcord decided against text-to-speech when the foundation was specified. That decision is recorded in three places:

- `specs/01-foundation-specification.md:106` — **FR-1.27**: "… No text-to-speech (Q3.8). Sounds can be toggled per event."
- `specs/01-foundation-specification.md:383` — **AC-1.24**: "Bot joins/leaves the channel → subtle sound plays; no text-to-speech at any time."
- `specs/01-foundation-specification.md:459` — decision table, Q3.8: "Subtle sounds, no TTS"; and the brainstorming note it came from, `specs/01-foundation-brainstorming.md:372-373` ("Subtle sounds …, **no text-to-speech**" chosen over "Sounds plus text-to-speech").

**This specification supersedes those statements.** From this feature on they read: *no text-to-speech unless the user turned Read aloud on.* Everything else in FR-1.27 and AC-1.24 (the subtle sounds and their per-event switches) stays exactly as it is.

Why the decision is reversed (from issue #861):

- **Accessibility.** For people who cannot read the chat comfortably, a spoken message is the difference between taking part and missing it.
- **Parity with the original Mumble client**, which reads messages and events aloud. People who switch to Mumcord should not lose this.

The original reason for "no" — Mumcord should be quiet and unobtrusive — is kept by making the feature **opt-in and off by default**: someone who never turns it on never hears it and never sees more than one switch.

### 1.2 What exists today (verified in the code)

- **Notification sounds.** `crates/engine/src/sounds.rs:50-85` lists the sounds; each has its own on/off switch in `SoundSettings` (`crates/store/src/settings.rs:309-349`, all on by default). The sounds are mixed into Mumcord's own playback (`crates/engine/src/sounds.rs:775-791`).
- **Rules the sounds already follow.** While you are deafened, only sounds for your own actions play (`crates/engine/src/sounds.rs:775-778`). Do Not Disturb silences the sounds for messages, screen shares and watch parties, but not joins and leaves (`crates/engine/src/sounds.rs:234-250`). Bursts are rate-limited (`crates/engine/src/sounds.rs:760`).
- **Message notifications.** The interface decides which message notifies and builds a translated plain-text line (`ui/src/features/notifications/incoming.ts:82-122`); own messages, blocked people and muted conversations are left out there (`incoming.ts:85-91`). The backend then decides between nothing, a toast and a system notification and plays the sound (`src-tauri/src/commands/notifications.rs:55-75`). The message sound only plays for private chats and followed channels, not for the own channel (`crates/engine/src/chat.rs:136-145`); a mention has its own "ping" (`crates/engine/src/chat.rs:147-163`).
- **Activity notifications** (joins, screen share, watch party, plugin activity) have one choice per kind (`crates/store/src/settings.rs:276-282`) and go through `notify_activity` (`src-tauri/src/commands/notifications.rs:110`, called from `ui/src/features/activity/activityNotify.ts:136`).
- **Do Not Disturb exists**: the Mumcord switch plus the followed system state (`src-tauri/src/dnd.rs:1-12`, settings at `crates/store/src/settings.rs:753` and `:756`), with a hotkey action (`crates/store/src/settings.rs:659`).
- **Plain text from chat HTML** already has one function in the engine (`crates/engine/src/plain_text.rs:9`) and one in the interface for notification previews, which also knows "this message is an image" (`ui/src/features/notifications/preview.ts:11-26`).
- **Screen-reader announcements exist.** Mumcord already sends new chat messages (`ui/src/features/chat/ChatView.tsx:199`) and channel events (`ui/src/features/channels/announcements.ts:65`) to the screen reader through "live regions" (`ui/src/a11y/announcer.ts:23`), controlled by the switch "Screen reader announcements" (`crates/store/src/settings.rs:803-804`, shown in `ui/src/features/settings/sections/AccessibilitySection.tsx`). This matters: with Read aloud on, the same message could be spoken twice (section 4.9).
- **Settings pages.** The mockup draws the groups "Notifications & sounds" and "Accessibility". The real pages are named differently (`ui/src/features/settings/sectionIds.ts:4-18`): the notification choices and Do Not Disturb are on **Chat & Notifications** (`ui/src/features/settings/SettingsPages.tsx:111-112`), the sound switches on **Voice & Audio** (`SettingsPages.tsx:105`), the accessibility switches on **General** (`SettingsPages.tsx:82`) and the hotkeys on **Voice & Audio** (`SettingsPages.tsx:100`).
- **Quick settings** (gear in the user panel) have a "Notifications" block with Do Not Disturb as its first row (`ui/src/features/userpanel/QuickSettings.tsx:376-389`).
- **Hotkeys.** Actions are a fixed list (`crates/store/src/settings.rs:656-673`). Default keys work only while the Mumcord window has the focus; a key that should work inside a game must be assigned by the user (`ui/src/features/hotkeys/defaultHotkeys.ts:6-11`, defaults at `:32-39`). `Ctrl+Shift+S` is not used by any default or in-app shortcut today (`defaultHotkeys.ts:32-55`).
- **Bots** identify themselves to Mumcord (`crates/engine/src/mumcord.rs:10`, `:206`).
- **Recording.** Mumcord has no "someone started recording" event; it only knows whether the server allows recording (`crates/engine/src/session/types.rs:293`).
- **Speech building blocks already in the dependency tree:** the Windows system bindings (`Cargo.lock:9961`, crate `windows` 0.62) and the macOS speech bindings (`Cargo.lock:5190`, crate `objc2-avf-audio` 0.3). No text-to-speech code exists in the repository.

## 2. Scope

### 2.1 In scope

- A speech layer that uses **only the operating system's installed voices**, offline: Speech Dispatcher on Linux (and FreeBSD), the Windows speech API, the macOS speech API.
- Reading new chat messages: chat in the own channel, private messages, or only messages that mention the user.
- Reading selected events: joins and leaves in the own channel, a screen share or watch party starting, server and system messages.
- Settings: on/off, what to read, voice, speed, volume, "read the sender's name first", "shorten long messages", a test button.
- A quick toggle in the quick settings, a hotkey to stop reading, and Skip / Stop all in the chat.
- Safety rules for untrusted text: plain text only, no links read out, length limits, flood protection.
- Clear states when no speech service or no voice is available.
- A fake speech backend for automatic tests.
- Translations of all new texts **and of the spoken phrases** for all shipped locales.

### 2.2 Out of scope / later

- **No cloud voices, no bundled voices, no downloads.** Mumcord never ships or fetches a voice or a speech engine.
- **No automatic language detection per message** and no per-person or per-channel voices (section 4.6).
- Reading messages in channels the user is not in (followed or listened channels), except when the message mentions the user.
- Reading other people's mute/deafen changes, people starting to talk, people joining or leaving *other* channels, and recording (no such event exists, section 1.2).
- Reading messages from bots and from plugins (section 4.3).
- Reading the server's welcome text, link previews, file names, image descriptions and message history that is loaded later.
- Playing the speech through Mumcord's own audio output, and lowering other people's voices while a message is read (section 6).
- Sending speech to other people ("speak my message into the channel"). Read aloud is only ever heard by the user.
- Mobile apps (Android, iOS): desktop only in this feature.
- No change to any Mumble server, to Mumbot or to Mumpeer. The server and other people cannot see whether someone uses Read aloud.

## 3. Roles & permissions

Read aloud is a purely local comfort and accessibility function. No Mumble ACLs or server roles are involved, and there is no protocol change.

| Role | Action | Enforced by |
|---|---|---|
| Any user | Turn Read aloud on or off, choose what is read, voice, speed, volume | Client only |
| Any user | Skip the current item or stop all reading | Client only |
| Other people, admins, the server | Nothing. They cannot turn it on for someone, cannot force a message to be read and cannot see that it is used | — |

## 4. Functional requirements

### 4.1 The main switch and defaults

- **FR-22.1** A setting "Read aloud" exists and is **off** by default, for new and for existing profiles. While it is off, Mumcord never speaks, does not contact the system's speech service (except to fill the settings card when it is opened, and for the Test button) and behaves exactly as before.
- **FR-22.2** Defaults of the options below the switch, as drawn in the mockup: chat in my channel **on**, private messages **on**, only mentions **off**, joins and leaves **on**, screen share and watch party **off**, server and system messages **off**, voice **System default**, speed **1.0×**, volume **70 %**, read the sender's name first **on**, shorten long messages **on**.
- **FR-22.3** The settings are global (not per server) and persist like other app settings. Turning the switch off stops the current speech and empties the queue immediately.

### 4.2 Which chat messages are read

- **FR-22.4** "Chat in my channel": new messages in the channel the user is currently in, on the server whose voice the user is in. Channels the user only follows or listens to are not read.
- **FR-22.5** "Private messages": new private messages to the user, on any connected server.
- **FR-22.6** "Only messages that mention me": while on, a message is read **only if it mentions the user**, wherever it arrives (own channel, another channel that notifies, a private chat) — the same test that decides the mention ping today. The two options above it are then shown disabled with their values kept ("Replaces the two options above while on", as in the mockup) and are ignored.
- **FR-22.7** A message is read whether or not its chat is on screen and whether or not the window has the focus. The point of the feature is not having to look.
- **FR-22.8** Never read: the user's own messages; messages from blocked people; messages from people the user muted locally; messages in a conversation or on a server whose notifications the user muted; messages loaded from history (scrolling back, history sync, messages that arrived while disconnected); edits or deletions of older messages.
- **FR-22.9** Only messages that arrive while Read aloud is on are read. Turning it on never reads older messages.

### 4.3 Bots and plugins

- **FR-22.10** Messages from a bot that identifies itself as a companion bot (for example Mumbot) and messages created by plugins (plugin cards, control messages, plugin events) are **not read**. They are often frequent and machine-like ("now playing …"). An option to read them is an open question (Q6).

### 4.4 Which events are read

Each event is one short translated phrase (section 5.5).

- **FR-22.11** "Someone joins or leaves my channel": a person enters or leaves the channel the user is in, including connecting to or disconnecting from the server while in that channel. The user's own moves are not read. Events caused by blocked people are read without any difference (a name is spoken, nothing else); events from bots are read like those of people.
- **FR-22.12** "Someone starts a screen share or watch party": a screen share or a watch party starts in the user's channel. Stops, viewers joining and viewers leaving are not read.
- **FR-22.13** "Server and system messages": a text message from the server itself (no person as sender, for example a broadcast by an admin tool); the user was moved to another channel by someone else; the user was kicked or banned; the connection was lost; the connection is back. The welcome text is not read.
- **FR-22.14** Not read in this feature: other people's mute, unmute, deafen and undeafen; the user's own mute and deafen (the existing sounds confirm those); people starting to talk; recording.
- **FR-22.15** The three event switches are independent of the existing sound switches and of the activity notification choices. Nothing in those settings changes.

### 4.5 Turning text into what is spoken

Chat text and names come from other people and are untrusted. The rules below apply to every item before it reaches the speech engine.

- **FR-22.16** **Plain text only.** All HTML is removed and entities are decoded; the contents of `<style>`, `<script>` and `<head>` are dropped. The text is handed to the speech engine as plain text. Speech markup (SSML) is never enabled, so a message can never change the voice, the speed, the volume or insert pauses and sounds.
- **FR-22.17** **Links are not read.** Every web or other address in the text is replaced by the single spoken word "link" (translated). The address, its host name and its path are never spoken. Several links in a row become one "link".
- **FR-22.18** **Images and files.** An image in the message is spoken as "image". A message that consists only of an image is spoken as "*name* sent an image"; a shared file as "*name* sent a file". File names and image descriptions are not read.
- **FR-22.19** **Length.** With "Shorten long messages" on (default), at most the first **300 characters** of the message text are read, cut at the last word boundary, followed by the phrase "and more". With the option off, the limit is **1,000 characters**, also followed by "and more". The 1,000-character limit can never be switched off. (The mockup labels this option "Skip messages longer than 300 characters" but describes cutting; cutting is what is built, see section 5.1.)
- **FR-22.20** **Names.** With "Read the sender's name first" on, a message is spoken as "*name*: *text*" (mockup: "Alex: see you in five"). The name is the person's display name as plain text, limited to 32 characters, with control characters removed. With the option off, only the text is spoken. Event phrases always contain the name. A name is never interpreted, shortened to initials or looked up.
- **FR-22.21** **Emoji** are passed on as they are; the system voice decides how to say them (most say the emoji's name in the voice's language, some stay silent). A run of more than three emoji is cut to the first three. Custom or picture emoji count as images (FR-22.18).
- **FR-22.22** **Repeated characters and noise.** Runs of the same character longer than three are cut to three ("heeeeeey" → "heeey", "!!!!!!!" → "!!!"), and all control characters and invisible direction marks are removed. A message that is empty after all rules is not read.
- **FR-22.23** The mention marker is kept as the name ("@You I'll set up …" is spoken as written, without reading the sign as a word).

### 4.6 Voice, language, speed and volume

- **FR-22.24** The voice list shows the voices the operating system offers, each with its language ("Microsoft Zira (English, US)"), sorted by language and name, with **"System default"** as the first entry and default. Mumcord never offers a voice the system does not have.
- **FR-22.25** One voice reads everything. There is **no language detection**: a German message is read by an English voice if that is the chosen voice. The helper text under the voice says so when the voice's language differs from the app's language (section 5.1).
- **FR-22.26** If the chosen voice is no longer installed, Mumcord uses the system default and the settings card says so; the stored choice is kept in case the voice comes back.
- **FR-22.27** Speed: 0.5× to 2.0× in steps of 0.1, default 1.0×, mapped to the system engine's own rate range so that 1.0× is that engine's normal rate.
- **FR-22.28** Volume: 0 % to 100 % in steps of 5, default 70 %. It is the speech engine's own volume and is independent of Mumcord's output volume and of the notification sounds (section 6).
- **FR-22.29** "Test" speaks one translated sample sentence with the current voice, speed and volume. It works while the main switch is off, while Do Not Disturb is on and while the user is deafened, because it is the user's own action. It replaces whatever is being spoken.

### 4.7 Order, queue and flood protection

- **FR-22.30** Items are spoken one after another in the order they arrived. An item is never cut off by a newer item.
- **FR-22.31** At most **5** items wait behind the one being spoken. When a sixth arrives, the oldest waiting item is dropped.
- **FR-22.32** An item that has waited longer than **30 seconds** is dropped without being spoken: a late message is confusing, not helpful.
- **FR-22.33** **Per person:** at most **3** messages from the same person are accepted within 10 seconds; further ones from that person are dropped until 10 seconds pass without a message from them. They still appear in the chat as always.
- **FR-22.34** **Joins and leaves in a burst:** when a join or leave arrives while another one is still waiting, both are replaced by the one phrase "Several people joined or left."
- **FR-22.35** Identical text from the same person twice in a row within 10 seconds is read once.
- **FR-22.36** **Skip** stops the item being spoken and continues with the next. **Stop all** stops the item being spoken and empties the queue; Read aloud stays on and the next new message is read again.
- **FR-22.37** Disconnecting from a server removes that server's waiting items. Quitting Mumcord stops speech at once; quitting never waits for speech.

### 4.8 Together with sounds, Do Not Disturb, deafen and voices

- **FR-22.38** **Notification sounds, toasts and system notifications are unchanged.** Read aloud is *in addition*: a private message still plays its sound and shows its notification, and is then read. Someone who does not want both turns the sound off with the existing per-event switch.
- **FR-22.39** **Do Not Disturb silences Read aloud completely** — messages and all events, including joins and leaves — both for the Mumcord switch and for the followed system state. Turning Do Not Disturb on stops the current speech and empties the queue. Items that arrive during Do Not Disturb are not read later.
- **FR-22.40** **Deafened:** while the user is deafened, nothing is read; deafening stops the current speech and empties the queue. This matches the sounds, where deafen means "Mumcord is quiet" (section 1.2).
- **FR-22.41** **Self-mute** (microphone off) has no effect on Read aloud.
- **FR-22.42** **While people are talking**, an item is read immediately, at its own volume, over the voices. Mumcord neither waits for silence (the message could wait for minutes) nor lowers the voices in this feature.
- **FR-22.43** Read aloud works on every connected server at the same time; events are only read for the server whose voice the user is in (FR-22.11 to FR-22.13 name "my channel").

### 4.9 Screen readers

- **FR-22.44** **No double reading from Mumcord itself.** While Read aloud is on, Mumcord does not also send to the screen reader's live region what Read aloud speaks: a chat message that is read aloud is not announced a second time, and neither is a join or leave when that event is switched on. Kinds that Read aloud does not speak are announced as before. While Read aloud is off, or silenced by Do Not Disturb or deafen, the announcements work exactly as today.
- **FR-22.45** Mumcord detects a running screen reader where the system says so (section 8.5) and then shows one hint in the Read aloud card: "A screen reader is running. Mumcord reads each message only once, with the voice chosen here." Nothing is switched automatically.
- **FR-22.46** The "Reading aloud" pill in the chat (section 5.3) is not announced for each message, because that announcement would itself be spoken over the message. Only the result of the user's own action is announced ("Skipped", "Reading stopped").

### 4.10 When speech is not available

- **FR-22.47** When the system has no usable speech service or no voice, the main switch and the quick toggle are shown **disabled with the reason** (texts in section 5.4), all other controls of the card are hidden, and nothing else in Mumcord is affected. Mumcord never fails to start and never shows an error dialog because of this.
- **FR-22.48** Availability is checked when the settings card or the quick settings open, when Read aloud is turned on and at app start if it is on. "Check again" in the card repeats the check, so a user who just installed a voice does not have to restart.
- **FR-22.49** If the speech service stops working while Read aloud is on (for example the service was stopped), Mumcord drops the queue, logs one line without any text, tries to reconnect on the next item at most once per minute and shows the state in the card. No toast, no dialog.
- **FR-22.50** If Read aloud is on but currently silent for a reason (Do Not Disturb, deafened, not available), the quick-settings row shows that reason in its hint line, so "it is on but I hear nothing" always has a visible answer.

### 4.11 Privacy

- **FR-22.51** Text is handed only to the operating system's local speech service on the same computer. Mumcord opens no network connection for this feature and adds no network-capable dependency.
- **FR-22.52** No spoken text, no message text and no names are written to logs, crash reports or diagnostics. Logs may contain only: the backend in use, counts, durations, the reason an item was dropped and error codes.
- **FR-22.53** Spoken items are kept in memory only while they wait; nothing is stored on disk by this feature except the settings in section 7.

## 5. UI & UX

The mockup of issue #861 is binding for layout and wording. Deviations are listed in section 5.7 with their reasons.

### 5.1 Settings card (mockup states 1 and 4)

Location: **Settings → Chat & Notifications**, a new card "Read aloud" directly below the "Notifications" card and above the Do Not Disturb group (`ui/src/features/settings/SettingsPages.tsx:111-112`). The mockup calls this group "Notifications & sounds"; the page with the notification choices is the same page under its real name. The card carries the "New" pill for one release cycle.

```text
┌─ Read aloud  [New] ───────────────────────────────────────────────┐
│ Reads new messages and events out loud with your system's        │
│ speech engine. Nothing leaves your computer.                     │
│                                                                  │
│ Read aloud                                              [ on ]   │
│                                                                  │
│ What to read                                                     │
│  [x] Chat in my channel                                          │
│  [x] Private messages                                            │
│  [ ] Only messages that mention me                               │
│      Replaces the two options above while on                     │
│  [x] Someone joins or leaves my channel                          │
│  [ ] Someone starts a screen share or watch party                │
│  [ ] Server and system messages                                  │
│                                                                  │
│ Voice                                  [ System default      ▾ ] │
│ Provided by your system. Add more in your system settings.       │
│ Speed                                  ────────●────────  1.0×   │
│ Volume                                 ───────────●─────  70%    │
│                                                                  │
│  [x] Read the sender's name first                                │
│      "Alex: see you in five"                                     │
│  [x] Shorten long messages                                       │
│      Reads the first 300 characters, then says "and more"        │
│                                                                  │
│ Try it                                              [ ▶ Test ]   │
│ Reads a sample sentence with these settings.                     │
│                                                                  │
│ Do Not Disturb silences read aloud too. Messages from people     │
│ you muted for yourself are never read. Plays on your system's    │
│ default output device.                                           │
└──────────────────────────────────────────────────────────────────┘
```

- While the main switch is off, the options below it stay visible and can be changed (so everything can be prepared before turning it on); only "Test" speaks.
- While "Only messages that mention me" is on, "Chat in my channel" and "Private messages" are disabled and keep their values.
- Helper text under Voice when the voice's language differs from the app language: "This voice speaks *English*. Messages in other languages may sound wrong."
- Settings search finds the card under "read aloud", "speech", "text to speech", "TTS", "voice", "screen reader" (and the locale equivalents where the index supports them).
- **Pointer from Accessibility.** In Settings → General, the "Accessibility" card (`SettingsPages.tsx:82`) gets one line below "Screen reader announcements": "Read aloud — Mumcord can read messages and events with a system voice." with the action "Open Read aloud settings", which jumps to the card. The settings themselves exist in one place only.

### 5.2 Quick settings (mockup state 2)

In the quick settings popover, block "Notifications", a row "Read aloud" with the hint "Reads new messages and events" directly below "Do Not Disturb" (`ui/src/features/userpanel/QuickSettings.tsx:376-389`). Same switch row as the other quick toggles. Hint variants: "Silent while Do Not Disturb is on", "Silent while you are deafened", and the unavailable reasons of section 5.4 (switch disabled).

### 5.3 While a message is read (mockup state 3)

- When Read aloud is turned on (from either place), a short notice appears once: "**Read aloud** is on. Stop it any time with *Ctrl+Shift+S*." It shows the key that is actually assigned. If the user has no global key for it, the notice says honestly: "… with *Ctrl+Shift+S* while Mumcord is in front. Set a key that works everywhere in Settings → Hotkeys."
- If the chat with the message being read is on screen, that message is highlighted and a small pill sits under it: an animated level icon, "Reading aloud", and the buttons **Skip** and **Stop all**.
- Messages that wait show a quiet line under them: "Waiting to be read", on the last waiting message with the count: "Waiting to be read · 1 more in queue".
- If the chat is not on screen, or the item is an event, nothing is drawn in the chat; the hotkey stops it.
- Highlight, pill and waiting lines disappear as soon as the item is finished, skipped or dropped. With "reduced motion" set in the system, the level icon does not animate.

### 5.4 Unavailable states

| Situation | Text under the disabled switch |
|---|---|
| Linux / FreeBSD: Speech Dispatcher is not installed or cannot be started | "Read aloud needs the system's speech service (Speech Dispatcher), which was not found. Install the package `speech-dispatcher` and a voice (for example `espeak-ng`), then choose Check again." |
| Linux / FreeBSD: the service runs but offers no voice | "The speech service is running but has no voice. Install a voice (for example `espeak-ng`), then choose Check again." |
| Windows: no voice installed | "No voice is installed. Add one in Windows Settings → Time & language → Speech, then choose Check again." |
| macOS: no voice available | "No voice is available. Add one in System Settings → Accessibility → Spoken Content, then choose Check again." |
| Any: the service stopped answering | "The speech service stopped answering. Mumcord tries again with the next message." |

Each state has the button "Check again". Package names are shown as text, not as a link; Mumcord installs nothing.

### 5.5 Spoken phrases

All phrases are translated (section 5.8). English wording:

| Item | Phrase |
|---|---|
| Message, name first | "*Alex*: *see you in five*" |
| Message, name off | "*see you in five*" |
| Private message, name first | "*Alex*, private: *see you in five*" |
| Only an image / a file | "*Alex* sent an image." / "*Alex* sent a file." |
| Cut text | "… and more." |
| Link | "link" |
| Join / leave | "*Mara* joined." / "*Mara* left." |
| Burst | "Several people joined or left." |
| Screen share / watch party | "*Jonas* started a screen share." / "*Jonas* started a watch party." |
| Server message | "Server message: *text*" |
| Moved | "You were moved to *Strategy*." |
| Kicked / banned | "You were kicked from *Game night*." / "You were banned from *Game night*." |
| Connection | "Connection to *Game night* lost." / "Connected to *Game night* again." |
| Test | "This is how Mumcord reads messages aloud." |

Channel and server names follow the same rules as person names (FR-22.20).

### 5.6 Hotkey

- A new hotkey action "Stop reading aloud" in Settings → Voice & Audio → Hotkeys. It does what "Stop all" does (FR-22.36).
- Default key: **Ctrl+Shift+S** (Cmd+Shift+S on macOS), as in the mockup. Like every default key it works only while the Mumcord window has the focus; the user can assign their own key, which then works everywhere, including in full-screen games. The existing conflict rules of the hotkey rows apply.
- There is no separate hotkey for "Skip" (Q4).

### 5.7 Deviations from the mockup, with reasons

| Mockup | Specification | Reason |
|---|---|---|
| Group name "Notifications & sounds" | Page "Chat & Notifications" | Real name of the same page |
| "Skip messages longer than 300 characters" with the hint "Long text is cut with 'and more'" | Label "Shorten long messages", hint "Reads the first 300 characters, then says 'and more'" | Label and hint of the mockup contradict each other; the hint describes the wanted behaviour |
| Voice box shows "Microsoft Zira (English, US)" | First entry and default is "System default" | An example in the drawing; the default must work on every system |
| Footnote ends after "… are never read." | One more sentence: "Plays on your system's default output device." | Consequence of the output decision in section 6; the user must know where the voice comes out |
| "Screen readers get a polite status" on the pill | Only the user's own Skip / Stop is announced | Announcing every message would be spoken over the message (FR-22.46) |
| — | One pointer line in the Accessibility card | Answers the issue's question "Notifications or Accessibility?" for people who look in either place |

### 5.8 Accessibility, design and translations

- Every control is reachable and operable by keyboard in a sensible order; the focus ring is visible (the mockup shows it on the main switch, the quick toggle and Skip).
- Screen-reader names: the checkboxes form a group labelled "What to read"; helper texts are linked to their controls; the sliders announce their value as "1.0 times" and "70 percent"; disabled controls announce the reason; the "New" pill is not read as part of the title.
- The voice list is a normal select and works with type-ahead.
- Light and dark theme, system scaling and high contrast as everywhere. Dark and light screenshots of the card, the quick toggle and the reading state go to `docs/images/screenshots/` with each pull request that changes them.
- All new interface texts and all spoken phrases are translated for **every shipped locale** (the folders in `ui/src/locales/`, 27 at the time of writing) through the normal process; the human quality pass is tracked in #291. Spoken phrases live in their own translation file so that translators see they are heard, not read: short, no abbreviations, no symbols.
- Phrases are spoken in the **app's language**, the message text as written. A locale without a matching system voice (for example Klingon) is spoken by the chosen voice as well as it can; this is accepted.

## 6. Audio & network

**Decision: the speech is played by the operating system's speech service on the system's default output device. It is not mixed into Mumcord's own playback.**

Explained simply: there are two ways to make the voice audible. Either Mumcord asks the system "say this" and the system plays it, or Mumcord asks for the finished sound and plays it itself together with the voices of the other people.

| | System plays it (recommended) | Mumcord mixes it in |
|---|---|---|
| Works on Linux | Yes | **No** — Speech Dispatcher plays the sound itself and does not hand it to applications |
| Follows Mumcord's chosen output device | No, system default device | Yes |
| Follows Mumcord's output volume | No, own volume slider | Yes |
| Echo canceller knows the sound | Not by itself (see below) | Yes |
| Risk for voice quality | None; separate from the voice path | New sound source in the real-time mixer |
| Work | Small | Large, and different on every system |

The recommendation follows from the first row: on Linux the system's speech service cannot give the sound to Mumcord, and shipping an own speech engine is excluded (no bundled voices). Doing it differently per platform would make the feature behave differently on each system. So all platforms use the same simple way.

Consequences, stated openly:

- The voice comes out of the **system's default output device**. Someone who set a different output device only inside Mumcord (voices on the headset, system sound on the speakers) hears Read aloud on the speakers. The card says so (section 5.1).
- **Echo.** With speakers instead of a headset, the read-aloud voice can be picked up by the microphone, like any other sound of the computer. The echo canceller only knows Mumcord's own playback. The fix already has its own feature: `specs/20-system-echo-reference-specification.md` lets the echo canceller also listen to everything the output device plays, which then includes Read aloud. With a headset there is no issue.
- **Real-time rule.** The speech layer never runs on the audio thread and never touches the mixer. Speaking is asynchronous: the reader hands text to the system and gets "started" and "finished" back.
- No change to codecs, latency, transmit modes or what other people hear. Read aloud is never sent to the server.
- **Network: none.** No protocol messages are added or changed; the feature works against any unmodified standard Mumble server and needs no minimum server version.

## 7. Data & state model

New settings record `read_aloud` inside the app settings (`crates/store/src/settings.rs:687`), missing fields falling back to their defaults like the other records:

| Field | Type | Default | Rules/notes |
|---|---|---|---|
| `enabled` | boolean | `false` | Main switch |
| `channel_chat` | boolean | `true` | FR-22.4 |
| `private_messages` | boolean | `true` | FR-22.5 |
| `mentions_only` | boolean | `false` | FR-22.6; overrides the two above without changing them |
| `joins` | boolean | `true` | FR-22.11 |
| `shares` | boolean | `false` | FR-22.12 |
| `system_messages` | boolean | `false` | FR-22.13 |
| `voice` | text, optional | none | The system's identifier of the voice; none = system default; kept when the voice is missing |
| `speed_percent` | whole number | `100` | 50 to 200, step 10 (shown as 0.5× to 2.0×) |
| `volume_percent` | whole number | `70` | 0 to 100, step 5 |
| `sender_name` | boolean | `true` | FR-22.20 |
| `shorten_long` | boolean | `true` | FR-22.19 |

Speed and volume are stored as whole numbers because the settings records are compared exactly (`crates/store/src/settings.rs:307`). Out-of-range stored values are pulled into range when read. No database table, no migration beyond the new settings key. One new hotkey action `stop_reading` (`crates/store/src/settings.rs:656`).

State of the reader (in memory only):

```mermaid
stateDiagram-v2
    [*] --> Off
    Off --> Idle: Read aloud turned on, speech available
    Off --> Unavailable: turned on, no speech service or voice
    Unavailable --> Idle: Check again succeeds
    Idle --> Speaking: item accepted
    Speaking --> Speaking: finished or Skip, next item waits
    Speaking --> Idle: finished, queue empty / Stop all
    Idle --> Silenced: Do Not Disturb on / deafened
    Speaking --> Silenced: Do Not Disturb on / deafened (queue emptied)
    Silenced --> Idle: Do Not Disturb off and not deafened
    Idle --> Off: turned off
    Speaking --> Off: turned off (queue emptied)
    Silenced --> Off: turned off
```

Path of one item:

```mermaid
flowchart TD
    A[New message or event] --> B{Read aloud on,<br/>kind switched on?}
    B -- no --> X[Nothing]
    B -- yes --> C{Own, blocked, locally muted,<br/>muted chat, bot, plugin, history?}
    C -- yes --> X
    C -- no --> D{Do Not Disturb<br/>or deafened?}
    D -- yes --> X
    D -- no --> E[Make the spoken line:<br/>plain text, links, images,<br/>length, name]
    E --> F{Flood rules:<br/>per person, duplicates, bursts}
    F -- dropped --> X
    F -- ok --> G[Queue, at most 5 waiting,<br/>30 s age limit]
    G --> H[System speech service]
```

## 8. Technology & architecture

### 8.1 Recommendation in one sentence

**A small new crate `speech` with one thin backend per operating system, talking to the system's speech service directly; no general-purpose text-to-speech library.**

### 8.2 Why not the ready-made `tts` crate

The `tts` crate (MIT licence, version 0.26.3) wraps all three systems behind one interface and was evaluated first. It is not recommended:

- **Linux:** it links the C library of Speech Dispatcher into the program. A Mumcord built that way does not start at all on a computer without that library — the opposite of "disabled with a reason" (FR-22.47) — or every package would have to depend on it for a function that is off by default. It also needs extra build tools on every build machine.
- **FreeBSD:** it has no FreeBSD backend.
- **Windows and macOS:** it brings a second, older copy of the Windows bindings (0.58 next to the 0.62 Mumcord already has) and the old, no longer developed macOS bindings (`objc`, `cocoa-foundation`), while Mumcord already contains the current ones (section 1.2).
- Its last release is from July 2024.

Nothing is wrong with its licence; the reasons are start-up safety, FreeBSD and duplicate dependencies.

### 8.3 Backends per platform

| Platform | Backend | How | New dependencies | Verdict |
|---|---|---|---|---|
| **Linux** | Speech Dispatcher | Mumcord talks to the running service through its local socket in the user's session (the service's own text protocol, SSIP). No C library is linked. If the service is not running, Mumcord starts it the documented way (`speech-dispatcher --spawn`); if that program does not exist, the state is "not installed". | `ssip-client-async` (MIT or Apache-2.0, pure Rust, maintained by the Odilia screen-reader project), using the async runtime Mumcord already has. Fallback if it does not pass the dependency checks: a small own client for the few commands needed. | **Recommended.** Works in AppImage, deb, rpm and AUR without bundling anything; missing service is a clean "disabled" state. |
| **Windows** | Windows speech API (WinRT `SpeechSynthesizer`, played by the system media player) | Uses the installed Windows voices, offline. | None new: the `windows` crate is already in the tree; only more of its features are switched on. | **Recommended.** The older SAPI interface is not used: same voices on Windows 10 and 11, more code. |
| **macOS** | `AVSpeechSynthesizer` | Uses the installed macOS voices, offline. | None new: `objc2-avf-audio` is already in the tree. | **Recommended.** The older `NSSpeechSynthesizer` is deprecated and not used. |
| **FreeBSD** | Same backend as Linux | Speech Dispatcher is available there as a package; the backend is the same code. | Same as Linux | **Best effort.** Works when the user installed the service; not a package dependency, checked by hand, not a release gate. Without it: "disabled with a reason", like Linux. |
| **Tests** | Fake backend | Records every utterance instead of speaking (section 8.6). | None | Used by all automatic tests. |

Licences: every new crate is MIT, Apache-2.0 or Zlib, all in the allow list of `deny.toml:36-56`, and compatible with distributing Mumcord under AGPL-3.0. Speech Dispatcher itself and the system voices are not part of Mumcord and are not shipped; Mumcord only talks to them. `cargo deny check` must pass; the third-party notices are regenerated as with every dependency change.

Offline: none of the three backends has a network path in Mumcord. On Windows only voices that are installed on the device are listed. What the system's own speech service does internally is the system's business; Mumcord sends text only to the local service (FR-22.51).

### 8.4 Where the parts live

- **`crates/speech`** (new): the backend interface (list voices, speak one plain-text utterance with voice, speed and volume, stop, report "started / finished / failed", report availability) and the backends of 8.3. It knows nothing about chat. It runs on its own task; every call to a system API has a timeout, so a hanging speech service can never block the engine, the interface or audio.
- **`crates/engine`**: the **reader** — the queue and all rules of sections 4.7 and 4.8 (limits, age, flood rules, Do Not Disturb, deafen, skip, stop) as plain logic with unit tests, fed by a clock that tests can control. It receives Do Not Disturb the same way the sound hub does (`crates/engine/src/sounds.rs:602`) and deafen from the session state. It enforces the hard limits of section 4.5 a second time (1,000 characters, control characters, name length), whatever the caller sent.
- **Interface (`ui/`)**: decides *which* item is read and builds the spoken line, at the two places that already build notification texts: `ui/src/features/notifications/incoming.ts` for messages and `ui/src/features/channels/announcements.ts` / `ui/src/features/activity/activityNotify.ts` for events. One pure, unit-tested function turns a message into its spoken line (section 4.5), next to the existing preview function (`ui/src/features/notifications/preview.ts`). The translated phrases come from the normal translation files. The interface never talks to the speech service itself; it calls new commands.
- **`src-tauri`**: commands (read an item, skip, stop all, test, list voices, availability, check again) and one event with the reader's state (speaking item, waiting items, silenced reason) for the pill, the waiting lines and the quick-settings hint. Bindings via tauri-specta as usual. The hotkey action is added next to the existing ones.
- **`crates/store`**: the settings record of section 7.

Why the interface builds the line: it already owns the translations, the mention test, the block list, the muted conversations and the "which chat is this" knowledge for notifications; building the spoken line anywhere else would duplicate all of that. Why the engine checks again: text from the network is untrusted, and the last gate before the speech engine must not depend on the interface having done everything right.

### 8.5 Detecting a screen reader

What the systems tell an application:

- **Windows:** a system flag says "a screen reader is running" (set by NVDA, JAWS and Narrator). Reliable enough for a hint.
- **macOS:** the system says directly whether VoiceOver is on. Reliable.
- **Linux / FreeBSD:** the accessibility service of the desktop has a "screen reader enabled" flag that Orca sets. Available on desktops that run this service; otherwise unknown.
- **Inside the web view** nothing is detectable.

Because detection is not complete, it is used **only for the hint** (FR-22.45). The rule that prevents double reading (FR-22.44) does not depend on it.

### 8.6 Test hooks

A fake backend that is chosen with an environment variable (`MUMCORD_TEST_SPEECH=<file>`), compiled only into debug builds like the existing test hooks (`crates/engine/src/test_hooks.rs:1-5`). It writes one line per utterance to the file — text, voice, speed, volume, and whether it was finished, skipped or stopped — and "speaks" for a time that the test controls, so that queue behaviour can be tested. A second variable makes it report "not installed" and "no voice". Release builds ignore both.

## 9. Non-functional requirements

- **Real-time:** no speech code on the audio thread; no locks, allocation or I/O added to the audio path. Voice quality and latency are unchanged with Read aloud on (AC-22.21).
- **Responsiveness:** speech starts within 500 ms after a message arrives when nothing else is being spoken (measured to the "started" report; the system voice's own start time is not under Mumcord's control). Skip and Stop take effect within 200 ms.
- **Robustness:** every failure of the speech service ends in silence plus a visible state, never in an error dialog, a blocked interface or a crash. Calls to the system have timeouts.
- **Privacy:** FR-22.51 to FR-22.53. Local only; no text or names in logs.
- **Security:** all text and names are untrusted input: plain text only, no speech markup, hard length limits, flood limits (sections 4.5 and 4.7). An attacker in a channel can at worst cause a few short spoken sentences per 10 seconds for a user who turned the feature on, and the user stops them with one key.
- **Resources:** while Read aloud is off, no speech service is started and no connection to it is kept.
- **Platforms:** Linux, Windows, macOS; FreeBSD best effort (section 8.3).
- **Accessibility and theming:** section 5.8.

## 10. Build, packaging & release

- New crate `speech` in the workspace. One new Rust dependency on Linux and FreeBSD (`ssip-client-async`); on Windows and macOS only more features of crates that are already used. `cargo deny check` green; SBOM and third-party notices regenerated by the release process.
- **No new build tools and no new system libraries** on any build machine, because nothing is linked against Speech Dispatcher.
- **Packages:** Speech Dispatcher becomes an *optional* companion, never a requirement: `Suggests: speech-dispatcher` in deb, weak `Suggests` in rpm, an `optdepends` line in the AUR package (`packaging/aur/PKGBUILD:15`), a note in the FreeBSD package message. The AppImage bundles nothing for this feature.
- **Documents:** `PRIVACY.md` gets one sentence (text is handed to the local system speech service, nothing leaves the computer); the wiki page that says Mumcord has no text-to-speech is updated when Phase A ships; `CHANGELOG.md` gets an entry under "Added" in `[Unreleased]` with each phase.
- No signing or updater changes. On macOS and Windows no new permission prompt is expected; if the hands-on check (section 11.2) shows one, it is documented before release.

## 11. Acceptance criteria (verifiable in the running client)

### 11.1 Automatic, on Linux

All flows against the local test server (`testenv/`) with a second client (the test bot) that writes messages and joins or leaves, and with the **fake speech backend** (section 8.6). "Spoken" means: the fake backend recorded this utterance. No real voice and no Speech Dispatcher are needed.

- **AC-22.1** Fresh profile: Read aloud is off. The second client writes in the channel, writes privately, joins and leaves → nothing is spoken; sounds and notifications behave as before.
- **AC-22.2** Settings → Chat & Notifications shows the "Read aloud" card below "Notifications" (since 0.14.0, #1115: the last card of Settings → Chat) with the controls and defaults of section 5.1; settings search for "speech", "TTS" and "read aloud" finds it; the pointer in the Accessibility card jumps to it.
- **AC-22.3** Read aloud on, defaults: "see you in five" from Alex in the own channel is spoken as "Alex: see you in five"; with "Read the sender's name first" off, as "see you in five".
- **AC-22.4** A private message from Alex is spoken as "Alex, private: …"; with "Private messages" off it is not spoken while channel messages still are.
- **AC-22.5** "Only messages that mention me" on: the two chat options are disabled and keep their values; a channel message without a mention and a private message without a mention are not spoken; a message that mentions the user is spoken. Off again: the earlier behaviour returns.
- **AC-22.6** The user's own message, a message from a blocked person, a message from a locally muted person, a message in a muted conversation, a Mumbot message and messages loaded from history are not spoken.
- **AC-22.7** A message with bold text, a list and `<script>` content is spoken as its plain words only; a message containing speech markup (for example `<prosody rate="x-slow">` or `<break time="10s"/>`) is spoken as plain text and the recorded speed and volume equal the settings.
- **AC-22.8** "look at https://example.org/a/very/long/path?x=1 now" is spoken as "look at link now"; the address appears in no recorded utterance.
- **AC-22.9** A message that is only an image is spoken as "Alex sent an image."; a shared file as "Alex sent a file."
- **AC-22.10** A 2,000-character message: with "Shorten long messages" on, at most 300 characters plus "and more" are spoken, cut at a word boundary; with it off, at most 1,000 characters plus "and more".
- **AC-22.11** A person named with 60 characters and control characters is spoken with at most 32 plain characters; "heeeeeeey!!!!!!!!" is spoken as "heeey!!!"; eight emoji in a row are spoken as three.
- **AC-22.12** Queue: with a slow fake voice, eight messages from eight people arrive at once → the first is spoken, at most five wait, the oldest waiting ones are dropped; with the fake clock advanced by 31 seconds, waiting items are dropped unspoken.
- **AC-22.13** Flood: ten messages from one person within three seconds → three are spoken; after ten quiet seconds the next one is spoken again. The same text twice in a row is spoken once.
- **AC-22.14** Events: with the switch on, the second client joining and leaving the own channel is spoken as "… joined." and "… left."; five joins while one waits become "Several people joined or left."; joins in another channel are not spoken. With the switches on, a started screen share, a started watch party, a server broadcast, being moved and being kicked are spoken with the phrases of section 5.5; with the switches off, none are.
- **AC-22.15** Do Not Disturb on (Mumcord switch): nothing is spoken, a speaking item stops and the queue is empty; items from that time are not spoken after it is turned off; the quick-settings row shows "Silent while Do Not Disturb is on". "Test" still speaks.
- **AC-22.16** Deafened: nothing is spoken and the queue is emptied; undeafened: new items are spoken. Self-mute changes nothing.
- **AC-22.17** Notification sound and notification are unchanged by Read aloud: a private message is recorded by the sound test hook *and* by the fake speech backend.
- **AC-22.18** Skip in the pill stops the current item and the next one is spoken; Stop all empties the queue; the next new message is spoken again. The hotkey "Stop reading aloud" (default Ctrl+Shift+S with the window focused, and a user-assigned global key) does the same as Stop all.
- **AC-22.19** With the chat on screen: the message being spoken is highlighted and shows the pill; waiting messages show "Waiting to be read" with the count; both disappear when finished. Turning Read aloud on shows the notice with the assigned key.
- **AC-22.20** Unavailable: with the fake backend reporting "not installed", the main switch and the quick toggle are disabled with the text of section 5.4, the app starts and works normally, and "Check again" enables them after the fake reports "available". With "no voice", the second text is shown.
- **AC-22.21** Voice quality: the existing voice end-to-end test passes unchanged while a flood of messages is being read with the fake backend (no drop-outs, no added latency).
- **AC-22.22** Voice, speed and volume: choosing a voice of the fake backend, 1.5× and 40 % → the next recorded utterance carries exactly these; a stored voice that the backend no longer lists falls back to the default and the card says so. "Test" records the sample sentence.
- **AC-22.23** No double reading: with "Screen reader announcements" on and Read aloud on, a spoken chat message and a spoken join add no entry to the live region; with Read aloud off they do, as today.
- **AC-22.24** Privacy: after the whole test run, the application log contains none of the message texts and none of the names used by the tests.
- **AC-22.25** Translations: every shipped locale contains every new key, including the spoken phrases (the existing locale completeness check); with the app language set to German, a join is spoken with the German phrase.
- **AC-22.26** Card, quick toggle and pill are fully operable by keyboard, have the screen-reader names of section 5.8 and look correct in light and dark theme. Dark and light screenshots are committed to `docs/images/screenshots/`.
- **AC-22.27** Settings from before this feature load without error and have Read aloud off; turning it off and on keeps all options.

### 11.2 By hand, with real voices

Automatic tests cannot hear. These checks are done once per phase on each system and recorded in the pull request.

**Linux (Speech Dispatcher installed, one desktop with PipeWire):**

- [ ] The voice list shows the system's voices; "Test" is audible with the chosen voice; speed and volume audibly change.
- [ ] A real chat message and a join are read; Skip and Stop all stop the voice at once.
- [ ] With Speech Dispatcher installed but not running, turning Read aloud on starts it and the first message is read.
- [ ] On a system without the `speech-dispatcher` package (AppImage on a minimal installation): Mumcord starts, the switch is disabled with the reason; after installing the package, "Check again" enables it without a restart.
- [ ] While two people talk, a message is read over them and their voices have no drop-outs.
- [ ] With Orca running: the hint appears; a message is heard once, not twice.

**Windows 10 and Windows 11:**

- [ ] Voice list shows the installed Windows voices with their languages; "Test" is audible; speed and volume work across the whole range.
- [ ] Chat message, private message and join are read; Skip, Stop all and the hotkey (default with the window focused, and a global key while a full-screen game has the focus) stop the voice.
- [ ] The voice comes out of the Windows default output device.
- [ ] Do Not Disturb following Windows' own Do not disturb silences Read aloud.
- [ ] With NVDA or Narrator running: the hint appears; a message is heard once.
- [ ] No network traffic is caused by reading (checked once with the system's resource monitor or a firewall prompt tool).
- [ ] Installer and portable build both work; no new permission prompt.

**macOS (current and oldest supported version, Intel and Apple silicon where available):**

- [ ] Voice list shows the installed macOS voices; "Test" is audible; speed 0.5× and 2.0× are understandable and clearly different.
- [ ] Chat message, private message and join are read; Skip, Stop all and the hotkey stop the voice.
- [ ] No permission prompt appears; if one does, it is documented.
- [ ] With VoiceOver on: the hint appears; a message is heard once.
- [ ] The signed and notarised build behaves like the development build.

**FreeBSD 15 (best effort):**

- [ ] With the `speech-dispatcher` package and a voice installed: "Test" and a chat message are audible.
- [ ] Without it: the switch is disabled with the reason.

**All systems:**

- [ ] Speakers instead of a headset: note whether the other side hears the read-aloud voice, with and without the system echo reference of spec 20.
- [ ] A message in another language than the voice, emoji and a very long message sound acceptable.

## 12. Decision log

The first five rows answer the five design questions from the issue.

| Topic | Decision | Reason in one line |
|---|---|---|
| **Issue Q1** — Settings group: Notifications or Accessibility? | **Chat & Notifications** (as drawn), plus one pointer line in the Accessibility card | It is one more way to be told about messages and belongs next to the other choices; the pointer serves people who look under Accessibility |
| **Issue Q2** — Does Do Not Disturb silence Read aloud? | **Yes, completely**, including joins and leaves and the followed system state | "Do Not Disturb" must mean quiet; a talking computer is the most disturbing notification there is |
| **Issue Q3** — Shortcut to stop reading | **Yes**: hotkey action "Stop reading aloud", default Ctrl+Shift+S, assignable as a global key | The key is free today; a full-screen player needs a way to stop without the mouse |
| **Issue Q4** — Voices: system only, no cloud | **Confirmed.** Only voices installed in the operating system; nothing bundled, nothing downloaded, no network | Privacy, no cost, no licence questions, works offline |
| **Issue Q5** — "Only mentions" replaces the two chat options | **Confirmed as drawn**: the two options are disabled and keep their values | One clear rule instead of combinations nobody can predict |
| Reversal of "no text-to-speech" | Spec 01 FR-1.27, AC-1.24 and Q3.8 are superseded for opt-in Read aloud | Accessibility and parity with the original client; off by default keeps Mumcord quiet |
| Default | Off | Nobody is surprised by a talking app |
| Which chat | Own channel and private messages; other channels only on a mention | The conversations the user is actually in |
| On screen or not | Read in both cases | The point is not having to look |
| Own messages | Never | The user knows what they wrote |
| Events | Joins/leaves (on), share/party start (off), server and system messages (off); three switches as drawn | Useful ones first; everything chatty stays out |
| Other people's mute/deafen, talking, recording | Not read | Too frequent, or no such event exists |
| Notification sounds | Unchanged, Read aloud is in addition | No hidden coupling; the per-event sound switches already exist |
| Deafened | Silent, queue emptied | Same rule as the sounds: deafen means quiet |
| While people talk | Read immediately over the voices; no waiting, no lowering | Waiting can take minutes; lowering is a separate, larger function |
| Queue | One at a time, 5 waiting, 30 seconds maximum age, oldest dropped | Speech must stay close to the moment |
| Flood protection | 3 per person per 10 seconds, duplicates once, join bursts merged | A spammer must not be able to make the computer talk non-stop |
| Text | Plain text only, no speech markup, "link" instead of addresses, "image" / "file" | Untrusted input; addresses are unreadable aloud anyway |
| Long messages | 300 characters then "and more"; never more than 1,000 | Mockup; the hard limit is a safety rule |
| Names | Display name, plain, 32 characters, can be switched off | Names can be abusive; the user decides |
| Emoji | Left to the system voice, at most three in a row | Simple, and the voice knows its language |
| Bots and plugins | Not read | Machine messages would dominate |
| Voice and language | One chosen voice, default "System default", no language detection | Simple and predictable; detection is unreliable on short chat lines |
| Speed and volume | 0.5× to 2.0×, 0 to 100 %, own volume | Mockup; the system plays the voice, so it needs its own volume |
| Output | Played by the system on its default device, not mixed into Mumcord | The only way that works on Linux; no risk for voice quality |
| Echo | Covered by the system echo reference (spec 20), not here | One solution for all other sound of the computer |
| Library | Own thin backends; not the `tts` crate | `tts` would stop Mumcord from starting without the Linux library, has no FreeBSD support and duplicates dependencies |
| Linux | Speech Dispatcher through its socket, optional package | No bundled library; missing service is a clean "disabled" state |
| FreeBSD | Same backend, best effort | Same code; not a release gate |
| Screen readers | Mumcord never announces what it also reads; detection only for a hint | Works without relying on incomplete detection |
| Missing speech service | Switch disabled with the reason and "Check again" | Never an error, never a failed start |
| Where the line is built | Interface builds it, engine enforces the limits again | Reuses notification knowledge; two gates for untrusted text |
| Tests | Fake backend that records utterances; real voices by hand | Everything except "is it audible" is automatic |

## 13. Open points & risks

Open questions. Each has a recommended default; building starts on the defaults and only changes if the answer differs.

- **Q1 — "Only mentions" and private messages.** Default: **as drawn** — with "only mentions" on, a private message is read only if it mentions the user. Alternative: private messages always count as addressed to the user and are still read; that needs a different helper text than the mockup's.
- **Q2 — Deafened: silent or still reading?** Default: **silent**, like the sounds. Alternative: keep reading while deafened, for people who deafen to concentrate on the chat; then deafen and Do Not Disturb would behave differently.
- **Q3 — Followed and listened channels.** Default: **not read**, only mentions from there. Alternative: a fourth chat option "Chat in channels I follow".
- **Q4 — A second hotkey for "Skip".** Default: **no**; one key (Stop all) plus the Skip button. Alternative: add "Skip the message being read" as a second hotkey action.
- **Q5 — Lower other people's voices while reading.** Default: **no, not in this feature.** Alternative: a later option like the existing "Lower video sound while people talk", in the other direction.
- **Q6 — Bot and plugin messages.** Default: **never read.** Alternative: a seventh option "Messages from bots", off by default.
- **Q7 — Links: "link" only, or with the site name ("link to example.org")?** Default: **"link" only** — shortest and safest. Alternative: speak the host name, limited in length.
- **Q8 — Screen-reader announcements while Read aloud is on.** Default: **suppress the duplicates** (FR-22.44). Alternative: keep announcing everything, for people who read the chat on a braille display while listening; then spoken twice for everyone else with a screen reader.
- **Q9 — Mumcord's own mute/deafen and other people's mute state as spoken events.** Default: **no.** Alternative: a later switch "My own mute and deafen" for people who do not hear the difference between the two sounds.
- **Q10 — Output device.** Default: **system default device, stated in the card.** Alternative (Windows and macOS only, later): play through Mumcord's chosen device; Linux could not follow.

Risks and notes:

- **Speech Dispatcher differs between distributions**: socket location, automatic start and available voices vary; older versions report fewer details about voices. Phase A starts with a short check on three distributions (Debian/Ubuntu, Fedora, Arch) before the settings card is built. If automatic start does not work somewhere, the state is "not found" with the install hint — never a failure.
- **Voice quality on Linux** depends on the installed voice (`espeak-ng` sounds robotic). Mumcord cannot improve this and says where voices come from.
- **Windows voice list**: the API lists the voices Windows offers to applications; some newer "natural" voices are reserved for Windows' own reader. Mumcord shows what it gets.
- **macOS**: rate values are not linear; the mapping of 0.5× to 2.0× is tuned by ear in the hands-on check. Whether the oldest supported macOS version behaves the same is part of that check.
- **Emoji and mixed languages** sound different on every system; accepted.
- **Echo with speakers** until spec 20 is used (section 6); documented in the card footnote and the wiki.
- **Abuse:** someone can write offensive text that is then spoken aloud in the user's room. Limits reduce the amount, not the content. The user's tools are the same as for chat: block, local mute, "only mentions", the stop key. This is stated in the wiki text.
- **`ssip-client-async`** is a small project. It is used behind Mumcord's own interface, so replacing it with a small own client changes one file.
- The mockup is a proposal for wording and layout; section 5.7 lists every place where this specification differs.

## 14. Phasing

Each phase is one pull request to `milestone/0.11.0`, usable on its own, with its acceptance criteria and the hands-on checks of section 11.2.

**Phase A — speech layer and chat messages.**
The `speech` crate with the Linux, Windows, macOS and fake backends; availability states and "Check again"; the settings record; the reader with queue, limits, flood rules, Do Not Disturb and deafen; text preparation; the settings card (all controls except the three event switches, which appear in Phase B); the quick toggle; reading chat messages (own channel, private, only mentions); no double announcement for chat messages; package hints. Acceptance: AC-22.1 to AC-22.13, AC-22.15 to AC-22.17, AC-22.20 to AC-22.27 (for what exists in this phase).

**Phase B — events, hotkey and the reading state in the chat.**
The three event switches and their phrases; burst merging; the hotkey action with its default; the highlight, the pill with Skip and Stop all, the waiting lines; the "is on" notice; no double announcement for joins and leaves. Acceptance: AC-22.14, AC-22.18, AC-22.19, and AC-22.23 for events.

**Phase C — polish.**
Screen-reader detection and hint; the pointer in the Accessibility card; FreeBSD check and package note; tuning of speed mapping and phrases after the hands-on checks; `PRIVACY.md` and wiki texts; human translation pass for the spoken phrases; decisions on the open questions that came back with a different answer.

## 15. Impact on the roadmap

None on epics. Standalone feature in milestone 0.11.0, listed in the spec index of `specs/roadmap.md`. It changes one recorded foundation decision (section 1.1): text-to-speech exists from now on, opt-in and off by default.
