# Mumcord · Feature 17 – Channel listening and listener volume · Specification

> Status: Ready to build on the recommended defaults (open questions in section 13) · As of: 2026-12-02
> Sources: issue #873 ("Listen to another channel's voice without joining it"), issue #863 ("Volume for channels you are listening to"), and the shared mockup of both issues: <https://gist.github.com/8c128781a7f88b625f09f3ea83db2a52> (`mockup.html`, `overview.png`; states 1–4 are referenced below as "mockup state N").
> Builds on: `specs/01-foundation-specification.md` (FR-1.31 Follow channels, FR-1.15 talking indicators), `specs/02-multi-server-themes-specification.md` (FR-2.58 listeners in the member list, FR-2.76 auto-ducking), `specs/03-comfort-polish-specification.md` (whisper, settings conventions). All decisions there stay valid; Follow keeps working exactly as today.
> Numbering: file number 17 → requirement IDs `FR-17.x` and `AC-17.x`. Standalone feature of milestone 0.11.0, not a roadmap epic. Number 16 is taken by the history sync spec on another branch.

## 1. Goal & context

The official Mumble client can **listen** to other channels: you stay in your own channel and additionally hear the voices of the channels you listen to. Mumble 1.5 added a volume slider per listened channel, and the 1.6 release candidate can lower listened channels automatically while your own channel talks. Mumcord has none of this. Its "Follow channel" (the star) only lets you read along in a channel's chat.

This feature adds **Listen** (the ear) next to Follow:

- **Follow (star)** = read along in a channel's chat. Unchanged.
- **Listen (ear)** = hear a channel's voices while staying in your own channel. New.
- Your own voice only ever goes to your own channel. Listening never sends anything.

Each listened channel gets its own volume, and can be lowered automatically while someone in your own channel is talking.

### How Listen relates to Follow (the central decision)

**Recommendation: two independent switches in the UI, one shared mechanism underneath.**

Technically, Follow is already a Mumble "channel listener": Mumcord registers as a listener of the followed channel so that its chat messages arrive, and then throws the voice away locally (`crates/engine/src/follow.rs:1-2`, `:205-219`; the mixer silences such audio by default, `crates/codec/src/mixer/mod.rs:192` and `:340`). Mumble has only this one mechanism; the server cannot deliver "chat only" or "voice only".

So the simplest honest model is:

| What the user switched on | Registered as listener at the server | Chat arrives | Voice is played |
|---|---|---|---|
| Nothing | no | no | no |
| Follow only (star) | yes | yes | **no** (as today) |
| Listen only (ear) | yes | yes (side effect, see FR-17.6) | yes |
| Follow and Listen | yes | yes | yes |

Why not one switch with two levels ("Follow" → "Follow + hear")? Because the two wishes are independent in practice: people follow many channels for chat (there is even "Follow all channels") but want to hear at most one or two. Two clearly named switches, drawn side by side in the mockup (state 1), are easier to understand than a three-way control. Why not two separate mechanisms? Because Mumble offers only one, and inventing a second would break compatibility.

Follow is not broken by this: a followed channel that is not listened to stays silent, exactly as today.

## 2. Scope

### 2.1 In scope

- A **Listen** switch per channel: channel right-click menu, channel header, and an ear pill in the channel tree.
- Playing the voices of listened channels, mixed with the own channel.
- Showing listened channels in the tree (accent bar, ear pill) and who is talking there.
- Remembering listened channels per server and restoring them after reconnect and app restart.
- Clear messages when the server refuses (no permission, listener limit, server too old).
- A **volume per listened channel**, 0–150 %, remembered per server and channel.
- **Auto-lower**: optionally lower a listened channel while someone in the own channel talks.
- Desktop client (Linux, Windows, macOS, FreeBSD). Translations for all locales through the normal process.

### 2.2 Out of scope / later

- "Listen to all channels" (Follow has this; for voice it would be noise).
- A global hotkey for Listen, and Listen in the tray or in-game overlay.
- Mirroring the chosen volume to the server (see Q5 in section 13).
- Sending voice to a listened channel (that is whisper/shout, already covered by spec 03).
- Recording listened channels. Mumcord records nothing, and this feature adds no recording.
- Positional (3D) placement of listened voices; they play flat (FR-17.33).
- Listen in the mobile apps (Epic 5) and in the plugin API. The engine commands are shared, but no mobile or plugin UI is built here.
- Any server-side change. Nothing is built, required or configured on the server.
- Changes to how Follow, unread badges or the "Follow all" summary work.

