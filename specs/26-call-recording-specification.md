# Mumcord · Feature 26 – Record calls locally · Specification

> Status: Ready to build on the recommended defaults (two product decisions and the open questions in section 13 have defaults) · As of: 2026-12-03
> Sources: issue #860 ("Record calls locally (mixdown or one file per person)"), its mockup (gist `98589052f1f09eb31be440ed1daf2746`, five states: start dialog, recording in progress, recording saved, Settings > Recording, light theme) and the five open design questions in the issue comments
> Builds on: `specs/01-foundation-specification.md` (audio pipeline, settings storage, locales, accessibility), `specs/03-comfort-polish-specification.md` (hotkeys, whisper), `specs/17-channel-listening-specification.md` (listened channels), `specs/20-system-echo-reference-specification.md` (real-time hand-over rules). All decisions there stay valid.
> Numbering: file number 26 → requirement IDs `FR-26.x` and `AC-26.x`. Standalone feature of milestone 0.11.0, not a roadmap epic. Base branch: `train/0.11.0`.

## 1. Goal & context

The official Mumble client can record a call: either all voices mixed into one file, or one file per person. Mumcord cannot record at all. People ask for it for podcasts, meeting notes, game sessions and "did we really agree on that?" moments.

**This feature lets a user record the call they are in, on their own computer.** By default everything goes into one easy-to-play file. For podcast-style editing there is a second mode with one file per person, all of the same length so they line up in any audio editor. Nothing is ever uploaded.

Recording other people is sensitive. Two things make it honest and safe:

- **Everyone sees it.** The Mumble protocol has a `recording` flag on each user's state (`proto/Mumble.proto:238-239` in the `mumble-client-protocol` crate 0.2.1; parsed into `User::recording` at `src/state.rs:43` and `:332`). The official client sets it while it records, and clients show a recording marker next to that person. Mumcord will set it too.
- **The user is told once, in plain words,** that recording others can require their consent depending on the country. Mumcord gives no legal advice and does not pretend to know the law where the user lives.

What exists today, found while checking the code:

- The protocol crate parses the `recording` flag, but Mumcord **drops it**: the engine's user conversion copies mute, deafen and priority speaker (`crates/engine/src/session/convert.rs:144-148`) but not `recording`, and the channel tree's status icons (`ui/src/features/channels/PersonStatus.tsx`, used at `ui/src/features/channels/treeRows.tsx:657`) have no recording marker. **Mumcord does not show today when someone else records.** Fixing that is part of phase A and useful on its own.
- The server tells clients whether recording is allowed (`ServerConfig.recording_allowed`, `proto/Mumble.proto:608-609`). Mumcord stores it, but treats "not sent" as "not allowed" (`crates/engine/src/session/convert.rs:186`, field at `crates/engine/src/session/types.rs:293`). Standard servers send it; older ones may not. This feature reads it as described in FR-26.4.
- The protocol crate has setters for mute and deafen (`src/client.rs:1253-1271`) but none for `recording`. It has a general `send_admin_user_state` (`src/client.rs:1601`) that could carry it.
- The playback thread already hands the final mix of every 10 ms frame to one hook, the "far-end tap" used by the echo canceller (`crates/codec/src/mixer/playback.rs:71-73`, called at `:461-464`, wired in `crates/engine/src/voice.rs:481-485`). That mix also contains notification sounds, the mic-test loopback and screen-share sound (`crates/codec/src/mixer/playback.rs:443-446`), so it is **not** suitable for recording as it is.
- Inside the mixer, each person's voice exists separately as a decoded mono 10 ms frame right after the jitter buffer (`crates/codec/src/mixer/mod.rs:314`, mixed at `:333-340`). There is **no per-person tap** yet.
- The own microphone signal after noise suppression, echo cancellation and gain exists on the capture thread right before encoding (`crates/engine/src/voice.rs:766-769`, where `open` decides whether it is sent).
- Opus (the `opus` crate 0.4, libopus, BSD-3-Clause) is already a dependency (`Cargo.toml:132`, `crates/codec/Cargo.toml:17`). The `ogg` crate 0.8 (BSD-3-Clause) is already in the tree through `lewton` (`Cargo.lock:5420`). `hound` 3.5 (WAV, Apache-2.0) is a workspace dependency used for tests and the file test backend (`Cargo.toml:159`, `crates/audio/Cargo.toml:23`). `rtrb` (lock-free queue) is already used by the codec crate (`crates/codec/Cargo.toml:21`). All fit `deny.toml:38-58` and AGPL-3.0.
- A free-space check for a folder already exists for file transfers (`crates/engine/src/files/receive.rs:178-200`, Unix, Windows and fallback).

## 2. Scope

### 2.1 In scope (milestone 0.11.0)

- Recording the call the user is in on one server: **one mixed file** (default) or **one file per person** (phase B).
- Formats: **Opus** (default, small) and **WAV** (lossless, large). FLAC was checked in phase C and dropped (section 8).
- Start and stop from an entry in the chat's Apps menu, an entry in the voice menu, and a hotkey (the voice bar shows the screen share button instead, see the addendum in section 15). A start dialog with mode, format and folder (can be turned off).
- A red recording strip with elapsed time and Stop; a "Recording saved" message with **Open folder**.
- Setting Mumble's `recording` flag while recording, and **showing the REC marker for everyone** who records, Mumcord users and Mumble users alike.
- A one-time notice about consent before the first recording.
- Respecting a server that does not allow recording.
- Crash safety, free-space checks, a visible warning when the disk is too slow, and a real-time path that never waits for the disk.
- A Settings > Recording page; the hotkey in Settings > Hotkeys.
- Translations for all shipped locales, `PRIVACY.md`, README, changelog.

