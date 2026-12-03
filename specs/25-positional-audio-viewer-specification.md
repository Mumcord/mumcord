# Mumcord · Feature 25 – Positional audio: viewer, hotkey and leaving Beta · Specification

> Status: Draft for review (open questions in section 13 carry defaults, so building of phases A and B can start) · As of: 2026-12-03
> Sources: issue #868 ("Positional audio: viewer, hotkey and leaving beta") and its mockup ([overview](https://gist.githubusercontent.com/ToBee94/77bd7d23d6ee34ce48aaa11f30582a9c/raw/78b7f1a7847ce4770a557306931c578b58e1ef64/overview.png), [HTML source](https://gist.github.com/77bd7d23d6ee34ce48aaa11f30582a9c)) with its four open design questions
> Builds on: `specs/01-foundation-specification.md` (positional audio FR-1.41 to FR-1.43, the "3D" icon and quick-settings switch FR-1.72, the Beta marking FR-1.73, AC-1.31, AC-1.32, AC-1.55), `specs/02-multi-server-themes-specification.md` (positional audio follows the voice server, FR-2.2; leaving Beta postponed, Q4.4), `specs/03-comfort-polish-specification.md` (global hotkeys), `specs/17-channel-listening-specification.md` (listened voices play flat, FR-17.33), `specs/19-mumble-plugins-specification.md` (third-party Mumble plugins in helper processes; positional data from them in phase B, FR-19.49; moving the Game plugins there as phase D, Q7). All decisions there stay valid.
> Numbering: file number 25 → requirement IDs `FR-25.x` and `AC-25.x`. Standalone feature of milestone 0.11.0, not a roadmap epic. Base branch: `milestone/0.11.0` (currently collected on `train/0.11.0`).

## 1. Goal & context

Positional audio places the voices of people who play the same game around you: a teammate standing to your left is heard from the left, and someone far away is quieter. Mumcord has had this since 0.3.0, marked "Beta". Two things make it hard to use and hard to trust today:

1. **Nobody can see whether it works.** The settings only say which game is delivering positions. If a voice sounds wrong, the user cannot tell whether the game, the plugin, the other person's client or Mumcord is at fault.
2. **It cannot be switched quickly.** Turning it on or off means opening settings or quick settings, which is awkward in the middle of a game.

And a third, product-side point: positional audio has carried the Beta badge for a long time without any rule for when it may lose it.

This feature adds a **viewer** that shows where the people you hear are relative to you, two **hotkey actions** (toggle positional audio, open the viewer), and a set of **concrete, checkable criteria** for leaving Beta plus the exact UI change once they are met.

What exists today (verified in the code on `train/0.11.0`):

- **Engine.** `crates/engine/src/positional.rs` asks the position sources every 20 ms (`POLL`, `:30`) for a game, but only while the setting is on (`:3-4`). The first source with an active game wins: its camera pose becomes the listener of the playback mixer, its context and identity are announced to the server like the official client does, and the own avatar position goes into every outgoing voice packet (`:5-12`). People whose voice packets carry a position are reported as "sending positions" (the "3D" icon) until 3 seconds pass without such a packet (`SENDING_TIMEOUT`, `:32`). The status handed to the UI is `PositionalStatus` with `enabled`, `source` (for example "Mumble Link"), `game` and the list of `senders` (`:34-44`).
- **Where other people's positions come from.** A position arrives only inside a person's voice packet, so only while that person talks. The session task notices it per packet (`crates/engine/src/session/connection.rs:288-297`), and the playback mixer uses it to place the voice (`crates/codec/src/mixer/mod.rs:331`). Listened channels are never placed (`mod.rs:328-333`, FR-17.33). The server forwards positions only between people with the same game context (`positional.rs:9-10`), so everyone who has a position is in the same game as you.
- **3D placement.** `crates/codec/src/spatial.rs` places a voice relative to the listener with level difference, time difference and head shadow (`:1-12`). Loudness is full up to the minimum distance and silent from the maximum distance, falling naturally in between (`distance_gain`, `:160-171`). The listener is shared lock-free with the audio thread (`Listener`, `:98-150`). Coordinates follow Mumble's convention, in metres (`:15-16`).
- **Settings.** `PositionalSettings` holds `enabled` (default off), `min_distance` (default 1 m) and `max_distance` (default 15 m), "same defaults as the official Mumble client" (`crates/store/src/settings.rs:480-496`). The UI is `ui/src/features/settings/sections/PositionalGroup.tsx` with the switch, the two distance fields and the Beta badge on title and switch (`:64-72`), shown under Settings → Gaming next to the Game plugins (`ui/src/features/settings/SettingsPages.tsx:195-201`).
- **Position sources.** Mumble Link (`crates/positional/src/link.rs`, `shm.rs`) and the official Mumble game plugins loaded in-process (`crates/positional/src/plugins/`, switched individually in `ui/src/features/settings/sections/GamePluginsGroup.tsx`). Both plug into the engine's `PositionSource` interface. Spec 19 adds third-party Mumble plugins in helper processes (`ui/src/features/mumblePlugins/`); in its phase B they become a position source too (FR-19.49), and phase D may move the Game plugins into helper processes (spec 19, Q7).
- **Beta marking.** The shared badge is `ui/src/components/BetaBadge.tsx`. Settings → Advanced shows every Beta switch in one card, including positional audio and a row leading to the Game plugins (`ui/src/features/settings/sections/BetaFeaturesCard.tsx:12-24`, `:52-60`). Quick settings keep Beta switches in a collapsible "Beta" group (`ui/src/features/userpanel/QuickSettings.tsx:38`, `:138-139`, `:490-501`).
- **Hotkeys.** The actions are an enum in the store (`crates/store/src/settings.rs:659-677`), mirrored for the UI (`src-tauri/src/commands/hotkeys.rs:17`) and listed in Settings → Hotkeys (`HotkeysCard` in `ui/src/features/settings/sections/HotkeysSection.tsx:62`; order in `BEFORE_CHANNELS`/`AFTER_CHANNELS`, `:39-51`). There is no positional action yet.
- **UI status.** `ui/src/features/positional/` holds the "3D" icon (`PositionalBadge.tsx`) and its store of senders (`positionalStore.ts`).
- **Tests.** The test game plugin `crates/positional/examples/test_plugin.rs` "finds its game" when a program with a configured name runs and returns fixed positions (`:1-8`). The live test `crates/engine/tests/live_positional.rs` runs against the local test server (`:1-3`). The E2E suite `e2e/specs/positional/positional.e2e.ts` covers AC-1.31, AC-1.32 and AC-1.55 with a fake Mumble Link game (`e2e/specs/positional/fake-link.py`, avatar and camera at the origin looking along +Z) and Mumbot test bots that play speech with a fixed position and game context (`positional.e2e.ts:177-200`).

