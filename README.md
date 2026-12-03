<p align="center">
  <img src="docs/images/readme-banner.svg" alt="Mumcord: modern voice and chat for any Mumble server" width="100%" />
</p>

<p align="center">
  <a href="https://github.com/Mumcord/mumcord/releases/latest"><img src="https://img.shields.io/github/v/release/Mumcord/mumcord?label=release&color=8b6cff" alt="Latest release" /></a>
  <a href="https://github.com/Mumcord/mumcord/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Mumcord/mumcord/ci.yml?branch=main&label=CI" alt="CI status" /></a>
  <a href="https://github.com/Mumcord/mumcord/releases"><img src="https://img.shields.io/github/downloads/Mumcord/mumcord/total?color=ff9a8b" alt="Downloads" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-AGPL--3.0-blue" alt="Licence: AGPL-3.0" /></a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20FreeBSD-555" alt="Platforms: Windows, macOS, Linux, FreeBSD" />
  <a href="https://scorecard.dev/viewer/?uri=github.com/Mumcord/mumcord"><img src="https://api.scorecard.dev/projects/github.com/Mumcord/mumcord/badge" alt="OpenSSF Scorecard" /></a>
  <a href="https://www.bestpractices.dev/projects/16577"><img src="https://www.bestpractices.dev/projects/16577/badge" alt="OpenSSF Best Practices" /></a>
  <a href="https://crates.io/crates/mumble-client-protocol"><img src="https://img.shields.io/crates/v/mumble-client-protocol?label=crates.io" alt="mumble-client-protocol on crates.io" /></a>
</p>

<p align="center">
  <b>A modern desktop voice client for gaming groups and communities, on the Mumble servers you already run.</b><br />
  <a href="https://mumcord.app">Website</a> ·
  <a href="https://github.com/Mumcord/mumcord/releases/latest">Download</a> ·
  <a href="https://github.com/Mumcord/mumcord/wiki">Wiki</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/screenshots/main-light.png" />
  <img src="docs/images/screenshots/main-dark.png" alt="Mumcord main window: server bar with several servers, channel tree, chat with a reply, code and a link preview, and the member list (demo data)" />
</picture>

## Contents

