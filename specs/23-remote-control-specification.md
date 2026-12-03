# Mumcord · Feature 23 – Remote control from scripts: command line and D-Bus · Specification

> Status: Draft for review (open questions in section 13 carry defaults, so building can start) · As of: 2026-12-03
> Sources: issue #865 ("Remote control from scripts: command line and D-Bus"), including the comment asking for `rpc togglemute` as a Wayland hotkey workaround
> Builds on: `specs/01-foundation-specification.md` (stack, push-to-talk FR-1.5/FR-1.21, deep links FR-1.11, tray, locales, accessibility), `specs/02-multi-server-themes-specification.md` (several servers, the voice server FR-2.2, link rules FR-2.13), `specs/03-comfort-polish-specification.md` (global hotkeys FR-3.72/FR-3.73, settings conventions), `specs/13-freebsd-support-specification.md` (single instance on FreeBSD, FR-13.12). All decisions there stay valid.
> Numbering: file number 23 → requirement IDs `FR-23.x` and `AC-23.x`. Standalone feature of milestone 0.11.0, not a roadmap epic. Base branch: `milestone/0.11.0`.

## 1. Goal & context

The official Mumble client can be controlled from outside the window: `mumble rpc togglemute` in a terminal or behind a desktop shortcut, a D-Bus interface on Linux, and `--hidden` to start without a window. People use this for three things: hotkeys on desktops where an application cannot register global keys itself (mainly Wayland compositors such as Sway and Hyprland), hardware button boxes ("stream deck" style), and small scripts ("mute me when the screen locks").

Mumcord has none of this today. It understands `mumble://` links and has a "start minimized" setting, nothing more. This feature adds **remote control**: a small set of commands that another program on the same computer, running as the same user, can send to a running Mumcord — first over the command line on every desktop platform, then over D-Bus on Linux and FreeBSD.

**Security is the centre of this specification.** A remote command acts as the user. "Unmute" and "start talking" open the microphone without the user touching Mumcord. Every decision below is made so that the feature can never surprise the user: it is off until the user turns it on, opening the microphone needs a second, separate permission, the microphone can never stay open by accident, and no command ever hands out names, chat or secrets.

What exists today (verified in the code):

- **A second start already hands its arguments to the running Mumcord.** On Linux, Windows and macOS this is the single-instance plugin (`src-tauri/src/lib.rs:637-643`, dependency in `Cargo.toml:279`); on FreeBSD it is Mumcord's own Unix socket in a folder only this user can enter (`src-tauri/src/single_instance.rs:7-13`, `:43`, used in `src-tauri/src/lib.rs:628-631`). Links among the handed-over arguments (`mumble://`, `mumcord://`) are opened (`src-tauri/src/deeplink.rs:91`; on FreeBSD `src-tauri/src/deeplink.rs:96-108`); without a link the window is simply brought to the front (`src-tauri/src/lib.rs:638-643`, `src-tauri/src/deeplink.rs:103-105`). This channel is **one-way**: the second start learns nothing back, so it cannot report success, failure or a state.
- **A `mumble://` link from a second start already connects and joins.** A link to a saved server connects to it, or joins the named channel if already connected, and always shows the window (`src-tauri/src/deeplink.rs:178-209`). So "join a channel from a script" exists today in this form.
- **Mute and deafen** are engine functions (`crates/engine/src/session/voice/server.rs:34`, `:39`) exposed to the UI (`src-tauri/src/commands/session.rs:671`, `:678`). They act on the **voice server** — the one server that carries voice when several are connected (`crates/engine/src/session/voice/server.rs:20`). Without a connection the choice is only remembered for the next join (`crates/engine/src/session/voice/server.rs:261-267`).
- **Push-to-talk** is one switch in the audio controls (`crates/codec/src/dsp/controls.rs:295`), set by the key handler (`src-tauri/src/lib.rs:890`, `src-tauri/src/ptt.rs:168`). The audio pipeline only looks at it in push-to-talk mode (`crates/codec/src/dsp/mod.rs:337`; talk modes in `crates/store/src/settings.rs:27-32`). The key itself comes from the global-shortcut plugin, or on Wayland from the desktop's GlobalShortcuts portal (`src-tauri/src/ptt.rs:1-18`). Desktops without that portal — Sway is the best-known one — have no working global push-to-talk key in Mumcord today.
- **Global hotkeys** for mute, deafen, opening Mumcord and more use the same backends and the same limits (`src-tauri/src/hotkeys.rs:1-17`, actions in `crates/store/src/settings.rs:656-673`).
- **Start minimized** only applies to the start at login, through the `--autostart` flag (`src-tauri/src/autostart.rs:17`, `:30`; setting in `crates/store/src/settings.rs:777`).
- **The tray icon** already shows muted and talking (`src-tauri/src/tray.rs:1-3`).
- **D-Bus is already used** on Linux and FreeBSD: `zbus` is a direct dependency there (`Cargo.toml:245`, `src-tauri/Cargo.toml:71`, `:89`) and is used for notifications (`src-tauri/src/notifications.rs:379`) and KDE settings (`src-tauri/src/kde_x11.rs:138`). No new library is needed.
- **Windows:** Mumcord is built as a window program without a console (`src-tauri/src/main.rs:2`). Such a program cannot print into the terminal it was started from.
- **Packages:** AppImage, deb, rpm, AUR, FreeBSD package, Windows installer and portable zip, macOS app and dmg (`src-tauri/tauri.conf.json:31`, `packaging/`). Mumcord does not ship a Flatpak or Snap; the code only recognises when it runs inside one (`src-tauri/src/lib.rs:827`).
- **Tests** already start several Mumcord instances in the E2E container, each with its own private session bus and its own runtime folder (`e2e/helpers/app.ts:240-250`, `e2e/container-run.sh:21-22`).

## 2. Scope

### 2.1 In scope

- A command line, `mumcord rpc <command>`, that talks to the running Mumcord of the same user and reports the result as an exit code. Linux, Windows, macOS, FreeBSD.
- The commands: mute, unmute, toggle mute, deafen, undeafen, toggle deafen, start talking, stop talking, show / hide / toggle the window, open a `mumble://` link, and a status query of the user's **own** state.
- A D-Bus interface with the same commands and the same state, on Linux and FreeBSD.
- Two settings: "Allow remote control" (off by default) and "Allow remote commands to open the microphone" (off by default), plus the safety limit for remote push-to-talk.
- A visible hint whenever a remote command opened the microphone.
- A start flag `--hidden` that starts Mumcord without showing its window.
- A documentation page for people who write scripts, with ready-made examples.
- Translations of the settings and notices for all shipped locales.

### 2.2 Out of scope / later

- **No control over the network.** No TCP or UDP port, no web server, no WebSocket, no remote machine. This is not planned for later either.
- **No command that returns other people's data or secrets:** no chat, no names of users, channels or servers, no addresses, no certificate, no passwords, no settings.
- **No answering on Mumble's own D-Bus name** (`net.sourceforge.mumble.mumble`), see section 8.4.
- No commands for chat, moderation, camera, screen sharing, volume, device selection, whisper targets or plugins. The command set is deliberately small; additions need their own decision.
- No choice of server per command (`--server`): commands always act on the voice server (FR-23.21).
- No stream of events on the command line (`rpc watch`). Scripts that want live changes use D-Bus on Linux/FreeBSD or ask `status` again.
- No "install the command line tool" button on macOS and no change of the user's `PATH` by Mumcord on any platform; the documentation explains the one manual step.
- No Flatpak or Snap packaging. Section 8.6 only records what would work there.
- Mobile apps (Android, iOS).
- Nothing on the Mumble server. Remote control is purely local.