## 3. Roles & permissions

Only standard Mumble rules apply. Mumcord adds no rules of its own.

| Role | Action | Enforced by |
|---|---|---|
| Any user | Listen to a channel | Server: ACL permission `Listen` on that channel (`LISTEN = 0x800`, known to the client per channel; checked today for Follow in `crates/engine/src/follow.rs:196`) |
| Any user | Listen to several channels | Server: limits "listeners per channel" and "listeners per user" (`DenyKind::ChannelListenerLimit`, `DenyKind::UserListenerLimit`, `crates/engine/src/follow.rs:94-97`) |
| Any user | Set volume and auto-lower for a listened channel | Client only; no permission involved |
| Server admin | Allow or forbid listening, set limits | Server configuration and ACLs, unchanged |

Listening needs a server running Mumble 1.4 or newer (`supports_listening`, `crates/engine/src/follow.rs:183`). Followed and listened channels count against the same server limits, because both are listeners.

## 4. Functional requirements

### 4.1 Listen on and off (phase A)

- **FR-17.1** Every channel except the user's own voice channel offers a **Listen** switch. Switching it on registers the user as a listener of that channel (if Follow has not done so already) and plays the channel's voices. Switching it off stops playing them.
- **FR-17.2** Listen and Follow are independent. Each can be on without the other. The server-side listener exists while at least one of the two is on, and is removed when both are off. Turning Follow off never stops Listen, and the other way round.
- **FR-17.3** Voice from a channel that is only followed (star, no ear) stays silent, exactly as today.
- **FR-17.4** The user can listen to several channels at once. Mumcord sets no limit of its own; the server's limits apply.
- **FR-17.5** The user's own voice is never sent to listened channels. Mute, push-to-talk and voice activation behave as before.
- **FR-17.6** While listening, the channel's chat messages arrive too (Mumble delivers them to every listener). They are handled like any received message under FR-1.31: stored in the history and counted as unread. A listen-only channel shows no star and is not part of "followed channels". (Recommended default; see Q1.)
- **FR-17.7** Switching Listen on waits for the server's confirmation, like Follow does (up to 3 s, `CONFIRM_TIMEOUT` in `crates/engine/src/follow.rs:26`). The ear only turns on once the server has confirmed.
- **FR-17.8** Joining a channel the user listens to: the voices are then heard as the normal own channel. The Listen choice stays stored and becomes active again when the user leaves that channel. While inside, the ear pill is hidden for that channel.
- **FR-17.9** Listened channels are only audible while Mumcord plays voice for that server. If voice is on another connected server, or the user has left voice, the listener stays registered and the ear pill is shown dimmed with the tooltip "Paused – voice is not active on this server". (See Q6.)

### 4.2 Refusals and limits (phase A)

- **FR-17.10** If the client already knows the `Listen` permission is missing, the menu item is disabled and carries the reason inline ("The server doesn't allow you to listen to this channel"), as in mockup state 4. No request is sent.
- **FR-17.11** If the server refuses a request, the ear never turns on and the channel stays as it was. A toast in the style of the existing Follow errors explains why, with distinct texts for: no permission; listener limit reached (for this channel or for the user); server too old (below 1.4). The toast is announced to screen readers.
- **FR-17.12** If the permission or the channel disappears while listening (ACL changed, channel deleted, user moved by a rule), the ear turns off and one toast names the channel. Nothing is retried in a loop.
- **FR-17.13** On servers below 1.4 the Listen switch is not offered in the tree and header; the menu item is shown disabled with the reason "Needs a newer server".

### 4.3 Remembering and restoring (phase A)