**About "as the official client does".** The official Mumble client's positional audio viewer is a diagnostic table: it shows the raw numbers of your **own** game data (avatar and camera position, direction, context, identity). It shows nobody else. The mockup goes further with a map of the people you hear. This spec keeps both: the map and list as the main view, and the official client's raw table of your own data as a "Details" section, so that people who know Mumble find what they expect.

## 2. Scope

### 2.1 In scope

- **Phase A – Viewer:** a dialog with a map and a text list of the people whose voices are placed around you, the status of the position source, an empty state, and a "Details" section with your own raw game data. Opened from Settings → Gaming, quick settings and a hotkey.
- **Phase B – Hotkeys:** two new hotkey actions, "Toggle positional audio" and "Open positional audio viewer", both without a default key.
- **Phase C – Leaving Beta:** the criteria (section 4.4), the recorded checklist, and the switch that removes the Beta marking from positional audio once the product owner signs off.
- Settings → Gaming wording aligned with the mockup ("Full volume up to", "Silent beyond"), which matches today's texts.
- Translations for all shipped locales, accessibility, dark and light theme.

### 2.2 Out of scope / later

- **No new fade-out curve setting** (mockup question 1, see section 8.4). The minimum and maximum distance stay the only distance settings.
- **No viewer in the in-game overlay** (mockup question 3, see section 8.4).
- No separate pop-out window for the viewer (mockup question 2); possible later if users ask for it.
- No hold-to-enable ("push-to-positional") hotkey (section 4.2).
- No new data from the server and no new data sent to it. The viewer shows only what Mumcord already receives.
- No change to how voices are placed (`spatial.rs`), to the "3D" icon or to the position sources.
- Game plugins do **not** leave Beta with this feature; they follow spec 19 phase D (section 4.4).
- No history or recording of positions; nothing about positions is stored on disk.
- Mobile apps (positional audio is desktop only, `specs/05-mobile-app-specification.md:35`).
- No change to any Mumble server, Mumbot or Mumpeer.

## 3. Roles & permissions

There are no roles. Everything in this feature happens on the user's own computer and shows only data that already reaches it.

| Who | Sees in the viewer | Why |
|---|---|---|
| The user | Their own position source, game name, and in "Details" their own raw game data | It is their own data |
| People in the same game on the voice server | Their name, direction and distance from the user, while their voice carries a position | Mumcord already receives this in their voice packets and already uses it to place their voice |
| Everyone else (other games, no game, listened channels, other servers) | Nothing | Mumcord has no position for them, or does not use it (FR-17.33, FR-2.2) |

## 4. Functional requirements

### 4.1 Phase A – the viewer

**What it shows**

- **FR-25.1** The viewer is a dialog in the main window titled "Positional audio" (layout in section 5.1). It has a **status chip**, a **map**, a **list** of people, a **footer** with the map orientation switch and a legend, and a collapsible **"Details"** section.
- **FR-25.2** The status chip shows the current position source and game exactly as Settings → Gaming already does (`PositionalStatus.source`/`game`, for example "Mumble Link · Rocket Arena"), with a dot that is green while a game delivers positions and grey otherwise. It works the same for every source: Mumble Link, a Game plugin in the Mumcord process, and a Mumble plugin in a helper process (spec 19, FR-19.49, and later phase D). The viewer never asks a source directly; it only uses what the engine already has.
- **FR-25.3** The map is a top-down view centred on **you**, where "you" is the listener the mixer uses (the camera pose of the game), so that the picture always matches what is heard. It shows:
  - you in the centre, with a cone for the direction you look;
  - three distance rings: the minimum distance ("full volume"), half of the maximum distance, and the maximum distance ("silent beyond") as the outer edge; each ring is labelled in metres;
  - every person in range (FR-25.6) as their avatar or initial with name and distance below it.
