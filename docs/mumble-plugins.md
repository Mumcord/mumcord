# Mumble plugins

Mumcord can run plugins that were written for the official Mumble client. This page explains what they are, how they differ from the other two kinds of plugins in Mumcord, how to install one, and what Mumcord can and cannot protect you from.

Mumble plugins are **off by default** and marked **Beta**. In this first version a Mumble plugin can only read information and receive events; see [What works today](#what-works-today).

## Three kinds of plugins

|                      | Mumcord plugins                                                                             | Mumble plugins                                                                                                           | Game plugins                                                              |
| -------------------- | ------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------- |
| What they are        | Add-ons written for Mumcord                                                                 | Programs written for the official Mumble client (`.mumble_plugin` bundles or a single `.so`, `.dll` or `.dylib` library) | The positional audio plugins that ship with Mumble, one per game          |
| Where                | Settings → Plugins → Mumcord plugins                                                        | Settings → Plugins → Mumble plugins                                                                                      | Settings → Gaming → Game plugins                                          |
| Where they come from | The signed plugin repository, or a repository you add                                       | A file you choose yourself; Mumcord never downloads one                                                                  | Mumcord's own plugin folder and the plugin folders of an installed Mumble |
| Sandboxed            | **Yes.** No access to files, the network or other programs beyond the permissions you grant | **No.** Full access to your computer, like any program you install                                                       | No. They read the position from a running game                            |
| How they run         | Inside Mumcord, in a sandbox                                                                | Each in its own helper process next to Mumcord                                                                           | Each in its own helper process, only while positional audio is on         |

Wherever a Mumble plugin appears, Mumcord shows the chip **Native · full access** (or **Native · sandboxed** while its sandbox is on, see below) next to its name, so the two kinds on the Plugins page cannot be mixed up.

If you install a Mumble plugin that has the same file name as a Game plugin, the installed one wins: the Game plugins entry is never started and points to Plugins → Mumble plugins, so no library runs twice.

## Game plugins

Game plugins (Settings → Gaming → Game plugins, marked **Beta**) follow the same safety rules as Mumble plugins, with less to set up:

- **Listing runs nothing.** Mumcord reads the plugin files only as data: file name, folder, size, fingerprint and the functions the file offers. A file that has never run is listed under its id (its file name without `lib` and extension, for example `gtav`), with the file name and the kind of folder below it, and the state **Needs your confirmation**. The name a plugin reports, such as "Grand Theft Auto V", appears after its first start.
- **One confirmation per file.** Turning a plugin on the first time shows its file, folder, size and fingerprint. Tick "I trust where this file came from" and choose **Turn on**. Afterwards it is one click, as before. If the file changes, the plugin is not started and shows **Changed since you approved it** until you confirm the new file.
- **Updates of an installed Mumble.** In a Mumble installation that only an administrator can change (Linux packages in `/usr/lib/mumble/plugins`, `Program Files\Mumble` on Windows), the confirmation follows an update of the file by itself and the row shows **Updated by your Mumble installation**. On macOS an administrator can usually change `/Applications/Mumble.app` without a password, so there a changed file asks again.
- **Helper processes.** Each plugin that is turned on runs in its own helper process, only while positional audio is on. The helper ends within 5 seconds after you turn positional audio off. A plugin gets the list of running programs to find its game, and nothing else of Mumcord: no servers, people or channels.
- **Crashes.** A plugin that crashes or stops answering ends only its own helper. Mumcord and your call keep running, the row shows **Stopped after a crash** or **Not responding**, and the plugin is turned off; Mumcord does not start it again by itself. Positional audio falls back to Mumble Link if a game delivers it.
- **"Allow Mumble plugins" is not needed** for Game plugins. Starting with `--no-mumble-plugins` stops them too.

Plugins you had turned on before this change keep working without a question: Mumcord confirms their current files for you once, the first time the new version starts, and shows an information line about it. Plugins that were off, and files that appear later, ask first.

## Before you install one

A Mumble plugin is a program. It is **not restricted in any way**: it can read your files, use the internet and see what you type, just like any program you install. In Mumcord it can also see who is on your servers.

Mumcord cannot check a Mumble plugin and does not know who made it. Only install one if you trust its author and got it from the author's own site.

## Turning Mumble plugins on

1. Open **Settings → Plugins** and scroll to **Mumble plugins**.
2. Turn on **Allow Mumble plugins** and confirm the warning.

While the switch is off, Mumcord starts no helper process, loads no Mumble plugin and the install controls are disabled. Turning it off again stops every running Mumble plugin within a few seconds and keeps the installed files, your approvals and the switches for later.

## Installing a Mumble plugin

1. Choose **Install from file…** in the Mumble plugins group, or drop the file onto the group.
2. Pick a `.mumble_plugin` bundle or a single library file for your system (`.so` on Linux, `.dll` on Windows, `.dylib` on macOS).
3. Mumcord inspects the file **without running it** and shows its name, size and fingerprint, and what the plugin could ask for later.
4. Tick **I trust the author of this plugin** and choose **Install**.
5. The plugin is installed **switched off**. Turn it on with its switch.

Good to know:

- Mumcord copies the library into its own data folder (`mumble-plugins`). The file you picked is not touched and not needed afterwards. Mumcord never loads a Mumble plugin from a download folder or from an installed Mumble's plugin folder.
- A bundle can hold libraries for several systems. Mumcord takes only the one for your computer. If there is none, the install stops with "This plugin has no version for this computer". The bundle format only knows Intel and AMD processors, so on ARM computers (for example a Raspberry Pi or an Apple Silicon Mac) only a single library can be installed.
- A file that is not a Mumble plugin is refused before anything runs.
- Nothing is ever fetched from the network. To update a plugin, install the newer file the same way; Mumcord asks for your consent again.
- **Remove** stops the plugin and deletes its folder, your approval and its switches.

## What the fingerprint is for

The fingerprint is the SHA-256 checksum of the library file, shown in groups of four characters with a **Copy** button. It identifies exactly the file you approved:

- If the author publishes a checksum, compare it with the fingerprint in the install dialog before you install.
- Your approval covers that one file only. Before every start Mumcord computes the fingerprint again. If the installed file was changed, the plugin is not started, shows **Changed since you approved it** and needs your approval again (or removal).

The fingerprint is not a signature. Mumcord does not verify who made a plugin and never calls one "verified".

## States

| State                             | What it means                                                                                               | What you can do                             |
| --------------------------------- | ----------------------------------------------------------------------------------------------------------- | ------------------------------------------- |
| Off                               | Installed, not switched on                                                                                  | Turn on, remove                             |
| Starting                          | The helper process is starting                                                                              | Wait                                        |
| Running                           | The plugin runs and answers                                                                                 | Turn off                                    |
| Incompatible                      | The plugin was built for a plugin interface Mumcord does not speak (anything other than 1.0, 1.1 or 1.2)    | Remove                                      |
| Cannot be loaded                  | A system library the plugin needs is missing, the file has the wrong format, or the plugin refused to start | Remove, or try again after fixing the cause |
| Stopped after a crash             | The plugin crashed. Mumcord and your call kept running                                                      | Turn on again, remove                       |
| Not responding                    | The plugin did not answer for 5 seconds and was ended                                                       | Turn on again, remove                       |
| Changed since you approved it     | The installed file is no longer the one you approved                                                        | Review and approve, remove                  |
| Running · audio access turned off | The plugin was too slow with audio, so Mumcord turned its "Audio access" off; the plugin keeps running      | Turn audio access on again                  |

A plugin that crashed or stopped responding stays off until you turn it on again. Nothing restarts by itself.

## What Mumcord protects, and what it cannot

Every Mumble plugin runs in its own small helper program (`mumcord-mumble-plugin-host`), not inside Mumcord.

**What this protects:**

- A crashing or hanging plugin ends only its helper. Mumcord keeps running and your call is not interrupted.
- A plugin cannot read or damage Mumcord's memory. The helper never receives your client certificate or its key, server passwords, access tokens, chat messages or Mumcord's database.
- A plugin gets exactly what the Mumble plugin interface offers: who is on the servers you are connected to, with names, channels, comments and certificate hashes, and events such as joining, leaving and talking.

**What this does not protect:**

- The helper is **not a sandbox** unless you turn on the sandbox below. Without it the plugin has your full rights on the computer: it can read and change your files (including Mumcord's own files in your profile), use the network, and start other programs.
- Mumcord cannot see or limit what a plugin does outside the plugin interface, for example what it sends to the internet, except as far as the sandbox blocks it.

**Optional sandbox (since 0.14.0).** In a plugin's **Details**, turn on **Run in a sandbox**. It is off by default; a running plugin starts again when you change it. The helper then restricts itself before the plugin is loaded, and the details list what the sandbox blocks on your computer and what it does not:

| System  | Without "Positional data"                                                             | With "Positional data"                                                                 |
| ------- | ------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------- |
| Linux   | No network, no starting programs, no reading or changing your files (needs Landlock)  | No network, no starting programs, no changing your files; reading files stays possible |
| Windows | No starting programs, no changing your files; the network stays open                  | No starting programs; files and network stay open                                      |
| macOS   | No network, no starting programs, no changing your files, no reading your home folder | Same                                                                                   |
| FreeBSD | No opening files, no network, no starting programs                                    | Not restricted                                                                         |

Positional plugins keep reading the game's memory; that is why the sandbox leaves more open for them. A blocked action fails inside the plugin; if the plugin then cannot be loaded, crashes or stops answering, its row says the sandbox may be the cause, and you can turn the sandbox off to try without it.

Mumcord sends no information about your installed Mumble plugins anywhere. A crash of a Mumble plugin is noted on your computer only and is never part of Mumcord's crash reports.

## What works today

- **Always works:** installing, removing, switching on and off; the plugin's name, version, author and description; the events for connecting, disconnecting and synchronising with a server, entering and leaving channels, users and channels being added, removed or renamed, and who is talking; reading users, channels, names, comments, channel descriptions, certificate hashes and your own mute, deafen and transmission state; reading the settings Mumcord shares with Mumble (voice-activation threshold, positional audio distances); playing a short sound file (at most 10 MiB, and within the limits of Mumcord's notification sounds) on your speakers, never into your microphone; writing lines to Mumcord's log.
- **Only with its switch** (in the plugin's details, all off after install):
  - **Act for me:** changing how you transmit, moving people, muting and deafening, setting your comment and changing the three shared settings. It behaves exactly as if you did it, including the server's permissions, and is limited to 10 requests per second.
  - **Plugin messages:** sending data to other users and receiving theirs, at most one message per second (five at once), and always after Mumcord's own data. Data under Mumcord's own names (`mumcord.…`) can never be sent or received by a plugin, and data from people you blocked never reaches it.
  - **Positional data:** the plugin delivers a game's position for positional audio, like a Game plugin, while positional audio is on. The row then says "Running · delivering positions". Some anti-cheat systems may flag plugins that read game memory.
  - **Keyboard:** not available yet. Mumcord's global shortcuts only see the keys bound to them, so the switch says "Not available on this system".
  - **Audio access:** the plugin hears your microphone (after Mumcord's own noise suppression and echo cancellation), every voice you hear and the final mix, and may change them, for example to make voices sound like a radio. The first time you turn it on Mumcord asks once more. The plugin's audio work runs in its helper, never in Mumcord's audio: each path the plugin uses gets 10 ms of delay while the switch is on, and nothing changes while it is off. A plugin has 2 ms per 10 ms of audio. When it takes longer, that piece of audio passes unchanged; if that happens more than 50 times within 10 seconds, or the plugin does not answer for a second, Mumcord turns "Audio access" off, tells the plugin and shows "Audio access was turned off: the plugin was too slow". The plugin keeps running otherwise, and you can turn audio access on again. With two plugins using the same path, each adds its own 10 ms; a plugin that changes both single voices and the final mix delays what you hear by 20 ms. When you are connected to several servers at once, the plugin gets the audio of the first connection that starts sending or playing.
- **Updates:** if a running plugin says a newer version exists, its row shows the address as plain text with "Copy address". Mumcord never opens or downloads it. Installing the newer file asks for your consent again and whether to keep the plugin's switches; switches for abilities the old version did not have stay off.
- A plugin that asks for something it may not do gets an error answer; it does not crash and nothing happens.

These switches control what a plugin does through Mumcord. They do not limit what it can do on your computer (see above).

Positional audio for games still comes from the Game plugins (Settings → Gaming) and Mumble Link as well; only one source is active at a time.

## Starting without Mumble plugins

Start Mumcord with `--no-mumble-plugins` to keep every Mumble plugin and every Game plugin stopped for that run:

```sh
mumcord --no-mumble-plugins
```

Stored settings are not changed, so the next normal start runs your enabled plugins again. Use it when a plugin causes trouble right at start.

## Troubleshooting

- **"Cannot be loaded" on macOS:** the library needs something that is missing on your Mac, is built for the other processor type, or macOS refuses it because it was downloaded with a browser. Mumcord shows the state instead of failing silently; ask the plugin's author for a build that loads on your Mac.
- **"Cannot be loaded" on Windows or Linux:** the plugin needs a system library that is not installed (often a Visual C++ runtime on Windows). The plugin's author can say which.
- **"This plugin has no version for this computer":** the bundle has no library for your operating system and processor. Ask the author for one, or install the single library file if you have it.
- **A plugin does nothing:** it may need one of its switches, or an ability that is not supported yet (see above).
- **Every plugin shows "Cannot be loaded":** the helper program (`mumcord-mumble-plugin-host`) may be missing from your installation. It ships in every official package; reinstall Mumcord. Game plugins use the same helper.
- **A Game plugin asks again after a Mumble update:** its file changed in a folder you can write to (your own Mumble folder, or Mumble on macOS). Check that you updated Mumble yourself, then confirm the new file.