- **FR-17.14** Listened channels are remembered per saved server, keyed by channel path, the same way followed channels are (`followed_channel` table, `crates/store/src/db.rs:84-89`). They survive reconnects, server switches and app restarts.
- **FR-17.15** After each successful connect Mumcord restores the listeners for the union of followed and listened channels in one request, extending the existing restore step (`crates/engine/src/session/mod.rs:2972-2983`).
- **FR-17.16** If the server refuses some of them on restore, Mumcord shows a single summary toast ("Couldn't resume listening to N channels") instead of one per channel. The stored choice is kept and tried again on the next connect. It is not retried while connected.
- **FR-17.17** A channel that no longer exists under its stored path is skipped silently; its entry is kept (the channel may come back), consistent with Follow.

### 4.4 Volume per listened channel (phase B)

- **FR-17.18** Each listened channel has a volume from **0 % to 150 %**, default 100 %, in steps of 5 %. It applies to everyone heard from that channel through listening.
- **FR-17.19** The channel volume multiplies with the existing per-person volume and local mute. A locally muted person stays silent; a person set to 50 % in a channel set to 80 % is quieter than either alone.
- **FR-17.20** 0 % means "muted": the channel stays listened (ear on, shown with a muted ear and the label "Muted"), nothing is heard. This is different from stopping to listen.
- **FR-17.21** The volume is applied **inside Mumcord's own mixer**, on every server from 1.4 on, with the same loudness curve as the per-person slider (`volume_gain`, `crates/codec/src/mixer/mod.rs:132-139`). It does not depend on the server's "listener volume" feature, so there is no reduced behaviour on older servers. Changes fade over a few milliseconds and never click.
- **FR-17.22** The server-side listener volume (Mumble 1.5+, `set_listener_volume`, `supports_listener_volume`) is only used as a plain on/off marker, never for the slider value: `0` while a channel is only followed (as today, `crates/engine/src/follow.rs:216-219`), neutral `1.0` while it is listened. On 1.4 servers nothing is sent. Mumcord itself never applies a volume adjustment received from the server, so the two can never add up.
- **FR-17.23** Volume and the auto-lower choice are remembered per server and channel, **also after the user stops listening**, so listening again restores the previous level.

### 4.5 Auto-lower while the own channel talks (phase C)

- **FR-17.24** Each listened channel has a switch "Lower while my channel talks", default **on**. While it is on and someone in the user's own channel is talking, that listened channel drops to the lowered level, then returns.
- **FR-17.25** The trigger and timing are the ones of the existing auto-ducking (FR-2.76): anyone in the own voice channel talking, including the user, not counting muted or locally muted people; fade down in about 150 ms, back up about 800 ms after the last speech.
- **FR-17.26** The lowered level is **one adjustable global setting**, default 30 %, range 10–80 % in steps of 5 %, in Settings → Audio. It is a share of the channel's own volume: a channel at 80 % with a level of 30 % drops to 24 %.
- **FR-17.27** Auto-lower never changes the own channel, whispers, the system volume, or the stored channel volume.

### 4.6 Interaction with other features (phase A, verified again in B and C)

- **FR-17.28** **Deafen:** a deafened user hears no listened channels. The listeners stay registered; un-deafening brings the audio back without any new request.
- **FR-17.29** **Mute:** muting the microphone does not affect listening.
- **FR-17.30** **Whisper and shout:** a whisper or shout addressed to the user from someone in a listened channel is played as a whisper, at normal level, with the usual whisper indication. Channel volume and auto-lower do not apply to it. The user's own whisper targets are unaffected by listening.
- **FR-17.31** **Talking indicators:** people talking in a listened channel show the talking ring in the channel tree while the user actually hears them (mockup state 2). People talking in a followed-only channel show the ring as well, as they already do today, although they are not heard: the ring follows any voice the server delivers.
- **FR-17.32** **Do Not Disturb** and notification sounds: listening adds no sounds or notifications of its own.
- **FR-17.33** **Positional audio:** voices heard through listening are played flat (centred), even if they carry position data. Position data describes a game the listener is usually not in.
- **FR-17.34** **Linked channels and shouts from outside:** if audio arrives through listening from a speaker whose own channel is not listened, Mumcord uses the settings of the listened channel linked to it; with several candidates, the loudest. If none is linked and the speaker's channel (or one linked to it) is followed, the audio stays silent (FR-17.3). If the speaker sits in no channel the user is a listener of at all, the audio is a shout into one of those channels; it is played like other audio from a listened channel, with the settings of the loudest listened channel, because the server does not say which channel was shouted into. Without any listened channel it stays silent.

