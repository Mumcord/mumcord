# Assurance case

This document argues why Mumcord meets its security requirements. It names the threats Mumcord is designed against, the trust boundaries where untrusted data enters, and for each threat the argument and the evidence: the code that enforces it and the tests that check it. It also names the weaknesses Mumcord knowingly accepts.

A shorter, non-technical overview is in [docs/security.md](security.md); vulnerability reports go through the [security policy](../SECURITY.md).

Paths are relative to the repository root. Parts of the Mumble protocol (the TLS connection setup and the voice encryption) live in the separate crate [mumble-client-protocol](https://github.com/Mumcord/mumble-client-protocol), which the Mumcord team maintains; links into it point to its repository.

## Security requirements

1. Everything Mumcord sends to a server or another user is encrypted, and the other side is the one the user trusted.
2. The user's client certificate (their identity), passwords and tokens are kept secret.
3. Data from servers, other users, peers and plugins cannot run code, read local files or take over the interface.
4. Plugins only get the abilities the user granted, and only signed packages are installed.
5. Only software published by the Mumcord team is installed as an update.
6. Mumcord stays compatible with standard Mumble servers; nothing is required on the server side.

## Threat model

| Attacker                | What they control                                                                                                         | What they want                                                                                                  |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| **Network attacker**    | The network between Mumcord and a server, relay or peer: can read, change, drop and inject packets, and impersonate hosts | Read or change voice and chat, steal passwords, impersonate the server                                          |
| **Malicious server**    | A Mumble server the user connects to, and everything it sends: names, comments, chat HTML, images, links, protocol frames | Run code on the user's computer, read files, steal the client certificate or other servers' passwords, crash it |
| **Malicious user/peer** | Another user on the same server, or a peer on a direct (P2P) connection: their messages, comments, media and packets      | The same as a malicious server, plus impersonating another user on a direct connection                          |
| **Malicious plugin**    | A Mumcord plugin package the user installs, or a plugin repository                                                        | Escape the sandbox, use abilities that were not granted, exhaust CPU or memory, install a tampered package      |
| **Malicious update**    | The download path of updates and releases, or a release asset                                                             | Get the user to install software that the Mumcord team did not publish                                          |

Out of scope: an attacker who already runs code as the user or has administrator rights on the user's computer, and the server operator's ability to see voice and chat (the Mumble protocol is not end-to-end encrypted, see [docs/security.md](security.md#what-mumcord-cannot-protect)).

## Trust boundaries

```
                     untrusted                      |                  Mumcord process                    | trusted
  Mumble server  ── TLS control + OCB2 voice (UDP) ──▶ protocol crate ─▶ engine (Rust) ──▶ Tauri IPC ──▶ WebView UI
  other users    ── via the server ────────────────────▶   (sanitize, validate, size limits)
  peers / relay  ── QUIC with pinned certificates ─────▶ p2p crate ─────▶ engine
  plugins        ── Wasm component calls ──────────────▶ wasmtime sandbox (no WASI) ─▶ permission-checked host API
  plugin repos   ── signed index + packages ───────────▶ verify (minisign) ─▶ install
  update server  ── signed bundles + SHA256SUMS ───────▶ updater (minisign key built in)
  local programs ── same-user IPC (remote control, overlay, Mumble Link)
```

1. **Network ↔ engine.** All bytes from servers, peers, relays, plugin repositories and web pages enter through the Rust engine. The interface never talks to the network directly; it only receives data the engine has already parsed and cleaned.
2. **Engine ↔ interface.** The interface runs in the platform WebView under a content security policy ([src-tauri/tauri.conf.json](../src-tauri/tauri.conf.json), `app.security.csp`: `default-src 'self'`, images only from the app, `data:` and `blob:`).
3. **Host ↔ plugin.** Plugins are WebAssembly components inside wasmtime; they reach the host only through the functions the plugin interface defines.
4. **Process ↔ local programs.** Remote control, the in-game overlay and Mumble Link accept connections only from the same user on the same computer.

## Arguments and evidence

### 1. Network attacker: TLS for every connection

**Claim.** A network attacker cannot read or change the control channel or text chat, and cannot impersonate a server the user already trusts.

**Argument.**

- Every Mumble connection is TLS; there is no plaintext mode. TLS is [rustls](https://github.com/rustls/rustls), a memory-safe implementation, with the aws-lc-rs crypto provider. The workspace builds rustls with `aws_lc_rs` and `prefer-post-quantum` ([Cargo.toml](../Cargo.toml)), so the hybrid post-quantum key exchange X25519MLKEM768 is offered first and the classical groups remain for older servers. The client configuration is built in `mumble-client-protocol` ([src/tls.rs](https://github.com/Mumcord/mumble-client-protocol/blob/main/src/tls.rs), test `uses_post_quantum_key_exchange_when_the_server_has_it`); Mumcord calls it from [crates/engine/src/session/supervisor.rs](../crates/engine/src/session/supervisor.rs) and [crates/engine/src/session/local/servers.rs](../crates/engine/src/session/local/servers.rs).
- Mumble servers usually use self-signed certificates, so the server certificate is pinned on first use instead of checked against certificate authorities. The protocol crate hands every presented certificate to Mumcord's decision; [crates/engine/src/session/machine/mod.rs](../crates/engine/src/session/machine/mod.rs) (`check_cert`) compares its SHA-256 fingerprint with the pinned one and returns trusted, unknown or changed (test `tofu_decisions`). The pin belongs to the saved server, not to the host name ([crates/engine/src/session/supervisor.rs](../crates/engine/src/session/supervisor.rs)). An unknown or changed certificate aborts the handshake and asks the user ([crates/engine/src/session/connect.rs](../crates/engine/src/session/connect.rs), `declined_kind`); the dialog is [ui/src/features/servers/CertTrustDialog.tsx](../ui/src/features/servers/CertTrustDialog.tsx) (tests "asks for an unknown certificate and connects when trusted" and "warns about a changed certificate; Escape means don't trust" in [ui/src/features/servers/servers.test.tsx](../ui/src/features/servers/servers.test.tsx)).
- The server password is only sent after the certificate is trusted: test `a_test_connection_withholds_the_password_from_an_untrusted_certificate` in [crates/engine/src/session/local/servers.rs](../crates/engine/src/session/local/servers.rs) runs an eavesdropping TLS server and checks it never receives the password.
- Other HTTPS connections (link previews, plugin repositories, crash report upload) use the same rustls stack with the operating system's certificate store ([crates/engine/src/web/fetch.rs](../crates/engine/src/web/fetch.rs), [crates/plugins/src/registry/fetch.rs](../crates/plugins/src/registry/fetch.rs), [crates/engine/src/crash.rs](../crates/engine/src/crash.rs)).

**Residual risk.** Trust on first use does not protect the very first connection; the user is shown the fingerprint and can compare it. Voice over UDP uses OCB2 (see [Known weakness](#known-weakness-ocb2-voice-encryption)).

### 2. Malicious server or user: untrusted content

**Claim.** Names, comments, channel descriptions and chat messages from the server or other users cannot run script, load remote content or take over the interface.

**Argument.**

- HTML from the server is cleaned in the engine with [ammonia](https://github.com/rust-ammonia/ammonia), an allowlist sanitizer: [crates/engine/src/chat/sanitize.rs](../crates/engine/src/chat/sanitize.rs) (`sanitize_html`, `sanitize_message_html`) allows basic formatting, `http`, `https`, `mailto` and `mumble` links, and images only as `data:` URLs (remote images in messages are fetched by the engine, never by the page). It is applied to comments and descriptions in [crates/engine/src/session/convert.rs](../crates/engine/src/session/convert.rs) and [crates/engine/src/people.rs](../crates/engine/src/people.rs), and to messages in [crates/engine/src/chat.rs](../crates/engine/src/chat.rs). Tests: `strips_scripts_handlers_and_styles`, `rejects_svg_mathml_mutation_xss`, `drops_dangerous_link_targets`.
- The interface cleans it a second time with DOMPurify before rendering: [ui/src/features/chat/sanitize.ts](../ui/src/features/chat/sanitize.ts) (tests in [ui/src/features/chat/sanitize.test.ts](../ui/src/features/chat/sanitize.test.ts)). Plain names are rendered as text by React, never as HTML.
- The content security policy (boundary 2) blocks scripts and images from other origins even if both layers missed something.
- Bytes from the network are parsed by Rust code. The decoders for control frames, voice packets and Mumcord's own plugin data are fuzzed with cargo-fuzz ([fuzz/](../fuzz/), weekly in [.github/workflows/fuzz.yml](../.github/workflows/fuzz.yml)); the screen-share and peer media decoders have deterministic fuzz tests ([crates/engine/tests/media_fuzz.rs](../crates/engine/tests/media_fuzz.rs), [crates/p2p/tests/media_fuzz.rs](../crates/p2p/tests/media_fuzz.rs)) that also run in CI.

### 3. Malicious peer: direct connections

**Claim.** On a direct Mumcord-to-Mumcord connection, a peer cannot impersonate another user, and a relay cannot be swapped.

**Argument.** Direct connections are QUIC (quinn) with mutual TLS on the same rustls stack. [crates/p2p/src/tls.rs](../crates/p2p/src/tls.rs) (`PinnedPeer`) accepts the other side only if its certificate hash equals the one the Mumble server reported for that user, and checks the handshake signatures. A relay must present its pinned certificate ([crates/p2p/src/relay.rs](../crates/p2p/src/relay.rs), [crates/store/src/relay_pin.rs](../crates/store/src/relay_pin.rs)). Tests: `wrong_certificate_is_rejected` in [crates/p2p/tests/connect.rs](../crates/p2p/tests/connect.rs) and [crates/p2p/tests/relay.rs](../crates/p2p/tests/relay.rs).

### 4. Malicious plugin: Wasm sandbox and signatures

**Claim.** A Mumcord plugin cannot access files, the network or the system except through granted permissions, cannot exhaust the host, and a tampered package is not installed.

**Argument.**

- wasmtime is built without WASI ([Cargo.toml](../Cargo.toml), `wasmtime` features `runtime`, `cranelift`, `component-model`, `std`), and [crates/plugins/src/runtime.rs](../crates/plugins/src/runtime.rs) refuses components that import `wasi:` or unknown interfaces. Host functions check the plugin's granted permissions.
- CPU time is limited by epoch interruption and memory by a store limiter, both in [crates/plugins/src/runtime.rs](../crates/plugins/src/runtime.rs).
- Tests in [crates/plugins/tests/runtime.rs](../crates/plugins/tests/runtime.rs): `endless_loop_is_stopped_and_the_host_keeps_working`, `memory_is_limited`, `wasi_and_unknown_imports_fail_to_load_with_a_clear_message`. The hostile fixtures in [crates/plugins/tests/fixtures/safety/](../crates/plugins/tests/fixtures/safety/) (endless loop, memory hog, WASI import, use of HTTP, secrets and web views without permission, message and notification floods) are built from source in CI, so a change to the plugin interface that breaks them fails the pull request.
- Packages (`.mcplugin`) and repository indexes are signed with minisign. [crates/plugins/src/verify/install.rs](../crates/plugins/src/verify/install.rs) and [crates/plugins/src/verify/keys.rs](../crates/plugins/src/verify/keys.rs) check the author signature against a pinned key and the hash and size from the index; [crates/plugins/src/registry/sync.rs](../crates/plugins/src/registry/sync.rs) checks the index signature, and [crates/plugins/src/registry/repo.rs](../crates/plugins/src/registry/repo.rs) pins a third-party repository's key on first use. Tests in [crates/plugins/tests/verify.rs](../crates/plugins/tests/verify.rs): `author_signature_must_come_from_a_pinned_key`, `hash_and_size_mismatch_abort`, `registry_files_need_a_trusted_key`.

**Residual risk.** Mumble plugins (native plugins for the official Mumble client) are not sandboxed by design; Mumcord warns before installing one ([docs/mumble-plugins.md](mumble-plugins.md)).

### 5. Malicious update: signed releases

**Claim.** Mumcord only installs updates published by the Mumcord team.

**Argument.**

- The updater's minisign public key is built into the app ([src-tauri/tauri.conf.json](../src-tauri/tauri.conf.json), `plugins.updater.pubkey`). [src-tauri/src/updater.rs](../src-tauri/src/updater.rs) and [src-tauri/src/updater/release.rs](../src-tauri/src/updater/release.rs) install a bundle only when its signature verifies against that key and its checksum matches the release's `SHA256SUMS`.
- Releases are built only by the release workflow on GitHub-hosted runners, with checksums, an SBOM and build attestations ([RELEASING.md](../RELEASING.md), [docs/release-signing.md](release-signing.md)). Windows builds are code-signed, macOS builds signed and notarized ([CODE_SIGNING.md](../CODE_SIGNING.md)).
- [.github/workflows/release-integrity.yml](../.github/workflows/release-integrity.yml) compares every published release daily with the fingerprints in [releases/](../releases/) (tag commit, asset hashes, changelog) and opens an issue on any difference.
- All GitHub Actions are pinned by commit SHA, and dependencies are checked for advisories on every pull request and weekly ([.github/workflows/dependency-audit.yml](../.github/workflows/dependency-audit.yml), cargo-deny and npm audit). CodeQL ([.github/workflows/codeql.yml](../.github/workflows/codeql.yml)) and OpenSSF Scorecard ([.github/workflows/scorecard.yml](../.github/workflows/scorecard.yml)) run in CI.

### 6. Secrets at rest

**Claim.** The client certificate, server passwords and tokens are not readable by other users of the computer and do not leak into logs.

**Argument.** [crates/store/src/identity.rs](../crates/store/src/identity.rs) creates the identity (RSA 2048, self-signed client certificate) and never prints the key (test `debug_does_not_leak_key`). [crates/store/src/secrets.rs](../crates/store/src/secrets.rs) stores identities, passwords and tokens in the operating system's keyring through the `keyring` crate; on FreeBSD it uses an encrypted file that is refused when others can read it or when it is a symlink (tests `vault_round_trip`, `a_secret_file_open_to_others_is_refused`, `a_symlinked_secret_file_is_refused`). Plugin secrets also go to the keyring ([crates/plugins/src/api/secrets.rs](../crates/plugins/src/api/secrets.rs)).

### 7. Local programs: same-user IPC

**Claim.** Only programs of the same user can control Mumcord or talk to its overlay.

**Argument.** Remote control is off by default. Its socket checks the caller's user on every connection ([crates/rpc/src/channel/unix.rs](../crates/rpc/src/channel/unix.rs), `same_user`), and every D-Bus call is checked to come from the same user on the session bus ([src-tauri/src/remote_control/dbus.rs](../src-tauri/src/remote_control/dbus.rs), `same_user`); see [docs/remote-control.md](remote-control.md). The overlay socket checks the peer's user ID on Linux (the [`ingame-overlay`](https://github.com/Mumcord/ingame-overlay) crate, `src/endpoint.rs`, test `connects_to_the_same_user_without_a_file`). Mumble Link shared memory is created readable and writable by the user only ([crates/positional/src/shm.rs](../crates/positional/src/shm.rs)), and its contents are length-checked and non-finite positions dropped ([crates/positional/src/link.rs](../crates/positional/src/link.rs)).

**Residual risk.** On Windows the overlay's named pipe relies on the default security descriptor and has no extra check of the connecting process.

## Known weakness: OCB2 voice encryption

Mumble encrypts voice over UDP with **OCB2-AES128**. OCB2 is broken: in 2018/2019 Inoue, Iwata, Minematsu and Poettering showed practical forgery and plaintext-recovery attacks on it ([eprint 2019/311](https://eprint.iacr.org/2019/311)), and it was withdrawn from ISO/IEC 19772. Every standard Mumble server speaks only OCB2 for UDP voice, so Mumcord must use it to stay compatible (requirement 6); the choice is recorded in [specs/01-foundation-specification.md](../specs/01-foundation-specification.md) (section 9, "Security").

Mitigations:

- Mumcord's implementation ([mumble-client-protocol, src/voice/crypt.rs](https://github.com/Mumcord/mumble-client-protocol/blob/main/src/voice/crypt.rs)) is a port of Mumble's and includes the same countermeasure against the XEX\* attack from section 9 of the paper: when encrypting, a block in the critical pattern is changed so the attack cannot be applied, and packets matching the forgery pattern are rejected when decrypting (test `xexstar_attack_is_detected_and_avoided`, Mumble's own test case).
- The OCB2 keys are sent by the server over the TLS control channel; control messages and text chat never use OCB2.
- When UDP does not work, voice is tunnelled through the TLS connection.

Users who need stronger protection for voice than Mumble offers should know that the server can hear voice in any case, as described in [docs/security.md](security.md#what-mumcord-cannot-protect).

## Secure development

- Rust for all code that handles network data. Clippy with `-D warnings`, ESLint and TypeScript strict mode run on every pull request ([.github/workflows/ci.yml](../.github/workflows/ci.yml)).
- New logic comes with tests, bugs are first reproduced by a test, and critical flows have end-to-end tests against a local Mumble server ([test policy](../CONTRIBUTING.md#test-policy), [.github/workflows/e2e.yml](../.github/workflows/e2e.yml)). Test coverage is measured on every pull request ([CONTRIBUTING.md](../CONTRIBUTING.md#test-coverage)).
- Vulnerabilities are handled through the private process in [SECURITY.md](../SECURITY.md).

## Keeping this document current

This document is updated when a trust boundary, a security mechanism or a known weakness changes. A pull request that changes one of the files linked here should check whether the argument still holds.