- **FR-25.4** The list shows the same people as the map, one row each: avatar, name, a direction text, and the distance. The direction text uses eight sectors of 45°: "ahead", "ahead right", "right", "behind right", "behind", "behind left", "left", "ahead left". If the height difference is 2 m or more, "above" or "below" is added ("ahead left, below"). The list heading says how many are in range ("Nearby · 5 of 6 in range").
- **FR-25.5** Talking is shown in three ways at once, never by colour alone: a ring around the person on the map plus a dashed line from you to them, a highlighted list row, and the word "Talking" in front of the direction text.
- **FR-25.6** Who appears: a person appears once a voice packet from them with a position has been received on the voice server, while your own game delivers positions. People heard through channel listening never appear (FR-17.33). A person is "in range" when their distance is at most the maximum distance; people farther away are listed at the bottom as "Out of range" with "> {max} m" and are not drawn on the map.
- **FR-25.7** Positions of others arrive only while they talk. The viewer therefore shows the **last heard position**: up to 3 seconds after the last positional packet (the existing `SENDING_TIMEOUT`) the person is shown normally; after that they are drawn faded with "Last heard {n} s ago" in the list; **30 seconds** after the last positional packet they are removed (Q5). A person is also removed at once when they leave the voice server or the channel, or when your own game stops delivering positions.
- **FR-25.8** Distances are shown in whole metres ("34 m"), below 1 m as "< 1 m", formatted for the user's locale. Game units are treated as metres, as Mumble does (`spatial.rs:15-16`).
- **FR-25.9** Map orientation: **"Facing up"** (default) turns the map with your view, so "ahead" is always up and the map matches what you hear. **"North up"** keeps the game's axes fixed (forward axis of the game up) and turns the cone instead. The choice is remembered across restarts.
- **FR-25.10** "Details" (collapsed by default) shows your own raw game data, like the official client's viewer: avatar position, avatar direction, camera position, camera direction (each as x, y, z in metres with one decimal), the game context and the game identity as plain text. These are your own values; nobody else's context or identity is ever shown (Mumcord does not receive them).

**States**

- **FR-25.11** Positional audio is off: the viewer shows "Positional audio is off" and a "Turn on" button that switches the same setting as Settings, quick settings and the hotkey (FR-1.72, FR-25.18). Nothing is read from any game while it is off (unchanged, `positional.rs:3-4`).
- **FR-25.12** Positional audio is on but no game delivers positions: the empty state of mockup screen 4 — "Waiting for a game with Mumble Link", a short explanation, the chip "No game detected", and two buttons: "Game plugins…" (opens Settings → Gaming at the Game plugins) and "Learn which games work" (opens the Mumcord wiki page "Positional audio" through the existing external-link path, Q6).
- **FR-25.13** A game delivers positions but nobody else has a position yet: the map shows only you, and the list says "Nobody nearby has a position yet. Positions of others arrive while they talk."
- **FR-25.14** Not connected to any server: the map still shows you and the "Details" section works, so a user can check their own game alone; the list says "Not connected to a voice server."
- **FR-25.15** All states update live while the dialog is open (a game starts or stops, the setting changes, people come and go).

**Update rate and cost**

- **FR-25.16** While the viewer is open, the backend sends the UI at most **10 updates per second**, and only when something changed. While it is closed, nothing is computed or sent for it, and no extra work runs in the engine beyond remembering each person's last position (FR-25.17).
- **FR-25.17** The engine keeps the last received position and its time per person, in the session task where voice packets are already handled (`connection.rs:288`), never on the audio thread. The relative direction and distance are computed in the backend against the same listener the mixer uses (`Listener::state`, `spatial.rs:146`), so the UI only draws. The memory is cleared on disconnect and when positional audio is switched off.

**Opening and closing**

- **FR-25.18** The viewer opens from: the button "Show viewer" in Settings → Gaming → Positional audio (mockup screen 3), a row "Positional audio viewer" in quick settings next to the positional audio switch, and the hotkey of FR-25.22. It closes with the close button or Escape and returns focus to where it was opened from. Opening it again while open does nothing; the hotkey closes it when open (toggle).
- **FR-25.19** The viewer is available whenever positional audio is available on the platform, whether positional audio is on or off, and regardless of the Beta state.

### 4.2 Phase B – hotkeys

**Decision: two toggle actions, no hold mode, no default keys.**

- **FR-25.20** New hotkey action **"Toggle positional audio"**: each press switches positional audio on or off. It is the same setting as in Settings, quick settings and the viewer, so all of them follow at once (FR-1.72). The new state is confirmed with the same kind of feedback the existing toggle hotkeys give, and announced politely to screen readers ("Positional audio on" / "Positional audio off").
- **FR-25.21** There is **no hold mode** ("positional audio only while the key is held"). Positional audio is a choice for a whole game session, not for a moment; a hold mode would mainly produce sudden jumps of all voices from "around me" to "flat" and back. The official client offers no such mode either.
- **FR-25.22** New hotkey action **"Open positional audio viewer"** (mockup question 4: yes). It brings the main window to the front and opens the viewer; pressing it again closes the viewer.
- **FR-25.23** Both actions start **without a key** ("Not set", as in mockup screen 3b). A default key could collide with game controls, and most users never need these actions. They are listed in Settings → Hotkeys after the member-column action and before "Open quick settings" (`AFTER_CHANNELS`, `HotkeysSection.tsx:46-51`), and follow every existing hotkey rule: global, conflict detection with other actions and push-to-talk, the same key recorder.
- **FR-25.24** Settings → Gaming → Positional audio shows the key of "Toggle positional audio" with a "Change…" button that jumps to its row in Settings → Hotkeys (mockup screen 3). There is one place to set a key; the Gaming page only shows it.
- **FR-25.25** The toggle works while Mumcord is in the background or minimised, like every other global hotkey, and also when no server is connected (it changes the setting).

### 4.3 Settings → Gaming adjustments (phases A and B)

- **FR-25.26** Settings → Gaming → Positional audio gets, below the distance fields: the hotkey line of FR-25.24, a status line "Positions from: {source} – {game}" (the existing status, `PositionalGroup.tsx:29-32`), and the "Show viewer" button. The existing distance labels already read "Full volume up to (metres)" and "Silent beyond (metres)"; they stay. No fade-out select is added (section 8.4).

### 4.4 Phase C – criteria for leaving Beta

