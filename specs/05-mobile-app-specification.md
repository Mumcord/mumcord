# Epic 5 – Android and iOS app · Specification

> Status: Final (brainstorming completed), amended by the decisions after review in section 12.1, by the scope decisions for the first version in section 12.2, by the decisions of 2026-12-07 in section 12.3, by the decisions of 2026-12-08 in section 12.4, by the decisions of 2026-12-09 in section 12.5 and by the decisions of 2027-01-02 in section 12.6 · As of: 2027-01-02
> Implementation report: `specs/05-mobile-app-implementation.md`
> Sources: `specs/roadmap.md` (Epic 5), `specs/05-mobile-app-brainstorming.md`, overview issue #228, mobile issues Mumcord/mumcord-mobile#30, #31 and #32 (scope decisions of 2026-12-06), mobile issues Mumcord/mumcord-mobile#44, #45 and #46 (decisions of 2026-12-07), mobile issues Mumcord/mumcord-mobile#56, #48, #49 and #58 (decisions of 2026-12-08), mobile issues Mumcord/mumcord-mobile#67, #78, #83, #84, #85, #86, #87 and #88 (decisions of 2027-01-02)
> Builds on: `specs/01-foundation-specification.md` (engine, voice, chat), `specs/02-multi-server-themes-specification.md` (themes), `specs/03-identity-manager-specification.md` (identities), `specs/03-comfort-polish-specification.md` (whisper, Do Not Disturb, blocking), `specs/04-mumpeer-relay-specification.md` (relay), `specs/07-file-sharing-screenshare-specification.md` and its 0.9.0 addendum (streams, file sharing), `specs/08-camera-sharing-specification.md` (camera), `specs/10-admin-moderation-specification.md` (moderation), `specs/11-activity-log-specification.md` (activity log), `specs/16-history-sync-v2-specification.md` (loading earlier messages, search), `specs/17-channel-listening-specification.md` (listening to a channel), `specs/21-edit-delete-messages-specification.md` (editing and deleting messages), `specs/22-text-to-speech-specification.md` (read aloud), `specs/24-context-actions-specification.md` (server actions, messages from the server), `specs/26-call-recording-specification.md` (only the marker that shows who records), `specs/27-emoji-reactions-specification.md` (reactions, emoji picker), `specs/29-reporting-specification.md` (reporting a person or message)

## 1. Goal & context

Mumcord comes to phones and tablets: an Android app and an iOS app that speak the Mumble protocol and work against unmodified standard Mumble servers, like the desktop client. People can join their server on the go, talk with the phone in the pocket, chat, watch what friends share and share their own camera. The apps have native interfaces in one shared Mumcord design and use the same Rust engine as the desktop client, so protocol behaviour, voice quality and security are identical. For now the apps are distributed as a signed APK on GitHub releases and through TestFlight; app stores are Epic 6, except the Google Play preparation for internal testing, which was pulled forward (decision D-14).

## 2. Scope

### 2.1 In scope (first mobile version)

- Android app (Android 12 and newer) and iOS app (iOS 17 and newer), phones and tablets, with a real two-column tablet layout.
- Server list with favourites and a searchable browser of public Mumble servers (FR-5.9); connecting with user name, server password and the certificate warnings; one server at a time.
- Channel tree with people; joining and switching channels; channel passwords.
- Voice: voice activity, on-screen push-to-talk and "Always on" (FR-5.120), mute, deafen, per-person volume and local mute, whisper and shout.
- Voice in the background and with a locked screen, shown to the system as a call; behaviour on incoming phone calls; audio output choice; headset button.
- Channel chat with links, link previews (FR-5.139 … FR-5.141, decision D-17), inline images and inline GIFs, GIF favourites, mentions, replies; private messages; local chat history; notifications while connected.
- Bots listed apart from people, and the Mumcord badge next to people who use Mumcord, as on the desktop (FR-5.137, FR-5.138, decisions D-15 and D-16).
- Watching screen shares and cameras of others; sharing the own camera, with the own picture visible while sharing (FR-5.77, decision D-11).
- File sharing in channels: receiving a file someone shared and saving or opening it; sharing a file from the phone, for example a video from the photo library (section 4.12, decision D-10).
- The desktop features released in desktop 0.10.0 … 0.12.0 that make sense on a phone: "Always on" talk mode, editing and deleting own messages, reactions, chat search and loading earlier messages, listening to a channel without joining it, server actions and messages from the server, and the smaller items listed in section 4.13 (decision D-12).
- Identities: create, import a `.p12` file, transfer from desktop by QR codes; one-time transfer of the server list by QR codes.
- Own comment and avatar; themes including custom themes and theme codes; dark and light; every UI language of the desktop client at v0.12.0, 37 in all (FR-5.82, decision D-13).
- Moderation basics: kick, ban, move people, server mute. Activity log.
- Opening `mumble://` links.
- Settings for the above, including mobile data and battery behaviour.
- Update notice and opt-in crash reports on Android and on iOS (FR-5.101 … FR-5.103, decision D-9).
- Reporting a person or a message to the Mumcord team, on iOS only (FR-5.142 … FR-5.144, decision D-28).
- Mumcord Mobile 0.2.0 (decisions D-29 … D-31): voice quality settings (FR-5.145 … FR-5.149), noise suppression levels (FR-5.150) and the optional content filter (FR-5.151, FR-5.152), on Android and iOS.
- Mumcord Mobile 0.3.0 (decisions D-33 … D-38): push-to-talk by volume key and headset button with transmit tone and time limit (section 4.19), sound packs and one list of events (section 4.20), quick settings tile, widget and lock screen controls on Android (section 4.21), read aloud (section 4.22), two voice view settings (section 4.23) and half duplex (section 4.24).
- Desktop work in the Mumcord repository: the "Send to your phone" dialog, and making the engine usable on phones.
- A new repository for the mobile apps with its own CI, signing, APK release and TestFlight upload.

### 2.2 Out of scope / later

