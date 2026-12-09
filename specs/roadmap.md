# Roadmap

Mumcord is built epic by epic. Every epic gets a specification in this folder
(`{nr}-{name}-specification.md`) plus brainstorming, task lists and implementation notes.
The canonical, always-current overview is the
[README roadmap table](../README.md#roadmap) and the
[Roadmap wiki](https://github.com/Mumcord/mumcord/wiki/Roadmap). This file is a local index
of the specs and what has shipped.

## Epics and status

| Epic | Specs | Status |
| --- | --- | --- |
| Epic 1 — Foundation | `01-foundation-*` | Released (0.1.0–0.3.1) |
| Epic 2 — Multi-server, themes, watch party, screen sharing | `02-multi-server-themes-*` | Released (0.4.0–0.4.3) |
| Epic 3 — Comfort and polish | `03-*` | Released (0.5.0) |
| Epic 3.1 — Plugin system | `06-plugin-system-*` | Released (0.6.0) |
| Epic 4.1 — File sharing, camera, screen-share upgrade, plugin platform 1.1 | `07-file-sharing-screenshare-*`, `08-camera-sharing-*`, `09-plugin-platform-1-1-*` | Released (0.7.0) |
| Epic 4 — Admin features | `10-admin-moderation-*` | Done (0.7.x → 0.8.0) |
| Activity log | `11-activity-log-*` | Released (0.7.2) |
| History sync v2 — fast link, paging beyond 7 days, search, changes list | `16-history-sync-v2-*` | Done (0.11.0) |
| Edit and delete your own chat messages | `21-edit-delete-messages-*` | Done (0.11.0) |
| Epic 5 — Android and iOS | `05-mobile-app-*` | Released (Mumcord Mobile 0.1.0 for Android and iOS); the next mobile version continues in Mumcord/mumcord-mobile with files, own camera picture, bots, Mumcord badge, link previews and server info |
| Epic 6 — Release and distribution (store listings) | — | In progress: signed installers, in-app updater, opt-in crash reports and Google Play done; open: App Store (in review), F-Droid, Flathub, Homebrew cask for macOS, Mac App Store, winget, public AUR |

## Spec index

- `01-foundation-specification.md` — language, UI framework, audio and network libraries,
  target platforms, packaging. With brainstorming, tasks, implementation notes and a scale report.
- `02-multi-server-themes-specification.md` — server management and theming. With brainstorming
  and tasks.
- `03-comfort-polish-specification.md` — hotkeys, tray, whisper, Do Not Disturb and similar
  polish. With brainstorming.
- `03-identity-manager-specification.md` — identities and certificates. With tasks.
- `03-server-dialog-specification.md` — the connect server dialog. With tasks.
- `03-163-watch-together-and-screen-share-*` — watch parties and screen sharing (implementation
  and tasks).
- `03-175-mumble-link-card-tasks.md` — the Mumble Link positional-audio card.
- `04-mumpeer-relay-specification.md` — the optional Mumpeer relay for direct connections.
  With brainstorming. Lives in its own repository; Mumcord works fully without it.
- `05-mobile-app-specification.md` — the Android and iOS apps: native Kotlin and Swift apps on
  the shared Rust engine, in the repository Mumcord/mumcord-mobile. With brainstorming, tasks and
  the implementation report (`05-mobile-app-implementation.md`).
- `06-plugin-system-specification.md` — the WebAssembly plugin host, SDK, packages and registry.
  With brainstorming and tasks.
- `07-file-sharing-screenshare-specification.md` — file sharing and the screen-share upgrade.
  With brainstorming.
- `08-camera-sharing-specification.md` — camera sharing. The background effects come from the
  standalone open-source crate `bgmatte` since 0.9.1 (issue #454); it lives in its own
  repository.
- `09-plugin-platform-1-1-specification.md` — plugin API 1.1.
- `10-admin-moderation-specification.md` — moderation and server administration. With
  brainstorming. Delivered incrementally: kick/ban and ban list (0.7.0), moving people,
  moderation, channel permissions and channel management (0.7.2), registered users (0.8.0).
- `11-activity-log-specification.md` — the activity feed and notifications. With brainstorming
  and tasks.
- `12-ssd-write-reduction-specification.md` — fewer disk writes (buffered logs, batched chat
  history, durability and cache switches). Plan in `docs/ssd-write-reduction.md`.
- `13-plugin-platform-1-2-specification.md` — plugin API 1.2: theme tokens and the UI kit for
  plugin web pages (0.8.0).
- `14-hwcodec-crate-specification.md` — the video encoders and decoders as the standalone
  open-source crate `hwcodec` (0.9.0). With brainstorming and tasks. Lives in its own repository.
- `17-channel-listening-specification.md` — listening to another channel's voice without
  joining it, a volume per listened channel and lowering listened channels while the own channel
  talks (0.11.0; issues #873 and #863). Built in three phases.
- `18-companion-update-notice-specification.md` — tells server admins when the optional companions
  Mumbot and Mumpeer on their server are outdated (issue #962, planned for 0.11.0). Mumcord only
  informs; it never updates a companion.
- `19-mumble-plugins-specification.md` — third-party Mumble plugins: native libraries for the
  official client's plugin interface, run in helper processes, installed only from a file after
  explicit consent; kept strictly apart from the sandboxed Mumcord plugins (issue #869, 0.11.0,
  built in phases A to C).
- `20-system-echo-reference-specification.md` — keeping other applications' sound (music, videos,
  games) out of the microphone: the echo canceller also gets the sound of the output device as
  its reference (issue #900, milestone 0.11.0). Linux with PipeWire and Windows; macOS 14.2 or
  newer after a feasibility check; opt-in.
- `22-text-to-speech-specification.md` — "Read aloud": reads new chat messages and selected events
  with the voices installed in the operating system, offline, off by default (issue #861,
  milestone 0.11.0, built in phases A to C). Supersedes the "no text-to-speech" decision of
  `01-foundation-specification.md` (FR-1.27, AC-1.24).
- `16-history-sync-v2-specification.md` — history sync v2 (0.11.0): chat history over the direct
  or relayed link, paging beyond 7 days, search on the holder, and the changes list for the later
  edit/delete feature. Needs matching work in mumbot and mumpeer.
- `23-remote-control-specification.md` — remote control from scripts: `mumcord rpc` on the command
  line (Mumble's command names) and a D-Bus interface on Linux and FreeBSD for mute, deafen,
  push-to-talk, the window and the own status (issue #865, milestone 0.11.0, built in phases A
  to C). Off by default, same user and same computer only, never over the network; opening the
  microphone needs a second switch.
- `21-edit-delete-messages-specification.md` — editing and deleting your own chat messages in
  channel and private chats (issue #971): hidden notices between Mumcord clients, the rule for
  whom a client believes, catching up through the changes list of spec 16, and the honest limit
  that the original Mumble client keeps the original. Built in phases A to C; needs matching work
  in mumbot (mumbot#91).
- `25-positional-audio-viewer-specification.md` — positional audio: a viewer that shows where the
  people you hear are around you (map, text list and your own raw game data), hotkeys to toggle
  positional audio and open the viewer, and the checklist for leaving Beta (issue #868, milestone
  0.11.0, built in phases A to C). Game plugins stay Beta until spec 19 phase D.
- `24-context-actions-specification.md` — server-defined actions in the person, channel and server
  menus (Mumble's context actions, issue #867, milestone 0.11.0): plain-text entries under a
  "Server actions" heading, a click sends only the action and its target. Built in phases A to C:
  a release of `mumble-client-protocol`, the menus, and E2E tests with Ice on the local test
  server.
- `26-call-recording-specification.md` — recording the call you are in, on your own computer
  (issue #860, milestone 0.11.0, built in phases A to C): one mixed file (default) or one file
  per person, Opus or WAV, never uploaded. Sets Mumble's `recording` flag so everyone sees a REC
  marker, shows that marker for others too, and shows a one-time consent notice.
- `27-emoji-reactions-specification.md` — emoji picker, `:` suggestions and message reactions
  (issue #991, milestone 0.12.0, built in phases A to C): one bundled emoji set (Noto Color Emoji
  as pictures) with CLDR names in every shipped language, reactions as hidden notices between
  Mumcord clients that never notify, and catching up through the changes list of spec 16. The
  original Mumble client sees nothing. Needs matching work in mumbot.
- `28-lower-other-apps-specification.md` — lowering other applications (music, games, browsers)
  while someone in the own voice channel talks, like Mumble's "attenuate other applications"
  (issue #866, milestone 0.12.0). Off by default; Linux (PipeWire/PulseAudio) and Windows,
  not available on macOS. Restores the volumes on talk end, quit and after a crash.
- `29-reporting-specification.md` — reporting a person or message to the Mumcord team (mobile
  issue Mumcord/mumcord-mobile#56 for iOS in Mumcord Mobile 0.2.0, desktop issue #1039 for
  milestone 0.13.0): the shared client rules, the wire contract of `POST /api/v1/abuse-reports`
  and the report service on crash.mumcord.app. Reports go only to the Mumcord team, never to the
  server's operator; the reporter's IP address is never stored and reports are deleted after 90
  days.

## Current state

Version 0.7.2 is released. `milestone/0.8.0` carries the remaining Epic 4 admin work; the
[Unreleased] section of `CHANGELOG.md` lists what has landed there so far. Features go to the
milestone branch during a milestone and to `main` as fixes and patch releases — see `CLAUDE.md`
under "Branches and releases".

Epic 5 (mobile apps), as of 2026-12-08: Mumcord Mobile 0.1.0 is released for Android and iOS
(Mumcord/mumcord-mobile release v0.1.0 with the signed APK). The Android app is in Google Play;
the iOS app is a public TestFlight beta, and its App Store version 0.1.0 is about to go into
Apple's review. The next mobile version continues in the mobile repository with files, your
own camera picture, bots, the Mumcord badge, link previews and server info (pull request
Mumcord/mumcord-mobile#47). Details: `05-mobile-app-implementation.md`.

Epic 6 (release and distribution), as of 2026-12-08: signed installers (macOS since 0.4.1,
Windows since 0.6.1), the in-app updater (0.5.0, moved into Epic 3), opt-in crash reports
(0.7.1) and Google Play for the phone app are done. Open: the App Store release of the phone
app (in Apple's review), F-Droid (#245), Flathub (#178), a Homebrew cask for macOS, the Mac
App Store, winget and the public AUR. The SmartScreen warning on Windows is no longer a goal,
as Mumcord has no influence on it.