**Recommendation in one sentence: positional audio (the setting, Mumble Link, 3D placement, viewer and hotkeys) leaves Beta when every criterion below is checked and the product owner signs the recorded checklist; the Game plugins keep their Beta badge until they run in helper processes (spec 19 phase D).**

Why split: the Game plugins are native libraries loaded inside the Mumcord process today; a crashing plugin takes Mumcord with it (`crates/positional/src/plugins/mod.rs:14-17`). That risk is about the plugin host, not about positional audio, and spec 19 phase D fixes it. Positional audio itself can be stable before that.

- **FR-25.27** The checklist is recorded in `docs/positional-audio-beta-exit.md`: each criterion with date, version, platform, the person who checked it and the result (pass, fail, or "not our bug" with a link). It is written during phase C and reviewed in the phase C pull request.

**C1 – Automated, on Linux (CI and local test server)**

- **FR-25.28** The positional E2E suite (`e2e/specs/positional/positional.e2e.ts`: AC-1.31, AC-1.32, AC-1.55) and all AC-25.x E2E tests pass in **five consecutive CI runs** on the milestone branch, without retries.
- **FR-25.29** The live test `crates/engine/tests/live_positional.rs` passes against the local test servers `v14`, `v15` and `v16` (`testenv/up.sh`), so both voice packet formats are covered.
- **FR-25.30** Unit tests exist and pass for: the placement and distance curve (`spatial.rs`), the viewer geometry (direction sectors, height words, out of range, "Facing up"/"North up"), and the engine's last-position memory (FR-25.7, FR-25.17).

**C2 – Manual, on Linux with a real game**

- **FR-25.31** Minecraft Java Edition with a Mumble Link mod: two players, one with Mumcord and one with the official Mumble client 1.5, on the local test server in the same channel. Each hears the other from the correct side and front/back while walking around, and the viewer shows the other player in the matching direction and distance.

**C3 – Manual, on Windows with real games** (needs a Windows PC; cannot run in Linux CI)

- **FR-25.32** Each game below is played by two people, one with Mumcord and one with the official Mumble client 1.5 as reference, both on the same server and in the same channel. For each game: (a) Mumcord shows the source and game in the status line; (b) both directions are heard correctly (left/right, front/back, quieter with distance, silent beyond the maximum); (c) the viewer matches the in-game positions; (d) the "3D" icon appears for both; (e) no crash or freeze in 30 minutes of play.

  | Game | Position source | Why this one |
  |---|---|---|
  | Guild Wars 2 | Mumble Link, built into the game | Free to play, the best-known game with native Mumble Link |
  | Team Fortress 2 | Official Mumble plugin "Source Engine" | Free to play; covers the Source engine plugin family |
  | Grand Theft Auto V | Official Mumble plugin "GTA V" | Large open world, tests long distances and height |
  | Rocket League | Official Mumble plugin "Rocket League" | Free to play; fast movement |
  | Among Us | Official Mumble plugin "Among Us" | Free on some stores, very popular for proximity chat |

- **FR-25.33** Pass rule: **at least four of the five games pass, including Guild Wars 2 and at least two plugin games.** A game whose plugin is also broken in the official client counts as "not our bug" (linked to the upstream issue), and another game from the official Mumble plugin list replaces it.
- **FR-25.34** macOS is not part of the game checklist (the official game plugins are almost all Windows-only, and few macOS games write Mumble Link). On macOS, the Linux E2E behaviour is re-checked once manually with the fake Mumble Link game; positional audio on macOS is documented as "works with games that use Mumble Link". FreeBSD stays "best effort" as in spec 13 (FR-13.23).

**C4 – Bugs and stability**

- **FR-25.35** No open issue labelled `bug` and concerning positional audio that is a crash, a freeze, missing sound, or a voice on the wrong side or wrong front/back. At most three minor positional bugs are open, and each is listed in the release notes as a known issue.
- **FR-25.36** Bake time: phases A and B have been in a published release for at least **14 days**, and in that time no new bug of the kind in FR-25.35 was reported and no crash group in the crash reports points into positional code (`crates/positional`, `crates/engine/src/positional.rs`, `crates/codec/src/spatial.rs`).

**C5 – Parity with the official client**

- **FR-25.37** These behaviours match the official client and are confirmed in C2/C3: same default distances (1 m and 15 m, `settings.rs:488-496`); context and identity announced the same way; positions sent in both voice packet formats; a Mumcord user and an official-client user hear each other correctly. Known, accepted differences are documented and are **not** blockers: Mumcord has no "bloom" and no "minimum volume" setting; listened channels play flat (FR-17.33); the viewer adds a map the official client does not have.

**C6 – Sign-off**

- **FR-25.38** The product owner signs the checklist (a line in `docs/positional-audio-beta-exit.md`). Only then is the switch of section 4.5 merged.

### 4.5 Phase C – what "leaving Beta" changes

- **FR-25.39** Removed: the Beta badge on the "Positional audio" title and switch (`PositionalGroup.tsx:66`, `:71`) and the Beta hint text (`positional.betaHint`). The positional audio row disappears from the Beta features card in Settings → Advanced (`BetaFeaturesCard.tsx:17-24`), because that card lists only Beta features; the Game plugins row stays there. In quick settings, the positional audio switch moves out of the collapsible "Beta" group into the normal switches, together with the viewer row (`QuickSettings.tsx:38`).
- **FR-25.40** **The default stays off.** Turning positional audio on makes Mumcord tell the server which game you play and send your in-game position with your voice; that is a sharing decision the user should make. Users who already turned it on keep it on; nothing is migrated.
- **FR-25.41** Unchanged: the Game plugins keep their Beta badge (`GamePluginsGroup.tsx`, row in `BetaFeaturesCard.tsx:52-60`) and the anti-cheat notice; the "3D" icon; all settings and their stored values.
- **FR-25.42** The changelog entry under "Changed" says positional audio is no longer Beta and names the tested games and platforms. The wiki page "Positional audio" lists the games that passed C2/C3.