- Later candidates: sharing the phone screen; watch together; several servers at once; camera background blur and effects; GIF search (not on desktop either, Spec 01 FR-1.52); CarPlay and Android Auto (Mumcord/mumcord-mobile#53, #54). Decided for Mumcord Mobile 0.4.0, details to be specified then (decision D-39): push-to-talk by volume key in the background, the floating talk button on Android, and Live Activity, widget and Control Center control on iOS. File sharing was a later candidate until decision D-10 and is now in scope (section 4.12).
- Desktop only: full admin tools (permissions editor, ban list, registered users, channel management), plugins, packet inspector.
- Desktop only, also from the desktop releases 0.10.0 … 0.12.0 (decision D-12): the in-game overlay, plugins (Mumcord plugins and Mumble plugins), positional audio, remote control from scripts, the tray, call recording (the phone only shows who is recording, FR-5.133) and lowering other apps while people talk. Read aloud was on this list until decision D-36. Importing own sound packs and replacing single sounds also stay desktop only (decision D-34).
- Not planned: data donation (Mumcord/mumcord-mobile#80) and connecting through Tor (decision D-40).
- Never on mobile: in-game overlay, positional audio for games, global hotkeys, tray icon, pop-out windows.
- App store releases (Google Play, App Store, F-Droid): Epic 6. Pulled forward by decision D-14: the Google Play app record and a signed app bundle for manual upload to Play's internal testing; the public store release and automated upload stay in Epic 6.
- Any server-side component, any push service, any online account or ongoing sync.
- Notifications while the app is not connected.

## 3. Roles & permissions

The server's ACLs decide; the app enforces nothing itself and only reflects what the server allows (Spec 01, Spec 10).

| Role | Join, talk, chat | Whisper / shout | Move people | Server mute | Kick | Ban |
|---|---|---|---|---|---|---|
| Guest / registered user | as the server allows | as the server allows | hidden | hidden | hidden | hidden |
| Channel admin | yes | yes | shown in channels where the Move permission is granted | shown where Mute/Deafen is granted | hidden unless granted | hidden unless granted |
| Server admin | yes | yes | shown | shown | shown | shown |

- Moderation entries are shown only when the server's permission answer allows the action (Spec 10 permission-aware UI). If the server later refuses, the app shows the server's "permission denied" message.
- Everything local (volume for me, mute for me, blocking, private message rules) needs no permission and never leaves the phone.

## 4. Functional requirements

### 4.1 Start, servers and connecting

- **FR-5.1** First start runs a short setup: create or bring an identity (FR-5.60 … FR-5.66), choose the talk mode (FR-5.20), then the server list. Permissions (microphone, notifications, local network, see FR-5.8) are requested at the moment they are first needed, with a one-sentence reason.
- **FR-5.2** The server list shows favourites with name, address and, where the server answers a ping, people online and latency. Actions: add, edit, remove, connect.
- **FR-5.3** A server entry holds name, address, port, user name, optional server password and the identity to use. The password is kept in the secure storage of the phone, never in the database.
- **FR-5.4** Connecting follows the desktop flow (Spec 01): TLS always on, server certificate checked against the system store, a clear prompt for an unknown certificate and a strong warning for a changed one.
- **FR-5.5** Exactly one server is connected at a time. Connecting to another server asks for confirmation and disconnects the current one.
- **FR-5.6** A `mumble://` link opened from another app adds nothing silently: the app shows the target (server, channel, user name) and connects after confirmation. If already connected elsewhere, FR-5.5 applies.
- **FR-5.7** Connection errors (unreachable, wrong password, name in use, rejected certificate, banned) are shown in plain words with a retry action. Note on "banned": a standard Mumble server tells a banned client nothing at connect time (an address ban drops the connection during the TLS handshake; a certificate ban lets the login succeed and then closes the connection silently). The app can therefore name a ban only when it happens while connected. At connect time it reports that the server closed the connection and gives up after ten short-lived logins (see section 13). A Mumble 1.6 server that takes no new connections at the moment is named as such (FR-5.131).
- **FR-5.8** Local network permission. The app declares the permission to reach the local network (Android `ACCESS_LOCAL_NETWORK`, required from Android 17 / API 37, the target; iOS: local network usage description). Without it the system drops connections to addresses on the directly connected local network (for example a Mumble server at home) silently; servers on the internet are unaffected. When the user connects to a server whose address is on the local network and the permission is missing, the app first explains in one sentence why it is needed and then triggers the system prompt. If the user denies it, the connection error says so and offers the way to the system settings. Applies to Android and iOS. Note on iOS: there is no API to ask for or read the local-network permission. The app explains before the first connect to a server on the own network; the system prompt comes from the connect itself; after a failed connect the app says that access "may be missing" unless the system reports a refusal.

- **FR-5.9** Public servers. The server list has a "Find more" section with "Browse public servers" (mockup `01-server-list`). It opens a searchable list of the public Mumble servers with name, address and country; the list can be filtered by name and country. For the visible entries a ping shows people online and latency. Adding an entry saves it to the server list; connecting then follows the normal flow (FR-5.3 … FR-5.5). The list comes from the official public Mumble server list that the desktop client and the engine already use. Nothing is contacted until the user opens the browser. If a refresh fails, the last list is kept and the failure is shown calmly. See section 9 for the privacy note.

### 4.2 Channels and people

- **FR-5.10** The Channels tab shows the channel tree with collapsible channels, member counts, lock icon for restricted channels, and the people in each channel with talking ring and state icons (muted, deafened, streaming, camera). The server's root channel is always shown as the first row of the tree. Streaming and camera flags of other people are only known for people in the own channel, by design of how the server sends them (see section 13).
- **FR-5.11** Tapping a channel joins it; a channel that needs a password asks for it (access tokens as on desktop, Spec 02 FR-2.78). The own channel is marked.
- **FR-5.12** Tapping a person opens the person sheet: volume for me, mute for me, send private message, whisper, and the moderation section (FR-5.90 … FR-5.93) when permitted. Long-press on a channel offers join, shout to this channel, and collapse.
- **FR-5.13** A search field filters channels and people by name.
- **FR-5.14** Things the app cannot show (watch together, plugin content) appear as a short, calm hint, for example "Jonas started a watch party · available in the desktop app". The hint is informative only. Shared files are no longer among them: the phone takes part in file sharing (section 4.12, decision D-10).

### 4.3 Voice

- **FR-5.20** Talk modes are voice activity, push-to-talk and "Always on" (FR-5.120, decision D-12). On first start a choice screen explains voice activity and push-to-talk; nothing is preselected silently and the choice can be changed in the voice view and in the settings, where all three modes are offered. Whether the first-start screen offers "Always on" too is open (section 13).
- **FR-5.21** Push-to-talk is a large on-screen hold button in the expanded voice view. It works only while the app is open on screen. A volume key (Android, FR-5.153) or a headset button (FR-5.154) can take its place. With a locked screen or in the background the microphone stays closed in push-to-talk mode unless the headset button opens it; listening continues.
- **FR-5.22** A slim voice bar is visible on every screen while connected: current channel, talk indicator, mute, deafen, leave. "Leave" in the voice bar and in the voice view disconnects at once, without a confirmation. Tapping it or swiping it up opens the full voice view with the people in the channel, who is talking, the audio output choice (once FR-5.34 is built, see the rule in section 5), large mute, deafen and leave buttons, the talk mode switch and the hold-to-talk button.
- **FR-5.23** Mute and deafen behave as on desktop; deafen implies mute.
- **FR-5.24** Whisper and shout use the standard VoiceTarget messages (Spec 03 FR-3.70). Choosing "Whisper to …" or "Shout to channel" shows a whisper bar naming the target with a hold-to-whisper button; closing the bar ends it. While holding, normal talking is paused.
- **FR-5.25** Processing follows Spec 01: noise suppression on by default at the level Standard (levels: FR-5.150), automatic gain on. Echo cancellation uses the voice processing of the phone system, because it is tuned to the device's microphone and speaker. Note: how well this works, real sound, Bluetooth routing and the microphone indicator are unverified until tested on real devices; nothing has run on a real phone yet (see section 13).
- **FR-5.26** Codec and bitrate rules follow Spec 01 (Opus). The own bitrate cap, Music quality, Low-latency mode and per-channel profiles: section 4.16 (decision D-29).

### 4.4 Background, calls and audio routing

- **FR-5.30** A voice session keeps running when the app is in the background or the screen is locked.
- **FR-5.31** A session is presented to the phone system as an ongoing call: on iOS through the system call integration, on Android as a self-managed call with a permanent call-style notification. The session is not written to the recent calls list.
- **FR-5.32** System controls: Android notification with Mute, Deafen and Leave; the iOS call screen with mute and end (iOS offers no deafen there). Tapping opens the app. Note on Android: the hang-up button of the call-style notification carries the system's label ("Hang up"), not "Leave"; the call's name in the phone system is fixed at session start while the notification follows the channel; the notification is shown even when notifications are refused.
- **FR-5.33** When a normal phone call is accepted, Mumcord mutes and deafens for its duration and restores the previous state when it ends. The user stays in the channel.
- **FR-5.34** Audio output: a connected wired or Bluetooth headset is used automatically. Without a headset, the first connection asks "Loudspeaker or earpiece?" and remembers the answer. The voice view offers switching between all available outputs at any time.
- **FR-5.35** A headset button press toggles the microphone, with a short sound as feedback. In push-to-talk mode it is the talk key instead, if the user turned that on (FR-5.154).
- **FR-5.36** Other audio interruptions (alarm, navigation prompt, another audio app) follow the system rules; Mumcord resumes playback afterwards without user action.
- **FR-5.37** If the system ends the app in the background, the next start says so and offers to reconnect.

### 4.5 Network and battery

- **FR-5.40** Switching between Wi-Fi and mobile data reconnects automatically and returns to the previous channel with the previous mute state (reconnect rules of Spec 01).
- **FR-5.41** Mobile data settings, three switches: "Start streams automatically" (default off: streams show a tap-to-watch tile on mobile data), "Load images and GIFs" (default on), "Reduced voice quality". The separate "Bitrate on mobile data" slider is deferred (FR-5.146, decision D-29); until it comes, "Reduced voice quality" stays.
- **FR-5.42** Optional setting, off by default: "Disconnect when I'm alone in a channel for 30 minutes". When the time is reached a notification says "Disconnecting in 1 minute" with a "Stay connected" action; without a tap the app disconnects and leaves a notification saying so.
- **FR-5.43** While connected without anyone talking and no stream, the app does no periodic work beyond the protocol keep-alive.

### 4.6 Chat, private messages and notifications

- **FR-5.50** The Chat tab shows the chat of the current channel: messages with avatar, name and time, links, inline images, inline GIFs, replies, mention highlighting and `@` autocomplete as on desktop (Spec 01, Spec 02). All server-supplied content is sanitised before display.
- **FR-5.51** Sending: text, images from the photo library or camera (same size rules as desktop), GIFs from the favourites sheet. Typed Markdown is converted when sending, by the same rules as the desktop client: the bridge ports the desktop rules. Known differences: no tables or task lists, and only bare `http(s)://` addresses become links. GIF favourites are local to the phone; there is no GIF search.
- **FR-5.52** The Messages tab lists private conversations with last message, time and unread count, and message requests (Spec 03 private message rules). Blocking a person works as on desktop.
- **FR-5.53** Chat history is stored on the phone only, with the same retention settings as desktop.
- **FR-5.54** Notifications exist only while connected: private messages and mentions raise a system notification when the chat in question is not open on screen; tapping opens that chat. After disconnecting there are none, and the settings say so.
- **FR-5.55** Notification text: sender and message are handed to the system, whose lock-screen privacy setting decides what is visible. An app switch "Show sender only" removes the text.
- **FR-5.56** Do Not Disturb: the app follows the phone's own Do Not Disturb and focus modes; there is no separate Mumcord switch on mobile. Badges still count. What this means for sounds and read aloud: FR-5.160.

### 4.7 Identities and transfer from desktop

- **FR-5.60** Identities are certificates stored only in the secure storage of the phone (Android Keystore-protected storage, iOS Keychain, this device only, never in backups). The database holds label, common name, fingerprint, date and default flag, as in Spec 03.
- **FR-5.61** Create a new identity on the phone (same certificate parameters as desktop).
- **FR-5.62** Import a `.p12` / `.pfx` file through the system file picker, with password entry; duplicates by fingerprint are refused (Spec 03 FR-3.6).
- **FR-5.63** Export a password-protected `.p12` file through the system share sheet (Spec 03 FR-3.8). Delete rules as in Spec 03 (the last identity cannot be deleted).
- **FR-5.64** QR transfer, desktop side ("Send to your phone", in identity settings): choose which identities and whether the server list is included; the desktop shows a repeating sequence of QR codes and an 8-digit code (shown as two groups of four). The data is compressed and encrypted with a key derived from the 8-digit code through a slow key derivation; the codes are valid while the dialog is open and at most 2 minutes, then a new set with a new code is needed.
- **FR-5.65** QR transfer, phone side: the scanner collects the codes in any order and shows progress ("Code 3 of 7"); after the last one the user types the 8-digit code. Wrong code: clear error, three attempts, then the scan must be repeated. On success the app lists what arrives and imports after confirmation.
- **FR-5.66** The server list in a transfer contains name, address, port and user name per server. Saved server passwords and channel access tokens are not transferred. Existing entries on the phone are kept; exact duplicates are skipped. This is a one-time import, not a sync.
- **FR-5.67** Nothing of a transfer touches a network; the desktop dialog warns to show the codes only to the own phone.
- **FR-5.68** Getting the app (decision D-32, issue #1037): the desktop shows where to get the phone app in two places. In the "Send to your phone" dialog, under the QR codes, the line "Don't have the app yet? Get Mumcord on your phone:" with the links "Google Play" and "App Store"; in Settings → About, directly under "What's new", the compact line "Get Mumcord on your phone:" with the same two links. The links are real links, reachable by keyboard and announced as opening in the browser; a click opens the system browser, the desktop itself loads nothing. "Google Play" leads to the app's Play Store page. "App Store" leads to the TestFlight invitation while the App Store release is in review, and to the App Store page once it is published; the target is one constant in the desktop code.

### 4.8 Streams and camera

- **FR-5.70** A screen share or camera of someone in the current channel appears as a live tile in the channel. On Wi-Fi it starts by itself; on mobile data per FR-5.41.
- **FR-5.71** Tapping a tile opens the stream full screen with stream volume, viewer count and close; rotating the phone gives landscape. Going back shrinks it to a floating mini window that stays above chat and channels and can be closed or expanded. The mini window can be dragged with one finger and snaps to the nearest corner when let go, clear of the system bars, the voice bar and the message field; it keeps that corner while the app runs, also for the next stream, a drag does not open the stream, and TalkBack and VoiceOver offer "Move to top left / top right / bottom left / bottom right" (mobile issue #60). On tablets the stream fills the right column.
- **FR-5.72** Stream sound (where the sharer sends it) plays mixed with voice and has its own volume.
- **FR-5.73** Streams use the same paths as desktop: directly between clients where possible, otherwise through the optional relay. Where neither path works, the tile says "Stream not reachable from this network". On a server without a relay, watching a stream or camera may use a direct connection, which shows the phone's IP address to the sharer. This is accepted as designed (decision D-3, section 12.1): the app explains it before the first direct connection, and Settings offer the desktop's "Direct connections" setting with the same hint.
- **FR-5.74** Sharing the own camera: a preview sheet first (never skipped), front and back camera switch, then "Start sharing". Limits as Spec 08, with a mobile cap of 540p30. No background blur or effects. As built, the camera is sent as landscape VP9 encoded in software at 640 × 360 (the fallback named in section 13); 540p30 needs the phone's hardware encoder, and the engine hook for it is deferred, as is a portrait camera picture (decision D-5).
- **FR-5.75** The camera pauses while the app is in the background and while the system interrupts it (for example during a phone call or when another app takes the camera), and resumes on return; viewers see a paused state in both cases (decision D-27). Voice is unaffected. The engine signal for the paused state landed in Mumcord/mumcord#913 (decision D-4).
- **FR-5.76** In the system picture-in-picture mode (leaving the app while watching) the stream continues in the system's small window where the platform allows it.
- **FR-5.77** Own camera picture while sharing (decision D-11). While the phone shares its camera, the user sees their own picture in the voice view, together with the "Camera on · N watching" bar and not only that bar. The picture is what the others see: the same frames that are sent, in the same crop and orientation, with the camera that is active after a switch. The front camera is shown mirrored, as in the preview sheet (FR-5.74). The tile carries the "Live" mark of the desktop's self-view (Spec 08 FR-8.17, FR-8.65) and shows the paused state while the camera is paused (FR-5.75), until frames flow again after the return to the app. It is drawn on the phone from the frames that already feed the preview sheet: nothing extra is sent or received and no server or protocol change is needed. Place (decision D-18): a small tile in the full voice view directly above the "Camera on · N watching" bar, on tablets in the same place of the left column. The picture is not shown in the slim voice bar and does not float above other tabs.

### 4.9 Profile and themes

- **FR-5.80** Edit the own comment and avatar (same size limits and sanitising as desktop).
- **FR-5.81** Appearance: System, Dark, Light. Theme gallery with the built-in themes, custom themes by pasting a theme code, sharing a theme code, and a theme per saved server that the user picks in the edit-server form (Spec 02 FR-2.14 … FR-2.17). There is no theme offered by the server; the per-server theme is always the user's own choice (decision D-1). Contrast rules of Spec 02 apply.
- **FR-5.82** The apps offer every UI language the desktop client has at v0.12.0, 37 in all (the folders of `ui/src/locales/` at tag `v0.12.0`), not only the 24 they started with (decision D-13). Added are Bosnian (`bs`), Hindi (`hi`), Icelandic (`is`), Japanese (`ja`), Korean (`ko`), Norwegian Bokmål (`nb`), Serbian (`sr`), Klingon (`tlh`), Turkish (`tr`), Ukrainian (`uk`), Simplified Chinese (`zh`), Traditional Chinese for Hong Kong (`zh-HK`) and Traditional Chinese for Taiwan (`zh-TW`). The app follows the phone language with a manual override. Which language a phone language leads to follows the desktop rules of v0.12.0 (`ui/src/i18n/language.ts`), for example for the Chinese variants and Norwegian; Klingon is never picked automatically and is chosen by hand. Scripts that the app's own fonts do not cover are drawn with the fonts of the phone system. Texts are taken from the desktop translation files; mobile-only texts are added there. Mobile-only texts that have no desktop translation exist in English and German and are shown in English in every other language until they are translated. Translating them for all languages is a task for the end of the first version; `i18n/mobile/en.json` in the mobile repository holds them ready for it (decision D-8).

### 4.10 Moderation basics and activity log

- **FR-5.90** Move a person to another channel (channel picker).
- **FR-5.91** Server mute and unmute a person.
- **FR-5.92** Kick with optional reason, after confirmation.
- **FR-5.93** Ban with optional reason and duration, after confirmation, with the fields of Spec 10. On Mumble 1.6 servers the ban sheet also asks what the ban covers (FR-5.132).
- **FR-5.94** The activity log (More tab) shows the feed of Spec 11 with filters; entries are kept by the retention rules of Spec 11.

### 4.11 Settings, updates and diagnostics

- **FR-5.100** Settings cover: voice (talk mode, noise suppression level per FR-5.150, bitrate and Music quality per FR-5.145, Low-latency mode per FR-5.147, talk keys, transmit tone and time limit per section 4.19, half duplex per FR-5.169, keep the screen on and the talk button per section 4.23, input level meter, default output, lowered level of listened channels per FR-5.127), mobile data (FR-5.41), battery (FR-5.42), notifications (FR-5.54, FR-5.55, sounds and events per section 4.20), chat (read aloud per section 4.22, link previews and the clean-up of their cache per FR-5.141, the content filter per FR-5.151, history retention, emoji skin tone per FR-5.123), direct connections (FR-5.73), appearance, language, identities, the update check (FR-5.101, FR-5.102), crash reports (FR-5.103), about (version, contained engine version, licences).
- **FR-5.101** Android: at most once a day the app checks the GitHub releases of the mobile repository for a newer version and shows "Version X is available"; the action opens the download of the signed APK in the browser. The check can be switched off. Android itself refuses an APK that is not signed with the same key.
- **FR-5.102** iOS: the update notice exists in the first version, like on Android (decision D-9; before, iOS had no notice and left updates to TestFlight alone). At most once a day the app checks the GitHub releases of the mobile repository for a newer version and shows "Version X is available". iOS cannot install an APK, so the notice only says that a newer version exists; its action opens the TestFlight page of the app, where TestFlight installs the update. The link to that page comes from the build configuration, not from the code; as long as no link is configured the notice has no action. The check can be switched off, with the same switch as on Android. The link target is the app's public TestFlight link, https://testflight.apple.com/join/nXS15tyr (decision D-23).
- **FR-5.103** Crash reports are opt-in, as on desktop, with the same privacy rules, on Android and on iOS: iOS gets them in the first version, like Android (decision D-9). Crashes in the Swift code are recorded like those in the Kotlin code, keeping only the exception types (decision D-4).

### 4.12 File sharing

Decision D-10 (mobile issue #31). The phone takes part in the file sharing of the desktop client. The rules are those of Spec 07 (sections 4.2 … 4.4) and are not repeated here; the requirements below say which of them apply and how the phone presents them.

- **FR-5.110** Rules. Spec 07 applies with the same messages, so phone and desktop share files with each other in both directions: channels only (FR-7.10), at most 2 GB per file (FR-7.12), one chat message per file with its checksum (FR-7.14), the lifetime of a share (FR-7.15), one transfer at a time with a queue (FR-7.17), requests from blocked people refused (FR-7.18), and the plain text line for clients without file sharing (FR-7.30). Folders cannot be shared from the phone (FR-7.13 is left out).
- **FR-5.111** Transport. The transport rules of the desktop apply unchanged (Spec 07 FR-7.9, FR-7.31 … FR-7.34, FR-7.75): a file travels between the two clients through the optional relay only, never over a direct connection and never through the Mumble server, and nothing is required on the server. File sharing on a server therefore needs an available relay that allows files (FR-7.9). The phone's "Direct connections" setting (FR-5.73, decision D-3) opens no direct path for files, and a file transfer never shows the phone's IP address to the other person. Where those rules offer no path, for example on a server without a relay, attaching a file and "Download" are disabled with the desktop's reasons in plain words (FR-7.9, FR-7.21).
- **FR-5.112** Receiving. A shared file appears in the channel chat as a file card with the contents and states of the desktop (FR-7.19, FR-7.20). A download starts only after a tap on "Download" and a confirmation sheet that shows name, size, sender and checksum (FR-7.22); this also holds on mobile data, where nothing of a file is loaded before that. There is no separate mobile data switch for files (decision D-21): on mobile data the confirmation sheet says "You are on mobile data" next to the size. Progress with "Cancel" (FR-7.28), the integrity check (FR-7.26), sanitised file names (FR-7.23) and the warning for risky file types (FR-7.24) are as on the desktop.
- **FR-5.113** Saving and opening. A finished and checked download offers "Open", which hands the file to the system's viewer or "open with" chooser, and "Save", which opens the system's save dialog or share sheet, so that a picture or video can also go to the photo library. These two replace the desktop's save folder and "Open folder" (FR-7.25, FR-7.29). The desktop's mark of the web (FR-7.27) has no counterpart on phones and is left out. A download goes to the app's own storage, where only Mumcord can read it, and stays there until the user puts it somewhere with "Save" (decision D-20); nothing is written to the system's Downloads folder by itself. The app's copy is removed together with its message by the history retention setting (FR-5.53); a copy the user saved elsewhere is not touched.
- **FR-5.114** Sharing from the phone. The attach action of the channel chat (FR-5.51) gains "File". It opens the system's file picker and the photo library picker, videos included; several files can be chosen. Each chosen file becomes a chip in the message field with the size check and the "Checking…" progress (FR-7.12, FR-7.14); on mobile data the attach step says "You are on mobile data" next to the size, with no separate switch (decision D-21); after sending, the own card shows the share with "Stop sharing", who downloaded it and the running transfer (FR-7.16). Phone pickers lend a file only for a short time, so the app keeps its own copy for as long as the share is active and deletes it when the share ends. A share ends by the desktop rules (FR-7.15), in particular when the user disconnects or the system ends the app; it keeps serving downloads while the session runs in the background (FR-5.30).

### 4.13 Desktop features of 0.10.0 … 0.12.0

Decision D-12. The desktop features below, released in desktop 0.10.0 … 0.12.0, are part of the first phone version. For each one the rules are the desktop's and are not repeated: the requirement names where they are written down, a desktop specification or, where none exists, the entry in the desktop `CHANGELOG.md` with its issue. The requirement itself only describes how the phone presents the feature. The features reach the apps with the engine pin (section 8); what stays desktop only is listed in section 2.2.

- **FR-5.120** "Always on" talk mode. Rules: desktop `CHANGELOG.md` 0.10.0, issue #862 (the microphone is sent all the time, like Mumble's "Continuous" mode; muting or deafening still stops sending). On the phone it is the third choice of the talk mode switch in the voice view and in the voice settings (FR-5.20). The "Hold to talk" button is not shown in this mode. In the background and with a locked screen the microphone keeps sending, as with voice activity (FR-5.30); the call notification and the system's microphone indicator are visible as in every session.
- **FR-5.121** Editing and deleting own messages. Rules: Spec 21 (what can be changed and for how long FR-21.1 … FR-21.10, changes while not connected FR-21.33 … FR-21.36, effects on the chat FR-21.37 … FR-21.46). On the phone the message actions of an own message (long-press on the message, with the visible alternative the touch rules of section 5 require) offer "Edit" and "Delete". "Edit" loads the text into the message field with "Save" and "Cancel"; the message then shows "(edited)". "Delete" asks once and leaves "Message deleted" in place of the message. Changes made by other people appear as on the desktop, in channel chats and private chats.
- **FR-5.122** Reactions. Rules: Spec 27 (what a person can do FR-27.23 … FR-27.29, trust, notices and limits FR-27.30 … FR-27.46, edited and deleted messages FR-27.47 … FR-27.51, private chats and history FR-27.52 … FR-27.57). On the phone the message actions of every message start with the quick row of six emoji and "More" (FR-27.24); "More" opens the emoji picker (FR-5.123). Reactions show as chips under the message; a tap on a chip adds or removes the own reaction (FR-27.25). A message that has reactions ends its row of chips with a "+" chip that opens the picker. A long-press on a chip, or "View reactions" in the message actions, opens a sheet that lists who reacted. Reactions never raise a notification.
- **FR-5.123** Emoji picker and skin tone. Rules: Spec 27 section 4.2 (FR-27.8 … FR-27.15, where they do not concern a keyboard or mouse); the skin tone is FR-27.11. On the phone the picker opens as a sheet with search, categories and recently used emoji. The skin tone is chosen in the picker and in the chat settings (FR-5.100); it is one choice for the whole app, applies to the quick row, the picker and the recently used emoji, stays on the phone and is never sent. Whether the phone also offers the picker and the `:` suggestions in the message field, and which emoji pictures it draws, is open (section 13).
- **FR-5.124** Chat search. Rules: Spec 16 FR-16.32 … FR-16.37 with the access rules and limits of FR-16.38 … FR-16.47. On the phone a magnifier in the header of a chat (channel chat and private chat) opens the search as a full screen, on tablets in the right column: a search field, the hits newest first with the words highlighted, and a tap on a hit opens the chat at that message. Typing at least 3 characters searches the messages on the phone at once. "Also search ‹bot›'s history" is a button of its own, because the words then leave the phone; its hits are labelled and shown with the messages around them inside the search, without entering the chat history (FR-16.37). Without a history bot, and in private chats, the screen says that only this device is searched.
- **FR-5.125** Loading earlier messages. Rules: Spec 16 FR-16.14 … FR-16.20; which connection carries a page follows FR-16.6 … FR-16.13 with the phone's "Direct connections" setting (FR-5.73). On the phone the top of a channel chat has the row "Load earlier messages". Each tap loads the next page, with the desktop's line that says whom it comes from and how many messages arrived, and at the end the desktop's line that says why nothing more comes, with "Try again" after a failure (FR-16.18). The scroll position stays where it was (FR-16.20). Pictures in loaded messages follow the mobile data switch "Load images and GIFs" (FR-5.41).
- **FR-5.126** Listening to a channel without joining it. Rules: Spec 17 (on and off FR-17.1 … FR-17.9, refusals FR-17.10 … FR-17.13, remembering FR-17.14 … FR-17.17, interaction with other features FR-17.28 … FR-17.34). On the phone the channel actions (FR-5.12) of every channel except the own one gain "Listen to channel", and "Stop listening" while listening. A listened channel shows an accent bar and an ear on its row in the channel tree, and the voice view names the channels being listened to, so that it is always clear where voices come from. A refusal by the server is shown as a short notice with the desktop's reason (FR-17.11, FR-17.12); where the permission is known to be missing or the server is too old, the entry is disabled with its reason (FR-17.10, FR-17.13). Listening continues in the background like the rest of the session (FR-5.30).
- **FR-5.127** Volume per listened channel. Rules: Spec 17 FR-17.18 … FR-17.27. On the phone a tap on the ear of a listened channel opens a sheet with the volume slider from 0 % ("Muted") to 150 %, the switch "Lower while my channel talks" and "Stop listening"; the ear shows the figure whenever it is not 100 %. How far listened channels drop while the own channel talks (FR-17.26) is one setting in the voice settings (FR-5.100).
- **FR-5.128** Server actions. Rules: Spec 24 FR-24.1 … FR-24.21 (menu entries that a script on the server adds). On the phone they appear under the small heading "Server actions" (FR-24.11), after the app's own entries and before the moderation section (FR-24.10): in the person sheet, in the channel actions and in the server menu at the top of the Channels tab, each with the entries that belong there (FR-24.9). A tap sends the action to the server and shows the short notice "Sent to server". Entries are plain text and disappear on disconnect; an open sheet follows changes without closing (FR-24.13).
- **FR-5.129** Messages from the server. Rules: Spec 24 FR-24.22 … FR-24.25. On the phone a message without a sender is shown with the sender name "Server" and the server icon, sanitised like every message. It is placed by FR-24.22, where "the conversation currently open" is the chat that is open on the phone for that server, otherwise the chat of the root channel. Unread badge and notifications follow the rules of the chat it was placed in (FR-5.54).
- **FR-5.130** Notice when someone else moves the user. Rules: the desktop's "moved by someone else" event of 0.11.0 (who moved the user and the channel they are in now; the case named in Spec 22 FR-22.13, issue #861). The desktop reads it aloud; the phone's read aloud covers messages only (FR-5.164), so the phone shows it: a short notice "‹name› moved you to ‹channel›" in the app. Own moves raise no notice. The voice bar and the call notification follow the new channel as for every channel change (FR-5.32). Whether a move also raises a system notification while the app is in the background is open (section 13).
- **FR-5.131** Server takes no new connections. Rules: desktop `CHANGELOG.md` 0.10.1, issue #955. When a Mumble 1.6 server refuses the login because it takes no new connections at the moment (for example while its database is read-only), the connection error of FR-5.7 says so in plain words in every language, with the retry action, instead of a generic refusal.
- **FR-5.132** Ban scope. Rules: Spec 10 FR-10.14a (issue #963). On a server that reports version 1.6.0 or newer the ban sheet (FR-5.93) has one three-way choice: "Certificate and IP address" (default), "IP address only", "Certificate only". With "Certificate only" the duration shows "Server default" with the desktop's note, and for a person without a certificate the choices that include the certificate are disabled, as FR-10.14a says. On older servers the sheet is unchanged.
- **FR-5.133** Showing who is recording. Rules: Spec 26 FR-26.39 and FR-26.40 (only the marker; recording a call stays desktop only, section 2.2). On the phone a person whose client reports that it records shows a red dot with the text "REC" on their row in the channel tree and on their tile in the voice view, with the screen-reader text "Recording". It works for Mumble users and Mumcord users alike.
- **FR-5.134** Server info additions. Rules: desktop `CHANGELOG.md` 0.10.1 (issue #959 for the relay version). Places (decision D-19): "Server info" is an entry of the server menu at the top of the Channels tab and shows the rows of the desktop's server info that make sense on a phone: name and address, version, certificate and the relay rows. "Connection info" is an entry of the person sheet (FR-5.12) and shows the desktop's connection figures for that person. In the connection info, a Mumble 1.6 server's packet loss and late packets over its recent time window are shown next to the figures since connecting; older servers do not send them and nothing changes there. In the server info, the relay rows gain "Mumpeer version": the version the optional relay reports, "—" when the relay reports none, and no row on a server without a relay.
- **FR-5.135** Access tokens per server. Rules: desktop `CHANGELOG.md` 0.10.0, issue #870. On the phone the edit-server form (FR-5.3) gains the section "Access tokens": add a token with an optional name, see the tokens listed masked, remove one. A token is never shown again, so changing one means removing it and adding the new one; a token already in the list is refused. Tokens are kept in the secure storage of the phone and their names in the database (section 7). They are sent on every connect and, when saved while connected to that server, at once. Remembered channel passwords (FR-5.11) are listed as their own group below. Tokens are not part of a QR transfer (FR-5.66).
- **FR-5.136** SRV-record addresses. Rules: desktop `CHANGELOG.md` 0.10.0, issue #859. A host name's SRV record (`_mumble._tcp.<domain>`) is honoured on the phone too: a server entered by its domain alone is reached at the host and port the record names, by the desktop's rules for the order of targets, the fallback to port 64738 and an explicitly entered port. This holds for saved servers, `mumble://` links without a port (FR-5.6), reconnects (FR-5.40) and the online status in the server list (FR-5.2). It needs no interface of its own. Open engine work: the engine fix in progress leaves the system's DNS lookup out of phone builds, so the SRV lookup does not run on phones until the engine can resolve SRV records there (section 13).

### 4.14 Bots, Mumcord badge and link previews

Decisions D-15, D-16 and D-17 (mobile issues #44, #45 and #46). As in section 4.13, the rules are the desktop's and are not repeated; each requirement names where they are written down and describes how the phone presents the feature.

- **FR-5.137** Bots. Rules: the desktop's, which no desktop specification writes down. They are the desktop `CHANGELOG.md` entries of 0.6.0 (bots introduce themselves), 0.7.0 (issues #458 and #459), 0.7.2 and 0.8.0, as built in the engine (`crates/engine/src/mumcord.rs`) and in the desktop interface (`ui/src/features/channels/mumcord.ts`, `BotsSection.tsx`, `BotBadge.tsx`). A person is a bot when the Mumcord hello of their client (Spec 01 FR-1.61) carries a bot description: the bot's name, its software and version (for example "Mumbot 0.6.0"), what it does (its modules, such as relay, music, chat history and webhooks) and whether it speaks. Someone whose hello has no bot description is a person; a malformed description is ignored. A bot that does not say whether it speaks counts as speaking when it plays music. The description comes from another client: the engine checks and limits it, and the app shows it as plain text only. On the phone:
  - The Channels tab has the section "Bots on this server (N)" below the channel tree. It is collapsed at first, and the phone remembers whether the user opened or closed it. It lists every bot on the server, those that do not speak first, then by name. Each row shows the avatar, the name, the "Bot" badge and one line with the bot's channel and what it does, for example "in Lobby · Relay · Chat history" (known modules in the desktop's order and wording, unknown ones after them as sent). A tap on a row opens the person sheet.
  - A bot that does not speak, such as the relay, appears only in that section: not in the channel tree, not in the voice view, not in the `@` suggestions (FR-5.50) or other lists for choosing people, and it is not counted in member counts or people online. A bot that speaks, such as a music bot, also stays in its channel in the channel tree and in the voice view, with the "Bot" badge.
  - The "Bot" badge is a small robot icon with the word "Bot" next to the name, with the screen-reader text "Bot". A bot carries it instead of the Mumcord badge (FR-5.138).
  - The person sheet of a bot shows the "Bot" badge next to the name and the line of what it does, and offers the same actions as for people, private messages included. Its connection info (FR-5.134) names the bot's software and version, for example "Mumbot 0.6.0", instead of the client version the bot sends to the server (issue #459).
  - Bots make no entries in the activity log (FR-5.94; desktop 0.7.2).
- **FR-5.138** Mumcord badge. Rules: Spec 01 FR-1.61 (people who use Mumcord are recognised by the Mumcord hello, which their client sends as plugin data between clients); the user's own entry carries the badge too, as on the desktop. On the phone the small Mumcord badge, the app icon in miniature as on the desktop, stands next to the name of every person who uses Mumcord: in the channel tree, on the person's tile in the voice view and in the person sheet, the user's own row and tile included. People on the original Mumble client or other clients never get it; bots carry the "Bot" badge instead (FR-5.137). A phone has no tooltip: the badge carries the screen-reader text "Uses Mumcord", read together with the name. The phone sends the same hello as the desktop when it connects and to people who join later, so desktop and phone users see the badge on phone users too. This needs nothing on the server.
- **FR-5.139** Link previews. Rules: Spec 01 FR-1.49 (with QA.34 and QA.42) and the section "Link previews, video cards and images from chat" of the desktop `PRIVACY.md`. A link in a message of the channel chat or a private chat gets a preview card below the message with title, description, image and "Open in browser"; a tap on the card opens the link in the phone's browser. The engine fetches the linked page's metadata itself, as on the desktop: no cookies and nothing about the user, the chat or the server are sent, nothing is fetched from private or local network addresses, the desktop's size and type limits apply, and what is fetched is sanitised before it is shown. Each card can be dismissed with "×"; this is remembered for that message.
- **FR-5.140** Video and music cards. Rules: Spec 01 FR-1.50. YouTube and Twitch links get a card with the title, a play button and "Open in browser"; Spotify links get the same kind of card with cover, title and artist. The player loads only after a tap on the play button; before that nothing of the player is loaded. "Open in browser" opens the link in the phone's browser.
- **FR-5.141** Switch, mobile data, cache and privacy note. Link previews are on by default and are switched off with "Show link previews and embeds" in the chat settings (FR-5.100), the same setting as on the desktop. With the switch off, links are shown plain and no preview or card fetches anything. On mobile data, previews follow the mobile data switch "Load images and GIFs" (FR-5.41), like images: with that switch off, nothing is fetched for a preview while on mobile data and the link is shown plain (decision D-25). The switch also covers images and GIFs loaded from web addresses in chat (Spec 01 FR-1.55), as on the desktop; the phone's first start does not offer it (decision D-26). Previews and their images are kept in memory and on the phone and deleted after the number of days set in the chat settings (default 7), with "Clear now", as on the desktop (FR-1.49). The privacy note of the phone apps (section 9 and the privacy policy for Mumcord Mobile) says that with link previews on, the phone itself fetches the linked page to read its title, description and preview image, so that the linked website sees the phone's IP address and the time of the request, and that with link previews off nothing is fetched.

### 4.15 Reporting a person or message (iOS)

Decision D-28 (mobile issue Mumcord/mumcord-mobile#56). The rules, the texts and the data format are those of Spec 29 (`specs/29-reporting-specification.md`), shared with the desktop (0.13.0) and the report service on crash.mumcord.app; they are not repeated here. Reporting is built in the iOS app only; Android is not planned for now.

- **FR-5.142** Entry points (Spec 29 FR-29.1). "Report" is an entry of the person sheet, which a tap or a long-press on a person opens (in the channel list and the voice view; the phones have no separate member list), and of the message menu (long-press or "more" on a message in a channel chat or a private chat). Not for the user's own entry or own messages. About → "Report abuse" as in FR-29.1.
- **FR-5.143** Report sheet and preview (Spec 29 FR-29.2 … FR-29.4, FR-29.8). Reason, optional comment, optional email, the note that the report goes to the Mumcord team and not to the server's operator, then a preview of exactly what is sent, in the pattern of the crash report sheet. Nothing leaves the phone before "Send report". Lengths are counted in Unicode code points, as Spec 29 section 5 defines.
- **FR-5.144** Sending and blocking (Spec 29 FR-29.5 … FR-29.7). "Send report" posts the report to crash.mumcord.app (address from the build configuration) and shows the short report number; the reported person is then blocked with the existing block (FR-5.52), with "Undo block". The reporter's identity is never sent; the app keeps no list of reports and queues nothing. The client limit of 5 reports in 10 minutes (FR-29.8a) and the case of an author who has left the server (FR-29.6) are Spec 29's.

### 4.16 Voice quality (0.2.0)

Decision D-29 (mobile issue Mumcord/mumcord-mobile#48). Rules: the desktop's, Spec 02 FR-2.64 (bitrate) and Spec 03 FR-3.53 … FR-3.64 (quick panel, Low-latency mode, per-channel profiles); they are not repeated. Mockups `21-voice-quality`, `21b-mobile-data-bitrate`, `23-channel-audio` and `24-voice-quality-panel` (issue #48).

- **FR-5.145** Settings → Voice: "Bitrate" slider from 16 kbit/s to the highest bitrate the server allows, far right "Max", default 96 kbit/s, applied live (FR-2.64), with the bitrate sent right now below it; "Music quality" switch ("Tunes the encoder for music. Push-to-talk works best."), independent of the slider.
- **FR-5.146** Deferred (product manager, 2026-12-08). Settings → Mobile data: "Bitrate on mobile data" slider, same range, default 40 kbit/s, hint "Used instead of the Voice bitrate while you are on mobile data. On Wi-Fi, the Voice bitrate applies." On mobile data the lower of this value and the otherwise applying cap (global or channel profile) is used, through the engine's runtime bitrate limit; the server's limits always win. Not built in 0.2.0: it needs a new engine setting for the bitrate on mobile data. Until then the switch "Reduced voice quality" (FR-5.41) stays and mockup `21b-mobile-data-bitrate` is not followed.
- **FR-5.147** "Low-latency mode" with the Beta badge, in Settings → Voice and the voice quality panel, as on the desktop (FR-3.56 … FR-3.60). Turning it on shows the desktop's trade-offs; on the phone speaker the app recommends headphones, and on mobile data it warns that the voice may glitch. The phone system's own echo cancellation stays on in low-latency mode (FR-5.25); there is no switch for it, and the echo cancellation switch of mockup `21-voice-quality` is not built (product manager, 2026-12-08).
- **FR-5.148** Voice quality panel: a tap on the connection quality chip of the voice view (the ping, e.g. "24 ms") opens a sheet "Voice quality" with ping, loss and server name, the bitrate slider with "Sending now", Music quality, Low-latency mode, the estimated bandwidth including headers against the server limit, and a link "Voice settings" (FR-3.54).
- **FR-5.149** Per-channel audio profile: "Audio for this channel…" in the channel menu opens a sheet with the presets Voice (everything follows the global settings), Music (Music quality on and a bitrate cap of 256 kbit/s, exactly as on the desktop; mockup `23-channel-audio` shows "Max", the desktop value wins, product manager 2026-12-08) and Jam (Low-latency mode on), Music quality, Low-latency mode and a bitrate cap, each with "Follow global setting", the note "Applies when you join this channel, only on this device. Other people are not affected.", "Remove profile" and "Save" (FR-3.62 … FR-3.64, badge on channels with a profile included).

### 4.17 Noise suppression levels (0.2.0)

Decision D-30 (mobile issue Mumcord/mumcord-mobile#49). Rules: Spec 03 FR-3.65 … FR-3.67. Mockup `22-noise-suppression`.

- **FR-5.150** Settings → Voice → "Noise suppression" opens a sheet with four levels, each with one line: Light ("Classic filter for steady noise. Lowest battery use."), Standard, default ("Removes most background noise."), Advanced (AI) with the Beta badge ("Removes more noise. Uses about three times the processor and more battery, adds 10 ms delay.") and Off ("Your microphone as it is. The phone's own echo cancellation stays on."). The level changes live while the microphone is on. The phone system's own voice processing stays on below every level (FR-5.25). It replaces the former on/off switch.

### 4.18 Content filter (0.2.0)

Decision D-31 (mobile issue Mumcord/mumcord-mobile#58; desktop: Mumcord/mumcord#1040). Apple Guideline 1.2 asks apps with user-generated content for a way to filter objectionable material; blocking and reporting (section 4.15) are the other two parts.

- **FR-5.151** Settings → Chat: "Hide offensive words", off by default. When on, matching words are masked as first letter plus asterisks (for example `f***`) in channel and private messages, link preview titles and descriptions, names and comments of people, the activity log and notifications. The original text stays stored unchanged; turning the filter off shows it again. What the user writes or edits is never masked.
- **FR-5.152** Word lists: a built-in list per app language (the list of the app's language plus English), and "Own words" (the name of the setting is kept) where the user adds and removes words. "Import standard list" on the own words page copies the built-in words the filter uses (the list of the app's language plus English) into the own words, so the user sees every word and can remove or add words: it first asks with the number of words it adds, skips words that are own words already (upper and lower case alike) and works offline, because the lists are part of the app; the bridge offers the list as a command. At most 1000 own words. The built-in lists are those of LDNOOBW ("List of Dirty, Naughty, Obscene, and Otherwise Bad Words", licence CC-BY-4.0). LDNOOBW has no list for Bulgarian, Bosnian, Greek, Estonian, Irish, Croatian, Icelandic, Lithuanian, Latvian, Maltese, Romanian, Slovak, Slovenian, Serbian and Ukrainian (bg, bs, el, et, ga, hr, is, lt, lv, mt, ro, sk, sl, sr, uk); in these languages English and the own words apply. Matching ignores upper and lower case and matches whole words. Everything runs on the phone; no text and no list leaves the device; it works with any Mumble server. The setting and the own words are stored by the mobile bridge on the phone; the desktop does not use them now. Sharing the lists, the matching rules and the setting with the desktop through the engine (Mumcord/mumcord#1040) is a possible later step, not planned now.

### 4.19 Talk keys, transmit tone and time limit (0.3.0)

Decision D-33 (mobile issue Mumcord/mumcord-mobile#67).

- **FR-5.153** Android: Settings → Voice → "Volume key as push-to-talk": Off (default), Volume up, Volume down. While connected in push-to-talk mode with the app open on screen, holding the key talks and releasing it stops, on every screen of the app. The chosen key then does not change the volume; the other one still does. In the other talk modes, without a session and outside the app both keys are ordinary volume keys. iOS does not report volume keys to apps, so the setting does not exist there.
- **FR-5.154** Settings → Voice → "Headset button as push-to-talk", off by default, also with the screen locked and in the background while the session runs. Android: hold to talk where the headset reports press and release, otherwise press once to talk and again to stop. iOS: always press once to talk and again to stop. Unplugging or disconnecting the headset closes the microphone. In the other talk modes the button keeps toggling the microphone (FR-5.35).
- **FR-5.155** "Transmit tone": a short tone when push-to-talk starts and another when it stops, for every way of talking by push-to-talk. Only the user hears it; it is never sent.
- **FR-5.156** "Push-to-talk time limit": push-to-talk ends by itself after the set time. Shortly before, a warning tone that only the user hears and a countdown on the talk button announce it. After the limit the user has to release and press again. The limit can be switched off. Default values: section 13.

### 4.20 Sounds and notifications (0.3.0)

Decision D-34 (mobile issue Mumcord/mumcord-mobile#78). Rules: the desktop's of 0.14.0, Spec 01 FR-1.27 and FR-1.27b; they are not repeated.

- **FR-5.157** Settings → Notifications → "Sounds": the built-in sources of the desktop (Lo-fi, Rich, Classic, Retro Arcade, Calm, Heeey) with a preview each, the fallback choice for packs that lack a sound, and the notification volume. No import, no own sounds. As on the desktop, previews are audible only during a voice session; without one they are disabled and the page says why.
- **FR-5.158** One list of events, each with Off, Notification, Sound or Both, and a sound preview. It holds the 17 desktop events that exist on the phone: new message, mention; someone joins or leaves your channel, someone connects to or leaves the server or moves channel; you join voice, switch channel, mute, deafen, disconnect; a screen share starts, ends; someone turns their camera on, off; you start, stop sharing your camera; you are kicked, you are banned. Own mute and deafen offer only Off and Sound. Left out: quitting, watch party, viewers of the own screen and plugins. One event never makes two sounds: when Mumcord plays its sound, the system notification is silent.
- **FR-5.159** Defaults and update. A fresh install starts with Lo-fi and the desktop's quieter defaults (#1144): the table of Spec 01 (FR-1.27), for the events of FR-5.158. Sound only: you join voice, switch channel, mute, deafen or disconnect; you start or stop sharing your camera; someone joins or leaves your channel; someone turns their camera on or off. Both: new message, mention, someone connects to or leaves the server or moves channel, a screen share starts or ends, you are kicked or banned. An installation updated from 0.2.0 keeps its sound theme and everything the user has set, by the desktop's migration rules.
- **FR-5.160** Do Not Disturb. While the phone's Do Not Disturb or a focus mode is on, message, mention and activity sounds are silent, as with the desktop's Do Not Disturb; the sounds of the own voice actions stay. Sounds play in the audio of the voice session, and not while deafened (Spec 01). Silent mode and iOS Focus: section 13.

### 4.21 Controls outside the app, Android (0.3.0)

Decision D-35 (mobile issue Mumcord/mumcord-mobile#83). Without a session every control only opens the app; none of them starts a session or opens the microphone without a tap of the user.

- **FR-5.161** Quick settings tile: shows the channel name and whether the microphone is muted; a tap mutes or unmutes, a long press opens the app.
- **FR-5.162** Home screen widget: channel name, mute / unmute and leave. It follows changes made in the app, in the notification and by the server.
- **FR-5.163** Lock screen: the call notification (FR-5.32) is used; its Mute and Leave work without unlocking. People's names on the lock screen follow the phone's setting for private content.

### 4.22 Read aloud (0.3.0)

Decision D-36 (mobile issue Mumcord/mumcord-mobile#85). Rules: Spec 22, as far as named here. It reverses "desktop only" of decision D-12.

- **FR-5.164** Settings → Chat → "Read aloud", off by default. Below it three separate switches, all on once read aloud is on: "Private messages", "Mentions" and "Channel chat" (the own channel). A message is read when one of its switches is on; the desktop's "Only messages that mention me" is not needed. What is never read follows FR-22.8 … FR-22.10. Events (joins, shares, server messages) are not read on the phone.
- **FR-5.165** Text, names, links as the word "link", images and files, shortening of long messages, queue and flood protection follow FR-22.16 … FR-22.23 and FR-22.30 … FR-22.37. The phone's installed voices are used, with voice, speed, volume and "Test" (FR-22.24 … FR-22.29), and the reason is shown when there is no voice (FR-22.47). With the content filter on, masked words are not spoken. While a message is read, a small bar offers "Skip" and "Stop all".
- **FR-5.166** Reading works in the background and with a locked screen while the session runs, on the session's audio output. What is read is never sent to others, also on the loudspeaker. Nothing is read while deafened, during a phone call or while Do Not Disturb is on (FR-22.39, FR-22.40). Text goes only to the phone's speech service and never into logs (FR-22.51 … FR-22.53); only voices that work offline are offered.

### 4.23 Voice view settings (0.3.0)

Decision D-37 (mobile issue Mumcord/mumcord-mobile#86).

- **FR-5.167** "Keep the screen on", off by default: the screen does not turn off while the full voice view is open during a session. Closing the view, leaving the app or ending the session returns to the phone's own timeout.
- **FR-5.168** "Talk button": the size of "Hold to talk", and "Hide the talk button". Hiding is offered only when a volume key or the headset button is set as talk key. The button comes back by itself while none of the set keys can be used, for example when the headset is not connected, so nobody is left without a way to talk.

### 4.24 Half duplex (0.3.0)

Decision D-38 (mobile issue Mumcord/mumcord-mobile#87).

- **FR-5.169** Settings → Voice → "Mute my microphone while others talk", off by default, with the hint "Helps against echo on the loudspeaker. You cannot interrupt others while it is on." While someone else talks, the microphone is not sent; it opens again shortly after they stop. The own mute state does not change and others see no mute. The voice view shows "Paused while others talk". Read aloud and notification sounds do not count as talking. Who counts and what applies to push-to-talk: section 13. Needs engine work (task E15).

## 5. UI & UX

Mockups (dark and light, one design for both platforms): attached to issue #228. Screens: server list, public server browser, channels, voice view, audio output, talk mode choice, person sheet, channel chat, GIF favourites, messages, activity log, stream full screen, stream mini window, camera share, lock screen, more, settings, identities, QR scan, themes, edit profile, tablet channels and chat, tablet stream, desktop "Send to your phone".

```mermaid
flowchart TD
    Start[First start] --> Ident[Identity: scan, import or create]
    Ident --> Talk[Talk mode choice]
    Talk --> Servers[Server list]
    Servers -->|connect| Channels
    subgraph Connected [Connected: bottom tabs + voice bar]
        Channels[Channels] --- Chat[Chat]
        Chat --- Messages[Messages]
        Messages --- More[More]
    end
    Channels --> Person[Person sheet]
    Channels --> Stream[Stream full screen] --> Mini[Floating mini window]
    More --> Activity & Identities & Themes & Settings & Profile[Edit profile]
    Connected -.->|tap voice bar| Voice[Full voice view] --> Output[Audio output sheet]
```

**Phone, connected**

```text
┌──────────────────────┐
│ Nordlicht        🔍 ⋯│
├──────────────────────┤
│ ▾ Lobby   3  you're here
│    Anna              │
│    Ben  (talking)    │
│ ▾ Gaming  2          │
│    Mira          🖥  │
│   ┌────────────────┐ │
│   │ LIVE  Mira's   │ │
│   │       screen   │ │
│   └────────────────┘ │
├──────────────────────┤
│ 🎙 Lobby   mic 🎧  ✕ │  voice bar (tap: full voice view)
├──────────────────────┤
│ Channels Chat Msgs More
└──────────────────────┘
```

**Full voice view**: collapse handle, channel name, people as tiles with talking ring, output chip ("Speaker ▾"), round buttons mute / deafen / leave, talk mode switch, large "Hold to talk" button in thumb reach.

**Tablet**: from a width of 600 dp / regular width, two columns. Left: navigation rail (Channels, Messages, More), channel tree with people, voice bar. Right: chat, or the stream with a chat strip below. Works in portrait and landscape.

```text
┌──┬──────────────┬───────────────────────────┐
│≡ │ Nordlicht    │ # Lobby                   │
│✉ ├──────────────┤ Anna: hi all              │
│⋯ │ ▾ Lobby   (3)│ Ben: hey                  │
│  │   Anna       │                           │
│  │   Ben        │                           │
│  │ ▸ Gaming  (2)│                           │
│  ├──────────────┤                           │
│  │🎙 Lobby 🎧 ✕ │ Message Lobby…         ➤  │
└──┴──────────────┴───────────────────────────┘
```

- **Touch rules**: every target at least 44 pt / 48 dp (so channel tree rows are 48 dp high on Android, not the mockup's 44 dp; decision D-7); no action only reachable by long-press or swipe (each has a visible alternative); destructive actions confirm, except "Leave", which disconnects at once (FR-5.22).
- **Mockups and missing functions**: an element of a mockup that has no function yet is left out until it works; there are no inactive controls. Examples: the search and settings icons on the server list, the audio output chip, stream tiles. They return with their features. The screens built without a mockup on Android were reviewed and approved as built on 2026-11-14; the iOS versions keep that look.
- **Screens of the scope decisions of 2026-12-06** (section 12.2) have no mockup yet: file cards and the download confirmation, the own camera picture, the message actions with the reaction row, the emoji picker, chat search, the volume sheet of a listened channel, the "Server actions" blocks, the access tokens in the edit-server form, and, from the decisions of 2026-12-07 (section 12.3), the section "Bots on this server", the "Bot" and Mumcord badges, the link preview and video cards, "Server info" and "Connection info". They follow the phone patterns of this section (sheets, long-press with a visible alternative, voice bar, More tab) and the desktop mockups of the specifications named in sections 4.12 and 4.13. The screens of Mumcord Mobile 0.3.0 (sections 4.19 … 4.24) have no mockup yet either. Where a mockup is wanted, it is attached to the mobile issue of the feature.
- **Platform-native pieces**: back gesture and back button, share sheet, file and photo pickers, permission dialogs, keyboards, system call screen, system picture-in-picture.
- **Empty states**: no servers yet (with "Add server" and "Scan from desktop app"), empty channel, no messages, no activity.
- **Errors**: connection errors (FR-5.7), local network permission denied (FR-5.8: says so and offers the way to system settings), microphone permission denied (explains how to allow it in system settings; listening still works), camera permission denied, stream not reachable (FR-5.73), transfer code wrong (FR-5.65), file sharing not available and failed downloads (FR-5.111, FR-5.112), server takes no new connections (FR-5.131).
- **Design**: the theme tokens and fonts of the desktop app (Instrument Sans, Bricolage Grotesque), dark and light, contrast AA. Safe areas respected. Text scales with the system font size up to 200 % without clipping.
- **Accessibility**: every control has a screen-reader label (TalkBack, VoiceOver); talking state is announced politely, not on every change; focus order follows the visual order; reduced-motion setting respected.

## 6. Audio & network

- **Send chain**: capture → system echo cancellation → noise suppression → automatic gain → voice activity or push-to-talk gate → half duplex, if on (FR-5.169) → Opus (Spec 01, with FR-5.25). **Receive chain**: unchanged from desktop (jitter buffer, mixing, per-person volume).
- **Audio session**: voice-chat mode on both platforms, so that system echo cancellation, Bluetooth hands-free profiles and call routing work. Output selection uses the system's communication device selection.
- **Latency target**: as desktop on Wi-Fi; Bluetooth headsets add their own delay, which the app cannot remove.
- **Connection flow**: unchanged from Spec 01 (TLS control channel, UDP voice with TCP fallback). Network change handling per FR-5.40.

```mermaid
sequenceDiagram
    participant U as User
    participant A as App (native UI)
    participant E as Engine (Rust)
    participant OS as Phone system
    participant S as Mumble server
    U->>A: Connect
    A->>E: connect(server, identity)
    E->>S: TLS + Version + Authenticate
    S-->>E: channels, users, ServerSync
    E-->>A: connected, state
    A->>OS: start call session (call integration, foreground service)
    OS-->>A: audio session active
    E-)S: voice (UDP, Opus)
    OS-->>A: phone call accepted
    A->>E: mute + deafen
    OS-->>A: phone call ended
    A->>E: restore previous state
    U->>A: Leave
    A->>E: disconnect
    A->>OS: end call session
```

- **Streams**: receive AV1 and VP9 as defined in Spec 07 and Spec 08. Decoding uses the phone's hardware decoder where it supports the codec, otherwise the software decoders of the engine. Camera sending uses VP9, hardware-encoded where the phone offers it, otherwise software at a reduced resolution; the codec negotiation of Spec 07 is unchanged.
- **Protocol compatibility**: same minimum server version and same protocol messages as desktop. No new messages. Streams, as on desktop, need a direct path or the optional relay; everything else works without any companion service.

## 7. Data & state model

Stored on the phone, in the engine's SQLite database and the secure storage, with the same schemas as desktop where the data is the same.

| Data | Where | Notes |
|---|---|---|
| Servers (name, address, port, user name, identity, favourite) | Database | As Spec 02 |
| Server passwords, channel passwords, access tokens per server (FR-5.135) | Secure storage | Never in the database, never transferred; only the names given to tokens and channel passwords are in the database |
| Identities (certificate and key) | Secure storage | This device only, excluded from backups |
| Identity metadata | Database | As Spec 03 |
| Chat history, private messages, message requests, blocks | Database | As Spec 01, Spec 03 |
| Message edits and deletions, reactions | Database | As Spec 21, Spec 27 |
| Listened channels with their volume and auto-lower choice | Database | As Spec 17 (FR-17.14 … FR-17.17, FR-17.23) |
| Downloaded files, the app's copies of files it shares | App storage | FR-5.113, FR-5.114; a download stays until the history retention removes its message (decision D-20); a copy of a shared file is deleted when the share ends |
| Link previews and their images | Memory and app storage | FR-5.141; deleted after the set number of days (default 7) or with "Clear now", as Spec 01 FR-1.49 |
| Whether "Bots on this server" is open | Settings | FR-5.137 |
| Activity log | Database | As Spec 11 |
| GIF favourites | Database | Local to the phone |
| Public server list | Database | Last successful list, kept when a refresh fails (FR-5.9) |
| Themes, custom themes | Database | As Spec 02 |
| Settings | Database | New mobile keys below |

New mobile settings:

| Field | Type | Default | Notes |
|---|---|---|---|
| `talk_mode` | voice_activity / push_to_talk / always_on | none | Set by the first-start choice; `always_on` per FR-5.120 |
| `default_output` | ask / speaker / earpiece | ask | Becomes speaker or earpiece after the first answer |
| `mobile_data_autoplay_streams` | bool | false | FR-5.41 |
| `mobile_data_load_media` | bool | true | FR-5.41 |
| `mobile_data_reduced_voice` | bool | false | FR-5.41 |
| `idle_disconnect` | bool | false | FR-5.42 |
| `notify_sender_only` | bool | false | FR-5.55 |
| `update_check` | bool | true | Android and iOS, FR-5.101, FR-5.102 |
| `ptt_volume_key` | off / up / down | off | Android only, FR-5.153 |
| `ptt_headset_button` | bool | false | FR-5.154 |
| `transmit_tone` | bool | false | FR-5.155, default open (section 13) |
| `ptt_time_limit` | off / duration | 2 minutes | FR-5.156, default open (section 13) |
| `keep_screen_on` | bool | false | FR-5.167 |
| `talk_button_size`, `talk_button_hidden` | choice, bool | normal, false | FR-5.168 |
| `half_duplex` | bool | false | FR-5.169 |
| Sounds and events | as desktop | as desktop | The engine's settings, FR-5.157 … FR-5.159 |
| Read aloud | as desktop, plus a switch for mentions | off | FR-5.164, FR-5.165 |

```mermaid
stateDiagram-v2
    [*] --> Disconnected
    Disconnected --> Connecting : connect
    Connecting --> Connected : ServerSync
    Connecting --> Disconnected : error
    Connected --> Reconnecting : network lost or changed
    Reconnecting --> Connected
    Reconnecting --> Disconnected : gave up
    Connected --> OnPhoneCall : phone call accepted
    OnPhoneCall --> Connected : phone call ended (state restored)
    Connected --> IdleWarning : alone 30 min (if enabled)
    IdleWarning --> Connected : "Stay connected" or someone joins
    IdleWarning --> Disconnected : 1 min without answer
    Connected --> Disconnected : leave / ended by system
```

## 8. Technology & architecture

- **Two repositories.** The mobile apps live in their own repository; the engine stays in the Mumcord repository and is pulled in as a library pinned to a release tag. Reason: clean separation, own CI and issues, and the desktop repository stays lean.
- **Native interfaces.** Android in Kotlin with Jetpack Compose, iOS in Swift with SwiftUI. Reason: decision of the product manager for the best native feel; accepted cost is that interface work is done once per platform. The React interface of desktop is not reused.
- **Shared Rust engine.** `protocol`, `engine`, `audio`, `codec`, `store`, `p2p` and the stream receive and send parts are the same code as on desktop. Reason: identical protocol behaviour, voice quality and security, and fixes land everywhere.
- **Bridge.** A small Rust crate in the mobile repository wraps the engine in a mobile-friendly interface (commands in, state and events out) and generates Kotlin and Swift bindings with UniFFI. Reason: one hand-written interface instead of two.
- **Engine preparation (Mumcord repository).** Desktop-only parts of the engine (screen capture, camera capture and effects, positional audio, desktop audio backends such as PipeWire) become optional Cargo features that desktop switches on, so desktop behaviour is unchanged. Secure storage and camera frames get interfaces the mobile bridge implements with the platform's own means.
- **Platform code.** Android: self-managed call and foreground service (phone call, microphone, camera types), audio routing, CameraX capture, MediaCodec, Keystore, notifications. iOS: call integration, audio session, AVFoundation capture, VideoToolbox, Keychain, notifications. Kept in thin, separately testable modules.
- **Audio thread rules** of the project apply unchanged: no allocation, locks, I/O or logging in the real-time path, also not in bridge callbacks.
- **Secrets.** Android keystore file and passwords, Apple distribution certificate, provisioning profile and App Store Connect API key exist only as CI secrets of the mobile repository. Nothing of that in the repository, in docs or in examples.

## 9. Non-functional requirements

- **Platforms**: Android 12+ (arm64; x86_64 for emulators only), iOS 17+ (arm64). Phones and tablets.
- **Battery**: one hour of voice in the background on Wi-Fi with the screen off uses at most 6 % of a typical 4,500 mAh battery (measured on the reference devices of the checklist). Idle rule FR-5.43.
- **Data**: voice at default quality stays below 40 MB per hour.
- **Start**: from tap to usable server list under 2 seconds on the reference devices.
- **Security**: TLS always on with certificate verification and change warnings; identities never leave secure storage unencrypted; transfer codes are encrypted and short-lived; all server content is sanitised before display.
- **Privacy**: no personal data, chat content or audio in logs; no tracking; the only outbound contact besides the user's server and the stream and file paths between clients is the optional update check to GitHub (Android and iOS, FR-5.101, FR-5.102), the public server browser (FR-5.9), link previews (FR-5.139 … FR-5.141) and, on iOS, a report the user sends to crash.mumcord.app (FR-5.144). Opening the server browser contacts the public list service, and pings contact the listed servers; nothing of this happens before the user opens the browser. With link previews on, the phone fetches the metadata of pages linked in chat from the linked website, which sees the phone's IP address; with them off nothing is fetched. The privacy policy for Mumcord Mobile says so (FR-5.141). Crash reports opt-in.
- **Accessibility**: section 5 rules; verified with TalkBack and VoiceOver.
- **Robustness**: the app survives being ended by the system (FR-5.37) without data loss.

## 10. Build, packaging & release

- **Repository**: new mobile repository in the Mumcord organisation, AGPL-3.0 like the client, with its own README, CHANGELOG, issue tracker and branch rules.
- **Versions**: own version numbers starting at 0.1.0, released whenever ready. Each release names the contained engine version in the release notes and on the About screen.
- **Android**: one signed universal APK (arm64) attached to the GitHub release of the mobile repository, with SHA-256 checksum, SBOM and third-party notices. Signing key only as CI secret; an offline backup is kept by the product manager, because losing the key forces every user to reinstall. The release APK is about 41 MB: unused app code is removed (R8) and the engine is optimised as a whole (link-time optimisation). The engine libraries stay uncompressed inside the APK, so Android can load them in place without unpacking a copy (recommendation; final call by the product manager pending, decision D-6).
- **iOS**: build on a macOS CI runner, upload to TestFlight. The iOS app shipped with v0.1.0 through TestFlight (decision D-22), and the public TestFlight link exists: https://testflight.apple.com/join/nXS15tyr. It is the link the iOS update notice opens (FR-5.102), kept as a value of the build configuration (decisions D-9, D-23).
- **CI on every pull request**: Rust tests of the bridge, Android unit and Compose tests, iOS unit and XCUITest tests, lint and format checks, and the emulator end-to-end run below.
- **Automated end-to-end tests**: the app runs in an Android emulator and an iOS simulator against the local Docker Mumble test server (Spec 01), with a second scripted client: connect, channels, chat, private messages, voice round trip with injected audio, moderation, transfer import with generated codes. Never against public servers; the public server browser is tested against a local fixture list, never the real list service.
- **Manual device checklist per release** (real phones, at least one current and one minimum-version device per platform): background and locked-screen voice, incoming phone call, Bluetooth and wired headset, headset button, talk keys with a wired and a Bluetooth headset (FR-5.153, FR-5.154), tile, widget and lock screen controls (section 4.21), sounds and read aloud with silent mode and Do Not Disturb, half duplex on the loudspeaker, output switching, network change, battery measurement, camera sharing, stream viewing on mobile data, notifications, TalkBack and VoiceOver.
- **One-time setup by the product manager**: App Store Connect app record and API key, TestFlight tester group, the TestFlight page link for the iOS update notice (FR-5.102), Android signing key backup, CI secrets.
- **Mumcord repository**: engine features and the "Send to your phone" dialog ship with normal desktop releases; the mobile repository pins the first release that contains them.

## 11. Acceptance criteria (verifiable in the running app)

Unless stated otherwise: local Docker Mumble test server, a desktop Mumcord as second client, checked on Android and iOS. The iOS pause of decision D-2 has ended: the iOS app shipped with v0.1.0 through TestFlight (decision D-22); which criteria are verified on each platform is tracked in the mobile repository's `docs/acceptance.md`. AC-5.58 … AC-5.60 were added by the decisions of 2026-12-07 (section 12.3). AC-5.39 … AC-5.57 were added by the scope decisions of 2026-12-06 (section 12.2); where they need a path between clients they use the local relay of the desktop tests.

1. **AC-5.1** Fresh install → setup shows identity step, then talk mode choice with nothing preselected, then the empty server list.
2. **AC-5.2** Add the test server → connect → unknown certificate prompt appears → accept → channel tree with the desktop user is shown.
3. **AC-5.3** Change the test server's certificate → reconnect → the strong "certificate changed" warning appears and nothing connects without consent.
4. **AC-5.4** Tap another channel → both clients show the phone user there. A password-protected channel asks for the password and joins with the right one.
5. **AC-5.5** Voice activity: speak into the phone → desktop hears it and shows the talking ring; desktop speaks → phone plays it and shows the ring.
6. **AC-5.6** Push-to-talk: nothing is sent until "Hold to talk" is held; releasing stops within 200 ms.
7. **AC-5.7** Mute, deafen and leave work from the voice bar on every tab and from the full voice view.
8. **AC-5.8** Lock the screen during voice activity → both directions keep working for at least 30 minutes. In push-to-talk mode the phone stays silent while locked, unless the headset button is set as talk key (AC-5.67), and still plays others.
9. **AC-5.9** While connected, the system shows the session as a call (Android call-style notification with Mute, Deafen, Leave; iOS call indicator); each control works; no entry appears in recent calls.
10. **AC-5.10** Accept a real phone call during a session → desktop sees the phone user muted and deafened; end the call → previous state is back and the user is still in the channel.
11. **AC-5.11** First connect without headset asks for loudspeaker or earpiece and remembers it. Connecting a Bluetooth headset moves audio there; the output sheet switches between all outputs.
12. **AC-5.12** In voice activity and "Always on" mode, pressing the headset button toggles the microphone with a feedback sound; desktop shows the mute state.
13. **AC-5.13** Switch the phone from Wi-Fi to mobile data → the app reconnects by itself into the same channel with the same mute state.
14. **AC-5.14** Person sheet: lowering the volume and "Mute for me" affect only the phone.
15. **AC-5.15** "Whisper to" a desktop user → only that user hears the phone while the whisper button is held; a third client in the channel hears nothing.
16. **AC-5.16** Channel chat: text, a link, an image and a GIF link sent from desktop appear correctly on the phone and the other way round; `@` mention of the phone user is highlighted.
17. **AC-5.17** A message containing script or markup from the server is shown harmlessly as sanitised content.
18. **AC-5.18** Private message from desktop while the phone shows another tab or is locked → system notification; tap opens the conversation. With "Show sender only" the text is absent. After disconnecting, a private message produces nothing.
19. **AC-5.19** Chat history is still there after restarting the app.
20. **AC-5.20** Desktop exports an identity as `.p12` → phone imports it with the password → the test server recognises the phone as the same registered user.
21. **AC-5.21** Desktop "Send to your phone" with one identity and the server list → phone scans all codes, enters the 8-digit code → identity and servers are present; server passwords are not. A wrong code is refused three times, then a rescan is required. After 2 minutes the codes are no longer accepted.
22. **AC-5.22** Desktop starts a screen share → a live tile appears on the phone; tap → full screen; rotate → landscape; back → floating mini window above the chat; chat still usable.
23. **AC-5.23** On mobile data with default settings the tile shows tap-to-watch and loads nothing before the tap; with "Start streams automatically" on, it starts.
24. **AC-5.24** Phone shares its camera after the preview sheet → desktop sees it; switching front and back works; sending the app to the background shows "paused" on desktop while voice continues.
25. **AC-5.25** Edit comment and avatar on the phone → desktop shows both.
26. **AC-5.26** Paste a theme code created on desktop → the phone shows the same colours in dark and light; appearance System follows the phone setting.
27. **AC-5.27** As server admin on the phone: move, server mute, kick and ban a desktop user → each takes effect. As a normal user the moderation section is absent.
28. **AC-5.28** The activity log lists join, leave, move and kick events of the session with working filters.
29. **AC-5.29** Opening a `mumble://` link to the test server shows the target and connects after confirmation.
30. **AC-5.30** With "Disconnect when alone" on (test duration shortened by a debug setting): alone in a channel → warning notification → "Stay connected" keeps the session; without a tap the app disconnects and says so.
31. **AC-5.31** Tablet: two columns in portrait and landscape; a stream fills the right column with the chat strip below.
32. **AC-5.32** A watch party started on desktop appears on the phone as a hint line only. A shared file is no longer a hint (decision D-10): see AC-5.41.
33. **AC-5.33** With system font size at 200 % and with TalkBack / VoiceOver, connect, join, mute and send a message are possible without clipped or unlabelled controls.
34. **AC-5.34** Android: installing a newer signed APK over the app keeps all data; with an older version installed and a newer release published, the update notice appears and opens the download.
35. **AC-5.35** A tagged release of the mobile repository produces the signed APK with checksum on the GitHub release and a build in TestFlight, without any secret in the repository.
36. **AC-5.36** Desktop regression: with the engine features in place, the desktop build and its end-to-end tests pass unchanged.
37. **AC-5.37** Local network permission: on a fresh install, connecting to the local test server by its local address first shows the one-sentence explanation, then the system prompt; allowing it connects. Denying it shows a clear error that names the missing permission and offers the way to the system settings.
38. **AC-5.38** Public servers: with a local fixture list instead of the real list service, "Browse public servers" shows the fixture entries with name, address and country; filtering by name and by country narrows the list; visible entries show people online and latency where the local test server is listed; adding an entry puts it in the server list and connecting works as in AC-5.2. Before the browser is opened nothing is requested; with the fixture made unreachable, a refresh keeps the last list.
39. **AC-5.39** iOS update notice (decision D-9): with an older version installed and a newer release published in the mobile repository, the notice "Version X is available" appears, at most once a day; its action opens the TestFlight page configured for the build, https://testflight.apple.com/join/nXS15tyr (decision D-23). With the check switched off nothing is requested and no notice appears.
40. **AC-5.40** Crash reports on Android and iOS (decision D-9): after a fresh install they are off, and a crash triggered by the debug action sends nothing. After switching them on in the settings, the next such crash arrives as a report at the local fixture that stands in for the report service, and the report contains no names, addresses, chat content or audio.
41. **AC-5.41** Receiving a file (decision D-10): desktop shares a file in the channel → the phone shows the file card → "Download" and the confirmation sheet with name, size, sender and checksum → progress → "Downloaded and checked". "Open" shows the file in a system viewer; "Save" puts it where the user chooses. Before the confirmation nothing of the file is loaded, also on mobile data, where the sheet says "You are on mobile data" next to the size. The downloaded file stays in the app's storage until it is saved, and is removed with its message when the history retention deletes the message (shortened by a debug setting, as in AC-5.30). On a server without an available relay that allows files (FR-5.111), "Download" is disabled with its reason.
42. **AC-5.42** Sharing a file from the phone (decision D-10): attach → "File" → a video from the photo library → send → the desktop shows the file card, downloads the file and reports that it matches the offer; the phone's own card names the desktop user as downloader. "Stop sharing" on the phone → the desktop's card says that the file is no longer available. A file larger than 2 GB is refused at once.
43. **AC-5.43** Own camera picture (decision D-11): while the phone shares its camera, the voice view shows the own picture as a small tile directly above the "Camera on · N watching" bar, on tablets in the same place of the left column; the slim voice bar shows no picture. It shows what the desktop receives, in the same crop and orientation, with the front camera mirrored on the phone; switching front and back changes the picture; after sending the app to the background and returning, the picture shows the paused state until the camera runs again.
44. **AC-5.44** "Always on": choose it in the voice view → without touching the phone the desktop hears it and shows the phone user as talking, also with the phone locked; mute stops it at once; the "Hold to talk" button is absent.
45. **AC-5.45** Edit and delete: the phone edits an own message → phone and desktop show the new text with "(edited)" within a second; the phone deletes an own message after the question → both show "Message deleted". A message edited or deleted on the desktop changes on the phone in the same way. Messages of other people offer neither action; after 24 hours (shortened by a debug setting, as in AC-5.30) "Edit" is no longer offered.
46. **AC-5.46** Reactions: the phone reacts to a desktop message from the quick row → both clients show the chip within a second; a tap on the chip removes the reaction again. A reaction from the desktop appears on the phone, and "View reactions" lists the desktop user. Changing the skin tone in the settings changes the quick row and the picker, and a reaction sent afterwards carries that tone on the desktop.
47. **AC-5.47** Search and earlier messages: typing three characters of a word from the stored chat lists the matching messages newest first with the word highlighted; a tap opens the chat at that message. The phone joins a channel in which the desktop user holds more history than one page (written by the test bot before the phone connected) → "Load earlier messages" at the top brings the next page with the line that names whom it came from, and at the end the line that says nothing more is available.
48. **AC-5.48** Listening: a third client talks in a channel the phone is not in → "Listen to channel" → the phone hears it while it stays in its own channel, the row shows the ear, and the third client does not hear the phone. In the ear's sheet 0 % silences that channel while the ear stays ("Muted"), 150 % makes it louder and the ear shows the figure; "Stop listening" ends it, and listening again restores the previous volume.
49. **AC-5.49** Server actions and messages: with the script fixture of the Spec 24 tests on the local test server, its entries appear under "Server actions" in the person sheet, the channel actions and the server menu; a tap shows "Sent to server", and the script's answer appears in the open chat with the sender "Server". Markup in an entry's text or in the answer is shown harmlessly. After disconnecting the entries are gone.
50. **AC-5.50** Moved by someone else: the desktop user, as admin, moves the phone user to another channel → the phone shows the notice that names the desktop user and the new channel, and the voice bar shows the new channel. Changing the channel on the phone itself shows no notice.
51. **AC-5.51** No new connections: against the Mumble 1.6 test server in the state used for the desktop check of issue #955, connecting shows the plain text that the server takes no new connections at the moment, with the retry action, in English and in German.
52. **AC-5.52** Ban scope: as server admin on the Mumble 1.6 test server the ban sheet offers the three choices; a ban with "IP address only" appears in the desktop's ban list without a certificate; for a guest without a certificate the choices that include the certificate are disabled. On the older test server the sheet has no such choice.
53. **AC-5.53** Recording marker: the desktop user starts a recording (or a second client sets its recording flag) → the phone shows the "REC" marker on that person's row and voice tile within a second, announced as "Recording" by the screen reader; it disappears within a second after the recording stops.
54. **AC-5.54** Server info additions: on the Mumble 1.6 test server a person's connection details show packet loss and late packets of the recent time window next to the figures since connecting; on the older test server only the latter. With the local relay reporting its version, the server info shows "Mumpeer version" with that version; with a relay that reports none it shows "—"; without a relay the row is absent. The server info opens from the server menu at the top of the Channels tab, the connection info from the person sheet (decision D-19).
55. **AC-5.55** Access tokens: on the local test server a channel can only be entered with the token of the group `#secret` (as Spec 02 AC-2.59) → add that token in the edit-server form → the phone joins the channel without a password question, also after a reconnect. The token is listed masked; adding it a second time is refused; after removing it and reconnecting, the channel asks for its password again. A QR transfer from the desktop brings no tokens.
56. **AC-5.56** SRV record: with a local DNS fixture that publishes `_mumble._tcp` for a test domain pointing at the local test server on a port other than 64738, adding the server by the domain alone connects, and the server list shows it online; without the record the phone connects on port 64738. Open until the engine work named in FR-5.136 has landed.
57. **AC-5.57** Languages (decision D-13): the language choice in the settings lists the 37 languages of desktop v0.12.0, among them the 13 added ones. Choosing Japanese, Serbian or Klingon shows the texts the app shares with the desktop in that language, for example the labels of mute, deafen and the settings; a mobile-only text that is not translated yet appears in English, never empty or as a key. With the phone set to Ukrainian and the app set to follow the phone language, the app starts in Ukrainian.
58. **AC-5.58** Bots (decision D-15): on the local test server with the relay bot of the desktop tests (a bot that does not speak, with the relay module) and a test bot that announces itself as a music bot, the Channels tab shows "Bots on this server (2)" below the channel tree, collapsed; opened, it lists the relay bot first, each row with the "Bot" badge and the line with its channel and what it does. The relay bot is absent from the channel tree, the voice view and the `@` suggestions and is not counted in the member count; the music bot stays in its channel with the "Bot" badge. A tap on a bot row opens the person sheet with the "Bot" badge, and its connection info names the bot's software and version. After closing the section and restarting the app it stays closed. The bots' joins and leaves make no activity log entries. A bot description with markup is shown as plain text, and a malformed one leaves the sender a person.
59. **AC-5.59** Mumcord badge (decision D-16): with a desktop Mumcord and a second, plain Mumble client in the phone's channel, the desktop user carries the Mumcord badge in the channel tree, on the voice view tile and in the person sheet, the plain Mumble client carries none, and the phone user's own row and tile carry it. The screen reader reads the desktop user's name with "Uses Mumcord". On the desktop, the phone user carries the Mumcord badge too.
60. **AC-5.60** Link previews (decision D-17): with local fixture pages instead of real websites, a link sent from the desktop shows a preview card with title, description and image on the phone, in the channel chat and in a private chat; a tap opens the phone's browser. A YouTube-style fixture link shows a card whose player loads nothing before the tap on play. "×" hides a card, and it stays hidden after restarting the app. A link to a private or local network address gets no preview. With "Show link previews and embeds" off, links are plain and the fixture receives no request. On mobile data with "Load images and GIFs" off, the fixture receives no request and the link is plain. "Clear now" empties the preview cache.
61. **AC-5.61** Reporting, iOS only (decision D-28): with a local fixture standing in for crash.mumcord.app, a message report from the message menu of a channel chat and a person report from a long-press in the channel list each show the preview with every field of Spec 29 section 5; after "Send report" the fixture receives exactly that payload, without the reporter's name or certificate, the phone shows the returned report number, and the person is blocked until "Undo block". A `429` from the fixture shows "Too many reports, try again later". Spec 29 AC-29.1 … AC-29.4 hold.
62. **AC-5.62** Voice quality (decision D-29): on the local test server, moving the bitrate slider to 32 kbit/s makes "Sending now" and the desktop's connection info for the phone user show at most 32 kbit/s; the "Bitrate on mobile data" part is deferred with FR-5.146. A channel profile "Music" applies Music quality and at most 256 kbit/s, and a channel profile "Jam" turns on Low-latency mode when joining that channel and the previous values return on leaving. The voice quality panel opens from the ping chip.
63. **AC-5.63** Noise suppression levels (decision D-30): each of the four levels can be chosen while the microphone is on, takes effect without reconnecting and is kept after a restart; Standard is the default after a fresh install. CPU and battery of Advanced (AI) are on the device checklist.
64. **AC-5.64** Content filter (decision D-31): after a fresh install the filter is off and a word of the built-in English list sent from the desktop shows unchanged; with the filter on it shows masked in the channel chat, a private chat, a person's name and comment; an own word added in the settings is masked as well; turning the filter off shows the original text; no network request is made by the filter.
65. **AC-5.65** Getting the app (FR-5.68): on the desktop, the "Send to your phone" dialog shows "Don't have the app yet?" with "Google Play" and "App Store" under the codes, and Settings → About shows "Get Mumcord on your phone:" with the same links under "What's new". Both links can be reached with Tab and opened with Enter; a screen reader announces them as links that open in the browser. "Google Play" opens the Play Store page of `app.mumcord.mobile` in the system browser, "App Store" the TestFlight invitation. The texts appear in every desktop language.
66. **AC-5.66** Volume key, Android (decision D-33): with "Volume up" set and push-to-talk mode on, holding the key on the Chat tab makes the desktop see and hear the phone user talking, and releasing it stops within 200 ms; the volume does not change, while volume down still changes it. After switching to voice activity, or with the app in the background, volume up changes the volume and sends nothing. iOS does not show the setting.
67. **AC-5.67** Headset button (decision D-33): with the setting on, push-to-talk mode and the screen locked, a wired headset's button talks while held on Android (press and press again where the headset reports no release) and by press and press again on iOS. Pulling the headset out while talking stops sending. With the setting off, the button toggles the microphone as in AC-5.12.
68. **AC-5.68** Transmit tone and time limit (decision D-33): with the tone on, the phone plays it at the start and end of push-to-talk and the desktop's recording of the phone user does not contain it. With the shortest limit set and the button held, the warning comes first, then sending stops by itself and starts again only after a new press; with the limit off, sending goes on past that time.
69. **AC-5.69** Sounds (decision D-34): a fresh install shows Lo-fi as the source and the 17 events with the defaults of FR-5.159; the desktop user joining the channel makes a sound and no notification. Changing that event to Off silences it; choosing Calm changes the sound. Both choices are still there after a restart. An installation updated from 0.2.0 keeps its theme and its choices.
70. **AC-5.70** Do Not Disturb (decisions D-34, D-36): with the phone's Do Not Disturb on, a private message from the desktop makes no sound and is not read aloud, and nothing is read later when it is turned off; voice continues, and muting still makes its sound.
71. **AC-5.71** Controls outside the app, Android (decision D-35): during a session the tile and the widget show the channel name; muting with either shows on the desktop, and the app, the tile, the widget and the notification agree within a second. "Leave" in the widget ends the session. Mute in the call notification works on the locked screen; with private content hidden, no person's name is readable there. Without a session, tile and widget only open the app and the microphone indicator stays off.
72. **AC-5.72** Read aloud (decision D-36): off after a fresh install. On, a private message, a mention and a channel message from the desktop are each spoken, and each stops being spoken when its switch is off (with the other switches that match it off too). A web address is spoken as "link", a 2,000-character message is cut with "and more". With the phone on the loudspeaker, the desktop hears nothing of it. Deafening stops the reading at once. No message text is in the logs.
73. **AC-5.73** Voice view settings (decision D-37): with "Keep the screen on" the screen stays on in the voice view past the phone's timeout and turns off normally on the Chat tab. The talk button changes its size; hiding it is not offered without a talk key, and with only the headset button set the hidden button comes back when the headset is unplugged.
74. **AC-5.74** Half duplex (decision D-38): with the setting on and voice activity, the phone user speaks while the desktop user talks → the desktop receives nothing from the phone and sees no mute; after the desktop user stops, the phone user is heard again within a second. With the setting off, both are heard at once.

## 12. Decision log

| Question | Decision | Note |
|---|---|---|
| Q1.1, Q1.4, Q1.7 | Feature set as section 2.1 | Assessment in chat; product manager added streams, camera, profile, themes, GIFs |
| Q1.2 | Android and iOS in this epic, Android leads | |
| Q1.3 | Phones and a real tablet layout | Differs from recommendation |
| Q1.5 | One server at a time | |
| Q1.6 | Talk mode asked on first start | Differs from recommendation |
| Q1.8 | Obsolete | Streams are in the first version |
| Q1.9 | Short hint for unsupported things | |
| Q1.10 | Background and lock-screen voice is a must | |
| Q1.11 | Notifications only while connected | No push server possible |
| Q1.12 | `.p12` import, create new, QR transfer | QR needs desktop work |
| Q1.13 | One-time server list import by QR | No sync |
| Q1.14 | Android in-app update notice opening the APK download | |
| Q1.15 | TestFlight internal first, public later | |
| Q1.16 | Apple Developer Program membership exists | |
| Q1.17 | Replaced by Q5.5 | |
| Q1.18 | Old child issues and mockups closed as superseded | |
| Q2.1 | Bottom tabs: Channels, Chat, Messages, More | |
| Q2.2 | Voice bar that expands to a full voice view | |
| Q2.3 | Tablet: two columns | |
| Q2.4 | Stream tile in channel, full screen, floating mini window | |
| Q3.1 | Phone call: mute and deafen, then restore | |
| Q3.2 | Session shown to the system as a call | Differs from recommendation |
| Q3.3 | Push-to-talk needs the unlocked app | Changed for the headset button by D-33 |
| Q3.4 | Output without headset: ask the first time | Differs from recommendation |
| Q3.5 | Headset button toggles the microphone | Optional talk key in push-to-talk mode since D-33 |
| Q3.6, Q5.2 | Three mobile data switches, careful defaults | |
| Q3.7, Q5.3 | Optional idle disconnect with warning notification | |
| Q3.8 | Notification text follows phone setting, plus "sender only" | |
| Q4.1 | Native interfaces (Kotlin, Swift) on the shared Rust engine | Differs from recommendation (Tauri 2 mobile) |
| Q4.2 | Android 12+, iOS 17+ | |
| Q4.3 | QR transfer entirely inside QR codes plus typed code | Differs from recommendation |
| Q4.4 | Emulators in CI plus manual device checklist | |
| Q5.1 | One Mumcord design on both platforms | |
| Q5.4 | Own repository; engine as a pinned library | |
| Q5.5 | Own mobile version numbers from 0.1.0 | |
| Q5.6 | Spec in the Mumcord repository; all issues of the epic in the mobile repository | Issue location changed by a later instruction in chat: engine and desktop tasks are issues there too, labelled accordingly |
| Transfer code length | 8 digits, shown as 4 + 4 (FR-5.64, FR-5.65) | Decided 2026-11-14 after the security estimate: 6 digits could be tried out in 5–10 hours on one desktop PC by someone who photographed the QR codes; the format accepts 6–10 digits |
| — | GIFs mean inline playback and favourites | No GIF search exists (Spec 01 FR-1.52) |
| — | System echo cancellation on phones | Technical decision by recommendation |
| — | Camera cap 540p30, no blur | Technical decision by recommendation |
| — | Server passwords are not part of a transfer | Safer default; see section 13 |
| — | Public server browsing is in the first mobile version (FR-5.9) | Decided 2026-11-14 by the product manager while reviewing the Android screens; "Find more" with "Browse public servers" on the server list (mockup `01-server-list`) |
| — | Typed Markdown in chat is converted when sending, by the desktop rules (FR-5.51) | Decided 2026-11-14; no tables or task lists, only bare `http(s)://` addresses become links |
| — | The server's root channel is always the first row of the channel tree (FR-5.10) | Confirmed as built, 2026-11-14 |
| — | "Leave" in the voice bar and voice view disconnects at once, without confirmation (FR-5.22) | Confirmed as built, 2026-11-14 |
| — | Mockup elements without a function yet are left out, no inactive controls (section 5) | Confirmed as built, 2026-11-14; e.g. search and settings icons on the server list, the audio output chip, stream tiles |
| — | Screens built without a mockup on Android are approved as built; iOS keeps that look | Reviewed by the product manager, 2026-11-14 |
| — | Local network permission is declared and requested with a one-sentence explanation before the system prompt (FR-5.8) | Found during implementation, 2026-11-14 |

### 12.1 Decisions after review (2026-11-15 … 2026-11-23)

Taken by the product manager while the Android app was finished. They change the requirements named in each row; the text there is already updated.

| ID | Decision | Changes |
|---|---|---|
| D-1 | There is no theme offered by the server. "Use server theme when offered" is removed; the only per-server theme is the one the user picks for that server in the edit-server form. | FR-5.81 |
| D-2 | iOS work is paused since 2026-11-15 until Android is finished. The remaining iOS scope is listed in the mobile repository's [`docs/ios-backlog.md`](https://github.com/Mumcord/mumcord-mobile/blob/main/docs/ios-backlog.md) (in pull request Mumcord/mumcord-mobile#29 until it is merged). TestFlight (task 10.3) waits with it. | FR-5.102, section 10, section 11, AC-5.35 |
| D-3 | On servers without a relay, watching a stream or camera may use a direct connection that shows the IP address to the other person. Accepted as designed; the phone gets the desktop's "Direct connections" setting with the same hint. | FR-5.73, FR-5.100 |
| D-4 | The engine follow-ups the apps need landed in Mumcord/mumcord#913: camera pause, choosing which camera tiles load and their path, phone camera availability, `UserRemoved` with actor, reason and ban flag, `comment_hash`, `set_own_avatar_bytes`, `reconnect_now`, crash recording of foreign (Kotlin and Swift) crashes that keeps only the exception types, identity import and export as bytes, a `WrongPassword` error, and the iOS `LocalNetworkBlocked` error. | FR-5.8, FR-5.40, FR-5.62, FR-5.63, FR-5.75, FR-5.80, FR-5.94, FR-5.103 |
| D-5 | Deferred, not in Epic 5 now: a Rust crate for themes, a portrait camera picture, the hook for a hardware video encoder, keeping the public server list across app starts, keeping the activity log across connections, SuperUser rights in subchannels, the control-channel round-trip time (task E3), and keeping a whisper target across a reconnect. The Deep Ocean theme misses the contrast rule (4.40 instead of 4.5) and needs a fix in the desktop theme. | FR-5.74, section 13 |
| D-6 | Release APK of about 41 MB (R8 and link-time optimisation). The engine libraries stay uncompressed in the APK; this is the recommendation, the final call is pending. | Section 10 |
| D-7 | Channel tree rows are 48 dp high instead of the mockup's 44 dp, to meet the touch target rule. | Section 5 |
| D-8 | Translations: German is complete. The other languages show mobile-only texts in English until the next desktop translation pass; `i18n/mobile/en.json` is prepared for it. | FR-5.82 |

### 12.2 Scope decisions for the first version (2026-12-06)

Taken by the product manager on 2026-12-06 for the first version of the phone apps. They add the requirements and criteria named in each row and change existing ones where a decision reverses an earlier rule; the text there is already updated. Presentation details that are real product questions are not decided here: they are listed in section 13 with a recommended default.

| ID | Decision | Changes |
|---|---|---|
| D-9 | iOS gets the update notice and the opt-in crash reports in the first version, like Android (mobile issue Mumcord/mumcord-mobile#30). iOS cannot install an APK: the notice says that a newer version exists and opens the TestFlight page, whose link comes from the build configuration. This reverses the earlier rule that iOS has no notice and leaves updates to TestFlight alone. The link target was open until decision D-23 set it. | FR-5.102 (rewritten), FR-5.103, FR-5.100, section 2.1, section 7 (`update_check`), section 9, section 10; new AC-5.39, AC-5.40 |
| D-10 | File sharing is in the first version (mobile issue Mumcord/mumcord-mobile#31): receive a file someone shared and save or open it; share a file from the phone, for example a video from the photo library. The transport rules are the desktop's (Spec 07 FR-7.9, FR-7.31): a file goes through the optional relay only, so file sharing needs a server with an available relay that allows files; nothing is required on the server. This reverses the earlier rules that a shared file is only a hint on the phone and that file sharing is a later candidate. | FR-5.14 and AC-5.32 (the file hint is removed), section 2.1, section 2.2, section 7, section 9; new section 4.12 with FR-5.110 … FR-5.114; new AC-5.41, AC-5.42 |
| D-11 | While the phone shares its camera, the user sees their own picture, which is what the others see, and not only the "Camera on · N watching" bar (mobile issue Mumcord/mumcord-mobile#32). | Section 2.1; new FR-5.77; new AC-5.43 |
| D-12 | The desktop features released in desktop 0.10.0 … 0.12.0 are part of the first phone version, each by the desktop's rules: "Always on" talk mode, editing and deleting own messages, reactions with the emoji picker's skin tone, chat search and "Load earlier messages", listening to a channel with a volume per channel, server actions and messages from the server, the notice when someone else moves the user, the plain error when a server takes no new connections, the ban scope, showing who is recording, the server info additions, access tokens per server, and SRV-record addresses (open engine work). Desktop only stay: overlay, plugins, positional audio, remote control, tray, read aloud (changed by D-36), call recording and lowering other apps. | FR-5.7, FR-5.20, FR-5.93, FR-5.100, section 2.1, section 2.2, section 7 (`talk_mode`, data table); new section 4.13 with FR-5.120 … FR-5.136; new AC-5.44 … AC-5.56 |
| D-13 | The phone apps offer every UI language the desktop has at v0.12.0, 37 in all, not only the 24 they have today. Added: `bs`, `hi`, `is`, `ja`, `ko`, `nb`, `sr`, `tlh` (Klingon), `tr`, `uk`, `zh`, `zh-HK`, `zh-TW` (desktop list: `ui/src/locales/` at tag `v0.12.0`). Mobile-only texts that have no desktop translation fall back to English until they are translated; translating them for all languages is a task for the end of the first version. This extends decision D-8. | FR-5.82 (rewritten), section 2.1; new AC-5.57 |
| D-14 | The Google Play preparation is pulled forward from Epic 6 (product manager, 2026-12-06): the Play Console app record exists, and the release workflow also builds an Android App Bundle (AAB), signed with the release key, for manual upload to Play's internal testing. Play App Signing uses the same release key, so the APKs from Google Play and from the GitHub release are signed by the same key. The public store release and automated upload stay in Epic 6. | Section 1, section 2.2 |

### 12.3 Decisions of 2026-12-07

Taken by the product manager on 2026-12-07. D-15 … D-17 add the desktop features of mobile issues #44, #45 and #46 to the phone apps; D-18 … D-21 settle open points of section 13 by adopting their recommended default; D-22 and D-23 record the state of the iOS app. The text of the requirements and criteria named in each row is already updated.

| ID | Decision | Changes |
|---|---|---|
| D-15 | Bots are listed on the phone as on the desktop (mobile issue Mumcord/mumcord-mobile#44): recognised by the bot description in their Mumcord hello, shown with a "Bot" badge instead of the Mumcord badge, all of them in the section "Bots on this server" below the channel tree, and those that do not speak only there. | Section 2.1, section 5, section 7; new section 4.14 with FR-5.137; new AC-5.58 |
| D-16 | People who use Mumcord carry the Mumcord badge on the phone too (mobile issue Mumcord/mumcord-mobile#45), by the desktop rule Spec 01 FR-1.61, the user's own entry included: in the channel tree, the voice view and the person sheet, with the screen-reader text "Uses Mumcord" in place of the desktop's tooltip. | Section 2.1, section 5; new FR-5.138; new AC-5.59 |
| D-17 | Link previews come to the phone (mobile issue Mumcord/mumcord-mobile#46) by the desktop rules Spec 01 FR-1.49 and FR-1.50: preview cards, YouTube, Twitch and Spotify cards whose player loads only after a tap, on by default and switchable, with the cache clean-up. The privacy note says that the phone fetches the linked page's metadata. Mobile data and the reach of the switch: D-25, D-26. | Section 2.1, section 5, section 7, section 9, FR-5.100; new FR-5.139 … FR-5.141; new AC-5.60 |
| D-18 | The own camera picture (D-11) is a small tile in the full voice view directly above the "Camera on · N watching" bar, on tablets in the same place of the left column; it is not in the slim voice bar and does not float above other tabs. Recommended default of section 13, adopted. | FR-5.77, AC-5.43; section 13 point removed |
| D-19 | "Server info" is an entry of the server menu at the top of the Channels tab, with the rows of the desktop's server info that make sense on a phone (name and address, version, certificate, the relay rows with "Mumpeer version"); "Connection info" is an entry of the person sheet with the desktop's figures, including the recent-window packet loss of Mumble 1.6 servers. Recommended default of section 13, adopted. | FR-5.134, AC-5.54; section 13 point removed |
| D-20 | A downloaded file stays in the app's own storage, where only Mumcord can read it, until the user puts it somewhere with "Save"; it is removed together with its message by the history retention setting (FR-5.53). Downloads are not written to the system's Downloads folder by themselves. Recommended default of section 13, adopted. | FR-5.113, section 7, AC-5.41; section 13 point removed |
| D-21 | File sharing gets no mobile data switch of its own; on mobile data the download confirmation and the attach step say "You are on mobile data" next to the size. Recommended default of section 13, adopted. | FR-5.112, FR-5.114, AC-5.41; section 13 point removed |
| D-22 | The iOS app shipped with Mumcord Mobile v0.1.0 through TestFlight. The pause of decision D-2 has ended. | Section 10, section 11, section 13, section 14 |
| D-23 | The iOS update notice (FR-5.102, decision D-9) opens the app's public TestFlight link, https://testflight.apple.com/join/nXS15tyr, set in the build configuration. | FR-5.102, section 10, AC-5.39, D-9; section 13 point removed |
| D-24 | Distribution of the iOS app through Apple (App Store and TestFlight) is agreed by the copyright holder of Mumcord Mobile, the product manager. The licences of all dependencies are listed in the third-party notices and SBOM that every release builds and attaches. | Section 13 point "Licence on iOS" removed |
| D-25 | On mobile data, link previews follow the mobile data switch "Load images and GIFs" (FR-5.41): with it off, nothing is fetched for a preview on mobile data and the link is shown plain. No switch of their own. Recommended default of section 13, adopted. | FR-5.141; section 13 point removed |
| D-26 | "Show link previews and embeds" also covers images and GIFs from web addresses in chat, as on the desktop (Spec 01 FR-1.55). The switch is only in the chat settings; the phone's first start stays as it is. Recommended default of section 13, adopted. | FR-5.141; section 13 point removed |
| D-27 | A system interruption of the shared camera (a phone call, another app taking the camera) counts as paused like the app in the background, so viewers see "paused" instead of a frozen picture. | FR-5.75 |

### 12.4 Decisions of 2026-12-08

Taken by the product manager on 2026-12-08. D-28 … D-31 make up Mumcord Mobile 0.2.0 together with the reactions (FR-5.122, FR-5.123, mobile issue #55). D-28 follows asked about "content reporting and blocking mechanisms" (Guideline 1.2, user-generated content) for Mumcord Mobile 0.1.0 on iOS. Blocking exists already (FR-5.52).

| ID | Decision | Changes |
|---|---|---|
| D-28 | Reporting comes to the iOS app first, because of App Review (mobile issue Mumcord/mumcord-mobile#56). A person (person menu and sheet) or a message (message menu, channel and private chat) is reported with reason, optional comment and optional email, after a preview of exactly what is sent; the report goes only to the Mumcord team through crash.mumcord.app (Mumcord/mumcord-www#80), never with the reporter's identity, and the person is blocked for the reporter. Rules and data format: Spec 29, shared with the desktop (0.13.0, Mumcord/mumcord#1039). Android is not planned for now. The privacy policy gets a "Reports" section (Mumcord/mumcord-www#81). | Section 2.1, section 9; new section 4.15 with FR-5.142 … FR-5.144; new AC-5.61; new Spec 29 |
| D-29 | Voice quality comes to the phone in 0.2.0 (mobile issue Mumcord/mumcord-mobile#48) by the desktop rules FR-2.64 and FR-3.53 … FR-3.64: bitrate slider and Music quality, Low-latency mode (Beta), the voice quality panel from the ping chip and per-channel audio profiles. Refined by the product manager after the mockups: the Music preset caps at 256 kbit/s as on the desktop, not "Max" as mockup `23-channel-audio` shows; low-latency mode keeps the phone system's echo cancellation on, without a switch; the "Bitrate on mobile data" slider is deferred, because it needs a new engine setting, and "Reduced voice quality" stays. | FR-5.26, FR-5.41, FR-5.100; new section 4.16 with FR-5.145 … FR-5.149; new AC-5.62 |
| D-30 | The phone offers the desktop's four noise suppression levels (mobile issue Mumcord/mumcord-mobile#49) on top of the phone system's own voice processing, Advanced (AI) with a battery note. | FR-5.25, FR-5.100; new section 4.17 with FR-5.150; new AC-5.63 |
| D-31 | An optional content filter, off by default, masks offensive words from built-in lists per language and the user's own words, on the device only (mobile issue Mumcord/mumcord-mobile#58, desktop Mumcord/mumcord#1040). Word lists from LDNOOBW (CC-BY-4.0); languages without a list use English and the own words. "Import standard list" copies the built-in words into the own words. The setting stays in the mobile bridge; the desktop does not use it now, and moving it into the engine (Mumcord/mumcord#1040) is only a possible later step. | FR-5.100; new section 4.18 with FR-5.151, FR-5.152; new AC-5.64 |

### 12.5 Decisions of 2026-12-09

| ID | Decision | Changes |
|---|---|---|
| D-32 | The desktop points people to the phone app (issue #1037, product manager, 2026-12-09): store links in the "Send to your phone" dialog, where the app is needed, and a compact line in About for discoverability (options 1 and 4 of the mockups). The links are plain styled buttons, not official store badges. Until the App Store release is approved, "App Store" opens the TestFlight invitation. | New FR-5.68, AC-5.58 |

### 12.6 Decisions of 2027-01-02

Taken by the product manager on 2027-01-02. D-33 … D-38 make up Mumcord Mobile 0.3.0 together with the items specified before (mobile issues Mumcord/mumcord-mobile#68 … #72 and the languages); D-39 and D-40 record what comes later or not at all.

| ID | Decision | Changes |
|---|---|---|
| D-33 | Push-to-talk also works with a volume key while the app is open (Android) and with the headset button (hold on Android where the key reports it, otherwise press and press again; on iOS always press and press again), with an optional transmit tone and a time limit with a warning (Mumcord/mumcord-mobile#67). This changes Q3.3 "Push-to-talk needs the unlocked app" for the headset button. | Section 2.2, FR-5.21, FR-5.35, FR-5.100, AC-5.8, AC-5.12; new section 4.19 with FR-5.153 … FR-5.156; new AC-5.66 … AC-5.68 |
| D-34 | Sounds and notifications follow desktop 0.14.0 (Mumcord/mumcord-mobile#78; desktop #1113, #1115, #1116, #1144): built-in sound packs, one list of events and quieter defaults. Importing packs is not part of it. | FR-5.56, FR-5.100; new section 4.20 with FR-5.157 … FR-5.160; new AC-5.69, AC-5.70 |
| D-35 | Android gets a quick settings tile, a home screen widget and a checked mute on the lock screen (Mumcord/mumcord-mobile#83). | New section 4.21 with FR-5.161 … FR-5.163; new AC-5.71 |
| D-36 | Messages can be read aloud with the phone's own voices, off by default, separately for private messages, mentions and channel chat (Mumcord/mumcord-mobile#85). Reverses D-12 for read aloud. | Section 2.2, FR-5.130; new section 4.22 with FR-5.164 … FR-5.166; new AC-5.70, AC-5.72 |
| D-37 | Two voice view settings: keep the screen on, and size or hiding of the talk button (Mumcord/mumcord-mobile#86). | New section 4.23 with FR-5.167, FR-5.168; new AC-5.73 |
| D-38 | Optional half duplex against echo on the loudspeaker, off by default (Mumcord/mumcord-mobile#87). | Section 6; new section 4.24 with FR-5.169; new AC-5.74 |
| D-39 | For Mumcord Mobile 0.4.0, to be specified then: push-to-talk by volume key in the background or with the phone locked, opt-in through Android's Accessibility permission (Mumcord/mumcord-mobile#67); a floating talk button over other apps on Android (Mumcord/mumcord-mobile#84); Live Activity, widget and Control Center control on iOS (Mumcord/mumcord-mobile#88). Google Play's rules for both Android permissions are checked first. | Section 2.2 |
| D-40 | Data donation (Mumcord/mumcord-mobile#80) and Tor are not planned. CarPlay and Android Auto (Mumcord/mumcord-mobile#53, #54) come later, without a version. | Section 2.2 |

## 13. Open points & risks

- **Size of the epic (high).** Native interfaces on two platforms, a tablet layout, call integration, stream viewing and camera sharing make this by far the largest epic so far. The work is cut so that a usable app exists early: voice and chat first, then streams and camera, then transfer and polish.
- **Video on phones (high).** Software decoding of AV1 may be too heavy on older phones, and few phones can hardware-encode VP9 or AV1. To verify early on the reference devices; fallback is lower resolution, and for sending a software VP9 encoder at 360p.
- **Streams and the relay.** On mobile networks a direct path between clients is rare, so streams will mostly need the optional relay. Voice, chat and everything else are unaffected.
- **Call integration.** A channel session is not a classic call. To verify early: no entry in recent calls, correct behaviour with real calls, and Bluetooth car systems. Apple restricts call integration in mainland China, relevant for Epic 6 only.
- **Engine audio on phones.** The audio library used by the engine supports both platforms, but routing, Bluetooth and interruptions are controlled by the system session. If this proves unreliable, capture and playback move into the platform code behind the same engine interface.
- **QR transfer security.** With everything inside the codes, protection rests on nobody else seeing the screen during the two minutes; an 8-digit code is short: someone who photographs all codes but not the number can try every number in roughly three to four weeks on one desktop PC, or within a day on rented machines. The slow key derivation, the short lifetime and the warning text reduce the risk but do not remove it.
- **Server passwords in a transfer.** Left out by default (FR-5.66). Owner: product manager, if a different rule is wanted.
- **CI cost.** macOS runners cost about ten times Linux minutes; iOS jobs run on pull requests that touch iOS or the bridge and on releases.
- **Local network ranges.** The exact address ranges that trigger the Android local network rule for networks behind a router are not verified yet; to check on a real phone and router before relying on the address test in FR-5.8.
- **Mockup row "Scan an invite code" (open, product manager).** The server list mockup `01-server-list` shows a second "Find more" row "Scan an invite code". No requirement in this specification matches it (FR-5.6 covers `mumble://` links only). Not built; the product manager decides whether it becomes a feature and what an invite code is.
- **Banned at connect time (found in implementation).** A standard Mumble server tells a banned client nothing when it connects (FR-5.7). The app cannot tell a ban from other failures there; it reports that the server closed the connection and stops retrying after ten short-lived logins.
- **Android call notification (found in implementation).** The hang-up button carries the system's label "Hang up", not "Leave"; the call's name in the phone system is fixed at session start while the notification follows the channel; the notification is shown even when notifications are refused (FR-5.32).
- **Local network permission on iOS (found in implementation).** No API exists to ask for or read it; the explanation comes before the first connect to a server on the own network and the system prompt from the connect itself. After a failed connect the app says access "may be missing" unless the system reports a refusal (FR-5.8).
- **Nothing tested on real phones yet (found in implementation).** Echo cancellation by the phone system, real sound, Bluetooth routing and the microphone indicator are unverified until tested on real devices (FR-5.25); they belong on the device checklist.
- **Streams and camera flags of others.** The server only sends them for people in the own channel, so state icons for streams and cameras show only there (FR-5.10, FR-5.70).
- **Android emulator.** The simulated modem occasionally loses an answered call; the end-to-end test repeats the call once.
- **Two-step changes.** An engine change needed by mobile lands in the Mumcord repository first and reaches the apps with the next pin update.
- **Direct connections reveal the IP address (accepted, D-3).** Without a relay on the server, watching a stream or camera can use a direct connection between the two clients, which shows each side's IP address to the other. The app asks first and offers the "Direct connections" setting.
- **Deep Ocean contrast (found in implementation, D-5).** The built-in theme Deep Ocean reaches a contrast of 4.40 where the rule asks for 4.5. The fix belongs in the desktop theme, from which the apps take their colours. Owner: desktop.
- **iOS shipped (D-2 ended, D-22).** The iOS app, paused since 2026-11-15, shipped with v0.1.0 through TestFlight. Each round of iOS changes still takes 20–40 minutes of macOS CI plus queue time.
- **SRV lookup on phones (open engine work, D-12).** The engine fix in progress leaves the system's DNS lookup out of phone builds, so a host name's SRV record is not looked up on phones yet (FR-5.136, AC-5.56). The engine needs a way to resolve SRV records on Android and iOS; until then the phone connects to the entered address on port 64738 or on the entered port. Owner: engine, in the Mumcord repository (task E14).
- **Files on phone networks (D-10).** File transfers follow the desktop's transport rules (FR-5.111): a file always goes through the optional relay and never over a direct connection, so file sharing is not available on a server without a relay that allows files, and the phone adds no path of its own. The app's own copy of a file it shares (FR-5.114) can take up to 2 GB of the phone's storage while the share is active.
- **"Always on" on the first-start screen (open, product manager, D-12).** The first-start choice explains voice activity and push-to-talk (FR-5.20, mockup "talk mode choice"). Recommended default: keep the two choices there and offer "Always on" only in the voice view and in the settings, because a phone in the pocket that sends all the time is rarely what a new user wants and costs more battery and mobile data.
- **Emoji beyond reactions (open, product manager, D-12).** Decision D-12 names reactions and the picker's skin tone. Not settled for the phone: the picker button and the `:` suggestions in the message field (Spec 27 FR-27.16 … FR-27.19), and drawing emoji with the bundled emoji set of the desktop instead of the phone's own emoji (Spec 27 FR-27.1 … FR-27.7, FR-27.20 … FR-27.22). Recommended default: leave both out, because the phone keyboard brings its own emoji and the phone's emoji font keeps the app small; reactions and the picker then use the phone's emoji pictures.
- **Moved while the app is in the background (open, product manager, D-12).** FR-5.130 shows the notice inside the app. Recommended default: no system notification for a move, in line with FR-5.54 (notifications only for private messages and mentions); the call notification already shows the new channel.
- **Content filter word lists (D-31).** The built-in lists come from LDNOOBW (CC-BY-4.0), which allows distribution in an AGPL app through Apple and Google. 15 app languages have no list there (FR-5.152) and fall back to English and the own words. The setting is stored by the mobile bridge; a later move into the engine (Mumcord/mumcord#1040) is possible but not planned now.
- **Bitrate on mobile data (deferred, D-29).** The slider of FR-5.146 needs a new engine setting for the bitrate on mobile data; until it exists the phone keeps "Reduced voice quality". Owner: engine.
- **Two noise suppressions on the phone (D-30).** The phone system's voice processing and the Mumcord level work together; to check on real devices that the voice does not suffer, and the CPU and battery cost of Advanced (AI).
- **Mobile-only texts in English (D-13).** Until the translation task at the end of the first version is done, people who use a language other than English or German see the mobile-only texts in English next to translated ones (FR-5.82). The later the task runs, the fewer texts have to be translated twice.
- **Push-to-talk tone and limit (open, product manager, D-33).** Recommended defaults: transmit tone off; time limit on with 2 minutes and the warning 10 seconds before the end, with the choices Off, 30 seconds, 1, 2 and 5 minutes. A headset button that is pressed once and forgotten otherwise sends for hours.
- **What "Notification" means per event (open, product manager, D-34).** FR-5.54 allows system notifications only for private messages and mentions. Recommended default: keep that; for every other event "Notification" is a short notice inside the open app, a plain channel message only makes its sound, and the desktop's "System notification" checkbox is left out.
- **Silent mode and iOS Focus (open, product manager, D-34, D-36).** Mumcord's sounds are part of the call audio, so the phone's silent mode does not silence them by itself. An iOS app learns about a Focus only with an extra permission, and not about the silent switch; to verify. Recommended default: on Android silent and vibrate mode count like Do Not Disturb for FR-5.160; on iOS the app asks for the Focus permission when read aloud is turned on or from the notification settings, and the settings say that without it sounds and reading go on during a Focus.
- **Half duplex details (open, product manager, D-38).** Recommended defaults: everyone the user can hear counts, listened channels included, but not locally muted people and not bots, because a music bot would keep the microphone closed all the time; it applies to voice activity and "Always on", not to push-to-talk and whisper, where holding the button is a deliberate act; it applies on every audio output.
- **Talk button sizes (open, product manager, D-37).** Recommended default: Small, Normal (today's size) and Large, none below the touch rules of section 5.
- **Headset buttons differ (D-33).** Which buttons report press and release, and whether the phone's assistant or a Bluetooth headset's call button (which can end the call) takes the press first, depends on phone and headset. To check on real devices; the press-twice way is the fallback.
- **Read aloud and echo (D-36).** On the loudspeaker the phone's echo cancellation has to remove the spoken text. If it does not on real devices, the microphone is paused while a message is read.

## 14. Impact on the roadmap

- Epic 5 becomes its own repository with its own versions; the roadmap table should link the spec and mark it as in progress. State on 2026-11-23: Android functionally complete (draft pull request Mumcord/mumcord-mobile#29), iOS paused at about 55 %; details in `specs/05-mobile-app-implementation.md`. State on 2026-12-07: Android and iOS shipped as Mumcord Mobile v0.1.0, iOS through TestFlight (decision D-22).
- The mobile path named in Spec 01 (Tauri 2 mobile, Q1.7) is not taken; the engine is shared instead.
- The Mumcord repository gains engine features for phones and the desktop "Send to your phone" dialog, to be placed in a desktop milestone.
- Epic 6 (store releases) inherits: call integration restrictions per region, the licence question, and store review of background voice.
- The scope decisions of 2026-12-06 (section 12.2) add file sharing, the own camera picture, the iOS update notice and crash reports, the desktop features of 0.10.0 … 0.12.0 and all 37 desktop languages to the first phone version. They are phase 11 of the task list. The apps need an engine pin of desktop 0.12.0 or newer for them; the SRV lookup on phones is engine work in the Mumcord repository (task E14).
- The decisions of 2026-12-07 (section 12.3) add bots, the Mumcord badge and link previews to the phone apps, all on engine features the desktop already has.
- The decisions of 2026-12-08 (section 12.4) define Mumcord Mobile 0.2.0: reporting in the iOS app, voice quality, noise suppression levels and the content filter; the desktop follows in milestone 0.13.0 (Mumcord/mumcord#1039) and the report service on crash.mumcord.app is a Mumcord/mumcord-www task.
- The decisions of 2027-01-02 (section 12.6) define Mumcord Mobile 0.3.0 and name the content of 0.4.0. The apps need an engine pin of desktop 0.14.1 or newer for the sounds; half duplex and the phone voices for read aloud are engine work in the Mumcord repository (tasks E15, E16).