## 3. Roles & permissions

There are no server roles in this feature. What matters is **which local program may command Mumcord, and what it may do**.

| Who | May | Enforced by |
|---|---|---|
| A program of **another user** on the same computer | Nothing | The operating system: the control channel lives where only the owner can reach it, and Mumcord additionally checks the caller's user (FR-23.3, FR-23.4) |
| A program on **another computer** | Nothing | There is no network listener (FR-23.2) |
| A program of the **same user**, remote control **off** (default) | Nothing | Mumcord does not listen at all (FR-23.6) |
| Same user, remote control **on** | Mute, deafen, stop talking, show/hide the window, open a link, ask for the own status | Mumcord |
| Same user, remote control on **and** microphone permission on | Additionally unmute, undeafen, the two toggles in the "opening" direction, start talking | Mumcord (FR-23.8) |

In plain words: **turning remote control on can only make you quieter. Making you audible needs a second switch**, and even then Mumcord shows that it happened.

An honest limit: a program that already runs as the user can do a lot without this feature — read the user's files, on some desktops press keys in other windows, and even today start `mumcord mumble://…` to connect to a saved server. Remote control must not make that worse (hence "off by default" and the second switch), but it cannot protect a user from malware that already runs in their account. The specification does not pretend otherwise.

## 4. Functional requirements

### 4.1 Security rules (apply to everything below)

- **FR-23.1 Local and same user only.** A command is accepted only from a process on the same computer that runs as the same operating-system user as Mumcord.
- **FR-23.2 No network.** Remote control never opens a network port. The command line uses a local control channel (FR-23.3); D-Bus uses the user's session bus only, never the system bus. If the session bus address is not a local one (a bus reached over TCP), Mumcord does not offer the D-Bus interface and logs why.
- **FR-23.3 The control channel.** A channel of its own, built the way the FreeBSD single-instance socket already is:
  - Linux, FreeBSD, macOS: a Unix socket `mumcord/rpc.sock` in the user's runtime folder (`$XDG_RUNTIME_DIR`), with the same fallbacks and ownership checks as `src-tauri/src/single_instance.rs:7-13` when that folder does not exist (which is the normal case on macOS). The socket and its folder are readable and writable by the owner only.
  - Windows: a named pipe whose name contains the user's identifier and the login session, created so that only this user can open it and remote clients are rejected.
- **FR-23.4 Caller check.** In addition to the file permissions, Mumcord asks the operating system which user is on the other end of each connection (Unix socket, named pipe, D-Bus caller) and refuses anyone else. This is a second lock on the same door, in case a folder permission is ever wrong.
- **FR-23.5 Nothing private leaves.** No command and no D-Bus property returns chat, names of people, channels or servers, addresses, certificates, passwords, tokens or settings. The only data that ever travels back is the list in FR-23.23. Error texts are fixed English sentences and contain no such data either.
- **FR-23.6 Off means off.** While "Allow remote control" is off — the default — Mumcord creates no control channel and owns no D-Bus name. A command then fails exactly as if Mumcord were not running (FR-23.17). Turning the switch off closes the channel and releases the name at once, and ends a remote push-to-talk that is being held.
- **FR-23.7 Commands that only make the user quieter or more visible to themselves** need only the main switch: `mute`, `deaf`, `stoptalking`, `show`, `hide`, `togglewindow`, `open`, `status`.
- **FR-23.8 Commands that can open the microphone** need the second switch "Allow remote commands to open the microphone": `unmute`, `undeaf` (undeafening can also unmute), `starttalking`, and `togglemute` / `toggledeaf` **when the toggle would unmute or undeafen**. With the second switch off, a toggle that would mute or deafen still works; a toggle that would open is refused with the "not allowed" result (FR-23.16). The refusal changes nothing. `unmute`, and `togglemute` in the opening direction, behave exactly like the mute button in the window: while the user is deafened they unmute **and undeafen** (FR-1.22, as the official Mumble client does), succeed with code 0 and show the notice of FR-23.37. They never report success while leaving the user deafened.
- **FR-23.9 Rate limit.** Mumcord accepts at most 100 commands per second in total, across command line and D-Bus; more are refused with the "busy" result. `mute`, `deaf` and `stoptalking` are never refused for this reason — a command that closes the microphone always gets through. Mute and deafen changes are passed on to the Mumble server at most 4 times per second; faster changes collapse into the final state, so a runaway script cannot flood the server.
- **FR-23.10 Small and strict input.** A request is at most 4 KiB, must arrive within one second and must be exactly one known command; anything else is dropped without effect. At most 8 connections are served at a time. A malformed request never crashes or blocks Mumcord.
- **FR-23.11 Logging without personal data.** The log records the command name, the channel (command line or D-Bus) and the result. It never records the argument of `open` (a link can hold a password, as `src-tauri/src/deeplink.rs:173` already notes), no names and no caller details beyond "same user: yes/no". Refused and rate-limited commands are logged at most once per 10 seconds per kind, so a loop cannot fill the log.

### 4.2 The command line

- **FR-23.12 Form.** `mumcord rpc <command> [argument]`. The word `rpc` and the command names are exactly Mumble's, so an existing shortcut works after replacing `mumble` with `mumcord`:

  | Command | Effect | Needs microphone switch |
  |---|---|---|
  | `mute` | Mute yourself | no |
  | `unmute` | Unmute yourself | **yes** |
  | `togglemute` | Switch between the two | only in the unmute direction |
  | `deaf` | Deafen yourself (also mutes, as everywhere in Mumble) | no |
  | `undeaf` | Undeafen yourself | **yes** |
  | `toggledeaf` | Switch between the two | only in the undeafen direction |
  | `starttalking` | Hold push-to-talk (FR-23.26) | **yes** |
  | `stoptalking` | Release push-to-talk | no |
  | `show` | Bring the main window to the front | no |
  | `hide` | Hide the main window (to the tray, like closing to tray) | no |
  | `togglewindow` | Show if hidden, hide if shown | no |
  | `open <mumble://…>` | Hand a link to the existing link handling (FR-23.24) | no |
  | `status [field] [--json]` | Print the own state (FR-23.23) | no |

  The first eight are Mumble's full `rpc` list. The last five are new and follow the same style (one lower-case word). There are no second names or aliases: one vocabulary is easier to document and to search for.