## 5. UI & UX

### 5.1 The viewer

Follows the mockup (screens 1, 2, 4 and 5). Dialog in the main window, about 760 × 440 px at 100 % scaling, map on the left, list on the right; below 640 px window width the list goes under the map.

```text
┌ Positional audio ─────────────────── (● Mumble Link · Rocket Arena) [×] ┐
│ ┌──────────── map ─────────────┐  NEARBY · 5 OF 6 IN RANGE            │
│ │            FRONT  50 m        │  (M) Mira     ahead right      38 m  │
│ │        (T)Tomo 45 m           │  (J) Jonas    Talking ·        34 m  │
│ │   (D)Dex      25 m   (M)Mira  │               behind right           │
│ │          10 m                 │  (A) Ayla     behind left      34 m  │
│ │            ▲ You              │  (D) Dex      ahead left       31 m  │
│ │  (A)Ayla             ((J))    │  (T) Tomo     ahead            45 m  │
│ │                     Jonas     │  (K) Kiri     Out of range   > 50 m  │
│ └───────────────────────────────┘                                      │
│ [Facing up | North up]  Range: full volume to 5 m, silent beyond 50 m  │
│                         Cone = your view · Ring = talking              │
│ ▸ Details                                                              │
└────────────────────────────────────────────────────────────────────────┘
```

- The list order is **stable**: alphabetical by name, out-of-range people last. It does not re-sort by distance on every update, so keyboard and screen-reader users do not lose their place (the mockup order also is not by distance).
- Faded entries (FR-25.7) use reduced opacity on the map and the text "Last heard 12 s ago" in the list.
- The range line in the footer uses the user's current minimum and maximum distance.
- "Details" expands below the footer as a two-column table (label, value).
- Long names are truncated on the map and in the list, with the full name in the accessible name and tooltip.
- Names come from the server and are shown as plain text only.

### 5.2 Settings → Gaming and Settings → Hotkeys

- Settings → Gaming → Positional audio as in mockup screen 3: switch, the two distance fields, the hotkey line "Toggle positional audio: {key or "Not set"} [Change…]", the status line and the "Show viewer" button. The Beta badge stays until phase C (the mockup already shows the state after phase C).
- Settings → Hotkeys as in mockup screen 3b: two new rows "Toggle positional audio" and "Open positional audio viewer".
- Deviation from the mockup: the mockup caption also mentions opening the viewer from the "3D" icon. This spec does **not** make the "3D" icon clickable (Q4), because it sits inside rows of the channel tree and member list; a button inside a row makes keyboard and screen-reader navigation of those lists worse. Quick settings get the viewer row instead.

### 5.3 Wording

English source texts; placeholders in braces.

| Place | Text |
|---|---|
| Dialog title | `Positional audio` |
| Chip, active | `{source} · {game}` or `{source}` |
| Chip, no game | `Mumble Link · not connected` (mockup) / `No game detected` |
| List heading | `Nearby · {inRange} of {total} in range` |
| Directions | `ahead`, `ahead right`, `right`, `behind right`, `behind`, `behind left`, `left`, `ahead left` |
| Height | `{direction}, above` / `{direction}, below` |
| Talking | `Talking · {direction}` |
| Out of range | `Out of range` · `> {max} m` |
| Stale | `Last heard {seconds} s ago` |
| Distance | `{n} m` · `< 1 m` |
| Map labels | `You`, `Front` |
| Orientation | `Facing up` · `North up` |
| Footer | `Range: full volume to {min} m, silent beyond {max} m` · `Cone = your view` · `Ring = talking` |
| Off state | `Positional audio is off` · `Turn on` |
| Empty state | `Waiting for a game with Mumble Link` · `Start a game that supports Mumble Link or a Mumble game plugin. Positions show up here as soon as it shares them.` · `Game plugins…` · `Learn which games work` |
| Nobody yet | `Nobody nearby has a position yet. Positions of others arrive while they talk.` |
| Not connected | `Not connected to a voice server.` |
| Details | `Details` · `Your position` · `Your direction` · `Camera position` · `Camera direction` · `Game context` · `Game identity` |
| Settings button | `Show viewer` |
| Status line | `Positions from: {source} – {game}` |
| Quick settings row | `Positional audio viewer` |
| Hotkey actions | `Toggle positional audio` · `Open positional audio viewer` |
| Hotkey feedback | `Positional audio on` · `Positional audio off` |
| Map summary (screen readers) | `Map of {n} people around you. The list has the same information.` |
| Row (screen readers) | `{name}, {talking?}, {distance} metres, {direction}{, last heard n seconds ago}` |

### 5.4 Accessibility

- **Text alternative:** the list is the full text alternative of the map. The map itself is hidden from screen readers except for its one-line summary; every fact on the map (who, where, how far, talking) is also in the list, for example "Anna, 12 metres, left".
- **No noisy announcements:** position updates are never announced on their own. The user reads the list when they want to. Only the hotkey feedback (FR-25.20) is announced, politely.
- **Stable updates:** rows keep their identity and order across updates (section 5.1), so the reading position is not lost while the list refreshes.
- **Keyboard:** the dialog traps focus while open; Tab reaches the orientation switch (a two-option radio group, arrow keys switch), the "Details" toggle, the buttons of the empty and off states, and the close button. Escape closes. Focus returns to the opener. All controls have visible focus.
- **Not colour alone:** talking is a ring, a line and the word "Talking"; stale entries are faded and say "Last heard"; out-of-range says so in words.
- **Motion:** the talking ring does not pulse when the system asks for reduced motion; the map in "Facing up" turns without animation in that case.
- **Themes and scaling:** dark and light theme (mockup screen 5) with theme tokens only; system scaling and long translations supported (texts wrap, the map shrinks).