- [Why Mumcord](#why-mumcord)
- [Features](#features)
- [Quick start](#quick-start)
- [Download](#download)
- [Compatibility](#compatibility)
- [Ecosystem](#ecosystem)
- [Roadmap](#roadmap)
- [Documentation](#documentation)
- [Troubleshooting](#troubleshooting)
- [Building from source](#building-from-source)
- [Contributing](#contributing) · [Privacy](#privacy) · [Code signing](#code-signing) · [Licence](#licence)

## Why Mumcord

- **Works with any standard Mumble server.** A pure client: nothing to install or change on the server. Mumble 1.4 and newer are fully supported.
- **Chat that feels current.** Replies, quotes, images, link previews, mentions and history sync, next to low-latency Mumble voice.
- **Several servers at once, your colours.** Stay connected to up to 5 servers (configurable up to 15) and pick or build themes, per server if you like.
- **Privacy first.** No telemetry, TLS always on, your identity kept in the system's secure storage, and every network connection documented.

## Features

|                                           |                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| ----------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Voice**                                 | Push-to-talk (keys and mouse buttons, also on Wayland), voice activation or always on · AI noise suppression, echo cancellation and automatic gain · music quality · per-person volume · Classic and Rich sound themes · positional audio with the official game plugins, a viewer that shows where people are and hotkeys to switch it on or off in game **(Beta)** · listen to other channels without joining, each with its own volume, quieter while your own channel talks · keep music and games from your speakers out of the microphone on Linux with PipeWire **(Beta)** · read new messages and events aloud with the system's voice · a hotkey and menu entry to go back to the previous channel · local mutes kept across restarts or, if you like, forgotten at every start · record calls locally into one Opus or WAV file, or one file per person, with the REC marker everyone sees · remote control from scripts and desktop shortcuts (`mumcord rpc togglemute`, D-Bus on Linux), off by default ([guide](docs/remote-control.md)) |
| **Chat**                                  | Images, link previews and player cards · message cards for bot and status messages · replies and quotes · @mentions · code highlighting · history sync between Mumcord users, paging back as far as a history bot shares, over direct connections when possible ([details](docs/history-sync.md)) · search a chat's messages, optionally also the server's history bot · edit and delete your own messages · messages and menu entries from server scripts · full-size images on demand **(Beta)** · follow text channels without joining · rich-text comment editor · `#` channel mentions that link to the channel                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| **Multi-server and themes**               | Up to 5 servers connected (1–15), voice on one, chat and badges on all · auto-connect at start · join by domain when the server publishes a DNS SRV record · access tokens and channel passwords per server, kept in the system's secure storage · preset and custom colour themes, each in dark and light, with slim scrollbars in the theme's colours · share a theme as a code, set one per server                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| **Watch party and screen sharing (Beta)** | Watch YouTube together with a shared playlist **(Beta)** · share a window or screen at up to 1080p30 with AV1 or VP9 (picked automatically) and sound on Windows, macOS and Linux, to up to 8 people over direct connections or, through a server relay that broadcasts, once for up to 25 viewers, end-to-end encrypted · a start dialog and a live Quality menu · its own volume for the shared sound **(Beta)**                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| **Administration**                        | Drag channels to move or reorder them · permissions view with readable rules and groups · bans, on Mumble 1.6 also by IP address only or certificate only · registered users · admin commands such as `/kick`, `/ban` and `/move` in the chat box, with the names completed · kicks and bans named in the activity log, with who did it · a notice when the server's Mumbot or Mumpeer is outdated                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| **Cameras**                               | Turn on your camera through the server's relay (mumpeer), end-to-end encrypted, with a private preview first · camera room above the chat with up to 9 cameras in Grid or Speaker layout, pin, show large and per-person quality · background blur Light or Strong, 18 built-in backgrounds or your own image, changeable while live · cameras beside a screen share or watch party                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| **In-game overlay**                       | See who is talking in game: Vulkan layer on Linux (OpenGL launch option, Steam and Proton), click-through window over borderless games on Windows · "Now gaming" status · no overlay on macOS                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| **People**                                | Friends, full profiles with a private note, now playing, connection info (ping, loss, bandwidth) and a weak-connection icon · built for big servers (Ctrl+K search, tested with 1000 people)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| **Privacy and security**                  | No telemetry · TLS with certificate checks and clear warnings · identity in the OS secure storage · link previews behind a privacy switch · logs without chat, names or audio · activity history saved on your device only if you switch it on · a notification choice per kind of activity                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| **Plugins**                               | Optional add-ons from a signed registry, installed in Settings → Plugins with a plain-language permission prompt · sandboxed, nothing preinstalled, need no server changes · plugin API 1.1: activities in the media area, Apps menu entries, a side panel and web dialogs, game data through the relay and short sounds · a security score for unofficial plugins at install and update · official plugins: Poll, Dice roller, Echolings, Mumbot Music and EVE Fit · plugins written for the official Mumble client, installed from a file you choose, each in its own helper process and not sandboxed **(Beta)** ([details](docs/mumble-plugins.md)) · game plugins in their own helper process, so a faulty one cannot close Mumcord                                                                                                                                                                                                                                                                                                              |
| **Everywhere**                            | Windows, macOS, Linux (X11 and Wayland, x86_64 and ARM64, including Raspberry Pi 4) and FreeBSD 15.x · signed package repository for Linux and FreeBSD · 28 languages: all 24 official EU languages, Simplified Chinese, Hindi, Turkish and Klingon · send identities and servers to the coming Android app with a QR code · a short guided tour after the setup wizard · keyboard operation, screen-reader labels, system theme                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| **Everywhere**                            | Windows, macOS, Linux (X11 and Wayland, x86_64 and ARM64, including Raspberry Pi 4) and FreeBSD 15.x · signed package repository for Linux and FreeBSD · 28 languages: all 24 official EU languages, Simplified Chinese, Hindi, Ukrainian and Klingon · send identities and servers to the coming Android app with a QR code · a short guided tour after the setup wizard · keyboard operation, screen-reader labels, system theme                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| **Everywhere**                            | Windows, macOS, Linux (X11 and Wayland, x86_64 and ARM64, including Raspberry Pi 4) and FreeBSD 15.x · signed package repository for Linux and FreeBSD · 28 languages: all 24 official EU languages, Simplified Chinese, Hindi, Norwegian Bokmål and Klingon · send identities and servers to the coming Android app with a QR code · a short guided tour after the setup wizard · keyboard operation, screen-reader labels, system theme                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| **Everywhere**                            | Windows, macOS, Linux (X11 and Wayland, x86_64 and ARM64, including Raspberry Pi 4) and FreeBSD 15.x · signed package repository for Linux and FreeBSD · 28 languages: all 24 official EU languages, Simplified Chinese, Hindi, Icelandic and Klingon · send identities and servers to the coming Android app with a QR code · a short guided tour after the setup wizard · keyboard operation, screen-reader labels, system theme                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| **Everywhere**                            | Windows, macOS, Linux (X11 and Wayland, x86_64 and ARM64, including Raspberry Pi 4) and FreeBSD 15.x · signed package repository for Linux and FreeBSD · 28 languages: all 24 official EU languages, Simplified Chinese, Hindi, Serbian and Klingon · send identities and servers to the coming Android app with a QR code · a short guided tour after the setup wizard · keyboard operation, screen-reader labels, system theme                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| **Everywhere**                            | Windows, macOS, Linux (X11 and Wayland, x86_64 and ARM64, including Raspberry Pi 4) and FreeBSD 15.x · signed package repository for Linux and FreeBSD · 28 languages: all 24 official EU languages, Bosnian, Simplified Chinese, Hindi and Klingon · send identities and servers to the coming Android app with a QR code · a short guided tour after the setup wizard · keyboard operation, screen-reader labels, system theme                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| **Everywhere**                            | Windows, macOS, Linux (X11 and Wayland, x86_64 and ARM64, including Raspberry Pi 4) and FreeBSD 15.x · signed package repository for Linux and FreeBSD · 28 languages: all 24 official EU languages, Simplified Chinese, Hindi, Japanese and Klingon · send identities and servers to the coming Android app with a QR code · a short guided tour after the setup wizard · keyboard operation, screen-reader labels, system theme                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| **Everywhere**                            | Windows, macOS, Linux (X11 and Wayland, x86_64 and ARM64, including Raspberry Pi 4) and FreeBSD 15.x · signed package repository for Linux and FreeBSD · 28 languages: all 24 official EU languages, Simplified Chinese, Hindi, Korean and Klingon · send identities and servers to the coming Android app with a QR code · a short guided tour after the setup wizard · keyboard operation, screen-reader labels, system theme                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| **Everywhere**                            | Windows, macOS, Linux (X11 and Wayland, x86_64 and ARM64, including Raspberry Pi 4) and FreeBSD 15.x · signed package repository for Linux and FreeBSD · 28 languages: all 24 official EU languages, Simplified Chinese, Traditional Chinese (Taiwan), Hindi and Klingon · send identities and servers to the coming Android app with a QR code · a short guided tour after the setup wizard · keyboard operation, screen-reader labels, system theme                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| **Everywhere**                            | Windows, macOS, Linux (X11 and Wayland, x86_64 and ARM64, including Raspberry Pi 4) and FreeBSD 15.x · signed package repository for Linux and FreeBSD · 28 languages: all 24 official EU languages, Simplified Chinese, Traditional Chinese (Hong Kong), Hindi and Klingon · send identities and servers to the coming Android app with a QR code · a short guided tour after the setup wizard · keyboard operation, screen-reader labels, system theme                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |

Plugins: what each official plugin does is in the [plugin wiki](https://github.com/Mumcord/plugins/wiki), the signed [registry](https://github.com/Mumcord/plugins/tree/main/plugins) lists them all, and the [plugin docs](https://mumcord.github.io/plugins/docs/) show how to write your own.

More in the wiki: [Features](https://github.com/Mumcord/mumcord/wiki/Features). Mumcord is in early development; expect rough edges, especially in Beta features.

## Quick start

### 1. Install

**🪟 Windows 10/11:** download the `…_x64-setup.exe` from the **[latest release](https://github.com/Mumcord/mumcord/releases/latest)** and run it.

**🍎 macOS:**

```sh
brew install --cask mumcord/tap/mumcord
```

No Homebrew? Download the `.dmg` for your Mac from the **[latest release](https://github.com/Mumcord/mumcord/releases/latest)** (`…_aarch64.dmg` for Apple Silicon, `…_x64.dmg` for Intel), open it and drag Mumcord into Applications.

**🐧 Linux:**

```sh
curl -fsSL https://github.com/Mumcord/mumcord/releases/latest/download/install.sh | sh
```

The script asks how to install Mumcord. Where your distribution supports it (Debian, Ubuntu, Mint, Fedora, openSUSE, Arch), the default is the signed [package repository](docs/package-repository.md) at `packages.mumcord.app`, so Mumcord then updates with your system's normal updates. You can also pick a downloaded `.deb` or `.rpm` (on Arch: the AUR package `mumcord-bin`) or the AppImage, or choose without being asked: add `-s -- --method repo` (or `package`, `appimage`) after `sh`.

**😈 FreeBSD 15.x (amd64):**

```sh
fetch -qo - https://github.com/Mumcord/mumcord/releases/latest/download/install.sh | sh
```

The script sets up the signed package repository (or, if you choose, downloads the release's `.pkg` and checks it against `SHA256SUMS`), installs the packages it needs and then Mumcord (with sudo or doas when you are not root); after that `pkg upgrade` keeps Mumcord current. Or download `mumcord-<version>.pkg` from the **[latest release](https://github.com/Mumcord/mumcord/releases/latest)** and install it as root with `pkg add ./mumcord-<version>.pkg`.

### 2. Set up

Start Mumcord. The setup wizard walks you through your identity and your microphone. Click **Next** until the end; everything can be changed later.

### 3. Connect

Click **+** (Add a server) in the server bar, enter your Mumble server's address and click **Save and connect**. A domain on its own is enough when the server publishes a DNS SRV record (`_mumble._tcp.<domain>`), as in the official Mumble client.

> **Allow access when asked:** microphone, and on macOS also Local Network. Coming from Mumble? The wizard can import your certificate and servers.

Other packages (portable Windows, `.deb`, `.rpm`, AppImage, AUR, Homebrew on Linux, FreeBSD `.pkg`) are listed under [Download](#download).

## Download

Get the latest build from the [Releases page](https://github.com/Mumcord/mumcord/releases/latest). Every release ships a `SHA256SUMS` file to check your download.

| System                           | Package                                                  | Notes                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| -------------------------------- | -------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Windows** 10/11                | `*-setup.exe` installer or `*-portable.zip`              | Code-signed with a Certum certificate from 0.6.1 on (0.6.0 and older are unsigned: SmartScreen warns, choose "More info" → "Run anyway"). Portable: unpack and run, no installation ([details](docs/windows-portable.md))                                                                                                                                                                                                                                                  |
| **macOS (Apple Silicon)**        | `*_aarch64.dmg`                                          | Signed and notarized since 0.4.1                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| **macOS (Intel)**                | `*_x64.dmg`                                              | Signed and notarized since 0.4.1                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| **Linux and FreeBSD repository** | [packages.mumcord.app](docs/package-repository.md)       | Signed APT, DNF/zypper, pacman and FreeBSD `pkg` repository: Mumcord then updates with `apt upgrade`, `dnf upgrade`, `zypper update`, `pacman -Syu` or `pkg upgrade`. The one-liner sets it up for you; [manual steps and key fingerprint](docs/package-repository.md). The update dialog then shows the package manager command instead of a download link                                                                                                                |
| **Linux** x86_64 and ARM64       | `.deb`, `.rpm`, `.AppImage`                              | The `.deb` and `.rpm` pull in everything they need                                                                                                                                                                                                                                                                                                                                                                                                                         |
| **Arch Linux**                   | AUR `mumcord-bin`                                        | `paru -S mumcord-bin` or `yay -S mumcord-bin`                                                                                                                                                                                                                                                                                                                                                                                                                              |
| **FreeBSD** 15.x, amd64          | `mumcord-*.pkg`                                          | Install from the package repository (above), with the one-liner below (`fetch` instead of `curl`; running it again updates) or with `pkg add ./mumcord-<version>.pkg`, update with `pkg upgrade mumcord`. Not available on FreeBSD: camera and AI backgrounds, the in-game overlay, screen-share sound and the window picker (Settings → About says so). Intel graphics need `drm-66-kmod`, real-time audio needs the `realtime` group; `pkg info -D mumcord` repeats both |
| **Homebrew** (macOS, Linux)      | [`mumcord/tap`](https://github.com/Mumcord/homebrew-tap) | macOS: `brew install --cask mumcord/tap/mumcord`. Linux: `brew install mumcord/tap/mumcord` (installs the AppImage; `brew info` lists the system packages it needs)                                                                                                                                                                                                                                                                                                        |

**Linux one-liner** (asks whether you want the package repository, a downloaded package or the AppImage; the repository is the default where your distribution supports it):

```sh
curl -fsSL https://github.com/Mumcord/mumcord/releases/latest/download/install.sh | sh
```

**FreeBSD one-liner** (sets up the package repository, or installs the release's `.pkg`, and the packages it needs):

```sh
fetch -qo - https://github.com/Mumcord/mumcord/releases/latest/download/install.sh | sh
```

To choose the method without being asked, add `-s -- --method repo` (or `package`, `appimage`; FreeBSD: `repo` or `package`) after `sh`. To remove Mumcord, add `-s -- --uninstall` (on FreeBSD it uses `pkg delete`); it also removes the package repository setup. Settings and your certificate stay.

- **Processor (Intel and AMD):** from 0.11.0 on Mumcord needs SSE4.2 (the x86-64-v2 level): Intel Core i from 2008 on, AMD from Bulldozer (2011) on. Intel Core 2, AMD Phenom II and Athlon II are no longer supported; there Mumcord stops with "Illegal instruction". ARM64 and Apple Silicon are not affected.
- **macOS Local Network:** macOS 15 and later ask whether Mumcord may find devices on your local network. Allow it, or servers in your home network fail with "No route to host" (change it later in System Settings → Privacy & Security → Local Network).
- **Raspberry Pi 4:** use the ARM64 packages on 64-bit Raspberry Pi OS. Push-to-talk needs a desktop with the GlobalShortcuts portal (the stock labwc desktop has none; use the XWayland compatibility mode) and your first identity needs an unlocked default keyring. Details in [docs/raspberry-pi.md](docs/raspberry-pi.md).
- **macOS plugins:** Mumcord 0.6.0 on macOS closes as soon as a plugin starts. Update to 0.6.1 or newer.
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
<summary><b>Keeping other apps' sound out of your microphone (Beta): what each system supports</b></summary>

With speakers, your microphone also hears the music, videos and games your computer plays. Echo cancellation alone only removes what Mumcord itself plays (the other people's voices). With _Settings → Voice → Also remove other apps' sound_ switched on, Mumcord also listens to everything the output device plays and subtracts it from your microphone. That sound is used only for this, only while you are connected, and is never sent, recorded or stored. The option is off by default; with headphones you do not need it.

|                            | Other apps' sound                                                                                       |
| -------------------------- | ------------------------------------------------------------------------------------------------------- |
| **Linux with PipeWire**    | Available. Sound mixers show a recording stream named "Mumcord echo reference" while it runs; no prompt |
| **Linux without PipeWire** | Not available (PulseAudio only, plain ALSA); the switch says "Needs PipeWire"                           |
| **Windows**, **macOS**     | Not available yet; planned                                                                              |
| **FreeBSD**                | Not available                                                                                           |

Limits: it needs echo cancellation and does not work in low-latency mode. Only sound on the output device Mumcord plays to is removed, so music on your speakers while Mumcord plays to a headset stays in the microphone. Expect "clearly quieter", not "always gone": loud music through small speakers distorts, and distortion cannot be subtracted completely. If the capture stops working, Mumcord goes back to removing only its own sound and keeps trying; the line below the switch shows the state.

</details>

## Compatibility

- **Unmodified servers.** Mumcord speaks the standard Mumble protocol and needs nothing on the server: no plugins, no companion service, no config changes. Mumble 1.4 and newer are fully supported; older servers work on a best-effort basis and features they lack are hidden.
- **Mumcord extras ride on plugin data.** Features like history sync, full-size images, watch parties and screen-share signalling travel over Mumble's standard plugin data channel ([Plugin data protocol](https://github.com/Mumcord/mumcord/wiki/Plugin-Data-Protocol)).
- **Mixed rooms just work.** People on the official Mumble client still see normal chat: replies arrive as readable quotes, and Mumcord-only features stay invisible to them.

Mumcord is compatible with Mumble but **not affiliated with or endorsed by the Mumble project**, and does not use the Mumble logo.

## Ecosystem

| Project                                                                                                                          | What it is                                                                                                                                                                                                  |
| -------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Mumcord/mumbot](https://github.com/Mumcord/mumbot)                                                                              | Webhook bot for posting into Mumble channels, history bot that shares a channel's older messages and answers searches, and the scripted test bot the E2E tests use                                          |
| [Mumcord/mumpeer](https://github.com/Mumcord/mumpeer)                                                                            | Optional community relay for direct connections when no direct path is possible; Mumcord has the relay client built in                                                                                      |
| [`mumble-client-protocol`](https://crates.io/crates/mumble-client-protocol)                                                      | Rust library for the Mumble protocol, in its own [repository](https://github.com/Mumcord/mumble-client-protocol)                                                                                            |
| [`mumcord-codec`](https://crates.io/crates/mumcord-codec)                                                                        | Opus codec, jitter buffer, mixer and processing chain, without audio devices (good for headless bots)                                                                                                       |
| [`mumcord-audio`](https://crates.io/crates/mumcord-audio)                                                                        | Audio device input and output on top of `mumcord-codec`                                                                                                                                                     |
| [`hwcodec`](https://crates.io/crates/hwcodec)                                                                                    | AV1 and VP9 video encoders and decoders (graphics card or processor) for screen sharing and cameras, maintained by the Mumcord team in its own [repository](https://github.com/Mumcord/hwcodec) since 0.9.0 |
| [`bgmatte`](https://crates.io/crates/bgmatte)                                                                                    | Camera background blur and background replacement (person segmentation with ONNX Runtime), maintained by the Mumcord team in its own [repository](https://github.com/Mumcord/bgmatte) since 0.10.0          |
| [`mumcord-store`](https://crates.io/crates/mumcord-store), [`mumcord-p2p`](https://crates.io/crates/mumcord-p2p)                 | Local storage and direct connections, on crates.io since 0.4.3                                                                                                                                              |
| [Mumcord/plugins](https://github.com/Mumcord/plugins)                                                                            | Plugin registry, the official plugins, the plugin template and the [plugin docs](https://mumcord.github.io/plugins/docs/)                                                                                   |
| [`mumcord-plugin-sdk`](https://crates.io/crates/mumcord-plugin-sdk), [`mumcord-plugin`](https://crates.io/crates/mumcord-plugin) | SDK and command-line tool for writing Mumcord plugins (`cargo install mumcord-plugin`), on crates.io since 0.6.0                                                                                            |
| [`mumcord-plugins`](https://crates.io/crates/mumcord-plugins)                                                                    | Plugin host: sandboxed WebAssembly runtime, manifest and package handling, on crates.io since 0.6.0                                                                                                         |

## Roadmap

| Stage                                                                                                                                                    | Status                                                                                                                                                                                                                                                                                                              |
| -------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Epic 1: Foundation (everyday client, chat, in-game, people)                                                                                              | Released, 0.1.0 to 0.3.1                                                                                                                                                                                                                                                                                            |
| Epic 2: Multi-server and themes, watch party and screen sharing                                                                                          | Released, 0.4.0 to 0.4.3                                                                                                                                                                                                                                                                                            |
| Epic 3: Comfort and polish (hotkeys, tray, whisper, Do Not Disturb, …)                                                                                   | Released, 0.5.0                                                                                                                                                                                                                                                                                                     |
| Epic 3.1: Plugin system and the official plugins                                                                                                         | Released, 0.6.0; fixes in [0.6.1](https://github.com/Mumcord/mumcord/milestone/10)                                                                                                                                                                                                                                  |
| Epic 4.1: File sharing, camera sharing, screen-sharing upgrade and plugin platform 1.1                                                                   | Released, 0.7.0 to 0.7.2                                                                                                                                                                                                                                                                                            |
| Epic 4: Admin features (channels, permissions, bans, registered users, admin commands)                                                                   | Released, 0.8.0                                                                                                                                                                                                                                                                                                     |
| 0.9.0: video codecs as the open-source `hwcodec` crate, crash and freeze reports on Linux, engine groundwork for the phone apps                          | Released, 0.9.0                                                                                                                                                                                                                                                                                                     |
| 0.10.0: package repository for Linux and FreeBSD, "Always on" talk mode, access tokens, DNS SRV records, Simplified Chinese                              | Released, 0.10.0                                                                                                                                                                                                                                                                                                    |
| 0.11.0: read aloud, call recording, listening to other channels, history sync with search, editing and deleting messages, Mumble plugins, remote control | Ready on `main`, ships as 0.11.0                                                                                                                                                                                                                                                                                    |
| Epic 5: Android and iOS apps                                                                                                                             | In progress: the Android app is functionally complete ([draft pull request](https://github.com/Mumcord/mumcord-mobile/pull/29) in [mumcord-mobile](https://github.com/Mumcord/mumcord-mobile)), iOS is paused until Android is finished; see the [Epic 5](https://github.com/Mumcord/mumcord/milestone/6) milestone |
| Epic 6: Release and distribution (store listings)                                                                                                        | Later, see the [Epic 6](https://github.com/Mumcord/mumcord/milestone/5) milestone                                                                                                                                                                                                                                   |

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

Bug reports and ideas are welcome via the [issue templates](https://github.com/Mumcord/mumcord/issues/new/choose). For code, read [CONTRIBUTING.md](CONTRIBUTING.md) first: contributions require agreeing to the CLA described there.

## Privacy

Mumcord sends no telemetry. Every network connection it makes is listed in the [privacy policy](PRIVACY.md).

## Code signing

macOS builds are signed and notarized. Windows releases are signed with a Certum code signing certificate (SimplySign) from 0.6.1 on. What is signed, and who builds, reviews and publishes signed releases, is in the [code signing policy](CODE_SIGNING.md).

## Licence

Mumcord is licensed under the [GNU AGPL v3 only](LICENSE) from version 0.2.0. Versions up to and including 0.1.1 were released under the MIT License and stay MIT for those who have them.

Third-party licences, including Mumble's BSD licence for the protocol definitions, are listed in [`THIRD_PARTY_NOTICES`](THIRD_PARTY_NOTICES).
