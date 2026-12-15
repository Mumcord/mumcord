<p align="center">
  <a href="https://mumcord.app"><img src="assets/brand/readme/hero.webp" alt="Mumble got a glow-up. Mumcord is a client for Mumble servers: clear voice with hardly any delay, push-to-talk everywhere, everyone at their own volume. Free and open source, no account, no subscription, for Windows, macOS, Linux and FreeBSD. The picture shows the Mumcord window on a monitor and the phone app in front of it." width="100%" /></a>
</p>

<p align="center">
  <a href="https://github.com/Mumcord/mumcord/releases/latest"><img src="https://img.shields.io/github/v/release/Mumcord/mumcord?label=release&color=ffb08a&labelColor=17113c" alt="Latest release" /></a>
  <a href="https://github.com/Mumcord/mumcord/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Mumcord/mumcord/ci.yml?branch=main&label=CI&labelColor=17113c" alt="CI status" /></a>
  <a href="https://github.com/Mumcord/mumcord/releases"><img src="https://img.shields.io/github/downloads/Mumcord/mumcord/total?color=ff8fb8&labelColor=17113c" alt="Downloads" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-AGPL--3.0-d4abff?labelColor=17113c" alt="Licence: AGPL-3.0" /></a>
  <img src="https://img.shields.io/badge/languages-37-7ff2c9?labelColor=17113c" alt="37 languages" />
  <a href="https://scorecard.dev/viewer/?uri=github.com/Mumcord/mumcord"><img src="https://api.scorecard.dev/projects/github.com/Mumcord/mumcord/badge" alt="OpenSSF Scorecard" /></a>
  <a href="https://www.bestpractices.dev/projects/16577"><img src="https://www.bestpractices.dev/projects/16577/badge" alt="OpenSSF Best Practices" /></a>
  <a href="https://crates.io/crates/mumble-client-protocol"><img src="https://img.shields.io/crates/v/mumble-client-protocol?label=crates.io&labelColor=17113c" alt="mumble-client-protocol on crates.io" /></a>
</p>

<h3 align="center">Voice chat for your people, on the Mumble server they already use.</h3>

<p align="center">
  <a href="https://github.com/Mumcord/mumcord/releases/latest"><b>Download</b></a> ·
  <a href="#on-your-phone"><b>On your phone</b></a> ·
  <a href="https://mumcord.app">Website</a> ·
  <a href="https://github.com/Mumcord/mumcord/wiki">Wiki</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

Mumcord is a modern client for standard Mumble servers. Voice comes through clear with hardly any delay, push-to-talk works everywhere, and everyone gets their own volume. On top of that you get a chat that feels current, screen sharing, cameras, files and themes, all without changing anything on the server. Friends on the official Mumble client stay in the same channel.