- **FR-23.13 Fast path.** `mumcord rpc …` is recognised at the very beginning of the program, before the window system, the database, logging or the single-instance hand-over are touched. It sends the command, waits for the answer and exits. It never shows a window, a tray icon or a Dock icon, and it never becomes the running Mumcord.
- **FR-23.14 `mumcord rpc --help`** lists the commands and exit codes in English and works without a running Mumcord. `mumcord --version` and `mumcord --help` are added in the same way (they do not exist today).
- **FR-23.15 Output.** Successful action commands print nothing. Errors print one English line to the error stream: `mumcord: <reason>`. `status` prints to the normal output (FR-23.23). Output is **English only and not translated**: scripts read it, and a script must not break because the user changed the app language. The window, the settings and the notices are translated as usual (section 5.5).
- **FR-23.16 Exit codes.** Stable, documented, and the main result for scripts:

  | Code | Meaning | Message |
  |---|---|---|
  | 0 | Done (also when the state was already the wanted one) | – |
  | 1 | Unexpected internal error | `internal error` |
  | 2 | Unknown command or wrong arguments | usage text |
  | 3 | No Mumcord to talk to | `Mumcord is not running, or remote control is turned off (Settings → Remote control)` |
  | 4 | Not allowed by the settings | `this command opens the microphone; allow it in Settings → Remote control` |
  | 5 | Needs voice, but voice is not active on any server | `not in voice` |
  | 6 | Does not apply in the current talk mode | `push-to-talk is not the active talk mode` |
  | 7 | Too many commands | `busy, try again` |
  | 8 | Mumcord did not answer within 2 seconds | `no answer from Mumcord` |

- **FR-23.17 Mumcord is not running.** The command fails with code 3 and starts nothing. Reason: a mute key that silently launches a chat program, or a push-to-talk key that starts an app and connects to servers, is exactly the kind of surprise this feature must avoid. A script that wants Mumcord running starts it itself (`mumcord --hidden`, FR-23.33) and then sends commands.
- **FR-23.18 Remote control is off.** Same result as FR-23.17 (code 3), because nothing listens (FR-23.6). The message names both possible causes and where the switch is.
- **FR-23.19 Version tolerance.** The request carries a format version. When the command line and the running Mumcord come from different versions (during an update), unknown commands fail with code 2 and known ones keep working.

### 4.3 Behaviour of the commands

- **FR-23.20 Not connected.** `mute`, `unmute`, `deaf`, `undeaf` and the toggles succeed and are remembered for the next time voice starts — this is what the buttons in the window do as well (`crates/engine/src/session/voice/server.rs:261-267`). `starttalking` fails with code 5. `stoptalking`, the window commands, `open` and `status` work normally.
- **FR-23.21 Several servers.** Commands act on the **voice server** (FR-2.2), the one server that carries the user's voice. There is no way to name another server. This matches the tray menu and the global hotkeys, and it keeps server names out of the interface.
- **FR-23.22 Never start voice by remote.** When servers are connected but none carries voice (all are read-only), mute and deafen commands only store the choice; they do not make the user join voice. Joining voice from outside is only possible through a link (FR-23.24), which shows the window.
- **FR-23.23 Status.** `mumcord rpc status` prints the user's own state, one `key=value` per line, in this fixed order:

  ```text
  connected=true
  voice=true
  muted=false
  deafened=false
  talking=false
  talk_mode=push_to_talk
  remote_talk=false
  ```

  - `connected`: at least one server connection is up. `voice`: one of them carries voice.
  - `muted`, `deafened`: the user's own choice (not a mute imposed by a server admin).
  - `talking`: Mumcord is transmitting the user's voice right now.
  - `talk_mode`: `push_to_talk`, `voice_activation` or `continuous`.
  - `remote_talk`: push-to-talk is currently held by a remote command.

  `status <field>` prints just that value (`true`, `false` or the mode), which is the easy form for shell scripts. `status --json` prints the same data as one JSON object with an added `"version": 1`. New fields may be added at the end in later versions; existing ones never change their meaning. The list contains **nothing about anyone else**: no server, no channel, no count of people, no names. Exit code is 0 whenever the status could be read; the values are in the output, not in the exit code.
- **FR-23.24 Open a link.** `mumcord rpc open <link>` accepts only `mumble://` and `mumcord://` links and passes them to the existing link handling unchanged (`src-tauri/src/deeplink.rs:162-209`): saved servers connect, unknown servers are handled as the link rules (FR-2.13) say, the connection limit applies, and the window is always brought to the front. That window is the visible sign that something connected. The command returns 0 when the link was accepted for handling, 2 when it is not one of the two link types; it does not wait for the connection. Starting Mumcord with a link as its only argument keeps working exactly as today.
- **FR-23.25 Window commands** use the existing window functions (`src-tauri/src/window.rs:108`, `:224`). `hide` on a system without a tray minimises the window instead of hiding it, so it can never become unreachable — the same rule the close button follows.

### 4.4 Remote push-to-talk (first-class use case)

Binding a compositor shortcut to `starttalking` on key press and `stoptalking` on key release is the standard way to get push-to-talk on Wayland desktops without the GlobalShortcuts portal. It is treated as a main use case, not as a side effect.

- **FR-23.26 Meaning.** `starttalking` holds push-to-talk exactly as if the user held their push-to-talk key; `stoptalking` releases it. The microphone is open while the real key **or** the remote hold is active. Both go through the same switch as today (`crates/codec/src/dsp/controls.rs:295`); nothing on the real-time audio path changes.
- **FR-23.27 Only in push-to-talk mode.** In "voice activation" and "continuous" mode `starttalking` fails with code 6 and changes nothing. Remote control never switches the talk mode.
- **FR-23.28 Mute wins.** While the user is muted or deafened, `starttalking` succeeds but nothing is transmitted — exactly like pressing the real key while muted. It never unmutes.
- **FR-23.29 Safety limit (the "stop never arrives" problem).** A key-release can get lost: the compositor is restarted, the shortcut helper crashes, the screen locks while the key is down, a script dies between the two calls. The microphone must not stay open because of that. Therefore every remote hold ends by itself after a time limit: **2 minutes by default**, adjustable in the settings to 30 seconds, 1, 2, 5 or 10 minutes. There is no "never".
  - A new `starttalking` while already holding restarts the limit. A key that auto-repeats therefore keeps talking alive naturally, and a deliberate long speech is possible by pressing again.
  - When the limit ends a hold, Mumcord shows a notice (section 5.3) so the user knows why they went silent.
- **FR-23.30 A remote hold also ends** when: `stoptalking` arrives; the user mutes or deafens (by any means); voice ends or moves to another server; the talk mode changes; remote control or the microphone permission is switched off; Mumcord quits. After any of these, talking again needs a new `starttalking`.
- **FR-23.31 `stoptalking` is always safe.** It needs no microphone permission, is never rate-limited (FR-23.9), succeeds when nothing is held, and does not release the user's real key.
- **FR-23.32 Speed.** From the moment the command is sent to the microphone being open: at most **10 ms** over D-Bus and at most **50 ms** over the command line of an installed package (deb, rpm, AUR, FreeBSD package, Windows, macOS), measured on a normal desktop computer, in 95 of 100 presses. For comparison: a delay above roughly 100 ms starts to cut off the first syllable. The AppImage command line is slower because every start of an AppImage first unpacks its file system (often 100–300 ms); the documentation says so and recommends D-Bus for push-to-talk with the AppImage (section 8.6).

### 4.5 Starting hidden

