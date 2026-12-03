# Remote control from scripts

Mumcord can be controlled from other programs on the same computer: a desktop shortcut, a
button box ("Stream Deck" style) or a small script. Typical uses: a mute or push-to-talk key on
Wayland desktops such as Sway or Hyprland, where applications cannot register global keys
themselves; a button that shows whether you are muted; "mute me when the screen locks".

There are two ways in, with the same commands and the same rules:

- the command line, `mumcord rpc <command>`, on Linux, FreeBSD, Windows and macOS;
- D-Bus, on Linux and FreeBSD.

Specification: `specs/23-remote-control-specification.md`.

## Turning it on

Settings → Remote control (the card below Hotkeys):

- **Allow remote control** (off by default). While it is off, Mumcord does not listen for
  commands at all and owns no D-Bus name; every command fails with exit code 3.
- **Allow remote commands to open the microphone** (off by default). Without it, remote
  commands can mute and deafen you but never make you audible: `unmute`, `undeaf`,
  `starttalking`, and `togglemute` / `toggledeaf` in the opening direction are refused with
  exit code 4. Mute, deafen and stop talking always work.
- **Stop remote push-to-talk after** (default 2 minutes, from 30 seconds to 10 minutes): a
  remote push-to-talk hold ends by itself after this time, in case the "stop" command never
  arrives (the compositor restarted, the screen locked while the key was down, a script died).
  Sending `starttalking` again restarts the time, so a key that repeats while held keeps
  talking going.
- **Show a notice when a remote command opens the microphone** (on by default).

The card's status line says whether the command line and D-Bus are ready. "How to use it" opens
this page.

Only programs of the same user on the same computer can send commands. There is no network
access of any kind: no port, no web server. The control socket (or the named pipe on Windows) is
reachable by your user only, and Mumcord checks the caller's user again on every command. No
command returns names of people, channels or servers, chat, addresses or secrets.

A command never starts Mumcord. If it is not running, the command fails with exit code 3. To
start it from a script without showing the window, use `mumcord --hidden`.

## Commands

```text
mumcord rpc <command> [argument]
```

| Command                   | Effect                                                    | Needs the microphone switch |
| ------------------------- | --------------------------------------------------------- | --------------------------- |
| `mute`                    | Mute yourself                                             | no                          |
| `unmute`                  | Unmute yourself                                           | yes                         |
| `togglemute`              | Switch between the two                                    | only when it unmutes        |
| `deaf`                    | Deafen yourself (also mutes)                              | no                          |
| `undeaf`                  | Undeafen yourself                                         | yes                         |
| `toggledeaf`              | Switch between the two                                    | only when it undeafens      |
| `starttalking`            | Hold push-to-talk                                         | yes                         |
| `stoptalking`             | Release push-to-talk                                      | no                          |
| `show`                    | Bring the main window to the front                        | no                          |
| `hide`                    | Hide the main window (to the tray)                        | no                          |
| `togglewindow`            | Show if hidden, hide if shown                             | no                          |
| `open <link>`             | Open a `mumble://` link: connect or join, show the window | no                          |
| `status [field] [--json]` | Print your own state                                      | no                          |

The first eight are the names of the official Mumble client's `rpc` commands, so an existing
shortcut works after replacing `mumble` with `mumcord`. `mumcord rpc --help` lists them.

Commands act on the server that carries your voice. Without a connection, mute and deafen are
remembered for the next time you join voice, exactly like the buttons in the window. Remote
control never makes you join voice; only `open` with a link can, and it always shows the window.

`starttalking` works only in push-to-talk mode (exit code 6 otherwise) and only while voice is
active (exit code 5). While you are muted it succeeds but nothing is sent, like the real key.

`open` hands a `mumble://` (or `mumcord://`) link to Mumcord exactly like clicking it: a saved
server connects, or the channel is joined, and the window comes to the front. It does not wait
for the connection. Other links are refused with exit code 2. The link is never written to the
log, because it can contain a password.

All output is English, whatever language the app uses, so scripts keep working.

## Exit codes