## 5. UI & UX

The mockup is binding for layout and wording unless a deviation is listed below.

**Channel right-click menu (mockup state 1 and "menu variant").** "Listen to channel" sits directly under the Follow item. Each item has a subtitle: Follow – "Read along in chat"; Listen – "Hear voices without joining". While listening, the item reads "Stop listening" with the subtitle "Hearing this channel", followed by an inline "Listening volume" slider and the "Lower while my channel talks" checkbox. The same menu opens from the channel name in the channel header. Anchor in code: the channel row's context menu (`ui/src/features/channels/treeRows.tsx:309`).

**Channel header.** Next to the existing "Following" toggle (`ui/src/features/channelheader/ChannelHeader.tsx:74`) sits a "Listen" / "Listening" toggle button with the ear icon. Clicking "Listen" starts listening; clicking "Listening" opens the volume popover.

**Channel tree (mockup state 2).** A listened channel shows an accent bar and an **ear pill**. The own channel keeps its green bar. A followed-only channel shows the star and no ear. Clicking the ear pill opens the volume popover.

**Volume popover (mockup state 3).**

```text
┌──────────────────────────────────────────────┐
│ Listening to Strategy Room                   │
│ You hear this channel. Your voice stays in   │
│ Raid Night. People there can see that you    │
│ are listening.                               │
│                                              │
│ Volume                                  80%  │
│ ├───────────────●──────┼──────────────┤      │
│ Muted               100% Default       150%  │
│                                              │
│ [✓] Lower while my channel talks             │
│     Drops to 30% while someone in Raid Night │
│     is speaking, then fades back.            │
│                                              │
│ [ear] Stop listening                         │
└──────────────────────────────────────────────┘
```

**Refusal (mockup state 4).** Toast "Can't listen to Strategy Room" with the reason underneath; the header button stays on "Listen".

**Settings → Audio.** A new group "Listened channels" directly below the existing "Video sound" ducking group (`ui/src/features/settings/sections/DuckingGroup.tsx`), with one slider "Level while my channel talks" (10–80 %). The per-channel on/off stays in the popover. Findable through settings search ("listen", "lower", "ducking").

**Deviations from the mockup, with reasons:**

1. The ear pill shows the percentage only when it is not 100 %. At 100 % it shows the ear alone. Reason: a calmer tree; the number is only interesting when it differs from normal.
2. The popover gets one extra sentence, "People there can see that you are listening." Reason: privacy, see below.
3. The "30%" in the checkbox help text shows the current global level instead of a fixed number.
4. The 100 % tick label under the slider, slightly clipped in the mockup, must be fully visible.
5. The end labels "Muted", "Default" and "150%" drawn under the slider in the sketch above are hidden in the mockup and are not shown; only the 100 % mark carries a label. The current value ("Muted" at 0 %) stands next to "Volume".

**Privacy: what others see.** Mumble shows listeners to everyone in the channel, and so does Mumcord: a listener appears in that channel's member list with an ear icon and the label "Listening only" (FR-2.58, `ui/src/features/members/MembersPanel.tsx:307`). This is the same for Follow today, because both are the same thing to the server; other people cannot tell whether someone follows or listens. Mumcord cannot hide it and does not try. The popover says so in plain words. Nothing new is shown about other people, and nobody sees the user's volume or auto-lower settings.

**Starting and stopping, summarised.** Start: right-click menu, header button. Stop: right-click menu, popover ("Stop listening"), header button via the popover. Recommendation: no single-click stop on the pill, because the pill opens the volume popover and an accidental click should not cut the audio.

**Keyboard and accessibility.**

- Everything is reachable without a mouse: the tree's context menu opens with the Menu key or Shift+F10 (`ui/src/features/channels/ChannelTree.tsx:440`); the ear pill and the header button are real buttons in the tab order; the popover traps focus, closes with Escape and returns focus to the control that opened it.
- No new global hotkey in this feature (see section 2.2).
- Screen-reader names: pill "Listening to {channel}, volume {n} percent, open volume"; header toggle uses `aria-pressed`; the slider is a native range input with `aria-valuetext` ("80 percent", "Muted"); the checkbox help text is linked with `aria-describedby`.
- State is never shown by colour alone: the accent bar is always paired with the ear icon.
- Toasts for refusals are announced through the existing live region.
- Light and dark theme, system scaling. Dark and light screenshots of states 1–4 and the settings group go to `docs/images/screenshots/` with each phase's pull request.