- **FR-23.33** `mumcord --hidden` starts Mumcord without showing the main window, with the same rules and the same fallback (no tray → show minimised) as a login start with "Start minimized" on (`src-tauri/src/autostart.rs:30`, `src-tauri/src/window.rs:190`). If Mumcord already runs, `--hidden` does nothing and does not bring the window up. The flag is independent of the remote control switch: it is a way of starting, not a command.

### 4.6 D-Bus (Linux and FreeBSD)

- **FR-23.34** While "Allow remote control" is on, Mumcord owns the name `app.mumcord.client.RemoteControl` on the session bus and offers one object with one interface (details in section 8.4). The methods are the commands of FR-23.12 with the same rules, permissions, limits and safety timeout; the state of FR-23.23 is offered as read-only properties with the standard change signal.
- **FR-23.35** If the name is already taken (a second Mumcord with another profile on the same bus) or no session bus exists, Mumcord continues without D-Bus, logs it once and shows "D-Bus: not available" in the settings group. The command line is not affected.
- **FR-23.36** D-Bus errors carry the same meanings as the exit codes 4–7 (section 8.4). D-Bus activation is not installed: a D-Bus call never starts Mumcord (same reason as FR-23.17).

### 4.7 Telling the user

- **FR-23.37 Hint when the microphone was opened remotely.** Whenever a remote command unmutes or undeafens the user, Mumcord shows a short passive notice in the main window ("Microphone unmuted by a remote command"). Several within 10 seconds collapse into one. While push-to-talk is held remotely, the own microphone indicator carries a small "remote" marker with a text label, for as long as the hold lasts; there is no notice per key press. The tray icon shows muted/talking as it already does. A switch "Show a notice when a remote command opens the microphone" (default on) can silence the notice, not the marker.
- **FR-23.38** The notices never take keyboard focus, never open a dialog and play no sound.

## 5. UI & UX

### 5.1 Settings group "Remote control"

Location: a new card **"Remote control"** directly below the Hotkeys card (`ui/src/features/settings/SettingsPages.tsx:50`, `ui/src/features/settings/sections/HotkeysSection.tsx`). Reason: people look for it where shortcuts are, and the hint on Wayland desktops without working global keys can point one card down. It is listed in the settings search (`ui/src/features/settings/settingsIndex.ts`) under "remote control", "command line", "rpc", "D-Bus", "script", "Stream Deck".

```text
 ┌ Remote control ─────────────────────────────────────────────────────┐
 │ Allow remote control                                        [ off ] │
 │ Lets other programs on this computer, running under your            │
 │ user account, send commands to Mumcord — for example a              │
 │ desktop shortcut, a button box or a script. Never over the          │
 │ network.                                                            │
 │                                                                     │
 │   Allow remote commands to open the microphone              [ off ] │
 │   Needed for "unmute", "undeafen" and push-to-talk from             │
 │   outside. Without it, remote commands can mute and deafen          │
 │   you but never make you audible.                                   │
 │                                                                     │
 │   Stop remote push-to-talk after                     [ 2 minutes ▾] │
 │   Protects you if the "stop" command never arrives.                 │
 │                                                                     │
 │   Show a notice when a remote command opens the microphone  [ on  ] │
 │                                                                     │
 │   Command line: ready        D-Bus: ready                           │
 │   How to use it ↗                                                   │
 └─────────────────────────────────────────────────────────────────────┘
```

- Both main switches are **off by default**, for new and existing users. Nothing is turned on by an update.
- The three indented rows are disabled (visible, greyed, with the reason available to assistive technology) while the main switch is off.
- The status line shows "ready" or "not available" per channel; the D-Bus part exists only on Linux and FreeBSD.
- "How to use it" opens the documentation page (section 10) through the existing external-link path (`src-tauri/src/commands/links.rs:136`).
- Changes apply immediately, without restart.
- On a Wayland session where global shortcuts are unavailable, the existing push-to-talk availability hint (data from `ptt_availability`, `src-tauri/src/commands/ptt.rs:81`) gains one sentence that points to this card ("Your desktop does not offer global shortcuts to applications. You can bind a desktop shortcut to Mumcord's remote control instead.").

### 5.2 Microphone marker

While push-to-talk is held by a remote command, the user's own microphone/talking indicator in the main window shows a small marker with the label "Remote". It is text plus icon, never colour alone, and disappears the moment the hold ends.

### 5.3 Wording

English source texts. Placeholders in braces.

| Place | Text |
|---|---|
| Card title | `Remote control` |
| Main switch | `Allow remote control` |
| Main switch help | `Lets other programs on this computer, running under your user account, send commands to Mumcord — for example a desktop shortcut, a button box or a script. Never over the network.` |
| Microphone switch | `Allow remote commands to open the microphone` |
| Microphone switch help | `Needed for "unmute", "undeafen" and push-to-talk from outside. Without it, remote commands can mute and deafen you but never make you audible.` |
| Limit | `Stop remote push-to-talk after` · options `30 seconds`, `1 minute`, `2 minutes`, `5 minutes`, `10 minutes` |
| Limit help | `Protects you if the "stop" command never arrives.` |
| Notice switch | `Show a notice when a remote command opens the microphone` |
| Status | `Command line: ready` / `Command line: not available` · `D-Bus: ready` / `D-Bus: not available` |
| Link | `How to use it` (screen-reader text: `How to use remote control, opens in your browser`) |
| Notice, unmuted | `Microphone unmuted by a remote command` |
| Notice, undeafened | `Undeafened by a remote command` |
| Notice, limit reached | `Remote push-to-talk was stopped after {duration}` |
| Marker | `Remote` (screen-reader text: `Push-to-talk is held by a remote command`) |
| Wayland hint, added sentence | `Your desktop does not offer global shortcuts to applications. You can bind a desktop shortcut to Mumcord's remote control instead.` |

Tone: factual. The help texts say what the switch allows, not that it is dangerous.

### 5.4 Accessibility

- Every control of the card is reachable and operable by keyboard, in reading order, with visible focus. Switches announce their name, state and help text; the select announces its label and value.
- Disabled rows stay in the accessibility tree and say why they are disabled ("Turn on 'Allow remote control' first").
- Notices are announced politely (status region, not alert) and never move focus. The "Remote" marker has a text equivalent and is announced once when it appears, not repeatedly.
- No meaning by colour alone; light and dark theme, system scaling and long translations (texts wrap, nothing is cut off) are supported.
- Dark and light screenshots of the card (off, on) and of the marker go to `docs/images/screenshots/` with the pull request.

### 5.5 Translations

All texts of sections 5.1–5.3 are translated into every shipped locale through the normal process (27 locale folders in `ui/src/locales/` on the base branch at the time of writing; the rule is "all shipped locales", not a fixed number). Command names inside translated texts (`unmute`, `undeafen`) stay as the translated action words, not as code. **Command-line output, exit-code messages, D-Bus names and error names stay English** in every locale (FR-23.15); the documentation page is English like the rest of `docs/`.

## 6. Audio & network

- No change to the audio pipeline, codecs or the Mumble protocol. Remote push-to-talk sets the same switch as the key; nothing new runs on the audio thread and the control code never blocks it.
- Mute and deafen go to the Mumble server exactly as when the user clicks the buttons, limited as in FR-23.9. Works against any unmodified standard Mumble server; the server cannot tell a remote command from a click.
- No new network traffic of any kind. No listener on any network interface.
- The UI never talks to the control channel; it only shows state the backend reports.

