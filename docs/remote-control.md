# Remote control from scripts

Mumcord can be controlled from other programs on the same computer: a desktop shortcut, a
button box ("Stream Deck" style) or a small script. Typical use: a mute or push-to-talk key on
Wayland desktops such as Sway or Hyprland, where applications cannot register global keys
themselves. Specification: `specs/23-remote-control-specification.md`.

This page is a short first version. The full guide with tested examples for each desktop, D-Bus
and `status` follows in a later release.

## Turning it on

Settings → Remote control (the card below Hotkeys):

- **Allow remote control** (off by default). While it is off, Mumcord does not listen for
  commands at all.
- **Allow remote commands to open the microphone** (off by default). Without it, remote
  commands can mute and deafen you but never make you audible: `unmute`, `undeaf`,
  `starttalking`, and `togglemute` / `toggledeaf` in the opening direction are refused.
- **Stop remote push-to-talk after** (default 2 minutes): a remote push-to-talk hold ends by
  itself after this time, in case the "stop" command never arrives.

Only programs of the same user on the same computer can send commands. There is no network
access of any kind.

## Commands

```text
mumcord rpc <command>
```

| Command        | Effect                             | Needs the microphone switch |
| -------------- | ---------------------------------- | --------------------------- |
| `mute`         | Mute yourself                      | no                          |
| `unmute`       | Unmute yourself                    | yes                         |
| `togglemute`   | Switch between the two             | only when it unmutes        |
| `deaf`         | Deafen yourself (also mutes)       | no                          |
| `undeaf`       | Undeafen yourself                  | yes                         |
| `toggledeaf`   | Switch between the two             | only when it undeafens      |
| `starttalking` | Hold push-to-talk                  | yes                         |
| `stoptalking`  | Release push-to-talk               | no                          |
| `show`         | Bring the main window to the front | no                          |
| `hide`         | Hide the main window               | no                          |
| `togglewindow` | Show if hidden, hide if shown      | no                          |
| `open <link>`  | Open a `mumble://` link            | no                          |

The first eight are the names of the official Mumble client's `rpc` commands, so an existing
shortcut works after replacing `mumble` with `mumcord`. `mumcord rpc --help` lists them.

`mumcord --hidden` starts Mumcord without showing its window. A command never starts Mumcord:
if it is not running, the command fails with exit code 3.

## Exit codes

| Code | Meaning                                                             |
| ---- | ------------------------------------------------------------------- |
| 0    | Done (also when the state already was the wanted one)               |
| 1    | Unexpected internal error                                           |
| 2    | Unknown command or wrong arguments                                  |
| 3    | Mumcord is not running, or remote control is turned off             |
| 4    | Not allowed by the settings (the command would open the microphone) |
| 5    | Needs voice, but voice is not active on any server                  |
| 6    | Push-to-talk is not the active talk mode                            |
| 7    | Too many commands, try again                                        |
| 8    | Mumcord did not answer within 2 seconds                             |

Messages are always English, whatever language the app uses.

`open` hands a `mumble://` (or `mumcord://`) link to Mumcord exactly like clicking it: a saved
server connects, or the channel is joined, and the window comes to the front. It does not wait
for the connection. Other links are refused with exit code 2.

## D-Bus (Linux and FreeBSD)

While remote control is on, Mumcord owns `app.mumcord.client.RemoteControl` on your session bus.
Object `/app/mumcord/client/RemoteControl`, interface `app.mumcord.client.RemoteControl1`, methods
`Mute`, `Unmute`, `ToggleMute`, `Deafen`, `Undeafen`, `ToggleDeafen`, `StartTalking`,
`StopTalking`, `ShowWindow`, `HideWindow`, `ToggleWindow` and `OpenUrl(s)`. Same rules as the
command line; refusals are the errors `app.mumcord.client.RemoteControl1.Error.NotAllowed`,
`.NotInVoice`, `.NotApplicable` and `.Busy`.

```sh
busctl --user call app.mumcord.client.RemoteControl /app/mumcord/client/RemoteControl \
  app.mumcord.client.RemoteControl1 ToggleMute
```

## Push-to-talk on Sway

```text
bindsym --no-repeat F13 exec mumcord rpc starttalking
bindsym --release F13 exec mumcord rpc stoptalking
```

## Platforms

- Linux and FreeBSD: `mumcord rpc …`. The AppImage works too, but each call first unpacks the
  AppImage, which can take a few hundred milliseconds.
- macOS: `/Applications/Mumcord.app/Contents/MacOS/mumcord rpc …`.
- Windows: `Mumcord.exe rpc …` from a shortcut or a tool such as AutoHotkey. It reports only
  through its exit code; it prints nothing into a terminal.