### 5.5 Translations

All new texts go into every shipped locale through the normal process (28 locale folders in `ui/src/locales/` on the base branch at the time of writing; the rule is "all shipped locales"). They live in the `settings` namespace next to the existing `positional` texts (`ui/src/locales/en/settings.json:688`), and in the hotkey action names (`hotkeys.action.*`). Numbers and units are formatted for the locale. The human quality pass is tracked globally in #291.

## 6. Audio & network

- No change to audio, placement, codecs or the Mumble protocol. No new message to the server, no new data from it.
- The viewer only reads what Mumcord already receives (positions in voice packets of people in the same game context) and what it already reads from the local game.
- The real-time rule holds: the audio thread is not touched; the last positions are kept in the session task (FR-25.17).
- Works against any unmodified standard Mumble server; tested against the `v14`, `v15` and `v16` test servers.

## 7. Data & state model

| Entity | Field | Type | Stored | Rules/notes |
|---|---|---|---|---|
| Last position (new, engine memory) | `session` | user session | No (memory) | Per person on the voice server |
| | `position` | x, y, z in metres | No | From the last positional voice packet; never logged |
| | `received_at` | time | No | For "last heard" and removal after 30 s |
| Viewer update (new, backend → UI) | `source`, `game` | text | No | As `PositionalStatus` |
| | `people[]` | session, name, side/ahead/up, distance, direction sector, in range, talking, seconds since heard | No | Computed in the backend; at most 10 per second, only while open |
| | `own` | avatar and camera position and direction, context, identity | No | For "Details" only |
| Settings (existing) | `positional.enabled`, `min_distance`, `max_distance` | – | Yes | Unchanged |
| Settings (new) | `positional.viewer_orientation` | `facing_up` / `north_up` | Yes | Default `facing_up` |
| Hotkey actions (extended) | `toggle_positional`, `open_positional_viewer` | enum variants | Yes | No default key |

No database migration is needed: the new setting and the hotkey variants live in the existing settings file, which already tolerates unknown and missing fields.

## 8. Technology & architecture

Recommendation in one sentence: **compute everything in the engine and backend from data Mumcord already has, push a small snapshot to the UI only while the viewer is open, and draw it with SVG.**

### 8.1 Components

- **Engine (`crates/engine/src/positional.rs`)**: extend the per-person tracking (today only "sending or not", `on_voice_packet`, `:150`) to keep the last position and its time (FR-25.17). Add a function that, given the current listener (`Listener::state`, `spatial.rs:146`), returns the viewer snapshot: relative side/ahead/up, distance, sector, in range, seconds since heard. Clear it on disconnect, on user removal (`on_user_removed`, `:144`) and when switched off. Talking comes from the existing talk events.
- **Backend (`src-tauri`)**: commands `positional_viewer_open` / `positional_viewer_close` and an event with the snapshot, throttled to 10 per second and sent only on change (FR-25.16). Two new hotkey actions in the store enum (`crates/store/src/settings.rs:659`) and the UI mirror (`src-tauri/src/commands/hotkeys.rs:17`), dispatched like the existing ones. Bindings via tauri-specta.
- **UI (`ui/src/features/positional/`)**: `PositionalViewer` (dialog, presentation only), `ViewerMap` (SVG), `ViewerList`, `ViewerDetails`, and a small store/hook for the snapshot, separate from presentation. Entry points in `PositionalGroup.tsx`, `QuickSettings.tsx` and the hotkey handler.
- **Why SVG**: the map has at most a few dozen elements and updates 10 times per second; SVG is sharp at every scaling, easy to theme with tokens, and testable in unit tests. A canvas is not needed.

### 8.2 Position sources

The viewer depends only on the engine's chosen source through the existing `PositionSource` interface. Mumble Link, the in-process Game plugins, Mumble plugins in helper processes (spec 19 phase B) and the Game plugins after a move to helper processes (spec 19 phase D) all look the same to it. When phase B of spec 19 lands, its AC-19.28 setup is reused to check the chip in the viewer (AC-25.18).

### 8.3 Test support

- The fake Mumble Link game `e2e/specs/positional/fake-link.py` gets optional arguments for the camera's facing direction and a way to change it while running (a signal or a control file), so that "Facing up" can be tested. Test code only.
- Mumbot test bots already play speech with a fixed position and game context (`play … --position x,y,z`, `game-context …`), which gives people at known places.
- The test game plugin (`crates/positional/examples/test_plugin.rs`) covers the Game plugin source.

### 8.4 Answers to the mockup's open questions

| Mockup question | Recommendation | Why, in plain words |
|---|---|---|
| 1. Add a fade-out curve select, or keep only min/max? | **Keep only min/max.** No new select. | The engine has one curve that sounds natural (`distance_gain`, `spatial.rs:160-171`). A curve choice is hard to explain, hard to test by ear, and nobody has asked for it. Can be added later if users miss it. |
| 2. Viewer as a modal, a pop-out window or a side panel? | **A dialog in the main window** (as drawn). | It is a checking tool: open, look, close. A dialog is the smallest change and the easiest to make accessible. A pop-out window for a second screen can come later. |
| 3. In-app window enough, or the overlay too? | **In-app is enough; no overlay.** | Players check the viewer when something sounds wrong, not during a match. A live map of other players inside the game can look like a cheat in competitive games and could upset anti-cheat systems and other players. |
| 4. Should "Open viewer" get a hotkey? | **Yes, without a default key.** | It costs one row in the hotkey list and helps while a game is in the foreground. No default key, so it never collides with game controls. |