## 7. Data & state model

| Entity | Field | Type | Required | Rules/notes |
|---|---|---|---|---|
| App settings (new fields) | `remote_control` | on/off | yes | Default **off**. Gates the control channel and the D-Bus name (FR-23.6) |
| | `remote_control_microphone` | on/off | yes | Default **off**. Gates FR-23.8. Kept when the main switch is turned off and on again |
| | `remote_talk_limit` | 30 s, 1, 2, 5 or 10 min | yes | Default 2 minutes (FR-23.29) |
| | `remote_control_notice` | on/off | yes | Default on (FR-23.37) |
| Runtime only (never stored) | remote hold | held / not held, with end time | – | Combined with the real key into the one push-to-talk switch |
| | rate counters | numbers | – | FR-23.9 |

No database table, no migration beyond the settings fields, nothing per server, no history of commands. The settings are local and are not part of any export that leaves the device other than the user's own profile backup.

How a command is decided:

```mermaid
flowchart TD
    A[Command arrives] --> B{Remote control on?}
    B -- no --> X[Nobody listens: caller gets 'not running or off']
    B -- yes --> C{Same user, local, well-formed?}
    C -- no --> Y[Dropped, logged without details]
    C -- yes --> D{Within rate limit,<br/>or a closing command?}
    D -- no --> Z[Result: busy]
    D -- yes --> E{Would it open the microphone?}
    E -- no --> G[Run it]
    E -- yes --> F{Microphone permission on?}
    F -- no --> W[Result: not allowed, nothing changes]
    F -- yes --> H[Run it, show hint,<br/>start safety limit for push-to-talk]
```

## 8. Technology & architecture

Recommendation in one sentence: **one small backend module holds the rules; the command line and D-Bus are two thin doors into it, so both always behave the same.**

### 8.1 Why a control channel of its own instead of the single-instance hand-over

The existing hand-over (section 1) would be the least work, but it is one-way: the second start cannot learn whether the command worked, so there could be no exit codes, no "not allowed" and no `status`. It also only runs after the second process has started most of the application, which is too slow for push-to-talk, and its fallback is "show the window" (`src-tauri/src/lib.rs:638-643`) — the wrong reaction to a failed mute. A small request/answer channel avoids all three. It is built with the same technique and the same safety checks the FreeBSD single-instance socket already uses, so nothing conceptually new enters the code base. The single-instance behaviour and link handling stay exactly as they are.

### 8.2 Parts

- **Backend (`src-tauri`)**: a new module `remote_control` with (a) the rules: permissions, rate limit, safety timer, mapping commands to the existing engine, window and link functions; (b) the control channel server; (c) the D-Bus service on Linux/FreeBSD, using `zbus`, which is already a dependency there. Settings changes start and stop (b) and (c) at runtime.
- **Push-to-talk**: the one handler installed at `src-tauri/src/lib.rs:890` is fed by two sources, the real key and the remote hold, combined with "or". The engine and the audio crates are not changed.
- **Command-line client**: a few lines at the very start of the program (FR-23.13). It needs argument parsing, one local connection and nothing else, so it must not initialise the window system or the store.
- **Wire format** on the control channel: one line of JSON per request (`{"v":1,"cmd":"togglemute"}`) and one line per answer (`{"ok":true}` or `{"ok":false,"error":"not_allowed"}`). Internal detail, not a public interface: scripts use the command line or D-Bus, never the socket directly, and the documentation says so. This leaves Mumcord free to change it.
- **Engine and store**: four settings fields in the store. No engine change expected; if reading "voice active / talking" for `status` needs a small accessor, that is the only one.
- **UI**: the settings card, the notices (beside the existing passive notices, `ui/src/app/mounts.tsx`) and the marker. Bindings via tauri-specta as usual.

### 8.3 Windows: printing to the terminal

The problem: Mumcord for Windows is a window program (`src-tauri/src/main.rs:2`). Windows gives such a program no terminal, so `Mumcord.exe rpc status` typed into a terminal prints nothing, and the terminal does not even wait for it to finish.

| Option | What the user gets | Cost | Verdict |
|---|---|---|---|
| Attach to the parent's terminal at start | Text appears, but mixed into the prompt because the terminal does not wait; exit code unreliable when typed by hand | Small | Not recommended: looks broken exactly where people try it first |
| Exit codes only | Works for shortcuts, AutoHotkey and button boxes, which only start a program; text output only when redirected into a file or pipe | None | Enough for actions, not for `status` |
| **Small console helper `mumcord-rpc.exe`** | A real command-line program: prints, waits, returns exit codes, starts fast | A second program in the installer and the portable zip, signed like the main one, listed in the SBOM; about 1 MB | **Recommended** |

**Decision:** Phase A ships "exit codes only" on Windows — `Mumcord.exe rpc togglemute` works from shortcuts and tools, and that covers mute, deafen and push-to-talk. Phase C, which introduces `status`, adds `mumcord-rpc.exe` next to `Mumcord.exe`; it takes the same commands without the word `rpc` being needed twice (`mumcord-rpc status`) and is what the documentation shows for Windows from then on. `Mumcord.exe rpc …` keeps working.

### 8.4 D-Bus interface

- Bus: the user's **session bus** only.
- Name: `app.mumcord.client.RemoteControl` — the application identifier (`src-tauri/tauri.conf.json:4`) plus a suffix. A name below the application's own identifier is the convention, cannot clash with what the window toolkit or the single-instance plugin may register under the identifier itself, and is a name a sandboxed package would be allowed to own without extra permissions.
- Object path: `/app/mumcord/client/RemoteControl`.
- Interface: `app.mumcord.client.RemoteControl1` (the `1` is the interface version; incompatible changes would get a `2` next to it).

| Member | Kind | Notes |
|---|---|---|
| `Mute()`, `Unmute()`, `ToggleMute()` | method | as FR-23.12 |
| `Deafen()`, `Undeafen()`, `ToggleDeafen()` | method | |
| `StartTalking()`, `StopTalking()` | method | FR-23.26–23.31 |
| `ShowWindow()`, `HideWindow()`, `ToggleWindow()` | method | |
| `OpenUrl(s url)` | method | FR-23.24 |
| `Connected`, `Voice`, `Muted`, `Deafened`, `Talking`, `RemoteTalk` | read-only property, boolean | FR-23.23 |
| `TalkMode` | read-only property, text | `push_to_talk`, `voice_activation`, `continuous` |
| `org.freedesktop.DBus.Properties.PropertiesChanged` | signal (standard) | Sent when any property changes; `Talking` at most 10 times per second |

  There are no custom signals: the standard property-change signal is what every D-Bus tool and library already understands. Errors: `app.mumcord.client.RemoteControl1.Error.NotAllowed`, `.NotInVoice`, `.NotApplicable`, `.Busy`, matching exit codes 4, 5, 6 and 7. The interface is introspectable, so `busctl` and `gdbus` show it.

