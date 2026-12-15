# Mumcord · Feature 19 – Third-party Mumble plugins (Mumble plugin API) · Specification

> Status: Final for building on the defaults in section 13 (written directly from issue #869 and the product-owner decision given with the task, no brainstorming file) · As of: 2026-12-02 · Amended 2026-12-03 by section 16 (phase D: Game plugins in helper processes, issue #869) · Amended 2026-12-05 by section 17 (key presses for Mumble plugins, issue #980)
> Sources: issue #869 ("Support third-party Mumble plugins (Mumble plugin API)", label `enhancement`, milestone 0.11.0); product-owner decision of 2026-12-02: the feature is built, including the fact that these plugins are native code without a sandbox.
> Upstream reference: `mumble-voip/mumble`, commit `0d30a6d` (2026-11-28): `plugins/MumblePlugin.h` and `docs/dev/plugins/` (`README.md`, `PluginAPI.md`, `MumbleAPI.md`, `PluginLifecycle.md`, `Bundling.md`, `Versioning.md`, `LanguageBindings.md`). Line numbers of upstream files in this spec refer to that commit.
> Builds on: `specs/01-foundation-specification.md` (FR-1.42 (b) and FR-1.43 game plugins, AC-1.32, locales, accessibility), `specs/06-plugin-system-specification.md`, `specs/09-plugin-platform-1-1-specification.md` and `specs/13-plugin-platform-1-2-specification.md` (Mumcord's own sandboxed plugin platform, which this feature must never be confused with). All decisions there stay valid.
> Numbering: file number 19 → requirement IDs `FR-19.x` and `AC-19.x`. Numbers 16 to 18 are taken by specs on other branches; 19 was free on every remote branch on 2026-12-02.
> Base branch for the work: `milestone/0.11.0` (feature, not a fix).

## 1. Goal & context

The official Mumble client has had a general plugin interface since version 1.4. A plugin is a small program library (`.dll` on Windows, `.so` on Linux, `.dylib` on macOS) that Mumble loads into itself. Mumble tells the plugin what happens (someone joined, someone talks, a key was pressed) and the plugin can ask Mumble questions and give it orders (who is in this channel, move me, mute me, send data to another user's plugin). Upstream's own examples: set your comment automatically when you connect, or move yourself into an "AFK" channel when you deafen.

Mumcord loads these libraries today for exactly one job: reading a game's player position for positional audio. Everything else in the interface is missing, so general Mumble plugins do not work.

This feature closes that gap in small steps. Two things make it delicate, and the whole spec is built around them:

1. **These plugins are native code.** A Mumble plugin is not restricted by anything. It can read files, use the network and watch the keyboard like any program the user starts. Mumcord cannot change that. What Mumcord can do: load nothing without an informed, per-plugin decision by the user, keep a faulty plugin from taking Mumcord down, keep Mumcord's own secrets out of the plugin's reach, and never let a plugin pose as Mumcord.
2. **Mumcord already has plugins of its own.** Those are sandboxed WebAssembly plugins from a signed registry. The two kinds must never be mixed up in the app or in any text. This spec uses, and the app must use, two fixed names:

| Name in the app | What it is | Safety |
|---|---|---|
| **Mumcord plugins** | WebAssembly plugins of specs 06, 09 and 13, from the registry | Sandboxed, permissions enforced by Mumcord |
| **Mumble plugins** | Native libraries written for the official Mumble client's plugin interface | Not sandboxed, full access to the computer, unless the user switches on the opt-in OS sandbox for that plugin (section 18) |
| **Game plugins** (existing) | The Mumble plugins for positional audio that Mumcord already lists under Gaming | Native as well; unchanged by phases A to C; move into helper processes in phase D (section 16) |

### 1.1 What exists today and what is missing

The interface has two halves. The **plugin functions** are what Mumcord calls in the plugin (start, stop, "someone joined"). The **Mumble API** is a table of functions the plugin calls back into the client ("who is in this channel", "move me").

Versions: plugin interface **1.0.x** shipped with Mumble 1.4, **1.2.x** with Mumble 1.5 and is still current upstream (`plugins/MumblePlugin.h:42-49`). The 1.2 header describes 34 plugin functions and a Mumble API table of 38 functions (`MumblePlugin.h:701-1165` and `:1228-1810`). The split headers named in older documentation (`MumblePlugin_v_1_0_x.h`, `MumbleAPI_v_1_0_x.h`, `MumbleAPI_v_1_2_x.h`, `PluginComponents_v_1_0_x.h`) describe the same interface; upstream has since merged them into the one header, which still generates the struct names `MumbleAPI_v_1_0_x` and `MumbleAPI_v_1_2_x` (`MumblePlugin.h:1205-1226`).

**Implemented today** (all in `crates/positional`):

- Mumcord presents itself as Mumble 1.5.0 with plugin interface 1.2.0 and accepts every plugin of major version 1 (`crates/positional/src/plugins/abi.rs:42-60`, `library.rs:120-124`).
- 12 of the 34 plugin functions are called: `mumble_getAPIVersion`, `mumble_init`, `mumble_shutdown`, `mumble_getName`, `mumble_registerAPIFunctions`, `mumble_releaseResource`, `mumble_getFeatures`, `mumble_setMumbleInfo`, `mumble_getVersion`, `mumble_initPositionalData`, `mumble_fetchPositionalData`, `mumble_shutdownPositionalData` (`library.rs:112-168`).
- A library that does not deliver positions is refused as "not positional" (`library.rs:131-143`). General plugins therefore never run.
- **0 of the 38 Mumble API functions work.** The plugin receives a table of 64 entries that all answer "error" (`abi.rs:96-115`). That is enough for game plugins, which at most write a log line.
- All plugin calls run on one dedicated thread inside the Mumcord process, never on the audio thread (`crates/positional/src/plugins/mod.rs:1-17`, `:199-200`). A plugin that crashes takes Mumcord with it; the module says so itself (`mod.rs:14-17`).
- Plugins are found in Mumcord's own `plugins` data folder and in the folders of an installed Mumble (`mod.rs:81-140`, `src-tauri/src/lib.rs:932-939`). Each is switched on individually under Settings → Gaming → Game plugins (`ui/src/features/settings/sections/GamePluginsGroup.tsx:61-104`, placed at `ui/src/features/settings/SettingsPages.tsx:186`; commands in `src-tauri/src/commands/positional.rs:146-158`).
- A test plugin built in the repository drives the automated tests (`crates/positional/examples/test_plugin.rs:1-8`, `crates/positional/tests/plugin_host.rs`, `e2e/specs/positional/positional.e2e.ts:112-124`).

**Missing today:**

- 22 plugin functions: the descriptive ones (`mumble_getAuthor`, `mumble_getDescription`, `mumble_deactivateFeatures`), `mumble_getPositionalDataContextPrefix` (interface 1.1.0, `MumblePlugin.h:925-927`), all 11 server, user and channel events, `mumble_onReceiveData`, `mumble_onKeyEvent`, the three audio callbacks and the two update functions.
- All 38 Mumble API functions: users and channels, mute and deafen state, user and server hashes, comments and descriptions, move/mute/comment requests, the seven readable settings (`MumblePlugin.h:262-269`), plugin data (`sendData`), `log` and `playSample`.
- Installing a plugin from a file or from an upstream `.mumble_plugin` bundle, consent, trust records, crash containment and any user interface outside the Game plugins list.

The upstream interface has **no** functions for context menus, dialogs, windows or any other user interface of a plugin, and Mumcord adds none.

## 2. Scope

### 2.1 In scope

- A new **plugin host for Mumble plugins** that runs every plugin in its own small helper process, outside Mumcord (section 8.1).
- **Phase A** – install, consent, trust, lifecycle, the read-only Mumble API and the server, user and channel events.
- **Phase B** – actions on the user's behalf, plugin data, sound samples, key events, settings, positional data from installed plugins, update notices.
- **Phase C** – the three audio callbacks, behind a strict time budget with automatic switch-off.
- Installing from a file picker or by dropping a file: a single library or an upstream `.mumble_plugin` bundle.
- A global opt-in, a per-plugin consent dialog, a per-plugin switch and per-plugin permission switches.
- A fingerprint (SHA-256) of every installed library, shown to the user, remembered, and checked before every start.
- A new settings group "Mumble plugins" with all states, in dark and light, keyboard and screen-reader operable, translated into all shipped locales.
- A test plugin built in the repository and automated tests on Linux against the local test server; a manual checklist for Windows and macOS.

### 2.2 Out of scope / never

- **Any sandbox promise.** Mumcord never claims a Mumble plugin is restricted. The helper process protects Mumcord, not the user's computer. Since 0.14.0 the one exception is the opt-in OS sandbox of section 18: while it is on, the settings say exactly what it blocks on this computer, and nothing more.
- **Automatic download or installation of anything**: no plugin repository, no catalogue, no download of updates, no install from a link or from a server.
- **Legacy plugins** from before Mumble 1.4 (`plugins/mumble_legacy_plugin.h`) and plugins of a future major interface version 2.
- **32-bit plugins**, and plugins built for a different processor than the running Mumcord (for example an Intel-only plugin on an Apple Silicon build).
- **Plugin-drawn user interface inside Mumcord** (the interface has none).
- **Android and iOS.** Desktop only: Linux, Windows, macOS. FreeBSD is included only if it works without extra work; it is not an acceptance target.
- **Signing or reviewing Mumble plugins.** Upstream has no signatures; Mumcord shows the fingerprint and remembers the user's decision, nothing more.
- **Changing how Game plugins work** in phases A to C (see FR-19.60 … FR-19.63). Phase D changes it; it is specified in section 16.
- **Any server-side change**, as always.

## 3. Roles & permissions

| Role | Action | Enforced by |
|---|---|---|
| Mumcord user | Turns "Allow Mumble plugins" on; installs, approves, enables, disables and removes each plugin; sets its permission switches | Client; nothing loads without these steps |
| Mumble plugin | Sees and does only what its phase and its permission switches allow **through Mumcord** | Plugin host (helper process and Mumcord side) |
| Mumble plugin | Anything else a program of this user can do on the computer | **Not enforceable by Mumcord** — this is what the warning says |
| Server admin | Nothing new. Server permissions (ACLs) still decide whether a requested move or comment is accepted | Unmodified standard Mumble server |
| Other users | Receive plugin data only if they run a plugin that listens for it; Mumcord's own data ids cannot be forged (FR-19.44) | Client |

Per-plugin permission switches (all **off** after install; each can be changed while the plugin runs):

| Switch | What it gates | Phase |
|---|---|---|
| Act for me | Changing transmit mode, moving users, muting/deafening, setting the comment, changing settings | B |
| Plugin messages | Sending plugin data to other users and receiving theirs | B |
| Keyboard | Being told about every key press and release while Mumcord runs | B |
| Positional data | Reading a game's position for positional audio | B |
| Audio access | Hearing and changing the microphone signal and the incoming voices | C |

Reading who is on the server (names, channels, comments, hashes) and playing a sound sample have no switch: without them no general plugin works, and the consent dialog names them. These switches are honest controls over what a plugin does through Mumcord. They are not a security boundary against a malicious plugin, and the UI never calls them one.

## 4. Functional requirements

### 4.1 Global opt-in and loading rules

- **FR-19.1** A global setting `mumblePluginsAllowed` exists, default `false`. While it is `false`, Mumcord starts no helper process, loads no Mumble plugin and the install controls are disabled. Turning it on shows the general warning of FR-19.20 once.
- **FR-19.2** Mumcord never opens a library as code before the user has approved exactly that file (FR-19.14). Reading the file's bytes for the fingerprint, the bundle manifest and the list of exported function names is not "opening as code".
- **FR-19.3** Mumble plugins are loaded only from Mumcord's own folder `<data>/mumble-plugins/<id>/`, which only the install flow fills. Mumcord never loads a general plugin from a download folder, from an installed Mumble's plugin folder or from any other path.
- **FR-19.4** A command-line switch `--no-mumble-plugins` starts Mumcord with all Mumble plugins stopped for that run, without changing stored settings.
- **FR-19.5** Turning `mumblePluginsAllowed` off stops every running Mumble plugin within 5 seconds and keeps installed files, approvals and switches for later.

### 4.2 Install flow

- **FR-19.6** Two ways to install, both in the "Mumble plugins" group: the button "Install from file…" (system file picker) and dropping a file onto the group. Accepted: `.mumble_plugin` bundles and a single library with the platform's extension (`.so`, `.dll`, `.dylib`). Nothing is ever fetched from the network.
- **FR-19.7** A `.mumble_plugin` bundle is read as upstream defines it (`docs/dev/plugins/Bundling.md`): a zip with a top-level `manifest.xml`, `bundle` format `1.0.0`, a `name`, a `version` and `plugin` entries with `os` (`windows`, `linux`, `macos`) and `arch` (`x86`, `x64`). Mumcord extracts only the one library that matches the running system.
- **FR-19.8** Bundle safety: at most 64 MiB compressed and 256 MiB unpacked, at most 64 entries, no absolute paths, no `..`, no links; the manifest is parsed with external entities disabled; name and version are untrusted text (plain text, length-capped at 100 characters). A bundle that breaks a rule is refused with a clear message.
- **FR-19.9** If a bundle has no library for this system, or the library is built for another processor or operating system, the install stops with "This plugin has no version for this computer" and nothing is copied. Upstream's manifest knows only `x86` and `x64`; on ARM builds a bundle can therefore never match and only a single-library install is possible.
- **FR-19.10** Before the consent dialog, Mumcord inspects the library **without running it**: file size, SHA-256 fingerprint, and the list of exported `mumble_…` functions. A file without the six mandatory functions (`mumble_init`, `mumble_shutdown`, `mumble_getName`, `mumble_getAPIVersion`, `mumble_registerAPIFunctions`, `mumble_releaseResource`) is refused as "not a Mumble plugin".
- **FR-19.11** From the exported functions Mumcord derives what the plugin can ask for and lists it in the consent dialog: audio (any of the three audio callbacks), keyboard (`mumble_onKeyEvent`), positional data (`mumble_initPositionalData`), plugin messages (`mumble_onReceiveData`), self-reported updates (`mumble_hasUpdate`).
- **FR-19.12** The plugin id is the library's file name without `lib` prefix and extension, the same rule Game plugins use (`crates/positional/src/plugins/mod.rs:142-153`), additionally lower-cased. Installing a file whose id is already installed is an update (FR-19.56).
- **FR-19.13** On approval the library is copied into `<data>/mumble-plugins/<id>/`, readable and writable only by the user. The original file is not touched and not needed afterwards.
- **FR-19.14** An approval is stored per plugin id **and** fingerprint. A file with a different fingerprint is never covered by an earlier approval.
- **FR-19.15** After install the plugin is **disabled** and all its permission switches are off. The user enables it with its switch.
- **FR-19.16** "Remove" stops the plugin, deletes its folder and its stored approval, switches and crash state.

### 4.3 Consent and warning wording

- **FR-19.20** Turning on "Allow Mumble plugins" shows this dialog once (English source text, translated per FR-19.74):

```text
Mumble plugins are not sandboxed

Mumble plugins are programs written for the official Mumble client.
Unlike Mumcord plugins, they are not restricted in any way: a Mumble
plugin can read your files, use the internet and see what you type,
just like any program you install.

Mumcord cannot check Mumble plugins and does not know who made them.
Only install a Mumble plugin if you trust its author and got it from
the author's own site.

[ Cancel ]                                  [ Allow Mumble plugins ]
```

- **FR-19.21** Every install and every update shows the per-plugin consent dialog. The confirm button is disabled until the checkbox is ticked; the default focus is on "Cancel"; there is no "don't ask again".

```text
Install the Mumble plugin "<name from bundle or file name>"?

File          <file name>            Version   <from bundle, if any>
Size          <size>
Fingerprint   3F9A 12C4 … 8B01   [Show full] [Copy]

This plugin is a program with full access to your computer and your
account on it. In Mumcord it can also see who is on your servers
(names, channels, comments).

It can additionally ask for: <keyboard · audio · positional data ·
plugin messages · none>. These stay off until you turn them on.

[ ] I trust the author of this plugin

[ Cancel ]                                             [ Install ]
```

- **FR-19.22** The name a plugin reports about itself, its author, its description and its version are untrusted text: shown as plain text, length-capped (name 100, author 100, description 1000 characters), never interpreted as HTML or links.
- **FR-19.23** Wherever a Mumble plugin appears, a chip "Native · full access" is shown next to its name. Mumcord plugins never carry this chip; Mumble plugins never carry the "Official" or "Unofficial" chips of the registry.

### 4.4 Lifecycle and versions

- **FR-19.25** Mumcord presents itself to plugins as Mumble 1.5.0 with plugin interface 1.2.0 and minimum 1.0.0, as today (`abi.rs:42-60`). Plugins of interface 1.0.x, 1.1.x and 1.2.x are accepted; any other major version gets the state "Incompatible" and is never initialised.
- **FR-19.26** The Mumble API table handed to a plugin matches the interface version the plugin reports. The only difference so far: `playSample` takes an extra volume argument from 1.2.0 (`MumblePlugin.h:1222-1226`, `:1809-1810`). A plugin that reports a newer 1.x minor than Mumcord knows gets the 1.2 table.
- **FR-19.27** Start order follows upstream (`docs/dev/plugins/PluginLifecycle.md`): `mumble_setMumbleInfo` (if present), `mumble_getAPIVersion`, `mumble_registerAPIFunctions`, `mumble_init`. On stop: `mumble_shutdown`; after it returns, API calls from that plugin answer with an error.
- **FR-19.28** `mumble_getFeatures` and `mumble_deactivateFeatures` are honoured: a permission switch that is off is told to the plugin with `mumble_deactivateFeatures` where upstream defines a feature for it (positional, audio), in addition to Mumcord simply not calling the gated functions.
- **FR-19.29** Enabled plugins start with Mumcord, after the fingerprint check of FR-19.52. Starting or stopping one plugin never restarts another.
- **FR-19.30** All plugin calls except the audio callbacks are made one at a time from one thread of the helper (the plugin's "main thread"), and API calls made by a plugin from its own threads are queued onto the same order, as upstream promises (`MumblePlugin.h:1238-1245`). Upstream delivers `mumble_onServerConnected` and `mumble_onServerDisconnected` from a different thread (`:936`, `:944`); Mumcord may deliver them from the main thread, which is the stricter behaviour.

### 4.5 Phase A – read-only API and events

- **FR-19.31** Plugin functions called in phase A: the six mandatory ones, `mumble_setMumbleInfo`, `mumble_getVersion`, `mumble_getAuthor`, `mumble_getDescription`, `mumble_getFeatures`, `mumble_deactivateFeatures`, and the events `mumble_onServerConnected`, `mumble_onServerDisconnected`, `mumble_onServerSynchronized`, `mumble_onChannelEntered`, `mumble_onChannelExited`, `mumble_onUserTalkingStateChanged`, `mumble_onUserAdded`, `mumble_onUserRemoved`, `mumble_onChannelAdded`, `mumble_onChannelRemoved`, `mumble_onChannelRenamed`.
- **FR-19.32** Mumble API functions working in phase A (21): `freeMemory`, `getActiveServerConnection`, `isConnectionSynchronized`, `getLocalUserID`, `getUserName`, `getChannelName`, `getAllUsers`, `getAllChannels`, `getChannelOfUser`, `getUsersInChannel`, `getLocalUserTransmissionMode`, `isUserLocallyMuted`, `isLocalUserMuted`, `isLocalUserDeafened`, `getUserHash`, `getServerHash`, `getUserComment`, `getChannelDescription`, `findUserByName`, `findChannelByName`, `log`. The other 17 follow in phase B.
- **FR-19.33** Every API function that is not available yet, or is gated by a switch that is off, returns an upstream error code and never writes to an output argument: `MUMBLE_EC_GENERIC_ERROR` unless a more specific code exists. No function crashes or blocks because it is unsupported.
- **FR-19.34** Ids: user ids are the Mumble session ids, channel ids the Mumble channel ids. Each connected server gets its own connection id; `getActiveServerConnection` names the server currently selected in Mumcord's window (open question Q3). Functions that need a synchronised connection answer `MUMBLE_EC_CONNECTION_UNSYNCHRONIZED` before that.
- **FR-19.35** Talking states map to upstream's values (passive, talking, whispering, shouting, talking while muted; `MumblePlugin.h:189-194`); transmission modes map to continuous, voice activation and push-to-talk (`:203-205`).
- **FR-19.36** `getUserComment` and `getChannelDescription` return the text as received from the server. If Mumcord only holds the hash of a large text, the function answers `MUMBLE_EC_UNSYNCHRONIZED_BLOB` and Mumcord requests the text, as upstream does.
- **FR-19.37** `log` writes one line to Mumcord's log, tagged with the plugin id, with control characters removed, cut at 500 characters and limited to 10 lines per second per plugin; extra lines are dropped and counted. Plugin log text is not shown in chat or in the activity log.
- **FR-19.38** Users the local user has blocked are still listed (the plugin could see them on the server anyway), but no event or data **from** them is treated differently than Mumcord treats it elsewhere; plugin data from blocked users is dropped (FR-19.45).

### 4.6 Phase B – actions, plugin data, keys, settings, positional data

- **FR-19.40** With "Act for me" on: `requestLocalUserTransmissionMode`, `requestUserMove`, `requestMicrophoneActivationOvewrite` (upstream's spelling), `requestLocalMute`, `requestLocalUserMute`, `requestLocalUserDeaf`, `requestSetLocalUserComment` work and behave exactly like the same action done by the user in Mumcord, including server permission errors. With the switch off they return `MUMBLE_EC_GENERIC_ERROR`.
- **FR-19.41** Actions by a plugin are visible like actions by the user (mute icon, channel change) and are limited to 10 requests per second per plugin; excess requests return an error.
- **FR-19.42** `playSample` plays a local sound file through Mumcord's notification sound path at the given volume (1.2) or at normal volume (1.0). It never plays into the microphone signal. Files over 10 MiB or in a format Mumcord's sound path cannot read answer `MUMBLE_EC_INVALID_SAMPLE`.
- **FR-19.43** With "Plugin messages" on: `sendData` sends Mumble plugin data (`PluginDataTransmission`) to the named users; `mumble_onReceiveData` is called for incoming data. Upstream limits apply: payload at most 1 KiB (`MUMBLE_EC_DATA_TOO_BIG`), data id at most 100 bytes (`MUMBLE_EC_DATA_ID_TOO_LONG`) (`MumblePlugin.h:1760-1785`).
- **FR-19.44** **No forging of Mumcord's data.** `sendData` with a data id that starts with `mumcord.` (compared without regard to upper and lower case, after trimming) is refused with `MUMBLE_EC_GENERIC_ERROR` and logged with the plugin id. This covers all of Mumcord's own ids, for example `mumcord.hello`, `mumcord.screen`, `mumcord.camera`, `mumcord.file`, `mumcord.p2p`, `mumcord.history` and the Mumcord-plugin prefix `mumcord.p.` (`crates/engine/src/mumcord.rs:28`, `crates/engine/src/screen_share/signal.rs:19`, `crates/engine/src/camera/signal.rs:22`, `crates/engine/src/files/wire.rs:15`, `crates/p2p/src/signal.rs:21`, `crates/engine/src/history_sync/wire.rs:29`, `crates/engine/src/plugins.rs:42`). The check lives on the Mumcord side of the host, not in the helper.
- **FR-19.45** Incoming plugin data whose id starts with `mumcord.` is never handed to a Mumble plugin; Mumcord's own handlers stay the only receivers (`crates/engine/src/session/mod.rs:3244-3296`). Data from blocked users is dropped before any plugin sees it (`crates/engine/src/blocking.rs:89`). The return value of `mumble_onReceiveData` ("I handled it") only decides whether further Mumble plugins are asked.
- **FR-19.46** The server limits plugin data per client, for all senders together (`MumblePlugin.h:1766-1770`). So that a plugin cannot starve Mumcord's own signalling (screen sharing, camera, files), each Mumble plugin may send at most 1 message per second with a burst of 5; more returns `MUMBLE_EC_GENERIC_ERROR`. Mumcord's own data always goes first.
- **FR-19.47** With "Keyboard" on: `mumble_onKeyEvent` is called for key presses and releases with upstream's key codes (`MumblePlugin.h:276 ff.`), from the same key source Mumcord already uses for global hotkeys and push-to-talk (`src-tauri/src/hotkeys.rs`, `src-tauri/src/ptt.rs`). Where the system gives Mumcord no global keys (for example Wayland without the needed permission), the switch shows "Not available on this system". Key events are never sent while a password field of Mumcord has the focus.
- **FR-19.48** Settings: `getMumbleSetting_*` answers the seven upstream keys (`MumblePlugin.h:262-269`: voice hold, the two voice-activation thresholds, positional minimum and maximum distance, bloom, minimum volume) where Mumcord has a setting with the same meaning, converted to upstream's units; otherwise `MUMBLE_EC_UNKNOWN_SETTINGS_KEY`. `setMumbleSetting_*` needs "Act for me", changes the same Mumcord setting visibly in the settings UI and is range-checked like user input.
- **FR-19.49** With "Positional data" on, an installed plugin that offers positional data (`mumble_initPositionalData`, `mumble_fetchPositionalData`, `mumble_shutdownPositionalData`, `mumble_getPositionalDataContextPrefix`) becomes a position source like a Game plugin: same polling rhythm, same "stop reading the game when positional audio is off" rule, same status display, same anti-cheat notice (`crates/positional/src/plugins/mod.rs:8-12`, FR-1.43).
- **FR-19.50** `mumble_hasUpdate` and `mumble_getUpdateDownloadURL` are handled as in FR-19.57.

### 4.7 Phase C – audio callbacks

- **FR-19.51** Until phase C ships, the three audio callbacks (`mumble_onAudioInput`, `mumble_onAudioSourceFetched`, `mumble_onAudioOutputAboutToPlay`) are never called. A plugin that exports one of them shows the note "Audio features of this plugin are not supported yet" and otherwise works.
- **FR-19.51a** Phase C, only with "Audio access" on. Mumcord's audio thread never calls a plugin and never waits for one. Audio frames are copied to the helper through a pre-allocated, lock-free buffer; the helper runs the callback and hands the result back.
- **FR-19.51b** Time budget: the result of a frame must be back within **2 ms**. If it is not, Mumcord uses the unmodified audio for that frame and counts a miss. More than 50 misses within 10 seconds, or no answer for 1 second, turns "Audio access" off for that plugin automatically, tells it with `mumble_deactivateFeatures`, and shows the state "Audio access was turned off: the plugin was too slow". The user can turn it on again.
- **FR-19.51c** The audio path of FR-19.51a adds at most one audio frame (10 ms) of delay, and only on the paths a plugin with "Audio access" actually uses, only while such a plugin runs. With no such plugin the audio pipeline is byte-for-byte what it is today.
- **FR-19.51d** Formats follow upstream: microphone audio as 16-bit samples, incoming and outgoing mix as float samples, with sample count, channel count, sample rate and the speech flag (`MumblePlugin.h:1001-1053`). A plugin may change samples in place; it cannot change their number.
- **FR-19.51e** The "Audio access" switch shows its own confirmation the first time it is turned on per plugin: "This plugin will hear your microphone and everyone you hear, and can change both."

### 4.8 Trust, fingerprint, crash containment

- **FR-19.52** Before every start Mumcord recomputes the SHA-256 of the installed library. If it differs from the approved fingerprint, the plugin is not started, gets the state "Changed since you approved it" and needs a fresh consent dialog (FR-19.21) or removal.
- **FR-19.53** The fingerprint is shown in the plugin's details in groups of four characters, with "Copy". There is no signature check and the UI never says "verified".
- **FR-19.54** Each enabled Mumble plugin runs in its own helper process. If the helper ends unexpectedly, Mumcord keeps running, voice is not interrupted, the plugin is marked "Stopped after a crash" and its enabled flag is stored as off. The user can turn it on again; nothing restarts by itself.
- **FR-19.55** Watchdog: a plugin call that does not return within 5 seconds, or a helper that does not answer for 5 seconds, counts as "Not responding": the helper is ended, the plugin is treated as in FR-19.54. An API call from the plugin that Mumcord cannot answer within 1 second returns `MUMBLE_EC_API_REQUEST_TIMEOUT`.
- **FR-19.55a** The helper holds no Mumcord secrets: it never receives the client certificate or its private key, server passwords, access tokens, chat content or Mumcord's database, and it inherits no open files or sockets from Mumcord except its one channel to the host. It gets exactly the data the API functions return.
- **FR-19.55b** Helper crashes are counted locally and are never sent to Mumcord's crash reporting; they are not Mumcord crashes.

### 4.9 Updates

- **FR-19.56** An update is a normal install of a newer file with the same id: new fingerprint, new consent dialog, which additionally shows "Replaces version <old> (fingerprint <old short>)". Enabled state and permission switches are kept only if the user confirms; switches for abilities the old version did not have stay off.
- **FR-19.57** Mumcord **never downloads or installs** an update. If a running plugin reports an update (`mumble_hasUpdate`, asked at most once per start and once per 24 hours), Mumcord shows "The plugin says an update is available" with the reported address as plain text and "Copy address". The address is shown only if it is an `https://` address of at most 500 characters; it is not opened automatically.

### 4.10 Interaction with Game plugins and positional audio

- **FR-19.60** The existing Game plugins (Settings → Gaming) keep working exactly as today in phases A to C: same folders, same list, same switch, same in-process host (`crates/positional/src/plugins/`).
- **FR-19.61** Mumble plugins are installed into `<data>/mumble-plugins/`, a different folder from the Game plugins folder `<data>/plugins/` (`src-tauri/src/lib.rs:938`), so the Game plugins scan never sees them.
- **FR-19.62** No library runs twice. If an installed Mumble plugin has the same id as a Game plugin found in a Mumble folder, the installed one wins: the Game plugins entry is shown disabled with the note "Managed under Plugins → Mumble plugins" and is never loaded while the installed one exists.
- **FR-19.63** At most one position source is active at a time, as today; an installed Mumble plugin with "Positional data" competes under the same rules as Game plugins and Mumble Link.

### 4.11 Logging and privacy

- **FR-19.70** Mumcord's own log lines about Mumble plugins contain only: plugin id, reported version, fingerprint (first 16 characters), state changes, error codes, counters. Never user names, channel names, comments, hashes of other users, key codes, audio or plugin-data payloads.
- **FR-19.71** What a plugin writes through `log` is the plugin's own text (FR-19.37) and is marked as such in the log.
- **FR-19.72** No telemetry about installed Mumble plugins leaves the device.

### 4.12 Texts and translations

- **FR-19.73** The fixed names of section 1 are used in every text: "Mumcord plugins" and "Mumble plugins". No text calls a Mumble plugin just "plugin" where both kinds could be meant.
- **FR-19.74** All new strings are translated into every shipped locale through the normal process (27 locale folders under `ui/src/locales` on this spec's base branch; 28 with the locale still in flight). The warning texts of FR-19.20, FR-19.21 and FR-19.51e are marked for the human quality pass (#291) with priority, because a wrong translation weakens the warning.

## 5. UI & UX

**Location (recommendation):** Settings → **Plugins**, a new group "Mumble plugins" **below** the existing Mumcord plugins section (`ui/src/features/settings/SettingsPages.tsx:132`). Reason: users look for "plugins" in one place, and showing both kinds on one page with clearly different headings and the "Native · full access" chip is the best protection against mixing them up. The Game plugins group stays under Gaming and gets one helper sentence pointing here. The existing Mumcord plugins section gets the heading "Mumcord plugins" if it does not carry it yet.

The group follows the existing Game plugins group in structure (list of rows with a switch, status text behind the name, loading, empty and error lines; `GamePluginsGroup.tsx:61-104`) and adds an expandable details area per row.

```text
┌────────────────────────────────────────────────────────────────────┐
│ Mumble plugins                                              [Beta] │
│ Programs written for the official Mumble client. They are not      │
│ sandboxed and have full access to your computer.                   │
│                                                                    │
│ [x] Allow Mumble plugins                                           │
│                                                                    │
│ ┌ AFK mover  [Native · full access]   1.2.0 · Running      [ on ] ┐│
│ │ by <author>  ·  <description>                                   ││
│ │ Fingerprint 3F9A 12C4 … 8B01  [Copy]                            ││
│ │ [ ] Act for me        [ ] Plugin messages    [ ] Keyboard       ││
│ │ [ ] Positional data   [ ] Audio access (not supported yet)      ││
│ │                                                       [Remove]  ││
│ └─────────────────────────────────────────────────────────────────┘│
│   Radio sim  [Native · full access]   0.9.1 · Stopped after  [off] │
│                                               a crash              │
│                                                                    │
│ [ Install from file… ]      or drop a .mumble_plugin file here     │
└────────────────────────────────────────────────────────────────────┘
```

States of a row (status text; each has a screen-reader text of its own):

| State | When | What the user can do |
|---|---|---|
| Off | Installed, not enabled | Turn on, remove |
| Starting | Helper is starting | — |
| Running | Initialised and answering | Turn off, change switches |
| Running · delivering positions | As Game plugins today (FR-1.43) | — |
| Incompatible | Other major interface version | Remove |
| Cannot be loaded | Missing system libraries, wrong format, `mumble_init` failed | Remove, try again |
| Stopped after a crash | FR-19.54 | Turn on again, remove |
| Not responding | FR-19.55 | Turn on again, remove |
| Changed since you approved it | FR-19.52 | Review and approve, remove |
| Audio access was turned off | FR-19.51b | Turn on again |
| Update reported | FR-19.57 | Copy address |

Further rules:

- **Empty state:** "No Mumble plugins installed." **Global switch off:** rows are listed greyed out, install controls disabled, one line "Mumble plugins are turned off."
- **Errors** of install and switching appear as an alert line in the group, as in the Game plugins group, and in the dialog where one is open. No error is swallowed.
- **Drag and drop** has a keyboard equivalent (the button); the drop zone is announced and highlighted while a file is dragged over it.
- **Settings search** finds the group via "Mumble plugin", "native", "plugin", "dll", "mumble_plugin".
- **No hotkeys, no tray entries, no overlay changes.** Plugins get no place in the main window in this spec.
- **Accessibility:** every control keyboard operable; dialogs trap focus, close with Escape and return focus to the opener; default focus on "Cancel" (FR-19.21); the "Native · full access" chip is text, not colour only, and is part of the row's accessible name; state changes (crash, changed file, audio switched off) are announced through a polite live region; contrast as in the existing settings in dark, light and high contrast; follows system scaling.
- **Screenshots:** dark and light screenshots of the group (empty, with plugins, one expanded), the general warning and the consent dialog go to `docs/images/screenshots/` with each UI pull request.

## 6. Audio & network

- **Audio:** phases A and B do not touch the audio pipeline. `playSample` uses the existing notification sound path. Phase C is the only change and is specified in FR-19.51a … FR-19.51e; the real-time rule (no allocation, locks, I/O, logging or waiting on the audio thread) holds without exception.
- **Protocol:** only standard Mumble messages are used: `UserState` (moves, mutes, comment, positional context, as today), `PluginDataTransmission` (plugin data), and the requests for large comments and descriptions. No private extension, nothing required on the server. Works against any unmodified standard Mumble server; plugin data needs a server that relays it (Mumble server 1.4 or later).
- **Network access by Mumcord:** none new. Mumcord opens no connection for Mumble plugins. What a plugin does on the network by itself is outside Mumcord's control and covered by the warning.

## 7. Data & state model

| Entity | Field | Type | Rules/notes |
|---|---|---|---|
| App settings | `mumblePluginsAllowed` | boolean | Default `false` |
| Mumble plugin (new table) | `id` | text | Primary key; from file name (FR-19.12) |
| | `file_name`, `size` | text, integer | Of the installed library |
| | `sha256` | text | Approved fingerprint (FR-19.14) |
| | `approved_at` | timestamp | When the user approved this fingerprint |
| | `bundle_name`, `bundle_version` | text, optional | From `manifest.xml`, untrusted |
| | `reported_name`, `reported_version`, `author`, `description` | text, optional | Filled after first start, untrusted, capped |
| | `api_version` | text, optional | Interface version the plugin reports |
| | `enabled` | boolean | Default `false`; set to `false` after a crash (FR-19.54) |
| | `allow_act`, `allow_messages`, `allow_keyboard`, `allow_positional`, `allow_audio` | boolean | Default `false` |
| | `audio_confirmed` | boolean | FR-19.51e shown once |
| | `last_problem` | enum, optional | Crash, not responding, changed, cannot load, incompatible, audio too slow |
| Files | `<data>/mumble-plugins/<id>/<library>` | file | Only the install flow writes here |

Process model: one helper process per enabled plugin, started and supervised by Mumcord, ended when the plugin is disabled, removed or Mumcord quits. Helpers never outlive Mumcord. No data of a plugin itself is stored by Mumcord; a plugin that keeps files does so on its own.

```mermaid
flowchart TD
    A[File chosen or dropped] --> B[Read bytes: bundle rules, platform match,<br/>fingerprint, exported functions — nothing executed]
    B -- refused --> X[Clear message, nothing copied]
    B --> C[Consent dialog with fingerprint and abilities]
    C -- Cancel --> X
    C -- Install --> D[Copy to mumble-plugins/id, store approval]
    D --> E[Off, all switches off]
    E -- user turns on --> F{Fingerprint still the approved one?}
    F -- no --> G[Changed since you approved it]
    F -- yes --> H[Start helper process, initialise plugin]
    H --> I[Running]
    I -- helper ends or hangs --> J[Stopped after a crash / Not responding, enabled = off]
```

## 8. Technology & architecture

### 8.1 In-process or helper process (decision)

Where the plugin's code runs is the central decision. Both options, honestly:

| | In-process (as Game plugins and the official client do) | Helper process per plugin (**recommended**) |
|---|---|---|
| Plugin crashes | Mumcord crashes, the call drops | Only the helper ends; Mumcord and the call continue |
| Plugin hangs | Plugin thread stuck for good; API calls pile up | Helper is ended after 5 seconds |
| Plugin corrupts memory | Can corrupt Mumcord silently | Cannot touch Mumcord's memory |
| Mumcord's secrets (certificate key, passwords in memory) | Directly readable by the plugin | Not in the helper; a malicious plugin must attack the user's files instead, like any program |
| macOS code signing | The whole app must give up library validation to load unsigned libraries | Only the small helper carries that exception; the app stays strict |
| Crash reports | Plugin crashes show up as Mumcord crashes | Kept apart |
| Audio callbacks | Direct call, cheapest | Needs the shared buffer and budget of phase C; adds up to 10 ms |
| Build cost | Small: extend the existing host | Higher: a helper program, a message protocol for 38 functions and about 20 events, supervision, one more signed binary per platform. Estimated two to three times the work of phase A in-process |
| Is it a sandbox? | No | **No.** The plugin still has the user's full rights on the computer. The opt-in OS sandbox of section 18 (0.14.0) builds on the helper |

**Recommendation: helper process, one per plugin.** The product owner accepted that the plugins are unsandboxed; that does not mean a hobby plugin should be able to drop a call or read Mumcord's certificate key from memory. The helper is the difference between "a bad plugin breaks itself" and "a bad plugin breaks Mumcord", and it is the only way to honour the non-blocking audio rule in phase C without trusting third-party code. The extra cost is paid once, in phase A.

### 8.2 Building blocks

- **New crate `mumble-plugins`** (library): the C interface declarations (moved from and shared with `crates/positional/src/plugins/abi.rs`, completed for interface 1.0 to 1.2), bundle reading, the install store, the message protocol between Mumcord and helper, and the supervisor (start, watchdog, stop). Reason: keeps protocol handling, audio and UI separate and leaves `positional` small.
- **New helper program `mumcord-mumble-plugin-host`** (binary in the same crate): loads exactly one library, owns the plugin's main thread, translates between the C interface and the message protocol. It contains no network code and no Mumcord state.
- **Channel between Mumcord and helper:** a local, private channel created by Mumcord and handed to the helper at start (pipe or socket pair; no listening port, nothing reachable by other programs). Messages are length-prefixed and versioned; the Mumcord side treats everything from the helper as untrusted input (sizes capped, ids checked, FR-19.44 enforced here).
- **Engine integration:** a new engine module feeds session events to the supervisor and answers API calls from session state; actions go through the same engine commands the UI uses, so permissions, rate limits and UI updates behave identically. The UI talks only to Tauri commands (tauri-specta bindings), never to a helper.
- **Reading exported functions without loading** (FR-19.10): parse the library file's export table. Recommendation: the `object` crate, subject to the normal dependency and licence check.
- **Positional data from installed plugins** (FR-19.49) plugs into the existing `PositionSource` interface that Game plugins use.
- **macOS:** the helper is signed with the one entitlement that allows loading libraries not signed by Mumcord; the main app is not. **Windows:** the helper is signed like the app. **Linux:** the helper is shipped inside AppImage, deb, rpm and the AUR package next to the main binary.
- **No new audio dependency.** Phase C uses a pre-allocated shared buffer; details are fixed in the phase C task brief and must be reviewed against the audio thread rules before any code lands.

## 9. Non-functional requirements

- **Security (summary; details in section 4):**
  - Nothing is executed before per-file consent (FR-19.2); nothing loads from outside Mumcord's own folder (FR-19.3); a changed file needs new consent (FR-19.52).
  - Global opt-in off by default (FR-19.1); everything per plugin off by default (FR-19.15).
  - Crash, hang and memory faults of a plugin stay in its helper (FR-19.54, FR-19.55); Mumcord's secrets never enter the helper (FR-19.55a).
  - Mumcord's own plugin data ids cannot be sent or received by a Mumble plugin (FR-19.44, FR-19.45); plugins cannot exhaust the server's data limit for Mumcord (FR-19.46).
  - Everything a plugin or a bundle says about itself is untrusted text (FR-19.8, FR-19.22); everything the helper sends is untrusted input (section 8.2).
  - No network download path exists at all (FR-19.6, FR-19.57).
  - **Remaining risk, stated plainly:** a malicious Mumble plugin that the user approved can do on the computer whatever the user can, including reading Mumcord's data folder on disk. Mumcord's defence against that is the warning, the fingerprint and the user's judgement. TLS and server certificate checks are untouched.
- **Privacy:** a running plugin sees names, channels, comments and certificate hashes of the people on the user's servers; the consent dialog says so. Logs follow FR-19.70. No telemetry (FR-19.72).
- **Performance:** with the global switch off or no plugin enabled, no helper runs and there is no measurable cost. Per running plugin: one process, target under 20 MiB of memory for the helper itself; events are delivered within 100 ms; API calls answered within 10 ms in the normal case. Phase C budget per FR-19.51b.
- **Real-time audio:** the audio thread never calls, waits for or allocates for a plugin (FR-19.51a).
- **Compatibility:** plugin interface 1.0.x to 1.2.x; unmodified standard Mumble servers; Game plugins unchanged.
- **Platforms:** Linux (verified automatically), Windows and macOS (verified by the manual checklist in section 11.2). No mobile.
- **Accessibility and theming:** as in section 5.

## 10. Build, packaging & release

- One additional binary (`mumcord-mumble-plugin-host`) in every desktop package, signed on Windows and macOS, listed in the SBOM and third-party notices like the main binary. The updater replaces it together with the app.
- macOS: the helper's entitlement for loading foreign libraries is the only new entitlement; the notarisation run must pass with it. Risk noted in section 13.
- CHANGELOG entry under "Added" per phase, naming the phase's limits honestly (for example "audio features of Mumble plugins are not supported yet").
- User documentation: one page in `docs/` explaining the difference between Mumcord plugins and Mumble plugins, how to install one, what the fingerprint is for, and what Mumcord can and cannot protect against.
- Ships with milestone 0.11.0 (phase A at least); later phases may land in later milestones, each releasable on its own.

### 10.1 Test plugin and fixtures

A test plugin is built in the repository, next to the existing one (`crates/positional/examples/test_plugin.rs`): `crates/mumble-plugins/examples/test_mumble_plugin.rs`, built by `cargo test` as a native library for the platform it is built on, and packed into a `.mumble_plugin` bundle by a test helper. It is steered through environment variables and extra `mumcord_test_*` functions, like the existing one, and writes what it observed to a result file the tests read.

| Mode | Purpose |
|---|---|
| Normal | Records every event; calls every phase A function once after synchronisation and records the answers |
| Crash on event | Aborts the process inside `mumble_onUserAdded` for a user added after synchronisation |
| Hang | Never returns from `mumble_onChannelEntered` |
| Init fails / interface 2.0.0 | States "Cannot be loaded" and "Incompatible" |
| Actions | Calls every "Act for me" function |
| Messages | Sends data with an own id, with `mumcord.hello`, with `MUMCORD.p.dice`, oversized, and in a flood |
| Keys | Records key events |
| Positional | Delivers fixed positions like the existing test plugin |
| Update | Reports an update with a fixed address |
| Slow audio / audio gain | Phase C: sleeps 20 ms per frame; halves the microphone level |

Further fixtures: a bundle with a path-traversal entry, a bundle without a matching platform, a file that is not a library, and a second copy of the test plugin with one byte changed (fingerprint test). Setup: local mumble-server, one Mumcord client plus a second client where another user is needed. Never a public server.

## 11. Acceptance criteria

### 11.1 Automated on Linux (running client, in-repo test plugin, local test server)

Phase A:

- **AC-19.1** Fresh profile: Settings → Plugins shows "Mumble plugins" below "Mumcord plugins"; "Allow Mumble plugins" is off, install controls are disabled, no helper process exists.
- **AC-19.2** Turning the switch on shows the warning of FR-19.20; "Cancel" leaves it off; confirming enables the install controls.
- **AC-19.3** Installing the test bundle shows the consent dialog with file name, version, size and the correct SHA-256; "Install" is disabled until the checkbox is ticked; focus starts on "Cancel". While the dialog is open the test plugin's result file does not exist (nothing was executed).
- **AC-19.4** After install the plugin is listed as "Off" with the chip "Native · full access", all switches off; its library exists only under `<data>/mumble-plugins/`.
- **AC-19.5** Turning it on starts one helper process; the row shows "Running" with the reported name, version, author and description as plain text (a fixture name containing HTML is shown literally).
- **AC-19.6** Connect to the local server, let a second client join, move, talk and leave, add, rename and remove a channel → the result file lists the matching events in order (FR-19.31).
- **AC-19.7** The recorded answers of the phase A functions match the server state: own id, names, channel lists, users per channel, mute/deafen state, transmission mode, user and server hash, comment, channel description (FR-19.32).
- **AC-19.8** Functions of later phases return an error code and the plugin keeps running (FR-19.33).
- **AC-19.9** Crash mode: when the second client joins, the helper ends; Mumcord stays connected and the second client still hears the first; the row shows "Stopped after a crash" and its switch is off; after a Mumcord restart it is still off.
- **AC-19.10** Hang mode: within 10 seconds the row shows "Not responding", the helper process is gone, Mumcord stays responsive.
- **AC-19.11** Replace the installed library on disk with the one-byte-changed copy and restart → the plugin is not started, shows "Changed since you approved it"; approving it again starts it.
- **AC-19.12** Fixtures: path-traversal bundle, bundle without a Linux x64 entry, non-library file and interface 2.0.0 plugin are each refused or shown with the specified message; nothing is written outside `<data>/mumble-plugins/`.
- **AC-19.13** "Remove" deletes the folder and the stored record; turning "Allow Mumble plugins" off ends all helpers within 5 seconds; `--no-mumble-plugins` starts no helper.
- **AC-19.14** The existing Game plugins tests (AC-1.32, `e2e/specs/positional/positional.e2e.ts`) still pass unchanged; with the same id installed as a Mumble plugin, the Game plugins entry is shown as managed elsewhere and only one process has the library loaded (FR-19.62).
- **AC-19.15** Mumcord's log of the run contains the plugin id and states but no user name, channel name or comment of the test server (FR-19.70); a plugin log flood is cut to the limit (FR-19.37).
- **AC-19.16** Dark and light screenshots (section 5) are committed; an automated accessibility check of the group and both dialogs passes; the whole install flow works with the keyboard only.

Phase B:

- **AC-19.20** "Act for me" off: every action function returns an error and nothing changes on the server. On: mute, deafen, comment, move and transmit mode take effect, are visible in Mumcord's UI and on the second client.
- **AC-19.21** "Plugin messages" on, two Mumcord clients with the test plugin: data with the plugin's own id arrives at the other plugin; oversized data and an over-long id return the upstream error codes.
- **AC-19.22** Sending with `mumcord.hello` and `MUMCORD.p.dice` returns an error; the second client's packet inspector shows no such packet from the plugin; Mumcord features on both clients (hello handshake, a Mumcord plugin message) keep working.
- **AC-19.23** The second client sends real `mumcord.*` data → the test plugin's `mumble_onReceiveData` is never called for it. Data from a blocked user never reaches the plugin.
- **AC-19.24** Message flood: at most the allowed rate leaves the client; a screen-share start during the flood still succeeds.
- **AC-19.25** "Keyboard" on: simulated key presses arrive as key events; off: none arrive; none arrive while a password field has the focus.
- **AC-19.26** `playSample` with a fixture file is audible on the app's output and absent from what the second client receives.
- **AC-19.27** Settings: reading the seven keys returns the values set in Mumcord's settings; writing needs "Act for me" and shows in the settings UI.
- **AC-19.28** "Positional data" on with the positional mode and a simulated game: the settings show the plugin as delivering positions and positions are applied, as in AC-1.32.
- **AC-19.29** Update mode: the row shows "The plugin says an update is available" with the address as plain text; no network request leaves Mumcord for it.
- **AC-19.30** Installing a newer test plugin over the old one shows the update consent with old and new fingerprint.

Phase C:

- **AC-19.40** "Audio access" off: audio callbacks are never called. On (after its confirmation): the gain mode halves the level the second client receives.
- **AC-19.41** Slow-audio mode: the second client hears uninterrupted, unmodified audio; within 15 seconds the switch turns itself off and the row shows the "too slow" state.
- **AC-19.42** Audio benchmark with no audio plugin: the pipeline's timing and output are unchanged against the base branch; with the gain plugin the added delay is at most one frame.

### 11.2 Manual checklist for Windows and macOS (cannot be verified automatically by the team)

To be run by a person on Windows 10 or 11 (x64) and on macOS (Apple Silicon and, if available, Intel) before each phase is called done; results recorded in the pull request.

1. The installed app contains the helper; it is signed (Windows) and signed and notarised (macOS).
2. Build the in-repo test plugin on that system; install it through the file picker and by drag and drop; consent dialog and fingerprint are correct.
3. The plugin reaches "Running"; events arrive when a second client joins and talks.
4. Crash mode and hang mode leave Mumcord running and connected.
5. macOS: a library that is not signed by Mumcord loads in the helper; a library downloaded with a browser (quarantine flag) loads after install or shows a clear "Cannot be loaded" message — never a silent failure.
6. Windows: the virus scanner does not block the helper; a `.dll` that needs a missing system library shows "Cannot be loaded".
7. A bundle with only a Linux library is refused with the "no version for this computer" message.
8. Phase B: keyboard events arrive (macOS: only after the system's input monitoring permission; without it the switch says "Not available"); `playSample` is audible; a Game plugin still works.
9. Phase C: gain mode audible on the other side; slow mode switches itself off; no audible glitches in a five-minute call.
10. One real third-party plugin from section 11.3 installs and runs.

### 11.3 Compatibility targets

Checked manually once per phase, on Linux at least:

1. **The official game plugins and the `link` plugin** shipped with Mumble — as regression targets for FR-19.60 … FR-19.63.
2. **The example plugin from upstream's guide** (`docs/dev/plugins/CreatePlugin.md`) — the smallest real general plugin; phase A.
3. **A plugin built with the official C++ wrapper** `mumble-voip/mumble-plugin-cpp` (`docs/dev/plugins/LanguageBindings.md`) — proves that the common way of writing plugins works; phase A/B.
4. **A plugin built with the Rust bindings `mumble-sys`** (same document) — second toolchain; phase A/B.
5. **FGCom-mumble** (radio simulation for flight simulators) — to our knowledge the best-known general plugin; not confirmed by any upstream list; it relies on plugin data and audio callbacks, so it is the target for phases B and C.

Upstream publishes no list of popular third-party plugins; which further plugins matter to Mumcord's users is open question Q8.

## 12. Decision log

| Question | Decision | Note |
|---|---|---|
| Build it at all | Yes, including unsandboxed native code | Product owner, 2026-12-02 |
| Names | "Mumcord plugins" (sandboxed) and "Mumble plugins" (native, full access); chip "Native · full access" | Fixed wording everywhere |
| Where the code runs | One helper process per plugin | Section 8.1; protects Mumcord, is not a sandbox |
| OS sandbox for the helper | Opt-in per plugin, off by default; Landlock + seccomp, Job Object + low integrity, macOS sandbox profile, Capsicum; positional plugins keep reading game memory | Product owner, 0.14.0 (#981); section 18 |
| Interface versions | 1.0.x to 1.2.x, presented as Mumble 1.5.0 / interface 1.2.0 | As today; no legacy, no 2.x |
| API tiers | A: read-only + events · B: actions, data, keys, settings, positional, samples · C: audio | Each releasable alone |
| Never supported | Auto-download, repository, legacy and 32-bit plugins, plugin UI, mobile | Section 2.2 |
| Install | File picker or drop; single library or `.mumble_plugin`; own folder only | No network path |
| Consent | Global opt-in once, plus a dialog per file with checkbox, focus on Cancel | No "don't ask again" |
| Defaults | Everything off: global switch, each plugin, each permission | |
| Permissions | Five switches: act for me, plugin messages, keyboard, positional data, audio access | Honest controls, not a boundary |
| Trust | No signatures (none exist upstream); SHA-256 shown, stored, checked before each start | Changed file needs new consent |
| Updates | Never fetched; a plugin's own update report is shown as text | New file = new consent |
| Crash | Plugin stops, stays off until the user turns it on | No automatic restart |
| Audio callbacks | Not before phase C; then 2 ms budget, bypass on a miss, automatic switch-off | Audio thread never waits |
| Plugin data | `mumcord.` ids blocked in both directions; 1 message/s (burst 5) per plugin | Enforced on the Mumcord side |
| Settings place | Settings → Plugins, own group below Mumcord plugins | Game plugins stay under Gaming |
| Game plugins | Unchanged in phases A to C; no double loading; move into helpers is phase D | |
| Phase D (section 16) | Listed without loading; consent once per file and fingerprint; plugins enabled before the update carried over without a prompt; one helper per enabled Game plugin, only while positional audio is on; Beta badge stays | 2026-12-03 |
| Logging | Ids, versions, states only; plugin's own log text capped and marked | |

## 13. Open points & risks

Open questions, each with the default that building starts on:

- **Q1 – One helper per plugin or one for all?** Default: **one per plugin** (a crash is attributed exactly; costs a few MiB each).
- **Q2 – Should the global "Allow Mumble plugins" switch exist in addition to per-plugin consent?** Default: **yes** (one deliberate step before the first install; one switch to turn everything off).
- **Q3 – Which server is "the active connection" when several are connected?** Default: **the server selected in the window**; events of all connected servers are delivered with their own connection ids.
- **Q4 – Are "Act for me" and "Plugin messages" worth two extra switches?** Upstream has only keyboard and positional switches. Default: **yes, keep both**; they cost one click and make plugin actions and outgoing data a decision.
- **Q5 – Should a crashed plugin restart by itself?** Default: **no**.
- **Q6 – Phase C at all, and when?** Default: **build A and B first; start C only after B has shipped**, and only with the budget design of FR-19.51a … FR-19.51e.
- **Q7 – Move the existing Game plugins into helper processes (phase D)?** Today the Game plugins list opens every library found in Mumble's folders inside Mumcord when the list is shown (`crates/positional/src/plugins/mod.rs:3-6`, `:438-468`), which is weaker than the rules of this spec. Default: **yes, as phase D after phase B**, as its own small spec change; not part of phases A to C. **Settled by section 16.**
- **Q8 – Which third-party plugins matter to our users?** Default: **the five targets of section 11.3**; ask in the issue and the community before phase B and add what is named.
- **Q9 – Show a plugin's log lines in the UI?** Default: **no**, log file only.
- **Q10 – ARM bundles.** Upstream's manifest has no ARM value. Default: **follow upstream strictly** (single-library install on ARM) and raise it upstream rather than inventing a private value.
- **Q11 – FreeBSD.** Default: **not an acceptance target**; enabled if the helper builds there without extra work.

Risks:

- **macOS loading rules.** Notarisation with the helper's entitlement and loading quarantined, unsigned libraries may behave differently per macOS version. Mitigation: manual checklist items 1 and 5 early in phase A, before UI work.
- **Plugins that expect the official client's process** (for example its bundled libraries or window). They show "Cannot be loaded" or misbehave; Mumcord cannot fix that. Mitigation: compatibility targets, honest documentation.
- **Blocking API from plugin threads.** Upstream warns about deadlocks (`MumblePlugin.h:1238-1245`); the watchdog (FR-19.55) turns a deadlock into "Not responding" instead of a frozen app.
- **False sense of safety.** A helper process and permission switches can read like a sandbox. Mitigation: FR-19.20, FR-19.21, FR-19.23 and the wording rule in section 3; reviewers reject any text that suggests protection of the computer.
- **Anti-cheat.** Plugins that read game memory can be flagged by anti-cheat systems, as with Game plugins today; the existing notice is reused for "Positional data".
- **Audio phase.** One frame of added delay and the bypass behaviour may not suit every audio plugin. Accepted; the alternative would be third-party code on the audio thread.

## 14. Impact on the roadmap

- `specs/roadmap.md` lists this spec in the spec index. It is a standalone feature of milestone 0.11.0 (phase A), not an epic; phases B to D may follow in later milestones.
- Spec 01 (FR-1.42 (b), FR-1.43, AC-1.32) stays valid unchanged in phases A to C; phase D amends FR-1.42 (b) and AC-1.32 (section 16.10; notes in spec 01).
- Specs 06, 09 and 13 are untouched. Their UI gets the heading "Mumcord plugins" where it is missing (FR-19.73).

## 15. Implementation split

One fresh agent per task; every step ends verifiable in the running client on Linux. Feature branches start from `milestone/0.11.0`.

| Step | Task | Covers | Verifiable by |
|---|---|---|---|
| A1 | Crate `mumble-plugins`: complete interface declarations for 1.0 to 1.2, shared with `positional`; no behaviour change | FR-19.25, 19.26 | Existing Game plugin tests still green |
| A2 | Helper program and message protocol; supervisor with start, stop, watchdog, crash detection; test plugin (normal, crash, hang, init fails, 2.0.0) | FR-19.27 … 19.30, 19.54 … 19.55b | Crate tests: start, crash, hang |
| A3 | Install store: bundle reader, export inspection, fingerprint, folder, records, changed-file check; fixtures | FR-19.2, 19.3, 19.6 … 19.16, 19.52, 19.53 | Crate tests with fixtures |
| A4 | Engine module: events and the 21 read-only functions; log limits | FR-19.31 … 19.38, 19.70, 19.71 | Integration test against local server |
| A5 | Settings group, global switch, both dialogs, all phase A states, command-line switch, translations, screenshots | FR-19.1, 19.4, 19.5, 19.20 … 19.23, 19.73, 19.74, section 5 | AC-19.1 … 19.5, 19.16 |
| A6 | End-to-end tests, Game plugin coexistence, packaging of the helper on all platforms, docs page, CHANGELOG | FR-19.60 … 19.62, section 10 | AC-19.6 … 19.15; manual checklist 1 to 7 |
| B1 | "Act for me": action functions, settings read and write, limits | FR-19.40, 19.41, 19.48 | AC-19.20, 19.27 |
| B2 | "Plugin messages": send, receive, `mumcord.` guard both ways, rate limit, blocked users | FR-19.43 … 19.46 | AC-19.21 … 19.24 |
| B3 | "Keyboard" and `playSample` | FR-19.42, 19.47 | AC-19.25, 19.26 |
| B4 | "Positional data" from installed plugins as a position source | FR-19.49, 19.63 | AC-19.28 |
| B5 | Update notice and update install flow; UI switches, states, translations, screenshots | FR-19.56, 19.57 | AC-19.29, 19.30; manual checklist 8 |
| C1 | Audio bridge design note reviewed against the audio thread rules, then shared buffer, budget, bypass, automatic switch-off | FR-19.51a … 19.51d | AC-19.41, 19.42 |
| C2 | "Audio access" switch, confirmation, state, translations, screenshots | FR-19.51e | AC-19.40; manual checklist 9 |
| D | Game plugins move into helper processes; the in-process host is retired. Split into D1 … D3 | Section 16 | Section 16.11; AC-1.32 as amended |

## 16. Phase D: Game plugins in helper processes

> Amendment of 2026-12-03 for issue #869, written because the phase C builder stopped on three undefined points: consent for Game plugin files already on disk, a migration plan for current positional-audio users, and the conflict with AC-1.32. Base branch: `milestone/0.11.0` or the milestone the product owner assigns. Everything in sections 1 to 15 stays valid unless this section says otherwise. New requirement ids continue at `FR-19.80` and `AC-19.50`.

### 16.1 Why, and what changes for the user

Today the Game plugins list (Settings → Gaming) **opens every library it finds** in Mumcord's `plugins` folder and in the folders of an installed Mumble, inside the Mumcord process, the moment the list is shown (`crates/positional/src/plugins/mod.rs:337-361`, `PluginHost::list` at `:223`; the library is opened and `mumble_getName` and other functions are called in `library.rs:111-167`). Opening a library already runs its code. So a file nobody switched on runs inside Mumcord, and a crashing plugin takes Mumcord and the call down (`mod.rs:14-17`). That is weaker than everything sections 4.1 and 4.8 promise for Mumble plugins.

Phase D brings Game plugins up to the same rules, with as little friction as possible for the people who use positional audio today:

| | Today | After phase D |
|---|---|---|
| Showing the list | Every library found is loaded into Mumcord | Files are only read as data (name, folder, size, fingerprint, exported functions); nothing runs |
| Turning a plugin on | One click | One click plus a one-time confirmation for that exact file; afterwards one click as before |
| Plugins already turned on before the update | — | Keep working, no prompt (section 16.5) |
| Where the plugin runs | Inside Mumcord | In its own helper process (`mumcord-mumble-plugin-host`), only while positional audio is on |
| A plugin crashes or hangs | Mumcord crashes or freezes | Only the helper ends; Mumcord and the call continue |
| The plugin file changes | Loaded silently | Asks again (exception: protected Mumble install folders, FR-19.86) |
| Beta badge | Shown | Still shown (FR-19.99) |

### 16.2 Listing without loading (phase D1)

- **FR-19.80** The Game plugins scan keeps today's folders and order of precedence (`plugin_dirs`, `mod.rs:87-140`): Mumcord's own `<data>/plugins/` first, then the user's and the system's Mumble plugin folders. An id found in several folders is taken from the first, as today.
- **FR-19.81** For every file with the platform's library extension the scan reads, **without opening it as code** (the rule of FR-19.2): file name, id (FR-19.12 rule), folder, size, modification time, SHA-256 fingerprint and the exported `mumble_…` functions, using the existing inspector of the `mumble-plugins` crate (`crates/mumble-plugins/src/inspect.rs`). A file is listed as a Game plugin only if it exports the six mandatory functions (FR-19.10) **and** the three positional functions (`mumble_initPositionalData`, `mumble_fetchPositionalData`, `mumble_shutdownPositionalData`). Everything else is skipped, as today's "not positional" rule does (`library.rs:131-143`), but now without running it.
- **FR-19.82** Fingerprints are cached for the running session per path, size and modification time, so opening the list again does not re-read unchanged files. With 50 files of typical plugin size the list appears within 2 seconds on the first scan.
- **FR-19.83** **What the row shows before the plugin ever ran.** The name a plugin reports comes from calling `mumble_getName`, which means running it; there is no reliable way to read it from the file. So a row shows:
  - **never started with this fingerprint:** the id as its title (for example "gtav"), and below it the file name and the kind of folder ("Mumble installation", "Your Mumble folder", "Mumcord's game plugin folder"), plus the state "Needs your confirmation" while it has no approval;
  - **started at least once with this fingerprint:** the name and version the plugin reported (untrusted text, FR-19.22), with the file name and folder below. Name, version and interface version are stored with the approval (section 16.8) and shown from there while the plugin is off.

  Recommendation: **no built-in table of display names** for known upstream plugin files. Reason: Mumcord would be putting a trusted-looking game name on a file it has not checked, and any file called `gtav.dll` would get it. One click on a real plugin shows its real name forever after.
- **FR-19.84** "Incompatible" (other major interface version) can only be known by running the plugin. It is now detected in the helper at the first start (FR-19.25 rules) and stored with the approval, so the row then shows it while off as well.
- **FR-19.85** The rule of FR-19.62 is unchanged: an id that is installed as a Mumble plugin is shown as "Managed under Plugins → Mumble plugins" and never started from the Game plugins list.

### 16.3 Consent for Game plugin files (phase D1)

Decision for the product owner, with the recommendation in bold:

| Option | What the user does | Security | Verdict |
|---|---|---|---|
| **Once per file and fingerprint** | Confirms each plugin the first time they turn it on; again only if the file changes | Same rule as Mumble plugins (FR-19.14); a swapped file never runs silently | **Recommended** |
| One-time "trust Mumble's plugin folders" | One dialog, then every file there may run | A file that appears there later runs without anyone looking; the user's own Mumble folder can be written by any program of the user | Not recommended |
| Detect "official" bundled plugins and trust them | Nothing for official ones | Upstream signs nothing and Linux distributions build their own copies, so a list of known fingerprints would always be incomplete and outdated; matching by file name can be faked. It would also make Mumcord claim "verified" about code it never checked, which section 4.8 forbids | Not possible honestly |

**Recommendation: once per file and fingerprint, with one comfort rule for protected install folders (FR-19.86).** Most people use one to three Game plugins, so this costs one or two clicks once, and it is the same rule users already meet for Mumble plugins.

- **FR-19.86** **Consent rule.** Turning on a Game plugin whose current file has no approval (id and SHA-256, as FR-19.14) opens the Game plugin consent dialog (FR-19.88). Nothing is opened as code before the user confirms. An approval stays valid while the file's fingerprint is unchanged.
- **FR-19.87** **Changed file.** If an approved plugin's fingerprint changes:
  - in a **user-writable** folder (Mumcord's own folder, the user's Mumble folder, or any install folder the user can write to): the plugin is not started and shows "Changed since you approved it" (as FR-19.52) until the user confirms again or turns it off;
  - in a **protected Mumble install folder** — the operating system's own access check says the current user can write neither the file nor its folder, and Mumcord itself does not run with administrator or root rights: the approval moves to the new fingerprint automatically, the change is logged (id, old and new fingerprint, first 16 characters each) and the row shows "Updated by your Mumble installation" until the next start. Reason: only someone with administrator rights (in practice the package manager or Mumble's installer updating Mumble) can replace that file, and such a person can already change anything on the computer, including Mumcord itself; asking the user after every Mumble update would only teach them to click "confirm" without reading.
  - Typical result: Linux packages (`/usr/lib/mumble/plugins`) and Windows (`Program Files\Mumble`) count as protected; on macOS `/Applications/Mumble.app` is usually writable by an administrator user without a password prompt and therefore counts as user-writable.
- **FR-19.88** **Game plugin consent dialog** (English source; translated per FR-19.74 and marked for the priority quality pass like the other warnings). Default focus on "Cancel"; "Turn on" is disabled until the checkbox is ticked; no "don't ask again".

```text
Turn on the game plugin "<id>"?

File          <file name>
Folder        <folder>   (<Mumble installation, protected | Your Mumble folder | Mumcord's game plugin folder>)
Size          <size>
Fingerprint   3F9A 12C4 … 8B01   [Show full] [Copy]

Game plugins are programs written for the official Mumble client. They
are not sandboxed: this one can do anything a program you install can do.
Mumcord runs it in a separate helper process and only hands it the list of
running programs, so it can find its game and read your position in it.

Some anti-cheat systems flag plugins that read game memory.

[ ] I trust where this file came from

[ Cancel ]                                             [ Turn on ]
```

- **FR-19.89** Game plugins get exactly today's interface and nothing more: the lifecycle and positional functions listed in section 1.1, and a Mumble API table on which every function answers with an error (as `abi.rs` does today). They receive no server, user or channel events and no permission switches. That is why the dialog can truthfully say what Mumcord hands them, and why it is shorter than the Mumble plugin dialog of FR-19.21.
- **FR-19.90** Game plugins do **not** depend on the global "Allow Mumble plugins" switch (FR-19.1). Reason: positional-audio users never turned that switch on, and tying Game plugins to it would switch their plugins off with the update. The command-line switch `--no-mumble-plugins` (FR-19.4) does stop Game plugins too in phase D: it is the emergency "start without any native plugin" switch for troubleshooting.

### 16.4 Running in helper processes (phase D2)

- **FR-19.91** Every enabled, approved Game plugin runs in its **own** helper process (`mumcord-mumble-plugin-host`, section 8.2), started by the existing supervisor (`crates/mumble-plugins/src/supervisor.rs`). The helper is started only while the plugin is enabled **and** positional audio is on. When positional audio is turned off, the plugin stops reading the game within 1 second (today's rule, `mod.rs:11-12`) and its helper ends within 5 seconds. When positional audio is off, no Game plugin helper runs.
- **FR-19.92** The first time a plugin is turned on with a new fingerprint, its helper is started once even if positional audio is off, to read name, version and interface version (FR-19.83, FR-19.84), and ended right after.
- **FR-19.93** Positions flow through the path phase B built for installed Mumble plugins (FR-19.49): same polling rhythm (every 20 ms while the game is found, a search with the running programs every 2 seconds), same `PositionSource` interface, same status display. There is one helper-based position path for both kinds of plugin, not two.
- **FR-19.94** **Crash containment** follows FR-19.54, FR-19.55 and FR-19.55b exactly: a helper that ends unexpectedly or does not answer for 5 seconds is ended, the row shows "Stopped after a crash" or "Not responding", the plugin is removed from the enabled list, the voice connection is not interrupted, and the next position source (for example Mumble Link) takes over under the rules of FR-19.63. Nothing restarts by itself (Q5). Helper crashes never reach Mumcord's crash reporting.
- **FR-19.95** The helper of a Game plugin holds no Mumcord secrets and inherits nothing but its channel (FR-19.55a).
- **FR-19.96** The in-process host is **retired**: `crates/positional/src/plugins/library.rs` and the plugin host thread go away; after phase D no code path in the Mumcord process opens a Game plugin library. `crates/positional` keeps Mumble Link, the folder list and the list of running programs (`processes.rs`), which the supervisor hands to the helper.
- **FR-19.97** **One helper per plugin, not one shared helper** (performance decision):

| | One helper per Game plugin (**recommended**) | One shared helper for all Game plugins |
|---|---|---|
| Memory | Up to about 20 MiB per enabled plugin (section 9 target); most users enable one to three | About 20 MiB plus the plugins |
| Processes when positional audio is off | None | None |
| A plugin crashes | Only that plugin stops; the crash is attributed exactly | All Game plugins stop; which one crashed is unclear |
| Build cost | None new: the helper already runs one plugin | A new multi-plugin mode in the helper and protocol |

  Recommendation: one per plugin. The memory difference matters only for someone who turns on many plugins at once, and no helper runs at all while positional audio is off.
- **FR-19.98** Platforms: the helper is already packaged and signed for every desktop platform (section 10). On macOS it carries the entitlement for loading libraries not signed by Mumcord, so plugins from `Mumble.app` load in it; the main app needs nothing new.
- **FR-19.99** **Beta badge stays.** The Game plugins group keeps its Beta badge and its row in the Beta features card (`GamePluginsGroup.tsx:79`, `BetaFeaturesCard.tsx`), as spec 25 FR-25.41 and #982 say. Phase D is a precondition for Game plugins leaving Beta, not the decision; that decision is taken separately under spec 25's criteria after phase D has shipped.

### 16.5 Migration of current users (phase D3)

Decision for the product owner, with the recommendation in bold:

| Option | What existing users see | Security |
|---|---|---|
| **Carry over plugins that were on** | Nothing breaks: plugins they had on keep delivering positions, now in a helper; one information line explains the change | The user already chose exactly this plugin; its code already ran inside Mumcord with more reach than the helper gives it |
| Ask once per enabled plugin | Positional audio silently stops in their next game until they find the setting and confirm | No information gain: the user cannot judge the file better now than when they turned it on; it teaches clicking through warnings |
| Turn everything off | Same silent break, worse | — |

**Recommendation: carry over.** It is strictly safer than today on the day of the update (the plugin moves out of Mumcord, and its fingerprint is pinned from then on) and causes no break. The one weakness — a file swapped before the update is carried over — is not new: that file would run today anyway.

- **FR-19.100** On the first start of a version with phase D, once: for every id in the stored list of enabled Game plugins (`enabled_plugins`, `crates/store/src/settings.rs:869-870`) whose file is found under the rules of FR-19.80, Mumcord stores an approval for the file's current fingerprint with the origin "carried over" and keeps the plugin enabled. No dialog is shown. The migration is a new database migration step appended after the existing ones and runs exactly once.
- **FR-19.101** Not carried over: plugins that were listed but off, files that appear later, and enabled ids whose file is not found at migration time. These stay or become "Needs your confirmation" and follow FR-19.86.
- **FR-19.102** A carried-over plugin that is **incompatible** or fails to start shows its state as before; nothing else changes for it.
- **FR-19.103** After the migration the Game plugins group shows a one-time information line, closed with "Got it" and never shown again: "Game plugins now run in their own helper process, so a faulty plugin can no longer close Mumcord. Plugins you had turned on keep working. New plugin files, and files that change, ask for your confirmation first." It is shown only to users who had at least one Game plugin enabled. The CHANGELOG entry (under "Changed") says the same.

### 16.6 UI

The group stays where it is (Settings → Gaming) with its structure (`GamePluginsGroup.tsx:61-104`). Changes:

- Row title and second line as in FR-19.83. The second line shows file name and folder kind, so two plugins with similar ids can be told apart.
- New states, each with its own screen-reader text: "Needs your confirmation", "Changed since you approved it", "Updated by your Mumble installation", "Stopped after a crash", "Not responding", "Cannot be loaded" (missing system libraries, wrong format, `mumble_init` failed); existing: "Incompatible", "Delivering positions", "Managed under Plugins → Mumble plugins".
- A details area per row, like the Mumble plugins group: full fingerprint with "Copy", folder path, approval origin ("You confirmed this file", "Carried over from before the update", "Updated by your Mumble installation").
- The consent dialog of FR-19.88 and the information line of FR-19.103. Dialog rules of section 5 apply (focus trap, Escape, focus returns to the switch).
- Beta badge, anti-cheat notice and the hint pointing to Mumble plugins stay.
- Dark and light screenshots of the list in every new state, the dialog and the information line go to `docs/images/screenshots/` with the UI pull request. All new strings in every shipped locale (FR-19.74).

### 16.7 Logging and privacy

FR-19.70 to FR-19.72 apply to Game plugins: log lines name id, fingerprint (first 16 characters), state changes, error codes and counters. Folder paths are logged without the user's home path (shown as `~`). No game positions or program lists are logged.

### 16.8 Data

| Entity | Field | Type | Rules/notes |
|---|---|---|---|
| Game plugin approval (new table) | `id` | text | Primary key; FR-19.12 rule |
| | `path` | text | File the approval was given for |
| | `sha256` | text | Approved fingerprint |
| | `origin` | enum | `confirmed`, `carried_over`, `followed_protected_update` |
| | `approved_at` | timestamp | |
| | `reported_name`, `reported_version`, `api_version` | text, optional | From the first start with this fingerprint; untrusted, capped (FR-19.22) |
| | `last_problem` | enum, optional | Incompatible, cannot load, crash, not responding |
| App settings | `enabled_plugins` | list of ids | Unchanged meaning: which Game plugins the user turned on |
| App settings | `game_plugins_notice_seen` | boolean | FR-19.103 |

Removing a Game plugin file from disk removes nothing stored; if the same bytes come back, the approval still fits.

### 16.9 Testing

The in-repo Game test plugin (`crates/positional/examples/test_plugin.rs`) gains modes: **load marker** (writes a file from a load-time initialiser, so any loading — not just calling — is visible), **crash in fetch** and **hang in fetch**. Because the helper's environment is an allow-list (FR-19.55a, `crates/mumble-plugins/src/spawn.rs:102`), the test plugin reads its settings, including the game name today taken from `MUMCORD_TEST_PLUGIN_GAME`, from a configuration file next to its library instead of the environment; the allow-list is not widened for tests.

**Automated on Linux** (running client, local test server, test plugin in Mumcord's own `plugins` folder):

- **AC-19.50** Opening Settings → Gaming lists the test plugin under its id with file name and folder kind and the state "Needs your confirmation"; the load-marker file does not exist and no helper process runs.
- **AC-19.51** Turning it on opens the dialog of FR-19.88 with correct file name, folder, size and SHA-256; focus starts on "Cancel"; "Turn on" is disabled until the checkbox is ticked; "Cancel" leaves it off with no marker file.
- **AC-19.52** After confirming, with positional audio on and the simulated game running: one helper process runs the plugin; the row title becomes the reported name and the row shows "Delivering positions"; positions are applied (the amended AC-1.32). At no moment of the whole test run does the Mumcord process have the library mapped (checked in `/proc/<pid>/maps`).
- **AC-19.53** Restart: the plugin is on again without a dialog; while turned off, the row keeps showing the reported name.
- **AC-19.54** Turning positional audio off ends the helper within 5 seconds; turning it on starts it again.
- **AC-19.55** One byte of the file changed and Mumcord restarted: "Changed since you approved it", the plugin does not start; confirming again starts it.
- **AC-19.56** Crash-in-fetch mode: Mumcord stays connected and a second client still hears the first; the row shows "Stopped after a crash", the switch is off, and stays off after a restart; with a bot feeding Mumble Link, the position source falls back to Mumble Link. Hang-in-fetch mode: "Not responding" within 10 seconds, helper gone, Mumcord responsive.
- **AC-19.57** Migration: a profile written by the previous release with the test plugin enabled and a second test plugin copy present but off. First start of the new version: no dialog, the first plugin delivers positions from a helper, the information line is shown once; the second needs confirmation. A second start shows no information line.
- **AC-19.58** The protected-folder rule (FR-19.87) is covered by crate tests with the access check replaced by a test double: a changed fingerprint follows automatically only when "not writable by the user" and "not running as administrator" are both true. (E2E cannot create root-owned folders without elevated rights.)
- **AC-19.59** `--no-mumble-plugins` starts no Game plugin helper; FR-19.62 still holds (AC-19.14's second half); the Beta badge is shown; the log contains no user, channel or program names; dark and light screenshots are committed and the automated accessibility check of the group and dialog passes.

**Manual checklist for Windows and macOS** (added to section 11.2, run per release of phase D):

1. A plugin from the official Mumble install (`Program Files\Mumble` on Windows; `Mumble.app` on macOS) is listed without loading, asks once, then delivers positions in a real game or the test harness from its helper.
2. Windows: after a Mumble update in `Program Files` the plugin keeps working with "Updated by your Mumble installation". macOS: after a Mumble update the plugin asks again (folder is user-writable).
3. Upgrade from the previous Mumcord release with a Game plugin enabled: positions keep working without a prompt.
4. Crash and hang modes of the test plugin leave Mumcord running and connected.
5. Linux, manually once: a plugin from the distribution's Mumble package, then a package update, behaves as Windows in item 2.

The official game plugins and the `link` plugin of section 11.3, target 1, are the regression targets.

### 16.10 Amended requirements in other specs

- **Spec 01, FR-1.42 (b):** official Mumble game plugins run in helper processes after a one-time confirmation per file; see the note there.
- **Spec 01, AC-1.32**, amended: the plugin is listed under its file-derived id before it is turned on (the library is not loaded), turning it on asks for confirmation once, and after confirmation the settings show the plugin's reported name as active and positions are applied, with the plugin in a helper process. The E2E test (`e2e/specs/positional/positional.e2e.ts:225`) finds the switch by the id `test_plugin` instead of the reported name before enabling, confirms the dialog, then expects the reported name "Mumcord Test Game" as today.
- **AC-19.14** ("Game plugins tests still pass unchanged") applies to phases A to C; from phase D on, the amended AC-1.32 applies.
- **FR-19.60** ("same in-process host") applies to phases A to C only; phase D replaces it with section 16.

### 16.11 Phasing

Each step is a fresh task, verifiable in the running client on Linux. **D1, D2 and D3 ship in the same release**: D1 alone would ask existing users to confirm plugins they already use, and no release may break positional audio for them.

| Step | Task | Covers | Verifiable by |
|---|---|---|---|
| D1 | Scan by reading files only (inspector, fingerprint cache); approval table; consent dialog; changed-file and protected-folder rules; new row layout and states; translations; screenshots. Plugins still run in-process after consent in this step | FR-19.80 … 19.90 | AC-19.50, 19.51, 19.55, 19.58 |
| D2 | Game plugins started through the supervisor in helpers, only while positional audio is on; positions through the FR-19.49 path; crash and hang handling; in-process host removed; test plugin modes and configuration file | FR-19.91 … 19.99 | AC-19.52 … 19.54, 19.56, 19.59; amended AC-1.32 |
| D3 | One-time migration, information line, CHANGELOG, docs page update, manual checklist | FR-19.100 … 19.103 | AC-19.57; manual checklist of 16.9 |

### 16.12 Open questions (defaults are what building starts on)

- **QD1 – Built-in display names for known upstream plugin files?** Default: **no** (FR-19.83).
- **QD2 – Follow fingerprint changes automatically in protected Mumble install folders?** Default: **yes** (FR-19.87); macOS normally does not qualify.
- **QD3 – Should Game plugins require "Allow Mumble plugins"?** Default: **no** (FR-19.90).
- **QD4 – Does `--no-mumble-plugins` also stop Game plugins?** Default: **yes** (FR-19.90).
- **QD5 – One helper per Game plugin or one shared?** Default: **one per plugin** (FR-19.97).
- **QD6 – Carry over plugins that were enabled before the update without a prompt?** Default: **yes**; plugins that were off are not carried over (FR-19.100, FR-19.101).
- **QD7 – Restart a crashed Game plugin by itself, for example when the game starts again?** Default: **no**, as Q5.
- **QD8 – Do Game plugins leave Beta with phase D?** Default: **no**; separate decision under spec 25 after phase D has shipped (FR-19.99).

## 17. Key presses for Mumble plugins (issue #980)

### 17.1 Why, and what changes for the user

Phase B built the "Keyboard" switch, the rule that nothing is delivered while a password field has the focus, and the path to `mumble_onKeyEvent` (FR-19.47, AC-19.25). It had no source of key presses, so the switch shows "Not available on this system" on every system. Issue #980 asks how plugins that need key presses get them.

A source that sees every key press on the whole system is a keylogger. The issue lists four options: keys only while the Mumcord window has the focus (1), only keys a plugin registers (2), all keys system-wide (3), or leaving it out (4).

**What the official Mumble client does** (upstream `src/mumble/PluginManager.cpp`, `PluginManager::eventFilter` and `on_keyEvent`; `src/mumble/API_v_1_x_x.cpp`, `qtKeyCodeToAPIKeyCode`): it installs an event filter on its own Qt application and hands the key presses and releases that reach **its own windows** to the plugins, without auto-repeats, converted to upstream's key codes. Mumble has never sent system-wide key presses to plugins. A plugin written for Mumble therefore expects key events only while Mumble is the window in front.

**Decision (product-owner default for this task, 2026-12-05): option 1, which is upstream's behaviour.** It is the safest option that still delivers what Mumble plugins were written for: Mumcord never watches keys outside its own window, needs no system permission on any platform, and works the same on Linux (X11 and Wayland), Windows and macOS. Option 3 would make Mumcord a system-wide keylogger to give plugins more than Mumble ever gave them; option 2 is not part of the Mumble API, so no existing plugin would use it; option 4 would leave a working, safe path unused.

For the user: with "Keyboard" on and the plugin running, the plugin is told about keys pressed while the Mumcord main window is in front and no Mumcord text field has the focus. A chip in the user panel shows this the whole time.

### 17.2 Requirements

- **FR-19.104** **Key source.** Key presses and releases come from Mumcord's own main window only: the keyboard events its web view receives. Mumcord adds no system-wide key listener, keyboard hook, event tap, input-device access or OS permission request for this feature. Keys pressed while another program, another Mumcord window (pop-outs, plugin windows) or no window of Mumcord is in front are never delivered.
- **FR-19.105** **When keys are delivered.** A key event reaches a plugin only while all of these hold:
  - the plugin runs and its "Keyboard" switch is on (FR-19.47; the switch is off after install and stays revocable at any time, section 3);
  - the global switch "Allow Mumble plugins" is on and Mumcord was not started with `--no-mumble-plugins` (FR-19.1, FR-19.4), which already follows from "the plugin runs";
  - the event is not an auto-repeat (upstream skips them too) and not part of a text composition (input method);
  - **no Mumcord text field has the focus**: no text-like `input` (every type except checkbox, radio, button, submit, reset, range, colour, file and image), no `textarea`, no `select`, no editable content. This covers the chat composer, search fields, server and password fields and every dialog. It is stricter than upstream, which also delivers keys typed into its chat box. The existing password-field rule of FR-19.47 stays as a second guard in the engine.
- **FR-19.106** **Key codes.** Mumcord converts the key the way upstream does (`qtKeyCodeToAPIKeyCode`, upstream `plugins/MumblePlugin.h:276 ff.`): the key's meaning in the active keyboard layout, not its position. Letters are sent as the upper-case letter's code; the printable ASCII characters upstream lists, the space and the degree sign as their character code; Escape, Tab, Backspace, Enter, Delete, Print, Home, End, the four arrows, Page Up and Page Down, Shift, Control, Alt, AltGr, Caps Lock, Num Lock, Scroll Lock as upstream's named codes; the Windows/Super/Command key as `MUMBLE_KC_SUPER`; F1 to F19 as `MUMBLE_KC_F1` … `MUMBLE_KC_F19`. Keys upstream does not map (for example F20 and above, media keys, the grave accent) are not sent at all, instead of upstream's `MUMBLE_KC_INVALID`, so a plugin learns nothing it cannot use.
- **FR-19.107** **Indicator.** While at least one running plugin has "Keyboard" on, the user panel's status strip shows a keyboard chip, whether or not a server is connected. Its accessible name and tooltip read "Mumble plugins receive your key presses: <names>" with the plugins' names (untrusted text, rendered as plain text, FR-19.22). Activating it opens Settings → Plugins at the Mumble plugins group, where each switch can be turned off. The chip is shown exactly while keys are being forwarded; it disappears within 1 second after the last such plugin is turned off, stopped or crashed. Turning the chip on is announced through the strip's existing polite live region.
- **FR-19.108** **Switch texts.** "Keyboard" is no longer shown as "Not available on this system". Its hint reads: "Be told about keys you press while the Mumcord window is in front. Never while you type in a Mumcord text field." The consent dialog's ability list keeps the word "keyboard".
- **FR-19.109** **Cost and threads.** Forwarding a key is one call from the main window to the backend; the backend hands it to the plugin helpers without waiting (as FR-19.47's `key_event` does today). No key handling runs on the audio thread. While no running plugin has "Keyboard" on, the main window has no key listener for this feature at all.
- **FR-19.110** **Privacy.** FR-19.70 applies: no log line, crash report or diagnostic contains key codes or key names. The chip and the settings never show which keys were sent.

### 17.3 What works per platform

| Platform | Keys delivered | OS permission |
|---|---|---|
| Linux X11 | While the Mumcord main window is in front | None |
| Linux Wayland | Same; the compositor delivers keys to the focused window as usual | None |
| Windows | While the Mumcord main window is in front | None |
| macOS | While the Mumcord main window is in front | None (no Input Monitoring or Accessibility request) |

Game plugins that need key presses while the game is in front are not served by this, exactly as in the official Mumble client. If a concrete, widely used plugin needs system-wide keys, that is a new decision (option 3 of the issue) with its own spec section.

### 17.4 Acceptance criteria

- **AC-19.60** With the in-repo test plugin running and "Keyboard" on: keys pressed in the main window with no text field focused arrive as `onKeyEvent` with upstream's codes for a letter (press and release), a digit, Escape and F5; an auto-repeat arrives once.
- **AC-19.61** Keys typed into the chat composer, the channel search and a password field arrive at no plugin.
- **AC-19.62** With "Keyboard" off, or the plugin stopped, no key arrives, and the main window has no key listener for this feature.
- **AC-19.63** The keyboard chip is shown in the user panel exactly while a running plugin has "Keyboard" on, names the plugin in its accessible name, and opens the Mumble plugins settings when activated; dark and light screenshots of the chip and of the switch with its new hint are committed.
- **AC-19.64** Unit tests cover the key-code conversion (every mapped key, letters in both cases, unmapped keys dropped) and the text-field rule (every input type, `textarea`, `select`, editable content).
- **AC-19.65** The log of a run that sent key events contains no key codes or key names.

### 17.5 Amended requirements

- **FR-19.47**: the sentence "from the same key source Mumcord already uses for global hotkeys and push-to-talk" is replaced by FR-19.104; "Not available on this system" is no longer shown (FR-19.108).
- **AC-19.25** is covered by AC-19.60 to AC-19.62.
- **Section 3, table row "Keyboard"**: "Being told about every key press and release while Mumcord runs" now means the key presses and releases in Mumcord's main window outside text fields (FR-19.105).
- **Section 11.2, manual checklist item 8**: keyboard events arrive on Windows and macOS while the Mumcord window is in front, with no system permission asked for.

### 17.6 Open questions (defaults are what building starts on)

- **QK1 – System-wide keys (option 3)?** Default: **no**; only if a concrete, widely used plugin needs it.
- **QK2 – Deliver keys typed into Mumcord's chat, as upstream does?** Default: **no**; no keys while any Mumcord text field has the focus (FR-19.105).
- **QK3 – Keys from other Mumcord windows (pop-outs)?** Default: **no**; main window only (FR-19.104).

## 18. Opt-in OS sandbox for plugin helpers (issue #981)

### 18.1 Why, and what changes for the user

Since 0.11.0 every Mumble plugin runs in a helper process of its own (section 8.1). That protects Mumcord, not the computer: the plugin can read and write the user's files, open network connections and start programs. Issue #981 asks to restrict the helper with the operating system's sandbox.

**Decision (product owner, 0.14.0): opt-in.** The sandbox is off by default and switched on per plugin in that plugin's details. While it is on, the helper may do only what the plugin host needs: no file access beyond what loading the plugin requires, no network, no starting programs. A plugin with "Positional data" keeps reading the game's memory the way it does today (`process_vm_readv`, `ReadProcessMemory`, `task_for_pid`). The settings show per plugin whether the sandbox is on and what it blocks on this computer; a plugin that fails while the sandbox is on gets a clear message.

What a system can enforce differs, and the reading of game memory needs some doors left open. The settings therefore never show a fixed promise: they show what the sandbox blocks on this computer with the plugin's current switches.

### 18.2 Requirements

- **FR-19.111** **Switch.** Each installed Mumble plugin has a switch "Run in a sandbox" in its details, off after install. A new file of the same plugin (FR-19.52, "keep settings" or not) keeps the choice, because turning it off silently would weaken the protection. The switch is stored per plugin (`mumble_plugin.sandbox`, migration v45).
- **FR-19.112** **When it is set up.** The helper restricts itself after it received the start message and before the plugin's library is loaded, before its reader thread exists, so nothing of the plugin ever runs outside the sandbox. FreeBSD is the one exception (FR-19.115). If a sandbox that was asked for cannot be set up, the helper does not load the library and reports the failure; the plugin shows "Cannot be loaded". A helper that starts a plugin without confirming the requested sandbox is a protocol error (protocol version 4).
- **FR-19.113** **Changing it.** Switching the sandbox on or off starts a running plugin again. With the sandbox on, switching "Positional data" also starts it again, because reading game memory is allowed or forbidden when the sandbox is set up.
- **FR-19.114** **What is blocked, per system.**

| System | Without "Positional data" | With "Positional data" |
|---|---|---|
| Linux | Landlock: reading and changing files outside the system libraries and the plugin's folder. seccomp: network sockets, starting programs (`execve`), opening any file for writing (relative to any folder, so `..` and links do not get around it), `io_uring`, reading or writing other processes (`ptrace`, `process_vm_readv`, `process_vm_writev`). | seccomp only: network, starting programs, changing files, `ptrace`, `process_vm_writev`. Reading files stays possible, because Landlock forbids reading the memory of any process outside the sandbox, which would break positional data. |
| Linux without Landlock | As with "Positional data"; the settings say that this kernel has no Landlock | Same |
| Windows | A Job Object that allows no second process (no starting programs) and the helper's token lowered to low integrity (no changes to the user's files and registry). The network is not blocked: that needs an AppContainer, which also forbids `ReadProcessMemory` on games. | The Job Object only: low integrity forbids `ReadProcessMemory` on a game of medium integrity. |
| macOS | A sandbox profile for the helper (`sandbox_init`): no network, no starting programs, no changes to files, no reading of the home folder except the plugin's folder. `task_for_pid` stays allowed. | Same |
| FreeBSD | Capsicum capability mode: no opening of files by path, no network, no starting programs. | Not restricted: capability mode forbids reading another process's memory. The settings say so. |

- **FR-19.115** **FreeBSD order.** Capability mode forbids opening files by path, which loading a library needs. On FreeBSD the helper enters it right after the library is loaded and before the first plugin function (`mumble_setMumbleInfo`) is called; the library's own initialisers run before it.
- **FR-19.116** **Blocked means failing, not ending.** A blocked call fails with an error the plugin sees (`EPERM` on Linux); the helper is never ended for it. The audio exchange file of phase C keeps working inside the sandbox: on Linux, macOS and FreeBSD Mumcord opens the file and hands it to the helper as an open descriptor over a second socket of the channel (`SCM_RIGHTS`), so the sandbox needs no folder the helper may write to. On Windows Mumcord opens the file and duplicates the handle into the helper process (`DuplicateHandle`) and names the handle in the call, because the helper's low-integrity token cannot open the file in `%TEMP%` for writing (#1095).
- **FR-19.117** **Never on the audio thread.** The sandbox is set up once in the helper before the plugin loads. Mumcord's audio threads and the plugin's audio thread are not involved.
- **FR-19.118** **Settings.** Below the permission switches, a group "Sandbox" with the switch "Run in a sandbox" and its hint. Off: "Off: the plugin can do anything a program you install can do." On: a list of what the sandbox blocks on this computer and a list of what it does not block, from the running helper's report or, while the plugin is not running, from what the sandbox will block with the current switches; plus the reason when it blocks less (no Landlock, positional data, no sandbox on this system). The row's chip reads "Native · sandboxed" instead of "Native · full access" while the sandbox is on (amends FR-19.23).
- **FR-19.119** **Failure message.** When a plugin with the sandbox on is "Cannot be loaded", "Stopped after a crash" or "Not responding", its row shows, without opening the details: "The sandbox may have blocked something this plugin needs. Turn the sandbox off in Details to try without it." The plugin's switch is described by that text as well.
- **FR-19.120** **Accessibility and texts.** The switch has a visible label and is described by its hint and by the current lists; the lists are plain lists. All new texts exist in every language Mumcord ships.

### 18.3 Acceptance criteria

- **AC-19.66** (Linux, automated, `crates/mumble-plugins/tests/plugin_process.rs`) The in-repo test plugin in mode `sandbox_probe` tries to read a file outside its folder, create a file, open a network socket, start `/bin/sh`, read the memory of a stand-in game process, and create files outside the audio exchange folder through every folder descriptor it has, with a `..` path and through a link in that folder. Without the sandbox everything works; with it (no "Positional data") everything is blocked (reading only where Landlock exists); with it and "Positional data" the game memory is still read, while writing, network and starting programs stay blocked.
- **AC-19.67** (Linux, automated) A sandboxed plugin's audio callbacks still change the audio (phase C).
- **AC-19.68** (UI tests) The switch is off by default, turns on and off, the chip changes, the lists match what the backend reports, the reason is shown, and the failure message appears only for a failed plugin with the sandbox on; no accessibility violations.
- **AC-19.69** (manual, Windows) With the sandbox on and "Positional data" off, a plugin cannot start a program or write into the user's documents; with "Positional data" on, a positional plugin (e.g. the official game plugins built as Mumble plugins) still delivers positions; the settings list the network as not blocked.
- **AC-19.70** (manual, macOS) With the sandbox on, a plugin cannot open network connections, start programs or read files in the home folder outside its own; a positional plugin still delivers positions.

### 18.4 Amended requirements

- **Section 1, names table; section 2.2 "Any sandbox promise"; section 8.1 "Is it a sandbox?"**: the helper is still not a sandbox by itself; the opt-in OS sandbox of this section is the only restriction Mumcord states, and only as far as the settings list it.
- **FR-19.23**: the chip reads "Native · sandboxed" while the plugin's sandbox is on.
- **Section 13, risk "False sense of safety"**: the lists of FR-19.118 come from what the system enforces and name what stays open, so the sandbox never reads as more than it is.

### 18.5 Open questions (defaults are what building starts on)

- **QS1 – Sandbox on by default?** Default: **no** (product owner, 0.14.0).
- **QS2 – Windows network block?** Default: **no**; an AppContainer would block it but also forbid `ReadProcessMemory` and needs file permissions granted per plugin. Revisit if a plugin misuses the network.
- **QS3 – Report each blocked call?** Default: **no**; the failure message of FR-19.119 names the sandbox as a possible cause.
