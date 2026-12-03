# Mumcord · Feature 27 – Emoji picker and message reactions · Specification

> Status: Draft for product-owner review (open questions in section 13, each with a default so building can start) · As of: 2026-12-03
> Sources: issue #991 ("Emoji picker and message reactions") with the approved mockups (six screens, dark and light, interactive HTML in the gist linked there), the decisions listed under them, and the product decisions comment (reactions never notify; the original Mumble client sees nothing; a bundled emoji set; reactions in private chats too).
> Builds on: `specs/16-history-sync-v2-specification.md` (message reference FR-16.24 … FR-16.26, changes list FR-16.31, access rules FR-16.42, change log FR-16.48 … FR-16.51), `specs/21-edit-delete-messages-specification.md` (hidden notices `mumcord.msgedit`, trust rule section 4.3, live matching FR-21.13, private changes for offline partners FR-21.32), `specs/01-foundation-specification.md` (chat, locales, accessibility), `specs/12-ssd-write-reduction-specification.md` (write rules). All decisions there stay valid unless section 14 lists an amendment.
> Numbering: file number 27 → requirement IDs `FR-27.x`, acceptance criteria `AC-27.x`, decisions `QA-27.x`, open questions `OQ-27.x`, requirements on mumbot `MB-27.x`. Base branch: `milestone/0.12.0`.

## 1. Goal & context

Today there is no way to pick an emoji in the chat, and no way to answer a message with a quick 👍 without writing a new message. People who come from Discord, Slack or similar apps expect both. This feature adds two things:

- an **emoji picker** in the message field, plus **`:` suggestions** while typing (`:thu` → 👍), with one **bundled emoji set** that looks the same on every computer, also in the messages themselves;
- **reactions**: small emoji chips with a count under a message, added and removed with one click, with a tooltip that says who reacted.

Emoji in the text of a message are ordinary Unicode characters, so the original Mumble client and older Mumcord versions see them as they always did. Reactions are different: Mumble has no such thing. Like edits and deletions (spec 21), a reaction travels as a **hidden notice between Mumcord programs**, and people who were offline get it later through the **changes list of history sync** (spec 16), from other Mumcord clients or from the history bot (mumbot). The same consequences as in spec 21 shape the design:

- **Nothing on the server.** No server plugin, no configuration, standard Mumble servers only.
- **Nothing for others.** The original Mumble client and Mumcord versions before this feature see no reaction and no stray text (product decision: no text fallback).
- **Trust.** Nothing in chat is signed. A person can only add or remove their **own** reactions, and a receiving client checks that against the certificate the Mumble server reports for the sender.

In one sentence for the product view: **you can pick emoji comfortably and they look the same everywhere; you can react to any message in channel and private chats; everyone on Mumcord sees the reactions live or after being offline; nobody is ever notified about a reaction; and nobody can react in someone else's name.**

### 1.1 What exists today (verified on the base branch)

| Topic | Today | Where |
|---|---|---|
| Emoji input | None. People type emoji with the system's emoji panel or paste them; they are sent as Unicode text | `ui/src/features/chat/Composer.tsx` |
| Message field | A plain `textarea`, so it can only show characters in a font, never pictures | `Composer.tsx:812` |
| Inline suggestion menus | `@` people (`MentionPicker.tsx`) and `#` channels (`ChannelMentionMenu.tsx`): a listbox above the field, the field keeps focus (`aria-activedescendant`) | `ui/src/features/chat/MentionPicker.tsx:1-6` |
| Icon row of the message field | Apps, attach, image, GIF; the GIF picker opens as a popover | `Composer.tsx`, `GifPicker.tsx` |
| Message actions | Hover row and context menu: Reply; on own messages also Edit and Delete (spec 21) | `ui/src/features/chat/MessageList.tsx` (`canReply`, `ownActions.ts`) |
| How emoji are drawn | With whatever colour emoji font the operating system has. Linux systems without one show empty boxes or black-and-white shapes | platform WebViews |
| Emoji knowledge in code | Only a pattern that shortens long emoji runs for read-aloud | `ui/src/features/readAloud/spokenLine.ts:27` |
| Copying chat text | A helper builds clean plain text from a selection | `ui/src/features/chat/selectionText.ts:1-8` |
| Hidden notices between Mumcord clients | Mumble plugin data such as `mumcord.msgedit` (spec 21): one Bovnar document `v, t, c, m{k,ts}, now, at, rev, b, qk` in the slice envelope of history sync; sent only to sessions that announced the hello feature | `crates/engine/src/msgedit/wire.rs:1-39` |
| Hello features | 16 names, last one `msgedit`; append-only; a receiver now keeps up to 64 | `crates/engine/src/mumcord.rs:41-62` |
| Rate limit of change notices | 0.5 per second with a burst of 10 per sender | `crates/engine/src/msgedit/mod.rs:35-37` |
| Message reference | 16-byte key over channel, author and normalized text, plus send time; also for private chats (`private`) | spec 16 FR-16.24 |
| Change log of history sync | Table `history_change` (kinds `edit` and `del`, enforced by a `CHECK`), sequence numbers from `history_change_epoch`, deletion markers in `history_tombstone` | `crates/store/src/db.rs:825-870` |
| Small per-profile lists in the store | GIF favourites with last-used time | `db.rs:186-197`, `ui/src/features/chat/favorites.ts:1-5` |
| Bundled fonts | Two UI fonts from npm (`@fontsource-variable/…`, OFL-1.1) | `package.json:23-24` |
| Licence checks | `cargo deny` allow list for Rust crates; an allow list for npm packages (includes `OFL-1.1`, not CC-BY); other components are listed by hand in `licenses/native.json` and land in `THIRD_PARTY_NOTICES` | `deny.toml:38-57`, `scripts/generate-notices.sh:19-20`, `scripts/notices.js` |
| Locales | 27 shipped languages under `ui/src/locales/<lang>/`, including Klingon (`tlh`) | `ui/src/locales/` |
| Tests | End-to-end tests with two clients against the local test server; live engine tests drive mumbot test bots | `e2e/specs/chat/`, `testenv/` |

## 2. Scope

### 2.1 In scope

- An emoji button in the message field with a picker: search, ten category tabs including "Recently used", a 9-column grid, a preview footer and a skin-tone choice (mockup 1).
- `:` suggestions in the message field, built on the existing `@`/`#` menu (mockup 2).
- One bundled emoji set, with names and search keywords for every shipped language, used in the picker, the suggestions, reactions and the text of chat messages.
- Reactions on messages in channel chats and private chats: the React action and quick row (mockup 3), chips (mockup 4), the who-reacted tooltip and a "View reactions" list (mockup 5), edited, deleted and crowded messages (mockup 6).
- The hidden live notice for reactions and the rule by which a receiver believes it.
- Catching up after being offline through the changes list of spec 16, and the requirement list for mumbot (section 10.1).
- Local storage, including a store migration.

### 2.2 Out of scope / later

- Custom emoji (server or user uploads), animated emoji, stickers.
- Larger display of messages that consist only of emoji ("jumbo emoji").
- Removing other people's reactions as an admin or moderator (same reason as spec 21: a client cannot check someone else's rights).
- Notifications of any kind for reactions (product decision, no setting).
- A text fallback for the original Mumble client (product decision).
- Bundled emoji in places outside the chat area (server list, channel tree, user comments, settings, operating-system notifications, the window title) and in the message field itself (FR-27.15).
- Per-emoji skin tones (one person-wide choice only), and gender variants beyond what Unicode lists as separate emoji.
- Mobile UI. The engine parts arrive with the shared engine.

