# Privacy policy

Mumcord is a desktop voice chat client for Mumble servers. This policy describes every network connection Mumcord makes, what it stores on your computer, and how to switch optional features off. It applies to the Mumcord desktop app and its installers. The website [mumcord.app](https://mumcord.app) is not covered here.

## In short

- Mumcord sends **no telemetry and no analytics unless you switch them on**. The optional data donation ("Help improve Mumcord", both switches off by default) and crash reports you upload yourself are the only things that go to a Mumcord server; see below. There is no Mumcord account.
- Mumcord connects only to the Mumble servers you add, to web addresses that appear in chat (for previews and images, which you can switch off), and to other Mumcord users through the Mumble server you are both on – or, only if you allow it, directly or through a relay that the server's community runs.
- Everything Mumcord stores stays on your computer.

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it, except for the connections listed below.

## Network connections

### Mumble servers you add

Mumcord connects to a Mumble server only when you connect to it: from your server list, from a `mumble://` link you open, from the connect dialog, or at start for the servers you marked "Always connect at start" or were connected to when you quit. Several servers can be connected at once; each one only learns about its own connection. The connection is encrypted (TLS) for control data and chat, and voice uses the encrypted Mumble voice channel. Mumcord sends what the Mumble protocol needs: your user name, your client certificate (your identity), the server password if you set one, the passwords of protected channels you entered (as Mumble access tokens), the client name and version ("Mumcord <version>") and the type of operating system (for example "linux", which the server shows to its administrators, as with official Mumble clients), your voice while you talk, chat messages you send, and your avatar and comment.

- **Default avatar:** when you connect to a server for the first time, Mumcord sends the default avatar to it. Switch this off in _Settings_ ("Send to new servers automatically" under the default avatar).
- **Connection info:** to show ping, packet loss and bandwidth, Mumcord asks the server for the connection statistics of the people you look at; the server decides which fields it returns.
- The server operator decides what the server stores and logs. Their privacy rules apply to everything you send there.

Mumcord does not query public server lists and does not ping servers in the background.

### Link previews, video cards and images from chat

When **link previews** are on (_Settings_, "Show link previews and embeds", on by default), Mumcord fetches web addresses that appear in chat messages so it can show a preview card, an inline image or a GIF:

- the linked page (to read its title, description and preview image),
- images and GIFs linked or embedded in messages (for example from Giphy or Tenor),
- for YouTube and Spotify links, the provider's public oEmbed endpoint (`www.youtube.com/oembed`, `open.spotify.com/oembed`),
- the cover image of a track someone shares with "Now playing" and the Steam store picture of a game someone shares with "Now gaming".

These requests are made by Mumcord itself, not by the built-in web view. They go to the website named in the link, so that website sees your IP address, the time and a generic user agent (`Mozilla/5.0 (compatible; Mumcord link preview)`). Mumcord sends no cookies and no information about you, the chat or the server. Requests to private or local network addresses are refused.

When link previews are **off**, Mumcord shows plain links and makes **none** of these requests.

### Video and music players (YouTube, Twitch, Spotify)

For YouTube, Twitch and Spotify links Mumcord shows a player card. The player itself is loaded **only after you click play**, and in a watch party only when you start or join it. It is then loaded from the provider's embed address (`www.youtube-nocookie.com`, `player.twitch.tv`, `clips.twitch.tv`, `open.spotify.com/embed`), and from that moment the provider's own privacy policy applies, including any cookies or tracking it uses. Each person in a watch party loads the video from YouTube themselves; Mumcord never streams the video to others:

- YouTube / Google: <https://policies.google.com/privacy>
- Twitch: <https://www.twitch.tv/p/legal/privacy-notice/>
- Spotify: <https://www.spotify.com/legal/privacy-policy/>

**Local player page:** YouTube and Twitch refuse to play inside the app's own internal address, so while a YouTube or Twitch player or a watch party is open, Mumcord runs a tiny web server on your own computer (`localhost`, a random port) that serves one small page holding the provider's player. It answers only on the loopback address, so other computers cannot reach it, only under a random secret path, and it stops when the player closes. It logs nothing and sends nothing anywhere itself; the player inside it talks to YouTube or Twitch as described above.

Images from Giphy and Tenor are fetched as described above (only with link previews on); their providers' policies are <https://giphy.com/privacy> (Giphy) and <https://policies.google.com/privacy> (Tenor, a Google service).

### Features shared with other Mumcord users on the same server

Some features work only between Mumcord users. They exchange small messages as Mumble plugin data **through the Mumble server you are connected to**, never through any other system, and only with people on that same server. Official Mumble clients ignore these messages. Every message type, with its exact contents, is documented on the wiki page [Plugin data protocol](https://github.com/Mumcord/mumcord/wiki/Plugin-Data-Protocol). Like everything you send to a server, these messages pass through the server, so its operator could read them.

- **Mumcord recognition:** on connect, Mumcord sends a short "hello" (which Mumcord features your client supports) to the people on the server.
- **Chat history sync:** Mumcord asks other Mumcord users for channel messages you missed, and answers such requests with the channel messages it has stored. Private messages are never shared. Switch answering off in _Settings_ ("Share my channel history", on by default).
- **Full-size images:** pictures you send in chat go to the server as a thumbnail. Other Mumcord users who open the picture fetch the full-size version from your client, over a direct connection when you both allow it (see below), otherwise through the server. Switch off offering your originals ("Offer my full-size images") or loading others' originals ("Load full-size images from others") in _Settings_ (both on by default).
- **Watch party (Beta):** when you start or join a watch party, the YouTube video IDs of the playlist, who added them, who is in the party, and play, pause, seek and skip commands go to the Mumcord users in your voice channel. Titles and thumbnails come from the link preview described above.
- **Screen sharing (Beta):** that you are sharing, requests to watch and their answers are exchanged with the Mumcord users in your voice channel. The picture and sound themselves never go through the server: see below.
- **Camera sharing:** that your camera is on or off, and who in your voice channel opens or leaves your camera, are exchanged with the Mumcord users in that channel. The picture itself never goes through the Mumble server: see "Camera sharing" below.
- **Now playing** and **Now gaming:** share the track playing in your media player or the game you are playing. Both are **off by default**; while off, Mumcord reads nothing from your system. When on, the track or game is also added to your Mumble comment, which every user on the server can see.

### Plugins

Plugins are small add-ons that you install yourself; none is installed by default. They run inside a sandbox on your computer. They have no access to files, the network or other programs, only to what Mumcord lists in the permission prompt you accept at install time. You can revoke optional permissions or turn off all plugins at any time in _Settings → Plugins_.

**What a plugin can see.** Depending on the permissions you grant: who is in your channel and who is talking, your own user name, and the messages other users' copies of the same plugin send it. A plugin never sees the text of your chat messages, with two narrow exceptions: a command you type for it, such as `/roll`, which is not posted to the chat; and, only if you grant it "Read chat messages that start with its trigger words", messages in your current channel (yours and other people's) whose first line starts with one of the words it declares, such as `!poll 2` – the plugin then gets the sender, the word and the rest of that line, at most 200 characters, and nothing else of the chat; and, only if you grant it "Recognise certain chat messages", messages in your current channel (yours and other people's) that start the way the plugin declares, for example a pasted game fit – the install prompt shows what each of its patterns recognises. The plugin then gets the sender and the matching message as plain text, at most 4 KB, and nothing else of the chat. Messages that match no pattern are checked inside Mumcord only; they are not passed on, stored, logged or counted. A plugin also never sees your certificate hashes, your IP address or your passwords. Users you blocked never reach a plugin. Plugin messages from you are sent as Mumble plugin data **through the Mumble server**, only to Mumcord users on that server who have the same plugin, so the server operator can read them, like everything else you send to a server. If you set a plugin's visibility to friends only or nobody, its messages are limited accordingly. Each plugin identifies you to other users with its own key (`peer.key`); it differs per plugin, so two plugins cannot be linked to one person through it.

**Plugins that talk to the internet.** Only plugins signed by the official repository can ask for the "Talk to a server you choose" permission (shown in red). Such a plugin contacts only the host you typed into one of its forms, and the host sees your IP address and whatever the plugin sends. Passwords or keys you enter for it are kept in the operating system's secure storage; the plugin can use them in requests but can never read them back. Unofficial plugins can also ask to talk to websites they declare, and you see every website and its purpose before you approve it. Such a plugin contacts only those approved websites, and they see your IP address and whatever the plugin sends them; Mumcord cannot see what they send back. Mumcord counts the requests and blocked attempts per plugin on your computer only (shown in the plugin's details, reset daily) and sends them nowhere. Plugin screens that use a web view are sandboxed: they load only content from the plugin's package and can reach only approved websites.

**Plugin data through the relay.** If a plugin has your permission and the server's community relay allows it, the plugin can send its data to other users' copies of the same plugin through the relay. This data is end-to-end encrypted: the relay sees its size and timing, never the plugin or the content. You can switch this off for all plugins or for a single plugin in _Settings → Plugins_. If no relay is used, the data goes through the Mumble server as described above.

**Plugin sounds.** Sounds that plugins play come from the plugin's own package, play only on your computer and are never sent to anyone.

**What repositories can see.** Mumcord downloads plugin lists and plugin files from the official repository (`Mumcord/plugins`, served by GitHub Pages) and from third-party repositories you add yourself. Requests carry no user id, no list of installed plugins and no server names, only a standard `User-Agent` (`Mumcord`) and the usual conditional-request header to save bandwidth. Like any web request they reveal your IP address to the host. For GitHub, its privacy statement applies: <https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement>. You can set a mirror under _Settings → Plugins → Repositories → Advanced_. A list of withdrawn plugins is fetched once a day, even when plugin updates are off, so Mumcord can switch off a dangerous plugin. Mumcord works offline with the last downloaded list. Third-party repositories are not operated by Mumcord; their own privacy policies apply, and you can see which repository a plugin came from on its card.

**Server suggestions.** A server's registered bot can suggest plugins to install. These suggestions appear in the notification centre and install nothing by themselves. Mumcord sends nothing back to the bot, not even whether you installed or dismissed a suggestion.

**Logs.** Mumcord logs plugin names, versions, start and stop events and errors only. Plugin data, stored values, secrets, contents of internet requests and chat text are never logged. Messages a plugin writes to its diagnostics view stay in memory and are gone when you quit.

**Your plugin data.** Each plugin's saved data stays on your computer. _Export data_ saves it to a file you choose; _Reset data_ deletes it, together with the plugin's secrets. When you remove a plugin you can delete its data at the same time; if you keep it, Mumcord deletes it after 30 days.

### Mumble plugins

Mumble plugins are programs written for the official Mumble client. They are a separate kind of plugin: off by default, never downloaded by Mumcord, and installed only from a file you choose and approve ([docs/mumble-plugins.md](docs/mumble-plugins.md)). Unlike the plugins above they are **not sandboxed**: a Mumble plugin has the same access to your computer as any program you install, and Mumcord cannot see or limit what it does with your files or on the internet.

**What a running Mumble plugin gets from Mumcord.** For the servers you are connected to: the names of the people and channels, who is in which channel, who is talking, user comments, channel descriptions, the certificate hashes of the people on the server and the server's own, and your mute, deafen and transmission state. It does not get your client certificate or its key, passwords, access tokens, chat messages or Mumcord's database: each Mumble plugin runs in a separate helper process that never receives them. In this version a Mumble plugin gets no audio and no keyboard input from Mumcord and cannot act for you.

**What Mumcord sends.** Nothing. Mumcord opens no network connection for Mumble plugins and sends no information about which ones you installed. When a Mumble plugin crashes, this is noted on your computer only; it is never part of a crash report.

**Logs.** Mumcord logs a Mumble plugin's file name, version, the start of its fingerprint, state changes and error codes, never names, comments or hashes of people. Lines a plugin writes to the log itself are the plugin's own text and are marked as such.

### Direct connections to other Mumcord users

Full-size images and screen sharing can go directly between two Mumcord clients instead of through the Mumble server. A direct connection **reveals your IP address to the other person**, and Mumcord may ask your home router to open a port for it (UPnP, NAT-PMP or PCP; the port is closed again when the connection ends). Mumcord makes no direct connection until you agree: the first time one would be used, it asks you once. _Settings → Privacy → Peer-to-peer_ chooses how these connections are made: direct first with the relay as fallback (default), always through the relay (hides your IP address), direct only, relay only, or off. A server can override this in its _Behaviour_ tab.

To set up a connection, the two clients exchange the addresses where they can be reached: the addresses of the computer's network interfaces (public and private IPv6 addresses, the local network IPv4 address and a public IPv4 address if the computer has one; virtual interfaces of Docker, virtual machines and similar are left out, VPN interfaces are kept) and, if the router allowed a port mapping, the router's public address and port. These addresses are sent as plugin data through the Mumble server **only to that one person**, never to everyone on the server. No other server is asked to find your public address: no STUN or TURN is involved. The connection is encrypted end to end and only accepted from the person whose Mumble certificate the server reports.

**Screen sharing** uses only these peer-to-peer connections, direct or through the community relay described below. The picture and the sound of what you share go only to the people who chose to watch your share and whom Mumcord accepted (at most 8, all in your voice channel); nothing of it passes through the Mumble server, Mumcord records or stores none of it, and a relay only forwards it encrypted. When neither a direct connection nor the relay can be used (for example when both networks have no IPv6 and no port mapping and the server has no relay), that person cannot watch. Change your answer in _Settings → Privacy_ ("Allow direct connections to other Mumcord users"). With direct connections off, Mumcord still uses the server's relay if it has one; without a relay, images arrive through the Mumble server and screen sharing is unavailable. With peer-to-peer set to "Off", screen sharing is unavailable and images always come through the Mumble server.

**Screen-share sound.** Only the sound of what you chose to share is sent: a window's app, or the desktop sound when you share a whole screen. Mumcord's own sound is never included. Mumcord logs nothing about which apps are running or what sound is playing.

### Community relay (optional)

Some server communities run a relay (_mumpeer_) next to their Mumble server, together with a relay bot that is a registered user on that server. Mumcord itself runs no relay, and everything works without one. When the bot announces a relay, Mumcord can carry full-size images and screen sharing through it instead of directly, for example when no direct path works or when you chose "always relay" to hide your IP address. Voice never uses the relay.

- **Announcement and token:** the relay bot sends Mumcord the relay's address, ports and certificate fingerprint as plugin data. Mumcord remembers the first relay it sees on a server (trust on first use) and does not use a changed relay until you trust it in the server info panel. For each connection, Mumcord asks the bot for a one-time pair token; the bot tells the relay the Mumble certificate hashes of you and the other person, and sends the token to both of you.
- **What the relay operator sees:** your IP address and the other person's, the certificate hashes of each pair, and how much data flows and when. The relay **cannot read or change the content**: images and screen pictures stay end-to-end encrypted between the two Mumcord clients, and the relay only forwards those encrypted packets.
- **Nothing stored on disk:** the relay keeps pairs, sessions and counters only in memory. Its logs leave out full IP addresses, certificate hashes and tokens.
- **IP address hidden from the other person:** in the modes that hide your IP ("always relay" and "relay only", or with direct connections turned off), Mumcord sends the other person no addresses at all. They only see the relay's address, not yours; the connection info shows "IP hidden". The relay's operator still sees your IP address.

The relay operator is the server's community, not Mumcord. If you do not want a relay to see your IP address, choose "Direct only" or "Off".

### Camera sharing

Your camera is used only when you turn it on yourself, and always after a preview that only you see. It stays off otherwise, and it turns off when your screen locks (on by default, _Settings → Camera_).

- **Effects run on your computer:** background blur and background images are applied on your own computer before the picture is encoded. No camera frames, masks or images are sent to any service for processing, and the segmentation model is part of Mumcord.
- **End-to-end encrypted:** your camera picture goes through the community relay of your server (see above) as one end-to-end encrypted broadcast to the Mumcord users in your voice channel who watch it. Camera frames never leave your computer unencrypted. The relay operator sees who sends and who watches (certificate hashes), how much data flows and when, but not the picture.
- **Your own background images stay on your computer:** an image you add is re-encoded without its metadata and stored in Mumcord's data folder. Only the finished picture is sent; the image file, its name and its path are never sent to anyone.
- **No recording:** Mumcord never records cameras, and other people's Mumcord clients never write your camera picture to disk. Mumcord cannot stop someone from taking a screenshot or screen recording with their operating system or another program.
- **Logs** never contain camera frames, device names, background image names or paths; only counts, the chosen codec, resolution and effect level.

### Read aloud

Read aloud (off by default, _Settings → Chat & Notifications_) hands the text of new messages and events only to your operating system's own speech service on the same computer (Speech Dispatcher on Linux and FreeBSD, the Windows and macOS speech engines); nothing leaves your computer for it. The text is kept in memory only while it waits to be read, and logs never contain the spoken text or names.

### Crash reports

When Mumcord closes unexpectedly, it saves a short report on your computer (in the `crash-reports` folder next to `logs`) and tells you at the next start. Mumcord keeps the last 10 reports; you can delete one or all of them in _Settings → Advanced & Developer → Crash reports_.

- **What a report contains:** the Mumcord version, the time, what went wrong (the error message, the program and library functions on the stack), how long Mumcord had been running, which features were in use (for example "camera on", "watching a screen share", the install type) and the last 200 log lines. Logs never contain chat messages, names, passwords or audio (see above).
- **System details:** a report also lists your operating system and its version, the kernel, the desktop and its version, the processor and its instruction sets, the graphics card with its driver, the amount of memory and your screen resolutions. None of this names you, but together these details are an exact **fingerprint of your computer**. The upload confirmation lists them before anything is sent.
- **Your home folder** is shortened to `~` in every report, so your user name does not appear in paths.
- **Nothing is sent automatically.** A report leaves your computer only when you copy it, export it or, once available, upload it yourself with the _Upload_ button. Uploading sends exactly the report you see, after you confirm it, to `crash.mumcord.app` over an encrypted connection.

### Help improve Mumcord (optional data donation)

Mumcord can send a few plain measurements to the Mumcord team, so the team knows which versions and systems to keep supporting and where voice or connections go wrong. There are two separate switches in _Settings → Privacy & Connections → Help improve Mumcord_. **Both are off by default**, and nothing is sent unless the matching switch is on. Setup asks once, and people who update from an older version are asked once after the update; in both cases the main button keeps them off. Switching one off stops its sending at once. _Show what's sent_ shows the actual values of both reports, built by the same code that sends them.

- **Install and update reports:** sent once when you install Mumcord or update it. They contain the Mumcord version, the operating system (for example Windows, macOS, Linux or FreeBSD), the processor type (x86-64 or ARM) and whether this was a new install or an update from which version. There is no ID per install, so reports from the same computer cannot be linked. Kept for 1 year.
- **Usage measurements:** one report each time a connection to a server ends. It contains:
  - _System:_ the Mumcord version, the operating system, its version and its edition or distribution (for example "Windows 11 Pro" or "Ubuntu 24.04"; not on macOS and FreeBSD), the processor type, the processor and graphics card model (for example "AMD Ryzen 7 5800X3D", "NVIDIA GeForce RTX 4070 Ti") and their family, and the amount of memory rounded to a common size (for example 16 GB).
  - _Voice:_ UDP or TCP, latency, packet loss, jitter buffer, bitrate, the server's bitrate limit, Mumcord's own audio rating and the reason for it, dropouts, late and concealed audio frames, audio processing time and whether audio ran with real-time priority, all as numbers or short codes.
  - _Connection:_ how long it lasted, how often it reconnected, short error codes (never error texts), and the version of the server's mumpeer and mumbot companions (only the version, not which server).
  - _Screen sharing and cameras you send:_ codec, resolution, frame rate, hardware or software encoder, the share of dropped frames and how long it ran.

  Usage measurements are kept for 3 months.

- **Never sent:** names (yours or anyone else's), server addresses, chat messages, audio, pictures or video, certificate hashes (your identity), and anything about plugins (which ones are installed, their versions or crashes).
- **Where to:** `crash.mumcord.app`, the same service as crash reports, over an encrypted connection. The service deletes older data on its own after the times above. Like every web server it sees your IP address while it receives a report; it uses the address only to limit how many reports one address can send in a short time and does not store it with the report.
- **No waiting, no queue:** sending runs in the background with a short timeout and is never retried. If the service is slow or cannot be reached, the report is dropped; nothing is kept on disk to send later.

### Links you open

Links in chat, the website, changelog and issue links in _Settings → About_, and "Join game" (a `steam://` link) are handed to your browser or the operating system only when you click them.

### Installation on Windows

Mumcord needs Microsoft Edge WebView2, which is part of current Windows versions. If it is missing, the Windows installer downloads the WebView2 installer from Microsoft. Microsoft's privacy statement applies: <https://privacy.microsoft.com/privacystatement>.

Mumcord's in-app updater only contacts GitHub while you allow it. With "When an update is found" set to **Off** (_Settings → Updates_; also asked in the first-start wizard and once for existing users) nothing is sent. With **Notify only** or **Download automatically**, Mumcord asks GitHub (`api.github.com`) for the list of Mumcord releases on start and then every few hours (12 by default), and downloads an update you accepted (or, with "Download automatically", the newest version) from `github.com/Mumcord/mumcord/releases` (GitHub's download servers). The requests carry no identifier besides a standard `User-Agent` (`Mumcord/<version>`): no user id, no server names. Like any web request they reveal your IP address to GitHub, whose privacy statement applies: <https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement>. Development builds never check.

On servers you administer (you hold the Write permission on the root channel) that run the optional companion services Mumbot or Mumpeer, Mumcord also checks for new versions of them, under the same setting: with it **Off**, or before you have answered the question, nothing is sent. The request is exactly one of `GET https://api.github.com/repos/Mumcord/mumbot/releases?per_page=30` and `GET https://api.github.com/repos/Mumcord/mumpeer/releases?per_page=30`, depending on which companion is present. It goes to GitHub and to nobody else, at most once per companion in 24 hours (after a failed request the next attempt is made no earlier than 1 hour later), and carries the same `User-Agent` (`Mumcord/<version>`) and nothing else: no server address, no server name, no user name, no certificate, no running companion version, no install identifier, no cookies. GitHub learns what it learns from the app's own check — an IP address and the Mumcord version — plus the fact that this device asked about a companion. The result is kept on your device and deleted when you turn update checks off. Someone who is not an admin anywhere, or who uses servers without companions, never causes such a request.

## Data stored on your computer

Mumcord stores the following locally, in your user profile's application data folder (and, for secrets, in the operating system's secure storage). Nothing of it is uploaded anywhere.