## 6. Audio & network

- **Protocol:** only standard Mumble messages, already implemented in `mumble-client-protocol` 0.2: `listen` / `unlisten` (`UserState.listening_channel_add/remove`) and, on 1.5+, `set_listener_volume`. No private extension, nothing on the server.
- **Recognising listened audio:** the server marks audio that reaches the user only because of listening (context "Listen"; exposed as `via_listener`, passed to the mixer in `crates/engine/src/voice.rs:843-854`). A person in the user's own channel is never marked this way, so own-channel audio is never affected by listen settings.
- **Mixing:** today the mixer silences all `via_listener` audio with one global switch (`discard_listener_audio`, `crates/codec/src/mixer/mod.rs:162`, `:340`). It is replaced by a gain per speaker for listened audio: 0 for followed-only channels, the channel's volume (times the auto-lower factor) for listened channels. The engine works out the gain from the speaker's channel and sends it to the mixer through the existing lock-free command path (`crates/codec/src/mixer/playback.rs:195`, `:482`). The audio thread does no lookups, allocations, locks or logging for this.
- **Bandwidth:** the server sends the voice of every listened *and followed* channel, as it does today for followed ones. Listening itself adds no traffic beyond what Follow already causes for the same channel.
- **Latency, codec, jitter buffer:** unchanged. Listened voices use the same Opus decoding and jitter buffering as any other voice. The mixer's limit of 32 simultaneous speakers (`MAX_SPEAKERS`, `crates/codec/src/mixer/mod.rs:31`) stays.
- **Minimum server:** Mumble 1.4 for everything in this spec. 1.5 only adds the on/off marker of FR-17.22.

## 7. Data & state model

| Entity | Field | Type | Required | Rules/notes |
|---|---|---|---|---|
| Listened channel (new table, per saved server) | `server_id` | integer | yes | References the saved server; deleted with it |
| | `channel_path` | text | yes | Path below the root, same format as `followed_channel`; key together with `server_id` |
| | `listening` | boolean | yes | Whether Listen is on. `false` rows only keep volume and auto-lower (FR-17.23) |
| | `volume_percent` | integer | yes | 0–150, default 100 |
| | `lower_while_talking` | boolean | yes | Default `true` |
| App settings | `listenDuckingPercent` | integer | yes | 10–80, default 30; the global lowered level (FR-17.26) |
| Followed channel (existing) | – | – | – | Untouched |

States of one channel, as the user sees them:

```mermaid
stateDiagram-v2
    [*] --> Off
    Off --> Requesting: Listen
    Requesting --> Listening: server confirms
    Requesting --> Off: refused or timeout (toast)
    Listening --> Lowered: own channel talks, auto-lower on
    Lowered --> Listening: about 800 ms after last speech
    Listening --> Paused: joined that channel, deafened, or voice not on this server
    Paused --> Listening: condition gone
    Listening --> Off: Stop listening, or permission or channel lost (toast)
```

One schema migration adds the table; it follows the existing migration order.

## 8. Technology & architecture

- **`engine`:** Listen commands live next to Follow in `crates/engine/src/follow.rs` and reuse its confirm-or-deny waiting, denial mapping and error kinds (`ServerTooOld`, `PermissionDenied`, `ListenerLimitReached`). A small shared helper decides when the server-side listener is added or removed (the "at least one of Follow/Listen" rule, FR-17.2), so Follow's behaviour cannot drift. The restore step in `session/mod.rs` uses the union of both sets. The engine also computes each speaker's listen gain and whether the speaker follows auto-lower. The "own channel is talking" signal of FR-2.76 lives in the UI (`ui/src/features/watchparty/ducking.ts`): it is reused as it is, and sends the lowered level to the engine next to the one for video sound (`listen_set_lowered_level`); the mixer fades to it with the steps of the existing ducking.
- **`codec` (mixer):** the global discard switch becomes a per-speaker listen gain with ramping (section 6). Listened audio skips positional placement.
- **`store`:** new table and accessors in the style of the follow accessors; one settings key.
- **`src-tauri` and UI:** new commands and events through tauri-specta as usual. UI pieces: a `listen` feature folder beside `ui/src/features/follow` (store, control hook, ear pill, popover), small additions to the tree rows, the channel header and the Audio settings page. State and presentation stay separated, as in the follow feature.
- **Why this shape:** all building blocks exist (listener protocol, denial handling, per-speaker gains, ducking signal, path-keyed storage). The feature mostly connects them, which keeps each phase small and keeps Follow's tested code path intact.
- No new dependencies, no platform-specific code, no secrets.

