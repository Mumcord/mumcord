# Security in Mumcord

This page explains, for users and contributors, what Mumcord protects, what it cannot protect, and how the user's identity and the server's identity are checked. How to report a vulnerability is in the [security policy](../SECURITY.md). The technical argument, with links to the code and the tests, is in the [assurance case](assurance-case.md).

## What Mumcord protects

- **The connection to the server.** Every connection to a Mumble server uses TLS; there is no unencrypted mode. Mumcord uses [rustls](https://github.com/rustls/rustls) with the aws-lc-rs crypto provider and offers the post-quantum key exchange X25519MLKEM768 next to the classical ones, so a recorded connection cannot be decrypted later by a future quantum computer when the server supports it too. Older servers keep working with the classical key exchange.
- **The server's identity.** Mumble servers usually have self-signed certificates, so Mumcord does not rely on certificate authorities for them. Instead it remembers the server's certificate the first time you connect, after you confirmed its fingerprint (trust on first use). On every later connection the certificate must match. If it changed, Mumcord stops, shows the old and new fingerprint and warns you; it only connects again if you explicitly trust the new certificate. Your server password is never sent to a server whose certificate you have not trusted.
- **Your identity.** On a Mumble server you are identified by your client certificate, not by a password. Mumcord creates it for you (RSA 2048, self-signed) and keeps it, together with server passwords and tokens, in the operating system's keyring (Secret Service on Linux, Keychain on macOS, Credential Manager on Windows; an encrypted file only readable by you on FreeBSD). It is never written to logs. You can export it as a password-protected file to back it up or move it to another device; anyone who has that file can act as you.
- **Your computer against the server and other users.** Names, comments, channel descriptions, chat messages, images and links come from the server and other users and are treated as untrusted. Their HTML is cleaned twice, in the engine and again in the interface, before it is shown, a content security policy blocks scripts from other origins, and links never open on their own.
- **Your computer against plugins.** Mumcord plugins run in a WebAssembly sandbox without access to files, network or the system except through the permissions you granted. CPU time and memory are limited. Plugin packages and plugin repositories are signed, and Mumcord checks the signatures before installing.
- **Updates and releases.** Updates are signed; the updater only installs a file whose signature matches the key built into Mumcord and whose checksum matches the release. Releases are built only by the release workflow on GitHub, never on a developer's computer, and come with checksums, a software bill of materials and build attestations ([RELEASING.md](../RELEASING.md), [code signing policy](../CODE_SIGNING.md)).
- **Direct connections between Mumcord users.** Peer-to-peer connections (QUIC) are encrypted and both sides check that the other one presents exactly the certificate the Mumble server reported for that user.
- **Your privacy.** Mumcord sends no telemetry, and logs contain no chat contents, audio or personal data ([privacy policy](../PRIVACY.md)).

## What Mumcord cannot protect

- **The server sees everything that passes through it.** As in Mumble, voice and text chat are encrypted only between you and the server, not end to end. The server operator can listen to voice, read chat messages and see who is online and from which IP address. Only use servers you trust with what you say.
- **Voice encryption over UDP is Mumble's OCB2-AES128.** Mumble servers expect it, so Mumcord uses it for compatibility. OCB2 has known cryptographic weaknesses (see the [assurance case](assurance-case.md#known-weakness-ocb2-voice-encryption)); Mumcord includes the same countermeasure as the official Mumble client. Control messages and text chat always go through TLS.
- **The first connection.** Trust on first use only helps after the first connection. If an attacker sits between you and the server the very first time, the fingerprint you are asked to trust is the attacker's. Compare it with the one the server operator publishes when it matters.
- **A compromised computer.** Malware running as your user can read your keyring, your local chat history and your microphone. Mumcord cannot defend against that.
- **Mumble plugins.** Plugins written for the official Mumble client are native programs and are not sandboxed by default ([docs/mumble-plugins.md](mumble-plugins.md)). Mumcord asks before installing one and says so. An optional OS sandbox per plugin blocks the network, starting programs and changing files, as far as each system allows; the plugin's details list what it blocks.
- **Other users of the server.** Anyone on the same server can see your name, your comment and your messages in shared channels, and can record what you say in a channel they are in.

## Certificate warnings

When Mumcord shows "certificate changed", one of two things happened: the server operator replaced the certificate (for example when renewing it), or someone is intercepting the connection. Ask the operator before you trust the new certificate. Declining is always safe; nothing is sent to the server in the meantime.

## More

- [Security policy and how to report a vulnerability](../SECURITY.md)
- [Assurance case](assurance-case.md): threat model, trust boundaries and the evidence in code and tests
- [Privacy policy](../PRIVACY.md)
- [Code signing policy](../CODE_SIGNING.md) and [release signing](release-signing.md)