- **Identity and passwords:** your client certificate, saved server passwords and the channel passwords you entered (per server), in the operating system's secure storage (Windows Credential Manager, macOS Keychain, Secret Service or KWallet on Linux). On FreeBSD, where no such secure storage answers by default, Mumcord keeps them instead in an encrypted file (`secrets.vault`) in its application data folder, and the key for that file (`secrets.key`) lies right beside it. Both files are readable only by your own user account, and Mumcord refuses to use them if other users could read them. This protects against other users on the same computer and against a copy of only one of the two files, but **not** against anyone or any program that can read your application data folder, for example malware running as you or a full backup of your home folder. If you can, run a Secret Service (such as GNOME Keyring or KWallet): Mumcord then uses it instead. A profile that already has the encrypted file keeps using it.
- **Settings, server list, favorites, friends and themes**, and which welcome messages and channel descriptions you hid.
- **Relay pins:** for each server and identity where a relay was announced, the relay bot's certificate hash, the relay's certificate fingerprint and when it was first seen, so a changed relay is noticed.
- **Chat history** of channels and private chats, so you can read it after a restart. You can set a maximum age in _Settings_; older messages are deleted automatically.
- **Activity history:** the activity feed of each server (who joined, left or moved, screen shares, watch parties and plugin activities, with the names and channel names shown there), at most 200 entries per server, so it is still there after a restart. It is never synced or sent. You can clear it in _Settings → Privacy_ ("Clear activity history").
- **Preview and image cache:** link previews, inline images and full-size chat images, deleted after the maximum age set in _Settings_ (7 days by default). You can clear it at any time ("Clear now").
- **Mumble plugins:** the Mumble plugin files you installed, with the fingerprint you approved and whether each is switched on. _Remove_ deletes all of it for that plugin.
- **Plugins:** the plugins you installed, their permissions and settings, their saved data and the repositories you added, with the key of each pinned on first use. Plugin secrets are in the operating system's secure storage.
- **Camera settings and your own background images:** your camera choices (device, default background, blur strength, quality) and the background images you added, which you can delete in _Settings → Camera → Manage images_.
- **Log files:** technical logs for troubleshooting, kept for at most 7 days. By design they contain no chat text, user or channel names, server addresses, passwords, certificates or audio. A diagnostic file is created only when you export it yourself, and you decide whether to share it.