| Code | Meaning                                                             | Message                                                                               |
| ---- | ------------------------------------------------------------------- | ------------------------------------------------------------------------------------- |
| 0    | Done (also when the state already was the wanted one)               |                                                                                       |
| 1    | Unexpected internal error                                           | `internal error`                                                                      |
| 2    | Unknown command or wrong arguments                                  | usage text                                                                            |
| 3    | Mumcord is not running, or remote control is turned off             | `Mumcord is not running, or remote control is turned off (Settings → Remote control)` |
| 4    | Not allowed by the settings (the command would open the microphone) | `this command opens the microphone; allow it in Settings → Remote control`            |
| 5    | Needs voice, but voice is not active on any server                  | `not in voice`                                                                        |
| 6    | Push-to-talk is not the active talk mode                            | `push-to-talk is not the active talk mode`                                            |
| 7    | Too many commands, try again                                        | `busy, try again`                                                                     |
| 8    | Mumcord did not answer within 2 seconds                             | `no answer from Mumcord`                                                              |

Errors are printed as one line `mumcord: <message>` to standard error. Successful commands print
nothing. Mumcord accepts at most 100 commands per second; `mute`, `deaf` and `stoptalking` are
never refused for that reason.

## Status

```console
$ mumcord rpc status
connected=true
voice=true
muted=false
deafened=false
talking=false
talk_mode=push_to_talk
remote_talk=false
```

| Field         | Meaning                                            |
| ------------- | -------------------------------------------------- |
| `connected`   | At least one server connection is up               |
| `voice`       | One of them carries your voice                     |
| `muted`       | You muted yourself (not a mute by a server admin)  |
| `deafened`    | You deafened yourself                              |
| `talking`     | Mumcord is sending your voice right now            |
| `talk_mode`   | `push_to_talk`, `voice_activation` or `continuous` |
| `remote_talk` | Push-to-talk is held by a remote command           |

`mumcord rpc status muted` prints only that value (`true` or `false`), the easy form for shell
scripts. `mumcord rpc status --json` prints the same as one JSON object with `"version": 1`:

```json
{
  "version": 1,
  "connected": true,
  "voice": true,
  "muted": false,
  "deafened": false,
  "talking": false,
  "talk_mode": "push_to_talk",
  "remote_talk": false
}
```

The exit code is 0 whenever the status could be read; the values are in the output. New fields
may be added at the end in later versions; existing ones never change their meaning. The status
contains nothing about anyone else.

## D-Bus (Linux and FreeBSD)

While remote control is on, Mumcord owns the name `app.mumcord.client.RemoteControl` on your
session bus (never the system bus, and never a session bus reached over TCP).

- Object: `/app/mumcord/client/RemoteControl`
- Interface: `app.mumcord.client.RemoteControl1`

| Member                                                                       | Kind                          |
| ---------------------------------------------------------------------------- | ----------------------------- |
| `Mute`, `Unmute`, `ToggleMute`                                               | method                        |
| `Deafen`, `Undeafen`, `ToggleDeafen`                                         | method                        |
| `StartTalking`, `StopTalking`                                                | method                        |
| `ShowWindow`, `HideWindow`, `ToggleWindow`                                   | method                        |
| `OpenUrl(s url)`                                                             | method                        |
| `Connected`, `Voice`, `Muted`, `Deafened`, `Talking`, `RemoteTalk` (boolean) | read-only property            |
| `TalkMode` (string: `push_to_talk`, `voice_activation`, `continuous`)        | read-only property            |
| `org.freedesktop.DBus.Properties.PropertiesChanged`                          | signal, at most 10 per second |

The same rules apply as on the command line. Refusals are the errors
`app.mumcord.client.RemoteControl1.Error.NotAllowed`, `.NotInVoice`, `.NotApplicable` and
`.Busy` (exit codes 4 to 7); a link that is not `mumble://` or `mumcord://` gives
`org.freedesktop.DBus.Error.InvalidArgs`. There is no D-Bus activation: a call never starts
Mumcord. If another program already holds the name (for example a second Mumcord with another
profile), the card shows "D-Bus: not available" and the command line keeps working.