### 2.2 Out of scope / later

- Recording video, screen shares, camera, chat text or watch-together sound.
- Transcription, summaries, or any processing of recordings.
- Uploading, sharing or syncing recordings anywhere. Mumcord never sends a recording over the network.
- Recording on the mobile apps (Epic 5).
- Recording two servers at once, or a server the user is not in voice on.
- A pause button, editing, trimming, or a list of past recordings inside Mumcord (the operating system's file manager does this well).
- A plugin API for recording.
- Placing voices in stereo the way positional audio does (Q4).
- Automatically posting a chat message "X started recording" (Q2; the flag already tells everyone).

## 3. Roles & permissions

| Role | Action | Enforced by |
|---|---|---|
| Any user in voice | Start and stop a recording | Client; only if the server allows recording (FR-26.4) |
| Server administrator | Allow or forbid recording for the whole server (`allowRecording` in the server's own configuration) | Server, through `ServerConfig.recording_allowed`; Mumcord changes nothing on the server |
| Everyone on the server | See who is recording | The server forwards the `recording` flag to all clients |
| Operating system | File permissions of the recordings folder | File system (FR-26.30) |

## 4. Functional requirements

**Availability**

- **FR-26.1** Recording is available while the user is in voice on a server (connected and voice joined). It is offered on Linux, Windows, macOS and FreeBSD.
- **FR-26.2** Only one recording runs at a time, always of the server the user is in voice on.
- **FR-26.3** Recording is never started automatically, not by a setting, a plugin or a remote command.
- **FR-26.4** If the server sends `recording_allowed = false`, the Apps menu entry, the voice menu entry and the hotkey are disabled with the reason "This server does not allow recording." If the server does not send the field (older servers), recording is allowed, as in the official client. This needs the engine to keep "not sent" apart from "false" instead of today's `unwrap_or(false)` (`crates/engine/src/session/convert.rs:186`).
- **FR-26.5** If the server refuses the `recording` flag while Mumcord records (a permission-denied reply to that user state, or the server resetting the flag), Mumcord stops the recording, keeps what was saved so far, and shows "The server does not allow recording. The recording so far was saved."

**The recording flag (see section 13, product decision P2)**

- **FR-26.6** When a recording starts, Mumcord sets its own `recording` flag to `true`; when it stops for any reason, it sets it to `false`. The flag is set before the first audio frame is written, so there is never a recorded moment that others could not see.
- **FR-26.7** After a reconnect during a recording (FR-26.22), Mumcord sets the flag again as part of the reconnect, once the server's `ServerConfig` has arrived. If that server now sends `recording_allowed = false` (for example it was restarted with recording forbidden), Mumcord does **not** set the flag: it stops and saves the recording as in FR-26.5. Mumble servers kick a client that sets the flag where recording is forbidden ("Recording is not allowed on this server"), so setting it again would get the user kicked after every automatic reconnect, in a loop.
- **FR-26.8** The flag is sent through a new `set_self_recording(bool)` in the `mumble-client-protocol` crate, in the style of `set_self_mute` (`src/client.rs:1253`), released as 0.2.2. (Fallback if that release is delayed: a user state for the own session through `send_admin_user_state`, `src/client.rs:1601`.)

**What is recorded**

- **FR-26.9** The recording contains **what the user hears from people in their own channel, plus their own voice as the others hear it.** In detail:
  - Others: every person whose voice reaches the user through normal channel talk, including bots (mumbot counts as a person).
  - Own voice: the processed microphone signal (after noise suppression, echo cancellation and automatic gain) **only while it is actually being sent** to the channel (`open` at `crates/engine/src/voice.rs:768`). Muted, push-to-talk released or below the voice activity threshold means silence in the recording, exactly as others hear it.
- **FR-26.10** Not recorded (decisions D6 and D7):
  - Audio that arrives only because the user listens to or follows another channel (`via_listener`, `crates/codec/src/mixer/mod.rs:52-53`; spec 17).
  - Whispers and shouts, in both directions: received whispers (packets with a whisper target, `whisper` in the protocol crate's `src/voice/mod.rs:163`) and the user's own speech while a whisper key is held (`voice_target() != 0`, `crates/engine/src/voice.rs:768`).
  - Notification sounds, the mic test, plugin sounds, screen-share and watch-together sound, text-to-speech.
- **FR-26.11** Local choices are respected: a person the user has muted locally is not recorded; while the user is deafened, nobody else is recorded (and the own microphone is muted anyway). Local volume sliders do **not** change the recording; every person is recorded at their original level.
- **FR-26.12** All files are 48 kHz mono (decision D3).

**Modes**

- **FR-26.13** **Mixed file** (default): one file with all recorded voices summed, followed by a soft limiter so loud moments do not clip.
- **FR-26.14** **One file per person** (phase B): one file per person who spoke or was present while recording, plus one for the user's own voice. Every file starts at the moment the recording started and ends when it stopped; time when the person was absent or silent is silence. So all files have the same length and line up when dropped into an editor at position zero.
- **FR-26.15** A person who leaves and comes back during the same recording continues in their existing file. A person is recognised by their certificate hash; without one, by their name.
- **FR-26.16** One file per person is limited to 32 people at once. If more people speak, the extra people are not recorded as separate files, the mixed file is not affected (it is not written in this mode), and a warning in the recording strip says "Too many people: only the first 32 are recorded separately." (Q5.)

**Formats and files**

- **FR-26.17** **Opus** (default): Ogg Opus files with the extension `.opus`, 64 kbit/s variable bitrate, voice tuning. About 30 MB per hour per file.
- **FR-26.18** **WAV**: 16-bit PCM, extension `.wav`. About 350 MB per hour per file. A WAV file that reaches 3.9 GB is closed and continues in a new file with the suffix ` (part 2)`, ` (part 3)`, and so on, because WAV cannot be larger than 4 GB.
- **FR-26.19** **Folder and names** (decision D8): default folder is a `Mumcord recordings` folder inside the system's music folder (on Linux `XDG_MUSIC_DIR`, on Windows "Music", on macOS `~/Music`); if there is no music folder, inside the home folder. In portable mode it is a `Recordings` folder next to the portable data folder (`src-tauri/src/portable.rs:78`). Below it:
  - Mixed file: `<server>/<YYYY-MM-DD HH-MM> <channel>.opus`
  - One file per person: `<server>/<YYYY-MM-DD HH-MM> <channel>/<person>.opus`, the own track named after the user's own name.
  `<server>` is the label the user gave the server in Mumcord. `<channel>` is the channel where the recording started. Characters that are not allowed in file names on any of the three systems are replaced by `_`, names are cut to 60 characters, and if a name exists already ` (2)`, ` (3)` is added. The date is local time.
- **FR-26.20** Metadata inside the files is kept to the minimum (decision D9): title (`<channel> – <date time>`), date, and "Mumcord <version>" as encoder; in one-file-per-person mode also the person's name. No server address, no certificate hashes, no user IDs, no chat.

**Channel switch, reconnect, server switch, end**

- **FR-26.21** **Channel switch:** the recording continues in the same file(s). It follows the user, like the user's ears do. People in the new channel get their own files in per-person mode. The file name keeps the starting channel.
- **FR-26.22** **Connection lost and Mumcord reconnects by itself:** the recording continues in the same file(s), with silence for the time without connection, and the strip shows "Reconnecting…". If Mumcord gives up reconnecting, the recording stops and is saved.
- **FR-26.23** **Leaving voice, disconnecting, moving voice to another server, closing Mumcord:** the recording stops and is saved. A recording never moves to another server; on the new server the user starts a new one if they want (decision D10).
- **FR-26.24** There is no time limit (Q3). Only free space ends a recording (FR-26.26).

**Safety for the audio and the disk**

- **FR-26.25** The audio threads never wait for the disk. The playback thread and the capture thread hand finished 10 ms frames to a recording writer thread through lock-free single-producer queues (`rtrb`) that are created before the recording starts. They do not allocate, lock, log or touch files. Encoding and writing happen on the writer thread only.
- **FR-26.26** **Free space:** a recording does not start if the folder's drive has less than 500 MB free ("Not enough free space in the recordings folder."). While recording, free space is checked every 10 seconds; below 200 MB the recording stops cleanly and saves, with the message "The recording stopped because the drive is almost full. It was saved." The existing check of `crates/engine/src/files/receive.rs:178` is reused.
- **FR-26.27** **Slow disk:** each queue holds 2 seconds of audio. If it is full, new frames are dropped (never the audio thread waiting), a counter goes up, and the recording strip shows a warning "Some audio could not be saved: the drive is too slow." that stays until the recording ends. The "Recording saved" message repeats it. The writer flushes to disk at most once per second, so a slow disk rarely matters.
- **FR-26.28** **Write errors** (drive removed, permission denied, disk full despite the checks): the recording stops, the files written so far are closed as well as possible, and the user sees "The recording stopped: <reason>. The part recorded so far is in the folder." with Open folder. The flag is cleared (FR-26.6).
- **FR-26.29** **Crash safety:** if Mumcord crashes or the computer loses power, the file stays playable up to the last second:
  - Opus: Ogg pages are written and flushed at least once per second; players accept a file without an end page.
  - WAV: the header's length fields are rewritten every second (as the file test backend already does, `crates/audio/src/io/mod.rs:31-33`).
  - Mumcord remembers each open recording file in its profile until it is closed. On the next start it repairs any file still listed (WAV header lengths set to the real data size; Opus left as it is), removes it from the list, and shows once "A recording from <date> was interrupted and has been repaired." with Open folder.
- **FR-26.30** **Permissions:** on Linux, macOS and FreeBSD, folders Mumcord creates for recordings get mode `0700` and recording files `0600`, also inside a folder the user picked, so other accounts on the computer cannot listen. On Windows the files inherit the user's own folder permissions (the music folder is private to the user by default). The same helpers as the profile's private files are used (`crates/store/src/secrets.rs:208`, `:225`).
- **FR-26.31** Recordings and their file names never appear in logs, crash reports or the activity log. Logs may say "recording started/stopped", the mode, format, duration and dropped-frame count.

**Start, stop and settings**

- **FR-26.32** **Start:** the Apps menu entry "Start recording", the voice menu entry "Start recording", or the hotkey. With "Ask before each recording" on (default), both menu entries open the start dialog (mode, format, folder, the visibility line, Cancel / Start recording). The hotkey always starts directly with the saved defaults, because a hotkey is often pressed while another app is in front.
- **FR-26.33** **First-use notice:** the very first start on this computer shows the consent notice (section 5.2) before anything is recorded. It must be confirmed once; then it is not shown again. If the hotkey is the first start, Mumcord comes to the front and shows the notice instead of recording.
- **FR-26.34** **Stop:** the Stop button in the recording strip, the Apps menu entry "Stop recording", the voice menu entry "Stop recording" or the same hotkey. Stopping never asks for confirmation.
- **FR-26.35** After stopping, a message "Recording saved" shows channel, duration, size and number of files, with **Open folder** (opens the folder in the system file manager and selects the file or folder) and **Dismiss**. It disappears after 15 seconds unless focused.
- **FR-26.36** Settings > Recording (new page, decision D4) holds the defaults: mode, format, folder (with Browse…), "Ask before each recording" (default on), and shows the hotkey read-only with a button "Change in Hotkeys". A short line at the bottom says: "Recordings stay on this computer. Everyone on the server sees a REC marker next to your name while you record."
- **FR-26.37** A new hotkey action "Start / stop recording" exists in Settings > Hotkeys, unset by default, with the existing conflict handling (`src-tauri/src/hotkeys.rs`, `src-tauri/src/commands/hotkeys.rs`).
- **FR-26.38** If the chosen folder no longer exists or cannot be written, the start dialog shows the error under the folder field and offers the default folder; the hotkey shows a notification with the same message instead of recording.

**Showing who records**

- **FR-26.39** The engine passes each user's `recording` flag to the UI (new field `recording` next to `prioritySpeaker`).
- **FR-26.40** In the channel tree and the members panel, a person with the flag shows a red dot followed by the text **REC** at the right of their row (decision D5), with the tooltip and screen-reader text "Recording". This works for Mumble users, Mumcord users and the user themselves. In places that only show avatars (the avatar stack), a red dot on the avatar with the same accessible label.
- **FR-26.41** The user's own REC marker appears from local state the moment recording starts, without waiting for the server's echo.

## 5. UI & UX

The mockup in the issue is followed closely. Differences are listed in 5.5 with the reason.

### 5.1 Entry points

- **Apps menu** (the Apps button in the chat input of the voice channel, FR-2.65; decision D1): entry "Start recording" with a recording symbol and, as its second line, the hint "Mixed file or one file per person". Disabled with the reason as its second line when not allowed or when the shown chat is not on the voice server. While recording it reads "Stop recording" with "REC" and the elapsed time as its second line, and stops at once.
- **Voice bar:** no record button. Its order is microphone, headphones, screen share, camera, hang up (section 15).
- **Voice menu** (the menu behind the arrow next to hang-up): first entry "Start recording" with the hint "Mixed file or one file per person"; while recording "Stop recording".
- **Hotkey:** Settings > Hotkeys, action "Start / stop recording" (decision D2).

### 5.2 Start dialog and first-use notice

**Start dialog** "Record this call" (as mockup state 1): "The recording is saved on this computer only. Nothing is uploaded." Mode (two large radio cards: "Mixed file – Everyone in one file, like a normal call recording" and "One file per person – Separate tracks, good for editing podcasts"; the second is hidden until phase B), Format and folder (format menu, folder field, Browse…), a size estimate below them (phase C: "About 30 MB per hour." for Opus, "About 350 MB per hour." for WAV, "… for each person." in per-person mode), then an info box with the visibility line (product decision P1), then Cancel and the primary red "Start recording". Focus starts on "Start recording"; Esc cancels.

**First-use notice** (modal, once, product decision P1, decided text):

> **Before your first recording**
>
> Recordings are saved only on this computer and are never uploaded.
>
> While you record, everyone on this server sees a REC marker next to your name.
>
> In many countries you need the consent of the people you record, and sharing a recording can have its own rules. Mumcord cannot tell you what applies to you. When in doubt, ask everyone before you start.
>
> [Cancel] [I understand]

Info line in the start dialog (every time, decided text): "Everyone on this server sees a REC marker next to your name while you record. Tell the others, and ask for their consent where the law requires it."

### 5.3 While recording

The red strip above the voice bar (mockup state 2): red dot, "REC", elapsed time `HH:MM:SS`, and a "Stop" button. Warnings (slow disk, too many people, reconnecting) appear as a second line in the strip with a warning icon; they are announced once to screen readers through a polite live region. The elapsed time is **not** announced every second.

### 5.4 After recording and in Settings

The "Recording saved" message (mockup state 3) and the Settings > Recording page (mockup state 4) as described in FR-26.35 and FR-26.36.

### 5.5 Differences from the mockup

- The mockup's dialog says "Other people **in the channel** will see a recording marker". The flag is visible to **everyone on the server**, since the tree shows all channels. The wording says "everyone on this server".
- The mockup shows the REC marker on Jonas while the user is idle; that is correct and is kept (another person recording).
- "One file per person" is hidden in the dialog and on the settings page until phase B is built, instead of being shown but disabled, so phase A does not ship a dead option.

### 5.6 Accessibility, theming and languages

- Everything is keyboard operable: the menu entries, the dialog (Tab order: mode, format, folder, Browse, Cancel, Start), the strip's Stop, the message's buttons.
- The REC state is never shown by colour alone: there is always the text "REC" or an accessible label "Recording".
- Screen readers hear "Recording started", "Recording stopped. Saved to <folder name>.", and warnings once. The Apps menu entry's label reflects its state ("Start recording" or "Stop recording").
- Red uses the existing danger tokens and keeps at least 4.5:1 contrast in dark and light themes (mockup states 2 and 5). Respects system scaling and reduced motion (the dot does not blink when reduced motion is on; otherwise a slow pulse).
- All new strings are translated into every shipped locale in `ui/src/locales/` (27 including English). The consent notice is translated with special care: translators keep its meaning (no promise, no legal advice). Dark and light screenshots go to `docs/images/screenshots/`.

## 6. Audio pipeline

### 6.1 Where the audio is taken

```mermaid
flowchart LR
  subgraph Playback thread
    J[jitter buffer + decode per person] -->|per-person frame| PT[person tap]
    J --> MIX[mix + mix-in + limiter] --> OUT[speakers]
  end
  subgraph Capture thread
    DSP[DSP chain] -->|frame, only while sent to channel| MT[mic tap]
    DSP --> ENC[Opus encoder -> server]
  end
  PT -->|lock-free queue| W[recording writer thread]
  MT -->|lock-free queue| W
  W --> F[(files)]
```

- **Person tap** (new): in `Mixer::mix`, right after a person's frame is decoded (`crates/codec/src/mixer/mod.rs:314`), if a recording runs and that person counts (FR-26.9 to FR-26.11), the frame is pushed into the playback queue together with the person's session id and the frame's time. Both modes use this tap; the mixed file is summed on the writer thread. That keeps notification sounds and screen-share sound out (they are added later, `crates/codec/src/mixer/playback.rs:443-446`) and keeps the playback thread's extra work to one copy per speaking person.
- **Mic tap** (new): in the capture loop, after `chain.process` (`crates/engine/src/voice.rs:766`), when the frame is sent to the channel (`open` and no whisper target), the processed frame and its time go into the capture queue.
- **Mixer packet flag** (new): the mixer's `VoicePacket` (`crates/codec/src/mixer/mod.rs:46-62`) gets a `whisper` flag set from the protocol packet in `playback_packet` (`crates/engine/src/voice.rs:895-907`), so the person tap can skip whispers.

### 6.2 Lining the two sources up

The playback thread and the capture thread run on two different devices with slightly different clocks. Each frame carries the monotonic time at which it was produced. The writer places every frame on one timeline that starts at the moment recording started, by that time, rounded to the 10 ms grid: gaps are filled with silence. Devices hand over several frames per callback, all stamped at about the same moment, so a source's frames follow each other back to back as long as they stay within 50 ms of their time (#1041); a source that falls further behind (after a pause, or a slow clock) starts again at its time, and one that runs further ahead (a fast clock) loses a frame. The own voice therefore sits within a few frames of where others hear it, and the two clocks cannot drift apart over a long recording. The same rule lines up per-person files.

### 6.3 Real-time rules

- The queues are created on the control thread when the recording starts and handed to the threads through the existing command paths; they are removed the same way when it stops. While no recording runs, the taps cost one branch per frame.
- Capacity: 2 seconds per source; the playback queue holds 2 seconds for up to 32 people at once.
- The writer thread is a normal (not real-time) thread. It encodes Opus with its own encoders (not the voice encoders), writes WAV through `hound`, and flushes at most once per second.

## 7. Data & state model

| Entity | Field | Type | Required | Rules/notes |
|---|---|---|---|---|
| App settings | `recording_mode` | `mixed` · `per_person` | yes | Default `mixed` |
| App settings | `recording_format` | `opus` · `wav` (· `flac` in phase C) | yes | Default `opus` |
| App settings | `recording_folder` | path or empty | no | Empty = default folder (FR-26.19) |
| App settings | `recording_ask_before_start` | boolean | yes | Default `true` |
| App settings | `recording_notice_confirmed` | boolean | yes | Default `false`; set by "I understand" |
| Hotkeys | action `toggle_recording` | hotkey action | no | Unset by default |
| Profile | open recording files | list of paths | no | Small file in the profile; written at start, cleared at clean stop; used for repair (FR-26.29) |
| Engine user state (not stored) | `recording` | boolean | yes | From the server's user state |
| Engine server state (not stored) | `recording_allowed` | `Option<bool>` | no | `None` = allowed (FR-26.4) |
| Engine recording status (not stored) | `idle` · `recording { started, mode, files, bytes, dropped, warnings }` · `reconnecting` | | yes | Sent to the UI on change and once per second while recording |

```mermaid
stateDiagram-v2
    [*] --> idle
    idle --> recording: start (allowed, space ok, notice confirmed)
    recording --> reconnecting: connection lost
    reconnecting --> recording: reconnected (flag set again)
    reconnecting --> idle: gave up (saved)
    recording --> idle: stop / leave voice / server switch / quit / low space / write error / server refuses
```

No database tables; settings keys only.

## 8. Technology & architecture

- **Where the code lives.** The taps belong to the `codec` crate (mixer) and the `engine` capture loop. A new module `recording` in the `engine` crate owns the writer thread, the timeline, file naming, free-space checks, crash repair and the status. The Ogg Opus and WAV writers live in the `codec` crate next to the existing Opus code, so they can be tested without devices. `store` gets the settings keys, `src-tauri` the commands, the hotkey action and "open folder", and the UI the button, strip, dialog, notice, message, settings page and REC marker. The UI never touches files or the network.
- **Format choice (decision D2 explained).**
  - **Opus in Ogg** is the default: about ten times smaller than WAV with voice quality nobody can tell apart in a call recording, plays in every current player, browser and editor, and needs **no new library**: `opus` and `ogg` are already in the tree.
  - **WAV** for people who edit and want no compression: universal, needs only `hound`, which moves from a test-only to a normal dependency of `codec`.
  - **FLAC** (lossless and half the size of WAV) needs a new encoder crate. Phase C adds it with `flacenc` (Apache-2.0, pure Rust) only after `cargo deny` passes and the binary size grows by less than 1 MB; otherwise FLAC is dropped.
  - **Phase C result: FLAC is dropped.** `flacenc` 0.5.1 (the newest release) passes the licence check (`cargo deny check licenses`: Apache-2.0, and its new dependencies `crc`, `heapless`, `md-5`, `seq-macro`, `hash32` and `built` are MIT or Apache-2.0), but fails the advisory check: it requires `heapless` 0.8, which has seven "unsound" advisories (RUSTSEC-2026-0574 and the following ones) fixed only in `heapless` 0.9.4, which `flacenc` cannot use. Ignoring them would need a reason Mumcord cannot give for code it does not control. The other pure-Rust FLAC encoders on crates.io are young releases below 1.0 that this specification did not consider; picking one would be a new decision. FLAC can be checked again when `flacenc` moves to `heapless` 0.9; until then Opus and WAV are the formats.
  - **Not offered:** WebM (made for video, needs a new muxer, worse player support for audio only), Ogg Vorbis and MP3 (need new encoders, worse quality per size than Opus).
- **Why decode and re-encode per person** instead of saving the received Opus packets directly: received packets have gaps, varying packet sizes and lost packets, and the files must line up to the millisecond. Re-encoding the decoded frames on the writer thread is simple, uses the same timeline as the mixed file and costs little CPU.
- **Test hooks** (only with the existing `test-backend` cargo feature, never in release builds): `MUMCORD_RECORDING_FREE_SPACE=<bytes>` replaces the free-space reading; `MUMCORD_RECORDING_WRITE_DELAY_MS=<ms>` delays each write on the writer thread. Recordings use the normal settings, so tests set the folder through settings.

## 9. Non-functional requirements

- **CPU.** With a recording running, the playback thread's time per frame rises by at most 20 µs median with 4 people speaking (one copy per person and frame). The writer thread uses at most 3 % of one core for the mixed file in Opus and at most 10 % with 8 people in per-person Opus mode, on the CI runner.
- **Latency.** No added delay for voice in either direction.
- **Robustness.** A slow, full or vanished drive never interrupts voice (FR-26.25 to FR-26.28).
- **Privacy.** Recordings are personal data of everyone in them. They stay on the computer, are never uploaded, are not in logs, and have private file permissions (FR-26.30, FR-26.31). `PRIVACY.md` gets a section "Call recordings": what is recorded, where it is saved, that others see the marker, that Mumcord never uploads it, and that the user is responsible for consent and for what they do with the files.
- **Security.** No new network surface. File names built from server, channel and person names (untrusted) are sanitised (FR-26.19) so they cannot escape the recordings folder (`..`, slashes, reserved names like `CON` on Windows).
- **Compatibility.** Only standard protocol fields; works against unmodified Mumble servers and is visible to the official client.

## 10. Build, packaging & release

- `mumble-client-protocol` 0.2.2 with `set_self_recording` (FR-26.8), released from its own repository before phase A is merged.
- `hound` becomes a normal dependency of `codec`; no other new dependency in phases A and B. Phase C may add `flacenc`; then third-party notices and SBOM are regenerated. (Phase C did not add it, section 8.)
- README: a short "Recording calls" section. Changelog entry under "Added" in `[Unreleased]`.

## 11. Acceptance criteria

### 11.1 Automated — offline, no devices (every platform's CI)

- **AC-26.1** The Ogg Opus writer produces a file that the `ogg` and `opus` crates decode back to the same length (±10 ms) as the frames written; a file whose writer was dropped without closing decodes up to the last flushed second.
- **AC-26.2** The WAV writer's file, cut off after 3.5 seconds without closing, is repaired by the repair routine and then reads as exactly the written samples.
- **AC-26.3** The timeline places frames from two sources with clocks drifting by 0.1 % correctly: after a simulated hour the offset between them stays within 60 ms, and frames handed over in bursts of up to 50 ms play back to back without drops or gaps.
- **AC-26.4** The person tap skips frames from listened channels, whispers, locally muted people and while deafened; the mic tap skips frames that are not sent or sent with a whisper target.
- **AC-26.5** With the taps active, the playback and capture paths do not allocate (the existing allocation test extended to a running recording).
- **AC-26.6** A full queue drops frames, counts them and never blocks the producer.
- **AC-26.7** File name sanitising turns `../a`, `CON`, `a/b`, names with emoji and 200-character names into safe names inside the folder; collisions get ` (2)`.
- **AC-26.8** WAV splitting at the size limit (with a lowered limit in the test) continues seamlessly in ` (part 2)`.
- **AC-26.9** A simulated `ServerConfig` with `recording_allowed = false` disables recording with the reason; one without the field allows it; a refusal of the flag during a recording stops and saves it (FR-26.4, FR-26.5). No test server is reconfigured for this.

### 11.2 Automated — Linux end-to-end against the local test server

Setup: `testenv` server `v15`, Mumcord with `MUMCORD_AUDIO_BACKEND=file:testenv/audio/speech.wav:<out.wav>` and voice activity set to always send, `MumbotLocal` in `Lobby` playing `tone-a.mp3` (`testenv/README.md:83-92`), and a second client that observes user states (a second Mumcord instance or a small observer built on the protocol crate).

- **AC-26.10** Starting a recording sets the flag: the observer sees `recording = true` for the Mumcord user within 1 second; stopping sets it to `false` within 1 second.
- **AC-26.11** When the observer sets its own `recording` flag, Mumcord shows the REC marker with the accessible name "Recording" on the observer's row within 1 second, and removes it within 1 second when the observer clears it.
- **AC-26.12** A 20-second mixed Opus recording yields one `.opus` file in `<folder>/<server>/` named after date and `Lobby`, 20 s ± 1 s long, containing speech energy where `speech.wav` played and the bot's tone where the bot played, and no notification sound (a join sound triggered during the test is absent).
- **AC-26.13** The same in WAV yields a 48 kHz mono 16-bit file of the expected length.
- **AC-26.14** (Phase B) Per-person mode yields one file for the user and one for `MumbotLocal`, of equal length (±10 ms); the user's file contains only speech, the bot's only the tone.
- **AC-26.15** Files and new folders have mode `0600` and `0700`.
- **AC-26.16** Switching channel during a recording keeps one file; leaving voice stops and saves; the "Recording saved" message appears with Open folder.
- **AC-26.17** Killing Mumcord (`SIGKILL`) during a WAV recording, then starting it again, repairs the file, shows the repair notice, and the file plays to within 1 second of the kill.
- **AC-26.18** With `MUMCORD_RECORDING_FREE_SPACE` below 500 MB the start is refused with the message; lowering it below 200 MB during a recording stops and saves it.
- **AC-26.19** With `MUMCORD_RECORDING_WRITE_DELAY_MS=3000` the slow-disk warning appears, voice keeps playing without new playback underruns (playback stats), and the saved message mentions lost audio.
- **AC-26.20** First start shows the consent notice; Cancel records nothing and sets no flag; "I understand" starts, and the notice never appears again.
- **AC-26.21** The hotkey action starts and stops a recording without the dialog.
- **AC-26.22** Keyboard only: the whole flow (open dialog, start, stop, open folder) works without a mouse; the screen-reader announcements fire once each.

### 11.3 Manual checklist — Windows and macOS (short)

Run by a person on each system before the milestone release and recorded in the pull request. Not automated; none of it has been run yet.

| Check | Windows | macOS |
|---|---|---|
| Default folder is `Mumcord recordings` in the Music folder | [ ] | [ ] |
| Open folder (after "Recording saved") opens the file manager with the file or folder selected | [ ] | [ ] |
| A mixed Opus and a mixed WAV recording play in the system's default player | [ ] | [ ] |
| A per-person recording's files line up when dropped into an audio editor at position zero | [ ] | [ ] |
| The start dialog shows the size estimate ("About 30 MB per hour." for Opus, "About 350 MB per hour." for WAV) | [ ] | [ ] |
| Unplugging a USB drive used as the recordings folder stops the recording with the write-error message and voice continues | [ ] | [ ] |
| Killing Mumcord during a WAV recording, then starting it again, shows the repair notice and the file plays | [ ] | [ ] |
| The Start / stop recording hotkey works while another app is in front | [ ] | [ ] |
| Light and dark screenshots of the dialog, strip, message and the REC marker look as in the mockup | [ ] | [ ] |

## 12. Phasing

Each phase is one small, separately verifiable step on a feature branch from `train/0.11.0`; the phases are collected into one pull request.

| Phase | Content | Done when |
|---|---|---|
| **A — Mixed file, flag and UI** | Protocol crate 0.2.2; show others' REC marker (useful even before recording exists, so it is the first task); taps, queues, writer, timeline; Opus and WAV; flag; free space, slow disk, write errors, crash repair, permissions; voice bar button (replaced by the Apps menu entry, section 15), menu, hotkey, dialog, consent notice, strip, message, Settings > Recording; translations; `PRIVACY.md`, README, changelog; screenshots. | AC-26.1 to AC-26.13 and AC-26.15 to AC-26.22 green |
| **B — One file per person** | Per-person files, aligned lengths, rejoin handling, 32-person limit, the mode option in dialog and settings. | AC-26.14 green, AC-26.3 extended to many sources |
| **C — Polish** | FLAC (if the check passes), the Windows and macOS checklists, a size estimate in the dialog ("about 30 MB per hour"), tuning from feedback of A and B. | Checklist 11.3 recorded in the pull request |

## 13. Decisions and open questions

### 13.1 Product decisions (decided by the product owner)

**P1 – Consent and legal wording.**

- **Decided: the recommended default.** The first-use notice and the dialog line in section 5.2, word for word. Plain language, no legal advice, no promise. It says three facts (saved only here; everyone sees REC; consent may be required depending on the country) and one suggestion (ask when in doubt).
- Alternative A — **only the dialog line**, no one-time notice. Lighter, but people who turn off "Ask before each recording" and use the hotkey would never see any hint.
- Alternative B — **a checkbox "I have everyone's consent"** before every recording. Feels like a legal statement Mumcord cannot check, annoys regular users, and may give a false sense of protection. Not recommended.
- Alternative C — **automatic chat message** "<name> started recording" in the channel, in addition to the flag. Clear for everyone, but noisy, and Mumble users already see the flag. Not in the default; could be an option later (Q2).

**P2 – Setting Mumble's recording flag.**

- **Decided: the recommended default. Always set it while recording, with no option to turn it off.** It is honest, it is what the official client does, and other people (Mumble and Mumcord users) see "REC" next to the name. Hiding a recording from the people being recorded is exactly what consent rules are about.
- Alternative A — **a setting "Show others that I'm recording"** (on by default). Makes secret recordings easy and would make Mumcord the client people use for that. Not recommended.
- Alternative B — **never set it.** Not recommended for the same reason, and it would break the expectation of Mumble users who know the marker.

### 13.2 Decisions (answers to the mockup's five questions and the other points)

| # | Question | Decision | Why, in simple terms |
|---|---|---|---|
| D1 | Record button permanently in the voice bar, or only in the voice menu? (mockup question 2) | **Revised in 0.14.0 (#1108):** no button in the voice bar; an entry in the chat's Apps menu and one in the voice menu. Originally: both a voice bar button and the voice menu entry. | Screen sharing is used far more often than recording, so it takes the voice bar place. Recording stays easy to find in the Apps menu and easy to stop from the strip, both menus and the hotkey. |
| D2 | Hotkey under Settings > Hotkeys or inline in the recording settings? (question 3) | **Under Settings > Hotkeys**, shown read-only on the Recording page with "Change in Hotkeys". | All hotkeys and their conflict checks live in one place. The Recording page still shows which key is set. |
| D3 | Sample rate and channels? | **48 kHz mono** for all files. | Mumble voice is 48 kHz mono; stereo would only double the size without adding anything (positional placement is Q4). |
| D4 | Own "Recording" settings page or inside Voice & Audio? (question 4) | **Own page**, as drawn. | Five settings plus the privacy line would crowd the audio page; people look for "Recording" by name. |
| D5 | Others' REC markers: text label or only a dot? (question 5) | **Red dot plus the text "REC"** in the tree and members panel; dot only on avatars, always with the label "Recording" for screen readers. | Colour alone is not enough for people with colour blindness, and "REC" is understood everywhere. |
| D6 | Listened channels (spec 17): included? | **Not recorded.** | The people in that other channel are not in the user's call and may not notice the REC marker. The recording is "the call I'm in". |
| D7 | Whispers: included? | **Not recorded,** neither received nor sent. | A whisper is a private side conversation; the sender expects only the receiver to hear it. |
| D8 | Folder and file names | Music folder / `Mumcord recordings` / server / date and channel (FR-26.19). | Easy to find in a file manager, sorted by date, separate per server. |
| D9 | Names in file names and metadata? (privacy) | **No person names for the mixed file. Person names in per-person file names** (otherwise the files are useless for editing). Metadata minimal (FR-26.20). | Names in file names can end up in backups or listings, so they are only used where needed. |
| D10 | Channel switch / reconnect / server switch | Channel switch and automatic reconnect: **continue**. Server switch, leaving voice, quitting: **stop and save**. | Within one server the call goes on; a new server means new people who have not been told. |
| D11 | Mixdown or per person, which default? | **Mixed file** by default; per-person in phase B. | Most people want one file to listen to; editors pick the other mode. |
| D12 | Format default | **Opus**; WAV as lossless option; FLAC in phase C if its check passes. | Small, good, already in Mumcord; see section 8. |
| D13 | Is the consent wording right? (question 1) | Mostly; fixed to "everyone on this server" (5.5) and finalised in P1. | The flag is visible server-wide, not only in the channel. |

### 13.3 Open questions (building starts on the recommended default)

| # | Question | Recommended default |
|---|---|---|
| Q1 | Should the Opus bitrate be selectable? | No. 64 kbit/s mono is transparent for voice; WAV exists for those who want more. |
| Q2 | Offer an automatic chat message "X started recording" as an option later? | Not in 0.11.0. Revisit if users report that the REC marker is overlooked. |
| Q3 | A maximum length or a reminder for forgotten recordings? | No limit in 0.11.0; the strip and the REC marker are always visible. If forgotten recordings become an issue, add a reminder after 4 hours. |
| Q4 | Record in stereo with positional audio placement? | No; mono only. Positional audio is rare and the placement depends on the listener's game. |
| Q5 | Is 32 people for per-person files enough? | Yes; larger channels use the mixed file. |
| Q6 | Ask before each recording: default on? | Yes (as in the mockup). |
| Q7 | Should the mixed file be written alongside per-person files in per-person mode? | No; one mode at a time keeps the dialog simple. Reconsider in phase C if podcasters ask for a reference mix. |

### 13.4 Risks

- **Legal expectations differ by country.** Mumcord can only be honest and visible; the responsibility stays with the user. The decided wording (P1) is deliberately plain and promises nothing.
- **Servers that forbid the flag** behave in slightly different ways across server versions; FR-26.5 handles any refusal by stopping cleanly.
- **Clock drift** between devices over hours is handled by the timeline (6.2); AC-26.3 guards it.
- **Large WAV recordings** fill drives fast (per person 350 MB per hour); the free-space checks and the Opus default limit the damage.

## 14. Impact on the roadmap

Standalone feature of milestone 0.11.0; no effect on the epics. `specs/roadmap.md` gets an entry in the spec index. Needs a small release of `mumble-client-protocol` (0.2.2).

## 15. Addendum – voice bar and Apps menu (0.14.0, #1108)

Product decision by the product owner (issue #1108): screen sharing is used far more often than recording, so it takes the record button's place in the voice bar.

- **Voice bar:** the record button is removed. The order is microphone, headphones, **screen share**, camera, hang up. The screen share button starts and stops sharing exactly like "Share screen" in the Apps menu (same picker, same states). Its label is "Share screen" or "Stop sharing"; when sharing is not possible it is marked unavailable (it stays focusable) and its tooltip gives the reason, which screen readers also hear.
- **Apps menu:** recording gets its own entry (section 5.1): "Start recording" with the mode hint, or the reason when it is not possible; "Stop recording" with "REC" and the elapsed time while recording. "Share screen" stays in the Apps menu as well.
- **Unchanged:** the voice menu entry, the hotkey, the recording strip with its Stop button, the REC marker everyone sees (P2) and the consent notice (P1).
- Decision D1 and FR-26.4, FR-26.32, FR-26.34, sections 5.1 and 5.6 are updated accordingly.
