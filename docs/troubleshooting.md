# Troubleshooting

## Twitch asks for H.264 although gst-libav is installed

Applies to: Linux AppImage, watch parties and embedded videos (issue #567).

Older AppImages, including 0.7.0, tried to load the system's gst-libav into their bundled
GStreamer. On rolling distributions such as Arch, the system plugin can require a newer
GStreamer than the AppImage contains. Installing gst-libav again does not fix that mismatch.
YouTube may still work because it also offers VP9, while Twitch requires H.264.

Update Mumcord: current Linux packages carry their own compatible H.264 and AAC decoders, and
the AppImage no longer loads system GStreamer plugins. If you cannot update or the AppImage
still cannot play H.264, use your distribution's package (the AUR package on Arch), which uses
system GStreamer, or open the video in your browser. For a current AppImage, include the
`H.264 support` or `the bundled gst-libav did not load` log entry in a bug report.

## Mumcord closed or froze on Linux without a crash dialog

Applies to: Linux, 0.9.0 and later.

Open **Settings → Advanced & Developer → Crash reports**. Mumcord saves a report in these cases,
and uploads one only when you choose to:

- **Unexpected exit:** Mumcord ended without shutting down. The report's `ended by:` line says
  what the system journal recorded about that run, for example `SIGKILL (from outside the app)`,
  `out-of-memory killer`, `systemd-oomd (memory pressure)` or the kernel's real-time watchdog.
  When the journal has nothing or cannot be read, the line says `unknown` and why.
- **Freeze:** the window did not answer for about 8 seconds. The report holds where each thread
  was busy (code locations and thread names only). Mumcord keeps running and continues normally
  if the window answers again; at most 3 such reports are written per run.
- **Real-time overrun:** an audio thread ran past its real-time budget. This is not a crash and
  the app keeps running; at most one such report is written per run.

Attach the report to a bug report. Since 0.9.0 only Mumcord's audio threads run at real-time
priority, which fixes the case where Linux ended the whole app on a very busy computer
(issue #844).

## Mumcord stops reconnecting to a server

Applies to: all systems, 0.9.0 and later.

Some servers accept the login and close the connection right away; standard Mumble servers do
that without any message to a client whose certificate is banned. Mumcord counts such short
connections like failed attempts and stops after 10, with a message saying what happened. A
connection that held for 10 seconds or more reconnects as before. If you did not expect to be
banned, ask the server's administrators.

## Read aloud is greyed out

Applies to: Linux and FreeBSD, 0.11.0 and later.

Read aloud (Settings → Chat & Notifications) uses the system's speech service, Speech Dispatcher,
and one of its voices. Mumcord does not bring them along and does not need them to start, so the
switch is disabled with the reason until both are installed. Install them with the package manager,
then choose "Check again" in the card; no restart is needed:

| System               | Command                                                          |
| -------------------- | ---------------------------------------------------------------- |
| Debian, Ubuntu, Mint | `sudo apt install speech-dispatcher espeak-ng`                   |
| Fedora               | `sudo dnf install speech-dispatcher speech-dispatcher-espeak-ng` |
| openSUSE             | `sudo zypper install speech-dispatcher espeak-ng`                |
| Arch                 | `sudo pacman -S speech-dispatcher espeak-ng`                     |
| FreeBSD              | `pkg install speech-dispatcher espeak-ng`                        |

The AUR package lists `speech-dispatcher` as an optional dependency and the FreeBSD package names
it in its install message. The `.deb` and `.rpm` packages do not mention it yet: the bundler that
builds them offers only hard and recommended dependencies, and a recommended one would install the
speech service for everyone although Read aloud is off by default. The AppImage uses the service
of the system it runs on.

## OpenGL games need a launch option

Applies to: Linux, in-game overlay.

Mumcord's in-game overlay loads into games through a Vulkan layer. Native games that draw with OpenGL (for example Unity games that force OpenGL) do not use Vulkan, so the overlay does not appear in them by default.

Fix, once per game:

1. In Mumcord open **Settings → Overlay** and turn the **In-game overlay** on.
2. Under **OpenGL games** press **Copy**. The text looks like `LD_PRELOAD=<data folder>/app.mumcord.client/overlay-layer/current/libmumcord_overlay_layer.so %command%`.
3. In Steam open the game's **Properties → General → Launch Options** and paste the text.
4. Start the game. Mumcord's log shows `a game connected api=OpenGL` and the overlay appears.

Notes:

- The path ends in `current`, a link Mumcord keeps pointed at the installed version. It stays the same after Mumcord updates and after restarting the AppImage, so the launch option does not need to be changed again.
- Add it only to games that need it. Mumcord never sets `LD_PRELOAD` globally.
- Vulkan games need no launch option.
- If the game already has launch options, put the `LD_PRELOAD=...` part first and keep the rest, for example `LD_PRELOAD=... -windowed %command%`.
- Flatpak Steam keeps its own copy of the library in its private data folder; the pasted path is the host path, so check that the game can read it (OpenGL support for Flatpak Steam is not covered here).

## Camera problems

Applies to: camera sharing (0.7.0 and later), all systems.

### The camera button is disabled

Camera sharing always goes through the server's relay (mumpeer), end-to-end encrypted. The button and the "Turn on camera" entry in the Apps menu say why they are disabled:

| Message                                                               | What to do                                                                                   |
| --------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| "This server has no relay, so camera sharing isn't available."        | Ask the server owner to add a mumpeer relay. Mumble servers without one can't carry cameras. |
| "This server's relay is too old for camera sharing."                  | The relay needs an update by its owner.                                                      |
| "This server's relay doesn't allow camera sharing."                   | The relay owner turned cameras off.                                                          |
| "Camera sharing needs the relay. Change it in Privacy & Connections." | Your peer-to-peer setting keeps traffic off the relay. Change it in Settings → Privacy.      |
| "Camera sharing needs a client certificate."                          | Connect with an identity that has a certificate.                                             |

### No camera found

"No camera found. Connect a camera and it appears here." means Mumcord sees no camera. Plug the camera in; the list updates by itself. On Linux, Mumcord asks the desktop's camera portal first and falls back to `/dev/video*` devices.

"Camera stopped: another app is using your camera." means another program holds the camera. Close it and turn the camera on again. "Camera stopped: the camera was disconnected." appears when the camera is unplugged while it is on.

### Camera access denied

| System  | Message                                         | Fix                                                                                                  |
| ------- | ----------------------------------------------- | ---------------------------------------------------------------------------------------------------- |
| Windows | "Windows blocks camera access for desktop apps" | Press **Open camera settings** and allow camera access for desktop apps.                             |
| macOS   | "macOS blocks camera access for Mumcord"        | Press **Open Privacy settings** and allow Mumcord under Camera.                                      |
| Linux   | "Camera access was denied"                      | The desktop's camera portal refused access. Press **Try again** and allow it in the portal's dialog. |

### Blur and backgrounds are not available

Background effects (blur Light or Strong, built-in and own images) run on your own computer with ONNX Runtime, which ships with Mumcord. If it can't be used, the preview says "Background effects are not available on this PC: …" with the reason, and the camera still works without a background:

- "the ONNX Runtime library is missing." The installation is incomplete. Reinstall Mumcord from the official package; the library sits next to `Mumcord.exe` on Windows, in the app bundle on macOS and in `lib/mumcord` on Linux.
- "the ONNX Runtime library failed to load (…)." The library is there but could not be loaded. The log names the reason (`ONNX Runtime failed to load`).

"Your PC is too busy for this background effect. Try None." means the effect can't keep up. Pick None, or set **Settings → Camera → Effect quality** to **Light (saves battery)**.

### Camera stops or doesn't start

- "Camera couldn't start: this server's relay is full right now." or "The camera room is full (9 of 9 cameras)." The relay or the channel has reached its camera limit. Try again later.
- "Camera stopped: the relay isn't reachable" The connection to the relay was lost. Mumcord turns the camera off; turn it on again once the relay is back.
- "Camera couldn't start: too many attempts. Try again in a minute."
