# Mumcord · Feature 28 – Lower other applications while people talk · Specification

> Status: Ready to build on the recommended defaults (the four design questions of the mockup and the open questions in section 13 have defaults) · As of: 2026-12-05
> Sources: issue #866 ("Lower other applications while people talk"), its mockup (gist `b0f5ad4bd51385965a0608b8871db6d3`, four states: settings card, exclusions list, platform cannot do it, light theme) and the four open design questions in the issue comments
> Builds on: `specs/01-foundation-specification.md` (settings storage, locales, accessibility), `specs/02-multi-server-themes-specification.md` (FR-2.76, auto-ducking of video and screen-share sound), `specs/17-channel-listening-specification.md` (FR-17.24 – FR-17.26, lowered listened channels). All decisions there stay valid.
> Numbering: file number 28 → requirement IDs `FR-28.x` and `AC-28.x`. Standalone feature of milestone 0.12.0, not a roadmap epic. Base branch: `main` (product decision of 2026-12-05: all 0.12.0 work goes directly to `main`).

## 1. Goal & context

The official Mumble client has "Attenuate other applications": while someone talks, the volume of music players, games and browsers on the same computer is lowered, and it comes back afterwards. Mumcord already lowers its *own* video and screen-share sound while people talk ("Video sound", FR-2.76), but music in Spotify or a game's soundtrack keep playing at full volume over the voices.

**This feature lowers the volume of other applications while someone in the user's voice channel talks, and restores it smoothly afterwards.** It is off by default. It changes only the per-application volume the operating system already offers (the same slider the system's volume mixer shows); it never touches Mumcord's own sound, the system's master volume or the microphone.

What exists today, found while checking the code:

- The trigger already exists in the UI: `someoneTalking()` (`ui/src/features/watchparty/ducking.ts`) decides from the voice server's talking state whether someone in the own channel talks, ignoring locally muted people; `VideoDucking.tsx` feeds it to the video and listened-channel duckers and hands their level to the engine. The same place feeds this feature.
- The settings card "Video sound" (`ui/src/features/settings/sections/DuckingGroup.tsx`) has the switch and the "Lowered volume" slider (10–80 %, step 5, default 30 %) that the mockup reuses.
- On Linux the audio crate already talks to the sound server through its PulseAudio protocol (`crates/audio/src/io/sound_server.rs`, pure-Rust `pulseaudio` crate 0.3, which PipeWire answers through `pipewire-pulse`). The same crate offers the low-level commands for listing playback streams (`GetSinkInputInfoList`) and setting their volume (`SetSinkInputVolume`). No new dependency and no linked `libpulse` are needed.
- On Windows the `windows` crate 0.62 is already used by the camera crate; its `Win32_Media_Audio` feature offers the audio session API (`IAudioSessionManager2`, `IAudioSessionControl2`, `ISimpleAudioVolume`).
- macOS has no public API that lets one application change the volume of another. Apps that do it (for example SoundSource) install a system audio driver; Mumcord does not (no system components, see `CLAUDE.md`). The feature is **not available on macOS**.

## 2. Scope

### 2.1 In scope (milestone 0.12.0)