- **Also answer on Mumble's name `net.sourceforge.mumble.mumble`? Recommendation: no.** Reasons, simply: (1) many people keep the official Mumble installed next to Mumcord; two programs cannot hold one name, so scripts would control whichever started first — an invisible, confusing failure. (2) Mumble's interface contains calls that hand out exactly what this specification forbids (the current server address, the names of people talking); offering the name while refusing half its calls breaks scripts more subtly than not offering it. (3) Claiming another project's name is impolite and would need extra permissions in sandboxed packages. Existing scripts need a one-line change either way; the documentation has a small table "Mumble call → Mumcord call". The command line, by contrast, is name-compatible on purpose (`rpc togglemute`), because there the user types the program name anyway.

### 8.5 macOS: reaching the command line

The program lives inside the application bundle: `/Applications/Mumcord.app/Contents/MacOS/mumcord` (exact file name confirmed at build time). Running it with `rpc …` works directly because of the fast path (FR-23.13): no window, no Dock icon. The documentation gives the full path and the one optional line to create a short name (`ln -s … ~/.local/bin/mumcord`). `open -a Mumcord --args rpc mute` does **not** work — macOS does not pass arguments to an application that is already running — and the documentation says so. Mumcord for macOS is distributed outside the App Store and is not sandboxed, so the control socket needs no special permission.

### 8.6 Packages and sandboxes

| Package | Command line | D-Bus | Notes |
|---|---|---|---|
| deb, rpm, AUR | yes | yes | `mumcord` is on the `PATH` |
| AppImage | yes, but slow to start | yes | Not sandboxed. Each call of the AppImage file unpacks first; fine for mute, too slow for push-to-talk → use D-Bus (`busctl`, `gdbus`), which needs no AppImage start |
| FreeBSD package | yes | yes, when the desktop runs a session bus | |
| Windows installer / portable | yes (exit codes; `mumcord-rpc.exe` from phase C) | – | The portable version works the same; the pipe belongs to the user, not to the folder |
| macOS app | yes, via the path in the bundle | – | |
| Flatpak / Snap (not shipped) | would work as `flatpak run app.mumcord.client rpc …`, slow like the AppImage | would work: the bus name is below the application identifier, which a Flatpak may own by default | Recorded so the names chosen today do not block such a package later. There is no desktop "portal" for remote control; none is needed |

### 8.7 Wayland in practice

- Sway, Hyprland, river, niri and similar: shortcuts are configured in the compositor and can run a command on press and another on release. This is the main audience (the issue comment describes exactly this).
- KDE Plasma and GNOME on Wayland offer the GlobalShortcuts portal, so Mumcord's built-in keys already work there. Their own "custom shortcut" settings run a command on key press only, with no release event, so they suit `togglemute` but not push-to-talk. The documentation states this plainly instead of showing a KDE push-to-talk recipe that cannot work; if testing during the documentation work shows otherwise, the example is added.
- Key repeat: a held key may fire the "press" command repeatedly. That is harmless (FR-23.29: it restarts the limit); the examples still use the compositor's "no repeat" option where one exists, to avoid starting dozens of processes.

## 9. Non-functional requirements

- **Security and privacy**: section 4.1 in full. Off by default; two permissions; same user and local only, checked twice; no network; no private data in any answer or log; the microphone cannot stay open by a lost command.
- **Robustness**: no remote input can crash, block or slow Mumcord. A hanging client is cut off after one second. Failure to create the channel or to get the bus name is logged and shown as "not available"; everything else keeps working.
- **Performance**: FR-23.32. Handling a command costs well under a millisecond inside Mumcord; nothing touches the audio thread. With remote control off there is no cost at all.
- **Compatibility**: command names equal Mumble's `rpc` names. Exit codes, status fields and the D-Bus interface are a public promise from the release that ships them: fields are only added, never changed.
- **Platforms**: command line on Linux, Windows, macOS, FreeBSD; D-Bus on Linux and FreeBSD.
- **Accessibility and theming**: section 5.4.

## 10. Build, packaging & release

- No new third-party dependency is expected (`zbus` is present on Linux/FreeBSD; argument parsing for the handful of commands needs none, and `clap` is in the workspace, `Cargo.toml:273`, if preferred — provided the fast path stays fast).
- Windows, phase C: `mumcord-rpc.exe` is added to the installer and the portable zip, signed, and listed in `CODE_SIGNING.md`, the SBOM and the third-party notices process.
- Documentation: a new page `docs/remote-control.md` for people who write scripts, linked from the README feature table and from the settings card. Contents: what it is and the two switches; the command table and exit codes; status output and JSON; D-Bus names with `busctl`/`gdbus` one-liners and a "Mumble call → Mumcord call" table; push-to-talk on Sway (`bindsym --no-repeat … exec mumcord rpc starttalking` and `bindsym --release … exec mumcord rpc stoptalking`), Hyprland (`bind` and `bindr`), the same two with D-Bus calls for AppImage users, a KDE custom shortcut for `togglemute`, a button-box ("Stream Deck" style) script that toggles mute and sets the button picture from `status muted`, a "mute when the screen locks" script, the Windows and macOS paths, the safety limit, and a troubleshooting list keyed by exit code. Every example is run once before the page is merged.
- Changelog entry under "Added" in `[Unreleased]`; `SECURITY.md` gains one paragraph describing the trust boundary of remote control (same user, local, off by default).
- Ships in milestone 0.11.0 in three phases (section 14).

## 11. Acceptance criteria (verifiable in the running client)

Automatic checks run on Linux in the E2E container against the local test server (`testenv/`). They start the **built `mumcord` binary** as a second process with `rpc …` against a running instance — the container already gives each instance its own runtime folder and its own private session bus (`e2e/helpers/app.ts:240-250`), so nothing leaves the container. D-Bus checks use `gdbus`/`dbus-send` on that private bus, as existing specs do (`e2e/specs/camera/settings.e2e.ts:47`). The audio the test server receives is checked with the existing voice helpers (`e2e/helpers/voice-audio.ts`). For the safety limit, tests may shorten the limit through the environment variable `MUMCORD_REMOTE_TALK_LIMIT_MS`, which can only shorten, never extend, the configured value.

**Phase A — command line**