## 9. Non-functional requirements

- **Audio thread:** no blocking, allocation, locks, I/O or logging added to the real-time path. Gain changes are ramped.
- **Performance:** a volume drag sends at most one mixer update per animation frame and writes to the store only when the drag ends (spec 12 write rules).
- **Privacy:** no channel names, people or audio in logs. Volume and auto-lower settings never leave the device. What others can see is described in section 5.
- **Security:** channel names in toasts and labels are untrusted server input and are rendered as plain text.
- **Compatibility:** unmodified Mumble servers 1.4, 1.5 and 1.6; other clients see a normal channel listener.
- **Platforms:** all desktop platforms, no differences.
- **Accessibility and theming:** as in section 5.

## 10. Build, packaging & release

No new dependencies, packages, CI steps or signing changes. All three phases target `milestone/0.11.0`. Each phase adds a `CHANGELOG.md` entry under "Added" and its screenshots.

## 11. Acceptance criteria (verifiable in the running client)

All criteria run on Linux against the local test servers from `testenv/` (`v15` unless stated), with a `mumbot` test bot that joins a channel and plays a voice clip, as in `crates/engine/tests/live_talk.rs`. "Heard" and "level" are checked in automated live tests through the engine's test audio backend, and by ear in the running client. Channels Lobby, Raid and AFK exist on every test server.

**Phase A – listen on/off and display**

- **AC-17.1** User in Lobby, bot talks in Raid. Not listening → nothing heard, no talking ring in Raid (the user is not a listener of it at all). Right-click Raid → "Listen to channel" → the bot is heard, Raid shows accent bar and ear pill, the bot shows the talking ring. "Stop listening" → silent again, ear gone.
- **AC-17.2** Follow Raid only (star) while the bot talks → nothing heard, no ear. Add Listen → heard. Unfollow while listening → still heard. Stop listening as well → a second client sees the user disappear from Raid's member list.
- **AC-17.3** While the user listens to Raid, a second client in Raid sees the user in the member list with the ear icon "Listening only"; the user's microphone is not heard in Raid even with voice activation open.
- **AC-17.4** Listen to Raid and AFK with one bot talking in each → both heard at once.
- **AC-17.5** Listen to Raid, quit and restart Mumcord, connect → Raid is listened again without any action. Same after a forced reconnect (short server restart).
- **AC-17.6** Test server `limit` (listeners per channel and per user set to 0): Listen → ear never turns on, toast names the listener limit, a screen reader announces it.
- **AC-17.7** On `v15`, deny `Listen` on Raid through a channel ACL (as SuperUser) → the menu item is disabled with the reason; remove the permission while the user is already listening → the ear turns off and one toast appears.
- **AC-17.8** Test server `v13` → no ear controls in tree and header; menu item disabled with "Needs a newer server". Test server `v14` → AC-17.1 passes unchanged.
- **AC-17.9** Listen to Raid, then join Raid → bot heard normally, ear pill hidden; go back to Lobby → listening is active again.
- **AC-17.10** Deafen while listening → silence; un-deafen → heard again. Mute the microphone → listening unaffected.
- **AC-17.11** The bot whispers to the user from the listened channel → played as a whisper with the whisper indication.
- **AC-17.12** Keyboard only: focus Raid in the tree, open the menu with Shift+F10, start listening, tab to the ear pill, open the popover, stop listening, Escape returns focus. No mouse needed.
- **AC-17.13** With listening restored but refused on reconnect for two channels (switch the user to the `limit` server data or lower the limit) → exactly one summary toast.

**Phase B – volume**