## 3. Roles & permissions

| Role | Action | Enforced by |
|---|---|---|
| Person with a certificate | Add and remove their own reactions on any message they can see | The own client offers it; **every receiving client checks** that the notice comes from the session whose server-reported certificate is the reactor (FR-27.32) |
| Guest without a certificate | The same, but only live, only while connected, and never passed on (FR-27.35) | Receiving clients, by the sender's session |
| Any other user, a history holder, the bot | Pass on reactions they saw themselves. They can never add or remove a reaction in someone else's name over the live channel, and what they pass on never overrides what a receiver saw itself (FR-27.34) | Receiving clients |
| Author of the message | Nothing special: cannot remove other people's reactions | — |
| Admins and moderators | Nothing new | — |
| Mumble server admin | Nothing new. The server forwards plugin data it does not interpret | Standard Mumble server |

No ACL, group or permission bit is added or needed.

## 4. Functional requirements

### 4.1 The bundled emoji set and its data

- **FR-27.1** **Emoji set: Noto Color Emoji by Google** (recommendation, comparison in section 8.1). Mumcord bundles the Noto emoji **as pictures** (PNG at 72 × 72 pixels), not as a font, because no colour emoji font format is drawn by all three WebViews Mumcord runs in (section 8.1). Country and region flags come from the waved flag drawings in the same project, turned into pictures of the same size by the build script.
- **FR-27.2** **Which emoji.** Mumcord offers the fully-qualified emoji of Unicode's `emoji-test.txt` for one pinned **Emoji version**: the newest version that both the Noto release and the CLDR release used cover completely. At the time of writing that is Unicode/Emoji 18.0 (Noto release `v2026-09-24-unicode18_0`) with CLDR 49. Components (skin-tone and hair swatches on their own) are not offered as emoji. The order inside a category is the order of `emoji-test.txt`.
- **FR-27.3** **Names and search keywords per language** come from the CLDR annotations (`annotations` and `annotationsDerived`, which also covers skin-tone variants and flags) of the pinned CLDR release, for every shipped locale. A language without CLDR data, or an emoji without a name in that language, falls back to English for that emoji. Klingon (`tlh`) has no CLDR data and uses English throughout. Search always matches the English names and keywords too, so "thumbs" works in every language.
- **FR-27.4** **Shortcodes** (the `:thumbs_up:` form shown in the picker footer, the suggestions and the tooltip) are the English CLDR short name in lower case with spaces and punctuation turned into `_` (`thumbs up` → `thumbs_up`, `call me hand` → `call_me_hand`). On top of that, a short alias list kept in the repository (at most about 100 entries, written by us) maps the codes people know from other apps to the same emoji, for example `:+1:`, `:thumbsup:`, `:heart:`, `:joy:`, `:tada:`, `:fire:`. Shortcodes are the same in every language. *Why:* a code built from the CLDR name needs no other source and no other licence; the alias list keeps muscle memory from other apps working.
- **FR-27.5** **Data build.** A script in `scripts/` reads the pinned `emoji-test.txt`, the CLDR JSON release and the Noto pictures, and writes: one compact emoji list (sequence, category, order, skin-tone support, English name, shortcode), one names-and-keywords file per locale, and the pictures. The script runs when the pinned versions are raised (about once a year, after Unicode's release), not on every build; its output is committed so builds stay offline and reproducible. The versions in use are written into the generated files and shown in "About → Third-party notices".
- **FR-27.6** **Loading.** The emoji list and the English names load with the chat; the names of the current language load when the picker or the suggestions are first used, and again when the language changes. Pictures load only when they are drawn and are then cached by the WebView.
- **FR-27.7** **Licences.** The Noto pictures and the flag drawings, the CLDR data and `emoji-test.txt` are recorded as components in `licenses/native.json` with their licence texts, so they appear in `THIRD_PARTY_NOTICES` and the About window. No npm package and no Rust crate is added for emoji data, so the npm allow list and `cargo deny` stay unchanged (section 8.1 lists the licences).

### 4.2 The emoji picker (mockup 1)

- **FR-27.8** **Opening.** An emoji button (smiley icon) sits in the icon row of the message field right after GIF. It opens the picker upward, anchored to the button, as a popover that does not shift the layout. The same picker opens from "More" in the reaction quick row and from the "+" chip (section 4.5), then anchored there.
- **FR-27.9** **Layout.** From top to bottom: a search field ("Search emoji"), ten category tabs (Recently used, Smileys & emotion, People & body, Animals & nature, Food & drink, Activities, Travel & places, Objects, Symbols, Flags), one scrolling grid of 9 columns with a heading per category, and a footer that shows the focused or hovered emoji large with its name and shortcode, and on the right the six skin-tone swatches. The active tab follows the scroll position; a tab click scrolls to its category.
- **FR-27.10** **Recently used** shows up to 18 emoji (two rows), most recent first, from the person's use in the message field and in reactions. It is empty on a new profile and then hidden. It is stored per profile in the local database (`emoji_usage`, section 7), never synced, and survives a restart.
- **FR-27.11** **Skin tones.** One choice for the whole profile: none (yellow) or one of the five Fitzpatrick tones. It is applied to every emoji that supports a tone, in the picker, the `:` suggestions, the quick row and recently used. It is stored in the local settings of the profile and never sent anywhere. Emoji that combine two people get the same tone for both.
- **FR-27.12** **Search** matches, in this order: shortcode prefix, a word of the name starting with the query, a keyword starting with the query; in the current language and in English; case and accents ignored. Results replace the grid in one "Search results" section, at most 90 (ten rows). With no hit: "No emoji found". Clearing the search returns to the scroll position before.
- **FR-27.13** **Keyboard** (as the mockup states): when the picker opens, focus is on the first emoji of the first section. Arrow keys move in the grid across section headings; Home and End go to the first and last emoji; Page Up and Page Down move by a screen. Enter inserts the emoji and closes the picker; Shift+Enter inserts and keeps it open. Typing a letter moves focus to the search field with that letter. Tab cycles search → category tabs → grid → skin tones. Esc closes the picker (first clears a search) and returns focus to the message field. Mouse: click inserts and closes, Shift+click inserts and keeps it open.
- **FR-27.14** **Inserting** puts the emoji (with the chosen tone) at the caret of the message field, replacing a selection, as Unicode text. Emoji are sent as part of the normal message text, so the original Mumble client sees them as characters.
- **FR-27.15** **The message field** is a plain text field and shows emoji in the system's emoji font, not in the bundled pictures (see OQ-27.3 for Linux without a colour emoji font). Once sent, the message shows the bundled pictures (FR-27.20).

### 4.3 `:` suggestions (mockup 2)

- **FR-27.16** The suggestion list opens when the person types `:` followed by **at least 2 letters**, and the `:` starts a word (at the start of the field or after a space or line break). It does not open inside a code span or block, after a digit (`10:30`), or inside a link.
- **FR-27.17** It reuses the existing `@`/`#` menu: heading "Emoji matching :thu", up to 5 rows with the emoji, its name with the matched part highlighted, a matched keyword in brackets when the match came from a keyword ("cloud with lightning (thunder)"), and the shortcode on the right; the hint line "↑↓ choose · Tab or Enter insert · Esc close". Order: as FR-27.12, then by the person's own use, then Unicode order. The skin tone of FR-27.11 is applied.
- **FR-27.18** Tab or Enter replaces `:` and the typed letters with the emoji character itself, never with the code. Esc closes the list and keeps the typed text; it stays closed until the next `:`. Typing a full shortcode with its closing colon (`:thumbs_up:`) replaces it with the emoji at once, even with the list closed. A shortcode that matches nothing stays as typed text.
- **FR-27.19** Inserting through the list counts as use for "Recently used".

### 4.4 Emoji in message text

- **FR-27.20** **One look everywhere in the chat** (recommendation, QA-27.4). Emoji in the text of chat messages are drawn with the bundled pictures, so a message looks the same on Windows, macOS and Linux and in the picker, the chips and the text. This covers message bodies, reply headers, link-preview titles in the chat, the last-message preview in the private chat list, and the names of people and channels inside chat messages and mention chips. Other places listed in section 2.2 keep the system font for now.
- **FR-27.21** **How.** After sanitizing (unchanged), a pass over the text nodes replaces each emoji grapheme that is in the bundled set with an `<img>` that has the class `emoji`, the size of the surrounding text (about 1.25 em, aligned to the text), `draggable="false"`, the localized emoji name as its accessible name, and the emoji character in a data attribute. Emoji not in the bundled set (newer than the pinned version) stay as text in the system font. Text inside code spans and code blocks is not changed. The pass never adds pictures from outside the app: the source is always the app's own bundled asset.
- **FR-27.22** **Copying** a selection gives the emoji characters, not picture names: `selectionText.ts` takes the data attribute of emoji pictures. Searching messages (spec 16 phase D) and read-aloud (spec 22) work on the stored text and are unaffected.

### 4.5 Reactions: what a person can do

- **FR-27.23** **React** is offered on every message the person can see in a channel or private chat that was sent successfully and is not deleted or hidden (spec 21 FR-21.19): own messages, other people's messages, messages from people on the original Mumble client, and messages that arrived through history sync. It is not offered on system lines, on a message whose send is pending or failed, or while the client is not connected to that server (then the chips stay visible but cannot be clicked; their tooltip adds "You are not connected.").
- **FR-27.24** **Quick row.** React opens a row of six emoji plus "More" (mockup 3). The six are the person's **most-used reaction emoji** (by count, then most recent); until six have been used, the defaults 👍 ❤️ 😂 😮 😢 🎉 fill the row. The skin tone of FR-27.11 is applied. An emoji the person already reacted with is tinted; picking it again removes the reaction. "More" opens the full picker in the same place; picking an emoji there reacts and closes it.
- **FR-27.25** **Chips.** Clicking a chip adds the person's reaction with that emoji, or removes it if they already reacted with it. The "+" chip, shown on hover or keyboard focus of the message, opens the picker for a new emoji.
- **FR-27.26** **One reaction per emoji per person.** A person can react to one message with several different emoji, but each emoji counts once per person. An emoji with a skin tone is a different emoji from the same one without (👍 and 👍🏽 are two chips).
- **FR-27.27** **Emoji form.** A reaction carries one emoji as its Unicode sequence, normalized to its fully-qualified form (❤ and ❤️ are the same reaction). Only one emoji per reaction: a string of letters, two emoji, or text is refused.
- **FR-27.28** **No time limit.** Old messages can still get reactions, as long as they are stored.
- **FR-27.29** **Optimistic display.** The own reaction shows at once. While the person clicks the same chip quickly, the client waits 1 s after the last click and then sends only the final state; if the final state is what was last sent, nothing is sent.

### 4.6 Identity and trust

- **FR-27.30** **Which message.** A reaction names its message with the **message reference** of spec 16 (FR-16.24) of the message **as originally sent**, also after edits (spec 21 FR-21.12: the client matches against `orig_ref_key` when set, else `ref_key`). For private chats the conversation part is `private`, as in spec 21 FR-21.11.
- **FR-27.31** **Matching a live notice** works as spec 21 FR-21.13: among the stored messages of that conversation with that key, the one nearest to the expected time wins and must lie within 5 s; the notice carries the reactor's clock (`now`) and the send time, so different clocks still match. A reaction whose message the client does not hold is kept (`chat_reaction`, section 7) and shown when the message arrives, for example through history sync.
- **FR-27.32** **Who reacted is the sender.** A live notice never names the reactor: the reactor is always the session that sent it, identified by the certificate hash the Mumble server reports for that session (`cert:<hash>`), or for a guest by session (FR-27.35). So a notice can only ever add or remove the sender's own reaction; there is nothing to forge in it.
- **FR-27.33** **First-hand reactions** are those from a live notice, and those from a `changes` answer whose holder's certificate equals the record's `by`, that is, from the reactor's own client on any device (as spec 21 FR-21.17). They are applied in full.
- **FR-27.34** **Second-hand reactions** are records from any other holder, including the bot. The rule of spec 21 carries over: *hearsay may replace hearsay, never what you received yourself.*

  | The receiver holds, for this reactor, message and emoji … | Second-hand "added" | Second-hand "removed" |
  |---|---|---|
  | a first-hand state | Ignored | Ignored |
  | a second-hand state | Applied if its time `at` is newer | Applied if its time `at` is newer |
  | nothing | Applied, stored as second-hand with the holder's name | Stored as "removed", so an older "added" from elsewhere cannot bring it back |

  Second-hand reactions count in the chips and their names appear in the tooltip like others; the tooltip adds one line naming the holder (section 5.4). A first-hand record that arrives later for the same reactor, message and emoji replaces the second-hand state. *Why:* the worst a dishonest holder can do is show a reaction under someone's name to people who were not there to see the truth, and the tooltip names who said so. A reaction is a small statement, which is why second-hand reactions are shown at all rather than held back as edits are.
- **FR-27.35** **Guests without a certificate** are known by name only. Their reactions are accepted only as live notices from the session itself, are stored with the guest's name, are never written to a change log and never accepted second-hand. A guest can remove only reactions made in the current connection.
- **FR-27.36** **The same certificate on two devices** is the same person: reactions from either device are that person's, both devices show them as own and either can remove them. If both change the same reaction at once, the later `at` wins; on a tie, "removed" wins.
- **FR-27.37** **Blocked people.** Notices from a blocked sender are dropped before the feature sees them (as every plugin data). Reactions of a person stored before they were blocked are not counted or named while the block lasts.
- **FR-27.38** **Refused notices** are counted, never shown: blocked sender, malformed or oversize, unknown higher version, not one emoji (FR-27.27), over a limit of section 4.8, or for a deleted message (FR-27.50).

**The abuse cases, plainly.**

| Attempt | Result |
|---|---|
| Someone sends a live notice to make it look as if Anna reacted | Impossible: a live notice always counts as the sender's own reaction |
| Someone removes Anna's reaction over the live channel | Impossible for the same reason |
| A history holder invents "Anna reacted 👎" | Shown only to people who hold no first-hand state for it, with the holder named in the tooltip; replaced when Anna's own client reports otherwise |
| A history holder hides Anna's reaction with an invented "removed" | Only for people who did not see the reaction themselves; corrected by Anna's own client |
| Someone floods reactions | Rate limits of FR-27.46; the cap of 20 different emoji per message and 10 per person keeps a message readable |

### 4.7 Live notices

- **FR-27.39** Reactions travel as Mumble plugin data with the new data id `mumcord.react`, envelope and layout version `v: 1`, following `mumcord.msgedit` exactly (one Bovnar document in the slice envelope of FR-16.22; usually one slice). The document:

  | Entry | Meaning |
  |---|---|
  | `v` | Layout version, `1` |
  | `t` | `"add"` or `"rm"` |
  | `c` | Channel key as in FR-16.24; absent for a private chat |
  | `m` | The message reference `{k, ts}` of the original (FR-27.30) |
  | `now` | The reactor's clock when the notice is sent (FR-27.31) |
  | `at` | When the reaction was added or removed (reactor's clock) |
  | `e` | The emoji, UTF-8, fully-qualified, at most 64 bytes |

  Unknown entries are ignored; a higher `v` is dropped; size and shape are checked before decoding, as in `msgedit/wire.rs`.
- **FR-27.40** **Receivers** of a channel notice: every session that currently receives that channel (is in it or listens to it) and announced the hello feature `react`. Of a private notice: every session of the partner's certificate that announced it. In both cases also the reactor's other sessions with the same certificate. The notice is addressed to these sessions only, never broadcast, so the original Mumble client and older Mumcord versions receive nothing (FR-27.58).
- **FR-27.41** **Hello feature** `react`, appended as the 17th name of `FEATURES` (append-only; the receiving limit is already 64, spec 21 FR-21.25b). It tells the sender whom to address and tells holders whom to give reaction records (FR-27.55).
- **FR-27.42** There is no acknowledgement. A reaction counts as sent when it was handed to the server while connected; the change log (section 4.10) covers people who were not there.

### 4.8 Limits

- **FR-27.43** **20 different emoji per message** (hard cap). A receiver ignores a reaction that would create a 21st different emoji on a message, and the own client does not offer it: at the cap only existing chips can be added to, the quick row and picker show other emoji disabled with the tooltip "This message already has 20 different reactions." Because clients may learn of reactions in a different order, two clients can in rare cases disagree about which emoji made it under the cap; that is accepted.
- **FR-27.44** **10 different emoji per person per message.** Further reactions by the same person on that message are ignored by receivers and not offered by the own client ("You can use up to 10 different reactions on one message."). *Why:* one person alone cannot fill the 20 slots.
- **FR-27.45** **Display:** the first **10 chips** are shown; then a "+N" chip (N = the number of further chips) that shows the rest in place when activated, and "Show fewer" to fold them again (mockup 6). Chips wrap in narrow windows (mockup 4).
- **FR-27.46** **Rate limits.** A receiver accepts from one sender at most 2 reaction notices per second with a burst of 20; more are dropped and counted. The own client applies the same limit to itself and queues the excess, after the merging of FR-27.29, so an honest person clicking quickly loses nothing. Reaction notices share the outgoing plugin-data budget with the other features and stay below the server's plugin-message limit.

### 4.9 Edited and deleted messages (mockup 6)

- **FR-27.47** **Edited messages keep their reactions**, even when the meaning changed. Chips carry no marker. This works because reactions name the original reference (FR-27.30).
- **FR-27.48** **Deleted messages** show only the placeholder of spec 21: no chips, no React action, no "+" chip.
- **FR-27.49** When a message is deleted with the author's confirmation (spec 21 FR-21.17), the client erases its stored reactions in the same transaction, together with the reaction records of that message in its own change log (FR-27.53).
- **FR-27.50** Reactions that arrive later for a deleted message (it matches a deletion marker of spec 16 FR-16.51 or a local placeholder) are dropped and never stored or passed on.
- **FR-27.51** A message **hidden** on a second-hand deletion (spec 21 FR-21.19) shows no chips and offers no React while hidden; its reactions are kept and appear again if the viewer uses "Show message", or are erased when the author's client confirms the deletion.

### 4.10 Private chats, history sync and the bot

- **FR-27.52** **Private chats** have reactions too (product decision). They are never part of history sync and never reach the bot. To reach a partner who is offline, the reactor's client keeps the reaction and sends it as a live notice the next time a session with the partner's certificate and `react` is online, for up to 30 days, once, as spec 21 FR-21.32 does for changes. Only the final state is sent.
- **FR-27.53** **Change log.** Every client writes first-hand reactions in channels into its change log: its own, and those it received live from the reactor in channels it receives, whether or not it holds the message. One record per message, reactor and emoji: a newer state replaces the older record with a new sequence number. A record "added" is kept as long as the message could be kept by the holder; a record "removed" is kept for 90 days. Guest reactions and second-hand reactions are never logged.
- **FR-27.54** **Record format** in the `changes` answer of FR-16.31: `{q: <sequence>, t: "react", m: {k, ts}, at: <ms>, by: <certificate hash of the reactor>, e: <emoji>, on: <1 added, 0 removed>}`. Records of all kinds share one sequence per holder, so the cursor of FR-16.49 covers them.
- **FR-27.55** **Who gets reaction records.** A holder lists `react` records only to requesters that announced the hello feature `react` (older `hist2` clients never see the new kind), under the same access rules as messages (FR-16.42: sharing on, channel messages only, the requester may read the channel), and only for messages inside the time range that requester may read from that holder. *Why:* unlike a deletion record, a reaction says something about a person, so it follows the message's own visibility.
- **FR-27.56** **Requesting.** A client gets reactions with the `changes` requests it already makes (FR-16.49), and in addition asks the reactor's own client when it holds second-hand reactions of a person who is present. A new device that never synced reads the whole log from the start (`reset`), so it receives the reactions that are still in place.
- **FR-27.57** **The bot** is a holder like any other (spec 21 QA-21.8): it records first-hand reactions it receives live, serves them, and never passes on second-hand ones (section 10.1).

### 4.11 Effects on the rest of the app

- **FR-27.58** **The original Mumble client and older Mumcord versions** receive nothing and see nothing: no reaction, no stray text, no error (product decision, no text fallback).
- **FR-27.59** **Never notify** (product decision, no setting): a reaction, also on the person's own message, causes no notification, no sound, no unread count, no badge, no mention, no activity-log entry (spec 11) and no read-aloud (spec 22), and is not announced by the screen reader's incoming-message announcer.
- **FR-27.60** **Privacy.** Who reacted is visible to everyone who can see the message and runs Mumcord, like the message itself. There are no anonymous reactions. A reaction never leaves the conversation it belongs to: channel reactions reach only sessions receiving that channel and holders that may serve the channel; private reactions reach only the partner's and the person's own sessions.
- **FR-27.61** **Names** in the tooltip and the list are the reactor's current name when a session with that certificate is online, otherwise the last name seen with that certificate. Names are plain text, sanitized as all server-provided names.
- **FR-27.62** **Clear history and automatic deletion** remove the reactions of the messages they remove. Removing a server removes its reactions.
- **FR-27.63** No emoji of a reaction, message reference, name or certificate hash appears in logs; counters and error kinds only.

## 5. UI & UX

The approved mockups of issue #991 are followed as closely as possible; any deviation needs a reason in the pull request. Every screen needs dark and light screenshots in `docs/images/screenshots/`, embedded in the pull request.

### 5.1 Picker (mockup 1) and `:` suggestions (mockup 2)

- As FR-27.8 … FR-27.19. The emoji button has the tooltip and label "Emoji" and shows a pressed state while the picker is open.
- Deviation from mockup 2, with reason: the mockup shows `:thunder_cloud_and_rain:` and `:lightning:` as codes; with the CLDR rule of FR-27.4 they read `:cloud_with_lightning_and_rain:` and `:cloud_with_lightning:`. The codes in the mockup came from another app's list, which would need a further data source and licence.

### 5.2 React action and quick row (mockup 3)

- **React** (smiley-with-plus icon) is the first button of the hover row, before Reply: other people's messages show React · Reply; own messages React · Reply · Edit · Delete. The same row appears when the message has keyboard focus; Tab reaches each button. The context menu gains "Add reaction" at the top and "View reactions" when the message has any.
- The quick row opens next to the hover row, never covering the message text it belongs to more than the mockup does; focus starts on its first emoji; ←/→ move, Enter picks, Esc closes and returns focus to the message.
- **Shortcut:** `+` on a focused message opens the quick row (recommended in OQ-27.5).

### 5.3 Chips (mockup 4)

- Pill chips under the message text (below attachments and link previews): emoji and count. A chip that includes the own reaction is tinted with the accent colour and has a border, so it does not rely on colour alone. Order: by the first reaction to that emoji as this client learned it; chips never jump around when counts change, and only move when a chip disappears.
- The "+" chip appears on hover or focus at the end of the chips. Counts update live without moving the scroll position.
- "+N" and "Show fewer" as FR-27.45.

### 5.4 Who reacted (mockup 5)

- Hovering or focusing a chip for 400 ms shows a tooltip **below** the chip, never covering the message: the emoji large, its localized name and shortcode, then the names: "You" first, then the others in the order they reacted, at most 5, then "and N more".
- When some of these reactions are second-hand (FR-27.34), a last line reads "Some reactions are from ‹holder›'s history." (with several holders, the first one and "and others").
- **View reactions** (context menu, and Enter on the tooltip's "and N more" line for keyboard users) opens a small dialog: one tab per emoji with its count, and the full list of names under the selected tab, "You" first. Esc closes it and focus returns to the message.

### 5.5 Edge cases (mockup 6)

- Edited message: chips stay, no marker on them.
- Deleted message: placeholder only.
- Many reactions: 10 chips, "+N", cap at 20 (FR-27.43).
- The original Mumble client and older Mumcord see the message (with emoji typed in the text) and nothing else.

### 5.6 Accessibility, keyboard, languages

- Picker: the grid is a grid with rows and cells; every emoji's accessible name is its localized name ("thumbs up: medium skin tone"); the footer preview is not announced twice. Category tabs are tabs. Search results announce their number politely ("12 emoji found").
- Suggestions: as the `@` menu, a listbox the field points at.
- Chip label: "thumbs up, 8 reactions, including you. Activate to remove your reaction." or "… Activate to add your reaction."; chips are toggle buttons (`aria-pressed`). The chips row is a group labelled "Reactions: thumbs up 8, party popper 2, crying face 1".
- The own action is confirmed politely ("Reaction added", "Reaction removed"). Reactions by other people are never announced (FR-27.59).
- Keyboard summary: emoji button and picker as FR-27.13; `:` suggestions with ↑↓, Tab/Enter, Esc; on a focused message `+` opens the quick row, Tab reaches React, the chips and "+"; Enter or Space toggles a chip.
- System theme and scaling are respected; emoji pictures scale with the text size.
- All new texts go into the `chat` namespace for all 27 shipped locales through the normal process; the emoji names themselves come from CLDR, not from our translators.

## 6. Audio & network

- No change to audio. Nothing of this feature runs on the audio thread.
- Network: one new plugin-data id through the Mumble server (`mumcord.react`), small and paced; reaction records inside the existing `changes` request of spec 16 on its carriers. Works against any unmodified standard Mumble server, with or without bot or relay. TLS as always.
- The Mumble server forwards the notice and could read it, as it can read the chat itself.
- The emoji pictures and data ship with the app; nothing is downloaded at run time.

## 7. Data & state model

One additive store migration for each phase that needs one (the next free version at build time; other branches add migrations too, so the number is chosen when the work is merged; each change with a `Down` step).

| Entity | Field | Type | Rules / notes |
|---|---|---|---|
| `chat_reaction` (new) | `server_id` | integer | References the saved server; removed with it |
| | `conv_kind`, `conv_key` | integer, text | Channel key, or the partner's certificate hash for a private chat |
| | `ref_key`, `sent_at` | BLOB(16), integer ms | The message reference of the original (FR-27.30); matched to a stored message as FR-16.25, so a reaction can wait for its message |
| | `reactor` | text | `cert:<hash>`, or `name:<name>` for a guest |
| | `reactor_name` | text | Last name seen for display (FR-27.61) |
| | `emoji` | text | Fully-qualified emoji, at most 64 bytes |
| | `on` | boolean | Added or removed. Removed states are kept 90 days so an older "added" cannot return |
| | `at` | integer ms | The reactor's time of the change |
| | `source` | integer | 0 own, 1 first-hand, 2 second-hand |
| | `reporter` | text, nullable | Holder's name for second-hand states |
| | `first_seen` | integer ms | Local time this client learned of it; orders the chips |
| | `pending` | integer | 0 sent; 1 private reaction waiting for an offline partner (FR-27.52, kept 30 days) |
| | Primary key | | `server_id`, `conv_kind`, `conv_key`, `ref_key`, `sent_at`, `reactor`, `emoji` |
| `history_reaction_change` (new) | `seq`, `server_id`, `channel_key`, `ref_key`, `sent_at`, `by_cert`, `emoji`, `on`, `at` | — | The own change log for reactions (FR-27.53). `seq` is drawn from the existing counter in `history_change_epoch`, so edits, deletions and reactions share one sequence. A separate table because `history_change.kind` is limited by a `CHECK` that SQLite cannot widen without rebuilding the table. One row per message, reactor and emoji |
| `emoji_usage` (new) | `emoji` (base form without tone), `text_uses`, `reaction_uses`, `last_used_at` | — | Recently used (FR-27.10) and the quick row (FR-27.24). At most 200 rows; the least recently used are dropped |
| Settings | `emoji_skin_tone` | 0 … 5 | FR-27.11, in the existing per-profile settings |

Reactions whose message never arrives are dropped 90 days after their `at`. All writes follow the batching rules of spec 12; a reaction is a small write and may wait for the one-second batch. Erasing reactions of a deleted message happens in the deletion's own transaction (FR-27.49).

```mermaid
flowchart TD
    A[Reaction arrives] --> B{Live notice?}
    B -- yes --> C[Reactor = sender session's server-reported certificate]
    C --> D{Blocked, malformed, over a limit, message deleted?}
    D -- yes --> X[Count and drop]
    D -- no --> E[Store first-hand, update chips, write own change log]
    B -- no, changes record --> F{Holder certificate equals by?}
    F -- yes --> D
    F -- no --> G{First-hand state held for this reactor, message and emoji?}
    G -- yes --> X
    G -- no --> H[Apply if newer, store second-hand with holder name, never log]
```

## 8. Technology & architecture

- **Engine:** a new module `react` beside `msgedit`, following its pattern (wire, receive, send, rate limit), reusing the slice envelope, `MessageRef`, the live matching of FR-21.13 and the partner resend of FR-21.32. `history_sync` gains the `react` record kind in `changes` and calls the same apply function. `chat.rs` gains a reactions summary on `ChatMessageView` (emoji, count, own, first seen) and the commands `react` and `unreact`; who reacted is fetched on demand for the tooltip and dialog. `store`: migration and queries.
- **UI:** `EmojiPicker` (picker, also used by the quick row's "More"), an emoji suggestion source for the existing mention menu, an `emojiText` pass for message HTML (FR-27.21), `ReactionChips`, `ReactionTooltip`, `ReactionsDialog`, React in the hover row and context menu. Data access (the emoji list, names, usage) stays separate from presentation.
- **Serving the pictures:** the PNGs are part of the app's built-in web assets, embedded like the existing fonts, one file per emoji named by its code points. Embedding avoids thousands of loose files in installers. If a build tool struggles with the number of files, the task may pack them into a few sprite files instead; the size budget stays the same.
- **Why notices as plugin data and not chat text:** product decision (nothing for Mumble users), and the server stamps the sender, which is the only identity check Mumble offers.
- **Why no signatures:** as spec 21 QA-21.20.
- The verification and apply logic is pure, with time and I/O passed in, so it runs in unit tests and mumbot can port it.
- No new Rust crate and no new npm package.

### 8.1 Choosing the emoji set

Requirements: the licence must fit an AGPL-3.0 app and pass the repository's licence checks; it must look the same in WebKitGTK (Linux), WebView2 (Windows) and WKWebView (macOS), also on Linux without a colour emoji font; it should be current and reasonably small.

**Licences and size** (measured on the projects' current releases, 72-pixel pictures unless stated):

| | Noto Color Emoji (Google) | Twemoji (community fork of Twitter's set) | OpenMoji |
|---|---|---|---|
| Licence of the pictures | Apache-2.0 per the project's README (the repository's top-level licence file carries the OFL-1.1 text; both are acceptable); fonts OFL-1.1; flag drawings public domain | CC-BY-4.0 (code MIT) | CC-BY-SA-4.0 |
| Duties | Licence text in the third-party notices | Visible credit ("About" is accepted by the project) plus licence text | Visible credit; changed pictures must be shared under the same licence |
| Fits AGPL-3.0 | Yes | Yes, as a separate asset | Yes as a separate asset, but share-alike adds a second copyleft to track |
| Passes our checks today | Yes: OFL-1.1 and Apache-2.0 are already allowed | No: CC-BY-4.0 must be added to the allowed licences | No: CC-BY-SA-4.0 must be added |
| Newest Unicode | 18.0 (Sept 2026) | 17.0 | 17.0 |
| Emoji pictures | 3,750 PNG, 11.7 MB; flags extra (263 drawings, about 1 MB once rendered) | 4,009 PNG, 4.2 MB | 4,570 PNG, 8.2 MB |
| Vector drawings | 41.7 MB SVG | 10.1 MB SVG | 14.4 MB SVG |
| As a font | CBDT 10.7 MB; COLRv1 5.0 MB | none maintained | several, 3.8 – 14 MB |
| Look | Familiar from Android and Google; detailed | Flat, familiar from Twitter/X and Discord | Hand-drawn outline style, less familiar |

**Formats and the three WebViews** (as far as known at the time of writing; the first task of phase A confirms it on all three):

| Format | WebView2 (Chromium) | WebKitGTK | WKWebView (macOS) |
|---|---|---|---|
| PNG or WebP pictures | Yes | Yes | Yes |
| Font with bitmaps (CBDT, the classic Noto font) | Yes | Yes | No (macOS draws only its own bitmap format) |
| Font with colour vectors (COLRv1) | Yes | Only recent builds | No |
| Font with SVG glyphs (OpenMoji) | No | Not reliably | Yes |

**Recommendation: Noto Color Emoji, shipped as 72-pixel PNG pictures.** Pictures are the only form that all three WebViews draw the same way, so they are the only way to meet the product decision "looks the same everywhere". Noto needs no change to our licence rules, needs no visible credit, is the most current (it supports new Unicode versions first) and is maintained by Google. Its cost is size: about **12–13 MB** of pictures, which adds roughly that much to each installer because PNG does not compress further. Twemoji would save about 8 MB, but needs a new licence on the allow list with a visible credit, lags a Unicode version and depends on a volunteer fork. OpenMoji brings share-alike and an unusual look. 72 pixels are sharp at the chip and text size on high-resolution screens (two pixels per point up to 36 points) and good enough for the 48-point preview in the picker footer. The build may store the pictures as lossless WebP if that saves at least 20 %; all three WebViews show WebP.

## 9. Non-functional requirements

- **Speed:** the picker opens within 100 ms and scrolls without dropped frames (the grid is virtualized: only visible rows are drawn); search updates within 50 ms of a key press; the `:` list updates per key press without delaying typing; an own reaction shows at once, and on other online Mumcord clients within 1 s under normal load.
- **Size:** the emoji pictures and data add at most 15 MB to an installer; each locale's names file stays below 250 KB.
- **Resources:** nothing on the audio thread; pictures are loaded lazily; a message list of 500 messages with reactions renders without noticeable delay.
- **Privacy:** FR-27.60, FR-27.63; skin tone and usage never leave the device.
- **Security:** every notice and record is untrusted input: size and shape checked before decoding, the emoji checked (FR-27.27), names sanitized; the sender check comes before any effect. The emoji text pass only ever inserts the app's own pictures.
- **Accessibility and theming:** section 5.6.

## 10. Build, packaging & release

- **Assets:** the generated emoji list, the locale files and the pictures are committed under `assets/emoji/` with a README that names the pinned Noto, Unicode and CLDR versions and how to rerun the script.
- **Licences:** new entries in `licenses/native.json` for the Noto emoji pictures (Apache-2.0, plus the OFL-1.1 text the repository carries), the Noto flag drawings (public domain notice), the CLDR annotations and `emoji-test.txt` (Unicode-3.0). `THIRD_PARTY_NOTICES` and the About window show them; the SBOM lists them. `cargo deny` and the npm licence check are unchanged and must pass.
- **Linux packages** recommend the distribution's Noto colour emoji font (deb `Recommends: fonts-noto-color-emoji`, rpm `Recommends: google-noto-color-emoji-fonts`, AUR `optdepends` `noto-fonts-emoji`) so the message field shows colour emoji too (OQ-27.3). The AppImage cannot do this.
- Changelog entries under "Added" with each phase. Documentation: a user page "Emoji and reactions" (what others see, who sees who reacted); `docs/history-sync.md` gains the notice format and the `react` record as the contract for mumbot; `docs/engine-api.md` gains the commands and events.
- Test environment: nothing new for phases A and B. Phase C uses the local mumbot with the history module. Never a public server.

### 10.1 What mumbot must implement (its own spec follows in the mumbot repository; a mumbot issue is opened when this spec is approved)

1. **MB-27.1** Announce the hello feature `react` and receive `mumcord.react` notices for the channels it records.
2. **MB-27.2** Verify a live notice as FR-27.32 and FR-27.38: the reactor is the sender session's server-reported certificate; apply the emoji check, the limits of FR-27.43 and FR-27.44 and the rate limit of FR-27.46. Never record reactions of guests without a certificate.
3. **MB-27.3** Store reactions with the recorded message, keyed by the reference of the original (FR-27.30), so edits keep them; keep a reaction only as long as its message; keep "removed" states 90 days.
4. **MB-27.4** When a message is deleted (author-verified, spec 21 MB-21.4), erase its reactions and their log records; drop reactions that arrive later for it or match a deletion marker.
5. **MB-27.5** Write first-hand reactions to its change log and serve them as `react` records in `changes` on both carriers (FR-27.54), sharing the sequence with edits and deletions; only to requesters that announced `react`; only under the access rules and the read-back limit (FR-27.55).
6. **MB-27.6** Never serve second-hand reactions (those it learned from other holders' change lists after downtime); it may use them for nothing else either.
7. **MB-27.7** Private chats are out of reach of the bot; it never asks for or stores them.
8. **MB-27.8** No emoji, reference, name or certificate hash of a reaction in logs. The bot's comment notice says that it also records reactions in the channels it records.
9. **MB-27.9** Every other place where the bot shows or exports recorded chat honours reactions or leaves them out consistently.
10. **MB-27.10** Tester build: a test bot can react and unreact live (including floods and invalid emoji) and can act as a dishonest holder that serves invented `react` records, for the acceptance criteria of this spec.

The bot does not react itself.

## 11. Acceptance criteria (verifiable in the running client)

Setup unless stated: Linux, local Mumble server from `testenv/`, Mumcord clients A (Alex) and B with separate profiles and certificates, both in Lobby, "Share history" on; a third client C where stated. "Mumble client" = an official Mumble client in the same channel. "Old build" = a Mumcord build from before this feature. "Bot" = the local mumbot with the history module. Never a public server.

**Phase A – picker, `:` suggestions, bundled emoji**
1. **AC-27.1** A clicks the emoji button → the picker opens upward with search, ten tabs, a 9-column grid, footer and skin tones; focus on the first emoji. Arrow keys move, the footer shows name and shortcode; Enter inserts at the caret and closes; Shift+Enter inserts and stays open; Esc closes and focus returns to the field. Same with the mouse (click, Shift+click).
2. **AC-27.2** Search: "party" finds 🎉; with the UI in German "Daumen" finds 👍 and "thumbs" still does; with the UI in Klingon English names are shown; "xyzzy" shows "No emoji found".
3. **AC-27.3** Recently used: after inserting 🍕 it leads the list (from phase B also after reacting with it); it is still there after a restart; a new profile shows no "Recently used" section.
4. **AC-27.4** Skin tone: choosing the medium tone changes 👍 in the grid, the suggestions and (phase B) the quick row; the choice survives a restart; no network traffic results (protocol log).
5. **AC-27.5** `:` suggestions: "Nice work :t" shows nothing; ":thu" shows the list of mockup 2 with up to 5 rows; Tab inserts 👍 (the character, not the code); Esc closes and keeps ":thu"; "10:30" and a code block never open the list; typing ":thumbs_up:" and ":+1:" become 👍 at once.
6. **AC-27.6** A sends "Patch 0.12 is out! 🎉" → A and B show the 🎉 as the bundled picture (the element's source is the app's own asset) in the message, the reply header of a reply to it and the private chat list preview; the Mumble client shows the message with the 🎉 character; copying the message in B gives the 🎉 character.
7. **AC-27.7** On a Linux test profile without any colour emoji font installed, the picker, the suggestions and the sent message show colour emoji.
8. **AC-27.8** "About → Third-party notices" lists the Noto emoji, the flags, CLDR and the Unicode emoji data with their versions; `cargo deny check licenses` and the notices check pass unchanged; the installer grew by at most 15 MB.

**Phase B – reactions live**
9. **AC-27.9** A hovers B's message → React, Reply; on its own → React, Reply, Edit, Delete. With the keyboard: focus the message, `+` opens the quick row, Tab reaches React. The context menu has "Add reaction".
10. **AC-27.10** A picks 👍 in the quick row → A and B show the chip "👍 1" within 1 s; on A it is tinted; the Mumble client and the old build show nothing and no stray text; the server log shows no rejected message.
11. **AC-27.11** B clicks the chip → "👍 2" on both; B clicks again → "👍 1". B clicks five times quickly → at most one notice is sent (protocol log) and both end in the same state.
12. **AC-27.12** The tooltip on A shows the emoji, "thumbs up", `:thumbs_up:`, "You, B"; with 8 reactors (test bots) it shows 5 names and "and 3 more"; "View reactions" lists all 8. The screen-reader labels of mockup 5 are present (accessibility tree in the test).
13. **AC-27.13** Test bots add 25 different emoji → 10 chips and "+N" are shown; at most 20 different emoji exist on A and B; at the cap A's quick row shows emoji not on the message as disabled with the reason. One test bot adds 15 different emoji → only 10 count.
14. **AC-27.14** Forgery: C (test bot) sends a notice for A's message → the reaction appears as C's, never as A's; C cannot remove A's reaction.
15. **AC-27.15** Flood: a test bot sends 100 reaction notices within 5 s → B applies at most the burst and stays responsive; the drop counter rises.
16. **AC-27.16** A edits a message with reactions → the chips stay. A deletes it → the placeholder shows no chips on A and B, the reactions are gone from both databases (query in the test), and a reaction sent afterwards for it by a test bot is dropped.
17. **AC-27.17** No notification, sound, unread count change, badge, activity-log entry or read-aloud on B when A reacts to B's message.
18. **AC-27.18** Private chat A–B: reactions work as AC-27.10 and AC-27.11. B goes offline; A reacts; B comes online within 30 days → B shows the reaction without any action by A. A second device A2 with A's certificate shows A's reactions as own and can remove them.
19. **AC-27.19** Guest G without a certificate reacts → B shows it; after G reconnects, G cannot remove it, and a guest who takes G's name changes nothing.
20. **AC-27.20** A blocked on B → A's reactions are not counted or named on B; unblocking shows the stored ones again.
21. **AC-27.21** A disconnected → chips are visible but cannot be clicked, the tooltip says "You are not connected."; React is not offered.

**Phase C – through history sync and the bot** (needs spec 16 phases B and E)
22. **AC-27.22** B goes offline; A reacts 👍 to M1 and removes an earlier 🎉 on M2 while C is online; A stays online. B returns → B shows 👍 on M1 and no 🎉 on M2, first-hand (from A's own client; protocol log).
23. **AC-27.23** As before, but A is offline when B returns and only C is there → B shows A's 👍 with the tooltip line naming C as the source. When A comes online, the reaction becomes first-hand and the line disappears, without a click.
24. **AC-27.24** A dishonest holder (test bot) serves an invented "A reacted 👎" for a message where B saw no such thing live, and an invented "A removed 👍" for a reaction B saw live → the 👎 appears with the holder named; the 👍 stays. B does not pass either on to C.
25. **AC-27.25** D joins later and never had the messages → D gets the messages and their current reactions; a reaction to a message deleted before D joined never reaches D. An old `hist2` build syncing from A receives no `react` records and no error.
26. **AC-27.26** The bot recorded M1 and its reactions live. A new client E joins with only the bot present → E shows M1 with its reactions. After A deletes M1, the bot serves neither the message nor its reactions.

**General**
27. **AC-27.27** No log of A, B or the bot contains emoji of reactions, message references, names or certificate hashes from these runs.
28. **AC-27.28** Dark and light screenshots of all six mockup states and of the "View reactions" dialog are committed to `docs/images/screenshots/` and embedded in the pull request; all 27 locales contain the new keys.

## 12. Decision log

| No. | Decision | Why (short) |
|---|---|---|
| QA-27.1 | Reactions never notify; no setting | Product owner |
| QA-27.2 | The original Mumble client and older Mumcord see nothing; no text fallback | Product owner. A fallback would be chat noise for every reaction |
| QA-27.3 | Bundled Noto Color Emoji as 72-pixel PNG pictures | Product owner (bundled set); section 8.1: only pictures look the same in all three WebViews; Noto needs no licence change and no visible credit |
| QA-27.4 | Bundled pictures also in the text of chat messages, not only in picker and chips | "Looks the same everywhere" would otherwise stop at the message text, where most emoji are |
| QA-27.5 | Names and keywords from CLDR for every locale, English as fallback and always searchable; shortcodes from the English CLDR name plus a small own alias list | One source, one licence (Unicode-3.0), covers 26 of our 27 languages |
| QA-27.6 | Picker as mockup 1; `:` suggestions after two letters in the existing menu | Product owner (mockups 1 and 2) |
| QA-27.7 | React first in the hover row; quick row of six most-used plus "More" | Product owner (mockup 3) |
| QA-27.8 | Chips with count, own tinted, ordered by first reaction; tooltip below, 5 names | Product owner (mockups 4 and 5) |
| QA-27.9 | 10 visible chips then "+N"; at most 20 different emoji per message and 10 per person | Product owner (mockup 6) for 10 and 20; the per-person cap keeps one person from filling a message |
| QA-27.10 | Edited messages keep reactions; deleted messages lose them, also on disk | Product owner (mockup 6); privacy |
| QA-27.11 | A live notice is always the sender's own reaction | Server-reported certificate is the only identity Mumble offers; nothing to forge |
| QA-27.12 | Second-hand reactions are shown, named in the tooltip, and never override first-hand states | Offline people need them; spec 21's "hearsay may replace hearsay" rule |
| QA-27.13 | Reaction records only to requesters with `react`, within the message's visibility | No surprises for older clients; a reaction is about a person |
| QA-27.14 | Reactions in private chats, live and resent once to an offline partner | Product owner; same mechanism as spec 21 |
| QA-27.15 | Hello feature `react`, plugin data `mumcord.react`, layout like `mumcord.msgedit` | One pattern for all hidden notices |
| QA-27.16 | Skin tone, recently used and quick row stored locally per profile, never synced | Personal preference, no privacy cost |
| QA-27.17 | A separate log table for reactions sharing the sequence counter | No table rebuild of `history_change` |

## 13. Open points & risks

**Open questions for the product owner.** Each has a recommended default; building starts on the defaults.

From the issue (those not settled by the product decisions):

- **OQ-27.1 Limits and rate limits.** *Default: 20 different emoji per message, 10 per person per message, 2 notices per second with a burst of 20 per sender.* Generous for real use, tight enough that a flood stays readable.
- **OQ-27.2 A "View reactions" list behind "and N more"?** *Default: yes, as a small dialog from the context menu and from the tooltip by keyboard.* Without it, nobody (and no screen-reader user) can learn more than five names.
- **OQ-27.3 Emoji in the message field on Linux without a colour emoji font.** The field is plain text and cannot show the bundled pictures. *Default: the Linux packages recommend the distribution's Noto colour emoji font (same design, no size for us); no font is bundled.* Alternative: bundle the Noto COLRv1 font (about 5 MB) for the field only, if the phase A check shows WebKitGTK draws it. Only AppImage users without the font would see the difference, and only while typing.
- **OQ-27.4 Emoji search in which languages?** *Default: the current UI language plus English, for all 27 locales; Klingon uses English.*
- **OQ-27.5 A keyboard shortcut to react?** *Default: `+` on a focused message opens the quick row* (the idea in mockup 3). It does not clash with typing because the message list, not the field, has focus.

Further questions from this spec:

- **OQ-27.6 Bundled pictures in places outside the chat** (server list, channel tree, user comments). *Default: not in this spec;* they follow when those places move to the shared text component.
- **OQ-27.7 Show second-hand reactions at all?** *Default: yes, named in the tooltip (FR-27.34).* The stricter alternative (show only first-hand) means people who were offline often see no reactions until the reactor is online again.
- **OQ-27.8 Twemoji instead of Noto, to save about 8 MB?** *Default: no (section 8.1).* Choosing it means adding CC-BY-4.0 to the allowed licences and a visible credit in About.
- **OQ-27.9 Order of building.** *Default: phase A first and on its own (it has no network part); phase B needs nothing new from spec 16; phase C needs spec 16 phases B and E and the bot's spec 16 work.*

**Risks**

- **Picture size in installers** (about 12–13 MB). Mitigation: lossless WebP, or Twemoji (OQ-27.8).
- **Thousands of small files** may slow some packaging tools. Mitigation: embedding in the app, or sprite files (section 8).
- **WebView differences** in drawing inline pictures in text (baseline, line height). The task checks all three WebViews with screenshots.
- **Clocks:** live notices avoid clock problems (FR-27.31); records from changes lists rely on times within 5 s, as spec 16.
- **Cap disagreement** between clients at exactly 20 emoji (FR-27.43), accepted.
- **Expectation:** people may assume Mumble users see reactions. The user page says plainly that they do not.

## 14. Impact on specs 16 and 21 and the roadmap

This spec sits on top of specs 16 and 21 and does not contradict them. These requirements need the amendments listed; they are made in those files when this spec is approved.

| Spec | Amendment |
|---|---|
| 16 FR-16.31 | New record kind `react` `{q, t, m, at, by, e, on}` (FR-27.54); records of all kinds share one sequence |
| 16 FR-16.42 | `react` records only to requesters that announced `react`, under the message access rules and inside the requester's readable time range (FR-27.55) |
| 16 FR-16.48 | Reaction records "added" are kept as long as their message can be kept; "removed" 90 days (FR-27.53) |
| 16 FR-16.50 | The apply function also classifies `react` records (FR-27.33, FR-27.34) |
| 16 FR-16.51 | A deletion marker also drops reactions for that message (FR-27.50) |
| 16 section 7 | New table `history_reaction_change` sharing the `history_change_epoch` counter |
| 16 MB-7, MB-8 | Extended by MB-27.1 … MB-27.10 |
| 21 FR-21.38 | A deletion also erases the message's reactions and their log records (FR-27.49) |
| 21 section 5.1 | The hover row becomes React · Reply · Edit · Delete; the context menu gains "Add reaction" and "View reactions" |
| 21 MB-21.4 | Also erases the reactions of the deleted message (MB-27.4) |
| Hello features | `react` is appended as the 17th name |

- `specs/roadmap.md` lists this spec.
- mumbot: the mumbot spec builds on section 10.1.
- Mobile: the engine parts arrive with the shared engine; UI later.

## 15. Implementation split

One fresh agent per task. Each step is verifiable on its own against the local test server.

| Phase | Step | Content | Verified by |
|---|---|---|---|
| **A** Picker, `:` suggestions, bundled emoji | A1 | Check of the three WebViews (pictures inline in text, and whether WebKitGTK draws COLRv1 for OQ-27.3); data script: emoji list, CLDR names per locale, Noto pictures and flags; licence entries; size check | AC-27.8 |
| | A2 | Emoji text pass for message HTML, copy handling | AC-27.6, AC-27.7 |
| | A3 | Picker: layout, search, categories, keyboard, recently used and skin tone in the store | AC-27.1 … 27.4 |
| | A4 | `:` suggestions in the mention menu, closing-colon replacement, alias list | AC-27.5 |
| **B** Reactions live | B1 | Store migration (`chat_reaction`, `emoji_usage`), engine model and commands, limits | Unit tests; database checks of AC-27.16 |
| | B2 | Notice `mumcord.react`: wire, hello feature, sender check, rate limits, merging of quick clicks, guests, second device, blocked senders, private partner resend | AC-27.11, 27.14, 27.15, 27.18 … 27.20 |
| | B3 | UI: React action, quick row, chips, "+N", cap messages, disconnected state | AC-27.9 … 27.11, 27.13, 27.21 |
| | B4 | UI: tooltip, "View reactions", screen-reader labels; edited and deleted messages; no notifications | AC-27.12, 27.16, 27.17 |
| **C** Through history sync and the bot | C1 | Own reaction log, `react` records in `changes`, access rules and feature gate, apply function with second-hand states, asking the reactor's client | AC-27.22 … 27.25 |
| | C2 | mumbot: MB-27.1 … MB-27.10 (its own spec and repository) | — |
| | C3 | Mumcord: end-to-end criteria with the bot | AC-27.26 |

Order: A1 first, then A2 to A4 in any order. B after A3 (the quick row's "More" uses the picker). C after B, after spec 16 phases B and E and the bot's spec 16 work. Documentation, changelog, locales and screenshots with each step that changes what the user sees (AC-27.27, AC-27.28).