## 9. Non-functional requirements

- **Privacy:** positions of others are only kept in memory, at most 30 seconds after they were heard, and never written to disk, logs, crash reports or the activity log. They are not offered to Mumcord plugins or Mumble plugins. Your own game context and identity are shown only to you, only in "Details". No new data leaves the computer.
- **Fairness:** the viewer shows only people whose voices you can already hear from their direction; it adds no information about anyone who is silent, in another channel or in another game.
- **Performance:** with the viewer closed, the only extra cost is storing one position per positional packet. With it open, at most 10 small updates per second; drawing stays below 2 ms per update on the reference hardware.
- **Robustness:** invalid positions (not finite numbers) are ignored like the mixer does (`spatial.rs:193-196`); the viewer never crashes on odd data and never blocks the session task.
- **Platforms:** all desktop platforms where positional audio exists (Linux, Windows, macOS, FreeBSD best effort).

## 10. Build, packaging & release

No new dependencies, no packaging or signing changes. Phases A and B ship in milestone 0.11.0 with a changelog entry under "Added" in `[Unreleased]`. Phase C ships in whichever release follows the sign-off (FR-25.38), with an entry under "Changed". Screenshots (dark and light) of the viewer states, the settings and the hotkey rows go to `docs/images/screenshots/` with each UI pull request.

## 11. Acceptance criteria (verifiable in the running client)

All on Linux against the local test server (`testenv/up.sh v15`), using the fake Mumble Link game (`fake-link.py`, own avatar and camera at the origin looking along +Z unless stated) and Mumbot test bots that play speech with a game context equal to the fake game's and a fixed position. Positional audio is on unless stated. The maximum distance is set to 15 m and the minimum to 1 m unless stated.

**Phase A – viewer**

- **AC-25.1** Settings → Gaming → "Show viewer" opens the viewer; the chip shows "Mumble Link" and the fake game's name with a green dot.
- **AC-25.2** Bot "Left" talks at (-3, 0, 0) and bot "Ahead" at (0, 0, 8): the map shows both on the matching side; the list shows "Left · left · 3 m" and "Ahead · ahead · 8 m", alphabetical; while each talks, its ring, line and the word "Talking" appear.
- **AC-25.3** Bot "Far" talks at (0, 0, 40): it is not on the map, and the list shows it at the bottom as "Out of range · > 15 m". The heading says "1 of 2 in range" (with one other bot in range).
- **AC-25.4** A bot talks at (0, 5, 4): the list shows "ahead, above".
- **AC-25.5** After a bot stops talking, it stays at its last position; after about 3 s it is faded with "Last heard … s ago"; after 30 s it is gone. When it leaves the server, it is gone at once.
- **AC-25.6** The fake game turns its camera to face +X: in "Facing up" the bot at (-3, 0, 0) moves to "behind" on the map and in the list; in "North up" the map does not turn and the cone turns instead. The choice is kept after restarting Mumcord.
- **AC-25.7** A bot in a **listened** channel (spec 17) talks with a position: it never appears in the viewer.
- **AC-25.8** Positional audio off: the viewer says "Positional audio is off"; "Turn on" switches it on, and Settings and quick settings follow.
- **AC-25.9** Fake game stopped: the empty state "Waiting for a game with Mumble Link" appears with both buttons; "Game plugins…" opens Settings → Gaming at the Game plugins; "Learn which games work" goes through the external-link path (recorded in the test, no browser opens). Starting the fake game again switches to the map without reopening.
- **AC-25.10** Fake game running, no bot talking: the map shows only "You" and the list shows the "Nobody nearby" text. Disconnected from all servers: the "Not connected" text, and "Details" still shows the own values.
- **AC-25.11** "Details" shows the fake game's avatar and camera position and direction, context and identity as plain text.
- **AC-25.12** With the Game plugin test setup of AC-1.32 (test plugin as the source), the chip shows the test plugin's name and the bots are placed the same way.
- **AC-25.13** The viewer is reachable from quick settings and closes with Escape, with focus back on the opener.
- **AC-25.14** While the viewer is closed, no viewer events reach the UI (checked through the test hook that counts events); while open, at most 10 per second arrive with one bot talking continuously.
- **AC-25.15** Accessibility: every control is reachable by keyboard with visible focus; the map has the one-line summary and is otherwise hidden from the accessibility tree; each list row has an accessible name with name, distance and direction (for example "Left, 3 metres, left"); a talking bot does not cause any live announcement. Dark and light theme look correct; screenshots of the states are committed.

**Phase B – hotkeys**

- **AC-25.16** Settings → Hotkeys lists "Toggle positional audio" and "Open positional audio viewer", both "Not set". After assigning a key to the toggle, pressing it while Mumcord is in the background switches positional audio off and on; Settings, quick settings and an open viewer follow; the screen-reader announcement "Positional audio off"/"on" is made.
- **AC-25.17** Assigning the viewer key and pressing it opens the viewer with the main window in front; pressing it again closes it. Assigning a key already used by another action or push-to-talk shows the existing conflict message. Settings → Gaming shows the toggle's key, and "Change…" jumps to its row in Settings → Hotkeys.

**Spec 19 interplay (run once spec 19 phase B is built)**

- **AC-25.18** With the AC-19.28 setup (a Mumble plugin in a helper process delivering positions), the chip names that plugin and bots are placed as in AC-25.2.

**Phase C – leaving Beta**