- **AC-17.14** Listening to Raid at 100 %: set the slider to 50 % → the bot is clearly quieter; 150 % → louder than 100 %; the pill shows the figure, and no figure at 100 %. A person in the own channel keeps their level throughout.
- **AC-17.15** Slider to 0 % → silent, pill shows the muted ear and "Muted", the second client still sees the user as listener.
- **AC-17.16** Channel at 50 % and the bot's per-person volume at 50 % → quieter than either setting alone; locally mute the bot → silent.
- **AC-17.17** Set Raid to 60 %, stop listening, restart Mumcord, listen again → slider is at 60 %.
- **AC-17.18** Repeat AC-17.14 on `v14` (no server-side listener volume) → identical behaviour.
- **AC-17.19** The slider is operable with arrow keys (5 % steps), announces its value, and the same slider appears inline in the right-click menu of a listened channel.

**Phase C – auto-lower**

- **AC-17.20** Listening to Raid with a bot talking there continuously; a second bot talks in the user's own channel → Raid drops to about 30 % of its volume and returns about 1 s after the second bot stops. Automated check: measured level ratio within tolerance.
- **AC-17.21** Untick "Lower while my channel talks" for Raid → no drop. Listen to AFK with the box ticked at the same time → only AFK drops.
- **AC-17.22** Settings → Audio → set the level to 60 % → the drop goes to 60 %; the popover's help text shows 60 %; settings search for "listen" finds the group.
- **AC-17.23** The user's own speech triggers the drop as well; a locally muted person talking in the own channel does not.
- **AC-17.24** Dark and light screenshots of mockup states 1–4 and the settings group are committed to `docs/images/screenshots/`.

## 12. Decision log

| Question | Decision | Note |
|---|---|---|
| Listen vs Follow | Two independent switches, one shared server listener | Section 1; Follow unchanged |
| Voice of followed-only channels | Stays silent | Mockup question 3; star means chat only |
| Start/stop | Right-click menu and header button to start; menu and popover to stop; pill opens popover | No accidental stop by a stray click |
| Display | Accent bar plus ear pill in the tree; percent in the pill only when not 100 % | Mockup question 1; calmer tree |
| Reconnect / server switch | Remembered per server by channel path, restored on every connect | Same model as Follow |
| Refused on restore | One summary toast, choice kept, retried on next connect only | Permission problems are often temporary |
| Permission and limits | Server decides; known-missing permission disables the item; clear toasts | Reuses Follow's error handling |
| Privacy | Others see a listener with an ear, as in Mumble; popover says so; nothing can be hidden | Same wire state as Follow |
| Volume range | 0–150 %, default 100 %, 5 % steps | Mockup question 2; see below |
| Where volume is applied | In Mumcord's mixer, on every server | No fallback needed on 1.4 |
| Server-side listener volume | Only 0 (followed-only) or 1.0 (listened), never the slider value | Avoids double application and server writes while dragging |
| Auto-lower amount | One global adjustable level, default 30 %, 10–80 % | Mockup question 4; same range as video ducking |
| Auto-lower switch | Per channel, default on | As drawn in the mockup |
| Deafen / mute | Deafen silences, listeners stay; mute irrelevant | – |
| Whisper | Plays as whisper, untouched by channel volume and auto-lower | – |
| Positional audio | Listened voices play flat | – |
| Recording | Not part of this feature | Mumcord records nothing |

**Why 150 % and not 200 %:** the per-person slider goes to 200 % (`MAX_VOLUME`, `crates/codec/src/mixer/mod.rs:35`), and the two multiply. Mumcord's loudness curve makes 150 % already about +10 dB; 200 % on top of a person at 200 % would drive the output limiter hard and sound distorted. A listened channel is background by nature, so the need is mostly "quieter", rarely "much louder". 150 % matches the mockup and leaves headroom; raising it later is a one-line change that breaks nothing.

**Why local mixing instead of the server's listener volume:** it works the same on every server from 1.4, reacts instantly, needs no network traffic while dragging, and keeps the setting private on the device.

**Why an adjustable auto-lower level:** Mumcord already has exactly this control for video sound (10–80 %, default 30 %, FR-2.76). A fixed value would be the only non-adjustable ducking in the app, and the extra slider costs very little.

## 13. Open points & risks

Open questions. Building can start on the recommended default of each.