- **Nothing to install on the server.** Mumcord speaks the regular Mumble protocol (1.4 and newer), so it connects to the server your people already run.
- **Free and open source.** AGPL-3.0, no account, no subscription, no ads, no telemetry.
- **Everywhere.** Windows, macOS, Linux and FreeBSD, plus [Mumcord Mobile](#on-your-phone) for Android and iOS, in 37 languages.
- **Try it now:** add `server.mumcord.app`, our test server with the relay and the history bot already running.

Current version: **0.12.0** (5 December 2026), with emoji reactions, other apps getting quieter while people talk, and ten new languages. See the [changelog](CHANGELOG.md).

## Contents

[Highlights](#highlights) · [All features](#all-features) · [Quick start](#quick-start) · [Download](#download) · [On your phone](#on-your-phone) · [Compatibility](#compatibility) · [Ecosystem](#ecosystem) · [Roadmap](#roadmap) · [Documentation](#documentation) · [Troubleshooting](#troubleshooting) · [Building from source](#building-from-source) · [Contributing](#contributing) · [Security and privacy](#security-and-privacy) · [Achievements](#achievements) · [Licence](#licence)

## Highlights

<picture>
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/readme/pillar-sound-light.webp" />
  <img src="assets/brand/readme/pillar-sound-dark.webp" alt="Sounds like next door: noise suppression in three levels, the strongest with RNNoise; echo cancellation, even without headphones; music and game sound from your speakers stays out of your mic. Screenshot of the noise suppression and echo cancellation settings." width="100%" />
</picture>

<picture>
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/readme/pillar-talk-light.webp" />
  <img src="assets/brand/readme/pillar-talk-dark.webp" alt="Talk the way you like: push-to-talk on any key or mouse button, on Wayland too; voice activation or Always on, set live during the microphone test; hotkeys work while you are in the middle of a game. Screenshot of the voice settings with the microphone test." width="100%" />
</picture>

<picture>
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/readme/pillar-hear-light.webp" />
  <img src="assets/brand/readme/pillar-hear-dark.webp" alt="Hear who you want: volume per person from 0 to 200 percent, remembered for each; listen in on a second channel without leaving yours; record if you want to, only on your computer. Screenshot of the channel tree with the listening popover and its volume slider." width="100%" />
</picture>

### More than Mumble

The official Mumble client does voice and text. Mumcord has the rest built in. Screens and cameras go over a direct connection or through [mumpeer](https://github.com/Mumcord/mumpeer), the optional relay next to the server; voice and chat stay on the Mumble server as for everyone else.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/readme/card-screen-light.webp" />
    <img src="assets/brand/readme/card-screen-dark.webp" alt="Screen sharing: a window or the whole screen, with sound. Up to 8 viewers over direct connections, 25 through the relay." width="49%" />
  </picture>
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/readme/card-camera-light.webp" />
    <img src="assets/brand/readme/card-camera-dark.webp" alt="Cameras: end-to-end encrypted, with your background blurred right on your computer." width="49%" />
  </picture>
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/readme/card-files-light.webp" />
    <img src="assets/brand/readme/card-files-dark.webp" alt="Files up to 2 GB: dropped into the chat, encrypted through the relay, never through the Mumble server." width="49%" />
  </picture>
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/readme/card-reactions-light.webp" />
    <img src="assets/brand/readme/card-reactions-dark.webp" alt="Emoji reactions: react to any message with an emoji, in channels and in private chats." width="49%" />
  </picture>
</p>

<picture>
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/readme/languages-light.webp" />
  <img src="assets/brand/readme/languages-dark.webp" alt="New in 0.12.0: Mumcord speaks 37 languages. All 24 official EU languages, plus Japanese, Korean, Chinese, Hindi, Ukrainian, Turkish and more, even Klingon. Shown are the Japanese, Ukrainian and Korean main windows." width="100%" />
</picture>

**Your data stays with you.** There is no Mumcord cloud and no account: you log in with a certificate that lives on your computer. Cameras, screens and files between Mumcord users are end-to-end encrypted, private messages are stored only on your computer, plugins run in a sandbox, and with "always relay" nobody in the channel sees your IP address.

## All features

<details>
<summary><b>Everything Mumcord does, by area</b> (Beta marks features that still have rough edges)</summary>

- **Voice:** Push-to-talk (keys and mouse buttons, also on Wayland), voice activation or always on · AI noise suppression, echo cancellation and automatic gain · music quality · per-person volume · Classic and Rich sound themes · positional audio with the official game plugins, a viewer that shows where people are and hotkeys to switch it on or off in game **(Beta)** · listen to other channels without joining, each with its own volume, quieter while your own channel talks · keep music and games from your speakers out of the microphone on Linux with PipeWire, Windows and macOS · lower music, games and other apps while people talk, on Linux and Windows · voice marked as real-time traffic, so it stays smooth during big downloads · read new messages and events aloud with the system's voice · a hotkey and menu entry to go back to the previous channel · local mutes kept across restarts or, if you like, forgotten at every start · record calls locally into one Opus or WAV file, or one file per person, with the REC marker everyone sees · remote control from scripts and desktop shortcuts (`mumcord rpc togglemute`, D-Bus on Linux), off by default ([guide](docs/remote-control.md))
- **Chat:** Images, link previews and player cards · message cards for bot and status messages · replies and quotes · @mentions · code highlighting · history sync between Mumcord users, paging back as far as a history bot shares, over direct connections when possible ([details](docs/history-sync.md)) · search a chat's messages, optionally also the server's history bot · edit and delete your own messages · emoji picker with search in your language, `:` suggestions and emoji that look the same on every system · emoji reactions on messages in channels and private chats · clicking a message notification opens that message · messages and menu entries from server scripts · full-size images on demand · follow text channels without joining · rich-text comment editor · `#` channel mentions that link to the channel
- **Multi-server and themes:** Up to 5 servers connected (1–15), voice on one, chat and badges on all · auto-connect at start · join by domain when the server publishes a DNS SRV record · access tokens and channel passwords per server, kept in the system's secure storage · preset and custom colour themes, each in dark and light, with slim scrollbars in the theme's colours · share a theme as a code, set one per server
- **Watch party and screen sharing (Beta):** Watch YouTube together with a shared playlist **(Beta)** · share a window or screen at up to 1080p30 with AV1 or VP9 (picked automatically) and sound on Windows, macOS and Linux, to up to 8 people over direct connections or, through a server relay that broadcasts, once for up to 25 viewers, end-to-end encrypted · a start dialog and a live Quality menu · its own volume for the shared sound **(Beta)**
- **Administration:** Drag channels to move or reorder them · permissions view with readable rules and groups · bans, on Mumble 1.6 also by IP address only or certificate only · registered users · admin commands such as `/kick`, `/ban` and `/move` in the chat box, with the names completed · kicks and bans named in the activity log, with who did it · a notice when the server's Mumbot or Mumpeer is outdated
- **Cameras:** Turn on your camera through the server's relay (mumpeer), end-to-end encrypted, with a private preview first · camera room above the chat with up to 9 cameras in Grid or Speaker layout, pin, show large and per-person quality · background blur Light or Strong, 18 built-in backgrounds or your own image, changeable while live · cameras beside a screen share or watch party
- **In-game overlay:** See who is talking in game: Vulkan layer on Linux (OpenGL launch option, Steam and Proton), click-through window over borderless games on Windows · "Now gaming" status · no overlay on macOS
- **People:** Friends, full profiles with a private note, now playing, connection info (ping, loss, bandwidth) and a weak-connection icon · built for big servers (Ctrl+K search, tested with 1000 people)
- **Privacy and security:** No telemetry · TLS with certificate checks and clear warnings · identity in the OS secure storage · link previews behind a privacy switch · logs without chat, names or audio · activity history saved on your device only if you switch it on · a notification choice per kind of activity
- **Plugins:** Optional add-ons from a signed registry, installed in Settings → Plugins with a plain-language permission prompt · sandboxed, nothing preinstalled, need no server changes · plugin API 1.1: activities in the media area, Apps menu entries, a side panel and web dialogs, game data through the relay and short sounds · a security score for unofficial plugins at install and update · official plugins: Poll, Dice roller, Echolings, Mumbot Music and EVE Fit · plugins written for the official Mumble client, installed from a file you choose, each in its own helper process and not sandboxed, with key presses made in the Mumcord window if you allow it **(Beta)** ([details](docs/mumble-plugins.md)) · game plugins in their own helper process, so a faulty one cannot close Mumcord
- **Everywhere:** Windows, macOS, Linux (X11 and Wayland, x86_64 and ARM64, including Raspberry Pi 4) and FreeBSD 15.x · signed package repository for Linux and FreeBSD · 37 languages: all 24 official EU languages, Bosnian, Simplified Chinese, Traditional Chinese (Hong Kong and Taiwan), Hindi, Icelandic, Japanese, Korean, Norwegian Bokmål, Serbian, Turkish, Ukrainian and Klingon · send identities and servers to [Mumcord Mobile](#on-your-phone) with a QR code · a short guided tour after the setup wizard · keyboard operation, screen-reader labels, system theme

What each official plugin does is in the [plugin wiki](https://github.com/Mumcord/plugins/wiki), the signed [registry](https://github.com/Mumcord/plugins/tree/main/plugins) lists them all, and the [plugin docs](https://mumcord.github.io/plugins/docs/) show how to write your own. With screenshots: [Features](https://github.com/Mumcord/mumcord/wiki/Features) in the wiki.

</details>

## Quick start

1. **Install** (all packages and notes under [Download](#download)):
   - **Windows 10/11:** run the `…_x64-setup.exe` from the [latest release](https://github.com/Mumcord/mumcord/releases/latest).
   - **macOS:** `brew install --cask mumcord/tap/mumcord`, or open the `.dmg` from the [latest release](https://github.com/Mumcord/mumcord/releases/latest) (`…_aarch64.dmg` for Apple Silicon, `…_x64.dmg` for Intel) and drag Mumcord into Applications.
   - **Linux:** `curl -fsSL https://github.com/Mumcord/mumcord/releases/latest/download/install.sh | sh`
   - **FreeBSD 15.x (amd64):** `fetch -qo - https://github.com/Mumcord/mumcord/releases/latest/download/install.sh | sh`
2. **Set up:** start Mumcord. The setup wizard walks you through your identity and your microphone; click **Next** until the end, everything can be changed later. Coming from Mumble? The wizard imports your certificate and servers.
3. **Connect:** click **+** (Add a server) in the server bar, enter your Mumble server's address and click **Save and connect**. A domain on its own is enough when the server publishes a DNS SRV record (`_mumble._tcp.<domain>`).

> [!TIP]
> Allow microphone access when asked, and on macOS also Local Network.

The Linux script asks how to install Mumcord. Where your distribution supports it (Debian, Ubuntu, Mint, Fedora, openSUSE, Arch), the default is the signed [package repository](docs/package-repository.md) at `packages.mumcord.app`, so Mumcord updates with your system. You can also pick a downloaded `.deb` or `.rpm` (on Arch the AUR package `mumcord-bin`) or the AppImage. On FreeBSD the script sets up the package repository (or installs the release's `.pkg` after checking it against `SHA256SUMS`) and the packages it needs; after that `pkg upgrade` keeps Mumcord current.

## Download

Get the latest build from the [Releases page](https://github.com/Mumcord/mumcord/releases/latest). Every release ships a `SHA256SUMS` file to check your download.

| System                           | Package                                                  | Notes                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| -------------------------------- | -------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Windows** 10/11                | `*-setup.exe` installer or `*-portable.zip`              | Code-signed with a Certum certificate from 0.6.1 on (0.6.0 and older are unsigned: SmartScreen warns, choose "More info" → "Run anyway"). Portable: unpack and run, no installation ([details](docs/windows-portable.md))                                                                                                                                                                                                                                                                                 |
| **macOS (Apple Silicon)**        | `*_aarch64.dmg`                                          | Signed and notarized since 0.4.1                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| **macOS (Intel)**                | `*_x64.dmg`                                              | Signed and notarized since 0.4.1                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| **Linux and FreeBSD repository** | [packages.mumcord.app](docs/package-repository.md)       | Signed APT, DNF/zypper, pacman and FreeBSD `pkg` repository: Mumcord then updates with `apt upgrade`, `dnf upgrade`, `zypper update`, `pacman -Syu` or `pkg upgrade`. The one-liner sets it up for you; [manual steps and key fingerprint](docs/package-repository.md). The update dialog then shows the package manager command instead of a download link                                                                                                                                               |
| **Linux** x86_64 and ARM64       | `.deb`, `.rpm`, `.AppImage`                              | The `.deb` and `.rpm` pull in everything they need                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| **Arch Linux**                   | AUR `mumcord-bin`                                        | `paru -S mumcord-bin` or `yay -S mumcord-bin`                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| **FreeBSD** 15.x, amd64          | `mumcord-*.pkg`                                          | Install from the package repository (above), with the one-liner from the [Quick start](#quick-start) (`fetch` instead of `curl`; running it again updates) or with `pkg add ./mumcord-<version>.pkg`, update with `pkg upgrade mumcord`. Not available on FreeBSD: camera and AI backgrounds, the in-game overlay, screen-share sound and the window picker (Settings → About says so). Intel graphics need `drm-66-kmod`, real-time audio needs the `realtime` group; `pkg info -D mumcord` repeats both |
| **Homebrew** (macOS, Linux)      | [`mumcord/tap`](https://github.com/Mumcord/homebrew-tap) | macOS: `brew install --cask mumcord/tap/mumcord`. Linux: `brew install mumcord/tap/mumcord` (installs the AppImage; `brew info` lists the system packages it needs)                                                                                                                                                                                                                                                                                                                                       |

To choose the method without being asked, add `-s -- --method repo` (or `package`, `appimage`; FreeBSD: `repo` or `package`) after `sh`. To remove Mumcord, add `-s -- --uninstall` (on FreeBSD it uses `pkg delete`); it also removes the package repository setup. Settings and your certificate stay.

- **Processor (Intel and AMD):** from 0.11.0 on Mumcord needs SSE4.2 (the x86-64-v2 level): Intel Core i from 2008 on, AMD from Bulldozer (2011) on. Intel Core 2, AMD Phenom II and Athlon II are no longer supported; there Mumcord stops with "Illegal instruction". ARM64 and Apple Silicon are not affected.
- **macOS Local Network:** macOS 15 and later ask whether Mumcord may find devices on your local network. Allow it, or servers in your home network fail with "No route to host" (change it later in System Settings → Privacy & Security → Local Network).
- **Raspberry Pi 4:** use the ARM64 packages on 64-bit Raspberry Pi OS. Push-to-talk needs a desktop with the GlobalShortcuts portal (the stock labwc desktop has none; use the XWayland compatibility mode) and your first identity needs an unlocked default keyring. Details in [docs/raspberry-pi.md](docs/raspberry-pi.md).
- **Linux H.264 for watch parties:** the AppImage, `.deb` and `.rpm` bring their own H.264 and AAC decoders (an LGPL build of FFmpeg with gst-libav), so Twitch and `.mp4` videos play without extra packages.

<details>
<summary><b>Linux: GStreamer plugins for watch parties</b></summary>

The `.deb`, `.rpm` and AUR packages install the GStreamer plugins WebKitGTK needs to play YouTube; the AppImage bundles its own. Every Linux package also carries its own H.264 and AAC decoders, so gst-libav is not needed. When building Mumcord from source, install the plugins yourself:

- Debian, Ubuntu: `sudo apt install gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-libav`
- Fedora: `sudo dnf install gstreamer1-plugins-good gstreamer1-plugins-bad-free gstreamer1-libav` (`gstreamer1-libav` may need [RPM Fusion](https://rpmfusion.org/))
- Arch, CachyOS, Manjaro: `sudo pacman -S gst-plugins-good gst-plugins-bad gst-libav`
- openSUSE: `sudo zypper install gstreamer-plugins-good gstreamer-plugins-bad gstreamer-plugins-libav`

</details>

<details>
<summary><b>Linux: flickering or slow rendering</b></summary>

Mumcord sets `WEBKIT_DISABLE_COMPOSITING_MODE=1` at startup because WebKitGTK 2.54 flickers with the watch-party video otherwise. To keep WebKit's default compositing, start Mumcord with `MUMCORD_WEBKIT_COMPOSITING=1`. A `WEBKIT_DISABLE_COMPOSITING_MODE` you set yourself is never overwritten.

</details>

<details>
<summary><b>Screen sharing (Beta): what each system supports</b></summary>

Screen sharing goes through the server's relay (mumpeer) when it has one and allows screen sharing, or over a direct connection between the person sharing and each viewer (allowed once in a dialog, changeable in _Settings → Privacy_). A direct connection needs no outside server to set it up, so it works when one side has IPv6 or a home router that allows port mapping (UPnP, NAT-PMP or PCP), or when both are on the same network. Behind carrier-grade NAT or two routers without port mapping, that pair cannot watch; Mumcord says so after a short wait.

|                    | Picture                                                                                                                                                                 | Sound                                                                                                                                                                                            |
| ------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| **Windows**        | Windows 10 version 1903 or newer; the system picker offers windows and screens                                                                                          | Windows 10 version 2004 or newer: a whole screen shares all sound except Mumcord's own, a window shares that app's sound                                                                         |
| **macOS**          | macOS 14 or newer with the system picker (window, app or screen); macOS 12.3 and 13 share the whole main screen; needs the "Screen & System Audio Recording" permission | macOS 13 or newer: a whole screen shares all sound except Mumcord's own, a window shares that app's sound                                                                                        |
| **Linux, Wayland** | The desktop's picker (xdg-desktop-portal with PipeWire) chooses a window or screen                                                                                      | With PipeWire: a whole screen shares the desktop sound, a window shares that app's sound, or Mumcord asks "Which app's sound?" when it is unclear (always on Wayland); without PipeWire no sound |
| **Linux, X11**     | Whole screen only                                                                                                                                                       | With PipeWire: the whole screen's desktop sound; without PipeWire no sound                                                                                                                       |
| **FreeBSD**        | Whole screen only (X11)                                                                                                                                                 | No sound                                                                                                                                                                                         |

With one copy per viewer, up to 8 people can watch one share. When the relay offers broadcasts, the share is uploaded once and the relay sends it to every viewer, up to the relay's limit (25 by default), end-to-end encrypted. Mumcord uses AV1 (graphics card or processor) or VP9, picked automatically; viewers on an older Mumcord that only plays VP9 get VP9.

</details>

<details>
<summary><b>Keeping other apps' sound out of your microphone: what each system supports</b></summary>

With speakers, your microphone also hears the music, videos and games your computer plays. Echo cancellation alone only removes what Mumcord itself plays (the other people's voices). With _Settings → Voice → Also remove other apps' sound_ switched on, Mumcord also listens to everything the output device plays and subtracts it from your microphone. That sound is used only for this, only while you are connected, and is never sent, recorded or stored. The option is off by default; with headphones you do not need it.

|                            | Other apps' sound                                                                                       |
| -------------------------- | ------------------------------------------------------------------------------------------------------- |
| **Linux with PipeWire**    | Available. Sound mixers show a recording stream named "Mumcord echo reference" while it runs; no prompt |
| **Linux without PipeWire** | Not available (PulseAudio only, plain ALSA); the switch says "Needs PipeWire"                           |
| **Windows 10 and 11**      | Available. Windows reads back what the output device plays; no prompt, no indicator                     |
| **macOS 14.2 and newer**   | Available. macOS asks once to "record system audio" ("System Audio Recording Only")                     |
| **macOS 13 to 14.1**       | Not available; the switch says "Needs macOS 14.2 or newer"                                              |
| **FreeBSD**                | Not available                                                                                           |

Limits: it needs echo cancellation and does not work in low-latency mode. Only sound on the output device Mumcord plays to is removed, so music on your speakers while Mumcord plays to a headset stays in the microphone. Expect "clearly quieter", not "always gone": loud music through small speakers distorts, and distortion cannot be subtracted completely. If the capture stops working, Mumcord goes back to removing only its own sound and keeps trying; the line below the switch shows the state. On macOS, Mumcord first explains the system prompt; if the permission is missing, the line says "macOS has not allowed this yet." with a button that opens System Settings, and until then only Mumcord's own sound is removed. On macOS an output device that is also a microphone (some USB headsets) cannot be used for this, and the line then says it is not working.

</details>

## On your phone

<picture>
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/readme/phone-light.webp" />
  <img src="assets/brand/readme/phone-dark.webp" alt="Mumcord Mobile on your phone: the same engine and the same Mumble servers, bring your identity over with a QR code. Shows the desktop's Send to your phone codes on a monitor and the phone app in a voice channel." width="100%" />
</picture>

[Mumcord Mobile](https://github.com/Mumcord/mumcord-mobile) is the app for Android and iOS, on the same engine and with the same standard Mumble servers. Bring your identity and servers over from the desktop with _Account & Identity → Send to your phone…_ (Mumcord 0.10.0 or newer).

| Phone                                 | Get it                                                                                                                                                         |
| ------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Android** 12 and newer              | [Get it on Google Play](https://play.google.com/store/apps/details?id=app.mumcord.mobile)                                                                      |
| **iPhone and iPad**, iOS 17 and newer | [Join the TestFlight beta](https://testflight.apple.com/join/nXS15tyr) until the App Store listing is live: install Apple's TestFlight app, then open the link |
| **Android** without Google Play       | Signed APK for 64-bit ARM from the [latest release](https://github.com/Mumcord/mumcord-mobile/releases/latest), with `SHA256SUMS` to check it                  |

More on the [website](https://mumcord.app/en/mobile) and in the app's [README](https://github.com/Mumcord/mumcord-mobile#readme).

## Compatibility

- **Unmodified servers.** Mumcord speaks the standard Mumble protocol and needs nothing on the server: no plugins, no companion service, no config changes. Mumble 1.4 and newer are fully supported; older servers work on a best-effort basis and features they lack are hidden.
- **Mumcord extras ride on plugin data.** Features like history sync, full-size images, watch parties and screen-share signalling travel over Mumble's standard plugin data channel ([Plugin data protocol](https://github.com/Mumcord/mumcord/wiki/Plugin-Data-Protocol)).
- **Mixed rooms just work.** People on the official Mumble client still see normal chat: replies arrive as readable quotes, and Mumcord-only features stay invisible to them.

Mumcord is compatible with Mumble but **not affiliated with or endorsed by the Mumble project**, and does not use the Mumble logo.

## Ecosystem

| Project                                                                                                                          | What it is                                                                                                                                                                                                  |
| -------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Mumcord/mumcord-mobile](https://github.com/Mumcord/mumcord-mobile)                                                              | Mumcord Mobile, the app for Android and iOS on the same engine ([On your phone](#on-your-phone))                                                                                                            |
| [Mumcord/mumbot](https://github.com/Mumcord/mumbot)                                                                              | Webhook bot for posting into Mumble channels, history bot that shares a channel's older messages and answers searches, and the scripted test bot the E2E tests use                                          |
| [Mumcord/mumpeer](https://github.com/Mumcord/mumpeer)                                                                            | Optional community relay for direct connections when no direct path is possible; Mumcord has the relay client built in                                                                                      |
| [`mumble-client-protocol`](https://crates.io/crates/mumble-client-protocol)                                                      | Rust library for the Mumble protocol, in its own [repository](https://github.com/Mumcord/mumble-client-protocol)                                                                                            |
| [`mumcord-codec`](https://crates.io/crates/mumcord-codec)                                                                        | Opus codec, jitter buffer, mixer and processing chain, without audio devices (good for headless bots)                                                                                                       |
| [`mumcord-audio`](https://crates.io/crates/mumcord-audio)                                                                        | Audio device input and output on top of `mumcord-codec`                                                                                                                                                     |
| [`hwcodec`](https://crates.io/crates/hwcodec)                                                                                    | AV1 and VP9 video encoders and decoders (graphics card or processor) for screen sharing and cameras, maintained by the Mumcord team in its own [repository](https://github.com/Mumcord/hwcodec) since 0.9.0 |
| [`bgmatte`](https://crates.io/crates/bgmatte)                                                                                    | Camera background blur and background replacement (person segmentation with ONNX Runtime), maintained by the Mumcord team in its own [repository](https://github.com/Mumcord/bgmatte) since 0.10.0          |
| [`ingame-overlay`](https://github.com/Mumcord/ingame-overlay)                                                                    | Linux in-game overlay: Vulkan layer, OpenGL hook and the local channel that feeds them, maintained by the Mumcord team in its own repository since 0.14.0 (not on crates.io yet)                             |
| [`mumcord-store`](https://crates.io/crates/mumcord-store), [`mumcord-p2p`](https://crates.io/crates/mumcord-p2p)                 | Local storage and direct connections, on crates.io since 0.4.3                                                                                                                                              |
| [Mumcord/plugins](https://github.com/Mumcord/plugins)                                                                            | Plugin registry, the official plugins, the plugin template and the [plugin docs](https://mumcord.github.io/plugins/docs/)                                                                                   |
| [`mumcord-plugin-sdk`](https://crates.io/crates/mumcord-plugin-sdk), [`mumcord-plugin`](https://crates.io/crates/mumcord-plugin) | SDK and command-line tool for writing Mumcord plugins (`cargo install mumcord-plugin`), on crates.io since 0.6.0                                                                                            |
| [`mumcord-plugins`](https://crates.io/crates/mumcord-plugins)                                                                    | Plugin host: sandboxed WebAssembly runtime, manifest and package handling, on crates.io since 0.6.0                                                                                                         |

## Roadmap

| Stage                                                                                                                              | Status                                                                                                                                                                                                                                                                                                                                             |
| ---------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Epic 1: Foundation (everyday client, chat, in-game, people)                                                                        | Released, 0.1.0 to 0.3.1                                                                                                                                                                                                                                                                                                                           |
| Epic 2: Multi-server and themes, watch party and screen sharing                                                                    | Released, 0.4.0 to 0.4.3                                                                                                                                                                                                                                                                                                                           |
| Epic 3: Comfort and polish (hotkeys, tray, whisper, Do Not Disturb, …) and Epic 3.1: plugin system                                 | Released, 0.5.0 and 0.6.0                                                                                                                                                                                                                                                                                                                          |
| Epic 4.1: File sharing, cameras, screen-sharing upgrade, plugin platform 1.1 and Epic 4: admin features                            | Released, 0.7.0 to 0.8.0                                                                                                                                                                                                                                                                                                                           |
| 0.9.0 and 0.10.0: `hwcodec`, crash reports on Linux, package repository, "Always on", access tokens, DNS SRV                       | Released                                                                                                                                                                                                                                                                                                                                           |
| 0.11.0: read aloud, call recording, listening to other channels, history sync with search, editing messages, Mumble plugins        | Released                                                                                                                                                                                                                                                                                                                                           |
| 0.12.0: other apps quieter while people talk, other apps' sound out of the mic on Windows and macOS, emoji reactions, 37 languages | Released, 5 December 2026                                                                                                                                                                                                                                                                                                                          |
| Epic 5: Android and iOS apps                                                                                                       | Released as [Mumcord Mobile 0.1.0](https://github.com/Mumcord/mumcord-mobile/releases/tag/v0.1.0); the next version continues in [mumcord-mobile](https://github.com/Mumcord/mumcord-mobile) with files, your own camera picture, bots, link previews and server info ([milestone](https://github.com/Mumcord/mumcord/milestone/6))                |
| Epic 6: Release and distribution (store listings)                                                                                  | In progress: signed installers, the in-app updater, opt-in crash reports and Google Play are done; open are the App Store (the iOS app is on TestFlight until Apple's review is through), F-Droid, Flathub, the official Homebrew cask, the Mac App Store, winget and the public AUR ([milestone](https://github.com/Mumcord/mumcord/milestone/5)) |

Details: [Roadmap](https://github.com/Mumcord/mumcord/wiki/Roadmap) in the wiki.

## Documentation

- [Wiki home](https://github.com/Mumcord/mumcord/wiki): features, installation, architecture, testing
- [Installation](https://github.com/Mumcord/mumcord/wiki/Installation) and [Troubleshooting](https://github.com/Mumcord/mumcord/wiki/Troubleshooting)
- [Plugins](https://github.com/Mumcord/mumcord/wiki/Plugins): using plugins in Mumcord; the [plugin wiki](https://github.com/Mumcord/plugins/wiki) describes each plugin, the [plugin docs](https://mumcord.github.io/plugins/docs/) explain how to write one
- [Mumble plugins](docs/mumble-plugins.md): running plugins written for the official Mumble client, how they differ from Mumcord plugins and Game plugins, and what Mumcord can and cannot protect you from
- [Remote control](docs/remote-control.md): `mumcord rpc` and D-Bus commands for desktop shortcuts, button boxes and push-to-talk on Wayland desktops without global shortcuts
- [History sync](docs/history-sync.md): how Mumcord users and history bots share a channel's earlier messages, search and message edits
- [Plugin data protocol](https://github.com/Mumcord/mumcord/wiki/Plugin-Data-Protocol) for bots and integrations
- [Changelog](CHANGELOG.md) for what each release added

## Troubleshooting

For bug reports, use **Settings → Advanced & Developer → Save diagnostic file**: app version, OS, audio devices, connection statistics and recent log lines, with no chat, passwords or certificates. Crash reports are listed in the same place under **Crash reports**; on Linux they also cover a window that froze and say what ended Mumcord when it closed without a crash dialog, and they are only uploaded when you choose to. Mumcord also has a hidden [packet inspector](docs/packet-inspector.md) for debugging plugin data (click the version in About seven times). Then [open an issue](https://github.com/Mumcord/mumcord/issues/new/choose).

| System  | Log folder                                                                                      |
| ------- | ----------------------------------------------------------------------------------------------- |
| Windows | `%LOCALAPPDATA%\app.mumcord.client\logs\` (portable: `MumcordData\logs\` next to `Mumcord.exe`) |
| macOS   | `~/Library/Logs/app.mumcord.client/`                                                            |
| Linux   | `~/.local/share/app.mumcord.client/logs/`                                                       |

Logs contain no chat, names or audio. Known problems and fixes: [Troubleshooting](https://github.com/Mumcord/mumcord/wiki/Troubleshooting) and [docs/troubleshooting.md](docs/troubleshooting.md).

## Building from source

You need Rust 1.97+, Node.js 24 and the platform libraries listed on the wiki's [Building](https://github.com/Mumcord/mumcord/wiki/Building) page.

Screen sharing and cameras encode and decode video with the [`hwcodec`](https://github.com/Mumcord/hwcodec) crate, which the Mumcord team maintains in its own repository. It links libvpx (VP9), SVT-AV1 4.0+ and dav1d (AV1) and, on Linux and Windows, Intel's VPL dispatcher for the hardware encoders. `.cargo/config.toml` sets `HWCODEC_USE_SYSTEM_LIBS=1`: each library comes from a prebuilt static build when its variable is set (`LIBVPX_STATIC_DIR`, `SVTAV1_STATIC_DIR`, `DAV1D_STATIC_DIR`, `HWENC_SDK_DIR`) and otherwise from the system through pkg-config. A missing library stops the build with its name instead of starting hwcodec's own source build.

- **Linux:** the system packages (Debian/Ubuntu: `libvpx-dev`; Arch: `libvpx svt-av1 dav1d`). Debian and Ubuntu ship an SVT-AV1 that is too old: build static SVT-AV1 and dav1d with `scripts/build-svt-av1.sh <dir>` and `scripts/build-dav1d.sh <dir>` and point `SVTAV1_STATIC_DIR` and `DAV1D_STATIC_DIR` at them. For the hardware encoders either install the distribution's libvpl (Debian/Ubuntu: `libvpl-dev`, Fedora: `libvpl-devel`, Arch: `libvpl`) or run `scripts/build-hwenc-sdk.sh <dir>` and point `HWENC_SDK_DIR` at it.
- **Windows and macOS:** build the static libraries with `scripts/build-libvpx.sh`, `scripts/build-svt-av1.sh`, `scripts/build-dav1d.sh` and, on Windows, `scripts/build-hwenc-sdk.sh`, each with a target folder, and point the matching variable at it (see [RELEASING.md](RELEASING.md#static-libvpx)).

Camera background effects run with the [`bgmatte`](https://github.com/Mumcord/bgmatte) crate, which the Mumcord team maintains in its own repository and which bundles the segmentation models. ONNX Runtime 1.23.2 is not part of it: `crates/effects/build.rs` downloads the official build once, checks its SHA-256, keeps it in a shared cache (`MUMCORD_FETCH_CACHE`, or `mumcord-fetch` in the user's cache folder) and copies it next to the built executables. Without it Mumcord builds and runs, with background effects turned off.

Then:

```sh
git clone https://github.com/Mumcord/mumcord.git && cd mumcord
npm ci
npm run tauri dev
```

<details>
<summary><b>Checks, release packages and test setup</b></summary>

- Message cards: how bots and people write them is in [docs/message-cards.md](docs/message-cards.md).
- Version: a local build shows `dev~YYYYMMDD` in Settings → About and in the diagnostics file, plus `-dirty` when the tree has uncommitted changes; set `MUMCORD_VERSION` to override it. Release and CI versions: [RELEASING.md](RELEASING.md#versions).
- Release packages: `npm run tauri build`; bundles land in `target/release/bundle/`. Release bundles on every platform link a static libvpx, see [RELEASING.md](RELEASING.md#static-libvpx).
- Local test builds: `scripts/build-fast.sh` builds the same release binary and skips the frontend build when `ui/`, `assets/` and the build configuration have not changed. `npm run tauri build` re-runs the frontend every time, and Tauri embeds `dist/` into the binary, so an unchanged rebuild spends minutes recompiling and linking the app crate; with the script it takes seconds. Keep to one of the two: a plain `cargo build --release` uses a different feature set than the Tauri CLI and makes the next build start over.
- Checks before a pull request:

  ```sh
  cargo fmt --all --check
  cargo clippy --workspace --all-targets --locked -- -D warnings
  cargo test --workspace --locked
  npm run lint && npm run typecheck && npm test
  ```

- Local Mumble servers for manual and automated tests: [`testenv/README.md`](testenv/README.md). Never test against public servers.
- UI end-to-end tests (`npm run e2e`, needs Docker): [`e2e/README.md`](e2e/README.md).
- Manual checklists: [release 0.9.0](docs/manual-checklist-0.9.0.md), [release 0.5.0](docs/manual-checklist-0.5.0.md), [release 0.4.0](docs/manual-checklist-0.4.0.md), [screen sharing on Windows](docs/screen-share-windows.md) and [on macOS](docs/screen-share-macos.md); measurements in [docs/screen-share-performance.md](docs/screen-share-performance.md).
- Third-party notices are generated by CI for every release (and a pull request updates them after dependency changes on `main`); to check them locally run `scripts/generate-notices.sh`.
- Maintainers: cutting a release is described in [RELEASING.md](RELEASING.md).

</details>

## Contributing

Bug reports and ideas are welcome via the [issue templates](https://github.com/Mumcord/mumcord/issues/new/choose). For code, read [CONTRIBUTING.md](CONTRIBUTING.md) first: contributions require agreeing to the CLA described there. It also holds the [test policy](CONTRIBUTING.md#test-policy) and how [test coverage](CONTRIBUTING.md#test-coverage) is measured.

- **Governance:** who decides what, and the roles in the project, are described in [GOVERNANCE.md](GOVERNANCE.md).
- **Code of conduct:** everyone taking part follows the [code of conduct](CODE_OF_CONDUCT.md) (Contributor Covenant 2.1).

## Security and privacy

- **Security:** please report vulnerabilities privately as described in the [security policy](SECURITY.md), not in a public issue. What Mumcord protects and what it cannot is explained in [docs/security.md](docs/security.md); the threat model and the evidence in code and tests are in the [assurance case](docs/assurance-case.md), which also names the known weakness of Mumble's voice encryption.
- **Privacy:** Mumcord sends no telemetry. Every network connection it makes is listed in the [privacy policy](PRIVACY.md).
- **Code signing:** macOS builds are signed and notarized, Windows releases are signed with a Certum code signing certificate from 0.6.1 on. What is signed, and who builds, reviews and publishes signed releases, is in the [code signing policy](CODE_SIGNING.md).

## Achievements

- **[OpenSSF Best Practices badge](https://www.bestpractices.dev/projects/16577):** Mumcord meets the passing level of the Open Source Security Foundation's best practices for open source projects: a documented process for contributions and vulnerability reports, automated tests, static analysis, signed releases and more. The project page shows each criterion and how Mumcord meets it.
- **[OpenSSF Scorecard](https://scorecard.dev/viewer/?uri=github.com/Mumcord/mumcord):** an automated check of the repository's security practices (branch protection, pinned dependencies, code review, signed releases, dangerous workflow patterns and more), re-run on every push to `main` and every week by the [Scorecard workflow](.github/workflows/scorecard.yml). The badge at the top shows the current score.

## Licence

Mumcord is licensed under the [GNU AGPL v3 only](LICENSE) from version 0.2.0. Versions up to and including 0.1.1 were released under the MIT License and stay MIT for those who have them. Third-party licences, including Mumble's BSD licence for the protocol definitions, are listed in [`THIRD_PARTY_NOTICES`](THIRD_PARTY_NOTICES).

The graphics in this README are built from [`assets/brand/readme/`](assets/brand/readme/).