- **AC-25.19** `docs/positional-audio-beta-exit.md` exists with every criterion of section 4.4 recorded and the product owner's sign-off.
- **AC-25.20** After the switch: no Beta badge or Beta hint on positional audio in Settings → Gaming; no positional row in Settings → Advanced → Beta features (the Game plugins row is still there with its badge); in quick settings the positional switch and viewer row sit outside the Beta group. A fresh profile has positional audio **off**; a profile with it on keeps it on.
- **AC-25.21** All existing positional tests (AC-1.31, AC-1.32, AC-1.55) and AC-25.1 to AC-25.17 still pass after the switch.

## 12. Decision log

| Topic | Decision | Reason in one line |
|---|---|---|
| What the viewer shows | Map and list of people placed around you, plus your own raw data in "Details" | Map for seeing, list for reading, raw table for parity with the official client |
| Whose positions | Only people whose voice packets carry a position, in your game, on the voice server | That is exactly what Mumcord already uses to place voices |
| Silent people | Last heard position; faded after 3 s, removed after 30 s | Positions only arrive with voice; a stale dot must look stale |
| Centre of the map | The listener (camera) used by the mixer | The picture must match what is heard |
| Orientation | "Facing up" by default, "North up" optional, remembered | Facing up matches hearing; North up helps compare with a game map |
| Update rate | At most 10 per second, only while open | Smooth enough to see movement, no cost when closed |
| List order | Alphabetical, out of range last | Stable for keyboard and screen readers |
| Viewer form | Dialog in the main window | Simplest, most accessible; pop-out later if wanted |
| Overlay | No | A live player map in a game can look like cheating |
| Fade-out curve setting | No | One natural curve; min/max are enough |
| Hotkeys | "Toggle positional audio" and "Open positional audio viewer", no default keys | Quick switching in games; no collisions with game controls |
| Hold mode | No | Positional audio is a per-session choice; a hold mode would make voices jump |
| "3D" icon clickable | No | Buttons inside tree rows hurt keyboard and screen-reader navigation |
| Leaving Beta | Checklist C1–C6 with product-owner sign-off | Concrete, checkable, recorded |
| Game plugins | Stay Beta until spec 19 phase D | In-process native plugins can crash Mumcord |
| Default after Beta | Off | Turning it on shares your game and position with the server |

## 13. Open points & risks

Open questions. Each has a recommended default; building of phases A and B starts on the defaults and only changes if the answer differs.

- **Q1 – Fade-out curve select (mockup question 1).** Default: **no new setting**; keep min/max.
- **Q2 – Viewer form (mockup question 2).** Default: **dialog in the main window**; pop-out window later.
- **Q3 – Viewer in the overlay (mockup question 3).** Default: **no**.
- **Q4 – Hotkey for "Open viewer" (mockup question 4)**, and should the "3D" icon open the viewer? Default: **hotkey yes, without a default key; "3D" icon stays a plain status icon**, quick settings get a viewer row instead.
- **Q5 – How long a silent person stays on the map.** Default: **30 seconds**, faded after 3 seconds. Alternative: remove after 3 seconds (the map is then empty most of the time, because people do not talk constantly).
- **Q6 – Target of "Learn which games work".** Default: **the Mumcord wiki page "Positional audio"**, which gets the list of tested games in phase C. Alternative: drop the button until that page exists.
- **Q7 – Hotkey feedback while a game is in the foreground.** Default: **the same feedback the existing toggle hotkeys give**, no new sound. Alternative: a short on/off sound, which would need a new sound in every sound pack.
- **Q8 – The Windows game list (FR-25.32).** Default: **the five games named**, at least four must pass. The product owner may swap games for ones the team actually plays, as long as Guild Wars 2 (native Mumble Link) and at least two official-plugin games stay in.
- **Q9 – Bake time before leaving Beta.** Default: **14 days** in a published release. Alternative: one full minor release cycle.
- **Q10 – Default after leaving Beta.** Default: **stays off**. Alternative: on, which would share game context and position for every user who starts a supported game, without asking.

Risks and notes:

- **Positions only arrive while people talk.** The viewer can never show a silent player's live position; that is a limit of the Mumble protocol, not of Mumcord. The "last heard" wording makes this honest.
- **Upstream plugins may be broken.** Several official game plugins break when games update. FR-25.33 therefore counts "not our bug" separately and allows replacement games.
- **Windows testing needs people and game installs.** C3 cannot run in CI; it needs two people, a Windows PC and the games (three of the five are free to play). This is the slowest part of phase C.
- **Game units.** Some games do not use metres; distances in the viewer then look odd. That is the same for hearing and is a game/plugin issue; the viewer simply shows what the mixer uses.
- **Spec 19 phase D** may change how Game plugins are loaded; the viewer does not depend on it (section 8.2), but the Game plugins' Beta exit does.

## 14. Impact on the roadmap

None on epics. Standalone feature in milestone 0.11.0, listed in the spec index of `specs/roadmap.md`. It finally answers the Beta exit that `specs/02-multi-server-themes-specification.md` (Q4.4) postponed, for positional audio itself; the Game plugins' exit follows spec 19 phase D.

### Phases

| Phase | Content | Requirements | Verified by | Can start |
|---|---|---|---|---|
| A | Viewer: engine last-position memory, backend snapshot, dialog with map, list, states and "Details", entry points in Settings → Gaming and quick settings, translations | FR-25.1 to FR-25.19, FR-25.26 | AC-25.1 to AC-25.15, AC-25.18 | Now, on the defaults |
| B | Hotkeys: two actions, Gaming page hotkey line | FR-25.20 to FR-25.25 | AC-25.16, AC-25.17 | Now, in parallel with A (the viewer hotkey needs A's dialog to open) |
| C | Leaving Beta: checklist C1–C6 recorded, product-owner sign-off, badge removal | FR-25.27 to FR-25.42 | AC-25.19 to AC-25.21 | After A and B are released and have baked 14 days |