A D-Bus call needs no program start, so it is the fastest way in. It is the recommended way for
push-to-talk with the AppImage (see [Platforms](#platforms)).

```sh
# busctl (systemd)
busctl --user call app.mumcord.client.RemoteControl /app/mumcord/client/RemoteControl \
  app.mumcord.client.RemoteControl1 ToggleMute
busctl --user get-property app.mumcord.client.RemoteControl /app/mumcord/client/RemoteControl \
  app.mumcord.client.RemoteControl1 Muted

# gdbus (GLib)
gdbus call --session --dest app.mumcord.client.RemoteControl \
  --object-path /app/mumcord/client/RemoteControl \
  --method app.mumcord.client.RemoteControl1.OpenUrl 'mumble://mumble.example.org/Lobby'
gdbus monitor --session --dest app.mumcord.client.RemoteControl
```

### Coming from Mumble's D-Bus interface

Mumcord does not answer on Mumble's own name (`net.sourceforge.mumble.mumble`): many people keep
Mumble installed next to Mumcord, and two programs cannot hold one name. Mumble's calls that hand
out other people's data (`getCurrentUrl`, `getTalkingUsers`) have no equivalent on purpose.

| Mumble call                      | Mumcord call                    |
| -------------------------------- | ------------------------------- |
| `setSelfMuted(true)` / `(false)` | `Mute` / `Unmute`               |
| `toggleSelfMuted`                | `ToggleMute`                    |
| `setSelfDeaf(true)` / `(false)`  | `Deafen` / `Undeafen`           |
| `toggleSelfDeaf`                 | `ToggleDeafen`                  |
| `isSelfMuted`, `isSelfDeaf`      | properties `Muted`, `Deafened`  |
| `startTalking`, `stopTalking`    | `StartTalking`, `StopTalking`   |
| `openUrl(url)`                   | `OpenUrl(url)`                  |
| `focus`                          | `ShowWindow`                    |
| `getTransmitMode`                | property `TalkMode` (read only) |

## Push-to-talk on Wayland desktops

Bind one command to the key press and another to the release. Use the compositor's "no repeat"
option where it has one, so a held key does not start dozens of programs; a repeat would be
harmless anyway (it only restarts the safety limit).

### Sway

```text
bindsym --no-repeat F13 exec mumcord rpc starttalking
bindsym --release F13 exec mumcord rpc stoptalking
bindsym Pause exec mumcord rpc togglemute
```

### Hyprland

`bind` runs on press, `bindr` on release:

```text
bind = , F13, exec, mumcord rpc starttalking
bindr = , F13, exec, mumcord rpc stoptalking
bind = , Pause, exec, mumcord rpc togglemute
```

### With the AppImage: the same through D-Bus

```text
# Sway
bindsym --no-repeat F13 exec busctl --user call app.mumcord.client.RemoteControl /app/mumcord/client/RemoteControl app.mumcord.client.RemoteControl1 StartTalking
bindsym --release F13 exec busctl --user call app.mumcord.client.RemoteControl /app/mumcord/client/RemoteControl app.mumcord.client.RemoteControl1 StopTalking

# Hyprland
bind = , F13, exec, busctl --user call app.mumcord.client.RemoteControl /app/mumcord/client/RemoteControl app.mumcord.client.RemoteControl1 StartTalking
bindr = , F13, exec, busctl --user call app.mumcord.client.RemoteControl /app/mumcord/client/RemoteControl app.mumcord.client.RemoteControl1 StopTalking
```

### KDE Plasma and GNOME

Both offer the GlobalShortcuts portal on Wayland, so Mumcord's own hotkeys (Settings → Hotkeys)
already work there, push-to-talk included; that is the better choice.

Their own custom shortcuts run a command when the key is pressed and offer no command for the
release, so they suit `togglemute` but not push-to-talk. KDE's bug tracker describes global
shortcuts as firing on key press ([KDE bug 459384](https://bugs.kde.org/show_bug.cgi?id=459384),
a duplicate of [420493](https://bugs.kde.org/show_bug.cgi?id=420493)); this was not tested on a
Plasma session for this page.

A mute toggle in Plasma 6: System Settings → Keyboard → Shortcuts → Add New → Command or Script,
command `mumcord rpc togglemute`, then assign a key.

## Button boxes ("Stream Deck" style)

Most button-box tools run a command when a button is pressed and can set the button's picture
from a script. This one toggles mute and prints which picture to show:

```sh
#!/bin/sh
# Toggle mute and print the picture for the button.
mumcord rpc togglemute || exit $?
if [ "$(mumcord rpc status muted)" = "true" ]; then
  echo muted.png
else
  echo unmuted.png
fi
```

Unmuting from the button needs "Allow remote commands to open the microphone".

## Mute when the screen locks

On desktops with systemd-logind (most Linux desktops) the session's `LockedHint` property turns
`true` when the screen locks:

```sh
#!/bin/sh
# Mutes Mumcord whenever the screen locks. Start it with your desktop session.
session=$(busctl call org.freedesktop.login1 /org/freedesktop/login1 \
  org.freedesktop.login1.Manager GetSession s auto | cut -d'"' -f2)
gdbus monitor --system --dest org.freedesktop.login1 --object-path "$session" |
  while read -r line; do
    case "$line" in
      *"'LockedHint': <true>"*) mumcord rpc mute ;;
    esac
  done
```

`mute` never needs the microphone switch, so this works with only "Allow remote control" on.

## Platforms

- **deb, rpm, AUR, FreeBSD package:** `mumcord` is on the `PATH`: `mumcord rpc …`.
- **AppImage:** `/path/to/Mumcord.AppImage rpc …` works, but each call first unpacks the AppImage,
  which often takes 100–300 ms. Fine for mute; for push-to-talk use D-Bus, which needs no program
  start.
- **macOS:** the program is inside the app bundle:
  `/Applications/Mumcord.app/Contents/MacOS/mumcord rpc togglemute`. It shows no Dock icon and no
  window. For a short name, once: `ln -s /Applications/Mumcord.app/Contents/MacOS/mumcord ~/.local/bin/mumcord`
  (with `~/.local/bin` on your `PATH`). `open -a Mumcord --args rpc mute` does **not** work:
  macOS does not pass arguments to an application that is already running.
- **Windows:** use `mumcord-rpc.exe` next to `Mumcord.exe` (installer and portable zip). It takes
  the same commands without the word `rpc`, prints into Command Prompt and PowerShell and returns
  the exit codes:

  ```bat
  "%LOCALAPPDATA%\Mumcord\mumcord-rpc.exe" togglemute
  "%LOCALAPPDATA%\Mumcord\mumcord-rpc.exe" status muted
  ```

  `Mumcord.exe rpc togglemute` keeps working from shortcuts and tools such as AutoHotkey, but as a
  window program it prints nothing into a terminal; only its exit code reports the result. Adjust
  the folder if you installed Mumcord elsewhere.

Scripts use the command line or D-Bus, never the control socket directly: its format is internal
and may change.

## Troubleshooting

| Exit code | What to check                                                                                                                               |
| --------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| 2         | The command name is exact and lower case (`togglemute`, not `toggle-mute`); `open` needs a `mumble://` link; `mumcord rpc --help` lists all |
| 3         | Mumcord runs as the same user, and Settings → Remote control → "Allow remote control" is on                                                 |
| 4         | The command would make you audible: turn on "Allow remote commands to open the microphone"                                                  |
| 5         | `starttalking` needs voice: join a channel first                                                                                            |
| 6         | `starttalking` needs push-to-talk as the talk mode (Settings → Voice)                                                                       |
| 7         | A script sends too many commands: more than 100 per second                                                                                  |
| 8         | Mumcord is busy or stuck; try again, and restart it if this repeats                                                                         |

Push-to-talk stops by itself after a while: that is the safety limit (Settings → Remote control →
"Stop remote push-to-talk after"). Send `starttalking` again, or make the key repeat.