To remove everything, uninstall Mumcord and delete its application data folder; remove the "Mumcord" entries from the operating system's secure storage if you want to delete your identity as well (export it first if you want to keep it).

**Sound of your computer (only if you switch it on):** with _Settings → Voice → Also remove other apps' sound_ (off by default), Mumcord captures the sound of the output device it plays to, so that music, videos and games coming from your speakers can be subtracted from your microphone signal. It does so only while that option is on and you are connected to a server. The captured sound is used for nothing else: it stays in memory for a fraction of a second, is never sent to a server or another person, never written to disk, never passed to plugins and never logged; log files contain no device or application names from it. On Linux, sound mixers show a recording stream named "Mumcord echo reference" while it runs. Windows shows no prompt or indicator for it. macOS asks once for the permission "System Audio Recording Only", right after you switch the option on, and shows its own recording indicator while the capture runs.

**Call recordings (only when you record):** you can record the call you are in (record button in the voice bar, "Start recording…" in the voice menu, or a hotkey). A recording contains what you hear from the people in your own channel and your own voice while it is sent to the channel; listened channels, whispers and notification sounds are not recorded. It is saved only on your computer, by default in a "Mumcord recordings" folder in your Music folder (in portable mode in a "Recordings" folder next to the portable data), as one Opus or WAV file per recording, named after the server, the date and the channel. If you choose "One file per person", each person gets their own file in a folder named after the date and the channel, and these files are named after the people (their names on the server) and carry the person's name inside the file; the mixed file never contains names. On Linux, macOS and FreeBSD the files and the folders Mumcord creates for them can be read only by your own user account. Mumcord never uploads, sends or syncs a recording, and recordings and their file names never appear in logs or crash reports. While you record, Mumcord sets Mumble's recording flag, so everyone on the server, also people on the official Mumble client, sees a REC marker next to your name; this cannot be switched off. While a recording is being written, Mumcord keeps the path of the open file (or of the folder of a per-person recording) in a small file in its application data folder, only so that a recording interrupted by a crash can be repaired at the next start. Recordings are personal data of everyone in them: in many countries you need the consent of the people you record, and you are responsible for that and for what you do with the files. Before your first recording Mumcord shows a notice saying so.

Notifications, activity sounds (for watch parties and screen shares) and the activity banners in the chat are created on your computer from what the server and other Mumcord users already sent; showing or playing them sends nothing.

## Changes and contact

Changes to this policy are made in this file in the [Mumcord repository](https://github.com/Mumcord/mumcord) and are visible in its history. Questions: open an issue at <https://github.com/Mumcord/mumcord/issues>.