- **Q1 – Chat of listen-only channels.** The server delivers chat to every listener, so a listen-only channel receives messages. *Default: handle them like any received message (history, unread badge), no star.* Alternative: listening automatically switches Follow on, so the star always tells the truth about chat.
- **Q2 – Auto-lower default.** *Default: on for every newly listened channel.* Alternative: off, opt-in per channel.
- **Q3 – Does the user's own speech trigger auto-lower?** *Default: yes, same as video ducking (FR-2.76).* Alternative: only other people.
- **Q4 – Maximum volume.** *Default: 150 %.* Alternative: 200 % to match the per-person slider.
- **Q5 – Mirror the slider to the server on 1.5+,** so the official Mumble client of the same registered user shows the same value. *Default: no.* It needs loudness-curve conversion and writes to the server.
- **Q6 – Listened channels on a server where voice is not active.** *Default: paused and shown dimmed (FR-17.9).* To be confirmed against how multi-server playback behaves today.
- **Q7 – A keyboard shortcut or global hotkey for Listen.** *Default: none in this feature.*

Risks:

- **Shared mechanism with Follow.** The add/remove rule (FR-17.2) touches Follow's code path. Covered by AC-17.2 and Follow's existing tests, which must stay green unchanged.
- **Linked channels and shouts.** Confirmed in phase A with live tests against Mumble 1.4.230, 1.5.735 and 1.6.1001 (`crates/engine/tests/live_listen.rs`); all three behave the same:
  - *Talk in a channel linked to a listened one:* arrives marked as listener audio, with the speaker still shown in their own (not listened) channel. FR-17.34 applies as written; the link is followed transitively.
  - *Whisper to the user from a listened channel:* arrives marked as a whisper, never as listener audio. FR-17.30 applies as written.
  - *Shout into a listened channel by someone outside it:* arrives marked as **plain listener audio, without a shout mark**, and the speaker's own channel is neither listened nor linked. Decision: it is **played**, like the people inside the listened channel hear it, because it is audio the server delivers for that channel (FR-17.34). The server gives no way to tell which channel was shouted into, so two limits remain: a shout into a channel that is only followed is also played while at least one other channel is listened to, and a shout by someone who sits in a followed-only channel stays silent.
  - *The server keeps a listener registered when its `Listen` permission is taken away* and sends no notice. Mumcord therefore ends listening itself when the channel's refreshed permissions no longer include `Listen` (FR-17.12).
  - *Talking rings:* people talking in a followed-only channel already showed the talking ring before this feature, because the ring follows any received voice (`crates/codec/src/mixer/tests.rs`, "Muted and discarded speakers still show as talking"). FR-17.31 first said they show none; it now describes the existing behaviour, and the app is unchanged.
- **Listener limits are shared.** A user who follows many channels may hit the server's per-user limit when adding Listen. The toast must say "limit", not "permission".
- **Renamed channels** lose their stored Listen choice and volume, as Follow does today, because both are keyed by path.
- **Translations** for all locales depend on the normal process (human pass tracked in #291).

## 14. Impact on the roadmap

None on epics. Closes two gaps from the feature comparison with the official Mumble client (1.4 listening, 1.5 listener volume, 1.6 auto-lower). Ships in 0.11.0.

## 15. Implementation split

Three phases, each its own small pull request against `milestone/0.11.0`, each verifiable on its own against the local test server. Later phases only add; none changes what an earlier one delivered.

| Phase | Content | Requirements | Acceptance |
|---|---|---|---|
| **A – Listen on/off and display** | Engine commands, shared listener rule with Follow, storage and restore, mixer plays listened audio at 100 %, menu item, header button, ear pill, accent bar, talking rings, refusals, popover with only the explanation and "Stop listening" | FR-17.1 – FR-17.17, FR-17.28 – FR-17.34 | AC-17.1 – AC-17.13 |
| **B – Volume** | Per-channel gain in the mixer, slider in popover and menu, percent in the pill, muted state, persistence | FR-17.18 – FR-17.23 | AC-17.14 – AC-17.19 |
| **C – Auto-lower** | Per-channel checkbox, ducking factor, global level in Settings → Audio | FR-17.24 – FR-17.27 | AC-17.20 – AC-17.24 |

Phase A alone already closes issue #873; phases B and C together close #863.