- **AC-23.1** Fresh profile: both switches are off. `mumcord rpc mute` exits with 3 and prints the "not running, or remote control is turned off" line; no control socket exists in the runtime folder; the user is not muted.
- **AC-23.2** Mumcord not running at all: `mumcord rpc mute` exits with 3 within 2 seconds and no Mumcord process or window is started.
- **AC-23.3** Main switch on, connected and in voice: `mumcord rpc mute` exits 0 and the window shows the user muted; a second client on the test server sees the user muted. `mumcord rpc deaf` likewise for deafen. Repeating `mute` exits 0 again.
- **AC-23.4** Main switch on, microphone switch off, user muted: `unmute`, `undeaf` and `starttalking` each exit 4 and the state does not change. `togglemute` exits 4 while muted; after unmuting in the window, `togglemute` exits 0 and mutes.
- **AC-23.5** Microphone switch on: `unmute` exits 0, the user is unmuted, and the notice "Microphone unmuted by a remote command" appears without taking focus. Five unmute/mute pairs within 10 seconds produce one notice, not five.
- **AC-23.6** Push-to-talk mode, microphone switch on: after `starttalking` the second client hears the test tone the first client sends and the "Remote" marker is visible; after `stoptalking` the audio stops and the marker is gone.
- **AC-23.7** Safety limit: with the limit shortened to 1.5 seconds, `starttalking` without `stoptalking` stops transmitting by itself after the limit, the notice "Remote push-to-talk was stopped after …" appears, and `status remote_talk` prints `false`. A second `starttalking` sent after 1 second keeps the audio going past the first limit.
- **AC-23.8** `starttalking` in voice-activation mode exits 6; `starttalking` without a voice server exits 5; `starttalking` while muted exits 0 and nothing is heard by the second client.
- **AC-23.9** While talking is held remotely, each of these ends it at once: muting in the window; turning the microphone switch off; turning the main switch off; leaving voice.
- **AC-23.10** `stoptalking` with the microphone switch off exits 0, also when nothing is held.
- **AC-23.11** Not connected, main and microphone switch on: `mute` then connect and join voice → the user arrives muted. With one connected read-only server, `mute` exits 0 and the user does **not** join voice.
- **AC-23.12** Two servers connected, voice on the second: `mute` mutes on the second server; the first is unaffected.
- **AC-23.13** `show`, `hide`, `togglewindow`: the main window becomes visible, hidden, and toggles; all exit 0.
- **AC-23.14** `mumcord rpc nonsense` exits 2 with the usage text; `mumcord rpc --help` exits 0 without a running Mumcord; `mumcord --version` prints the version.
- **AC-23.15** Turning the main switch off while Mumcord runs removes the control socket; turning it on creates it again; no restart needed.
- **AC-23.16** Channel safety: the control socket and its folder are accessible by the owner only (checked by their permissions). A connection from another user (a second user account inside the container) is refused and changes nothing.
- **AC-23.17** Hardening: sending 10 KiB of random bytes, an unfinished request that never completes, and 20 connections at once to the socket leaves Mumcord running, responsive and unchanged; a normal command afterwards exits 0.
- **AC-23.18** Rate limit: 500 `togglemute` requests sent within one second → some are answered "busy" (exit 7), Mumcord stays responsive, and the test server receives no more than 4 state changes per second from this client. A `mute` sent in the middle of the flood exits 0.
- **AC-23.19** The log after AC-23.3–AC-23.18 contains the command names and results and none of: the link used in AC-23.24, user names, channel names, the server address.
- **AC-23.20** `mumcord --hidden` on a system with a tray starts without a visible main window; started a second time while running, it exits and the window stays hidden.
- **AC-23.21** Settings card: both switches off by default; the indented rows are disabled while the main switch is off; the card is fully operable by keyboard, passes the automated accessibility check (`e2e/helpers/axe.ts`) and looks correct in light and dark theme. Dark and light screenshots are committed to `docs/images/screenshots/`.

**Phase B — D-Bus**

- **AC-23.22** Main switch off: the name `app.mumcord.client.RemoteControl` has no owner on the private bus. Main switch on: it has one, and introspection lists the methods of section 8.4.
- **AC-23.23** `Mute`, `Deafen`, `ToggleMute`, `StartTalking`/`StopTalking`, `ShowWindow`/`HideWindow` over D-Bus behave as in AC-23.3–AC-23.10 and AC-23.13, including the `NotAllowed` error with the microphone switch off and the safety limit.
- **AC-23.24** `OpenUrl` with a `mumble://` link to the saved local test server connects and shows the window; with `https://example.org` it returns an error and nothing opens. The same through `mumcord rpc open`.
- **AC-23.25** With the name already taken on the bus (a helper process claims it before Mumcord starts): Mumcord starts normally, the settings card shows "D-Bus: not available", and the command line works.

**Phase C — status and documentation**

- **AC-23.26** `mumcord rpc status` prints exactly the seven lines of FR-23.23 in order; the values follow mute, deafen, connecting, joining voice and remote talking as they are changed. `status muted` prints `true`/`false`. `status --json` is valid JSON with the same values and `"version": 1`.
- **AC-23.27** The output of `status`, of `status --json`, the D-Bus properties and every error text contain no user name, channel name, server name or address of the test setup (checked by searching the outputs for the known test names).
- **AC-23.28** D-Bus properties `Muted`, `Deafened`, `Talking`, `Voice`, `Connected`, `RemoteTalk`, `TalkMode` return the same values as `status`, and a `PropertiesChanged` signal is received when the user is muted in the window.
- **AC-23.29** Speed: in the container, 100 `starttalking`/`stoptalking` pairs over D-Bus and over the command line complete with a 95th-percentile round trip under 100 ms (a loose automatic guard); the real targets of FR-23.32 are measured by hand on a desktop machine and recorded in the pull request.
- **AC-23.30** `docs/remote-control.md` exists, is linked from the README and the settings card, and each of its Linux examples was run in the test setup (Sway example in a nested Sway session where possible, otherwise by executing the bound commands directly).
- **AC-23.31** With the app language set to German, `mumcord rpc status` and the error messages are still English, and the settings card and notices are German.

**Manual checklist (Windows, macOS, FreeBSD, real desktops)** — recorded in the pull request, added to the milestone's manual checklist:

- Windows installer and portable: `Mumcord.exe rpc togglemute` from a shortcut and from AutoHotkey toggles mute; `echo %ERRORLEVEL%` after `start /wait` shows the codes for off (3) and not allowed (4); no console window flashes; a second Windows user on the same machine cannot control the first user's Mumcord; phase C: `mumcord-rpc.exe status` prints in Command Prompt and PowerShell and the helper is signed.
- macOS: `/Applications/Mumcord.app/Contents/MacOS/mumcord rpc togglemute` works without a Dock icon appearing or the window coming to the front; works through the documented symlink; `status` prints in Terminal.
- FreeBSD: command line and D-Bus work in a desktop session with a session bus; without a session bus the card shows "D-Bus: not available" and the command line works.
- Sway and Hyprland on real hardware: push-to-talk through the documented bindings, by command line (installed package) and by D-Bus (AppImage); first syllable is not cut off; killing the compositor's binding helper while "talking" ends transmission at the safety limit.
- AppImage: command line works for `togglemute`; the measured start delay is noted in the documentation.
- Screen reader (Orca on Linux, Narrator or NVDA on Windows, VoiceOver on macOS): the card, the disabled reasons, the notices and the "Remote" marker are announced as specified.

## 12. Decision log