- A new settings card "Other applications" under Settings → Voice & Audio (since 0.14.0 Settings → Audio, #1117), next to "Video sound": switch, "Lowered volume" slider, "Also lower them while I talk", "Never lower these apps" with an exclusions list, and a per-platform note.
- Lowering and restoring other applications' volume on Linux (PipeWire or PulseAudio) and Windows.
- Reliable restore: on talk end, on leaving voice, on quit, when the setting is turned off, and at the next start after a crash or a kill.
- The card in its "Not available" state on macOS, FreeBSD and wherever the sound system cannot be reached.

### 2.2 Out of scope / later

- macOS support (would need a system audio driver).
- FreeBSD support. Its PulseAudio port could work with the Linux code, but it is rarely installed and cannot be tested here; the card says "Not available".
- Lowering only while specific people talk, or per channel.
- Lowering other apps for whispers to the user or for listened channels. Only the own voice channel counts, exactly like "Video sound".
- Mobile apps (Epic 5).
- Lowering the device or master volume (Mumble's "attenuate" never did that either).

## 3. Roles & permissions

Everyone can use it; no server permission is involved and nothing is sent to the server. Nothing on the server side changes.

## 4. Functional requirements

**Settings**

- **FR-28.1** New settings, stored with the other settings: `other_apps_ducking` (off by default), `other_apps_ducking_percent` (10–80, default 30, clamped on load and on save), `other_apps_ducking_self` ("Also lower them while I talk", off by default) and `other_apps_ducking_exclusions` (a list of application names, empty by default, at most 100 entries of at most 100 characters each; blanks are trimmed, duplicates ignoring case are dropped).
- **FR-28.2** The slider means the level other applications drop to, in percent of their own volume (30 % = they play at 30 % of the volume they had), the same meaning as "Video sound" (mockup question 1).

**When applications are lowered**

- **FR-28.3** With the switch on, other applications are lowered while at least one other person in the user's voice channel talks. People the user muted locally do not count. Several people talking at once count as one: the apps stay lowered until the last one stopped (overlapping talkers).
- **FR-28.4** With "Also lower them while I talk" on, the user's own talking counts too. Off (default), the own voice never lowers them.
- **FR-28.5** While the user is deafened (self or by the server), nothing is lowered: they hear nobody, so quieter music would only be a loss.
- **FR-28.6** Without a voice connection nothing is lowered. Leaving the channel, disconnecting or losing the connection restores the volume (through FR-28.8).
- **FR-28.7** Lowering fades in 0.2 s. After the last talker stopped, the volume stays lowered for 0.65 s more (the release delay of "Video sound"), then rises back in 0.6 s. A new talker during the release delay or while rising lowers again from the current level without a jump.
- **FR-28.8** Restore means: every stream Mumcord lowered gets back exactly the volume it had before, unless the user changed that stream's volume meanwhile (see FR-28.13).

**Which applications**

- **FR-28.9** Lowered are the playback streams (Linux) or audio sessions (Windows) of every other application, with these exceptions: Mumcord's own process and every process it started (its WebView with the watch-party video and its helper processes), the Windows system sounds, and the applications on the exclusions list.
- **FR-28.10** An exclusion matches an application when it equals, ignoring case, the application's shown name or its program name (Windows: the file name without `.exe`; Linux: `application.process.binary`). This lets the user add an app that is not running yet by typing either name.
- **FR-28.11** Applications that start playing while others are lowered are lowered too, within about one second.
- **FR-28.12** Changes to the exclusions list, the slider or the switches apply at once: an app that was just excluded is restored, a new level is faded to, turning the switch off restores everything.
- **FR-28.13** If the user (or another program) changes a lowered stream's volume while it is lowered, Mumcord stops touching that stream until it ends or the next lowering; it is not "restored" over the user's choice.

**Reliability (never leave other apps quiet)**

- **FR-28.14** Before Mumcord lowers a stream for the first time, it writes the stream's identity, its original volume and the lowered target into a small restore file in the data folder (`other-apps-restore.json`, readable only by the user). The file is removed once everything is restored.
- **FR-28.15** At the next start, if the file exists (Mumcord crashed or was killed while apps were lowered), Mumcord restores every listed stream that still has the lowered volume it set. Entries whose stream is gone stay for 7 days and are applied when a stream of the same application appears with exactly that lowered volume (Windows and PipeWire remember per-application volumes, so an app closed while lowered would otherwise start quiet next time). Older entries are dropped.
- **FR-28.16** Quitting Mumcord restores immediately, without fades, before the app ends (at most 1 s; the restore file covers the rest).
- **FR-28.17** Every volume change happens on its own worker thread, never on an audio thread, never on the UI thread. A sound server that does not answer within 1 s is skipped for that step and logged once; Mumcord keeps running.

**Platforms**

- **FR-28.18** Linux: through the PulseAudio protocol of PipeWire (`pipewire-pulse`) or of PulseAudio itself. Applications that play directly through ALSA or JACK cannot be lowered; the card's note says so.
- **FR-28.19** Windows: through the audio sessions of every active output device. Applications that use exclusive mode or their own audio driver cannot be lowered; the note says so.
- **FR-28.20** macOS, FreeBSD, and Linux without a reachable PipeWire or PulseAudio server: the card shows "Not available" with the reason; switch, slider and "also while I talk" are disabled (mockup state 3). The stored setting is kept.

**Failure handling**

- **FR-28.21** Every failure fails soft: a stream whose volume cannot be set is skipped, a sound server that goes away is reconnected at the next lowering, and none of it stops the call or shows an error dialog. Failures are logged without application or stream names (names can be personal, `CLAUDE.md` privacy rule); counts only.

## 5. UI & UX

### 5.1 The card (mockup state 1 and 4)

Settings → Voice & Audio (since 0.14.0 Settings → Audio, #1117) gets a new card "Other applications" (speaker icon) in the same grid cell as "Video sound", above it, as drawn:

- Switch "Lower other apps while people talk", description "Music, games and other programs get quieter while someone in your voice channel talks."
- "Lowered volume" slider with the value "30 %", disabled while the switch is off.
- Switch "Also lower them while I talk", description "Off by default. Your own voice then lowers other apps too, as in a call.", disabled while the main switch is off.
- Row "Never lower these apps", description "Games or players that should always keep their volume.", with the button "N apps · Manage…" ("Manage…" alone while the list is empty).
- A note with an info icon: Linux "works with PipeWire and PulseAudio. Apps that use another sound system can't be lowered. Mumcord restores their volume when you leave the channel or close it."; Windows "works with apps that play through Windows. Apps in exclusive mode can't be lowered. Mumcord restores their volume when you leave the channel or close it."

### 5.2 Exclusions (mockup state 2; design question 2: inline)

"Manage…" turns the card into "Never lower these apps" with a "Done" button that turns it back; focus moves to "Done" and back to "Manage…" on Done. Sections:

- "Never lowered (N)": each entry with a letter avatar, the name, "playing sound" when it plays right now, and "Remove".
- "Running now, making sound": the applications that have an audio stream right now and are not excluded, with "playing sound" when they are not paused, and "Add". Refreshed when the view opens and every 3 seconds while it is open.
- "Add by name": a text field ("Application name, e.g. dungeonquest") and "Add" (Enter works too), with the hint "An app that isn't running can still be added, so its volume stays untouched when it starts later."

### 5.3 Not available (mockup state 3)

Card title with a "Not available" badge, all controls disabled and the note in the warning style. macOS: "**Not available on macOS.** macOS doesn't let one app change the volume of another app, and Mumcord doesn't install a system audio driver. Tip: lower the other app's volume yourself, or use Push-to-talk and keep the music on headphones." FreeBSD: "**Not available on FreeBSD** yet." Linux without a sound server: "**No PipeWire or PulseAudio found.** Other apps can only be lowered when they play through one of them."

### 5.4 Differences from the mockup

- The mockup's letter avatars are in brand colours per app; Mumcord picks the colour from the name (stable, no app icons are read from the system: icon lookup differs per platform and desktop and is not worth its risk here).
- The switch descriptions sit behind the "?" next to each switch, as on every other settings card, instead of a line under the label.
- The "Lowered volume" slider has its own label key, so the settings search and the change markers can tell it from the one of "Video sound".

### 5.5 Accessibility, theming and languages

Keyboard operable throughout (switches, slider with `aria-valuetext`, list buttons with the app name in their label, e.g. "Add Spotify"). Dark and light theme. Every new string in every locale under `ui/src/locales/*`.

## 6. Technology & architecture

- **Trigger (UI):** `VideoDucking.tsx` computes `{ others, me }` from the voice server state (pure function `talkersFor(state)`, FR-28.3 – FR-28.6) and calls the new command `other_apps_set_talking(others, me)` whenever it changes. No timers in the UI for this feature.
- **Controller (engine, `crates/engine/src/other_apps/`):** a pure state machine (`controller.rs`) that turns settings, the talking input and the elapsed time into one target gain (1.0 or the lowered level, with the hold and fades of FR-28.7), and a per-stream tracker that remembers original and last-set volumes and decides restore or "user changed it" (FR-28.8, FR-28.13). Fully unit tested with a fake backend and a fake clock.
- **Worker thread:** owns the backend and the restore file; wakes on every input change and every 50 ms while fading, otherwise every second while lowered (for new streams, FR-28.11) and not at all while idle.
- **Backends:** `pulse.rs` (Linux; a blocking PulseAudio protocol connection over the Unix socket with 1 s read and write timeouts, using `pulseaudio::protocol` directly), `wasapi.rs` (Windows; COM in a multithreaded apartment on the worker thread, every active render endpoint, `IAudioSessionControl2::GetProcessId`, `ISimpleAudioVolume`), none elsewhere. Own and child processes from `/proc` (Linux) or a ToolHelp snapshot (Windows).
- **Volumes:** Linux keeps each channel's volume and multiplies it in the linear domain (PulseAudio volumes are cubic), Windows multiplies the session's master volume.
- **Commands:** `other_apps_availability()` (available, or the reason), `other_apps_running()` (the list for 5.2), `other_apps_set_talking(others, me)`. Settings changes reach the controller through `update_settings`.

## 7. Non-functional requirements

- No allocation, lock or I/O on any audio thread; this feature never touches one.
- At most one sound-server call per stream per 50 ms step; idle costs nothing.
- Logs without application names.

## 8. Acceptance criteria

### 8.1 Automated — offline (every platform's CI)

- **AC-28.1** Controller: one person talks → gain falls to the lowered level within 0.2 s; stops → stays lowered 0.65 s, then rises to 1.0 within 0.6 s.
- **AC-28.2** Controller: two overlapping talkers (others stays true across one stop) keep the apps lowered without a rise in between.
- **AC-28.3** Controller: own talking lowers only with "also while I talk"; switch off → gain 1.0 at once (fading up), whatever the input.
- **AC-28.4** Tracker: a lowered stream returns exactly to its original volume; a stream whose volume was changed by someone else is not restored; an excluded stream is restored and then left alone; a stream that appears while lowered is lowered.
- **AC-28.5** Restore file: written before the first lowering, removed after a full restore; on start a stream with the stored lowered volume is restored, one with another volume is left alone, entries older than 7 days are dropped.
- **AC-28.6** Exclusion matching ignores case and `.exe`, and matches name or program name.
- **AC-28.7** Settings round-trip and clamp (percent 10–80, exclusions trimmed, deduplicated, limited).
- **AC-28.8** UI: `talkersFor` ignores locally muted people and other channels, reports own talking separately, and reports nothing while deafened; the card renders available and not-available states; Manage → Add/Remove updates the list.

### 8.2 Manual — Linux (PipeWire)

- **AC-28.9** With music playing in another app (e.g. `pw-play` or a browser), a talker in the own channel on the local test server lowers it audibly and `pactl list sink-inputs` shows the lowered volume; after the talker stops it comes back to the exact original volume.
- **AC-28.10** `kill -9` of Mumcord while the music is lowered, restart → the music's volume is restored.
- **AC-28.11** An excluded app keeps its volume; Mumcord's own sounds and the watch-party video are never lowered by this feature.

### 8.3 Manual — Windows

- **AC-28.12** Same as AC-28.9 with a second app playing sound, checked in the system volume mixer.

### 8.4 macOS

- **AC-28.13** The card shows "Not available on macOS" with all controls disabled.

## 9. Decisions and open questions

### 9.1 Decisions (answers to the mockup's four questions)

| # | Question | Decision |
|---|---|---|
| D1 | Slider meaning | The level other apps drop to ("Lowered volume 30 %"), the same as "Video sound". |
| D2 | Exclusions inline, dialog or sub-page | Inline in the card with "Done", as in mockup state 2. |
| D3 | Per-platform notes | Confirmed as written in 5.1 and 5.3: Linux PipeWire/PulseAudio, Windows audio sessions, macOS not possible without a driver. |
| D4 | Separate card or merged with "Video sound" | Separate card, as drawn: the two lower different things and have their own levels. |

### 9.2 Open questions (building starts on the recommended default)

| # | Question | Recommended default |
|---|---|---|
| Q1 | Default on or off? | Off. Changing other programs' volume is surprising if nobody asked for it. |
| Q2 | Should whispers to the user lower other apps? | No, only the own channel, like "Video sound". |
| Q3 | Offer FreeBSD with PulseAudio? | Not in 0.12.0; revisit if a FreeBSD user asks. |
| Q4 | Lower only apps on the same output device as Mumcord? | No, every app (as Mumble does): speakers and headset are often both in use. |

### 9.3 Risks

- **Per-application volume memory.** Windows and WirePlumber remember an app's volume; an app closed while lowered would start quiet. FR-28.15 covers it by matching the exact lowered volume; a user who sets exactly that volume by hand within 7 days could see it raised once.
- **Fights with other tools.** A second program that also changes app volumes is detected as "the user changed it" (FR-28.13) and left alone.

## 10. Impact on the roadmap

Standalone feature of milestone 0.12.0; no effect on the epics. `specs/roadmap.md` gets an entry in the spec index.