| Topic | Decision | Reason in one line |
|---|---|---|
| Default | Remote control off; nothing listens until the user turns it on | A feature that can act as the user must be chosen, not discovered |
| Opening the microphone | Second switch, also off by default; covers unmute, undeafen, start talking and toggles in that direction | "On" alone can only make you quieter |
| Who may send commands | Same user, same computer; enforced by the operating system and checked again by Mumcord | Two independent locks |
| Network | Never | Not needed for any use case in the issue; the biggest risk removed entirely |
| Transport for the command line | Own local request/answer channel, built like the FreeBSD single-instance socket | The existing hand-over cannot answer and is too slow for push-to-talk |
| Command word and names | `mumcord rpc` with Mumble's eight names, plus `show`, `hide`, `togglewindow`, `open`, `status` | Existing shortcuts work after changing one word; one vocabulary, no aliases |
| Mumcord not running | Fail with exit code 3, never start it | A mute or talk key must not launch an app |
| Not connected | Mute/deafen are remembered; start talking fails with 5 | Same as the buttons in the window |
| Several servers | Always the voice server; no server argument | Matches tray and hotkeys; keeps names out of the interface |
| Join a channel | Through `open <mumble://…>`, the existing link handling; the window always comes up | Already exists and is already visible; no second way to connect |
| Status | Own flags only, plain `key=value` by default, `--json` on request | Easy for shell, stable for programs, nothing about other people |
| Push-to-talk without "stop" | Automatic stop after 2 minutes (30 s – 10 min), restart by pressing again | A lost key-release must not leave the microphone open |
| Start talking in other talk modes | Refused (code 6) | No new way to open the microphone; no engine change |
| Hint | Notice for unmute/undeafen, "Remote" marker while talking is held, tray as today | The user always sees that it was not them |
| D-Bus name | `app.mumcord.client.RemoteControl`, interface `…RemoteControl1`, standard property-change signal | Own, conflict-free, sandbox-friendly name |
| Mumble's D-Bus name | Not offered | Clashes with an installed Mumble and would require handing out names and addresses |
| Windows output | Exit codes in phase A; console helper `mumcord-rpc.exe` with `status` in phase C | Attaching to the terminal looks broken; a helper is the only clean way to print |
| macOS | Run the program inside the bundle; documented path and optional symlink | Works today without an installer step |
| Language of output | English, never translated | Scripts must not break when the app language changes |
| Settings location | Own card "Remote control" below Hotkeys | Where people look for shortcut problems |
| Rate limit | 100 commands/s, 4 server changes/s, closing commands always pass | Protects Mumcord and the server without ever blocking "mute" |
| Unmute while deafened | Unmutes and undeafens, like the mute button and the official Mumble client | A command that reports success must change what the user sees and hears |
| Logging | Command name and result only | No personal data, no link contents |
| Start hidden | `--hidden`, same rules as start minimized at login | Named in the issue; lets scripts start Mumcord quietly themselves |

## 13. Open points & risks

Open questions. Each has a recommended default; building starts on the defaults and only changes if the answer differs.

- **Q1 — Is "off by default" right, although Mumble has it always on?** Default: **yes, off**. Alternative: main switch on by default with the microphone switch off — friendlier for mute keys, but then every installation listens for commands without the user knowing.
- **Q2 — Two switches or one?** Default: **two** (main + microphone). Alternative: one switch that allows everything; simpler, but loses "can only make you quieter".
- **Q3 — Default safety limit for remote push-to-talk.** Default: **2 minutes**, choices 30 s to 10 min, no "never". Alternative: 1 minute (safer, but cuts off long turns more often).
- **Q4 — `starttalking` outside push-to-talk mode.** Default: **refuse with code 6**. Alternative: force transmission in every mode, as the Mumble client does — needs an engine change and creates a new way to open the microphone.
- **Q5 — Desktop notification when the microphone is opened remotely while the window is hidden?** Default: **no**; the tray icon already changes, and a notification on every unmute key press would be noise. Alternative: one notification per 30 seconds.
- **Q6 — Windows console helper already in phase A?** Default: **no, phase C** (with `status`). Alternative: ship it from the start so errors are readable in a terminal on day one; costs the signing and packaging work earlier.
- **Q7 — A small separate command-line program on Linux/macOS too?** Default: **no**; the fast path in the main program is expected to meet 50 ms, and D-Bus covers the AppImage. Revisit only if the measurement in AC-23.29 fails.
- **Q8 — More status for button boxes (current channel name, server name)?** Default: **no**, own flags only. Alternative: a third permission "allow reading where I am" in a later version.
- **Q9 — More commands (do not disturb, leave voice, camera, switch channel by name)?** Default: **not in this feature**; the hotkey actions (`crates/store/src/settings.rs:656-673`) are the natural next candidates once the base has proven itself.
- **Q10 — Is `open` allowed with only the main switch?** Default: **yes**: the same link can already be handed to Mumcord by starting it with the link, and the window always comes to the front. Alternative: a third switch "allow connecting", which would protect nothing as long as link start exists.
- **Q11 — `--hidden` in this feature?** Default: **yes, phase A** (small, named in the issue). Alternative: separate ticket.

Risks and notes:

- **Joining through a link can put the user in voice with their last own mute choice** (`crates/engine/src/session/voice/server.rs:42-45`), so `open` can indirectly lead to an open microphone if the user was unmuted before. This is today's link behaviour, unchanged by this feature, and always accompanied by the window coming to the front. If this is felt to be too much, the fix belongs to link handling in general (Q10), not to remote control alone.
- **Same-user malware** is not stopped by any of this (section 3). The feature's promise is "no new way in for other users or machines, and no surprise for the user", not "protection against a compromised account".
- **Command-line speed** depends on how fast the operating system starts the program at all; the fast path removes Mumcord's own start cost but not the system's. If the 50 ms target fails on common machines, Q7's alternative applies. D-Bus is unaffected.
- **Windows named pipe permissions** are easy to get subtly wrong. AC coverage is manual there (second Windows user); the implementation should be reviewed specifically for this point.
- **The stale comment at `src-tauri/src/lib.rs:634-635`** says a second launch opens a second window on FreeBSD, while the lines above it already prevent that. Harmless, but worth correcting when this area is touched.
- **KDE/GNOME custom shortcuts and key release** (section 8.7) are stated from documentation knowledge, not from a test; the documentation task verifies it.
- **Mumble's exact D-Bus call list** for the "Mumble call → Mumcord call" table is taken from the Mumble source at documentation time; the table only promises equivalents for mute, deafen, talking, link opening and focus.
- **Wayland focus rules**: `show` may be turned into a "wants attention" hint by compositors that forbid windows to raise themselves. This is existing behaviour of the window function and not changed here.

## 14. Phasing & impact on the roadmap

Three phases, each shippable on its own and each ending with its acceptance criteria green:

| Phase | Contents | Acceptance |
|---|---|---|
| **A — Command line** | Security rules, control channel, settings card with both switches and the limit, `mute`/`unmute`/`togglemute`/`deaf`/`undeaf`/`toggledeaf`/`starttalking`/`stoptalking`/`show`/`hide`/`togglewindow`, exit codes, hint and marker, safety limit, `--hidden`, translations, short documentation stub | AC-23.1 – AC-23.21, manual Windows/macOS/FreeBSD basics |
| **B — D-Bus** | The D-Bus service with all methods, `open` / `OpenUrl`, "D-Bus: ready" status | AC-23.22 – AC-23.25 |
| **C — Status and documentation** | `status` (plain and JSON), D-Bus properties and change signal, `mumcord-rpc.exe` on Windows, the full `docs/remote-control.md` with tested examples, speed measurements | AC-23.26 – AC-23.31, full manual checklist |

Phase A alone already answers the request in the issue comment (`togglemute` bound to a compositor shortcut) and gives Sway and Hyprland users a working push-to-talk.

No impact on epics. Standalone feature in milestone 0.11.0, listed in the spec index of `specs/roadmap.md`. It closes one of the gaps found in the comparison with the official Mumble client.
